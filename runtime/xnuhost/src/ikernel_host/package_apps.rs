// SPDX-License-Identifier: MIT
//! Read-only projections of opted-in package applications during one iKernel session.

use super::mounts::{Detached, Session};
use crate::config::Config;
use std::collections::BTreeMap;
use std::fs::{self, File, Metadata, OpenOptions, Permissions};
use std::io::{self, Read, Write};
use std::os::fd::{AsFd, AsRawFd};
use std::os::unix::fs::{FileTypeExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use xh_core::{loge, logi};

const SOCKET_NAME: &str = "package-appmount.sock";
const REQUEST_TIME: Duration = Duration::from_secs(2);

pub(super) struct Apps {
    // Drop the worker before views so an in-flight request cannot outlive this session.
    _worker: Option<Worker>,
    _views: Arc<Mutex<Views>>,
}

struct Views {
    mounts: BTreeMap<String, View>,
    root: File,
    applications: File,
}

struct View {
    // Drop the bind before removing its underlying empty directory.
    _mount: Session,
    _target: Target,
    source: File,
}

struct Target {
    path: PathBuf,
    identity: (u64, u64),
}

impl Drop for Target {
    fn drop(&mut self) {
        if fs::symlink_metadata(&self.path).is_ok_and(|m| m.is_dir() && inode(&m) == self.identity) {
            if let Err(e) = fs::remove_dir(&self.path) {
                loge!("ikernel: uicache: retaining mountpoint {}: {e}", self.path.display());
            }
        }
    }
}

fn inode(meta: &Metadata) -> (u64, u64) {
    (meta.dev(), meta.ino())
}

fn fd_path(file: &File) -> PathBuf {
    PathBuf::from(format!("/proc/self/fd/{}", file.as_raw_fd()))
}

fn open_directory(path: &Path) -> io::Result<File> {
    OpenOptions::new().read(true).custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW).open(path)
}

/// Make an app's empty mountpoint under `/Applications`. A session that ended without its drops (xnuhost killed)
/// leaves the empty directory behind, and every later boot then failed with EEXIST and mounted no package app
/// (Tab S9 2026-12-26: `could not mount Sileo.app: File exists`). An existing empty directory, not a link, is taken
/// over; `remove_dir` refuses anything with contents, so a real app at that path is never touched.
fn claim_mountpoint(path: &Path) -> io::Result<()> {
    match fs::create_dir(path) {
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
            if !fs::symlink_metadata(path).is_ok_and(|m| m.is_dir()) {
                return Err(e);
            }
            fs::remove_dir(path)?;
            logi!("ikernel: uicache: took over the empty mountpoint {} an earlier session left", path.display());
            fs::create_dir(path)
        }
        other => other,
    }
}

fn check_name(name: &str) -> io::Result<()> {
    if name.len() > 255
        || !name.ends_with(".app")
        || name.starts_with('.')
        || name.contains('/')
        || name.chars().any(char::is_control)
    {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "expected an app bundle basename"));
    }
    Ok(())
}

impl Views {
    fn new(root: &Path) -> io::Result<Self> {
        if root.canonicalize()? != root {
            return Err(io::Error::other("linked iKernel root"));
        }
        let root = open_directory(root)?;
        let applications = open_directory(&fd_path(&root).join("Applications"))?;
        Ok(Self { mounts: BTreeMap::new(), root, applications })
    }

    fn source_directory(&self) -> io::Result<File> {
        // Pin each directory through an open fd. No component supplied by the guest is followed as a symlink.
        let mut dir = self.root.try_clone()?;
        for component in ["private", "var", "jb", "Applications"] {
            dir = open_directory(&fd_path(&dir).join(component))?;
        }
        Ok(dir)
    }

    fn mount_boot_apps(&mut self) -> io::Result<()> {
        let dir = match self.source_directory() {
            Ok(dir) => dir,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(e),
        };
        for entry in fs::read_dir(fd_path(&dir))? {
            let entry = entry?;
            let name = entry.file_name();
            let Some(name) = name.to_str() else { continue };
            if check_name(name).is_err() || !entry.file_type()?.is_dir() {
                continue;
            }
            if let Err(e) = self.mount_app(&dir, name, false) {
                loge!("ikernel: uicache: could not mount {name}: {e}");
            }
        }
        Ok(())
    }

