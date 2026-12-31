// SPDX-License-Identifier: GPL-3.0-or-later

//! kernel/bsd_proc.cpp (G1): proc_info (namespace idroid::trap). The queries about this process that libSystem,
//! libdispatch and Foundation make about themselves.

use core::ffi::c_int;
use core::sync::atomic::Ordering;

use crate::bsd_net::tcp_endpoints;
use crate::darwin as d;
use crate::global::cbuf;
use crate::loader;
use crate::path;
use crate::proc;
use crate::trap::{Ctx, Sys};
use crate::{bsd_fs, bsd_net, memobj, vm};

pub(crate) fn proc_number(name: &[u8]) -> Option<c_int> {
    if name.is_empty() {
        return None;
    }
    name.iter().try_fold(0i32, |v, &b| {
        if !b.is_ascii_digit() {
            return None;
        }
        v.checked_mul(10)?.checked_add(i32::from(b - b'0'))
    })
}

#[test]
fn proc_number_accepts_only_complete_nonnegative_decimal_ids() {
    for name in [b"".as_slice(), b"+1", b"-1", b"1a", b" 2", b"2147483648", b"99999999999999999"] {
        assert_eq!(proc_number(name), None);
    }
    assert_eq!(proc_number(b"0"), Some(0));
    assert_eq!(proc_number(b"2147483647"), Some(i32::MAX));
}

fn exe_name(path: &[u8]) -> &[u8] {
    match path.iter().rposition(|&b| b == b'/') {
        Some(s) => &path[s + 1..],
        None => path,
    }
}

/// copy_out(buf, cap, src, len) of bsd_proc.cpp's anonymous namespace.
fn copy_out(buf: u64, cap: u64, src: &[u8]) -> Sys {
    let len = src.len();
    if cap < len as u64 {
        return Sys::fail(d::ENOMEM_);
    }
    if buf == 0 {
        return Sys::fail(d::EFAULT_);
    }
    // SAFETY: as the C++: buf is the guest's buffer of cap bytes.
    unsafe { core::ptr::copy_nonoverlapping(src.as_ptr(), buf as usize as *mut u8, len) };
    Sys::ok(len as u64)
}

fn proc_name(dst: &mut [u8], src: &[u8]) {
    let n = src.len().min(dst.len().saturating_sub(1));
    dst[..n].copy_from_slice(&src[..n]);
    dst[n..].fill(0);
}

#[test]
fn proc_name_terminates_both_info_widths() {
    for len in [16, 32] {
        let mut buf = [0xff; 32];
        for n in [0, len - 1, len, len + 1] {
            proc_name(&mut buf[..len], &[b'a'; 33][..n]);
            assert_eq!(buf[..len].iter().position(|&b| b == 0), Some(n.min(len - 1)));
        }
    }
}

