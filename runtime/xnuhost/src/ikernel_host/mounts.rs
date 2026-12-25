// SPDX-License-Identifier: MIT
//! Read-only guest views in the takeover's private mount namespace.
use std::ffi::CString;
use std::fs::File;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::{fs, io};
use xh_core::loge;

pub(super) struct Session(pub(super) Vec<Attachment>);

pub(super) struct Attachment {
    path: PathBuf,
    c_path: CString,
    device: u64,
    inode: u64,
}

pub(super) struct Detached {
    tree: OwnedFd,
    device: u64,
    inode: u64,
}

impl Detached {
    /// Prepare a read-only clone before retiring the old view of an updated package.
    pub(super) fn readonly(source: &File) -> io::Result<Self> {
        const OPEN_TREE_CLONE: libc::c_uint = 0x01;
        const MOUNT_ATTR_RDONLY: u64 = 0x01;
        const MOUNT_ATTR_NOSUID: u64 = 0x02;
        const MOUNT_ATTR_NODEV: u64 = 0x04;
        #[repr(C)]
        struct MountAttr {
            set: u64,
            clear: u64,
            propagation: u64,
            userns_fd: u64,
        }
        let source_meta = source.metadata()?;
        // SAFETY: source is a live directory fd, and AT_EMPTY_PATH requests that inode itself.
        let fd = unsafe {
            libc::syscall(
                libc::SYS_open_tree,
                source.as_raw_fd(),
                c"".as_ptr(),
                libc::AT_EMPTY_PATH as libc::c_uint | OPEN_TREE_CLONE | libc::O_CLOEXEC as libc::c_uint,
            )
        };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: open_tree returned a new descriptor owned by this scope.
        let tree = unsafe { OwnedFd::from_raw_fd(fd as libc::c_int) };
        let attrs = MountAttr {
            set: MOUNT_ATTR_RDONLY | MOUNT_ATTR_NOSUID | MOUNT_ATTR_NODEV,
            clear: 0,
            propagation: 0,
            userns_fd: 0,
        };
        // SAFETY: a detached owned mount and an initialized mount_attr layout with its exact size.
        if unsafe {
            libc::syscall(
                libc::SYS_mount_setattr,
                tree.as_raw_fd(),
                c"".as_ptr(),
                libc::AT_EMPTY_PATH,
                &attrs as *const MountAttr,
                size_of::<MountAttr>(),
            )
        } != 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(Self { tree, device: source_meta.dev(), inode: source_meta.ino() })
    }

    /// Publish the clone at a pinned directory. Guest pathnames are never passed to move_mount.
    pub(super) fn attach(self, session: &mut Session, target: &File, target_path: &Path) -> io::Result<()> {
        const MOVE_MOUNT_F_EMPTY_PATH: libc::c_uint = 0x04;
        const MOVE_MOUNT_T_EMPTY_PATH: libc::c_uint = 0x40;
        let attachment = Attachment {
            path: target_path.to_owned(),
            c_path: CString::new(target_path.as_os_str().as_encoded_bytes())?,
            device: self.device,
            inode: self.inode,
        };
        // SAFETY: both mount endpoints are pinned fds. The detached mount already has its restrictive flags.
        if unsafe {
            libc::syscall(
                libc::SYS_move_mount,
                self.tree.as_raw_fd(),
                c"".as_ptr(),
                target.as_raw_fd(),
                c"".as_ptr(),
                MOVE_MOUNT_F_EMPTY_PATH | MOVE_MOUNT_T_EMPTY_PATH,
            )
        } != 0
        {
            return Err(io::Error::last_os_error());
        }
        session.0.push(attachment);
        Ok(())
    }
}

impl Session {
    pub(super) fn bind(&mut self, source: &Path, target: &Path) -> io::Result<()> {
        let source_meta = fs::metadata(source)?;
        let src = CString::new(source.as_os_str().as_encoded_bytes())?;
        let entry = Attachment {
            path: target.to_owned(),
            c_path: CString::new(target.as_os_str().as_encoded_bytes())?,
            device: source_meta.dev(),
            inode: source_meta.ino(),
        };
        let mount = |flags| {
            // SAFETY: source and destination stay live, no filesystem type or data for bind mounts.
            if unsafe { libc::mount(src.as_ptr(), entry.c_path.as_ptr(), std::ptr::null(), flags, std::ptr::null()) }
                != 0
            {
                return Err(io::Error::other(format!("mount {}: {}", target.display(), io::Error::last_os_error())));
            }
            Ok(())
        };
        mount(libc::MS_BIND)?;
        if let Err(error) = mount(libc::MS_BIND | libc::MS_REMOUNT | libc::MS_RDONLY | libc::MS_NOSUID | libc::MS_NODEV)
        {
            // SAFETY: this is the destination of the bind we just created.
            if unsafe { libc::umount2(entry.c_path.as_ptr(), libc::MNT_DETACH | libc::UMOUNT_NOFOLLOW) } != 0 {
                self.0.push(entry);
            }
            return Err(error);
        }
        self.0.push(entry);
        Ok(())
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        for entry in self.0.iter().rev() {
            if !fs::symlink_metadata(&entry.path)
                .is_ok_and(|m| m.is_dir() && m.dev() == entry.device && m.ino() == entry.inode)
            {
                loge!("ikernel: retaining replaced mountpoint {}", entry.path.display());
                continue;
            }
            // SAFETY: the path still names this session's bound directory.
            if unsafe { libc::umount2(entry.c_path.as_ptr(), libc::MNT_DETACH | libc::UMOUNT_NOFOLLOW) } != 0 {
                loge!("ikernel: unmount {}: {}", entry.path.display(), io::Error::last_os_error());
            }
        }
    }
}
