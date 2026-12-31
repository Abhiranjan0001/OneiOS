// SPDX-License-Identifier: GPL-3.0-or-later

//! Darwin System V shared memory. Guest identifiers are scoped to this boot.
//! A private file in the same scratch directory as IOSurfaces supplies the
//! pages on Android, where the host SysV IPC syscalls may be unavailable.

use crate::trap::Sys;
use crate::{bsd_aio, darwin as d, lock, memobj, path, proc, shm, sys::errno, trap, vm};
use core::ffi::c_int;
use core::mem::{offset_of, size_of};
use core::ptr;
use core::sync::atomic::{AtomicPtr, Ordering};
use std::ffi::{CStr, CString};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};

const CREATE: c_int = 0o1000;
const EXCLUSIVE: c_int = 0o2000;
const RDONLY: c_int = 0o10000;
const ROUND: c_int = 0o20000;
const MAX_SIZE: u64 = 256 << 20;
const SEGMENTS: usize = 128;
const ATTACHMENTS: usize = 2048;

// Darwin arm64 shmid_ds is packed to 4-byte alignment, including time_t.
#[repr(C, packed(4))]
#[derive(Default, Clone, Copy)]
struct Info {
    uid: u32,
    gid: u32,
    creator: u32,
    group: u32,
    mode: u16,
    seq: u16,
    key: i32,
    size: u64,
    lpid: i32,
    cpid: i32,
    count: u16,
    pad: u16,
    atime: i64,
    dtime: i64,
    ctime: i64,
    internal: u64,
}
const _: () = assert!(
    size_of::<Info>() == 76
        && offset_of!(Info, size) == 24
        && offset_of!(Info, count) == 40
        && offset_of!(Info, atime) == 44
        && offset_of!(Info, internal) == 68
);

#[derive(Default, Clone, Copy)]
struct Segment {
    info: Info,
    removed: bool,
}

impl Segment {
    fn id(&self, slot: usize) -> i32 {
        (i32::from(self.info.seq) << 16) | slot as i32
    }

    fn clear(&mut self) {
        let seq = self.info.seq;
        *self = Self::default();
        self.info.seq = seq;
    }
}

#[derive(Default, Clone, Copy)]
struct Attachment {
    pid: i32,
    id: i32,
    addr: u64,
    len: u64,
}

struct Data {
    segments: [Segment; SEGMENTS],
    attached: [Attachment; ATTACHMENTS],
}

impl Data {
    fn segment(&mut self, id: i32) -> Option<&mut Segment> {
        let slot = (id & 0xffff) as usize;
        self.segments.get_mut(slot).filter(|s| s.info.size != 0 && s.id(slot) == id)
    }

    fn drop_mapping(&mut self, index: usize, explicit: bool) {
        let a = core::mem::take(&mut self.attached[index]);
        if let Some(s) = self.segment(a.id) {
            s.info.count -= 1;
            if a.addr != 0 {
                s.info.dtime = now();
                if explicit {
                    s.info.lpid = a.pid;
                }
            }
            if s.removed && s.info.count == 0 {
                s.clear();
            }
        }
    }

    fn release(&mut self, pid: i32) {
        for i in 0..ATTACHMENTS {
            if self.attached[i].pid == pid {
                self.drop_mapping(i, false);
            }
        }
    }

    // Reserve every slot before cloning any record. A failed fork must
    // leave all counts unchanged. The attachment limit also bounds count.
    fn inherit(&mut self, parent: i32, child: i32) -> bool {
        let needed = self.attached.iter().filter(|a| a.pid == parent && a.addr != 0).count();
        if self.attached.iter().filter(|a| a.pid == 0).count() < needed {
            return false;
        }
        let mut free = 0;
        for i in 0..ATTACHMENTS {
            let a = self.attached[i];
            if a.pid != parent || a.addr == 0 {
                continue;
            }
            let Some(s) = self.segment(a.id) else {
                self.release(child);
                return false;
            };
            s.info.count += 1;
            while self.attached[free].pid != 0 {
                free += 1;
            }
            self.attached[free] = Attachment { pid: child, ..a };
            free += 1;
        }
        true
    }
}

