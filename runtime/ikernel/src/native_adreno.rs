// SPDX-License-Identifier: GPL-3.0-or-later

//! NativeAdreno's IOKit user client and shared CPU mappings.

use std::collections::{BTreeMap, VecDeque};
use std::ffi::{CStr, CString};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use crate::gpu::{self, connect_host, exchange_with_fd, gpulink};
use crate::{iosurface, memobj, path, vm};

pub const OPEN_TYPE: u32 = 0x4147;
const MAP_MEMORY: u32 = 15;
const IMPORT_SURFACE: u32 = 16;
const DRAIN: u32 = 17;
/// The client's second socket, for Method 6 waits only (the GPU host's operation 18).
const WAIT_CHANNEL: u32 = 18;
const BO_MAP: u32 = 3;
const BO_FREE: u32 = 4;
const WAIT_FENCE: u32 = 6;
const BO_IMPORT: u32 = 16;
const CPU_UNMAP: u32 = 14;
const CPU_MAP: u32 = 13;
const TUNNEL_MAGIC: u32 = 0x4e54_4e4c;
const MAX_BODY: usize = 4096;
const MAX_MAP_BYTES: u64 = 2 << 30;
const BAD_ARGUMENT: i32 = 0xe000_02c2_u32 as i32;
const NO_MEMORY: i32 = 0xe000_02bd_u32 as i32;
const IPC_ERROR: i32 = 0xe000_02bf_u32 as i32;
const NOT_OPEN: i32 = 0xe000_02cd_u32 as i32;
/// How long a handoff of the GPU's writes to Reims may wait for its fence.
const HANDOFF_WAIT_NS: u64 = 2_000_000_000;
/// The most submissions whose written surfaces are not yet handed to Reims; past it the oldest waits.
const MAX_HANDOFFS: usize = 8;

struct Config {
    programs: Vec<Box<[u8]>>,
    /// `*`: every program the guest runs is served (backboardd still only as the compositor).
    all: bool,
    socket: CString,
}

static CONFIG: OnceLock<Config> = OnceLock::new();
static CLIENTS: Mutex<Clients> = Mutex::new(Clients { next: 1, clients: BTreeMap::new() });
static ACTIVE_IMAGE: AtomicBool = AtomicBool::new(false);
/// Whether this process is the compositor (backboardd), set at each exec: only its display framebuffers are made
/// to fit V2's compressed layout ([`panel_ubwc_here`]).
static IN_COMPOSITOR: AtomicBool = AtomicBool::new(false);
static MARKERS: AtomicU32 = AtomicU32::new(0);
static FIRST_SURFACE_WRITE: AtomicBool = AtomicBool::new(false);
static SURFACE_EVENTS: AtomicU32 = AtomicU32::new(0);
/// For each surface a client mapped writable, that client and the fence of its last submission that may write it. The
/// display waits for that fence on its swap thread before the host copies the surface (iokit.rs), so the V2 compositor
/// need not wait for the GPU on its own thread before SwapEnd.
static LAST_WRITES: Mutex<BTreeMap<u32, (u64, u64)>> = Mutex::new(BTreeMap::new());
pub(crate) const VIRTGPU_ENV: &CStr = c"TU_DARWIN_VIRTGPU=0";
pub(crate) const LINEAR_ENV: &CStr = c"TU_DEBUG=noubwc,nocb";

/// The most apps one trial names (xnuhost's `MAX_NATIVE_ADRENO_APPS`).
const MAX_APPS: usize = 8;

/// `/Applications/NAME.app/NAME` for each name of a comma-separated list of 1 to [`MAX_APPS`] distinct names, each
/// 1 to 64 ASCII letters, digits, `-` or `_`; `None` for any other list.
fn app_programs(apps: &[u8]) -> Option<Vec<Box<[u8]>>> {
    let names: Vec<&[u8]> = apps.split(|&b| b == b',').collect();
    let valid = |i: usize, app: &[u8]| {
        (1..=64).contains(&app.len())
            && app.iter().all(|b| b.is_ascii_alphanumeric() || [b'-', b'_'].contains(b))
            && !names[..i].contains(&app)
    };
    if names.len() > MAX_APPS || !names.iter().enumerate().all(|(i, app)| valid(i, *app)) {
        return None;
    }
    Some(names.iter().map(|app| [b"/Applications/", *app, b".app/", *app].concat().into_boxed_slice()).collect())
}

/// The compositor's program, served too when xnuhost passes `--native-adreno-compositor`
/// (`ikernel-native-adreno-compositor=1`, with the compositor Metal plug-in staged).
const COMPOSITOR: &[u8] = b"/usr/libexec/backboardd";

/// The programs one session serves: the apps, and with `compositor` backboardd after them.
fn served_programs(apps: &[u8], compositor: bool) -> Option<Vec<Box<[u8]>>> {
    let mut programs = app_programs(apps)?;
    if compositor {
        programs.push(COMPOSITOR.into());
    }
    Some(programs)
}

/// `ikernel-native-adreno-apps=*`: NativeMetal V2 for every program, the whole session on the GPU without Reims.
const ALL_APPS: &[u8] = b"*";
/// Never served by `*`: they never draw, and launchd forks and xpcproxy execs all day (enter_image keeps the client
/// mutex out of those paths).
const NEVER_SERVED: [&[u8]; 2] = [b"/sbin/launchd", b"/usr/libexec/xpcproxy"];

/// The programs one session serves and whether it serves all of them. `*` alone serves every program but
/// backboardd, which stays the compositor switch's (`--native-adreno-compositor`) as with a list.
fn served(apps: &[u8], compositor: bool) -> Option<(Vec<Box<[u8]>>, bool)> {
    if apps == ALL_APPS {
        return Some((if compositor { vec![COMPOSITOR.into()] } else { Vec::new() }, true));
    }
    Some((served_programs(apps, compositor)?, false))
}

impl Config {
    fn serves(&self, exe: &[u8]) -> bool {
        self.programs.iter().any(|program| exe == &**program)
            || self.serves_by_name(exe)
            || (self.all && exe != COMPOSITOR && !NEVER_SERVED.contains(&exe))
    }

