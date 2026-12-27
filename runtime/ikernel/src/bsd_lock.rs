// SPDX-License-Identifier: GPL-3.0-or-later

//! kernel/bsd_lock.h, kernel/bsd_lock.cpp (G1): fcntl's advisory record locks (namespace idroid::trap).
//!
//! Darwin and the host have the same lock model - a lock belongs to the process for the plain commands and to the
//! open file description for the F_OFD_* ones - so each command is the host's fcntl with Darwin's struct flock
//! converted. Only the owner pid a query reports is the guest's to say.

use core::ffi::c_int;
use core::mem::size_of;
use core::sync::atomic::{AtomicBool, Ordering};

use crate::darwin as d;
use crate::proc;
use crate::sys::errno;
use crate::trap::{copy_in, copy_out, Sys};

// <fcntl.h>: on a 64-bit host the *64 commands are the plain ones (F_GETLK64 == F_GETLK).
const F_GETLK64: c_int = libc::F_GETLK;
const F_SETLK64: c_int = libc::F_SETLK;
const F_SETLKW64: c_int = libc::F_SETLKW;
const F_OFD_GETLK: c_int = 36;
const F_OFD_SETLK: c_int = 37;
const F_OFD_SETLKW: c_int = 38;

/// Darwin's struct flock: start, len, pid, type (1 read, 2 unlock, 3 write), whence.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct DFlock {
    start: i64,
    len: i64,
    pid: i32,
    type_: i16,
    whence: i16,
}
const _: () = assert!(size_of::<DFlock>() == 24);

/// struct flocktimeout's timespec, after the flock.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct DTimespec {
    sec: i64,
    nsec: i64,
}

/// This process has asked for a record lock: from then on its own look at a file could drop one (exec_target.rs).
static g_record_lock: AtomicBool = AtomicBool::new(false);

pub fn took_record_lock() -> bool {
    g_record_lock.load(Ordering::SeqCst)
}
pub fn note_record_lock() {
    g_record_lock.store(true, Ordering::SeqCst);
}