struct Table {
    lock: shm::Lock,
    data: Data,
}
static TABLE: AtomicPtr<Table> = AtomicPtr::new(ptr::null_mut());
// Serialize address space changes with the fork snapshot, without holding
// the shared table lock over vm operations or the host fork.
static LOCAL: lock::Lock = lock::Lock::new();

pub fn init() {
    TABLE.store(shm::make::<Table>(1), Ordering::Release);
}

fn locked<R>(f: impl FnOnce(&mut Data) -> R) -> Option<R> {
    let t = TABLE.load(Ordering::Acquire);
    if t.is_null() {
        return None;
    }
    // SAFETY: the arena holds the zero-initialized table for the boot.
    // Only the owner of the shared lock borrows the data.
    unsafe {
        let _guard = shm::Hold::new(&(*t).lock);
        Some(f(&mut (*t).data))
    }
}

pub fn before_fork(child: Option<i32>) -> Option<lock::Hold<'static>> {
    let guard = lock::Hold::new(&LOCAL);
    if let Some(child) = child {
        let parent = proc::self_pid();
        if !locked(|t| t.inherit(parent, child)).unwrap_or(true) {
            return None;
        }
    }
    Some(guard)
}

pub fn release(pid: i32) {
    if pid > 0 {
        locked(|t| t.release(pid));
    }
}

fn now() -> i64 {
    // SAFETY: time(NULL) has no preconditions.
    unsafe { libc::time(ptr::null_mut()) as i64 }
}

#[derive(Clone, Copy)]
struct Caller {
    uid: u32,
    gid: u32,
    pid: i32,
}

impl Caller {
    fn current() -> Self {
        // SAFETY: read this task's credential before taking the shared lock.
        let c = unsafe { &*proc::cred() };
        Self { uid: c.euid, gid: c.egid, pid: proc::self_pid() }
    }
    fn owner(self, info: &Info) -> bool {
        self.uid == 0 || self.uid == info.uid || self.uid == info.creator
    }
    fn permitted(self, info: &Info, mask: u16) -> bool {
        if self.uid == 0 {
            return true;
        }
        let shift = if self.owner(info) {
            6
        } else if self.gid == info.gid || self.gid == info.group {
            3
        } else {
            0
        };
        (info.mode >> shift) & mask == mask
    }
}

fn backing(id: i32) -> Result<CString, c_int> {
    let mut buf = path::shm_dir().to_bytes().to_vec();
    buf.extend_from_slice(format!("/sysv-shm-{}-{}", id & 0xffff, id >> 16).as_bytes());
    if buf.len() >= path::kMax {
        return Err(d::ENAMETOOLONG_);
    }
    CString::new(buf).map_err(|_| d::EINVAL_)
}

fn open(file: &CStr, flags: c_int) -> Result<OwnedFd, c_int> {
    // SAFETY: a terminated internal path. Successful open transfers one fd.
    let fd = unsafe { libc::open(file.as_ptr(), flags | libc::O_NOFOLLOW | libc::O_CLOEXEC, 0o600) };
    if fd < 0 {
        return Err(d::err(errno()));
    }
    Ok(unsafe { OwnedFd::from_raw_fd(fd) })
}

fn create_file(id: i32, len: u64) -> Result<(), c_int> {
    let file = backing(id)?;
    let dir = path::shm_dir();
    // SAFETY: both paths belong to this boot's private scratch directory.
    unsafe {
        if libc::mkdir(dir.as_ptr(), 0o700) == 0 {
            if libc::chmod(dir.as_ptr(), 0o700) != 0 {
                return Err(d::err(errno()));
            }
        } else if errno() != libc::EEXIST {
            return Err(d::err(errno()));
        }
        let fd = open(&file, libc::O_RDWR | libc::O_CREAT | libc::O_EXCL)?;
        if libc::fchmod(fd.as_raw_fd(), 0o600) != 0 || libc::ftruncate(fd.as_raw_fd(), len as libc::off_t) != 0 {
            let e = d::err(errno());
            libc::unlink(file.as_ptr());
            return Err(e);
        }
    }
    Ok(())
}