    fn mount_app(&mut self, dir: &File, name: &str, live: bool) -> io::Result<()> {
        check_name(name)?;
        let source = open_directory(&fd_path(dir).join(name))?;
        let source_path = fd_path(&source);
        if !fs::symlink_metadata(source_path.join("Info.plist")).is_ok_and(|m| m.is_file() && m.len() > 0) {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "app has no regular Info.plist"));
        }
        let source_id = inode(&source.metadata()?);
        let target_path = fd_path(&self.applications).join(name);
        if let Some(current) = self.mounts.get(name) {
            let mounted = inode(&current.source.metadata()?);
            if !fs::symlink_metadata(&target_path).is_ok_and(|m| m.is_dir() && inode(&m) == mounted) {
                return Err(io::Error::new(io::ErrorKind::AlreadyExists, "app mountpoint was replaced"));
            }
            if mounted == source_id {
                return Ok(());
            }
        }

        let detached = live.then(|| Detached::readonly(&source)).transpose()?;
        // dpkg may replace the whole bundle directory. Retire only a view this session owns, after the new
        // clone is ready. This leaves the previous view intact when mount preparation fails.
        drop(self.mounts.remove(name));
        claim_mountpoint(&target_path)?;
        let target = Target { identity: inode(&fs::symlink_metadata(&target_path)?), path: target_path };
        let mut mount = Session(Vec::new());
        if let Some(detached) = detached {
            let destination = open_directory(&target.path)?;
            if inode(&destination.metadata()?) != target.identity {
                return Err(io::Error::new(io::ErrorKind::AlreadyExists, "app mountpoint was replaced"));
            }
            detached.attach(&mut mount, &destination, &target.path)?;
        } else {
            mount.bind(&source_path, &target.path)?;
        }
        self.mounts.insert(name.to_owned(), View { _mount: mount, _target: target, source });
        logi!("ikernel: uicache: /var/jb/Applications/{name} mounted read-only at /Applications/{name}");
        Ok(())
    }
}

struct Worker {
    wake: Option<UnixStream>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for Worker {
    fn drop(&mut self) {
        drop(self.wake.take());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

struct SocketPath {
    path: PathBuf,
    identity: (u64, u64),
}

impl Drop for SocketPath {
    fn drop(&mut self) {
        if fs::symlink_metadata(&self.path).is_ok_and(|m| m.file_type().is_socket() && inode(&m) == self.identity) {
            let _ = fs::remove_file(&self.path);
        }
    }
}

fn peer_is_local(peer: &UnixStream) -> bool {
    // SAFETY: getsockopt receives storage of the documented size for SO_PEERCRED.
    unsafe {
        let mut cred: libc::ucred = std::mem::zeroed();
        let mut bytes = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
        libc::getsockopt(
            peer.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            (&mut cred as *mut libc::ucred).cast(),
            &mut bytes,
        ) == 0
            && cred.uid == libc::geteuid()
    }
}

fn read_request(peer: &mut UnixStream) -> io::Result<String> {
    let deadline = Instant::now() + REQUEST_TIME;
    let mut read = |mut out: &mut [u8]| -> io::Result<()> {
        while !out.is_empty() {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(io::Error::new(io::ErrorKind::TimedOut, "app mount request timed out"));
            }
            peer.set_read_timeout(Some(remaining))?;
            match peer.read(out) {
                Ok(0) => return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "short app mount request")),
                Ok(n) => out = &mut out[n..],
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            }
        }
        Ok(())
    };
    let mut header = [0; 2];
    read(&mut header)?;
    let len = usize::from(u16::from_le_bytes(header));
    if !(1..=255).contains(&len) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "invalid app mount request length"));
    }
    let mut bytes = vec![0; len];
    read(&mut bytes)?;
    String::from_utf8(bytes).map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))
}

fn serve(listener: UnixListener, wake: UnixStream, views: Arc<Mutex<Views>>) -> io::Result<()> {
    let mut events = [
        libc::pollfd { fd: wake.as_fd().as_raw_fd(), events: libc::POLLIN, revents: 0 },
        libc::pollfd { fd: listener.as_fd().as_raw_fd(), events: libc::POLLIN, revents: 0 },
    ];
    loop {
        // SAFETY: events has two live descriptors and space for two pollfd records.
        let result = unsafe { libc::poll(events.as_mut_ptr(), events.len() as libc::nfds_t, -1) };
        if result < 0 {
            let e = io::Error::last_os_error();
            if e.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return Err(e);
        }
        if events[0].revents != 0 {
            return Ok(());
        }
        if events[1].revents & libc::POLLIN == 0 {
            return Err(io::Error::other("app mount socket poll error"));
        }
        let (mut peer, _) = match listener.accept() {
            Ok(accepted) => accepted,
            Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted) => continue,
            Err(e) => return Err(e),
        };
        if !peer_is_local(&peer) {
            continue;
        }
        let result = (|| {
            let name = read_request(&mut peer)?;
            let mut views = views.lock().map_err(|_| io::Error::other("app mount state unavailable"))?;
            let source = views.source_directory()?;
            views.mount_app(&source, &name, true)
        })();
        if let Err(e) = &result {
            loge!("ikernel: uicache: app mount request failed: {e}");
        }
        let _ = peer.set_write_timeout(Some(REQUEST_TIME));
        let _ = peer.write_all(&[u8::from(result.is_err())]);
    }
}

