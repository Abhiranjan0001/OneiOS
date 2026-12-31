// SPDX-License-Identifier: GPL-3.0-or-later

//! The panel copy: iOS's display framebuffer goes to the panel by a quarter-turn copy the compositor's own KGSL
//! context runs right behind the frame (`NativeAdrenoSession::panel_copy`, `rotblit`), into one of a few linear
//! RGBA8 panel buffers of the host's, which xnuhost flips (`scanout::Scanout`) once the copy's fence signals.
//!
//! KGSL on the Tab S9 cannot preempt, so a copy on any other context (Reims's, for a present) runs behind the
//! compositor's whole next frame, and the compositor gets its framebuffer back a frame late. This ring replaces
//! that copy for the frames iKernel sends here (`METHOD_PANEL_COPY`); everything else goes the way it went.

use std::io;
use std::os::fd::{AsRawFd, BorrowedFd, FromRawFd, OwnedFd, RawFd};
use std::sync::{Arc, Condvar, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use crate::native_adreno_backend::{KgslBackend, NativeAdrenoSession};
use crate::ndk::{Ndk, AHARDWAREBUFFER_FORMAT_R8G8B8A8_UNORM};
use crate::rotblit::{self, Turn};
use crate::rotblit_words as w;
use crate::scanout::{self, Image, Presented, Scanout};
use crate::scanout_window::{BufferSlot, GrallocAllocator, SlotAllocator};

/// Panel buffers: one on the glass, one the next flip takes, one being copied into.
pub const PANEL_BUFFERS: usize = 3;
/// How long a copy waits for a free panel buffer, and for that buffer's release fence.
const TAKE_WAIT: Duration = Duration::from_millis(20);

struct Slot {
    buf: BufferSlot,
    busy: bool,
    /// The display engine's release fence: the next copy into the buffer must not start before it.
    release: Option<OwnedFd>,
    /// The newest frame the display took is this buffer, and the display still holds it: what a snapshot reads.
    shown: bool,
    /// A screen snapshot is reading it: no copy may take it until the read is done.
    pinned: bool,
    /// The fence after which the last copy into the buffer is complete (a copy of its flip's acquire fence).
    written: Option<OwnedFd>,
}

pub struct PanelCopy {
    scanout: Arc<Scanout>,
    alloc: Box<dyn SlotAllocator>,
    slots: Mutex<Vec<Slot>>,
    freed: Condvar,
    turn: Turn,
}

// SAFETY: the buffers' AHardwareBuffer pointers are only freed through `alloc`, under the lock or on drop.
unsafe impl Send for PanelCopy {}
unsafe impl Sync for PanelCopy {}

static PANEL: OnceLock<Arc<PanelCopy>> = OnceLock::new();

/// Makes the ring for a panel of `width`x`height` (the display's), where the copy's words fit it. Once per process.
pub fn install(ndk: &'static Ndk, scanout: Arc<Scanout>, width: u32, height: u32, say: fn(&str)) {
    if (width, height) != (w::DST_WIDTH, w::DST_HEIGHT) {
        say(&format!("the panel copy: no copy for a {width}x{height} panel"));
        return;
    }
    // Three quarters: the panel capture of the third boot showed a quarter turn put the dock on the other side from
    // the old present's (the picture upside down).
    let turn = match std::env::var("IKERNEL_PANEL_COPY_TURN").as_deref() {
        Ok("1") => Turn::Quarter,
        _ => Turn::ThreeQuarters,
    };
    match PanelCopy::new(Box::new(GrallocAllocator { ndk }), scanout, turn) {
        Ok(ring) => {
            say(&format!("the panel copy: {PANEL_BUFFERS} linear RGBA8 panel buffers, turn {turn:?}"));
            let ring = Arc::new(ring);
            if PANEL.set(ring.clone()).is_ok() {
                serve(ring, say);
            }
        }
        Err(e) => say(&format!("the panel copy: no panel buffers ({e})")),
    }
}

impl PanelCopy {
    fn new(alloc: Box<dyn SlotAllocator>, scanout: Arc<Scanout>, turn: Turn) -> Result<Self, String> {
        let mut slots = Vec::with_capacity(PANEL_BUFFERS);
        for _ in 0..PANEL_BUFFERS {
            let buf = match alloc.alloc_slot(
                w::DST_WIDTH,
                w::DST_HEIGHT,
                AHARDWAREBUFFER_FORMAT_R8G8B8A8_UNORM,
                0,
                Some(scanout::DRM_FORMAT_MOD_LINEAR),
            ) {
                Ok(buf) => buf,
                Err(e) => {
                    slots.into_iter().for_each(|s: Slot| alloc.free_slot(s.buf));
                    return Err(e);
                }
            };
            let l = buf.layout;
            let fits = rotblit::fits((w::SRC_WIDTH, w::SRC_HEIGHT, w::SRC_STRIDE), (l.width, l.height, l.stride))
                && l.offset == 0
                && l.modifier == scanout::DRM_FORMAT_MOD_LINEAR;
            if !fits {
                alloc.free_slot(buf);
                slots.into_iter().for_each(|s: Slot| alloc.free_slot(s.buf));
                return Err(format!(
                    "a panel buffer of {}x{} stride {} does not fit the copy",
                    l.width, l.height, l.stride
                ));
            }
            slots.push(Slot { buf, busy: false, release: None, shown: false, pinned: false, written: None });
        }
        Ok(PanelCopy { scanout, alloc, slots: Mutex::new(slots), freed: Condvar::new(), turn })
    }

    /// A free panel buffer to copy into: its index, id and dma-buf (borrowed from the ring). Waits at most
    /// [`TAKE_WAIT`] for one to come back from the display, and for its release fence. `None`: the display holds
    /// them all (the caller shows the frame the old way).
    pub fn take(&self) -> Option<(usize, u64, RawFd)> {
        let deadline = Instant::now() + TAKE_WAIT;
        let mut slots = self.slots.lock().unwrap_or_else(PoisonError::into_inner);
        loop {
            if let Some(i) = slots.iter().position(|s| !s.busy && !s.pinned) {
                let release = slots[i].release.take();
                slots[i].busy = true;
                slots[i].shown = false;
                let (id, dmabuf) = (slots[i].buf.layout.id, slots[i].buf.dmabuf);
                drop(slots);
                if let Some(fence) = release {
                    let left = deadline.saturating_duration_since(Instant::now());
                    if !wait_fence(fence.as_raw_fd(), left) {
                        self.put_back(i, Some(fence));
                        return None;
                    }
                }
                return Some((i, id, dmabuf));
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return None;
            }
            slots = self.freed.wait_timeout(slots, left).unwrap_or_else(PoisonError::into_inner).0;
        }
    }

    /// Hands panel buffer `slot` (from [`Self::take`], copied into) to the display, to flip once `acquire` signals.
    pub fn show(self: &Arc<Self>, slot: usize, acquire: OwnedFd, swap_ns: u64) -> bool {
        let (layout, dmabuf) = {
            let slots = self.slots.lock().unwrap_or_else(PoisonError::into_inner);
            (slots[slot].buf.layout, slots[slot].buf.dmabuf)
        };
        let written = acquire.try_clone().ok();
        let image = Box::new(PanelImage { ring: self.clone(), slot });
        let sent = matches!(self.scanout.present(&layout, dmabuf, Some(acquire), image, swap_ns), Presented::Sent);
        if sent {
            let mut slots = self.slots.lock().unwrap_or_else(PoisonError::into_inner);
            for (i, s) in slots.iter_mut().enumerate() {
                s.shown = i == slot;
            }
            slots[slot].written = written;
        }
        sent
    }

    /// Back to the ring unused, or with the fence after which it may be written again.
    pub fn put_back(&self, slot: usize, release: Option<OwnedFd>) {
        let mut slots = self.slots.lock().unwrap_or_else(PoisonError::into_inner);
        slots[slot].busy = false;
        // Released: a newer frame (this ring's or another present's) is on the glass.
        slots[slot].shown = false;
        slots[slot].release = release;
        drop(slots);
        self.freed.notify_one();
    }

    /// The frame on the glass, when it is one of this ring's: `None` when the display shows another present's (a
    /// Reims frame) or none yet. The buffer stays pinned, out of the copies' reach, while it is read.
    pub fn snapshot(&self) -> Option<io::Result<PanelFrame>> {
        let (slot, layout, dmabuf, written) = {
            let mut slots = self.slots.lock().unwrap_or_else(PoisonError::into_inner);
            let i = slots.iter().position(|s| s.shown && s.busy)?;
            slots[i].pinned = true;
            let s = &slots[i];
            (i, s.buf.layout, s.buf.dmabuf, s.written.as_ref().and_then(|f| f.try_clone().ok()))
        };
        let read = (|| {
            if let Some(fence) = written {
                if !wait_fence(fence.as_raw_fd(), SNAPSHOT_WAIT) {
                    return Err(io::ErrorKind::TimedOut.into());
                }
            }
            read_rgba_as_bgra(dmabuf, layout.width, layout.height, layout.stride)
        })();
        let mut slots = self.slots.lock().unwrap_or_else(PoisonError::into_inner);
        slots[slot].pinned = false;
        drop(slots);
        self.freed.notify_one();
        Some(read.map(|pixels| PanelFrame { width: layout.width, height: layout.height, pixels }))
    }
}

/// How long a snapshot waits for the copy into the buffer on the glass to complete.
const SNAPSHOT_WAIT: Duration = Duration::from_millis(100);

/// One panel frame read for a screen snapshot: BGRA8, `width * 4` bytes a row, in the panel's own orientation.
pub struct PanelFrame {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

/// The ring's frame on the glass, in the display's process (see [`PanelCopy::snapshot`]).
pub fn snapshot() -> Option<io::Result<PanelFrame>> {
    PANEL.get()?.snapshot()
}

const DMA_BUF_SYNC_READ: u64 = 1;
const DMA_BUF_SYNC_START: u64 = 0;
const DMA_BUF_SYNC_END: u64 = 4;
/// `_IOW('b', 0, struct dma_buf_sync)`.
const DMA_BUF_IOCTL_SYNC: libc::c_int = 0x4008_6200;

fn dma_buf_sync(fd: RawFd, flags: u64) {
    let sync = flags;
    // SAFETY: the ioctl reads one u64 (struct dma_buf_sync) for the call's duration.
    unsafe { libc::ioctl(fd, DMA_BUF_IOCTL_SYNC as _, &sync) };
}

/// Maps linear RGBA8 dma-buf `fd` for reading and returns its pixels as packed BGRA8, the snapshot wire's format.
/// The swap runs over row strips on all cores (on demand, never per frame).
fn read_rgba_as_bgra(fd: RawFd, width: u32, height: u32, stride: u32) -> io::Result<Vec<u8>> {
    let (w, h, stride) = (width as usize, height as usize, stride as usize);
    if w == 0 || h == 0 || stride < w * 4 {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let len = stride * h;
    // SAFETY: a read-only shared mapping of the dma-buf, unmapped below; the buffer is at least stride * height.
    let map = unsafe { libc::mmap(std::ptr::null_mut(), len, libc::PROT_READ, libc::MAP_SHARED, fd, 0) };
    if map == libc::MAP_FAILED {
        return Err(io::Error::last_os_error());
    }
    dma_buf_sync(fd, DMA_BUF_SYNC_START | DMA_BUF_SYNC_READ);
    // SAFETY: the mapping is `len` bytes and stays mapped until munmap below.
    let src = unsafe { std::slice::from_raw_parts(map as *const u8, len) };
    let mut out = vec![0u8; w * h * 4];
    rgba_rows_to_bgra(src, stride, &mut out, w);
    dma_buf_sync(fd, DMA_BUF_SYNC_END | DMA_BUF_SYNC_READ);
    // SAFETY: the mapping made above, no longer borrowed.
    unsafe { libc::munmap(map, len) };
    Ok(out)
}

/// Packs rows of `src` (`stride` bytes apart) into `out` (`w * 4` bytes a row), swapping R and B, in strips on all
/// cores.
fn rgba_rows_to_bgra(src: &[u8], stride: usize, out: &mut [u8], w: usize) {
    let row = w * 4;
    let rows = out.len() / row;
    let workers = std::thread::available_parallelism().map_or(4, |n| n.get()).clamp(1, 8);
    let per = rows.div_ceil(workers).max(1);
    std::thread::scope(|scope| {
        for (n, strip) in out.chunks_mut(per * row).enumerate() {
            let first = n * per;
            scope.spawn(move || {
                for (r, dst) in strip.chunks_exact_mut(row).enumerate() {
                    let s = &src[(first + r) * stride..][..row];
                    for (d, p) in dst.chunks_exact_mut(4).zip(s.chunks_exact(4)) {
                        d.copy_from_slice(&[p[2], p[1], p[0], p[3]]);
                    }
                }
            });
        }
    });
}

impl Drop for PanelCopy {
    fn drop(&mut self) {
        let slots = std::mem::take(self.slots.get_mut().unwrap_or_else(PoisonError::into_inner));
        for s in slots {
            self.alloc.free_slot(s.buf);
        }
    }
}

/// A panel buffer the display holds until its RELEASED.
struct PanelImage {
    ring: Arc<PanelCopy>,
    slot: usize,
}

impl Image for PanelImage {
    fn release(self: Box<Self>, fence: RawFd) {
        // SAFETY: `release` takes the fence (-1: none).
        let fence = (fence >= 0).then(|| unsafe { <OwnedFd as std::os::fd::FromRawFd>::from_raw_fd(fence) });
        self.ring.put_back(self.slot, fence);
    }
}

/// Waits for sync_file `fd` to signal, at most `timeout`: true once it has.
fn wait_fence(fd: RawFd, timeout: Duration) -> bool {
    let mut p = libc::pollfd { fd, events: libc::POLLIN, revents: 0 };
    let ms = timeout.as_millis().min(i32::MAX as u128) as i32;
    // SAFETY: one pollfd for the duration of the call.
    let n = unsafe { libc::poll(&mut p, 1, ms) };
    n == 1 && p.revents & libc::POLLIN != 0
}

/// A panel ring as method 22 uses it: [`PanelCopy`] itself in the display's process, or [`Remote`] in a
/// NativeAdreno worker (each client's session runs in a process of its own, the scanout in the display's).
pub trait Ring: Send + Sync {
    /// A free panel buffer, ready to be written: its slot, id and dma-buf.
    fn take_free(&self) -> Option<(usize, u64, OwnedFd)>;
    /// Flips `slot` once `acquire` signals; false: not shown, and the buffer is free again.
    fn flip(&self, slot: usize, acquire: OwnedFd, swap_ns: u64) -> bool;
    /// Back unused.
    fn give_back(&self, slot: usize);
    fn turn(&self) -> Turn;
}

/// Method 22 for `session`: copies client framebuffer `src` (last written by fence `after`) into a free panel buffer
/// on the frame's own KGSL context and flips it once the copy is done. Returns the copy's fence: the client may write
/// `src` again once it retired. On an error nothing was shown (the caller shows the frame the old way).
pub fn copy_and_show<B: KgslBackend>(
    ring: &dyn Ring,
    session: &mut NativeAdrenoSession<B>,
    src: u64,
    after: u64,
    swap_ns: u64,
) -> io::Result<u64> {
    let Some((slot, id, dmabuf)) = ring.take_free() else {
        return Err(io::Error::from(io::ErrorKind::WouldBlock));
    };
    let copied =
        session.panel_buffer(id, dmabuf.as_raw_fd()).and_then(|dst| session.panel_copy(src, after, dst, ring.turn()));
    let (fence, sync) = match copied {
        Ok(done) => done,
        Err(e) => {
            ring.give_back(slot);
            return Err(e);
        }
    };
    if ring.flip(slot, sync, swap_ns) {
        Ok(fence)
    } else {
        // Not on the glass (the display is off or the link restarts): the buffer came back already.
        Err(io::Error::from(io::ErrorKind::NotConnected))
    }
}

impl Ring for Arc<PanelCopy> {
    fn take_free(&self) -> Option<(usize, u64, OwnedFd)> {
        let (slot, id, dmabuf) = PanelCopy::take(self)?;
        // SAFETY: the ring's own dma-buf, open while the ring lives; the duplicate is the caller's.
        match unsafe { BorrowedFd::borrow_raw(dmabuf) }.try_clone_to_owned() {
            Ok(fd) => Some((slot, id, fd)),
            Err(_) => {
                PanelCopy::put_back(self, slot, None);
                None
            }
        }
    }

    fn flip(&self, slot: usize, acquire: OwnedFd, swap_ns: u64) -> bool {
        PanelCopy::show(self, slot, acquire, swap_ns)
    }

    fn give_back(&self, slot: usize) {
        PanelCopy::put_back(self, slot, None);
    }

    fn turn(&self) -> Turn {
        self.turn
    }
}

// ---- the ring across processes ----------------------------------------------------------------------------------
//
// The display's process serves its ring on an abstract SOCK_SEQPACKET socket to other ikernel-gpuhost processes only
// (the peer's executable must be this one). One message each way, 32 bytes: op, slot, id, swap time, result; the
// dma-buf (a TAKE's answer) and the copy's fence (a SHOW) go as SCM_RIGHTS. A worker's buffers still taken when its
// connection goes are given back.

const SOCKET_NAME: &[u8] = b"oneios-panel-copy";
const OP_TAKE: u32 = 1;
const OP_SHOW: u32 = 2;
const OP_PUT: u32 = 3;
const MSG_BYTES: usize = 32;

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
struct Msg {
    op: u32,
    slot: u32,
    id: u64,
    swap_ns: u64,
    /// 0: done; else refused (TAKE: no buffer, SHOW: not shown). A TAKE's answer gives the turn in the high half.
    result: u32,
    turn: u32,
}

impl Msg {
    fn encode(&self) -> [u8; MSG_BYTES] {
        let mut b = [0u8; MSG_BYTES];
        b[0..4].copy_from_slice(&self.op.to_le_bytes());
        b[4..8].copy_from_slice(&self.slot.to_le_bytes());
        b[8..16].copy_from_slice(&self.id.to_le_bytes());
        b[16..24].copy_from_slice(&self.swap_ns.to_le_bytes());
        b[24..28].copy_from_slice(&self.result.to_le_bytes());
        b[28..32].copy_from_slice(&self.turn.to_le_bytes());
        b
    }

    fn decode(b: &[u8]) -> Option<Self> {
        if b.len() != MSG_BYTES {
            return None;
        }
        let u32_at = |o: usize| u32::from_le_bytes(b[o..o + 4].try_into().unwrap());
        let u64_at = |o: usize| u64::from_le_bytes(b[o..o + 8].try_into().unwrap());
        Some(Msg {
            op: u32_at(0),
            slot: u32_at(4),
            id: u64_at(8),
            swap_ns: u64_at(16),
            result: u32_at(24),
            turn: u32_at(28),
        })
    }
}

fn send_msg(sock: RawFd, msg: &Msg, fd: Option<RawFd>) -> bool {
    let bytes = msg.encode();
    let iov = libc::iovec { iov_base: bytes.as_ptr() as *mut _, iov_len: bytes.len() };
    // SAFETY: zeroed msghdr, filled below with stack buffers that outlive the call.
    let mut m: libc::msghdr = unsafe { std::mem::zeroed() };
    m.msg_iov = &iov as *const _ as *mut _;
    m.msg_iovlen = 1;
    let mut control = [0usize; 4];
    if let Some(fd) = fd {
        // SAFETY: the aligned buffer has room for one SCM_RIGHTS header and one fd.
        unsafe {
            m.msg_control = control.as_mut_ptr().cast();
            m.msg_controllen = libc::CMSG_SPACE(size_of::<RawFd>() as _) as _;
            let c = libc::CMSG_FIRSTHDR(&m);
            (*c).cmsg_len = libc::CMSG_LEN(size_of::<RawFd>() as _) as _;
            (*c).cmsg_level = libc::SOL_SOCKET;
            (*c).cmsg_type = libc::SCM_RIGHTS;
            libc::CMSG_DATA(c).cast::<RawFd>().write_unaligned(fd);
        }
    }
    // SAFETY: a connected socket and the message above.
    unsafe { libc::sendmsg(sock, &m, libc::MSG_NOSIGNAL) == MSG_BYTES as isize }
}

/// One message and the fd it carried, if any. `None`: the peer is gone or sent something else.
fn recv_msg(sock: RawFd) -> Option<(Msg, Option<OwnedFd>)> {
    let mut bytes = [0u8; MSG_BYTES + 1];
    let iov = libc::iovec { iov_base: bytes.as_mut_ptr().cast(), iov_len: bytes.len() };
    let mut control = [0usize; 8];
    // SAFETY: zeroed msghdr over stack buffers that outlive the call.
    let mut m: libc::msghdr = unsafe { std::mem::zeroed() };
    m.msg_iov = &iov as *const _ as *mut _;
    m.msg_iovlen = 1;
    m.msg_control = control.as_mut_ptr().cast();
    m.msg_controllen = std::mem::size_of_val(&control) as _;
    // SAFETY: as above.
    let n = unsafe { libc::recvmsg(sock, &mut m, libc::MSG_CMSG_CLOEXEC) };
    let mut fds = Vec::new();
    // SAFETY: walking the control messages the kernel wrote; each SCM_RIGHTS fd is now ours.
    unsafe {
        let mut c = libc::CMSG_FIRSTHDR(&m);
        while !c.is_null() {
            if (*c).cmsg_level == libc::SOL_SOCKET && (*c).cmsg_type == libc::SCM_RIGHTS {
                let count = ((*c).cmsg_len as usize - libc::CMSG_LEN(0) as usize) / size_of::<RawFd>();
                for i in 0..count {
                    let fd = libc::CMSG_DATA(c).cast::<RawFd>().add(i).read_unaligned();
                    fds.push(OwnedFd::from_raw_fd(fd));
                }
            }
            c = libc::CMSG_NXTHDR(&m, c);
        }
    }
    if n != MSG_BYTES as isize || m.msg_flags & (libc::MSG_TRUNC | libc::MSG_CTRUNC) != 0 || fds.len() > 1 {
        return None;
    }
    Some((Msg::decode(&bytes[..MSG_BYTES])?, fds.pop()))
}

fn abstract_addr() -> (libc::sockaddr_un, libc::socklen_t) {
    // SAFETY: a zeroed sockaddr_un is valid.
    let mut a: libc::sockaddr_un = unsafe { std::mem::zeroed() };
    a.sun_family = libc::AF_UNIX as _;
    for (i, &b) in SOCKET_NAME.iter().enumerate() {
        a.sun_path[i + 1] = b as _;
    }
    let len = std::mem::size_of::<libc::sa_family_t>() + 1 + SOCKET_NAME.len();
    (a, len as libc::socklen_t)
}

fn seqpacket() -> io::Result<OwnedFd> {
    // SAFETY: plain socket(2).
    let fd = unsafe { libc::socket(libc::AF_UNIX, libc::SOCK_SEQPACKET | libc::SOCK_CLOEXEC, 0) };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: just made.
    Ok(unsafe { OwnedFd::from_raw_fd(fd) })
}

/// True when the peer of `sock` runs this very executable (another ikernel-gpuhost process).
fn peer_is_gpuhost(sock: RawFd) -> bool {
    // SAFETY: a zeroed ucred is valid.
    let mut cred: libc::ucred = unsafe { std::mem::zeroed() };
    let mut len = size_of::<libc::ucred>() as libc::socklen_t;
    // SAFETY: SO_PEERCRED into the ucred above.
    let ok = unsafe {
        libc::getsockopt(sock, libc::SOL_SOCKET, libc::SO_PEERCRED, (&mut cred as *mut libc::ucred).cast(), &mut len)
    } == 0;
    let mine = std::fs::read_link("/proc/self/exe");
    let theirs = std::fs::read_link(format!("/proc/{}/exe", cred.pid));
    ok && cred.pid > 0 && matches!((mine, theirs), (Ok(a), Ok(b)) if a == b)
}

/// Serves `ring` to other ikernel-gpuhost processes (the display's process, once its ring is made).
fn serve(ring: Arc<PanelCopy>, say: fn(&str)) {
    let listener = match seqpacket().and_then(|fd| {
        let (a, len) = abstract_addr();
        // SAFETY: bind and listen on a fresh socket with the address above.
        let ok = unsafe {
            libc::bind(fd.as_raw_fd(), (&a as *const libc::sockaddr_un).cast(), len) == 0
                && libc::listen(fd.as_raw_fd(), 8) == 0
        };
        if ok {
            Ok(fd)
        } else {
            Err(io::Error::last_os_error())
        }
    }) {
        Ok(fd) => fd,
        Err(e) => {
            say(&format!("the panel copy: no socket for the NativeAdreno workers ({e})"));
            return;
        }
    };
    let spawned = std::thread::Builder::new().name("panel-copy".into()).spawn(move || loop {
        // SAFETY: accept on the listening socket.
        let fd = unsafe {
            libc::accept4(listener.as_raw_fd(), std::ptr::null_mut(), std::ptr::null_mut(), libc::SOCK_CLOEXEC)
        };
        if fd < 0 {
            continue;
        }
        // SAFETY: just accepted.
        let conn = unsafe { OwnedFd::from_raw_fd(fd) };
        if !peer_is_gpuhost(conn.as_raw_fd()) {
            say("the panel copy: refused a connection from outside the GPU host");
            continue;
        }
        let ring = ring.clone();
        let _ = std::thread::Builder::new().name("panel-copy-conn".into()).spawn(move || serve_connection(&ring, conn));
    });
    if let Err(e) = spawned {
        say(&format!("the panel copy: no thread for the NativeAdreno workers ({e})"));
    }
}

/// Answers one worker's TAKE, SHOW and PUT until it goes; then frees what it still held.
fn serve_connection(ring: &Arc<PanelCopy>, conn: OwnedFd) {
    let sock = conn.as_raw_fd();
    let mut held = std::collections::BTreeSet::new();
    while let Some((m, fd)) = recv_msg(sock) {
        let slot = m.slot as usize;
        let mut answer = Msg { op: m.op, slot: m.slot, ..Default::default() };
        let sent = match m.op {
            OP_TAKE => match Ring::take_free(ring) {
                Some((slot, id, dmabuf)) => {
                    held.insert(slot);
                    answer.slot = slot as u32;
                    answer.id = id;
                    answer.turn = ring.turn as u32;
                    send_msg(sock, &answer, Some(dmabuf.as_raw_fd()))
                }
                None => {
                    answer.result = 1;
                    send_msg(sock, &answer, None)
                }
            },
            OP_SHOW if held.contains(&slot) && fd.is_some() => {
                held.remove(&slot);
                answer.result = u32::from(!PanelCopy::show(ring, slot, fd.unwrap(), m.swap_ns));
                send_msg(sock, &answer, None)
            }
            OP_PUT if held.remove(&slot) => {
                PanelCopy::put_back(ring, slot, None);
                send_msg(sock, &answer, None)
            }
            _ => false,
        };
        if !sent {
            break;
        }
    }
    for slot in held {
        PanelCopy::put_back(ring, slot, None);
    }
}

/// A NativeAdreno worker's way to the display process's ring.
pub struct Remote {
    sock: Mutex<OwnedFd>,
    turn: Mutex<Turn>,
}

impl Remote {
    fn connect() -> io::Result<Self> {
        let fd = seqpacket()?;
        let (a, len) = abstract_addr();
        // SAFETY: connect a fresh socket to the address above.
        if unsafe { libc::connect(fd.as_raw_fd(), (&a as *const libc::sockaddr_un).cast(), len) } != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self::over(fd))
    }

    fn over(fd: OwnedFd) -> Self {
        Remote { sock: Mutex::new(fd), turn: Mutex::new(Turn::Quarter) }
    }

    fn ask(&self, msg: Msg, fd: Option<RawFd>) -> Option<(Msg, Option<OwnedFd>)> {
        let sock = self.sock.lock().unwrap_or_else(PoisonError::into_inner);
        if !send_msg(sock.as_raw_fd(), &msg, fd) {
            return None;
        }
        recv_msg(sock.as_raw_fd()).filter(|(m, _)| m.op == msg.op)
    }
}

impl Ring for Remote {
    fn take_free(&self) -> Option<(usize, u64, OwnedFd)> {
        let (m, fd) = self.ask(Msg { op: OP_TAKE, ..Default::default() }, None)?;
        if m.result != 0 {
            return None;
        }
        *self.turn.lock().unwrap_or_else(PoisonError::into_inner) =
            if m.turn == 3 { Turn::ThreeQuarters } else { Turn::Quarter };
        Some((m.slot as usize, m.id, fd?))
    }

    fn flip(&self, slot: usize, acquire: OwnedFd, swap_ns: u64) -> bool {
        let msg = Msg { op: OP_SHOW, slot: slot as u32, swap_ns, ..Default::default() };
        self.ask(msg, Some(acquire.as_raw_fd())).is_some_and(|(m, _)| m.result == 0)
    }

    fn give_back(&self, slot: usize) {
        let _ = self.ask(Msg { op: OP_PUT, slot: slot as u32, ..Default::default() }, None);
    }

    fn turn(&self) -> Turn {
        *self.turn.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

static REMOTE: OnceLock<Option<Remote>> = OnceLock::new();

/// The ring method 22 uses here: this process's own, or the display process's over its socket (connected once; a
/// process with neither has no panel copy).
pub fn ring() -> Option<&'static dyn Ring> {
    if let Some(local) = PANEL.get() {
        return Some(local);
    }
    REMOTE.get_or_init(|| Remote::connect().ok()).as_ref().map(|r| r as &dyn Ring)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::fd::FromRawFd;
    use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

    struct Fake {
        next: AtomicU64,
        freed: Arc<AtomicUsize>,
        stride: u32,
    }

    impl SlotAllocator for Fake {
        fn alloc_slot(&self, w: u32, h: u32, _f: u32, _u: u64, m: Option<u64>) -> Result<BufferSlot, String> {
            let id = self.next.fetch_add(1, Ordering::Relaxed);
            // SAFETY: a fresh eventfd stands in for the dma-buf.
            let fd = unsafe { libc::eventfd(0, libc::EFD_CLOEXEC) };
            let layout = scanout::Layout {
                id,
                width: w,
                height: h,
                stride: self.stride,
                offset: 0,
                fourcc: scanout::DRM_FORMAT_ABGR8888,
                modifier: m.unwrap_or(1),
            };
            Ok(BufferSlot::fake(fd, layout))
        }

        fn free_slot(&self, slot: BufferSlot) {
            // SAFETY: the eventfd alloc_slot made.
            unsafe { libc::close(slot.dmabuf) };
            self.freed.fetch_add(1, Ordering::Relaxed);
        }
    }

    fn silent(_: &str) {}

    /// A scanout with a link that never shows (no xnuhost answers): every present is dropped and released.
    fn scanout() -> (Arc<Scanout>, OwnedFd) {
        let mut sv = [-1i32; 2];
        // SAFETY: two fresh fds.
        assert_eq!(
            unsafe { libc::socketpair(libc::AF_UNIX, libc::SOCK_SEQPACKET | libc::SOCK_CLOEXEC, 0, sv.as_mut_ptr()) },
            0
        );
        let config = scanout::Config {
            address: scanout::Address::Fd(sv[0]),
            width: w::DST_WIDTH,
            height: w::DST_HEIGHT,
            refresh_mhz: 120_000,
            images: 3,
            modifier: None,
        };
        // SAFETY: the peer end, kept open by the test.
        (Scanout::new(config, silent), unsafe { OwnedFd::from_raw_fd(sv[1]) })
    }

    fn ring(stride: u32) -> (Result<PanelCopy, String>, Arc<AtomicUsize>, OwnedFd) {
        let freed = Arc::new(AtomicUsize::new(0));
        let (scanout, peer) = scanout();
        let alloc = Fake { next: AtomicU64::new(1), freed: freed.clone(), stride };
        (PanelCopy::new(Box::new(alloc), scanout, Turn::Quarter), freed, peer)
    }

    #[test]
    fn the_ring_holds_linear_buffers_the_copy_fits() {
        let (r, freed, _peer) = ring(w::DST_STRIDE);
        let r = Arc::new(r.unwrap());
        let taken: Vec<_> = (0..PANEL_BUFFERS).map(|_| r.take().unwrap()).collect();
        let ids: std::collections::BTreeSet<u64> = taken.iter().map(|t| t.1).collect();
        assert_eq!(ids.len(), PANEL_BUFFERS, "distinct buffers");
        assert!(r.take().is_none(), "all taken: no buffer within the wait");
        r.put_back(taken[1].0, None);
        assert_eq!(r.take().unwrap().1, taken[1].1);
        drop(r);
        assert_eq!(freed.load(Ordering::Relaxed), PANEL_BUFFERS);
    }

    #[test]
    fn a_snapshot_pin_keeps_the_copies_off_the_buffer_on_the_glass() {
        let (r, _freed, _peer) = ring(w::DST_STRIDE);
        let r = Arc::new(r.unwrap());
        let (slot, id, _) = r.take().unwrap();
        {
            let mut slots = r.slots.lock().unwrap();
            slots[slot].shown = true;
            slots[slot].pinned = true;
        }
        // The display gives the shown buffer back while a snapshot still reads it.
        r.put_back(slot, None);
        let taken: Vec<_> = std::iter::from_fn(|| r.take()).collect();
        assert_eq!(taken.len(), PANEL_BUFFERS - 1, "the pinned buffer is no copy's");
        assert!(taken.iter().all(|t| t.1 != id));
        assert!(!r.slots.lock().unwrap()[slot].shown, "a released buffer is not on the glass");
        r.slots.lock().unwrap()[slot].pinned = false;
        assert_eq!(r.take().unwrap().1, id, "unpinned, it is free again");
    }

    #[test]
    fn a_snapshot_packs_panel_rows_as_bgra() {
        let (w, stride, rows) = (3, 16, 5);
        let src: Vec<u8> = (0..stride * rows).map(|i| i as u8).collect();
        let mut out = vec![0; w * 4 * rows];
        rgba_rows_to_bgra(&src, stride, &mut out, w);
        for r in 0..rows {
            for x in 0..w {
                let p = &src[r * stride + x * 4..][..4];
                assert_eq!(&out[(r * w + x) * 4..][..4], &[p[2], p[1], p[0], p[3]]);
            }
        }
    }

    #[test]
    fn a_buffer_of_another_stride_makes_no_ring_and_leaks_nothing() {
        let (r, freed, _peer) = ring(w::DST_STRIDE + 256);
        assert!(r.is_err());
        assert_eq!(freed.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn a_dropped_flip_returns_the_buffer() {
        let (r, _freed, _peer) = ring(w::DST_STRIDE);
        let r = Arc::new(r.unwrap());
        let (slot, id, _) = r.take().unwrap();
        // A dropped flip gives the buffer back behind the copy's own fence; this one has signalled.
        // SAFETY: a fresh eventfd stands in for the copy's fence.
        let acquire = unsafe { OwnedFd::from_raw_fd(libc::eventfd(1, libc::EFD_CLOEXEC)) };
        assert!(!r.show(slot, acquire, 1), "not showing: dropped");
        let again: Vec<u64> = (0..PANEL_BUFFERS).map(|_| r.take().unwrap().1).collect();
        assert!(again.contains(&id), "the dropped flip's buffer came back");
    }

    #[test]
    fn a_worker_takes_shows_and_puts_back_through_the_socket() {
        let (r, _freed, _peer) = ring(w::DST_STRIDE);
        let r = Arc::new(r.unwrap());
        let mut sv = [-1i32; 2];
        // SAFETY: two fresh fds.
        assert_eq!(
            unsafe { libc::socketpair(libc::AF_UNIX, libc::SOCK_SEQPACKET | libc::SOCK_CLOEXEC, 0, sv.as_mut_ptr()) },
            0
        );
        // SAFETY: the pair just made.
        let (server, client) = unsafe { (OwnedFd::from_raw_fd(sv[0]), OwnedFd::from_raw_fd(sv[1])) };
        let served = r.clone();
        let t = std::thread::spawn(move || serve_connection(&served, server));
        let remote = Remote::over(client);
        let (slot, id, fd) = Ring::take_free(&remote).unwrap();
        assert!(fd.as_raw_fd() >= 0);
        assert_eq!(remote.turn(), Turn::Quarter);
        Ring::give_back(&remote, slot);
        let (slot2, id2, _) = Ring::take_free(&remote).unwrap();
        assert_eq!((slot2, id2), (slot, id), "the buffer put back is the first free one again");
        // A signalled fence: the not-showing scanout drops the flip and the buffer comes back.
        // SAFETY: fresh fd.
        let acquire = unsafe { OwnedFd::from_raw_fd(libc::eventfd(1, libc::EFD_CLOEXEC)) };
        assert!(!Ring::flip(&remote, slot2, acquire, 1));
        // A slot the worker does not hold is refused, which ends the connection.
        let held = Ring::take_free(&remote).unwrap();
        assert!(!Ring::flip(
            &remote,
            held.0 + 1,
            unsafe { OwnedFd::from_raw_fd(libc::eventfd(1, libc::EFD_CLOEXEC)) },
            1
        ));
        drop(remote);
        t.join().unwrap();
        let all: Vec<_> = (0..PANEL_BUFFERS).map(|_| PanelCopy::take(&r).unwrap()).collect();
        assert_eq!(all.len(), PANEL_BUFFERS, "what the gone worker held came back");
    }

    #[test]
    fn a_buffer_waits_for_its_release_fence() {
        let (r, _freed, _peer) = ring(w::DST_STRIDE);
        let r = Arc::new(r.unwrap());
        let all: Vec<_> = (0..PANEL_BUFFERS).map(|_| r.take().unwrap()).collect();
        // An eventfd that never signals: a display still scanning the buffer out.
        // SAFETY: fresh fd.
        let busy = unsafe { OwnedFd::from_raw_fd(libc::eventfd(0, libc::EFD_CLOEXEC)) };
        r.put_back(all[0].0, Some(busy));
        assert!(r.take().is_none(), "not before its release fence");
        // SAFETY: fresh fd, made readable at once.
        let done = unsafe { OwnedFd::from_raw_fd(libc::eventfd(1, libc::EFD_CLOEXEC)) };
        r.put_back(all[0].0, Some(done));
        assert_eq!(r.take().unwrap().1, all[0].1);
    }
}
