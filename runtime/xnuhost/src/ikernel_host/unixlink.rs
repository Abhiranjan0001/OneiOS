// SPDX-License-Identifier: MIT
//! Connecting to ikernel's Unix stream links (battery, torch) without a timer.
//!
//! ikernel makes these sockets at its start and says no line for them. Its listener takes an exclusive `flock` on
//! `PATH.lock` before its stale check and bind, and lets it go after `listen()` (the reference's way of letting two
//! starts take turns, which the Rust port keeps). So xnuhost watches the folder with inotify (set before ikernel
//! starts), and when the socket appears takes a shared lock on `PATH.lock`, which blocks until the listener is
//! listening, then connects. A socket left by an earlier run is never connected to: only a new one (IN_CREATE) is.
//! Without inotify (root's instances used up) the names are looked at every [`SCAN_PERIOD_MS`] under the same rule.

use std::ffi::CString;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::net::UnixStream;

use xh_core::loge;

/// A watch on one folder for new names: inotify, or, where inotify cannot be had, a check of the names every
/// [`SCAN_PERIOD_MS`] that keeps the same rule (only a name made after the watch started counts). Root's inotify
/// instances (128) can be used up: on the Tab S9 (2026-12-25) `inotify_init1` failed with EMFILE and iOS never got a
/// battery reading.
pub struct Watch {
    how: How,
}

enum How {
    Inotify(OwnedFd),
    /// The folder, and the stamp each watched name had when last looked at.
    Scan {
        dir: String,
        seen: std::sync::Mutex<Vec<(String, Stamp)>>,
    },
}

/// How often the fallback looks for the watched names.
pub const SCAN_PERIOD_MS: i32 = 250;

/// A name's inode and change time (all 0: absent). The change time tells apart a remade socket that got the old inode.
type Stamp = (u64, i64, i64);

fn stamp_of(dir: &str, name: &str) -> Stamp {
    use std::os::unix::fs::MetadataExt;
    std::fs::symlink_metadata(format!("{dir}/{name}")).map_or((0, 0, 0), |m| (m.ino(), m.ctime(), m.ctime_nsec()))
}

impl Watch {
    /// [`Watch::new`], else the timed check of the names, with the reason inotify could not be had.
    pub fn new_or_scan(dir: &str) -> (Watch, Option<std::io::Error>) {
        match Watch::new(dir) {
            Ok(w) => (w, None),
            Err(e) => {
                let seen = std::sync::Mutex::new(Vec::new());
                (Watch { how: How::Scan { dir: dir.to_owned(), seen } }, Some(e))
            }
        }
    }

    /// The timed check: the first name in `names` whose stamp differs from the one last seen. A name already there
    /// when the check first looks is recorded, not reported, as inotify would not report it either.
    fn scan(
        dir: &str,
        seen: &std::sync::Mutex<Vec<(String, Stamp)>>,
        names: &[&str],
        stop: Option<&OwnedFd>,
    ) -> Option<usize> {
        let mut seen = seen.lock().unwrap_or_else(|e| e.into_inner());
        for n in names {
            if !seen.iter().any(|(k, _)| k == n) {
                seen.push(((*n).to_owned(), stamp_of(dir, n)));
            }
        }
        loop {
            for (k, name) in names.iter().enumerate() {
                let now = stamp_of(dir, name);
                let Some(slot) = seen.iter_mut().find(|(s, _)| s == name) else { continue };
                if now != slot.1 {
                    slot.1 = now;
                    if now.0 != 0 {
                        return Some(k);
                    }
                }
            }
            let mut fds: Vec<libc::pollfd> =
                stop.iter().map(|s| libc::pollfd { fd: s.as_raw_fd(), events: libc::POLLIN, revents: 0 }).collect();
            // SAFETY: valid pollfds (possibly none); waits at most one period.
            let r = unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, SCAN_PERIOD_MS) };
            if r < 0 && std::io::Error::last_os_error().kind() != std::io::ErrorKind::Interrupted {
                return None;
            }
            if fds.first().is_some_and(|p| p.revents != 0) {
                return None;
            }
        }
    }

    pub fn new(dir: &str) -> std::io::Result<Watch> {
        // SAFETY: a new inotify descriptor.
        let fd = unsafe { libc::inotify_init1(libc::IN_CLOEXEC) };
        if fd < 0 {
            return Err(std::io::Error::last_os_error());
        }
        // SAFETY: a fresh descriptor of ours.
        let fd = unsafe { OwnedFd::from_raw_fd(fd) };
        let c = CString::new(dir).map_err(|_| std::io::Error::from(std::io::ErrorKind::InvalidInput))?;
        // SAFETY: a NUL-terminated path.
        if unsafe { libc::inotify_add_watch(fd.as_raw_fd(), c.as_ptr(), libc::IN_CREATE | libc::IN_MOVED_TO) } < 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(Watch { how: How::Inotify(fd) })
    }

    /// Blocks until a name in `names` is created (or `stop` is readable): the index of the name, None on stop or error.
    pub fn next(&self, names: &[&str], stop: Option<&OwnedFd>) -> Option<usize> {
        let fd = match &self.how {
            How::Inotify(fd) => fd,
            How::Scan { dir, seen } => return Watch::scan(dir, seen, names, stop),
        };
        let mut buf = [0u8; 4096];
        loop {
            let mut fds = vec![libc::pollfd { fd: fd.as_raw_fd(), events: libc::POLLIN, revents: 0 }];
            if let Some(s) = stop {
                fds.push(libc::pollfd { fd: s.as_raw_fd(), events: libc::POLLIN, revents: 0 });
            }
            // SAFETY: valid pollfds; blocks.
            if unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, -1) } < 0 {
                if std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {
                    continue;
                }
                return None;
            }
            if fds.get(1).is_some_and(|p| p.revents != 0) {
                return None;
            }
            // SAFETY: reads inotify records into `buf`.
            let n = unsafe { libc::read(fd.as_raw_fd(), buf.as_mut_ptr().cast(), buf.len()) };
            if n <= 0 {
                return None;
            }
            let mut i = 0usize;
            let head = std::mem::size_of::<libc::inotify_event>();
            while i + head <= n as usize {
                // SAFETY: an inotify_event header at offset i (read_unaligned: the buffer has no alignment).
                let ev: libc::inotify_event = unsafe { std::ptr::read_unaligned(buf[i..].as_ptr().cast()) };
                let name_bytes = &buf[i + head..(i + head + ev.len as usize).min(n as usize)];
                let name = name_bytes.split(|b| *b == 0).next().unwrap_or(&[]);
                if let Some(k) = names.iter().position(|w| w.as_bytes() == name) {
                    return Some(k);
                }
                i += head + ev.len as usize;
            }
        }
    }
}

