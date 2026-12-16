//! Compare the stopped volumes before any intentional changes to the new
//! Home Screen or LaunchServices caches. Never log guest names or contents.
use super::{directory, DATA};
use anyhow::{ensure, Context, Result};
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::Read;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::Path;

#[cfg(any(target_os = "linux", target_os = "android"))]
fn attributes(path: &Path, names: &mut [u8]) -> Result<std::collections::BTreeMap<Vec<u8>, Vec<u8>>> {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    let path = CString::new(path.as_os_str().as_bytes())?;
    let mut attrs = std::collections::BTreeMap::new();
    // Android's security label is host policy. Guest metadata, including
    // Darwin ownership, file flags and document IDs, lives under user.*.
    // SAFETY: path is terminated, and names is writable for the specified length.
    let n = unsafe { libc::llistxattr(path.as_ptr(), names.as_mut_ptr().cast(), names.len()) };
    if n < 0 {
        let err = std::io::Error::last_os_error();
        if err.raw_os_error() == Some(libc::ENOTSUP) {
            return Ok(attrs);
        }
        return Err(err.into());
    }
    for key in names[..n as usize].split(|b| *b == 0).filter(|k| k.starts_with(b"user.")) {
        let key = CString::new(key)?;
        // SAFETY: both strings are terminated. A null buffer of size zero queries the length.
        let size = unsafe { libc::lgetxattr(path.as_ptr(), key.as_ptr(), std::ptr::null_mut(), 0) };
        ensure!((0..=65536).contains(&size), "cannot read guest metadata");
        let mut value = vec![0u8; size as usize];
        // SAFETY: the value buffer has the full queried length. No symlinks are followed.
        let got = unsafe { libc::lgetxattr(path.as_ptr(), key.as_ptr(), value.as_mut_ptr().cast(), value.len()) };
        ensure!(got == size, "guest metadata changed during migration");
        attrs.insert(key.into_bytes(), value);
    }
    Ok(attrs)
}

fn files_match(left: &Path, right: &Path, mut remaining: u64, buffers: &mut [u8]) -> Result<bool> {
    let open = |p: &Path| File::options().read(true).custom_flags(libc::O_NOFOLLOW).open(p);
    let (mut a, mut b) = (open(left)?, open(right)?);
    let (x, y) = buffers.split_at_mut(buffers.len() / 2);
    while remaining > 0 {
        let n = remaining.min(x.len() as u64) as usize;
        a.read_exact(&mut x[..n])?;
        b.read_exact(&mut y[..n])?;
        if x[..n] != y[..n] {
            return Ok(false);
        }
        remaining -= n as u64;
    }
    Ok(a.read(&mut x[..1])? == 0 && b.read(&mut y[..1])? == 0)
}