fn put_u32s(b: &mut [u8], v: &[u32]) {
    for (i, x) in v.iter().enumerate() {
        b[i * 4..i * 4 + 4].copy_from_slice(&x.to_ne_bytes());
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
struct TaskCounters {
    resident: u64,
    user: u64,
    system: u64,
    faults: u32,
    pageins: u32,
    threads: i32,
}

fn mach_ticks(ticks: u64, hz: u64) -> u64 {
    let scaled = u128::from(ticks) * u128::from(crate::commpage::kFrequency);
    scaled.checked_div(u128::from(hz)).unwrap_or(0).min(u128::from(u64::MAX)) as u64
}

// Linux /proc/PID/stat fields are numbered from 1. The comm field may
// contain spaces, newlines, non-UTF-8 bytes and closing parentheses.
fn parse_task_stat(line: &[u8], hz: u64, page_size: u64) -> Option<TaskCounters> {
    let end = line.iter().rposition(|&c| c == b')')?;
    let tail = core::str::from_utf8(&line[end + 1..]).ok()?.strip_suffix('\n')?;
    if tail.contains(['\r', '\n']) {
        return None;
    }
    let mut tokens = tail.split_ascii_whitespace();
    let mut field = [""; 25];
    for f in &mut field[3..] {
        *f = tokens.next()?;
        if f.starts_with('+') {
            return None;
        }
    }
    let minor = field[10].parse::<u64>().ok()?;
    let major = field[12].parse::<u64>().ok()?;
    let user = field[14].parse::<u64>().ok()?;
    let system = field[15].parse::<u64>().ok()?;
    let threads = field[20].parse::<i64>().ok()?;
    // Validate the Linux virtual size, but never expose its PROT_NONE reservation.
    field[23].parse::<u64>().ok()?;
    let pages = field[24].parse::<i64>().ok()?;
    Some(TaskCounters {
        resident: (pages.max(0) as u64).saturating_mul(page_size),
        user: mach_ticks(user, hz),
        system: mach_ticks(system, hz),
        // Darwin exports the low 32 bits of these monotonically increasing counts.
        faults: (minor as u32).wrapping_add(major as u32),
        pageins: major as u32,
        threads: threads.clamp(0, i64::from(i32::MAX)) as i32,
    })
}

fn task_counters(host: i32) -> Option<TaskCounters> {
    use std::io::Read;
    if host <= 0 {
        return None;
    }
    // SAFETY: sysconf takes no pointers.
    let hz = unsafe { libc::sysconf(libc::_SC_CLK_TCK) };
    if hz <= 0 {
        return None;
    }
    let mut f = std::fs::File::open(format!("/proc/{host}/stat")).ok()?;
    let mut line = [0; 1024];
    let n = loop {
        match f.read(&mut line) {
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            result => break result.ok()?,
        }
    };
    parse_task_stat(&line[..n], hz as u64, vm::host_page())
}

fn guest_virtual_size(host: i32, local: bool) -> u64 {
    if local {
        return vm::mapped_bytes();
    }
    let maps = std::ffi::CString::new(format!("/proc/{host}/maps")).unwrap();
    let mut total = 0u64;
    let top = vm::guest_hi();
    memobj::visit_maps_in(&maps, vm::kGuestLo, |lo, hi, _, prot, _, _| {
        if lo >= top {
            return false;
        }
        if prot != libc::PROT_NONE {
            total += hi.min(top).saturating_sub(lo.max(vm::kGuestLo));
        }
        true
    });
    total
}

fn task_info(host: i32, local: bool) -> [u8; 96] {
    // Preserve the old sizes when procfs is unavailable or a record is incomplete.
    let mut b = [0; 96];
    let mut virtual_size = 1u64 << 32;
    let mut resident = 64u64 << 20;
    if let Some(stat) = task_counters(host) {
        resident = stat.resident;
        virtual_size = guest_virtual_size(host, local).max(resident);
        b[16..24].copy_from_slice(&stat.user.to_ne_bytes());
        b[24..32].copy_from_slice(&stat.system.to_ne_bytes());
        put_u32s(&mut b[52..60], &[stat.faults, stat.pageins]);
        b[84..88].copy_from_slice(&stat.threads.to_ne_bytes());
    }
    b[..8].copy_from_slice(&virtual_size.to_ne_bytes());
    b[8..16].copy_from_slice(&resident.to_ne_bytes());
    b
}

/// Darwin proc_uniqidentifierinfo, also the tail of proc_bsdinfowithuniqid.
fn unique_info(pid: i32, info: &proc::Info) -> [u8; 56] {
    let mut b = [0; 56];
    b[..16].copy_from_slice(&info.uuid);
    b[16..24].copy_from_slice(&(pid as u64).to_ne_bytes());
    b[24..32].copy_from_slice(&(info.ppid as u64).to_ne_bytes());
    b[32..36].copy_from_slice(&1i32.to_ne_bytes()); // idversion, as in proc_info_extended_id
    b
}

/// proc_info_extended_id(callnum, pid, flavor, flags, ext_id, arg, buffer, buffersize): the
/// same queries, answered only if the pid still names the process the caller means
/// (PIF_COMPARE_IDVERSION 1: ext_id is its idversion; PIF_COMPARE_UNIQUEID 2: its unique
/// id). Here every process has idversion 1 and its pid as unique id.
pub fn proc_info_extended_id(c: &mut Ctx, a: &[u64]) -> Sys {
    let flags = a[3] as u32;
    if (flags & 3) == 3 {
        return Sys::fail(d::EINVAL_);
    }
    if a[0] as c_int == 2 {
        let pid = if a[1] as i32 != 0 { a[1] as i32 } else { proc::self_pid() };
        if ((flags & 1) != 0 && a[4] != 1) || ((flags & 2) != 0 && a[4] != pid as u64) {
            return Sys::fail(d::ESRCH_);
        }
    }
    let b: [u64; 6] = [a[0], a[1], a[2], a[5], a[6], a[7]];
    proc_info(c, &b)
}

/// Whether the caller may look into another process: itself, or root.
fn can_inspect(pid: i32) -> bool {
    pid == proc::self_pid() || proc::cred_copy().euid == 0
}

const PRIVATE_FD_BASE: c_int = 2000; // matches bsd_misc::FILEPORT_MIN_FD and gpu::PLAIN_PRIVATE_FD

fn fd_type_of(st: &libc::stat) -> u32 {
    match st.st_mode & libc::S_IFMT {
        libc::S_IFSOCK => 2,                                                // PROX_FDTYPE_SOCKET
        libc::S_IFIFO => 6,                                                 // PROX_FDTYPE_PIPE
        libc::S_IFREG | libc::S_IFDIR | libc::S_IFCHR | libc::S_IFBLK => 1, // PROX_FDTYPE_VNODE
        _ => 5,                                                             // PROX_FDTYPE_KQUEUE / anon
    }
}

fn is_hidden_fd(target: i32, caller: i32, fd: c_int, self_dir_fd: c_int) -> bool {
    if fd < 0 || fd == self_dir_fd || fd == crate::log::kLogFd || fd >= PRIVATE_FD_BASE {
        return true;
    }
    if target == caller {
        return bsd_net::is_internal_fd(fd);
    }
    false
}

fn visible_fd_count_for_host_pid(target: i32, caller: i32, hp: c_int) -> u32 {
    if hp <= 0 {
        return 0;
    }
    let Ok(dirpath) = std::ffi::CString::new(format!("/proc/{hp}/fd")) else {
        return 0;
    };
    // SAFETY: opendir/readdir/closedir on /proc/<hp>/fd.
    unsafe {
        let dir = libc::opendir(dirpath.as_ptr());
        if dir.is_null() {
            return 0;
        }
        let mut count = 0u32;
        let skip = if target == caller { libc::dirfd(dir) } else { -1 };
        loop {
            let ent = libc::readdir(dir);
            if ent.is_null() {
                break;
            }
            let name = core::ffi::CStr::from_ptr((*ent).d_name.as_ptr());
            let Some(fd) = proc_number(name.to_bytes()) else { continue };
            if !is_hidden_fd(target, caller, fd, skip) {
                count = count.saturating_add(1);
            }
        }
        libc::closedir(dir);
        count
    }
}

/// proc_pidinfo clients size their PROC_PIDLISTFDS buffer from pbi_nfiles.
/// Count only slots visible through that same query.
fn visible_fd_count(target: i32, caller: i32) -> u32 {
    if !can_inspect(target) {
        return 0;
    }
    visible_fd_count_for_host_pid(target, caller, proc::host_pid_of(target))
}

fn fill_socket_fd_info(b: &mut [u8; 24 + 768], st: &libc::stat, fd: c_int, same_process: bool) {
    let ftype: u32 = 2;
    b[16..20].copy_from_slice(&ftype.to_ne_bytes());
    put_vinfo_stat(&mut b[24..24 + 136], st);
    let handle = st.st_ino as u64;
    b[24 + 136..24 + 144].copy_from_slice(&handle.to_ne_bytes()); // soi_so
    let mut family: i32 = 0; // AF_UNSPEC when remote metadata is unavailable
    let mut stype: i32 = 0;
    let mut proto: i32 = 0;
    let mut kind: i32 = 0; // SOCKINFO_GENERIC
    if same_process {
        // SAFETY: getsockopt into local c_int buffers.
        unsafe {
            let mut hdom: c_int = 0;
            let mut slen = core::mem::size_of::<c_int>() as libc::socklen_t;
            if libc::getsockopt(fd, libc::SOL_SOCKET, libc::SO_DOMAIN, (&raw mut hdom).cast(), &mut slen) == 0 {
                if hdom == libc::AF_UNIX {
                    family = 1;
                    kind = 3; // SOCKINFO_UN
                } else if hdom == libc::AF_INET {
                    family = 2;
                    kind = 1; // SOCKINFO_IN
                } else if hdom == libc::AF_INET6 {
                    family = 30;
                    kind = 1; // SOCKINFO_IN
                }
            }
            slen = core::mem::size_of::<c_int>() as libc::socklen_t;
            if libc::getsockopt(fd, libc::SOL_SOCKET, libc::SO_TYPE, (&raw mut stype).cast(), &mut slen) != 0 {
                stype = 0;
            }
            slen = core::mem::size_of::<c_int>() as libc::socklen_t;
            if libc::getsockopt(fd, libc::SOL_SOCKET, libc::SO_PROTOCOL, (&raw mut proto).cast(), &mut slen) != 0 {
                proto = 0;
            }
            if kind == 1 && stype == libc::SOCK_STREAM {
                kind = 2; // SOCKINFO_TCP
            }
            if proto == libc::IPPROTO_TCP {
                tcp_endpoints::connected(fd);
            }
        }
    }
    if let Some(tcp) = tcp_endpoints::lookup(st) {
        // bsd/sys/proc_info.h: socket_info.soi_proto.pri_tcp, with
        // network-order ports and IPv4 in the last four bytes of in4in6_addr.
        family = if tcp.family == libc::AF_INET { 2 } else { 30 };
        stype = libc::SOCK_STREAM;
        proto = libc::IPPROTO_TCP;
        kind = 2;
        let ip = &mut b[24 + 240..];
        let foreign = i32::from(tcp.remote_port);
        let local = i32::from(tcp.local_port);
        ip[0..4].copy_from_slice(&foreign.to_ne_bytes());
        ip[4..8].copy_from_slice(&local.to_ne_bytes());
        ip[24] = if tcp.family == libc::AF_INET { 1 } else { 2 };
        ip[32..48].copy_from_slice(&tcp.remote);
        ip[48..64].copy_from_slice(&tcp.local);
        ip[80] = tcp.state; // tcpsi_state
        b[24 + 144..24 + 152].copy_from_slice(&handle.to_ne_bytes()); // soi_pcb
        b[24 + 168] = if tcp.state == 4 { 2 } else { 0 }; // SOI_S_ISCONNECTED
    }
    b[24 + 152..24 + 156].copy_from_slice(&stype.to_ne_bytes()); // soi_type
    b[24 + 156..24 + 160].copy_from_slice(&proto.to_ne_bytes()); // soi_protocol
    b[24 + 160..24 + 164].copy_from_slice(&family.to_ne_bytes()); // soi_family
    b[24 + 232..24 + 236].copy_from_slice(&kind.to_ne_bytes()); // soi_kind
}

/// A host path as the guest names it, into a field of MAXPATHLEN bytes; "/" for one outside its root.
fn guest_path_field(host: &[u8], out: &mut [u8]) {
    let guest = match host.strip_prefix(path::root().to_bytes()) {
        Some([]) | None => b"/".as_slice(),
        Some(rest) if rest[0] == b'/' => rest,
        Some(_) => b"/",
    };
    let n = guest.len().min(out.len() - 1);
    out[..n].copy_from_slice(&guest[..n]);
}

/// PROC_PIDREGIONPATHINFO, its 2 and 3, and PROC_PIDREGIONPATH (flavors 8, 22, 23 and 31): the first mapping that
/// ends past the address `arg`, only a file's for all but flavor 8; for flavor 23 the first of a file on the volume
/// `arg`. The answer is a proc_regioninfo (96 bytes) and a vnode_info_path (1176), or for 31 a proc_regionpath: the
/// start, the length and the path.
fn region_path(pid: i32, flavor: c_int, arg: u64, buf: u64, cap: u64) -> Sys {
    let host = proc::host_pid_of(pid);
    if host <= 0 {
        return Sys::fail(d::ESRCH_);
    }
    if !can_inspect(pid) {
        return Sys::fail(d::EPERM_);
    }
    let maps = std::ffi::CString::new(format!("/proc/{host}/maps")).unwrap();
    let start = if flavor == 23 { vm::kGuestLo } else { arg.max(vm::kGuestLo) };
    let mut b = [0u8; 96 + 1176];
    let region = memobj::guest_region(&maps, start, |r| {
        if r.prot == 0 || r.lo < vm::kGuestHi && r.path.is_empty() && flavor != 8 {
            return false;
        }
        flavor != 23
            || r.lo >= vm::kGuestHi
            || std::ffi::CString::new(&*r.path).is_ok_and(|p| bsd_fs::volume_dev(&p) as u32 as u64 == arg)
    });
    let Some(region) = region else { return Sys::fail(d::ESRCH_) };
    let Some(region) = region.filter(|r| r.lo < vm::kGuestHi) else { return Sys::fail(d::EINVAL_) };
    let memobj::Region { lo, hi, offset: off, prot, shared, path } = &region;
    // Pages of the cache with a patched read of the thread pointer are from a memory file: named as the cache's.
    let (file, off) =
        crate::loader::tsd::region_source(path, *lo, *hi).map_or((&path[..], *off), |(p, o)| (p.to_bytes(), o));
    let (lo, prot, shared) = (*lo, *prot, *shared);
    let Ok(host_path) = std::ffi::CString::new(file) else { return Sys::fail(d::EINVAL_) };
    let size = hi - lo;
    if flavor == 31 {
        b[..8].copy_from_slice(&lo.to_ne_bytes());
        b[8..16].copy_from_slice(&size.to_ne_bytes());
        guest_path_field(file, &mut b[16..16 + 1024]);
        return copy_out(buf, cap, &b[..16 + 1024]);
    }
    // Protection, maximum protection, inheritance (copy), flags (PROC_REGION_SHARED) and offset.
    put_u32s(&mut b[..16], &[prot as u32, 7, 1, u32::from(shared)]);
    b[16..24].copy_from_slice(&off.to_ne_bytes());
    let share_mode: u32 = if shared { 4 } else { 2 }; // SM_TRUESHARED, SM_PRIVATE
    b[60..64].copy_from_slice(&share_mode.to_ne_bytes());
    b[80..88].copy_from_slice(&lo.to_ne_bytes());
    b[88..96].copy_from_slice(&size.to_ne_bytes());
    if !file.is_empty() {
        // SAFETY: zero is a valid stat, which stat(2) fills.
        let mut st: libc::stat = unsafe { core::mem::zeroed() };
        if unsafe { libc::stat(host_path.as_ptr(), &mut st) } == 0 {
            d::sealed_volume_times(&host_path, &mut st);
            put_vinfo_stat(&mut b[96..96 + 136], &st);
            b[232..236].copy_from_slice(&bsd_fs::vnode_type(st.st_mode).to_ne_bytes());
        }
        guest_path_field(file, &mut b[248..]);
    }
    copy_out(buf, cap, &b)
}

/// struct vinfo_stat, the first 136 bytes of a vnode_info.
fn put_vinfo_stat(b: &mut [u8], st: &libc::stat) {
    put_u32s(&mut b[..4], &[st.st_dev as u32]);
    b[4..6].copy_from_slice(&(st.st_mode as u16).to_ne_bytes());
    b[6..8].copy_from_slice(&(st.st_nlink as u16).to_ne_bytes());
    b[8..16].copy_from_slice(&(st.st_ino as u64).to_ne_bytes());
    put_u32s(&mut b[16..24], &[st.st_uid, st.st_gid]);
    let times = [
        st.st_atime as i64,
        st.st_atime_nsec as i64,
        st.st_mtime as i64,
        st.st_mtime_nsec as i64,
        st.st_ctime as i64,
        st.st_ctime_nsec as i64,
        st.st_ctime as i64, // the birth time
        st.st_ctime_nsec as i64,
        st.st_size as i64,
        st.st_blocks as i64,
    ];
    for (field, v) in b[24..104].chunks_exact_mut(8).zip(times) {
        field.copy_from_slice(&v.to_ne_bytes());
    }
    put_u32s(&mut b[104..108], &[st.st_blksize as u32]);
    put_u32s(&mut b[116..120], &[st.st_rdev as u32]);
}

/// proc_info(callnum, pid, flavor, arg, buffer, buffersize)
pub fn proc_info(_c: &mut Ctx, a: &[u64]) -> Sys {
    let call = a[0] as c_int;
    let pid = a[1] as c_int;
    let flavor = a[2] as c_int;
    let buf = a[4];
    let cap = a[5];
    match call {
        15 => {
            // PROC_INFO_CALL_SET_DYLD_IMAGES: dyld replaces the disk anchor after entering the cache.
            if pid != proc::self_pid() || cap > u32::MAX as u64 || !proc::register_dyld_info(buf, cap) {
                Sys::fail(d::EINVAL_)
            } else {
                Sys::ok(0)
            }
        }
        1 => {
            // LISTPIDS
            if buf == 0 {
                return Sys::ok(4 * 64);
            }
            let p = proc::self_pid();
            copy_out(buf, cap, &p.to_ne_bytes())
        }
        2 => {
            // PIDINFO
            let caller = proc::self_pid();
            let pid = if pid == 0 { caller } else { pid };
            let mut target_path = [0u8; 512];
            let Some(info) = proc::info_with_path(pid, &mut target_path) else {
                return Sys::fail(d::ESRCH_);
            };
            let tpath = cbuf(&target_path).to_bytes();
            let cr = info.cred;
            match flavor {
                1 => {
                    // PROC_PIDLISTFDS: array of { int32_t proc_fd; uint32_t proc_fdtype; }
                    let hp = proc::host_pid_of(pid);
                    if hp <= 0 {
                        return Sys::fail(d::ESRCH_);
                    }
                    if !can_inspect(pid) {
                        return Sys::fail(d::EPERM_);
                    }
                    let bufsize = cap as i32;
                    if buf != 0 && bufsize < 0 {
                        return Sys::fail(d::ENOMEM_);
                    }
                    let Ok(dirpath) = std::ffi::CString::new(format!("/proc/{hp}/fd")) else {
                        return Sys::ok(0);
                    };
                    #[repr(C)]
                    #[derive(Clone, Copy)]
                    struct FdEnt {
                        fd: i32,
                        ftype: u32,
                    }
                    let mut fds = Vec::<FdEnt>::new();
                    // SAFETY: directory scan of /proc/<hp>/fd and stat of each numeric entry.
                    unsafe {
                        let dir = libc::opendir(dirpath.as_ptr());
                        if dir.is_null() {
                            return Sys::ok(0);
                        }
                        let skip = if pid == caller { libc::dirfd(dir) } else { -1 };
                        loop {
                            let ent = libc::readdir(dir);
                            if ent.is_null() {
                                break;
                            }
                            let name = core::ffi::CStr::from_ptr((*ent).d_name.as_ptr());
                            let Some(fd) = proc_number(name.to_bytes()) else { continue };
                            if is_hidden_fd(pid, caller, fd, skip) {
                                continue;
                            }
                            let Ok(fpath) = std::ffi::CString::new(format!("/proc/{hp}/fd/{fd}")) else {
                                continue;
                            };
                            let mut st: libc::stat = core::mem::zeroed();
                            if libc::stat(fpath.as_ptr(), &mut st) != 0 {
                                continue;
                            }
                            fds.push(FdEnt { fd, ftype: fd_type_of(&st) });
                        }
                        libc::closedir(dir);
                    }
                    let total = fds.len() * core::mem::size_of::<FdEnt>();
                    if buf == 0 {
                        return Sys::ok(total as u64);
                    }
                    let fit =
                        ((bufsize as usize / core::mem::size_of::<FdEnt>()) * core::mem::size_of::<FdEnt>()).min(total);
                    if fit != 0 && !crate::trap::copy_out(buf, fds.as_ptr().cast(), fit) {
                        return Sys::fail(d::EFAULT_);
                    }
                    Sys::ok(fit as u64)
                }
                3 | 18 => {
                    // PROC_PIDTBSDINFO or PROC_PIDT_BSDINFOWITHUNIQID
                    let mut b = [0u8; 136 + 56];
                    let v: [u32; 12] = [
                        0x10, /*LP64*/
                        2,    /*SRUN*/
                        0,
                        pid as u32,
                        info.ppid as u32,
                        cr.euid,
                        cr.egid,
                        cr.ruid,
                        cr.rgid,
                        cr.svuid,
                        cr.svgid,
                        0,
                    ];
                    put_u32s(&mut b[..48], &v);
                    proc_name(&mut b[48..64], exe_name(tpath));
                    proc_name(&mut b[64..96], exe_name(tpath));
                    let nfiles = visible_fd_count(pid, caller);
                    b[96..100].copy_from_slice(&nfiles.to_ne_bytes());
                    let pgid = pid as u32;
                    b[100..104].copy_from_slice(&pgid.to_ne_bytes());
                    b[120..128].copy_from_slice(&(info.started_us / 1_000_000).to_ne_bytes());
                    b[128..136].copy_from_slice(&(info.started_us % 1_000_000).to_ne_bytes());
                    if flavor == 3 {
                        return copy_out(buf, cap, &b[..136]);
                    }
                    b[136..].copy_from_slice(&unique_info(pid, &info));
                    copy_out(buf, cap, &b)
                }
                13 => {
                    // PROC_PIDT_SHORTBSDINFO
                    let mut b = [0u8; 64];
                    let v: [u32; 4] = [pid as u32, info.ppid as u32, pid as u32, 2];
                    put_u32s(&mut b[..16], &v);
                    proc_name(&mut b[16..32], exe_name(tpath));
                    let tail: [u32; 7] = [0x10 /*LP64*/, cr.euid, cr.egid, cr.ruid, cr.rgid, cr.svuid, cr.svgid];
                    put_u32s(&mut b[32..60], &tail);
                    copy_out(buf, cap, &b)
                }
                11 => {
                    // PROC_PIDPATHINFO: copies the NUL-terminated path and returns 0
                    let len = tpath.len() + 1;
                    if cap < len as u64 {
                        return Sys::fail(d::ENOMEM_);
                    }
                    // SAFETY: the guest's buffer of cap bytes; target_path holds the NUL at tpath.len().
                    unsafe { core::ptr::copy_nonoverlapping(target_path.as_ptr(), buf as usize as *mut u8, len) };
                    Sys::ok(0)
                }
                17 => copy_out(buf, cap, &unique_info(pid, &info)), // PROC_PIDUNIQIDENTIFIERINFO
                4 => {
                    // PROC_PIDTASKINFO: virtual/resident size, times, counts
                    if !can_inspect(pid) {
                        return Sys::fail(d::EPERM_);
                    }
                    if cap < 96 {
                        return Sys::fail(d::ENOMEM_);
                    }
                    let b = task_info(if info.exited { -1 } else { proc::host_pid_of(pid) }, pid == caller);
                    if !crate::trap::copy_out(buf, b.as_ptr().cast(), b.len()) {
                        return Sys::fail(d::EFAULT_);
                    }
                    Sys::ok(b.len() as u64)
                }
                30 => {
                    // PROC_PIDPLATFORMINFO: the platform the binary was built for
                    let platform: u32 = loader::g_platform.load(Ordering::Relaxed);
                    copy_out(buf, cap, &platform.to_ne_bytes())
                }
                20 => {
                    // PROC_PIDCOALITIONINFO: resource and jetsam coalition ids, then reserved
                    let v: [u64; 5] = [1, 2, 0, 0, 0];
                    let mut b = [0u8; 40];
                    for (i, x) in v.iter().enumerate() {
                        b[i * 8..i * 8 + 8].copy_from_slice(&x.to_ne_bytes());
                    }
                    copy_out(buf, cap, &b)
                }
                24 | 25 => {
                    // PROC_PIDEXITREASONINFO / BASICINFO: packed, with an optional
                    // caller-owned kcdata address. No variable data is retained.
                    let mut b = [0u8; 32];
                    let len = if flavor == 24 { 32 } else { 24 };
                    if cap < len as u64 {
                        return Sys::fail(d::ENOMEM_);
                    }
                    let reason = match proc::child_exit_reason(pid) {
                        Ok(r) => r,
                        Err(e) => return Sys::fail(e),
                    };
                    if flavor == 24 {
                        if !crate::trap::copy_in(b.as_mut_ptr().cast(), buf, len) {
                            return Sys::fail(d::EFAULT_);
                        }
                        if b[24..] == [0; 8] {
                            return Sys::fail(d::ENOMEM_);
                        }
                    }
                    b[..4].copy_from_slice(&reason.namespace.to_ne_bytes());
                    b[4..12].copy_from_slice(&reason.code.to_ne_bytes());
                    b[12..20].copy_from_slice(&reason.flags.to_ne_bytes());
                    b[20..24].fill(0);
                    if !crate::trap::copy_out(buf, b.as_ptr().cast(), len) {
                        return Sys::fail(d::EFAULT_);
                    }
                    Sys::ok(len as u64)
                }
                8 | 22 | 23 | 31 => region_path(pid, flavor, a[3], buf, cap),
                _ => {
                    ilog!(kMissing, "proc_info pidinfo flavor %d", flavor);
                    Sys::fail(d::ENOTSUP_)
                }
            }
        }
        3 => {
            // PROC_INFO_CALL_PIDFDINFO(pid, flavor, fd, buffer, buffersize)
            let caller = proc::self_pid();
            let target = if pid != 0 { pid } else { caller };
            let hp = proc::host_pid_of(target);
            if hp <= 0 {
                return Sys::fail(d::ESRCH_);
            }
            if !can_inspect(target) {
                return Sys::fail(d::EPERM_);
            }
            let fd = a[3] as c_int;
            if is_hidden_fd(target, caller, fd, -1) {
                return Sys::fail(d::EBADF_);
            }
            let Ok(fpath) = std::ffi::CString::new(format!("/proc/{hp}/fd/{fd}")) else {
                return Sys::fail(d::EBADF_);
            };
            // SAFETY: zeroed stat filled by libc::stat.
            let mut st: libc::stat = unsafe { core::mem::zeroed() };
            if unsafe { libc::stat(fpath.as_ptr(), &mut st) } != 0 {
                return Sys::fail(d::EBADF_);
            }
            let actual_type = fd_type_of(&st);
            match flavor {
                1 | 2 => {
                    // PROC_PIDFDVNODEINFO / PROC_PIDFDVNODEPATHINFO
                    if actual_type != 1 {
                        return Sys::fail(d::EBADF_);
                    }
                    let mut b = [0u8; 24 + 152 + 1024];
                    b[16..20].copy_from_slice(&actual_type.to_ne_bytes());
                    if flavor == 2 || d::g_macos_ssv.load(Ordering::Relaxed) {
                        let mut link = [0u8; path::kMax];
                        // SAFETY: leave room for cbuf's terminator.
                        let n = unsafe { libc::readlink(fpath.as_ptr(), link.as_mut_ptr().cast(), link.len() - 1) };
                        if n > 0 {
                            d::sealed_volume_times(cbuf(&link), &mut st);
                            if flavor == 2 {
                                guest_path_field(&link[..n as usize], &mut b[24 + 152..]);
                            }
                        }
                    }
                    put_vinfo_stat(&mut b[24..24 + 136], &st);
                    b[24 + 136..24 + 140].copy_from_slice(&bsd_fs::vnode_type(st.st_mode).to_ne_bytes());
                    let sz = if flavor == 1 { 24 + 152 } else { 24 + 152 + 1024 };
                    copy_out(buf, cap, &b[..sz])
                }
                3 => {
                    // PROC_PIDFDSOCKETINFO: proc_fileinfo (24) + socket_info (768) = 792
                    if (st.st_mode & libc::S_IFMT) != libc::S_IFSOCK {
                        return Sys::fail(d::ENOTSOCK_);
                    }
                    let mut b = [0u8; 24 + 768];
                    fill_socket_fd_info(&mut b, &st, fd, target == caller);
                    copy_out(buf, cap, &b)
                }
                6 => {
                    // PROC_PIDFDPIPEINFO: proc_fileinfo (24) + pipe_info (160)
                    if (st.st_mode & libc::S_IFMT) != libc::S_IFIFO {
                        return Sys::fail(d::EBADF_);
                    }
                    let mut b = [0u8; 24 + 160];
                    b[16..20].copy_from_slice(&6u32.to_ne_bytes());
                    put_vinfo_stat(&mut b[24..24 + 136], &st);
                    let handle = st.st_ino as u64;
                    b[24 + 136..24 + 144].copy_from_slice(&handle.to_ne_bytes());
                    copy_out(buf, cap, &b)
                }
                7 => {
                    // PROC_PIDFDKQUEUEINFO: proc_fileinfo (24) + kqueue_info (144)
                    if actual_type != 5 {
                        return Sys::fail(d::EBADF_);
                    }
                    let mut b = [0u8; 24 + 144];
                    b[16..20].copy_from_slice(&5u32.to_ne_bytes());
                    put_vinfo_stat(&mut b[24..24 + 136], &st);
                    copy_out(buf, cap, &b)
                }
                _ => Sys::fail(d::ENOTSUP_),
            }
        }
        9 => {
            // PIDRUSAGE: counters common to all rusage_info versions. No maps walk.
            const kSizes: [u32; 7] = [96, 144, 160, 248, 296, 304, 464];
            if !(0..=6).contains(&flavor) {
                return Sys::fail(d::EINVAL_);
            }
            let host = proc::host_pid_of(pid);
            if pid <= 0 || host <= 0 {
                return Sys::fail(d::ESRCH_);
            }
            if !can_inspect(pid) {
                return Sys::fail(d::EPERM_);
            }
            let mut usage = [0u64; 58];
            if let Some(stat) = task_counters(host) {
                usage[2] = stat.user;
                usage[3] = stat.system;
                usage[6] = u64::from(stat.pageins);
                usage[8] = stat.resident;
                if flavor >= 3 {
                    usage[20] = stat.user.saturating_add(stat.system);
                }
            }
            if !crate::trap::copy_out(buf, usage.as_ptr().cast(), kSizes[flavor as usize] as usize) {
                return Sys::fail(d::EFAULT_);
            }
            Sys::ok(0)
        }
        8 => proc::dirty_control(pid, flavor, a[3] as u32),
        // SETCONTROL, SET_DYLD_IMAGES, UDATA_INFO
        5 | 0xf | 0xe => Sys::ok(0),
        _ => {
            ilog!(kMissing, "proc_info call %d flavor %d", call, flavor);
            Sys::fail(d::ENOTSUP_)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proc_stat_finds_the_last_parenthesis_and_scales_guest_counters() {
        let line = b"12 (one )\xff two\n) S\t1 2 3 4 5 6 11 0 3 0 250 1 0 0 0 0 7 0 100 40960 5 0\n";
        assert_eq!(
            parse_task_stat(line, 100, 4096),
            Some(TaskCounters {
                resident: 20480,
                user: 60_000_000,
                system: 240_000,
                faults: 14,
                pageins: 3,
                threads: 7,
            })
        );
        assert!(parse_task_stat(&line[..line.len() - 1], 100, 4096).is_none());
        assert!(parse_task_stat(b"12 (cut) S 1 2 3\n", 100, 4096).is_none());
        assert_eq!(mach_ticks(u64::MAX, crate::commpage::kFrequency), u64::MAX);
        assert_eq!(mach_ticks(u64::MAX, 100), u64::MAX);
        assert_eq!(mach_ticks(100, 0), 0);
    }

    #[test]
    fn proc_stat_rejects_overflow_before_publishing_any_field() {
        let parse = |user: &str, threads: &str, pages: &str| {
            let line = format!("1 (x) R 1 2 3 4 5 6 {} 0 2 0 {user} 0 0 0 0 0 {threads} 0 0 0 {pages}\n", u64::MAX);
            parse_task_stat(line.as_bytes(), 100, 4096)
        };
        for bad in ["", "-1", "+2", "12x", "18446744073709551616", "184467440737095516150"] {
            assert!(parse(bad, "7", "1").is_none());
        }
        for bad in ["-", "+1", "9223372036854775808", "-9223372036854775809"] {
            assert!(parse("0", bad, "1").is_none());
            assert!(parse("0", "7", bad).is_none());
        }
        let hi = parse("18446744073709551615", "2147483648", "9223372036854775807").unwrap();
        assert_eq!((hi.user, hi.resident, hi.threads, hi.faults), (u64::MAX, u64::MAX, i32::MAX, 1));
        let lo = parse("0", "-3", "-9223372036854775808").unwrap();
        assert_eq!((lo.threads, lo.resident), (0, 0));
    }

    #[test]
    fn proc_stat_reaches_taskinfo_and_rusage_in_guest_memory() {
        let _guard = crate::shm::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        crate::shm::init();
        proc::init_first(42);
        let out = vm::test_guest_page();
        let query = |call, flavor, ptr, cap| {
            let mut ctx = Ctx { uc: core::ptr::null_mut(), th: core::ptr::null_mut() };
            proc_info(&mut ctx, &[call, 42, flavor, 0, ptr, cap])
        };
        assert_eq!(query(2, 4, out, 95), Sys::fail(d::ENOMEM_));
        assert_eq!(query(2, 4, out, 96), Sys::ok(96));
        // SAFETY: the output is a page-aligned guest page owned by this test.
        let value = |n: u64| unsafe { *((out + n) as *const u64) };
        assert!(value(0) >= value(8) && value(8) > 0);
        assert!(unsafe { *((out + 84) as *const i32) } > 0);
        assert_eq!(query(9, 6, out, 0), Sys::ok(0));
        assert!(value(64) > 0);
        assert_eq!(value(160), value(16).saturating_add(value(24)));
        assert_eq!(query(2, 4, 1, 96), Sys::fail(d::EFAULT_));
        assert_eq!(query(9, 0, 1, 0), Sys::fail(d::EFAULT_));
    }

    #[test]
    fn visible_fd_count_tracks_open_descriptors_and_hides_private_fds() {
        assert!(is_hidden_fd(1, 1, -1, -1));
        assert!(is_hidden_fd(1, 1, crate::log::kLogFd, -1));
        assert!(is_hidden_fd(1, 1, PRIVATE_FD_BASE, -1));
        assert!(is_hidden_fd(1, 1, 7, 7));
        assert!(!is_hidden_fd(1, 2, 7, -1));

        // Fork a quiet child so concurrent test threads opening/closing fds in this
        // process cannot race with the before/after /proc/<pid>/fd snapshot.
        // SAFETY: pipes + fork/waitpid with immediate _exit(0) in the child.
        unsafe {
            let mut ready = [-1 as c_int; 2];
            let mut go = [-1 as c_int; 2];
            let mut opened = [-1 as c_int; 2];
            let mut done = [-1 as c_int; 2];
            assert_eq!(libc::pipe(ready.as_mut_ptr()), 0);
            assert_eq!(libc::pipe(go.as_mut_ptr()), 0);
            assert_eq!(libc::pipe(opened.as_mut_ptr()), 0);
            assert_eq!(libc::pipe(done.as_mut_ptr()), 0);

            let child = libc::fork();
            assert!(child >= 0, "fork failed");
            if child == 0 {
                libc::close(ready[0]);
                libc::close(go[1]);
                libc::close(opened[0]);
                libc::close(done[1]);
                let mut b = 1u8;
                let _ = libc::write(ready[1], (&raw const b).cast(), 1);
                let _ = libc::read(go[0], (&raw mut b).cast(), 1);
                let mut extra = [-1 as c_int; 2];
                let ok = libc::pipe(extra.as_mut_ptr()) == 0;
                let msg = u8::from(ok);
                let _ = libc::write(opened[1], (&raw const msg).cast(), 1);
                let _ = libc::read(done[0], (&raw mut b).cast(), 1);
                if ok {
                    libc::close(extra[0]);
                    libc::close(extra[1]);
                }
                libc::_exit(0);
            }

            libc::close(ready[1]);
            libc::close(go[0]);
            libc::close(opened[1]);
            libc::close(done[0]);

            let mut b = 0u8;
            assert_eq!(libc::read(ready[0], (&raw mut b).cast(), 1), 1);
            let before = visible_fd_count_for_host_pid(2, 1, child);
            assert_eq!(libc::write(go[1], (&raw const b).cast(), 1), 1);
            assert_eq!(libc::read(opened[0], (&raw mut b).cast(), 1), 1);
            assert_eq!(b, 1, "child pipe failed");
            let after = visible_fd_count_for_host_pid(2, 1, child);
            let _ = libc::write(done[1], (&raw const b).cast(), 1);

            let mut status = 0 as c_int;
            assert_eq!(libc::waitpid(child, &mut status, 0), child);
            libc::close(ready[0]);
            libc::close(go[1]);
            libc::close(opened[0]);
            libc::close(done[1]);

            assert_eq!(
                after,
                before + 2,
                "expected child visible fd count to increase by 2 (before={before}, after={after})"
            );
        }
    }

    #[test]
    fn socket_fd_info_reports_recorded_tcp_endpoint_across_processes() {
        tcp_endpoints::with_test_buckets(|| unsafe {
            let listener = libc::socket(libc::AF_INET, libc::SOCK_STREAM | libc::SOCK_CLOEXEC, 0);
            assert!(listener >= 0);
            let mut sin: libc::sockaddr_in = core::mem::zeroed();
            sin.sin_family = libc::AF_INET as libc::sa_family_t;
            sin.sin_addr.s_addr = 0x7f00_0001u32.to_be();
            assert_eq!(
                libc::bind(
                    listener,
                    (&raw const sin).cast(),
                    core::mem::size_of::<libc::sockaddr_in>() as libc::socklen_t
                ),
                0
            );
            let mut slen = core::mem::size_of::<libc::sockaddr_in>() as libc::socklen_t;
            assert_eq!(libc::getsockname(listener, (&raw mut sin).cast(), &mut slen), 0);
            assert_eq!(libc::listen(listener, 1), 0);

            let client = libc::socket(libc::AF_INET, libc::SOCK_STREAM | libc::SOCK_CLOEXEC, 0);
            assert!(client >= 0);
            assert_eq!(
                libc::connect(
                    client,
                    (&raw const sin).cast(),
                    core::mem::size_of::<libc::sockaddr_in>() as libc::socklen_t
                ),
                0
            );
            let server = libc::accept(listener, core::ptr::null_mut(), core::ptr::null_mut());
            assert!(server >= 0);

            let mut local: libc::sockaddr_in = core::mem::zeroed();
            let mut llen = core::mem::size_of::<libc::sockaddr_in>() as libc::socklen_t;
            assert_eq!(libc::getsockname(client, (&raw mut local).cast(), &mut llen), 0);

            tcp_endpoints::connected(client);
            let mut st: libc::stat = core::mem::zeroed();
            assert_eq!(libc::fstat(client, &mut st), 0);

            // Simulate a cross-process PROC_PIDFDSOCKETINFO lookup (same_process = false).
            let mut buf = [0u8; 24 + 768];
            fill_socket_fd_info(&mut buf, &st, client, false);

            assert_eq!(u32::from_ne_bytes(buf[16..20].try_into().unwrap()), 2); // PROX_FDTYPE_SOCKET
            assert_eq!(i32::from_ne_bytes(buf[24 + 152..24 + 156].try_into().unwrap()), libc::SOCK_STREAM);
            assert_eq!(i32::from_ne_bytes(buf[24 + 156..24 + 160].try_into().unwrap()), libc::IPPROTO_TCP);
            assert_eq!(i32::from_ne_bytes(buf[24 + 160..24 + 164].try_into().unwrap()), 2); // Darwin AF_INET
            assert_eq!(buf[24 + 168], 2); // SOI_S_ISCONNECTED
            assert_eq!(i32::from_ne_bytes(buf[24 + 232..24 + 236].try_into().unwrap()), 2); // SOCKINFO_TCP
            let ip = &buf[24 + 240..];
            assert_eq!(i32::from_ne_bytes(ip[0..4].try_into().unwrap()), i32::from(sin.sin_port));
            assert_eq!(i32::from_ne_bytes(ip[4..8].try_into().unwrap()), i32::from(local.sin_port));
            assert_eq!(ip[24], 1); // INI_IPV4
            assert_eq!(&ip[44..48], &[127, 0, 0, 1]);
            assert_eq!(&ip[60..64], &[127, 0, 0, 1]);
            assert_eq!(ip[80], 4); // TSI_S_ESTABLISHED

            libc::close(server);
            libc::close(client);
            libc::close(listener);
        });
    }
}
