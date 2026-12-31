// SPDX-License-Identifier: GPL-3.0-or-later

//! macOS /dev/fsevents. The arena holds whole records, shared by forked guests. A
//! connected Unix datagram socket signals readiness to read, poll and kqueue. Its
//! abstract name survives descriptor transfers and disappears on the last close.
//! iOS keeps its idle pipe and zero current ID.

use core::cell::UnsafeCell;
use core::ffi::c_int;
use core::mem::{offset_of, size_of, zeroed};
use core::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU64, Ordering::*};
use std::os::fd::{AsRawFd, FromRawFd, IntoRawFd, OwnedFd};
use std::sync::{Mutex, MutexGuard, OnceLock};

use crate::darwin as d;
use crate::sys::{errno, set_errno};
use crate::trap::{copy_in, copy_out, Sys};
use crate::{proc, shm};

pub const kClone: u32 = 0x80187301;
pub const kDeviceFilter: u32 = 0x800c7364;
pub const kWantCompact: u32 = 0x20007365;
pub const kWantExtended: u32 = 0x20007366;
pub const kGetCurrentId: u32 = 0x40087367;
pub const kCreateFile: i32 = 0;
pub const kDelete: i32 = 1;
pub const kRename: i32 = 3;
pub const kCreateDir: i32 = 7;
pub const kModeHardLink: u32 = 1 << 31;
pub const kPathMax: usize = 1024;
const DROPPED: i32 = 999;
const WATCHERS: usize = 8;
const MAX_LIST: usize = 4096;
const MAX_DEVICES: usize = 256;
const QUEUE_BYTES: usize = 1 << 20;
const MIN_READ: usize = 2048;
const PRIVATE_FD: c_int = 2000;
const PREFIX: &[u8] = b"\0oneios-fsevents-";
const NAME_LEN: usize = offset_of!(libc::sockaddr_un, sun_path) + PREFIX.len() + 8;

// /dev/null stands in for the macOS device. An iOS entry identifies an idle reader.
static DEVICES: [AtomicI32; 64] = [const { AtomicI32::new(-1) }; 64];
static HAVE_WATCHER: AtomicBool = AtomicBool::new(false);

pub fn is_device(fd: c_int) -> bool {
    fd >= 0 && DEVICES.iter().any(|entry| entry.load(Relaxed) == fd)
}

pub fn watched(fd: c_int) -> bool {
    is_device(fd) || watcher(fd) != 0
}

pub fn note(fd: c_int) -> bool {
    fd >= 0 && (is_device(fd) || DEVICES.iter().any(|entry| entry.compare_exchange(-1, fd, Relaxed, Relaxed).is_ok()))
}

pub fn forget(fd: c_int) {
    if fd >= 0 {
        for entry in &DEVICES {
            let _ = entry.compare_exchange(fd, -1, Relaxed, Relaxed);
        }
    }
}

