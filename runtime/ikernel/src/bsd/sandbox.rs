// SPDX-License-Identifier: GPL-3.0-or-later

//! Guest sandbox_check file queries. The guest's process identity, optional
//! path entitlements and consumed handles have distinct lifetimes. These
//! answers confer no access to host files or changes to host credentials.

use super::{bsd_fs, bsd_sysctl, d, path, proc, Sys};
use crate::global::cbuf;
use core::ffi::{c_int, CStr};
use core::mem::size_of;
use std::sync::{Mutex, MutexGuard};

struct Grant {
    path: Vec<u8>,
    writable: bool,
    handle: Option<i64>,
}

pub(crate) struct Policy {
    grants: Vec<Grant>,
    manager: bool,
}

static POLICY: Mutex<Policy> = Mutex::new(Policy { grants: Vec::new(), manager: false });

pub(crate) fn lock() -> MutexGuard<'static, Policy> {
    POLICY.lock().unwrap_or_else(|e| e.into_inner())
}

fn within(name: &[u8], base: &[u8]) -> bool {
    base == b"/" || name.strip_prefix(base).is_some_and(|tail| tail.is_empty() || tail.starts_with(b"/"))
}

fn normalized(path: &[u8]) -> Option<Vec<u8>> {
    if !path.starts_with(b"/") || path.contains(&0) {
        return None;
    }
    let mut out = Vec::with_capacity(path.len());
    for component in path.split(|&b| b == b'/') {
        match component {
            b"" | b"." => continue,
            b".." => return None,
            b"var" if out.is_empty() => out.extend_from_slice(b"/private"),
            _ => (),
        }
        out.push(b'/');
        out.extend_from_slice(component);
    }
    if out.is_empty() {
        out.push(b'/');
    }
    Some(out)
}

fn container_root(name: &[u8]) -> Option<&[u8]> {
    let suffix = if let Some(user) = name.strip_prefix(b"/Users/") {
        let boundary = user.iter().position(|&b| b == b'/')?;
        user[boundary..].strip_prefix(b"/Library/Containers/")?
    } else {
        name.strip_prefix(b"/private/var/mobile/Containers/Data/Application/")
            .or_else(|| name.strip_prefix(b"/private/var/containers/Data/Application/"))?
    };
    let id = suffix.split(|&b| b == b'/').next()?;
    (!id.is_empty()).then(|| &name[..name.len() - suffix.len() + id.len()])
}

fn protected_store(path: &[u8]) -> bool {
    within(path, b"/private/var/Keychains") || within(path, b"/private/var/keybags")
}

impl Policy {
    fn grant(&mut self, path: &[u8], writable: bool, handle: Option<i64>) {
        if let Some(path) = normalized(path) {
            self.grants.push(Grant { path, writable, handle });
        }
    }

    fn allows(&self, name: &[u8], write: bool) -> bool {
        self.manager
            || (!protected_store(name)
                && self.grants.iter().any(|grant| (!write || grant.writable) && within(name, &grant.path)))
    }
}

fn read_policy(xml: &[u8], policy: &mut Policy) {
    for (write, key) in [
        (false, b"com.apple.security.temporary-exception.files.absolute-path.read-only".as_slice()),
        (true, b"com.apple.security.temporary-exception.files.absolute-path.read-write"),
    ] {
        crate::codesign::string_values(xml, key, |path| policy.grant(path, write, None));
    }
    policy.manager = [
        c"com.apple.private.security.container-manager",
        c"com.apple.private.sandbox.container-manager",
        c"com.apple.private.security.no-sandbox",
        c"com.apple.private.security.storage.AppDataContainers",
    ]
    .iter()
    .any(|key| crate::codesign::bool_value(xml, key.to_bytes()));
}

pub fn on_exec(exe: &CStr) {
    let mut policy = Policy { grants: Vec::new(), manager: false };
    crate::codesign::read_entitlements(exe, |xml| read_policy(xml, &mut policy));
    *lock() = policy;
}

pub fn consume(handle: i64, path: Option<&CStr>, out: u64) -> Sys {
    let mut policy = lock();
    if path.is_some() && policy.grants.iter().filter(|g| g.handle.is_some()).count() >= 256 {
        return Sys::fail(d::ENOMEM_);
    }
    if out != 0 && !bsd_sysctl::copy_out(out, core::ptr::from_ref(&handle).cast(), size_of::<i64>()) {
        return Sys::fail(d::EFAULT_);
    }
    if let Some(path) = path {
        if proc::consume_container(path) {
            policy.grant(path.to_bytes(), true, Some(handle));
        }
    }
    Sys::ok(0)
}