    /// A listed name also serves any other program of that file name: an app extension or a daemon (the wallpaper,
    /// `MercuryPosterExtension`, lives in an `.appex`, not under /Applications). Never backboardd, launchd or xpcproxy.
    fn serves_by_name(&self, exe: &[u8]) -> bool {
        let Some(file) = exe.rsplit(|&b| b == b'/').next() else { return false };
        exe != COMPOSITOR
            && !NEVER_SERVED.contains(&exe)
            && self.programs.iter().any(|program| {
                program.starts_with(b"/Applications/") && program.rsplit(|&b| b == b'/').next() == Some(file)
            })
    }
}

pub fn configure(apps: &CStr, socket: &CStr, compositor: bool) -> bool {
    let Some((programs, all)) = served(apps.to_bytes(), compositor) else { return false };
    if socket.to_bytes().len() < 2 || socket.to_bytes().len() >= 108 || !matches!(socket.to_bytes()[0], b'/' | b'@') {
        return false;
    }
    CONFIG.set(Config { programs, all, socket: socket.to_owned() }).is_ok()
}

pub fn enabled() -> bool {
    ACTIVE_IMAGE.load(Ordering::Acquire)
}

pub fn enabled_for(exe: &CStr) -> bool {
    if !CONFIG.get().is_some_and(|config| config.serves(exe.to_bytes())) {
        return false;
    }
    let root = Path::new(std::ffi::OsStr::from_bytes(path::root().to_bytes()));
    let ext = root.join("System/Library/Extensions");
    ext.join("NativeAdrenoMetal.bundle/Info.plist").is_file()
        && ext.join("NativeAdrenoMetal.publish").is_file()
        && ext.join("NativeAdrenoMetal.clients").is_file()
}

pub fn record_marker(marker: u16) {
    let bit = match marker {
        0x6800 => 1,
        0x6801 => 2,
        0x6802 => 4,
        0x6803 => 8,
        0x68f1 => 16,
        0x68f2 => 32,
        0x68d0 => 64,
        0x68df => 128,
        _ => return,
    };
    if MARKERS.fetch_or(bit, Ordering::Relaxed) & bit == 0 {
        match marker {
            0x68d0 => logf!("ikernel: Calculator NativeAdreno IOSurface test: GPU blit and CPU readback passed"),
            0x68df => logf!("ikernel: Calculator NativeAdreno IOSurface test failed"),
            _ => logf!("ikernel: NativeAdreno Metal marker %#x", marker as libc::c_uint),
        }
    }
}

fn report_surface_event(bit: u32, phase: &CStr, status: i32) {
    if SURFACE_EVENTS.fetch_or(bit, Ordering::Relaxed) & bit == 0 {
        logf!("ikernel: NativeAdreno IOSurface %s (status %#x)", phase.as_ptr(), status as u32);
    }
}

/// Logs the first refusal of each kind in each program: which program, where and with which host protection.
fn report_refusal(why: memobj::GpuRefusal, address: u64, len: u64, prot: libc::c_int) {
    let bit = 1 << (16 + why as u32);
    if SURFACE_EVENTS.fetch_or(bit, Ordering::Relaxed) & bit == 0 {
        // SAFETY: written only by exec_image, before any thread of the new image runs.
        let exe = unsafe { &*crate::g_exe_path.get() };
        let end = exe.iter().position(|&b| b == 0).unwrap_or(exe.len());
        let base = exe[..end].iter().rposition(|&b| b == b'/').map_or(0, |i| i + 1);
        logf!(
            "ikernel: NativeAdreno guest buffer refused in %.*s: %s at %#llx+%#llx (host prot %d)",
            (end - base) as libc::c_int,
            exe[base..].as_ptr(),
            why.name().as_ptr(),
            address as libc::c_ulonglong,
            len as libc::c_ulonglong,
            prot,
        );
    }
}

#[derive(Default)]
struct Clients {
    next: u64,
    clients: BTreeMap<u64, Client>,
}

struct Client {
    fd: OwnedFd,
    healthy: bool,
    client: u64,
    key: u64,
    // Token -> allocation length. A guest may unmap a lease and then map it again.
    leases: BTreeMap<u32, u64>,
    mappings: BTreeMap<u32, (u64, u64)>,
    imports: BTreeMap<u64, SurfaceImport>,
    /// The wait channel: Method 6 runs on it without CLIENTS held, so the client's other threads go on.
    waits: Option<Arc<Mutex<OwnedFd>>>,
    /// Submissions that wrote IOSurfaces, oldest first: Reims is told once each one's fence has retired.
    handoffs: VecDeque<Handoff>,
    /// One thread at a time completes handoffs, so a thread that finds its fence's handoffs taken waits until they
    /// are done. Taken before CLIENTS, never while it is held.
    handing: Arc<Mutex<()>>,
}

/// The surfaces a submission wrote, handed to Reims once its fence retires.
struct Handoff {
    fence: u64,
    writers: Vec<u32>,
}

struct SurfaceImport {
    pixels: Backing,
    permissions: u32,
}

/// What a host import maps: an IOSurface's pixels, which Reims may draw (a submission that uses them locks the
/// surface), or the task's own memory in a file at an offset (`newBufferWithBytesNoCopy`: a Mach memory entry's
/// file, or private memory moved into a memory file; the guest's CPU and the GPU share its pages, so no lock and no
/// wait).
enum Backing {
    Surface(iosurface::NativePixels),
    Memory(OwnedFd, u64),
}

impl Backing {
    fn surface(&self) -> Option<u32> {
        match self {
            Backing::Surface(pixels) => Some(pixels.id),
            Backing::Memory(..) => None,
        }
    }

    fn release(self) {
        if let Backing::Surface(pixels) = self {
            pixels.release();
        }
    }
}

fn clients() -> MutexGuard<'static, Clients> {
    CLIENTS.lock().unwrap_or_else(|e| e.into_inner())
}