/// The fcntl commands that lock: F_GETLK, F_SETLK, F_SETLKW, F_SETLKWTIMEOUT and their
/// F_OFD_* variants. arg is the guest address of Darwin's struct flock (struct
/// flocktimeout for the timed ones).
pub fn do_fcntl_lock(fd: c_int, cmd: c_int, arg: u64) -> Sys {
    let mut df = DFlock::default();
    if !copy_in((&raw mut df).cast(), arg, size_of::<DFlock>()) {
        return Sys::fail(d::EFAULT_);
    }
    // SAFETY: flock64 is plain data.
    let mut lf: libc::flock64 = unsafe { core::mem::zeroed() };
    // An unknown type must never become an unlock. XNU also accepts F_UNLCK in a query, where only a
    // conflicting writer is reported (iDroid #2731).
    lf.l_type = match df.type_ {
        1 => libc::F_RDLCK,
        2 if cmd == 7 || cmd == 92 => libc::F_RDLCK,
        2 => libc::F_UNLCK,
        3 => libc::F_WRLCK,
        _ => {
            // A bad descriptor answers EBADF ahead of the type check.
            // SAFETY: F_GETFD takes no argument.
            if unsafe { libc::fcntl(fd, libc::F_GETFD) } < 0 {
                return Sys::fail(d::err(errno()));
            }
            return Sys::fail(d::EINVAL_);
        }
    } as _;
    lf.l_whence = df.whence as _;
    lf.l_start = df.start;
    lf.l_len = df.len;
    lf.l_pid = 0;
    if matches!(cmd, 8 | 9) {
        note_record_lock(); // (the F_OFD_* ones belong to the descriptor: no other close drops them)
    }
    let mut lcmd = match cmd {
        7 => F_GETLK64,
        8 => F_SETLK64,
        9 => F_SETLKW64,
        90 => F_OFD_SETLK,
        91 => F_OFD_SETLKW,
        _ => F_OFD_GETLK,
    };
    if cmd == 10 || cmd == 93 {
        // struct flocktimeout: the flock, then a timespec. Linux has no timed lock wait: cap each sleep at
        // 5 ms and count the real time since the first conflict (iDroid #2561).
        let mut to = DTimespec::default();
        // The successful copy of df bounds arg + sizeof(df) in the guest range.
        if !copy_in((&raw mut to).cast(), arg + size_of::<DFlock>() as u64, size_of::<DTimespec>()) {
            return Sys::fail(d::EFAULT_);
        }
        if cmd == 10 {
            note_record_lock();
        }
        // Widen before scaling the guest's 64-bit seconds, and keep sub-millisecond timeouts.
        let timeout_ns = i128::from(to.sec) * 1_000_000_000 + i128::from(to.nsec);
        let mut start_ns: i128 = -1;
        lcmd = if cmd == 10 { F_SETLK64 } else { F_OFD_SETLK };
        loop {
            // SAFETY: fcntl with a live flock64.
            if unsafe { libc::fcntl(fd, lcmd, &mut lf as *mut libc::flock64) } == 0 {
                return Sys::ok(0);
            }
            let e = errno();
            if e != libc::EAGAIN && e != libc::EACCES {
                return Sys::fail(d::err(e));
            }
            // SAFETY: timespec is plain data.
            let mut now: libc::timespec = unsafe { core::mem::zeroed() };
            // SAFETY: clock_gettime writes the live timespec.
            unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut now) };
            let ns = i128::from(now.tv_sec) * 1_000_000_000 + i128::from(now.tv_nsec);
            if start_ns < 0 {
                start_ns = ns;
            }
            let left = timeout_ns - (ns - start_ns);
            if left <= 0 {
                return Sys::fail(d::ETIMEDOUT_);
            }
            const POLL_NS: i128 = 5_000_000;
            let delay = libc::timespec { tv_sec: 0, tv_nsec: left.min(POLL_NS) as _ };
            // SAFETY: nanosleep reads the live timespec and takes no remainder.
            if unsafe { libc::nanosleep(&delay, core::ptr::null_mut()) } < 0 && errno() != libc::EINTR {
                return Sys::fail(d::err(errno()));
            }
        }
    }
    // SAFETY: fcntl with a live flock64.
    if unsafe { libc::fcntl(fd, lcmd, &mut lf as *mut libc::flock64) } != 0 {
        return Sys::fail(d::err(errno()));
    }
    if cmd == 7 || cmd == 92 {
        let t = lf.l_type as c_int;
        df.type_ = if t == libc::F_RDLCK {
            1
        } else if t == libc::F_WRLCK {
            3
        } else {
            2
        };
        df.whence = lf.l_whence as i16;
        df.start = lf.l_start;
        df.len = lf.l_len;
        // XNU reports the owner process's pid, and -1 for a lock it cannot name one for
        // (an OFD or flock lock). The host's pid is not the guest's.
        df.pid = if lf.l_pid > 0 { proc::guest_pid_of(lf.l_pid) } else { lf.l_pid };
        if !copy_out(arg, (&raw const df).cast(), size_of::<DFlock>()) {
            return Sys::fail(d::EFAULT_);
        }
    }
    Sys::ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vm;
    use std::os::fd::{AsRawFd, FromRawFd};

    #[test]
    fn lock_queries_and_timeouts_use_accessible_guest_records() {
        // SAFETY: successful memfd_create returns an owned, seekable file.
        let raw = unsafe { libc::memfd_create(c"record-lock".as_ptr(), libc::MFD_CLOEXEC) };
        assert!(raw >= 0);
        let file = unsafe { std::fs::File::from_raw_fd(raw) };
        let fd = file.as_raw_fd();
        let page = vm::test_guest_page();
        let query = DFlock { type_: 1, ..DFlock::default() };
        let addr = page + 1;
        assert!(copy_out(addr, (&raw const query).cast(), size_of::<DFlock>()));
        assert_eq!(do_fcntl_lock(fd, 7, addr), Sys::ok(0));
        let mut result = DFlock::default();
        assert!(copy_in((&raw mut result).cast(), addr, size_of::<DFlock>()));
        assert_eq!(result.type_, 2);
        // SAFETY: change only this test's private guest page.
        unsafe {
            let host_page = libc::sysconf(libc::_SC_PAGESIZE) as u64;
            if host_page < vm::kPage {
                let boundary = page + host_page;
                let timed = boundary - size_of::<DFlock>() as u64;
                assert!(copy_out(timed, (&raw const query).cast(), size_of::<DFlock>()));
                assert_eq!(libc::mprotect(boundary as *mut _, host_page as usize, libc::PROT_NONE), 0);
                for command in [10, 93] {
                    assert_eq!(do_fcntl_lock(fd, command, timed), Sys::fail(d::EFAULT_));
                }
            }
            assert_eq!(libc::mprotect(page as *mut _, vm::kPage as usize, libc::PROT_READ), 0);
            assert_eq!(do_fcntl_lock(fd, 7, addr), Sys::fail(d::EFAULT_));
            assert_eq!(libc::mprotect(page as *mut _, vm::kPage as usize, libc::PROT_NONE), 0);
            for command in [7, 8, 10, 92, 93] {
                assert_eq!(do_fcntl_lock(fd, command, addr), Sys::fail(d::EFAULT_));
            }
            assert_eq!(libc::munmap(page as *mut _, vm::kPage as usize), 0);
        }
    }
}