pub fn get(key: i32, size: u64, flags: c_int) -> Sys {
    let who = Caller::current();
    let _local = lock::Hold::new(&LOCAL);
    locked(|t| {
        if proc::ending() {
            return Sys::fail(d::EINTR_);
        }
        if key != 0 {
            if let Some((slot, s)) =
                t.segments.iter().enumerate().find(|(_, s)| s.info.size != 0 && s.info.key == key && !s.removed)
            {
                if !who.permitted(&s.info, (flags >> 6) as u16 & 6) {
                    return Sys::fail(d::EACCES_);
                }
                if size > s.info.size {
                    return Sys::fail(d::EINVAL_);
                }
                if flags & (CREATE | EXCLUSIVE) == CREATE | EXCLUSIVE {
                    return Sys::fail(d::EEXIST_);
                }
                return Sys::ok(s.id(slot) as u64);
            }
            if flags & CREATE == 0 {
                return Sys::fail(d::ENOENT_);
            }
        }
        if !(1..=MAX_SIZE).contains(&size) {
            return Sys::fail(d::EINVAL_);
        }
        let Some(slot) = t.segments.iter().position(|s| s.info.size == 0) else {
            return Sys::fail(d::ENOSPC_);
        };
        let seq = (t.segments[slot].info.seq % 0x7fff) + 1;
        let s = Segment {
            info: Info {
                seq,
                uid: who.uid,
                gid: who.gid,
                creator: who.uid,
                group: who.gid,
                key,
                size,
                mode: flags as u16 & 0o777,
                cpid: who.pid,
                ctime: now(),
                ..Default::default()
            },
            removed: false,
        };
        let id = s.id(slot);
        let Some(_fd_guard) = bsd_aio::try_private_open() else { return Sys::fail(d::EAGAIN_) };
        if let Err(e) = create_file(id, vm::round_up(size)) {
            return Sys::fail(e);
        }
        t.segments[slot] = s;
        Sys::ok(id as u64)
    })
    .unwrap_or(Sys::fail(d::ENOMEM_))
}

pub fn attach(id: i32, requested: u64, flags: c_int) -> Sys {
    let who = Caller::current();
    let readonly = flags & RDONLY != 0;
    let _local = lock::Hold::new(&LOCAL);
    let Some(_fd_guard) = bsd_aio::try_private_open() else { return Sys::fail(d::EAGAIN_) };
    // Acquire an fd and reserve a count before dropping the table lock.
    // IPC_RMID may unlink the file afterward, while existing mappings stay valid.
    let reserve = locked(|t| {
        if proc::ending() {
            return Err(d::EINTR_);
        }
        let i = t.attached.iter().position(|a| a.pid == 0).ok_or(d::EMFILE_)?;
        let s = t.segment(id).filter(|s| !s.removed).ok_or(d::EINVAL_)?;
        if !who.permitted(&s.info, if readonly { 4 } else { 6 }) {
            return Err(d::EACCES_);
        }
        let fd = open(&backing(id)?, if readonly { libc::O_RDONLY } else { libc::O_RDWR })?;
        let len = vm::round_up(s.info.size);
        s.info.count += 1;
        t.attached[i] = Attachment { pid: who.pid, id, addr: 0, len };
        Ok((i, fd, len))
    })
    .unwrap_or(Err(d::ENOMEM_));
    let (index, fd, len) = match reserve {
        Ok(r) => r,
        Err(e) => return Sys::fail(e),
    };
    let map = || {
        let addr = if requested == 0 {
            let a = vm::allocate(len, vm::kAllocHint, vm::kPage);
            if a == 0 {
                return Err(d::ENOMEM_);
            }
            a
        } else {
            let a = if flags & ROUND != 0 { vm::round_down(requested) } else { requested };
            if !vm::claim_if_free(a, len) {
                return Err(d::EINVAL_);
            }
            a
        };
        let prot = if readonly { libc::PROT_READ } else { libc::PROT_READ | libc::PROT_WRITE };
        // SAFETY: the allocator reserved a free, page-aligned guest range.
        let p = unsafe {
            libc::mmap(addr as *mut _, len as usize, prot, libc::MAP_SHARED | libc::MAP_FIXED, fd.as_raw_fd(), 0)
        };
        if p == libc::MAP_FAILED {
            let e = d::err(errno());
            vm::release(addr, len);
            return Err(e);
        }
        memobj::bump_maps_gen(addr, addr + len);
        Ok(addr)
    };
    let mapped = map();
    drop(fd);
    drop(_fd_guard);
    let published = locked(|t| {
        let a = t.attached[index];
        if a.pid != who.pid || a.id != id || a.addr != 0 {
            return false;
        }
        if let Ok(addr) = mapped {
            t.attached[index].addr = addr;
            let s = t.segment(id).expect("reserved System V segment");
            s.info.atime = now();
            s.info.lpid = who.pid;
        } else {
            t.drop_mapping(index, false);
        }
        true
    })
    .unwrap_or(false);
    match mapped {
        Ok(addr) if published => Sys::ok(addr),
        Ok(addr) => {
            vm::release(addr, len);
            Sys::fail(d::EINTR_)
        }
        Err(e) => Sys::fail(e),
    }
}