pub struct ForkGuard(MutexGuard<'static, Clients>);

pub fn before_fork() -> Option<ForkGuard> {
    enabled().then(|| ForkGuard(clients()))
}

pub fn after_fork(guard: Option<ForkGuard>, child: bool) {
    if let Some(ForkGuard(mut state)) = guard {
        if child {
            // The Linux child inherits shared Mach VM mappings. Its IOKit connection
            // and socket belong to the parent, so release its copies of the fds only.
            state.clients.clear();
        }
    }
}

pub fn enter_image(exe: &CStr) {
    // Only the opted-in image can have acquired connections. Keep the mutex
    // out of launchd and the compositor's fork and exec paths.
    if ACTIVE_IMAGE.swap(false, Ordering::AcqRel) {
        MARKERS.store(0, Ordering::Relaxed);
        FIRST_SURFACE_WRITE.store(false, Ordering::Relaxed);
        SURFACE_EVENTS.store(0, Ordering::Relaxed);
        // The exec loader resets the entire guest VM after disconnecting.
        let mut state = clients();
        for (_, c) in core::mem::take(&mut state.clients) {
            c.drain();
        }
    }
    ACTIVE_IMAGE.store(enabled_for(exe), Ordering::Release);
    IN_COMPOSITOR.store(exe.to_bytes() == COMPOSITOR, Ordering::Release);
}

pub fn open() -> Result<u64, i32> {
    if !enabled() {
        return Err(NOT_OPEN);
    }
    let config = CONFIG.get().ok_or(NOT_OPEN)?;
    // Keep fork from copying an fd between socket creation and registration.
    let mut state = clients();
    // SAFETY: A fresh, owned local Unix socket. No guest file table entry is made.
    let fd = unsafe { libc::socket(libc::AF_UNIX, libc::SOCK_SEQPACKET | libc::SOCK_CLOEXEC, 0) };
    if fd < 0 {
        return Err(IPC_ERROR);
    }
    // SAFETY: socket returned a fresh descriptor.
    let fd = unsafe { OwnedFd::from_raw_fd(fd) };
    set_timeouts(&fd)?;
    connect_host(fd.as_raw_fd(), &config.socket).map_err(|_| IPC_ERROR)?;
    let mut c = Client {
        fd,
        healthy: true,
        client: 0,
        key: 0,
        leases: BTreeMap::new(),
        mappings: BTreeMap::new(),
        imports: BTreeMap::new(),
        waits: None,
        handoffs: VecDeque::new(),
        handing: Arc::new(Mutex::new(())),
    };
    let (reply, _, _) = c.call(gpulink::kOpen, 0, &[], 0, false)?;
    if reply.client == 0 {
        return Err(IPC_ERROR);
    }
    c.client = reply.client;
    c.key = reply.key;
    c.waits = c.open_wait_channel();
    let id = state.next;
    state.next = id.checked_add(1).ok_or(IPC_ERROR)?;
    state.clients.insert(id, c);
    logf!("ikernel: NativeAdreno IOKit connection opened");
    Ok(id)
}

/// A 3 s limit on each send and receive: the host caps a KGSL wait at 2 s.
fn set_timeouts(fd: &OwnedFd) -> Result<(), i32> {
    let timeout = libc::timeval { tv_sec: 3, tv_usec: 0 };
    for opt in [libc::SO_RCVTIMEO, libc::SO_SNDTIMEO] {
        // SAFETY: setsockopt reads this stack value during the call.
        if unsafe {
            libc::setsockopt(
                fd.as_raw_fd(),
                libc::SOL_SOCKET,
                opt,
                (&timeout as *const libc::timeval).cast(),
                core::mem::size_of_val(&timeout) as libc::socklen_t,
            )
        } != 0
        {
            return Err(IPC_ERROR);
        }
    }
    Ok(())
}

/// Method 6 on a client's wait channel, with CLIENTS free: `IPC_ERROR` when the channel broke (it is shut down
/// then, so a late reply cannot be read as the next one's).
fn wait_on_channel(channel: &Mutex<OwnedFd>, client: u64, key: u64, input: &[u8]) -> Result<(), i32> {
    let fd = channel.lock().unwrap_or_else(PoisonError::into_inner);
    let req = gpulink::Request {
        magic: gpulink::kMagic,
        op: gpulink::kMethod,
        client,
        key,
        selector: WAIT_FENCE,
        struct_in_size: input.len() as u32,
        ..Default::default()
    };
    let mut reply = gpulink::Reply::default();
    let mut output = Vec::new();
    if !exchange_with_fd(fd.as_raw_fd(), &req, input.as_ptr().cast(), &mut reply, &mut output, None, None)
        || !output.is_empty()
        || reply.scalars_out != 0
    {
        // SAFETY: The channel's fd is open while its lock is held.
        unsafe { libc::shutdown(fd.as_raw_fd(), libc::SHUT_RDWR) };
        return Err(IPC_ERROR);
    }
    if reply.result != 0 {
        return Err(reply.result);
    }
    Ok(())
}

/// A client's wait channel, its client ID and its key.
type Channel = (Arc<Mutex<OwnedFd>>, u64, u64);

impl Client {
    fn channel(&self) -> Option<Channel> {
        self.waits.clone().map(|waits| (waits, self.client, self.key))
    }

    /// The pending handoffs up to `fence`, oldest first, taken off the queue.
    fn take_handoffs_through(&mut self, fence: u64) -> Vec<Handoff> {
        let n = self.handoffs.iter().take_while(|h| h.fence <= fence).count();
        self.handoffs.drain(..n).collect()
    }
}

/// Method 6 on client `id`'s main socket (CLIENTS held for the call only), where it has no wait channel or the
/// channel broke; a broken channel is dropped.
fn wait_on_main(id: u64, input: &[u8], channel_broke: bool) -> Result<(), i32> {
    let mut state = clients();
    let c = state.clients.get_mut(&id).ok_or(NOT_OPEN)?;
    if channel_broke && c.waits.take().is_some() {
        report_surface_event(1 << 10, c"wait channel closed", IPC_ERROR);
    }
    c.call(gpulink::kMethod, WAIT_FENCE, input, 0, false).map(|_| ())
}

/// Method 6 for client `id`: on its wait channel, with no lock of this process held, so its other threads go on.
fn wait_any(id: u64, channel: Option<&Channel>, input: &[u8]) -> Result<(), i32> {
    match channel.map(|(waits, client, key)| wait_on_channel(waits, *client, *key, input)) {
        Some(Err(IPC_ERROR)) => wait_on_main(id, input, true),
        Some(result) => result,
        None => wait_on_main(id, input, false),
    }
}

/// Has Reims read again the surfaces these submissions wrote, each once its fence retired. Runs with no
/// NativeAdreno lock held: the fence waits and Reims' surface locks never wait behind, or hold up, the client's
/// other calls. A failed wait (a GPU fault, a timeout) drops that handoff and is returned after the rest.
/// `retired` is a fence the caller saw retire (0 for none). A client's fences retire in order (the same order
/// `take_handoffs_through` relies on), so a handoff at or before it is handed over with no wait of its own.
fn complete_handoffs(id: u64, channel: Option<Channel>, handoffs: Vec<Handoff>, retired: u64) -> Result<(), i32> {
    let mut result = Ok(());
    for handoff in handoffs {
        if handoff.fence <= retired {
            hand_to_reims(handoff.writers, &mut result);
            continue;
        }
        let mut wait = [0u8; 16];
        wait[..8].copy_from_slice(&handoff.fence.to_le_bytes());
        wait[8..].copy_from_slice(&HANDOFF_WAIT_NS.to_le_bytes());
        if let Err(status) = wait_any(id, channel.as_ref(), &wait) {
            report_surface_event(1 << 7, c"fence wait failed", status);
            result = Err(status);
            continue;
        }
        hand_to_reims(handoff.writers, &mut result);
    }
    result
}

/// Has Reims read again the surfaces one retired submission wrote; a failure is kept in `result`.
fn hand_to_reims(writers: Vec<u32>, result: &mut Result<(), i32>) {
    let status = gpu::surface_lock_batch(writers, false);
    if status != 0 {
        report_surface_event(1 << 8, c"compositor handoff failed", status);
        *result = Err(status);
    } else if !FIRST_SURFACE_WRITE.swap(true, Ordering::Relaxed) {
        logf!("ikernel: NativeAdreno retired a submission with a writable IOSurface mapping");
    }
}

/// The guest's Method 6. On the wait channel the GPU wait holds no lock of this process, so the client's submits
/// from other threads go on. Then the surfaces of submissions up to the fence are handed to Reims, before the guest
/// learns the fence retired: CoreAnimation's swap waits for the events V2 signals after this, so a frame is handed
/// over before it can be presented.
/// The client and fence of the last submission that may write `surface` (see [`LAST_WRITES`]).
pub fn last_write(surface: u32) -> Option<(u64, u64)> {
    LAST_WRITES.lock().unwrap_or_else(PoisonError::into_inner).get(&surface).copied()
}

/// `NM_V2_PANEL_UBWC=1` among the guest variables (`ikernel-native-metal-env`; the GPU host takes that one layout
/// while its panel ring runs): V2 compresses the Tab S9 framebuffer in place (UBWC 4), which the panel copy reads.
/// iKernel answers `hw.unixnu_dpu_ubwc_scanout` 2 and makes the framebuffer surfaces [`PANEL_UBWC_EXTRA`] larger.
/// Opt-in while it is measured.
/// [`panel_ubwc`] in the compositor only. The display framebuffers are backboardd's; a surface of the same shape made
/// by another process (a screenshot's, which the CPU reads as rows) must stay linear: sized for the compressed layout,
/// V2 in backboardd compressed it in place too, and portrait screenshots came out as compressed bytes read as rows
/// (the Tab S9, pulls-p18-default, 2026-12-24).
pub fn panel_ubwc_here() -> bool {
    panel_ubwc() && IN_COMPOSITOR.load(Ordering::Acquire)
}

pub fn panel_ubwc() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let n = crate::proc::g_nguest_env.load(Ordering::Relaxed).clamp(0, 16) as usize;
        // SAFETY: main.rs fills the table before the first program runs and never changes it after.
        let env = unsafe { &*crate::proc::g_guest_env.get() };
        env[..n].iter().filter(|p| !p.is_null()).any(|&p| {
            // SAFETY: each entry is a NUL-terminated argument string that lives as long as the process.
            unsafe { core::ffi::CStr::from_ptr(p) }.to_bytes() == b"NM_V2_PANEL_UBWC=1"
        })
    })
}