pub fn release(arg: u64) -> Sys {
    let mut handle = 0i64;
    if !bsd_sysctl::copy_in(core::ptr::addr_of_mut!(handle).cast(), arg, size_of::<i64>()) {
        return Sys::fail(d::EFAULT_);
    }
    lock().grants.retain(|grant| grant.handle != Some(handle));
    Sys::ok(0)
}

fn check_path(pid: i32, guest: &CStr, write: bool) -> Result<bool, c_int> {
    let current = pid == 0 || pid == proc::self_pid();
    let mut other = proc::Cred::default();
    let uid = if current {
        proc::cred_copy().euid
    } else if proc::cred_of_pid(pid, &mut other) {
        other.euid
    } else {
        return Err(d::ESRCH_);
    };
    let mut owner = [0; bsd_fs::K_DARWIN_PATH_MAX];
    if uid == 0 || !proc::container_of_pid(pid, &mut owner) {
        return Ok(false);
    }
    let Some(home) = normalized(cbuf(&owner).to_bytes()) else { return Ok(false) };
    let Some(home) = container_root(&home) else { return Ok(false) };
    let mut host = [0; path::kMax];
    let mut canonical = [0; path::kMax];
    let path =
        if path::resolve(guest, true, &mut host, Some(&mut canonical), None) == 0 { cbuf(&canonical) } else { guest };
    let Some(target) = normalized(path.to_bytes()) else { return Ok(true) };
    if !protected_store(&target) && container_root(&target).is_none_or(|other| other == home) {
        return Ok(false);
    }
    // Handles belong to a single process. Do not answer using the caller's
    // handle table for a different target process.
    if !current {
        return Err(d::ENOTSUP_);
    }
    Ok(!lock().allows(&target, write))
}

fn denied(args: [u64; 3], addr: u64) -> Result<bool, c_int> {
    let pid = args[1] as i32;
    if args[2] == 0 {
        return Ok(if pid == 0 { proc::self_sandboxed() } else { proc::sandboxed(pid) });
    }
    let mut operation = [0; 1024];
    let err = bsd_fs::copy_in_path(args[2], &mut operation);
    if err != 0 {
        return Err(err);
    }
    let op = cbuf(&operation).to_bytes();
    let write = op.starts_with(b"file-write");
    if !write && !op.starts_with(b"file-read") {
        return Ok(false);
    }
    let mut filter = [0u64; 2];
    if !bsd_sysctl::copy_in(filter.as_mut_ptr().cast(), addr + 24, 16) || filter[0] & 0xff != 1 || filter[1] == 0 {
        return Ok(false);
    }
    let mut name = [0; 1024];
    let err = bsd_fs::copy_in_path(filter[1], &mut name);
    if err != 0 {
        return Err(err);
    }
    check_path(pid, cbuf(&name), write)
}

