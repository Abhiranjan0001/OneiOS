// SPDX-License-Identifier: GPL-3.0-or-later

//! Darwin SO_NECP_ATTRIBUTES, keyed by the Linux socket's open description.
//! Cookies survive dup, fork and descriptor passing.
use super::*;
use core::sync::atomic::{AtomicBool, AtomicPtr, AtomicUsize};

const TYPES: [u8; 5] = [7, 11, 13, 12, 8];
const MAX_STRING: usize = 253;
const MAX_INPUT: usize = (5 + MAX_STRING) * 4;
const BUCKETS: usize = 4096;
const MAX_SOCKETS: usize = 65536;

#[derive(Clone, Copy)]
#[repr(C)]
struct Attributes {
    lengths: [u8; 5],
    values: [[u8; MAX_STRING]; 5],
}

#[repr(C)]
struct Entry {
    cookie: u64,
    inode: u64,
    attrs: Attributes,
    delegated_pid: i32,
    delegated_started_us: u64,
    next: *mut Entry,
}

#[repr(C)]
struct Table {
    lock: shm::Lock,
    count: usize,
    buckets: [*mut Entry; BUCKETS],
}

static TABLE: AtomicPtr<Table> = AtomicPtr::new(ptr::null_mut());
static PROVIDER_DELEGATED: AtomicBool = AtomicBool::new(false);
static DELEGATE_DENIED: AtomicUsize = AtomicUsize::new(0);

pub(super) fn init() {
    TABLE.store(shm::make::<Table>(1), Ordering::Release);
}

fn bucket(cookie: u64) -> usize {
    (cookie as usize ^ (cookie >> 32) as usize) & (BUCKETS - 1)
}