pub(super) fn verify(old: &Path, root: &Path) -> Result<()> {
    let dev = directory(old)?.dev();
    ensure!(directory(root)?.dev() == dev, "unexpected migration volume");
    let mut buffers = vec![0u8; 512 * 1024];
    let mut pending = Vec::new();
    let mut links = HashMap::new();
    for name in DATA {
        directory(&old.join(name))?;
        directory(&root.join(name))?;
        pending.push((old.join(name), root.join(name)));
    }
    while let Some((src, dst)) = pending.pop() {
        let a = src.symlink_metadata().context("source Data entry unavailable")?;
        let b = dst.symlink_metadata().context("missing copied Data entry")?;
        ensure!(a.dev() == dev && b.dev() == dev && a.ino() != b.ino(), "guest volumes are not independent");
        ensure!((a.mode(), a.uid(), a.gid()) == (b.mode(), b.uid(), b.gid()), "guest permissions changed");
        #[cfg(any(target_os = "linux", target_os = "android"))]
        ensure!(attributes(&src, &mut buffers)? == attributes(&dst, &mut buffers)?, "guest attributes changed");
        if a.is_dir() {
            let before = pending.len();
            for entry in fs::read_dir(&src)? {
                let entry = entry?;
                pending.push((entry.path(), dst.join(entry.file_name())));
            }
            let count = fs::read_dir(&dst)?.try_fold(0usize, |n, entry| entry.map(|_| n + 1))?;
            ensure!(count == pending.len() - before, "guest directory contents changed");
        } else if a.is_symlink() {
            ensure!(fs::read_link(&src)?.as_os_str() == fs::read_link(&dst)?.as_os_str(), "guest link changed");
        } else if a.is_file() {
            ensure!(a.len() == b.len(), "guest file length changed");
            if a.nlink() > 1 || b.nlink() > 1 {
                let (inode, count, expected) = links.entry(a.ino()).or_insert((b.ino(), 0u64, b.nlink()));
                ensure!(*inode == b.ino() && *expected == b.nlink(), "guest hard links changed");
                *count += 1;
                if *count > 1 {
                    continue;
                }
            }
            ensure!(files_match(&src, &dst, a.len(), &mut buffers)?, "guest file contents changed");
        } else {
            ensure!(a.rdev() == b.rdev(), "guest special file changed");
        }
    }
    ensure!(links.values().all(|(_, count, expected)| count == expected), "copied data has external links");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ikernel::prepare_v54::tests::fixture;
    use std::os::unix::fs::{symlink, PermissionsExt};

    const PHOTO: &str = "private/var/mobile/Media/DCIM/100APPLE/IMG_0001.HEIC";
    const PREFS: &str = "private/var/mobile/Library/Preferences/org.oneios.ControlCenter.plist";
    const APP: &str = "private/var/mobile/Containers/Data/Application/example/Documents/file";
    const RECORD: &str = "private/xarts/record";

    fn migration(test: impl FnOnce(&Path, &Path)) {
        let (stage, _guard) = fixture();
        let old = stage.join("ikernel-root");
        let work = stage.join(".prepare");
        let new = work.join("root");
        for root in [&old, &new] {
            for dir in DATA {
                fs::create_dir_all(root.join(dir)).unwrap();
            }
        }
        for name in [PHOTO, PREFS, APP, RECORD, "private/var/.data-volume"] {
            let path = old.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, b"original").unwrap();
            fs::set_permissions(path, fs::Permissions::from_mode(0o640)).unwrap();
        }
        fs::write(old.join(PHOTO), vec![42; 524_289]).unwrap();
        symlink("../missing", old.join("private/var/link")).unwrap();
        fs::hard_link(old.join(APP), old.join("private/var/alias")).unwrap();
        super::super::copy_data(&old, &new, &work).unwrap();
        verify(&old, &new).unwrap();
        test(&old, &new);
        assert_eq!(fs::read(old.join(APP)).unwrap(), b"original");
        assert_eq!(fs::read(old.join(PREFS)).unwrap(), b"original");
        assert_eq!(fs::read(old.join(RECORD)).unwrap(), b"original");
    }

    #[test]
    fn detects_equal_length_corruption_missing_data_and_wrong_permissions() {
        migration(|old, new| {
            let photo = new.join(PHOTO);
            let mut bytes = fs::read(&photo).unwrap();
            *bytes.last_mut().unwrap() = 7;
            fs::write(&photo, bytes).unwrap();
            let err = verify(old, new).unwrap_err().to_string();
            assert!(err.contains("contents changed") && !err.contains("IMG_"));
            fs::copy(old.join(PHOTO), &photo).unwrap();
            fs::set_permissions(new.join(PREFS), fs::Permissions::from_mode(0o600)).unwrap();
            assert!(verify(old, new).is_err());
            fs::set_permissions(new.join(PREFS), fs::Permissions::from_mode(0o640)).unwrap();
            verify(old, new).unwrap();
            fs::remove_file(new.join(RECORD)).unwrap();
            assert!(verify(old, new).is_err());
        });
    }

    #[test]
    fn rejects_shared_files_broken_hard_links_and_retargeted_symlinks() {
        migration(|old, new| {
            let file = new.join(APP);
            fs::remove_file(&file).unwrap();
            fs::copy(old.join(APP), &file).unwrap();
            assert!(verify(old, new).is_err());
            fs::remove_file(&file).unwrap();
            fs::hard_link(old.join(APP), &file).unwrap();
            assert!(verify(old, new).is_err());
            fs::remove_file(&file).unwrap();
            fs::hard_link(new.join("private/var/alias"), &file).unwrap();
            verify(old, new).unwrap();
            let link = new.join("private/var/link");
            fs::remove_file(&link).unwrap();
            symlink("../different", link).unwrap();
            assert!(verify(old, new).is_err());
        });
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn detects_changed_guest_attributes() {
        use std::os::fd::AsRawFd;
        migration(|old, new| {
            let file = File::open(new.join(PREFS)).unwrap();
            // SAFETY: file is live, the name is terminated and two value bytes are readable.
            let status =
                unsafe { libc::fsetxattr(file.as_raw_fd(), c"user.idroid.mode".as_ptr(), b"ab".as_ptr().cast(), 2, 0) };
            if status != 0 && std::io::Error::last_os_error().raw_os_error() == Some(libc::ENOTSUP) {
                return;
            }
            assert_eq!(status, 0);
            assert!(verify(old, new).unwrap_err().to_string().contains("attributes"));
        });
    }
}