/// What V2's in-place UBWC 4 layout of a 1600x2560 BGRA8 surface needs beyond the linear rows: its flags (V2's
/// `nm_a740_compute_ubwc4_layout`; the GPU host's `rotblit_words::UBWC_PIXELS`).
pub const PANEL_UBWC_EXTRA: u64 = 81920;

/// The GPU host's Method 22, for iKernel's own use at a swap (refused from iOS's clients in [`method`]).
const PANEL_COPY: u32 = 22;
const UNSUPPORTED: i32 = 0xe000_02c7_u32 as i32;
/// Off once the host answered it has no panel copy (or `IKERNEL_PANEL_COPY=0`).
static PANEL_COPY_OFF: AtomicBool = AtomicBool::new(false);

/// At SwapEnd, on the compositor's thread before its next frame is submitted: has the GPU host copy `surface` (an
/// iOS display framebuffer the V2 compositor drew) to the panel on the KGSL context of its last write, right behind
/// that frame. Returns the client and the copy's fence: the surface may be drawn again once it retired, and the
/// panel shows the frame by then. `None`: shown the old way (no write of NativeAdreno's, no panel copy on the host,
/// no free panel buffer, the display off).
pub fn panel_copy(surface: u32, swap_ns: u64) -> Option<(u64, u64)> {
    if PANEL_COPY_OFF.load(Ordering::Relaxed) {
        return None;
    }
    if std::env::var_os("IKERNEL_PANEL_COPY").as_deref() == Some("0".as_ref()) {
        PANEL_COPY_OFF.store(true, Ordering::Relaxed);
        return None;
    }
    let (id, after) = last_write(surface)?;
    let mut state = clients();
    let c = state.clients.get_mut(&id)?;
    let handle = c.imports.iter().find_map(|(&h, s)| (s.pixels.surface() == Some(surface)).then_some(h))?;
    let mut body = [0u8; 24];
    body[..8].copy_from_slice(&handle.to_le_bytes());
    body[8..16].copy_from_slice(&after.to_le_bytes());
    body[16..].copy_from_slice(&swap_ns.to_le_bytes());
    match c.call(gpulink::kMethod, PANEL_COPY, &body, 8, false) {
        Ok((_, out, _)) => {
            let fence = u64::from_le_bytes(out.get(..8)?.try_into().ok()?);
            (fence != 0).then_some((id, fence))
        }
        Err(UNSUPPORTED) => {
            PANEL_COPY_OFF.store(true, Ordering::Relaxed);
            logf!("ikernel: the GPU host has no panel copy: frames go to the panel the old way");
            None
        }
        Err(_) => None,
    }
}