pub fn check(addr: u64) -> Sys {
    let mut args = [0u64; 3];
    if !bsd_sysctl::copy_in(args.as_mut_ptr().cast(), addr, 24) {
        return Sys::fail(d::EFAULT_);
    }
    let denied = match denied(args, addr) {
        Ok(result) => u64::from(result),
        Err(e) => return Sys::fail(e),
    };
    if !bsd_sysctl::copy_out(args[0], core::ptr::from_ref(&denied).cast(), 8) {
        return Sys::fail(d::EFAULT_);
    }
    Sys::ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{bsd, gen, trap::Ctx};
    use std::ptr::null_mut;

    #[test]
    fn temporary_exceptions_do_not_reach_credentials_or_siblings() {
        let mut policy = Policy { grants: Vec::new(), manager: false };
        read_policy(br#"
          <key>com.apple.security.temporary-exception.files.absolute-path.read-only</key>
          <array><string>relative</string><string>/Users/u/Library/Containers/A/</string><string>/var/mobile/Library/</string></array>
          <key>com.apple.security.temporary-exception.files.absolute-path.read-write</key><string>/Users/u/Library/Containers/B/</string>
        "#, &mut policy);
        assert_eq!(policy.grants.len(), 3);
        let timeline = b"/Users/u/Library/Containers/A/Data/SystemData/com.apple.chrono";
        assert!(policy.allows(timeline, false));
        assert!(!policy.allows(timeline, true));
        assert!(!policy.allows(b"/Users/u/Library/Containers/A2/Data", false));
        assert!(policy.allows(b"/Users/u/Library/Containers/B/Data", true));
        assert!(policy.allows(b"/private/var/mobile/Library", false));
        assert!(normalized(b"/var/../var").is_none());
        policy.grant(b"/", true, None);
        assert!(policy.allows(timeline, true));
        for store in [b"/private/var/Keychains/keychain-2.db".as_slice(), b"/private/var/keybags"] {
            assert!(!policy.allows(store, false));
            assert!(!policy.allows(store, true));
        }
    }

    #[test]
    fn consume_keeps_the_first_container_and_only_releases_the_targeted_handle() {
        if !crate::kevent::tests::isolated_kevent_test() {
            return;
        }
        crate::shm::init();
        proc::init_first(27);
        crate::path::set_root(c"/tmp");
        assert_eq!(proc::assume_identity(501, 20), 0);
        let page = crate::vm::test_guest_page();
        let syscall = |call: u64, fields: &[u64]| {
            assert!(bsd_sysctl::copy_out(page, fields.as_ptr().cast(), std::mem::size_of_val(fields)));
            let mut ctx = Ctx { uc: null_mut(), th: null_mut() };
            bsd::bsd(&mut ctx, gen::B___mac_syscall, &[c"Sandbox".as_ptr() as u64, call, page])
        };
        let put = |off: u64, bytes: &CStr| {
            assert!(bsd_sysctl::copy_out(page + off, bytes.as_ptr().cast(), bytes.to_bytes_with_nul().len()));
            page + off
        };
        let issue = |home: &CStr| {
            let class = put(128, c"com.apple.sandbox.container");
            let path = put(1536, home);
            assert_eq!(syscall(5, &[class, 0, path, 0, page + 4096, 27, 0]), Sys::ok(0));
            // SAFETY: the successful issue wrote a terminated token inside the test page.
            unsafe { CStr::from_ptr((page + 4096) as *const _).to_bytes_with_nul().len() as u64 }
        };
        let check = |name: &CStr, write: bool| {
            let op = put(128, if write { c"file-write-data" } else { c"file-read-data" });
            let path = put(1536, name);
            assert_eq!(syscall(2, &[page + 64, 27, op, 1, path]), Sys::ok(0));
            // SAFETY: call 2 wrote its aligned u64 result to this test page.
            unsafe { ((page + 64) as *const u64).read() != 0 }
        };
        let own = c"/Users/darwin/Library/Containers/one/Data";
        let other = c"/Users/darwin/Library/Containers/two/Data";
        let out = page + 8192;
        // SAFETY: out is aligned in our page and the preceding consume wrote this handle.
        let handle = || unsafe { (out as *const u64).read() };
        let n = issue(own);
        assert_eq!(syscall(6, &[page + 4096, n, out]), Sys::ok(0));
        assert_eq!(syscall(7, &[handle()]), Sys::ok(0));
        assert!(!check(own, true));
        assert!(check(other, false));
        let n = issue(other);
        assert_eq!(syscall(6, &[page + 4096, n, 1]), Sys::fail(d::EFAULT_));
        assert!(check(other, false));
        assert_eq!(syscall(6, &[page + 4096, n, out]), Sys::ok(0));
        assert!(!check(other, true));
        assert!(!check(own, true));
        assert!(check(c"/Users/darwin/Library/Containers/two/Data2", false));
        assert_eq!(syscall(4, &[27, 0, page + 10240, 1024]), Sys::ok(0));
        // SAFETY: call 4 wrote the caller's C string in this region.
        assert_eq!(unsafe { CStr::from_ptr((page + 10240) as *const _) }, own);
        assert_eq!(syscall(7, &[handle()]), Sys::ok(0));
        assert!(check(other, false));
        assert!(!check(own, true));

        let mut long = other.to_bytes().to_vec();
        long.push(b'/');
        long.resize(1023, b'a');
        let long = std::ffi::CString::new(long).unwrap();
        let n = issue(&long);
        assert_eq!(syscall(6, &[page + 4096, n, out]), Sys::ok(0));
        assert!(!check(&long, true));
        assert!(check(other, false));
        on_exec(c"/missing-sandbox-test-executable");
        assert!(check(&long, true));
        assert!(!check(own, true));
    }
}