pub fn detach(addr: u64) -> Sys {
    if addr == 0 {
        return Sys::fail(d::EINVAL_);
    }
    let pid = proc::self_pid();
    let _local = lock::Hold::new(&LOCAL);
    let result = locked(|t| {
        if proc::ending() {
            return Err(d::EINTR_);
        }
        let i = t.attached.iter().position(|a| a.pid == pid && a.addr == addr).ok_or(d::EINVAL_)?;
        let len = t.attached[i].len;
        t.drop_mapping(i, true);
        Ok(len)
    });
    match result.unwrap_or(Err(d::ENOMEM_)) {
        Ok(len) => {
            vm::release(addr, len);
            Sys::ok(0)
        }
        Err(e) => Sys::fail(e),
    }
}

pub fn control(id: i32, command: i32, arg: u64) -> Sys {
    let who = Caller::current();
    let result = locked(|t| {
        if proc::ending() {
            return Err(d::EINTR_);
        }
        let s = t.segment(id).filter(|s| !s.removed).ok_or(d::EINVAL_)?;
        match command {
            0 | 1 if !who.owner(&s.info) => Err(d::EPERM_),
            0 => {
                let file = backing(id)?;
                // SAFETY: this non-guest name belongs to the active generation.
                if unsafe { libc::unlink(file.as_ptr()) } != 0 && errno() != libc::ENOENT {
                    return Err(d::err(errno()));
                }
                s.removed = true;
                s.info.key = 0;
                s.info.ctime = now();
                if s.info.count == 0 {
                    s.clear();
                }
                Ok(None)
            }
            1 => {
                let mut next = Info::default();
                if !trap::copy_in(ptr::from_mut(&mut next).cast(), arg, size_of::<Info>()) {
                    return Err(d::EFAULT_);
                }
                s.info.uid = next.uid;
                s.info.gid = next.gid;
                s.info.mode = next.mode & 0o777;
                s.info.ctime = now();
                Ok(None)
            }
            2 if !who.permitted(&s.info, 4) => Err(d::EACCES_),
            2 => Ok(Some(s.info)),
            _ => Err(d::EINVAL_),
        }
    });
    match result.unwrap_or(Err(d::ENOMEM_)) {
        Ok(Some(info)) if !trap::copy_out(arg, ptr::from_ref(&info).cast(), size_of::<Info>()) => Sys::fail(d::EFAULT_),
        Ok(_) => Sys::ok(0),
        Err(e) => Sys::fail(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session(check: impl FnOnce()) {
        if !crate::kevent::tests::isolated_kevent_test() {
            return;
        }
        let root = std::env::temp_dir().join(format!("oneios-sysv-{}", std::process::id()));
        std::fs::create_dir(&root).unwrap();
        path::set_shm_parent(&CString::new(root.as_os_str().as_encoded_bytes()).unwrap());
        shm::init();
        crate::ipc::init(1);
        proc::init_first(1);
        init();
        check();
        std::fs::remove_dir(root.join(".ikernel-shm")).unwrap();
        std::fs::remove_dir(root).unwrap();
    }

    fn stat(id: i32, p: u64) -> Info {
        assert_eq!(control(id, 2, p), Sys::ok(0));
        let mut out = Info::default();
        assert!(trap::copy_in(ptr::from_mut(&mut out).cast(), p, size_of::<Info>()));
        out
    }

    #[test]
    fn segment_lookup_control_and_generation_are_darwin_scoped() {
        session(|| {
            let p = vm::test_guest_page() + 1;
            let invalid = Sys::fail(d::EINVAL_);
            assert_eq!(get(0, 0, 0), invalid);
            assert_eq!(get(0, MAX_SIZE + 1, 0), invalid);
            assert_eq!(get(7, 8, 0), Sys::fail(d::ENOENT_));
            let id = get(7, 59, CREATE | 0o660).v0 as i32;
            assert!(id > 0);
            assert_eq!(get(7, 60, 0), invalid);
            assert_eq!(get(7, 0, 0), Sys::ok(id as u64));
            assert_eq!(get(7, 1, CREATE | EXCLUSIVE), Sys::fail(d::EEXIST_));
            assert_eq!(control(id, 2, u64::MAX), Sys::fail(d::EFAULT_));
            assert_eq!(control(id, 1, 0), Sys::fail(d::EFAULT_));
            let mut info = stat(id, p);
            assert_eq!((info.size, info.count, info.mode, info.internal), (59, 0, 0o660, 0));
            info.mode = 0o7640;
            assert!(trap::copy_out(p, ptr::from_ref(&info).cast(), size_of::<Info>()));
            assert_eq!(control(id, 1, p), Sys::ok(0));
            let info = stat(id, p);
            assert_eq!(info.mode, 0o640);
            let other = Caller { uid: info.uid + 1, gid: info.gid, pid: 7 };
            assert!(other.permitted(&info, 4));
            assert!(!other.permitted(&info, 6));
            assert_eq!(control(id, 0, 0), Sys::ok(0));
            let next = get(7, 1, CREATE | 0o600).v0 as i32;
            assert_ne!(next, id);
            assert_eq!(control(id, 2, p), invalid);
            assert_eq!(control(next, 0, 0), Sys::ok(0));
        });
    }

    #[test]
    fn mappings_share_pages_and_survive_removal_until_the_last_detach() {
        session(|| {
            let p = vm::test_guest_page();
            let id = get(0, vm::kPage + 1, 0o600).v0 as i32;
            let rw = attach(id, 0, 0);
            assert_eq!(rw.err, 0);
            assert_eq!(attach(id, rw.v0, 0), Sys::fail(d::EINVAL_));
            assert_eq!(attach(id, rw.v0 + 1, 0), Sys::fail(d::EINVAL_));
            let ro = attach(id, rw.v0 + 4 * vm::kPage + 1, ROUND | RDONLY);
            assert_eq!(ro, Sys::ok(rw.v0 + 4 * vm::kPage));
            assert!(trap::copy_out(rw.v0 + vm::kPage, ptr::from_ref(&43u8).cast(), 1));
            let mut byte = 0u8;
            assert!(trap::copy_in(ptr::from_mut(&mut byte).cast(), ro.v0 + vm::kPage, 1));
            assert_eq!(byte, 43);
            assert!(!trap::copy_out(ro.v0, ptr::from_ref(&1u8).cast(), 1));
            assert_eq!(stat(id, p).count, 2);
            let child = before_fork(Some(20)).unwrap();
            drop(child);
            assert_eq!(stat(id, p).count, 4);
            release(20);
            release(20);
            assert_eq!(stat(id, p).count, 2);
            assert_eq!(control(id, 0, 0), Sys::ok(0));
            assert_eq!(attach(id, 0, 0), Sys::fail(d::EINVAL_));
            assert_eq!(detach(rw.v0), Sys::ok(0));
            assert_eq!(detach(rw.v0), Sys::fail(d::EINVAL_));
            assert!(trap::copy_in(ptr::from_mut(&mut byte).cast(), ro.v0 + vm::kPage, 1));
            assert_eq!(byte, 43);
            assert_eq!(detach(ro.v0), Sys::ok(0));
            assert!(locked(|t| t.segment(id).is_none()).unwrap());
        });
    }
}