pub fn fd_duplicated(from: c_int, to: c_int) {
    if from != to {
        forget(to);
        if is_device(from) {
            note(to);
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Info {
    pub ino: u64,
    pub dev: i32,
    pub mode: u32,
    pub uid: u32,
    pub document: u32,
}

pub struct File {
    pub path: Vec<u8>, // volume-relative guest name including its NUL
    pub info: Option<Info>,
    pub cut: bool,
}

// Fixed size, no padding. The two names follow in the queue. Compact and
// extended modes apply at read time, even to events that are already queued.
#[repr(C)]
#[derive(Default)]
struct Header {
    time: u64,
    kind: i32,
    pid: i32,
    info: [Info; 2],
    len: [u16; 2],
    present: [u8; 2],
    cut: u8,
    reserved: u8,
}
const _: () = assert!(size_of::<Info>() == 24 && size_of::<Header>() == 72);

#[repr(C)]
struct Watcher {
    name: AtomicU64,
    types: u32,
    depth: u32,
    count: u32,
    missed: u32,
    head: AtomicU64,
    tail: AtomicU64,
    last: u64,
    compact: bool,
    extended: bool,
    dropped: bool,
    quiet: bool,
    ndevices: usize,
    devices: [i32; MAX_DEVICES],
    bytes: *mut u8,
}

#[repr(C)]
struct Shared {
    wanted: AtomicU32,
    lock: shm::Lock,
    slots: UnsafeCell<[Watcher; WATCHERS]>,
}
// SAFETY: only with_slots accesses slots, under the shared arena lock.
unsafe impl Sync for Shared {}

impl Shared {
    fn with_slots<T>(&self, f: impl FnOnce(&mut [Watcher; WATCHERS]) -> T) -> T {
        let _hold = shm::Hold::new(&self.lock);
        // SAFETY: the slot area is zeroed on allocation and serialized across processes.
        let slots = unsafe { &mut *self.slots.get() };
        f(slots)
    }

    fn update_wanted(&self, slots: &[Watcher]) {
        self.wanted
            .store(slots.iter().filter(|w| w.name.load(Relaxed) != 0).fold(0, |mask, w| mask | w.types), Relaxed);
    }

    fn with_watcher<T>(&self, name: u64, f: impl FnOnce(&mut Watcher) -> T) -> Result<T, c_int> {
        self.with_slots(|slots| {
            slots.iter_mut().find(|w| name != 0 && w.name.load(Relaxed) == name).map(f).ok_or(d::EBADF_)
        })
    }
}

struct Endpoint {
    shared: &'static Shared,
    fd: OwnedFd,
    addr: libc::sockaddr_un,
    len: libc::socklen_t,
}
static ENDPOINT: OnceLock<Endpoint> = OnceLock::new();

fn own(fd: c_int) -> Result<OwnedFd, c_int> {
    if fd < 0 {
        return Err(d::err(errno()));
    }
    // SAFETY: only called with the result of a new socket, pipe or duplicate.
    Ok(unsafe { OwnedFd::from_raw_fd(fd) })
}

fn private_copy(fd: c_int) -> Result<OwnedFd, c_int> {
    own(unsafe { libc::fcntl(fd, libc::F_DUPFD_CLOEXEC, PRIVATE_FD) })
}

fn endpoint(shared: &'static Shared) -> Result<Endpoint, c_int> {
    let sock = own(unsafe { libc::socket(libc::AF_UNIX, libc::SOCK_DGRAM | libc::SOCK_CLOEXEC, 0) })?;
    let mut addr: libc::sockaddr_un = unsafe { zeroed() };
    addr.sun_family = libc::AF_UNIX as _;
    let mut len = size_of::<libc::sockaddr_un>() as libc::socklen_t;
    // Bind only the family so Linux assigns an unused abstract name.
    unsafe {
        if libc::bind(sock.as_raw_fd(), (&raw const addr).cast(), size_of::<libc::sa_family_t>() as _) != 0
            || libc::getsockname(sock.as_raw_fd(), (&raw mut addr).cast(), &mut len) != 0
        {
            return Err(d::err(errno()));
        }
    }
    Ok(Endpoint { shared, fd: private_copy(sock.as_raw_fd())?, addr, len })
}

pub fn init() {
    if d::g_macos_ssv.load(Relaxed) && ENDPOINT.get().is_none() {
        let slot = proc::shared_slot(c"fsevents", size_of::<Shared>()).cast::<Shared>();
        // SAFETY: init is called once before the first fork. The arena lives for this boot.
        match unsafe { slot.as_ref() }.ok_or(d::ENOMEM_).and_then(endpoint) {
            Ok(ep) => {
                let _ = ENDPOINT.set(ep);
            }
            Err(e) => logf!("ikernel: fsevents initialization failed, error %d", e),
        }
    }
}

pub fn wanted(kind: i32) -> bool {
    ENDPOINT.get().is_some_and(|ep| ep.shared.wanted.load(Relaxed) & (1 << kind) != 0)
}

fn address(name: u64) -> libc::sockaddr_un {
    let mut addr: libc::sockaddr_un = unsafe { zeroed() };
    addr.sun_family = libc::AF_UNIX as _;
    for (dst, byte) in addr.sun_path.iter_mut().zip(PREFIX.iter().copied().chain(name.to_ne_bytes())) {
        *dst = byte as _;
    }
    addr
}

fn name_of(fd: c_int) -> u64 {
    let mut addr: libc::sockaddr_un = unsafe { zeroed() };
    let mut len = size_of::<libc::sockaddr_un>() as libc::socklen_t;
    let saved = errno();
    let result = unsafe { libc::getsockname(fd, (&raw mut addr).cast(), &mut len) };
    set_errno(saved);
    if result != 0 || len as usize != NAME_LEN || addr.sun_family as c_int != libc::AF_UNIX {
        return 0;
    }
    let path = addr.sun_path.map(|c| c as u8);
    if !path.starts_with(PREFIX) {
        return 0;
    }
    u64::from_ne_bytes(path[PREFIX.len()..PREFIX.len() + 8].try_into().unwrap())
}

pub fn watcher(fd: c_int) -> u64 {
    if !HAVE_WATCHER.load(Relaxed) {
        return 0;
    }
    let name = name_of(fd);
    if name == 0 {
        return 0;
    }
    ENDPOINT.get().and_then(|ep| ep.shared.with_watcher(name, |_| name).ok()).unwrap_or(0)
}

pub fn fd_received(fd: c_int) {
    if ENDPOINT.get().is_some() && !HAVE_WATCHER.load(Relaxed) && name_of(fd) != 0 {
        HAVE_WATCHER.store(true, Relaxed);
    }
}

// Serialize short descriptor changes with fork. No guard spans a guest wait.
struct Local {
    pins: Vec<(c_int, u64)>,
    idle_writers: Vec<OwnedFd>,
}
static LOCAL: Mutex<Local> = Mutex::new(Local { pins: Vec::new(), idle_writers: Vec::new() });

fn local() -> MutexGuard<'static, Local> {
    LOCAL.lock().unwrap_or_else(|e| e.into_inner())
}

pub struct ForkGuard(MutexGuard<'static, Local>);

pub fn before_fork() -> ForkGuard {
    ForkGuard(local())
}

impl ForkGuard {
    pub fn after_fork(mut self, child: bool) {
        if child {
            self.0.clear_pins();
        }
    }
}

impl Local {
    fn clear_pins(&mut self) {
        for (fd, name) in self.pins.drain(..) {
            if name_of(fd) == name {
                unsafe {
                    libc::close(fd);
                }
            }
        }
    }
}

pub fn close_pending_reads() {
    local().clear_pins();
}

pub fn is_internal_fd(fd: c_int) -> bool {
    fd >= PRIVATE_FD
        && (ENDPOINT.get().is_some_and(|ep| fd == ep.fd.as_raw_fd()) || local().pins.iter().any(|&(pin, _)| pin == fd))
}

struct Pin {
    fd: c_int,
    name: u64,
}

impl Pin {
    fn new(name: u64, from: c_int) -> Result<Self, c_int> {
        let mut state = local();
        let held = private_copy(from)?;
        if name == 0 || watcher(held.as_raw_fd()) != name {
            return Err(d::EBADF_);
        }
        let fd = held.into_raw_fd();
        state.pins.push((fd, name));
        Ok(Self { fd, name })
    }
}

impl Drop for Pin {
    fn drop(&mut self) {
        let mut state = local();
        if let Some(pos) = state.pins.iter().position(|&pair| pair == (self.fd, self.name)) {
            state.pins.swap_remove(pos);
            if name_of(self.fd) == self.name {
                unsafe {
                    libc::close(self.fd);
                }
            }
        }
    }
}

impl Watcher {
    // The connected reader only accepts datagrams from our inherited sender.
    // A probe from another reader therefore tests liveness without waking it.
    fn gone(&self, probe: c_int) -> bool {
        let addr = address(self.name.load(Relaxed));
        unsafe { libc::connect(probe, (&raw const addr).cast(), NAME_LEN as _) != 0 && errno() == libc::ECONNREFUSED }
    }

    fn release(&mut self) {
        self.name.store(0, Release);
        shm::free(self.bytes.cast());
        self.bytes = core::ptr::null_mut();
    }

    // False means every descriptor was closed. Transient errors are retried
    // on the next post. A producer never blocks for a slow consumer.
    fn ring(&mut self, sender: c_int) -> bool {
        let addr = address(self.name.load(Relaxed));
        let saved = errno();
        let result = loop {
            let n = unsafe {
                libc::sendto(
                    sender,
                    (&raw const BELL).cast(),
                    1,
                    libc::MSG_DONTWAIT | libc::MSG_NOSIGNAL,
                    (&raw const addr).cast(),
                    NAME_LEN as _,
                )
            };
            if n >= 0 || errno() != libc::EINTR {
                break n;
            }
        };
        self.quiet = result != 1;
        let live = result == 1 || errno() != libc::ECONNREFUSED;
        set_errno(saved);
        live
    }

    // SAFETY for the queue copies: only a live slot owns a QUEUE_BYTES arena
    // allocation. The shared lock covers all copies. Only bytes published by
    // tail are read and the two slices never overlap the local buffers.
    fn push(&mut self, at: u64, data: &[u8]) {
        let start = at as usize % QUEUE_BYTES;
        let first = data.len().min(QUEUE_BYTES - start);
        unsafe {
            core::ptr::copy_nonoverlapping(data.as_ptr(), self.bytes.add(start), first);
            core::ptr::copy_nonoverlapping(data.as_ptr().add(first), self.bytes, data.len() - first);
        }
    }

    fn peek(&self, at: u64, data: &mut [u8]) {
        let start = at as usize % QUEUE_BYTES;
        let first = data.len().min(QUEUE_BYTES - start);
        unsafe {
            core::ptr::copy_nonoverlapping(self.bytes.add(start), data.as_mut_ptr(), first);
            core::ptr::copy_nonoverlapping(self.bytes, data.as_mut_ptr().add(first), data.len() - first);
        }
    }

    fn append(&mut self, sender: c_int, h: &Header, from: &File, to: Option<&File>) -> bool {
        self.last = self.last.max(h.time);
        let size = size_of::<Header>() + h.len[0] as usize + h.len[1] as usize;
        let (head, tail) = (self.head.load(Relaxed), self.tail.load(Relaxed));
        if head == tail {
            self.count = 0;
        }
        if self.count >= self.depth || tail - head + size as u64 > QUEUE_BYTES as u64 {
            if !self.dropped {
                self.missed = 0;
            }
            self.dropped = true;
            self.missed = self.missed.wrapping_add(1);
            // Probe closed, saturated queues exponentially less often.
            return (!self.quiet && !self.missed.is_power_of_two()) || self.ring(sender);
        }
        // Ring before publishing. A killed writer can leave a spurious wake,
        // never a published event without a wake.
        if (head == tail || self.quiet) && !self.ring(sender) {
            return false;
        }
        let bytes = unsafe { core::slice::from_raw_parts(core::ptr::from_ref(h).cast(), size_of::<Header>()) };
        self.push(tail, bytes);
        let at = tail + bytes.len() as u64;
        self.push(at, &from.path);
        if let Some(to) = to {
            self.push(at + h.len[0] as u64, &to.path);
        }
        self.tail.store(tail + size as u64, Release);
        self.count += 1;
        true
    }

    // Return false if the first record is too large. It remains queued.
    fn take(&mut self, out: &mut Vec<u8>, cap: usize) -> bool {
        out.clear();
        if self.dropped {
            if cap < 10 {
                return false;
            }
            out.extend_from_slice(&DROPPED.to_ne_bytes());
            out.extend_from_slice(&0i32.to_ne_bytes());
            out.extend_from_slice(&0xb33fu16.to_ne_bytes());
            self.dropped = false;
        }
        let mut head = self.head.load(Relaxed);
        while head != self.tail.load(Relaxed) {
            let mut h = Header::default();
            let bytes = unsafe { core::slice::from_raw_parts_mut((&raw mut h).cast(), size_of::<Header>()) };
            self.peek(head, bytes);
            let mut at = head + size_of::<Header>() as u64;
            let whole = out.len();
            let kind = h.kind | if self.extended && h.cut != 0 { 0x2000 } else { 0 };
            out.extend_from_slice(&kind.to_ne_bytes());
            out.extend_from_slice(&h.pid.to_ne_bytes());
            for (i, &len) in h.len.iter().enumerate() {
                if len == 0 {
                    break;
                }
                out.extend_from_slice(&2u16.to_ne_bytes()); // FSE_ARG_STRING
                out.extend_from_slice(&len.to_ne_bytes());
                let offset = out.len();
                out.resize(offset + len as usize, 0);
                self.peek(at, &mut out[offset..]);
                at += u64::from(len);
                if h.present[i] != 0 {
                    let info = &h.info[i];
                    if self.compact {
                        let bytes = unsafe { core::slice::from_raw_parts(core::ptr::from_ref(info).cast(), 24) };
                        arg(out, 12, bytes); // FSE_ARG_FINFO
                    } else {
                        arg(out, 9, &info.dev.to_ne_bytes());
                        arg(out, 7, &info.ino.to_ne_bytes());
                        arg(out, 10, &info.mode.to_ne_bytes());
                        arg(out, 8, &info.uid.to_ne_bytes());
                        arg(out, 11, &info.document.to_ne_bytes()); // XNU uses the GID field
                    }
                }
            }
            arg(out, 5, &h.time.to_ne_bytes());
            out.extend_from_slice(&0xb33fu16.to_ne_bytes());
            if out.len() > cap {
                out.truncate(whole);
                return whole != 0;
            }
            head = at;
            self.head.store(head, Release);
            self.count = self.count.saturating_sub(1);
        }
        true
    }

    fn settle(&mut self, fd: c_int, sender: c_int, lost: bool) {
        if name_of(fd) == self.name.load(Relaxed) {
            let mut byte = 0u8;
            // Drain ready datagrams only. Re-arm after partial reads so an
            // edge-triggered kqueue also observes the remaining records.
            while unsafe { libc::recv(fd, (&raw mut byte).cast(), 1, libc::MSG_DONTWAIT) } > 0 {}
        }
        self.dropped |= lost;
        if self.head.load(Relaxed) != self.tail.load(Relaxed) || self.dropped {
            self.ring(sender);
        }
    }
}

static BELL: u8 = 0;

fn arg(out: &mut Vec<u8>, kind: u16, bytes: &[u8]) {
    out.extend_from_slice(&kind.to_ne_bytes());
    out.extend_from_slice(&(bytes.len() as u16).to_ne_bytes());
    out.extend_from_slice(bytes);
}

pub fn post(kind: i32, pid: i32, time: u64, from: &File, to: Option<&File>) {
    if !wanted(kind) {
        return;
    }
    let Some(ep) = ENDPOINT.get() else { return };
    let mut h = Header { time, kind, pid, ..Default::default() };
    let mut dev = 0;
    for (i, file) in [Some(from), to].into_iter().flatten().enumerate() {
        if file.path.len() > kPathMax || file.path.last() != Some(&0) {
            return;
        }
        h.len[i] = file.path.len() as u16;
        h.cut |= u8::from(file.cut);
        if let Some(info) = file.info {
            dev = info.dev; // XNU applies the filter to the last available device.
            h.present[i] = 1;
            h.info[i] = info;
        }
    }
    ep.shared.with_slots(|slots| {
        let mut changed = false;
        for w in &mut *slots {
            if w.name.load(Relaxed) != 0
                && w.types & (1 << kind) != 0
                && !w.devices[..w.ndevices].contains(&dev)
                && !w.append(ep.fd.as_raw_fd(), &h, from, to)
            {
                w.release();
                changed = true;
            }
        }
        if changed {
            ep.shared.update_wanted(slots);
        }
    });
}

fn make_watcher(ep: &Endpoint, types: u32, depth: i32) -> Result<(OwnedFd, u64), c_int> {
    let socket = own(unsafe { libc::socket(libc::AF_UNIX, libc::SOCK_DGRAM, 0) })?;
    let fd = socket.as_raw_fd();
    let mut name = 0u64;
    if unsafe { libc::syscall(libc::SYS_getrandom, &raw mut name, 8, 0) } != 8 || name == 0 {
        return Err(d::EAGAIN_);
    }
    let addr = address(name);
    // Connect before publishing the name. No other sender can fill this socket.
    unsafe {
        if libc::connect(fd, (&raw const ep.addr).cast(), ep.len) != 0
            || libc::bind(fd, (&raw const addr).cast(), NAME_LEN as _) != 0
        {
            return Err(d::err(errno()));
        }
    }
    ep.shared.with_slots(|slots| {
        let pos = slots
            .iter()
            .position(|w| w.name.load(Relaxed) == 0)
            .or_else(|| slots.iter().position(|w| w.gone(fd)))
            .ok_or(d::ENOSPC_)?;
        let w = &mut slots[pos];
        if w.name.load(Relaxed) != 0 {
            w.release();
        }
        // All zeroes is an empty slot. Leave it unclaimed until fully initialized.
        *w = unsafe { zeroed() };
        w.bytes = shm::alloc(QUEUE_BYTES).cast();
        if w.bytes.is_null() {
            ep.shared.update_wanted(slots);
            return Err(d::ENOMEM_);
        }
        // Darwin leaves one position free in the ring.
        w.depth = if (1..=409600).contains(&depth) { depth as u32 } else { 4096 } - 1;
        w.types = types;
        w.name.store(name, Release);
        ep.shared.update_wanted(slots);
        HAVE_WATCHER.store(true, Relaxed);
        Ok((socket, name))
    })
}

#[repr(C)]
#[derive(Default)]
struct CloneArgs {
    list: u64,
    count: i32,
    depth: i32,
    fd: u64,
}

fn clone_watcher(device: c_int, arg: u64) -> Result<(), c_int> {
    let mac = d::g_macos_ssv.load(Relaxed);
    if mac && !is_device(device) {
        return Err(d::ENOTTY_);
    }
    let mut args = CloneArgs::default();
    if !copy_in((&raw mut args).cast(), arg, size_of::<CloneArgs>()) {
        return Err(d::EFAULT_);
    }
    if !mac {
        if args.fd == 0 {
            return Err(d::EINVAL_);
        }
        let mut state = local();
        let mut fds = [-1; 2];
        if unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC) } != 0 {
            return Err(d::err(errno()));
        }
        let reader = own(fds[0])?;
        let writer = own(fds[1])?;
        if !note(fds[0]) {
            return Err(d::EMFILE_);
        }
        if !copy_out(args.fd, fds.as_ptr().cast(), size_of::<c_int>()) {
            forget(fds[0]);
            return Err(d::EFAULT_);
        }
        // Keep writers only while an idle reader (or an alias) is still open.
        state.idle_writers.retain(|w| {
            let mut p = libc::pollfd { fd: w.as_raw_fd(), events: 0, revents: 0 };
            unsafe { libc::poll(&mut p, 1, 0) <= 0 }
        });
        state.idle_writers.push(writer);
        let _ = reader.into_raw_fd();
        return Ok(());
    }
    if !(1..=MAX_LIST as i32).contains(&args.count) {
        return Err(d::EINVAL_);
    }
    let mut dispositions = [0u8; MAX_LIST];
    if !copy_in(dispositions.as_mut_ptr().cast(), args.list, args.count as usize) {
        return Err(d::EFAULT_);
    }
    let types = dispositions[..16].iter().enumerate().fold(0, |mask, (i, &v)| mask | (u32::from(v == 1) << i));
    let ep = ENDPOINT.get().ok_or(d::ENOMEM_)?;
    let _guard = local();
    let (sock, name) = make_watcher(ep, types, args.depth)?;
    let fd = sock.as_raw_fd();
    if !copy_out(args.fd, (&raw const fd).cast(), size_of::<c_int>()) {
        ep.shared.with_slots(|slots| {
            if let Some(w) = slots.iter_mut().find(|w| w.name.load(Relaxed) == name) {
                w.release();
                ep.shared.update_wanted(slots);
            }
        });
        return Err(d::EFAULT_);
    }
    let _ = sock.into_raw_fd();
    Ok(())
}

fn watcher_ioctl(fd: c_int, req: u32, arg: u64) -> Result<(), c_int> {
    if req == kClone {
        return clone_watcher(fd, arg);
    }
    let name = watcher(fd);
    if req == kGetCurrentId {
        let id = if name != 0 {
            ENDPOINT.get().ok_or(d::ENOTTY_)?.shared.with_watcher(name, |w| w.last)?
        } else if !d::g_macos_ssv.load(Relaxed) && is_device(fd) {
            0
        } else {
            return Err(d::ENOTTY_);
        };
        return copy_out(arg, (&raw const id).cast(), size_of::<u64>()).then_some(()).ok_or(d::EFAULT_);
    }
    if name == 0 {
        return Err(d::ENOTTY_);
    }
    let shared = ENDPOINT.get().ok_or(d::ENOTTY_)?.shared;
    match req {
        kWantCompact => shared.with_watcher(name, |w| w.compact = true),
        kWantExtended => shared.with_watcher(name, |w| w.extended = true),
        kDeviceFilter => {
            // Darwin packs the 64-bit pointer on a four-byte boundary.
            let mut args = [0u8; 12];
            if !copy_in(args.as_mut_ptr().cast(), arg, args.len()) {
                return Err(d::EFAULT_);
            }
            let count = u32::from_ne_bytes(args[..4].try_into().unwrap()) as usize;
            let ptr = u64::from_ne_bytes(args[4..].try_into().unwrap());
            let mut devices = [0i32; MAX_DEVICES];
            if count > MAX_DEVICES {
                return Err(d::EINVAL_);
            }
            if count != 0 && !copy_in(devices.as_mut_ptr().cast(), ptr, count * 4) {
                return Err(d::EFAULT_);
            }
            shared.with_watcher(name, |w| {
                w.ndevices = 0;
                w.devices[..count].copy_from_slice(&devices[..count]);
                w.ndevices = count;
            })
        }
        _ => Err(d::ENOTTY_),
    }
}

pub fn ioctl(fd: c_int, req: u32, arg: u64) -> Sys {
    watcher_ioctl(fd, req, arg).map_or_else(Sys::fail, |()| Sys::ok(0))
}

pub fn current_id(fd: c_int, addr: u64) -> c_int {
    ioctl(fd, kGetCurrentId, addr).err
}

fn read_with(name: u64, fd: c_int, len: usize, mut put: impl FnMut(usize, &[u8]) -> bool) -> Result<usize, c_int> {
    if len < MIN_READ {
        return Err(d::EINVAL_);
    }
    let pin = Pin::new(name, fd)?;
    let ep = ENDPOINT.get().ok_or(d::EBADF_)?;
    let mut out = Vec::with_capacity(4096);
    loop {
        let mut total = 0;
        let mut fits = true;
        let mut lost = false;
        while total < len {
            fits = ep.shared.with_watcher(name, |w| w.take(&mut out, (len - total).min(4096)))?;
            if !fits || out.is_empty() {
                break;
            }
            if !put(total, &out) {
                lost = true;
                break;
            }
            total += out.len();
        }
        ep.shared.with_watcher(name, |w| w.settle(pin.fd, ep.fd.as_raw_fd(), lost))?;
        if total != 0 || !fits {
            return Ok(total);
        }
        if lost {
            return Err(d::EFAULT_);
        }
        // A competing reader may have taken the event. Wait for readability
        // without consuming the notification that settle must drain.
        let mut byte = 0u8;
        let n = unsafe { libc::recv(pin.fd, (&raw mut byte).cast(), 1, libc::MSG_PEEK) };
        if n <= 0 {
            return Err(if n < 0 { d::err(errno()) } else { d::EBADF_ });
        }
    }
}

pub fn read_events(name: u64, fd: c_int, addr: u64, len: usize) -> Sys {
    read_with(name, fd, len, |at, bytes| {
        addr.checked_add(at as u64).is_some_and(|dst| copy_out(dst, bytes.as_ptr().cast(), bytes.len()))
    })
    .map_or_else(Sys::fail, |n| Sys::ok(n as u64))
}

pub fn readv_events(name: u64, fd: c_int, parts: &[libc::iovec]) -> Sys {
    let Some(room) = parts.iter().try_fold(0usize, |n, p| n.checked_add(p.iov_len)) else {
        return Sys::fail(d::EINVAL_);
    };
    read_with(name, fd, room, |mut at, mut bytes| {
        for p in parts {
            if at >= p.iov_len {
                at -= p.iov_len;
                continue;
            }
            let n = bytes.len().min(p.iov_len - at);
            let Some(dst) = (p.iov_base as u64).checked_add(at as u64) else {
                return false;
            };
            if !copy_out(dst, bytes.as_ptr().cast(), n) {
                return false;
            }
            bytes = &bytes[n..];
            if bytes.is_empty() {
                return true;
            }
            at = 0;
        }
        false
    })
    .map_or_else(Sys::fail, |n| Sys::ok(n as u64))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gen::{B_close, B_dup, B_ioctl};
    use crate::trap::{Ctx, Sys};

    fn syscall(num: c_int, args: &[u64]) -> Sys {
        let mut ctx = Ctx { uc: core::ptr::null_mut(), th: core::ptr::null_mut() };
        crate::bsd::bsd(&mut ctx, num, args)
    }

    fn setup(mac: bool) -> bool {
        if !crate::kevent::tests::isolated_kevent_test() {
            return false;
        }
        d::g_macos_ssv.store(mac, Relaxed);
        shm::init();
        proc::init_first(1);
        init();
        assert_eq!(ENDPOINT.get().is_some(), mac);
        true
    }

    fn store<T>(at: u64, value: &T) {
        assert!(copy_out(at, core::ptr::from_ref(value).cast(), size_of::<T>()));
    }

    fn new_reader(depth: i32) -> OwnedFd {
        subscribe(depth, [1; 16])
    }

    fn subscribe(depth: i32, types: [u8; 16]) -> OwnedFd {
        let dev = std::fs::File::open("/dev/null").unwrap();
        let fd = dev.as_raw_fd();
        let page = crate::vm::test_guest_page();
        assert!(note(fd));
        store(page, &CloneArgs { list: page + 32, count: 16, depth, fd: page + 64 });
        store(page + 32, &types);
        assert_eq!(ioctl(fd, kClone, page), Sys::ok(0));
        forget(fd);
        let reader = own(unsafe { ((page + 64) as *const c_int).read() }).unwrap();
        assert_eq!(unsafe { libc::fcntl(reader.as_raw_fd(), libc::F_SETFL, libc::O_NONBLOCK) }, 0);
        reader
    }

    fn ready(fd: c_int) -> bool {
        let mut p = libc::pollfd { fd, events: libc::POLLIN, revents: 0 };
        assert!(unsafe { libc::poll(&mut p, 1, 0) } >= 0);
        p.revents & libc::POLLIN != 0
    }

    fn sample() -> File {
        File {
            path: b"/file\0".to_vec(),
            info: Some(Info { ino: 41, dev: 9, mode: 0o100644, uid: 501, document: 32 }),
            cut: false,
        }
    }

    fn read(fd: c_int) -> Vec<u8> {
        let page = crate::vm::test_guest_page();
        let result = read_events(watcher(fd), fd, page, 4096);
        assert_eq!(result.err, 0);
        let mut bytes = vec![0; result.v0 as usize];
        assert!(copy_in(bytes.as_mut_ptr().cast(), page, bytes.len()));
        bytes
    }

    #[test]
    fn ios_clone_stays_idle_and_closes_failed_results() {
        if !setup(false) {
            return;
        }
        let reader = new_reader(8);
        let fd = reader.as_raw_fd();
        let page = crate::vm::test_guest_page();
        post(kCreateFile, 1, 5, &sample(), None);
        assert!(!ready(fd));
        assert!(!wanted(kCreateFile));
        assert_eq!(watcher(fd), 0);
        store(page, &u64::MAX);
        assert_eq!(ioctl(fd, kGetCurrentId, page), Sys::ok(0));
        assert_eq!(unsafe { (page as *const u64).read() }, 0);
        store(page, &CloneArgs { fd: u64::MAX, ..Default::default() });
        assert_eq!(ioctl(fd, kClone, page), Sys::fail(d::EFAULT_));
        assert_eq!(local().idle_writers.len(), 1);
        forget(fd);
        drop(reader);
        let _other = new_reader(8);
        assert_eq!(local().idle_writers.len(), 1);
    }

    #[test]
    fn mac_clone_checks_device_dispositions_and_failed_copyout() {
        if !setup(true) {
            return;
        }
        let dev = std::fs::File::open("/dev/null").unwrap();
        let fd = dev.as_raw_fd();
        let page = crate::vm::test_guest_page();
        assert_eq!(ioctl(fd, kClone, 0), Sys::fail(d::ENOTTY_));
        assert!(note(fd));
        assert_eq!(ioctl(fd, kGetCurrentId, page), Sys::fail(d::ENOTTY_));
        assert_eq!(ioctl(fd, kClone, 0), Sys::fail(d::EFAULT_));
        let copy = dev.try_clone().unwrap();
        fd_duplicated(fd, copy.as_raw_fd());
        forget(fd);
        let alias = copy.as_raw_fd();
        assert!(is_device(alias));
        let mut args = CloneArgs { list: 0, count: 4097, depth: 7, fd: 0 };
        store(page, &args);
        assert_eq!(ioctl(alias, kClone, page), Sys::fail(d::EINVAL_));
        args.count = 8;
        store(page, &args);
        assert_eq!(ioctl(alias, kClone, page), Sys::fail(d::EFAULT_));
        args.list = page + 32;
        store(page + 32, &[1u8; 8]);
        store(page, &args);
        let fds = || std::fs::read_dir("/proc/self/fd").unwrap().count();
        let before = fds();
        assert_eq!(ioctl(alias, kClone, page), Sys::fail(d::EFAULT_));
        assert_eq!(fds(), before);
        assert!(!wanted(kCreateFile));
        forget(alias);
        assert!(!is_device(alias));
    }

    #[test]
    fn mac_watcher_aliases_survive_transfer_and_reclaim_closed_slots() {
        if !setup(true) {
            return;
        }
        let reader = new_reader(8);
        let alias = reader.try_clone().unwrap();
        let name = watcher(reader.as_raw_fd());
        assert_ne!(name, 0);
        drop(reader);
        let fd = alias.as_raw_fd();
        HAVE_WATCHER.store(false, Relaxed);
        fd_received(fd);
        assert_eq!(watcher(fd), name);
        let pages = crate::vm::test_guest_page();
        assert_eq!(read_events(name, fd, pages, 2048), Sys::fail(d::EAGAIN_));
        let others: Vec<_> = (1..WATCHERS).map(|_| new_reader(8)).collect();
        let ep = ENDPOINT.get().unwrap();
        assert_eq!(make_watcher(ep, 1, 8).unwrap_err(), d::ENOSPC_);
        assert!(!ready(fd));
        drop(others);
        let replacement = new_reader(8);
        assert_ne!(watcher(replacement.as_raw_fd()), name);
        drop(replacement);
        post(kCreateFile, 17, 33, &sample(), None);
        assert!(ready(fd));
        assert_eq!(ioctl(fd, kGetCurrentId, pages), Sys::ok(0));
        assert_eq!(unsafe { (pages as *const u64).read() }, 33);
        assert_eq!(ioctl(fd, kGetCurrentId, 0), Sys::fail(d::EFAULT_));
        let bytes = read(fd);
        assert_eq!(&bytes[..8], &[0, 0, 0, 0, 17, 0, 0, 0]);
        assert_eq!(&bytes[8..18], b"\x02\0\x06\0/file\0");
        assert_eq!(&bytes[18..26], &[9, 0, 4, 0, 9, 0, 0, 0]);
        assert_eq!(&bytes[bytes.len() - 2..], &[0x3f, 0xb3]);
        assert!(!ready(fd));
        drop(alias);
        post(kCreateFile, 17, 34, &sample(), None);
        assert!(!wanted(kCreateFile));
    }

    #[test]
    fn mac_filter_compact_extended_and_split_guest_iovecs() {
        if !setup(true) {
            return;
        }
        let reader = new_reader(4);
        let fd = reader.as_raw_fd();
        let page = crate::vm::test_guest_page();
        let mut file = sample();
        file.cut = true;
        store(page, &257u32);
        assert_eq!(ioctl(fd, kDeviceFilter, page), Sys::fail(d::EINVAL_));
        store(page, &1u32);
        assert_eq!(ioctl(fd, kDeviceFilter, page), Sys::fail(d::EFAULT_));
        store(page + 4, &(page + 32));
        store(page + 32, &9i32);
        assert_eq!(ioctl(fd, kDeviceFilter, page), Sys::ok(0));
        post(kCreateFile, 4, 2, &file, None);
        assert!(!ready(fd));
        store(page, &0u32);
        assert_eq!(ioctl(fd, kDeviceFilter, page), Sys::ok(0));
        post(kCreateFile, 4, 3, &file, None);
        assert_eq!(ioctl(fd, kWantCompact, 0), Sys::ok(0));
        assert_eq!(ioctl(fd, kWantExtended, 0), Sys::ok(0));
        let parts = [
            libc::iovec { iov_base: page as *mut _, iov_len: 3 },
            libc::iovec { iov_base: core::ptr::null_mut(), iov_len: 0 },
            libc::iovec { iov_base: (page + 128) as *mut _, iov_len: 2048 },
        ];
        assert_eq!(readv_events(watcher(fd), fd, &parts), Sys::ok(60));
        let data = unsafe { core::slice::from_raw_parts(page as *const u8, 185) };
        assert_eq!(&data[..3], &[0, 0x20, 0]);
        assert_eq!(&data[128..133], &[0, 4, 0, 0, 0]);
        assert_eq!(&data[143..147], &[12, 0, 24, 0]);
        assert_eq!(&data[147..155], &41u64.to_ne_bytes());
        assert!(!ready(fd));
    }

    #[test]
    fn mac_full_queue_and_faulted_read_report_dropped_and_rearm() {
        if !setup(true) {
            return;
        }
        let reader = new_reader(2);
        let fd = reader.as_raw_fd();
        let name = watcher(fd);
        let page = crate::vm::test_guest_page();
        post(kCreateFile, 3, 10, &sample(), None);
        post(kDelete, 3, 11, &sample(), None);
        assert_eq!(read_events(name, fd, page, 2047), Sys::fail(d::EINVAL_));
        assert!(ready(fd));
        let bytes = read(fd);
        assert_eq!(bytes.len(), 10 + 76);
        assert_eq!(&bytes[..4], &DROPPED.to_ne_bytes());
        assert_eq!(&bytes[10..14], &kCreateFile.to_ne_bytes());
        post(kDelete, 3, 12, &sample(), None);
        assert_eq!(read_events(name, fd, 0, 2048), Sys::fail(d::EFAULT_));
        assert!(ready(fd));
        assert_eq!(read(fd).len(), 10);
        assert!(!ready(fd));
        assert!(local().pins.is_empty());
        let mut file = sample();
        file.path = vec![b'a'; kPathMax];
        file.path[kPathMax - 1] = 0;
        post(kRename, 3, 13, &file, Some(&file));
        assert_eq!(read_events(name, fd, page, 2048), Sys::ok(0));
        assert!(ready(fd));
        assert_eq!(read(fd).len(), 2166);
        assert!(!ready(fd));
    }

    #[test]
    fn mac_queue_wraps_headers_and_names_and_keeps_subscriptions_separate() {
        if !setup(true) {
            return;
        }
        let mut types = [0; 16];
        types[kCreateDir as usize] = 1;
        types[kDelete as usize] = 2;
        let dirs = subscribe(8, types);
        assert!(wanted(kCreateDir));
        assert!(!wanted(kDelete));
        assert!(!wanted(kCreateFile));
        let all = new_reader(8);
        let fd = all.as_raw_fd();
        let shared = ENDPOINT.get().unwrap().shared;
        for before_end in [1, size_of::<Header>() + 2] {
            let start = (QUEUE_BYTES - before_end) as u64;
            shared
                .with_watcher(watcher(fd), |w| {
                    w.head.store(start, Relaxed);
                    w.tail.store(start, Relaxed);
                })
                .unwrap();
            post(kDelete, 2, 42, &sample(), None);
            assert!(!ready(dirs.as_raw_fd()));
            let bytes = read(fd);
            assert_eq!(&bytes[..4], &kDelete.to_ne_bytes());
            assert_eq!(&bytes[12..18], b"/file\0");
            assert_eq!(&bytes[66..74], &42u64.to_ne_bytes());
        }
        post(kCreateDir, 5, 43, &sample(), None);
        assert_eq!(read(dirs.as_raw_fd()), read(fd));
    }

    #[test]
    fn mac_fork_shares_queue_and_drops_private_read_pins() {
        if !setup(true) {
            return;
        }
        let reader = new_reader(8);
        let fd = reader.as_raw_fd();
        let name = watcher(fd);
        let pin = Pin::new(name, fd).unwrap();
        assert!(is_internal_fd(pin.fd));
        let file = sample();
        let guard = before_fork();
        let child = unsafe { libc::fork() };
        if child == 0 {
            guard.after_fork(true);
            shm::reset_after_fork();
            let clean = unsafe { libc::fcntl(pin.fd, libc::F_GETFD) } < 0 && errno() == libc::EBADF;
            post(kCreateDir, 41, 55, &file, None);
            unsafe {
                libc::_exit(if clean { 0 } else { 1 });
            }
        }
        guard.after_fork(false);
        assert!(child > 0);
        let mut status = -1;
        assert_eq!(unsafe { libc::waitpid(child, &mut status, 0) }, child);
        assert_eq!(status, 0);
        assert_eq!(watcher(pin.fd), name);
        assert!(ready(fd));
        close_pending_reads();
        assert_eq!(watcher(pin.fd), 0);
        assert_eq!(watcher(fd), name);
        assert_eq!(&read(fd)[..8], &[7, 0, 0, 0, 41, 0, 0, 0]);
        assert!(local().pins.is_empty());
    }

    #[test]
    fn mac_bsd_dispatch_delivers_only_new_entries_and_closes_marked_watchers() {
        use crate::gen::{B_dup2, B_fcntl, B_open, B_read, B_readv};
        if !setup(true) {
            return;
        }
        let root = std::env::temp_dir().join(format!("oneios-watch-dispatch-{}", std::process::id()));
        std::fs::create_dir_all(root.join("Users")).unwrap();
        crate::path::set_root(&std::ffi::CString::new(root.as_os_str().as_encoded_bytes()).unwrap());
        let page = crate::vm::test_guest_page();
        store(page, b"/dev/fsevents\0");
        let dev = syscall(B_open, &[page, 0, 0]);
        assert_eq!(dev.err, 0);
        store(page, &CloneArgs { list: page + 32, count: 16, depth: 8, fd: page + 64 });
        store(page + 32, &[1u8; 16]);
        assert_eq!(syscall(B_ioctl, &[dev.v0, kClone as u64, page]), Sys::ok(0));
        let reader = unsafe { ((page + 64) as *const c_int).read() };
        let fd = reader as u64;
        let private = ENDPOINT.get().unwrap().fd.as_raw_fd() as u64;
        assert_eq!(syscall(B_close, &[private]), Sys::fail(d::EBADF_));
        assert_eq!(syscall(B_dup2, &[fd, private]), Sys::fail(d::EBADF_));
        assert_eq!(syscall(B_close, &[dev.v0]), Sys::ok(0));
        store(page, b"/Users/new\0");
        let create = || {
            let file = syscall(B_open, &[page, d::O_CREAT_ as u64, 0o644]);
            assert_eq!(file.err, 0);
            assert_eq!(syscall(B_close, &[file.v0]), Sys::ok(0));
        };
        create();
        assert!(ready(reader));
        assert!(syscall(B_read, &[fd, page + 128, 4096]).v0 > 0);
        assert_eq!(unsafe { ((page + 128) as *const i32).read() }, kCreateFile);
        create();
        assert!(!ready(reader));
        post(kDelete, 4, 9, &sample(), None);
        store(page, &[page + 128, 2048u64]);
        let result = syscall(B_readv, &[fd, page, 1]);
        assert_eq!(result.err, 0);
        assert!(result.v0 > 0);
        assert_eq!(unsafe { ((page + 128) as *const i32).read() }, kDelete);
        assert_eq!(syscall(B_fcntl, &[fd, 2, 1]), Sys::ok(0));
        crate::bsd::exec_pipes::close_marked();
        assert_eq!(unsafe { libc::fcntl(reader, libc::F_GETFD) }, -1);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn mac_fs_reports_only_successful_mutations_with_both_rename_names() {
        if !setup(true) {
            return;
        }
        use crate::gen::{B_link, B_mkdir, B_mkfifo, B_rename, B_renameatx_np, B_rmdir, B_symlink, B_unlink};
        let root = std::env::temp_dir().join(format!("oneios-fsevents-{}", std::process::id()));
        std::fs::create_dir_all(root.join("Users")).unwrap();
        crate::path::set_root(&std::ffi::CString::new(root.as_os_str().as_encoded_bytes()).unwrap());
        let reader = new_reader(32);
        let fd = reader.as_raw_fd();
        let a = crate::vm::test_guest_page();
        let b = a + 32;
        store(a, b"/Users/a\0");
        store(b, b"/Users/b\0");
        let contains = |bytes: &[u8], name: &[u8]| bytes.windows(name.len()).any(|s| s == name);
        let check = |kind: i32, name: &[u8]| {
            let bytes = read(fd);
            assert_eq!(&bytes[..4], &kind.to_ne_bytes());
            assert!(contains(&bytes, name));
            bytes
        };
        let first = b"/System/Volumes/Data/Users/a\0";
        let second = b"/System/Volumes/Data/Users/b\0";
        assert_eq!(syscall(B_mkdir, &[a, 0o755]), Sys::ok(0));
        let bytes = check(kCreateDir, first);
        assert!(contains(&bytes, &[9, 0, 4, 0, 2, 0, 0, 1]));
        assert_eq!(syscall(B_mkdir, &[a, 0o755]), Sys::fail(d::EEXIST_));
        assert_eq!(syscall(B_unlink, &[a]), Sys::fail(d::EPERM_));
        assert!(!ready(fd));
        assert_eq!(syscall(B_rename, &[a, b]), Sys::ok(0));
        let bytes = check(kRename, first);
        assert!(contains(&bytes, second));
        assert_eq!(syscall(B_mkdir, &[a, 0o755]), Sys::ok(0));
        check(kCreateDir, first);
        let cwd = d::AT_FDCWD_ as u64;
        assert_eq!(syscall(B_renameatx_np, &[cwd, a, cwd, b, 2]), Sys::ok(0));
        let bytes = check(kRename, first);
        for path in [first, second] {
            assert_eq!(bytes.windows(path.len()).filter(|s| *s == path).count(), 2);
        }
        assert_eq!(syscall(B_rmdir, &[a]), Sys::ok(0));
        check(kDelete, first);
        assert_eq!(syscall(B_rmdir, &[b]), Sys::ok(0));
        check(kDelete, second);
        assert_eq!(syscall(B_symlink, &[b, a]), Sys::ok(0));
        check(kCreateFile, first);
        assert_eq!(syscall(B_unlink, &[a]), Sys::ok(0));
        check(kDelete, first);
        assert_eq!(syscall(B_mkfifo, &[a, 0o600]), Sys::ok(0));
        check(kCreateFile, first);
        std::fs::remove_file(root.join("Users/a")).unwrap();
        std::fs::write(root.join("Users/a"), b"data").unwrap();
        assert_eq!(syscall(B_link, &[a, b]), Sys::ok(0));
        let bytes = check(kCreateFile, second);
        let mode = 12 + second.len() + 8 + 12 + 4;
        assert_ne!(u32::from_ne_bytes(bytes[mode..mode + 4].try_into().unwrap()) & kModeHardLink, 0);
        assert!(!ready(fd));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn only_a_cloned_descriptor_and_its_duplicates_have_a_current_id() {
        const GET: u64 = kGetCurrentId as u64;
        let _guard = crate::shm::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        crate::shm::init();
        crate::proc::init_first(1);
        let page = crate::vm::test_guest_page();
        let mut fds = [0; 2];
        assert_eq!(unsafe { libc::pipe(fds.as_mut_ptr()) }, 0);
        let pipe = fds[0] as u64;
        unsafe { (page as *mut u64).write(u64::MAX) };
        assert_eq!(syscall(B_ioctl, &[pipe, GET, page]), Sys::fail(d::ENOTTY_));
        note(fds[0]);
        let copy = syscall(B_dup, &[pipe]).v0;
        assert_eq!(syscall(B_ioctl, &[copy, GET, page]), Sys::ok(0));
        assert_eq!(unsafe { (page as *const u64).read() }, 0);
        assert_eq!(syscall(B_ioctl, &[copy, GET, 0]), Sys::fail(d::EFAULT_));
        assert_eq!(syscall(B_close, &[copy]), Sys::ok(0));
        assert!(!watched(copy as c_int) && watched(fds[0]));
        assert_eq!(syscall(B_close, &[pipe]), Sys::ok(0));
        assert!(!watched(fds[0]));
        assert_eq!(syscall(B_close, &[fds[1] as u64]), Sys::ok(0));
    }
}