fn start_worker(path: PathBuf, views: Arc<Mutex<Views>>) -> io::Result<Worker> {
    match fs::symlink_metadata(&path) {
        Ok(meta)
            if meta.file_type().is_socket()
                // SAFETY: geteuid is a plain libc call; there is nothing to uphold.
                && meta.uid() == unsafe { libc::geteuid() } =>
        {
            // The switch's session lock ensures that no other mount worker is active here.
            fs::remove_file(&path)?;
        }
        Ok(_) => return Err(io::Error::new(io::ErrorKind::AlreadyExists, "app mount socket path is occupied")),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    let listener = UnixListener::bind(&path)?;
    let socket = SocketPath { identity: inode(&fs::symlink_metadata(&path)?), path };
    fs::set_permissions(&socket.path, Permissions::from_mode(0o600))?;
    listener.set_nonblocking(true)?;
    let (wake, cancel) = UnixStream::pair()?;
    let thread = thread::Builder::new().name("xh-ik-appmount".into()).spawn(move || {
        let _socket = socket;
        if let Err(e) = serve(listener, cancel, views) {
            loge!("ikernel: uicache: app mount service stopped: {e}");
        }
    })?;
    Ok(Worker { wake: Some(wake), thread: Some(thread) })
}

pub(super) fn start(config: &Config) -> Option<Apps> {
    let settings = &config.ikernel;
    if std::env::var("ONEIOS_MODE").as_deref() != Ok("ikernel")
        || !config.runtime.ends_with("/runtime")
        || !settings.root.ends_with("/ikernel-root")
    {
        return None;
    }
    let root = Path::new(&settings.root);
    if !settings.jailbreak
        && (settings.was_set("ikernel-jailbreak") || !root.join("private/var/jb/.oneios_jb_enabled").is_file())
    {
        return None;
    }
    let parent = root.parent()?;
    let mut views = match Views::new(root) {
        Ok(views) => views,
        Err(e) => {
            loge!("ikernel: uicache: package app mounts unavailable: {e}");
            return None;
        }
    };
    if let Err(e) = views.mount_boot_apps() {
        loge!("ikernel: uicache: could not enumerate package apps at boot: {e}");
    }
    let views = Arc::new(Mutex::new(views));
    let worker = match start_worker(parent.join(SOCKET_NAME), Arc::clone(&views)) {
        Ok(worker) => Some(worker),
        Err(e) => {
            loge!("ikernel: uicache: runtime package app mounts unavailable: {e}");
            None
        }
    };
    Some(Apps { _worker: worker, _views: views })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mountpoint_left_by_an_earlier_session_is_taken_over_and_nothing_else_is() {
        let dir = std::env::temp_dir().join(format!("oneios-appmount-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let fresh = dir.join("Fresh.app");
        claim_mountpoint(&fresh).unwrap();
        assert!(fresh.is_dir(), "a new mountpoint is made");

        let stale = dir.join("Sileo.app");
        fs::create_dir(&stale).unwrap();
        claim_mountpoint(&stale).expect("an empty directory an earlier session left is taken over");
        assert!(stale.is_dir() && fs::read_dir(&stale).unwrap().next().is_none());

        let real = dir.join("Real.app");
        fs::create_dir(&real).unwrap();
        fs::write(real.join("Info.plist"), b"x").unwrap();
        assert!(claim_mountpoint(&real).is_err(), "a directory with contents is never removed");
        assert!(real.join("Info.plist").is_file());

        let file = dir.join("File.app");
        fs::write(&file, b"x").unwrap();
        assert_eq!(claim_mountpoint(&file).unwrap_err().kind(), io::ErrorKind::AlreadyExists, "a file stays");

        let link = dir.join("Link.app");
        std::os::unix::fs::symlink(&stale, &link).unwrap();
        assert_eq!(claim_mountpoint(&link).unwrap_err().kind(), io::ErrorKind::AlreadyExists, "a link is not followed");
        assert!(stale.is_dir(), "the link's target stays");

        fs::remove_dir_all(&dir).unwrap();
    }
}