/// Waits for the listener at `path` to be listening (its `PATH.lock`), then connects.
pub fn connect_listening(path: &str) -> std::io::Result<UnixStream> {
    let lock = format!("{path}.lock");
    if let Ok(c) = CString::new(lock.as_str()) {
        // SAFETY: a NUL-terminated path; a descriptor of ours.
        let fd = unsafe { libc::open(c.as_ptr(), libc::O_RDONLY | libc::O_CLOEXEC) };
        if fd >= 0 {
            // SAFETY: fresh descriptor.
            let fd = unsafe { OwnedFd::from_raw_fd(fd) };
            // SAFETY: flock on our descriptor; blocks while the listener holds LOCK_EX.
            if unsafe { libc::flock(fd.as_raw_fd(), libc::LOCK_SH) } != 0 {
                loge!("ikernel: {}: {}", lock, std::io::Error::last_os_error());
            }
            // the lock goes with the descriptor
        }
    }
    UnixStream::connect(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;
    use std::os::unix::net::UnixListener;

    #[test]
    fn a_new_socket_is_seen_and_connected_once_it_listens() {
        let dir = std::env::temp_dir().join(format!("xnuhost-unixlink-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let d = dir.to_str().unwrap().to_owned();
        let w = Watch::new(&d).unwrap();
        let path = format!("{d}/battery.sock");
        // the listener as ikernel makes it: LOCK_EX on PATH.lock across bind and listen
        let lock = std::fs::File::create(format!("{path}.lock")).unwrap();
        // SAFETY: flock on our file.
        assert_eq!(unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX) }, 0);
        let p2 = path.clone();
        let server = std::thread::spawn(move || {
            let l = UnixListener::bind(&p2).unwrap();
            drop(lock); // after listen (bind listens in std): the lock goes
            let (mut s, _) = l.accept().unwrap();
            let mut b = [0u8; 3];
            s.read_exact(&mut b).unwrap();
            b
        });
        assert_eq!(w.next(&["torch.sock", "battery.sock"], None), Some(1));
        let mut c = connect_listening(&path).unwrap();
        use std::io::Write;
        c.write_all(b"abc").unwrap();
        assert_eq!(&server.join().unwrap(), b"abc");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn without_inotify_a_new_socket_is_still_seen_and_an_old_one_is_not() {
        let dir = std::env::temp_dir().join(format!("xnuhost-unixlink-scan-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let d = dir.to_str().unwrap().to_owned();
        // A socket left by an earlier run, there before the watch looks.
        std::fs::write(format!("{d}/torch.sock"), b"").unwrap();
        let w = Watch { how: How::Scan { dir: d.clone(), seen: std::sync::Mutex::new(Vec::new()) } };
        let names = ["torch.sock", "battery.sock"];
        let path = format!("{d}/battery.sock");
        let p2 = path.clone();
        let maker = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(2 * SCAN_PERIOD_MS as u64));
            UnixListener::bind(&p2).unwrap()
        });
        // The old torch socket is not reported; the battery socket made after the watch started is.
        assert_eq!(w.next(&names, None), Some(1));
        let _listener = maker.join().unwrap();
        // A torch socket made again (a new inode) is reported.
        std::fs::remove_file(format!("{d}/torch.sock")).unwrap();
        let _torch = UnixListener::bind(format!("{d}/torch.sock")).unwrap();
        assert_eq!(w.next(&names, None), Some(0));
        // stop ends the wait.
        // SAFETY: a new eventfd.
        let stop = unsafe { OwnedFd::from_raw_fd(libc::eventfd(1, libc::EFD_CLOEXEC)) };
        assert_eq!(w.next(&names, Some(&stop)), None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