/// Waits up to `timeout_ns` for client `id`'s `fence` (from [`last_write`]). True once it retired, or when the client
/// is gone (its work then went with it).
pub fn wait_write(id: u64, fence: u64, timeout_ns: u64) -> bool {
    let mut input = [0u8; 16];
    input[..8].copy_from_slice(&fence.to_le_bytes());
    input[8..].copy_from_slice(&timeout_ns.to_le_bytes());
    match wait_fence(id, &input) {
        Ok(_) | Err(NOT_OPEN) => true,
        Err(_) => false,
    }
}

fn wait_fence(id: u64, input: &[u8]) -> Result<Vec<u8>, i32> {
    let fence = u64::from_le_bytes(input.get(..8).ok_or(BAD_ARGUMENT)?.try_into().unwrap());
    if input.len() != 16 {
        return Err(BAD_ARGUMENT);
    }
    let channel = clients().clients.get(&id).ok_or(NOT_OPEN)?.channel();
    wait_any(id, channel.as_ref(), input)?;
    // `fence` retired, so its handoffs need no wait each. Before, every submit that wrote a surface cost a second
    // Method 6 round trip here: backboardd made 1034 fence waits for 518 submits in 10 s (loop-tabletrt).
    hand_off_through(id, fence, fence)?;
    Ok(Vec::new())
}

/// Completes client `id`'s handoffs up to `fence` in its handoff turn, without CLIENTS held while it waits. Those at
/// or before `retired` (a fence the caller saw retire, or 0) are handed over without a wait.
fn hand_off_through(id: u64, fence: u64, retired: u64) -> Result<(), i32> {
    let handing = clients().clients.get(&id).ok_or(NOT_OPEN)?.handing.clone();
    let _turn = handing.lock().unwrap_or_else(PoisonError::into_inner);
    let (channel, handoffs) = {
        let mut state = clients();
        let c = state.clients.get_mut(&id).ok_or(NOT_OPEN)?;
        (c.channel(), c.take_handoffs_through(fence))
    };
    complete_handoffs(id, channel, handoffs, retired)
}

pub fn close(id: u64) {
    LAST_WRITES.lock().unwrap_or_else(PoisonError::into_inner).retain(|_, &mut (client, _)| client != id);
    if let Some(c) = clients().clients.remove(&id) {
        let c = c.drain();
        for (_, (addr, bytes)) in c.mappings {
            vm::release(addr, bytes);
        }
    }
}

impl Client {
    /// The wait channel (a socket pair whose far end the host serves), where the host has operation 18.
    fn open_wait_channel(&mut self) -> Option<Arc<Mutex<OwnedFd>>> {
        let mut pair = [-1; 2];
        // SAFETY: socketpair fills the two-slot array.
        if unsafe { libc::socketpair(libc::AF_UNIX, libc::SOCK_SEQPACKET | libc::SOCK_CLOEXEC, 0, pair.as_mut_ptr()) }
            != 0
        {
            return None;
        }
        // SAFETY: Both are fresh, owned descriptors.
        let [ours, theirs] = pair.map(|fd| unsafe { OwnedFd::from_raw_fd(fd) });
        set_timeouts(&ours).ok()?;
        self.call_with_fd(WAIT_CHANNEL, 0, &[], 0, false, Some(theirs.as_raw_fd())).ok()?;
        Some(Arc::new(Mutex::new(ours)))
    }

    /// Under CLIENTS, where the client is going (its close, a freed import): waits for the oldest pending
    /// submission's fence on the main socket, then has Reims read its written surfaces again. A failed wait drops
    /// the handoff.
    fn hand_off_oldest(&mut self) -> Result<(), i32> {
        let Some(handoff) = self.handoffs.pop_front() else { return Ok(()) };
        let mut wait = [0u8; 16];
        wait[..8].copy_from_slice(&handoff.fence.to_le_bytes());
        wait[8..].copy_from_slice(&HANDOFF_WAIT_NS.to_le_bytes());
        self.call(gpulink::kMethod, WAIT_FENCE, &wait, 0, false)
            .inspect_err(|&status| report_surface_event(1 << 7, c"fence wait failed", status))?;
        let status = gpu::surface_lock_batch(handoff.writers, false);
        if status != 0 {
            report_surface_event(1 << 8, c"compositor handoff failed", status);
            return Err(status);
        }
        if !FIRST_SURFACE_WRITE.swap(true, Ordering::Relaxed) {
            logf!("ikernel: NativeAdreno retired a submission with a writable IOSurface mapping");
        }
        Ok(())
    }

    fn drain(mut self) -> Self {
        while !self.handoffs.is_empty() {
            let _ = self.hand_off_oldest();
        }
        if !self.imports.is_empty() && self.call(DRAIN, 0, &[], 0, false).is_ok() {
            for (_, import) in core::mem::take(&mut self.imports) {
                import.pixels.release();
            }
        }
        // No ACK means the host could still be using these pages. Closing the
        // descriptors without releasing the table references quarantines the
        // ranges until the session ends, including the SIGKILL case.
        self
    }

