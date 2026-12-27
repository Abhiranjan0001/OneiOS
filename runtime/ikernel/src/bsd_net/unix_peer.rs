//! Darwin local peer identity for connected Unix sockets.
//!
//! Linux credentials are recorded when the peer connects or the pair is
//! created. They identify ordinary connected peers but do not follow a later
//! descriptor transfer or socket delegation like Darwin's last/effective pid.

use super::*;

fn host_peer_pid(fd: c_int) -> Result<pid_t, c_int> {
    unsafe {
        // SO_PEERCRED may return an all-zero credential for an unconnected
        // socket; ask for its peer first to preserve Darwin's ENOTCONN.
        let mut addr: sockaddr_storage = zeroed();
        let mut addr_len = size_of::<sockaddr_storage>() as socklen_t;
        if getpeername(fd, ptr::from_mut(&mut addr).cast(), &mut addr_len) != 0 {
            return Err(d::err(errno()));
        }
        let mut cred: ucred = zeroed();
        let mut cred_len = size_of::<ucred>() as socklen_t;
        if getsockopt(fd, SOL_SOCKET, SO_PEERCRED, ptr::from_mut(&mut cred).cast(), &mut cred_len) != 0 {
            return Err(d::err(errno()));
        }
        if cred_len != size_of::<ucred>() as socklen_t || cred.pid <= 0 {
            return Err(d::err(ESRCH));
        }
        Ok(cred.pid)
    }
}

pub(super) fn option_with_mapper(fd: c_int, value: u64, size: u64, get: bool, map: impl FnOnce(pid_t) -> i32) -> Sys {
    if !get {
        return Sys::fail(d::ENOPROTOOPT_);
    }
    let host_pid = match host_peer_pid(fd) {
        Ok(pid) => pid,
        Err(e) => return Sys::fail(e),
    };
    let pid = map(host_pid);
    if pid <= 0 {
        // Never expose an Android host PID or invent an identity for a peer.
        return Sys::fail(d::err(ESRCH));
    }
    let mut capacity = 0u32;
    if !crate::bsd_sysctl::copy_in(ptr::from_mut(&mut capacity).cast(), size, size_of::<u32>()) {
        return Sys::fail(d::EFAULT_);
    }
    let written = capacity.min(size_of::<i32>() as u32);
    if (written != 0 && !crate::bsd_sysctl::copy_out(value, ptr::from_ref(&pid).cast(), written as usize))
        || !crate::bsd_sysctl::copy_out(size, ptr::from_ref(&written).cast(), size_of::<u32>())
    {
        return Sys::fail(d::EFAULT_);
    }
    Sys::ok(0)
}

pub(super) fn option(fd: c_int, value: u64, size: u64, get: bool) -> Sys {
    option_with_mapper(fd, value, size, get, crate::proc::guest_pid_of_signal_safe)
}