// Only run under pressure. Keep entries if any process's descriptors cannot
// be inspected. Inode reuse can retain an entry but cannot select it, because
// lookups also require the socket's unique cookie.
unsafe fn reap(table: &mut Table) {
    use std::collections::HashSet;
    let Ok(processes) = std::fs::read_dir("/proc") else { return };
    let mut live = HashSet::new();
    for process in processes {
        let Ok(process) = process else { return };
        if !process.file_name().to_string_lossy().bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        let Ok(fds) = std::fs::read_dir(process.path().join("fd")) else {
            // A process may have exited during the scan. Be conservative.
            return;
        };
        for fd in fds {
            let Ok(fd) = fd else { return };
            let Ok(link) = std::fs::read_link(fd.path()) else { return };
            let name = link.to_string_lossy();
            if let Some(inode) = name.strip_prefix("socket:[").and_then(|s| s.strip_suffix(']')) {
                if let Ok(inode) = inode.parse::<u64>() {
                    live.insert(inode);
                }
            }
        }
    }
    for bucket in &mut table.buckets {
        let mut link = ptr::from_mut(bucket);
        while !(*link).is_null() {
            let entry = *link;
            if !live.contains(&(*entry).inode) {
                *link = (*entry).next;
                shm::free(entry.cast());
                table.count -= 1;
            } else {
                link = ptr::addr_of_mut!((*entry).next);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn context_updates_preserve_the_domain() {
        let empty = Attributes { lengths: [0; 5], values: [[0; MAX_STRING]; 5] };
        let attrs = update(empty, b"\x07\x0b\0\0\0example.com");
        assert_eq!(&attrs.values[0][..11], b"example.com");
        let attrs = update(attrs, b"\x0d\x03\0\0\0ctx");
        assert_eq!(attrs.lengths, [11, 0, 3, 0, 0]);
        let attrs = update(attrs, b"\x08\x01\0\0\0a");
        assert_eq!(attrs.lengths, [0, 0, 0, 0, 1]);
    }
}

fn with_attrs<T>(fd: c_int, f: impl FnOnce(&mut Table, *mut Entry, u64) -> T) -> Option<T> {
    let cookie = socket_cookie(fd)?;
    let table = TABLE.load(Ordering::Acquire);
    if table.is_null() {
        return None;
    }
    // SAFETY: the shared lock protects the hash table and all its entries.
    unsafe {
        let _hold = shm::Hold::new(&(*table).lock);
        let t = &mut *table;
        let mut p = t.buckets[bucket(cookie)];
        while !p.is_null() && (*p).cookie != cookie {
            p = (*p).next;
        }
        Some(f(t, p, cookie))
    }
}

// SAFETY: the caller holds the table lock and entry belongs to that table.
unsafe fn ensure_entry(table: &mut Table, entry: *mut Entry, cookie: u64, fd: c_int) -> Result<*mut Entry, c_int> {
    if !entry.is_null() {
        return Ok(entry);
    }
    if table.count >= MAX_SOCKETS {
        reap(table);
    }
    if table.count >= MAX_SOCKETS {
        return Err(d::ENOSPC_);
    }
    let mut st: libc::stat = zeroed();
    if libc::fstat(fd, &mut st) != 0 {
        return Err(d::EBADF_);
    }
    let i = bucket(cookie);
    let p = shm::make::<Entry>(1);
    *p = Entry {
        cookie,
        inode: st.st_ino as u64,
        attrs: Attributes { lengths: [0; 5], values: [[0; MAX_STRING]; 5] },
        delegated_pid: 0,
        delegated_started_us: 0,
        next: table.buckets[i],
    };
    table.buckets[i] = p;
    table.count += 1;
    Ok(p)
}

pub(super) fn delegated_pid(fd: c_int) -> Option<i32> {
    let (pid, started) = with_attrs(fd, |_, entry, _| unsafe {
        if entry.is_null() {
            (0, 0)
        } else {
            ((*entry).delegated_pid, (*entry).delegated_started_us)
        }
    })?;
    if pid <= 0 {
        return None;
    }
    let info = crate::proc::info_with_path(pid, &mut [])?;
    (!info.exited && info.started_us == started).then_some(pid)
}

/// Darwin SO_DELEGATED records the process on whose behalf a socket is used.
pub(super) fn delegate_option(fd: c_int, addr: u64, len: u64, get: bool) -> Sys {
    use crate::bsd_sysctl::{copy_in, copy_out};
    let mut pid = 0i32;
    if get {
        let mut cap = 0u32;
        if !copy_in(ptr::from_mut(&mut cap).cast(), len, 4) {
            return Sys::fail(d::EFAULT_);
        }
        if cap < 4 {
            return Sys::fail(d::EINVAL_);
        }
        pid = delegated_pid(fd).unwrap_or(0);
        if !copy_out(addr, ptr::from_ref(&pid).cast(), 4) || !copy_out(len, ptr::from_ref(&4u32).cast(), 4) {
            return Sys::fail(d::EFAULT_);
        }
        return Sys::ok(0);
    }
    if len != 4 {
        return Sys::fail(d::EINVAL_);
    }
    if !copy_in(ptr::from_mut(&mut pid).cast(), addr, 4) {
        return Sys::fail(d::EFAULT_);
    }
    if pid == 0 {
        return Sys::fail(d::EINVAL_);
    }
    let Some(info) = crate::proc::info_with_path(pid, &mut []).filter(|p| !p.exited) else {
        return Sys::fail(d::err(libc::ESRCH));
    };
    if pid != crate::proc::self_pid() && crate::proc::cred_copy().euid != 0 {
        let exe = cbuf(unsafe { &*crate::g_exe_path.get() });
        if !crate::trap::entitlement(exe, c"com.apple.private.network.socket-delegate", &mut [0; 8]) {
            if DELEGATE_DENIED.fetch_add(1, Ordering::Relaxed) < 8 {
                logf!("ikernel: socket delegation denied: pid %d target %d", crate::proc::self_pid(), pid);
            }
            return Sys::fail(d::EACCES_);
        }
    }
    let mut path = [0; 512];
    if pid != crate::proc::self_pid()
        && crate::proc::info_with_path(pid, &mut path).is_some()
        && super::utun::is_tunnel_provider(&path)
        && !PROVIDER_DELEGATED.swap(true, Ordering::Relaxed)
    {
        logf!("ikernel: tunnel provider socket delegation active: pid %d", pid);
    }
    match with_attrs(fd, |table, entry, cookie| unsafe {
        if pid == crate::proc::self_pid() && entry.is_null() {
            return Ok(());
        }
        let entry = ensure_entry(table, entry, cookie, fd)?;
        (*entry).delegated_pid = if pid == crate::proc::self_pid() { 0 } else { pid };
        (*entry).delegated_started_us = info.started_us;
        Ok(())
    }) {
        Some(Ok(())) => Sys::ok(0),
        Some(Err(e)) => Sys::fail(e),
        None => Sys::fail(d::err(ENODEV)),
    }
}

pub(super) fn domain(fd: c_int) -> [u8; MAX_STRING] {
    with_attrs(fd, |_, entry, _| unsafe {
        if entry.is_null() {
            [0; MAX_STRING]
        } else {
            (*entry).attrs.values[0]
        }
    })
    .unwrap_or([0; MAX_STRING])
}

fn update(mut attrs: Attributes, bytes: &[u8]) -> Attributes {
    let mut values: [Option<&[u8]>; 5] = [None; 5];
    let mut rest = bytes;
    let mut count = 0;
    while let Some(header) = rest.get(..5) {
        let len = u32::from_ne_bytes(header[1..5].try_into().unwrap()) as usize;
        let Some((value, next)) = rest[5..].split_at_checked(len) else { break };
        if let Some(i) = TYPES.iter().position(|&t| t == header[0]) {
            values[i] = Some(value);
        }
        count += 1;
        rest = next;
    }
    let context_only = count == 1 && rest.is_empty() && values[2].is_some();
    for (i, value) in values.into_iter().enumerate() {
        if context_only && i != 2 {
            continue;
        }
        attrs.values[i].fill(0);
        if let Some(value) = value.filter(|v| v.len() <= MAX_STRING) {
            attrs.values[i][..value.len()].copy_from_slice(value);
            attrs.lengths[i] = value.len() as u8;
        } else {
            attrs.lengths[i] = 0;
        }
    }
    attrs
}

pub(super) fn option(fd: c_int, addr: u64, len: u64, get: bool) -> Sys {
    use crate::bsd_sysctl::{copy_in, copy_out};
    if get {
        if len == 0 || !vm::range_in_guest(len, size_of::<u32>() as u64) {
            return Sys::fail(d::EFAULT_);
        }
        let cap = unsafe { gp::<u32>(len).read_unaligned() } as usize;
        let bytes = with_attrs(fd, |_, entry, _| {
            let mut out = Vec::new();
            if !entry.is_null() {
                // SAFETY: entry is protected by the table lock.
                let attrs = unsafe { &(*entry).attrs };
                for (i, &ty) in TYPES.iter().enumerate() {
                    let n = attrs.lengths[i] as usize;
                    if n != 0 {
                        out.push(ty);
                        out.extend_from_slice(&(n as u32).to_ne_bytes());
                        out.extend_from_slice(&attrs.values[i][..n]);
                    }
                }
            }
            out
        })
        .unwrap_or_default();
        let n = bytes.len().min(cap);
        if n != 0 && !copy_out(addr, bytes.as_ptr().cast(), n) {
            return Sys::fail(d::EFAULT_);
        }
        unsafe { gp::<u32>(len).write_unaligned(n as u32) };
        return Sys::ok(0);
    }
    if len == 0 || len > MAX_INPUT as u64 {
        return Sys::ok(0);
    }
    let mut bytes = vec![0; len as usize];
    if !copy_in(bytes.as_mut_ptr().cast(), addr, bytes.len()) {
        return Sys::fail(d::EFAULT_);
    }
    let result = with_attrs(fd, |table, entry, cookie| unsafe {
        let empty = Attributes { lengths: [0; 5], values: [[0; MAX_STRING]; 5] };
        let attrs = update(if entry.is_null() { empty } else { (*entry).attrs }, &bytes);
        if entry.is_null() {
            if attrs.lengths.iter().all(|&n| n == 0) {
                return Ok(());
            }
            let p = ensure_entry(table, entry, cookie, fd)?;
            (*p).attrs = attrs;
        } else {
            (*entry).attrs = attrs;
        }
        Ok(())
    });
    match result {
        Some(Ok(())) => Sys::ok(0),
        Some(Err(e)) => Sys::fail(e),
        None => Sys::fail(d::err(ENODEV)),
    }
}