    fn call(
        &mut self,
        op: u32,
        selector: u32,
        body: &[u8],
        out_max: u64,
        with_fd: bool,
    ) -> Result<(gpulink::Reply, Vec<u8>, Option<OwnedFd>), i32> {
        self.call_with_fd(op, selector, body, out_max, with_fd, None)
    }

    fn call_with_fd(
        &mut self,
        op: u32,
        selector: u32,
        body: &[u8],
        out_max: u64,
        with_fd: bool,
        send_fd: Option<libc::c_int>,
    ) -> Result<(gpulink::Reply, Vec<u8>, Option<OwnedFd>), i32> {
        if !self.healthy {
            return Err(NOT_OPEN);
        }
        let req = gpulink::Request {
            magic: gpulink::kMagic,
            op,
            client: self.client,
            key: self.key,
            selector,
            struct_in_size: body.len() as u32,
            struct_out_max: out_max,
            ..Default::default()
        };
        let mut reply = gpulink::Reply::default();
        let mut output = Vec::new();
        let mut fd = -1;
        let ok = exchange_with_fd(
            self.fd.as_raw_fd(),
            &req,
            body.as_ptr().cast(),
            &mut reply,
            &mut output,
            with_fd.then_some(&mut fd),
            send_fd,
        );
        // SAFETY: exchange yields ownership of the received fd (or leaves -1).
        let fd = (fd >= 0).then(|| unsafe { OwnedFd::from_raw_fd(fd) });
        if !ok || output.len() as u64 > out_max || reply.scalars_out != 0 {
            self.healthy = false;
            // SAFETY: The client owns this fd. A timed-out exchange may still have a late reply,
            // so close both directions to prevent the next caller from consuming that reply.
            unsafe { libc::shutdown(self.fd.as_raw_fd(), libc::SHUT_RDWR) };
            return Err(IPC_ERROR);
        }
        if reply.result != 0 {
            return Err(reply.result);
        }
        Ok((reply, output, fd))
    }
}

fn untunnel(selector: u32, input: &[u8]) -> Result<(u32, &[u8]), i32> {
    if input.starts_with(&TUNNEL_MAGIC.to_le_bytes()) {
        let inner = input.get(4..8).ok_or(BAD_ARGUMENT)?;
        return Ok((u32::from_le_bytes(inner.try_into().unwrap()), &input[8..]));
    }
    Ok((selector, input))
}

pub fn method(id: u64, selector: u32, input: &[u8], out_max: u64) -> Result<Vec<u8>, i32> {
    if input.len() > MAX_BODY || out_max > MAX_BODY as u64 {
        return Err(BAD_ARGUMENT);
    }
    let (selector, input) = untunnel(selector, input)?;
    if selector == PANEL_COPY {
        // iKernel's own, at a swap: an app must not put its buffers on the panel.
        return Err(BAD_ARGUMENT);
    }
    if selector == BO_IMPORT {
        return import_surface(id, input, out_max);
    }
    if selector == WAIT_FENCE {
        return wait_fence(id, input);
    }
    let mut state = clients();
    let c = state.clients.get_mut(&id).ok_or(NOT_OPEN)?;
    if selector == u32::MAX {
        return if input.is_empty() && out_max == 0 { Ok(Vec::new()) } else { Err(BAD_ARGUMENT) };
    }
    if selector == CPU_UNMAP {
        if input.len() != 16 {
            return Err(BAD_ARGUMENT);
        }
        let token = u32::from_le_bytes(input[8..12].try_into().unwrap());
        if c.mappings.contains_key(&token) {
            return Err(BAD_ARGUMENT);
        }
    }
    // The guest Metal bridge can sample any mapped backing during a legacy
    // submit. Drain the Reims producers before entering KGSL. Reims learns that
    // KGSL wrote its imported pixels once the submission's fence retires: when
    // the guest waits for it (before the guest learns it retired), or when more
    // than MAX_HANDOFFS submissions are pending. The submit itself returns at
    // once, so the guest encodes the next frame while this one runs.
    let surfaces = if matches!(selector, 5 | 19 | 21) {
        c.imports.values().filter(|s| s.permissions != 0).fold(BTreeMap::new(), |mut ids, s| {
            if let Some(id) = s.pixels.surface() {
                *ids.entry(id).or_insert(0) |= s.permissions;
            }
            ids
        })
    } else {
        BTreeMap::new()
    };
    // Only surfaces Reims may hold have producers to wait for or a device copy to refresh; for the rest (with the
    // V2 compositor, most of what backboardd draws) the host's lock is a round trip that finds nothing.
    let mut readers: Vec<u32> = surfaces.keys().copied().collect();
    iosurface::retain_reims_held(&mut readers);
    let status = gpu::surface_lock_batch(readers, true);
    if status != 0 {
        report_surface_event(1 << 4, c"producer wait failed", status);
        return Err(status);
    }
    let (_, output, _) = c.call(gpulink::kMethod, selector, input, out_max, false).inspect_err(|&status| {
        if !surfaces.is_empty() {
            report_surface_event(1 << 5, c"submission failed", status);
        } else if matches!(selector, 5 | 19 | 21) {
            report_surface_event(1 << 6, c"no mapped surface on rejected submission", status);
        }
    })?;
    if matches!(selector, 5 | 19 | 21) {
        let fence = output.get(..8).map_or(0, |b| u64::from_le_bytes(b.try_into().unwrap()));
        if fence != 0 {
            let mut last = LAST_WRITES.lock().unwrap_or_else(PoisonError::into_inner);
            for (&surface, &permissions) in &surfaces {
                if permissions & 2 != 0 {
                    last.insert(surface, (id, fence));
                }
            }
        }
    }
    let mut writers: Vec<u32> =
        surfaces.into_iter().filter_map(|(surface, permissions)| (permissions & 2 != 0).then_some(surface)).collect();
    iosurface::retain_reims_held(&mut writers);
    let mut overflow = None;
    if !writers.is_empty() {
        let fence = u64::from_le_bytes(output.get(..8).ok_or(IPC_ERROR)?.try_into().unwrap());
        c.handoffs.push_back(Handoff { fence, writers });
        let excess = c.handoffs.len().saturating_sub(MAX_HANDOFFS);
        overflow = excess.checked_sub(1).map(|last| c.handoffs[last].fence);
    }
    if matches!(selector, BO_FREE | BO_MAP) {
        let handle = u64::from_le_bytes(input.get(..8).ok_or(BAD_ARGUMENT)?.try_into().unwrap());
        if selector == BO_FREE {
            if let Some(import) = c.imports.remove(&handle) {
                // A freed surface's pending writes reach Reims before its reference goes.
                let id = import.pixels.surface();
                while id.is_some_and(|id| c.handoffs.iter().any(|h| h.writers.contains(&id))) {
                    let _ = c.hand_off_oldest();
                }
                import.pixels.release();
            }
        } else if let Some(import) = c.imports.get_mut(&handle) {
            import.permissions = u32::from_le_bytes(input.get(16..20).ok_or(BAD_ARGUMENT)?.try_into().unwrap());
            if import.permissions & 2 != 0 {
                report_surface_event(1 << 3, c"mapped writable", 0);
            }
        }
    }
    if selector == CPU_MAP {
        if output.len() != 16 {
            return Err(IPC_ERROR);
        }
        let token = u32::from_le_bytes(output[..4].try_into().unwrap());
        let bytes = u64::from_le_bytes(output[8..].try_into().unwrap());
        if token == 0 || bytes == 0 || bytes > MAX_MAP_BYTES || c.leases.contains_key(&token) {
            return Err(IPC_ERROR);
        }
        c.leases.insert(token, bytes);
    } else if selector == CPU_UNMAP {
        let token = u32::from_le_bytes(input[8..12].try_into().unwrap());
        c.leases.remove(&token);
    }
    if let Some(fence) = overflow {
        drop(state);
        hand_off_through(id, fence, 0)?;
    }
    Ok(output)
}

fn import_surface(id: u64, input: &[u8], out_max: u64) -> Result<Vec<u8>, i32> {
    if input.len() != 16 || out_max < 8 {
        return Err(BAD_ARGUMENT);
    }
    let address = u64::from_le_bytes(input[..8].try_into().unwrap());
    let len = u64::from_le_bytes(input[8..].try_into().unwrap());
    if len > MAX_MAP_BYTES {
        return Err(BAD_ARGUMENT);
    }
    // Resolve and pin under the local IOSurface lock before taking CLIENTS.
    // A fork takes those locks in the same order.
    let pixels = match iosurface::native_pixels(address, len) {
        Some(pixels) => Backing::Surface(pixels),
        None => match memobj::gpu_backing(address, len) {
            Ok((file, offset)) => {
                report_surface_event(1 << 9, c"guest memory handed to the GPU as a file", 0);
                Backing::Memory(file, offset)
            }
            Err((why, prot)) => {
                report_surface_event(1, c"guest backing rejected", BAD_ARGUMENT);
                report_refusal(why, address, len, prot);
                return Err(BAD_ARGUMENT);
            }
        },
    };
    let (backing_fd, backing_offset) = match &pixels {
        Backing::Surface(surface) => (surface.fd.as_raw_fd(), surface.offset),
        Backing::Memory(file, offset) => (file.as_raw_fd(), *offset),
    };
    let mut state = clients();
    let Some(c) = state.clients.get_mut(&id) else {
        pixels.release();
        return Err(NOT_OPEN);
    };
    let mut body = [0u8; 16];
    body[..8].copy_from_slice(&backing_offset.to_le_bytes());
    body[8..].copy_from_slice(&len.to_le_bytes());
    let output = match c.call_with_fd(IMPORT_SURFACE, 0, &body, out_max, false, Some(backing_fd)) {
        Ok((_, output, _)) => output,
        Err(e) => {
            report_surface_event(1 << 1, c"host import failed", e);
            if c.healthy {
                pixels.release();
            }
            return Err(e);
        }
    };
    let handle = output.as_slice().try_into().map(u64::from_le_bytes).map_err(|_| IPC_ERROR)?;
    if handle == 0 || c.imports.contains_key(&handle) {
        return Err(IPC_ERROR);
    }
    c.imports.insert(handle, SurfaceImport { pixels, permissions: 0 });
    report_surface_event(1 << 2, c"imported", 0);
    Ok(output)
}

pub fn map_memory(id: u64, token: u32) -> Result<(u64, u64), i32> {
    let mut state = clients();
    let c = state.clients.get_mut(&id).ok_or(NOT_OPEN)?;
    let length = *c.leases.get(&token).ok_or(BAD_ARGUMENT)?;
    if let Some(&map) = c.mappings.get(&token) {
        return Ok(map);
    }
    let (reply, _, fd) = c.call(MAP_MEMORY, token, &[], 0, true)?;
    let fd = fd.ok_or(IPC_ERROR)?;
    let size = vm::round_up(length);
    if reply.map_offset != 0 || reply.map_size != size {
        return Err(IPC_ERROR);
    }
    // SAFETY: fstat initializes the local stat structure for the received descriptor.
    let mut stat = unsafe { core::mem::zeroed::<libc::stat>() };
    if unsafe { libc::fstat(fd.as_raw_fd(), &mut stat) } != 0
        || !matches!(u64::try_from(stat.st_size), Ok(bytes) if bytes >= size)
    {
        return Err(IPC_ERROR);
    }
    let addr = vm::allocate(size, vm::kAllocHint, vm::kPage);
    if addr == 0 {
        return Err(NO_MEMORY);
    }
    // SAFETY: allocate owns the guest range. The host supplies the matching BO's fd.
    let result = unsafe {
        libc::mmap(
            addr as *mut libc::c_void,
            size as usize,
            libc::PROT_READ | libc::PROT_WRITE,
            libc::MAP_FIXED | libc::MAP_SHARED,
            fd.as_raw_fd(),
            0,
        )
    };
    if result == libc::MAP_FAILED {
        vm::release(addr, size);
        return Err(NO_MEMORY);
    }
    c.mappings.insert(token, (addr, size));
    Ok((addr, size))
}

pub fn unmap_memory(id: u64, token: u32, addr: u64) -> Result<(), i32> {
    let mut state = clients();
    let c = state.clients.get_mut(&id).ok_or(NOT_OPEN)?;
    let (base, size) = c.mappings.get(&token).copied().ok_or(BAD_ARGUMENT)?;
    if base != addr {
        return Err(BAD_ARGUMENT);
    }
    vm::release(base, size);
    c.mappings.remove(&token);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ios_clients_cannot_put_buffers_on_the_panel() {
        assert_eq!(method(1, PANEL_COPY, &[0u8; 24], 8), Err(BAD_ARGUMENT));
        let mut tunneled = Vec::from(TUNNEL_MAGIC.to_le_bytes());
        tunneled.extend_from_slice(&PANEL_COPY.to_le_bytes());
        tunneled.extend_from_slice(&[0u8; 24]);
        assert_eq!(method(1, 5, &tunneled, 8), Err(BAD_ARGUMENT));
    }

    #[test]
    fn app_lists_name_application_programs() {
        let programs = app_programs(b"Calculator,MobileNotes").unwrap();
        assert_eq!(&*programs[0], b"/Applications/Calculator.app/Calculator");
        assert_eq!(&*programs[1], b"/Applications/MobileNotes.app/MobileNotes");
        for bad in [&b""[..], b",", b"Calculator,", b"A b", b"../x", b"Notes,Notes", b"a,b,c,d,e,f,g,h,i"] {
            assert!(app_programs(bad).is_none(), "{bad:?}");
        }
        assert_eq!(served_programs(b"Calculator", false).unwrap().len(), 1, "backboardd only when asked");
        let served = served_programs(b"Calculator", true).unwrap();
        assert_eq!(&*served[1], b"/usr/libexec/backboardd");
        assert!(served_programs(b"", true).is_none());
    }

    #[test]
    fn a_star_serves_every_program_and_backboardd_only_as_the_compositor() {
        let socket = CString::new("@test").unwrap();
        let config = |apps: &[u8], compositor| {
            let (programs, all) = served(apps, compositor).unwrap();
            Config { programs, all, socket: socket.clone() }
        };
        let everyone = config(b"*", false);
        for exe in [
            &b"/Applications/Calculator.app/Calculator"[..],
            b"/System/Library/CoreServices/SpringBoard.app/SpringBoard",
        ] {
            assert!(everyone.serves(exe));
        }
        assert!(!everyone.serves(COMPOSITOR), "backboardd needs the compositor switch");
        for exe in NEVER_SERVED {
            assert!(!everyone.serves(exe));
        }
        assert!(config(b"*", true).serves(COMPOSITOR));
        let listed = config(b"Calculator", false);
        assert!(listed.serves(b"/Applications/Calculator.app/Calculator"));
        assert!(!listed.serves(b"/Applications/MobileNotes.app/MobileNotes"));
        // A name also serves any program of that file name (an app extension), never backboardd or launchd.
        let wallpaper = config(b"MercuryPosterExtension,launchd,backboardd", false);
        assert!(wallpaper.serves(b"/System/Library/ExtensionKit/Extensions/MercuryPoster.appex/MercuryPosterExtension"));
        assert!(!wallpaper.serves(b"/System/Library/ExtensionKit/Extensions/Other.appex/OtherExtension"));
        assert!(!wallpaper.serves(b"/sbin/launchd"));
        assert!(!wallpaper.serves(COMPOSITOR));
        // `*` is alone or not at all.
        for bad in [&b"*,Calculator"[..], b"Calculator,*", b"**"] {
            assert!(served(bad, false).is_none(), "{bad:?}");
        }
    }

    #[test]
    fn handoffs_at_or_before_a_retired_fence_are_not_waited_for_again() {
        // No client is open under this id, so a wait fails with NOT_OPEN: only a handoff after `retired` waits.
        let id = u64::MAX;
        let handoffs = |fences: &[u64]| fences.iter().map(|&fence| Handoff { fence, writers: Vec::new() }).collect();
        assert_eq!(complete_handoffs(id, None, handoffs(&[3, 5, 9]), 9), Ok(()));
        assert_eq!(complete_handoffs(id, None, handoffs(&[3, 5, 9]), 5), Err(NOT_OPEN));
        assert_eq!(complete_handoffs(id, None, handoffs(&[3]), 0), Err(NOT_OPEN), "0: every handoff waits");
    }

    #[test]
    fn handoffs_are_taken_in_order_up_to_the_fence() {
        let fd = OwnedFd::from(std::fs::File::open("/dev/null").unwrap());
        let mut c = Client {
            fd,
            healthy: true,
            client: 1,
            key: 2,
            leases: BTreeMap::new(),
            mappings: BTreeMap::new(),
            imports: BTreeMap::new(),
            waits: None,
            handoffs: [3, 5, 9].map(|fence| Handoff { fence, writers: vec![fence as u32] }).into(),
            handing: Arc::new(Mutex::new(())),
        };
        assert!(c.take_handoffs_through(2).is_empty());
        let taken: Vec<u64> = c.take_handoffs_through(5).iter().map(|h| h.fence).collect();
        assert_eq!(taken, [3, 5]);
        assert_eq!(c.handoffs.iter().map(|h| h.fence).collect::<Vec<_>>(), [9]);
        assert!(c.channel().is_none(), "no wait channel: waits go on the main socket");
    }

    #[test]
    fn native_tunnel_unwraps_exactly_once() {
        assert_eq!(untunnel(5, &[1, 2]), Ok((5, &[1, 2][..])));
        let mut inner = TUNNEL_MAGIC.to_le_bytes().to_vec();
        assert_eq!(untunnel(0, &inner), Err(BAD_ARGUMENT));
        inner.extend_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(untunnel(0, &inner), Ok((u32::MAX, &[][..])));
        inner.extend_from_slice(&TUNNEL_MAGIC.to_le_bytes());
        assert_eq!(untunnel(0, &inner), Ok((u32::MAX, &inner[8..])));
    }
}
