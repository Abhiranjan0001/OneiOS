// SPDX-License-Identifier: GPL-3.0-or-later

//! A restart can leave a nonempty but entirely zeroed SQLite file. Keep it
//! for recovery and let MobileContainerManager create a clean database.

use std::fs::{self, File};
use std::io::{self, Read};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

const DIRECTORIES: &[&str] = &[
    "private/var/mobile/Library/MobileContainerManager",
    "private/var/containers/Library/MobileContainerManager",
    "private/var/root/Library/MobileContainerManager",
    "private/var/db/MobileContainerManager",
];

fn zero_filled(path: &Path, info: &fs::Metadata) -> io::Result<bool> {
    let mut file = File::options().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(path)?;
    let opened = file.metadata()?;
    if !opened.is_file() || (opened.dev(), opened.ino()) != (info.dev(), info.ino()) {
        return Ok(false);
    }
    let mut buf = [0; 32 * 1024];
    let mut total = 0;
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            return Ok(total == info.len());
        }
        if buf[..n].iter().any(|&byte| byte != 0) {
            return Ok(false);
        }
        total += n as u64;
    }
}

fn suffixed(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    name.into()
}

fn backup_names(paths: &[PathBuf]) -> io::Result<Vec<PathBuf>> {
    'candidate: for n in 1..=u32::MAX {
        let suffix = if n == 1 { ".corrupt".to_owned() } else { format!(".corrupt.{n}") };
        let backups: Vec<_> = paths.iter().map(|path| suffixed(path, &suffix)).collect();
        for path in &backups {
            match path.symlink_metadata() {
                Ok(_) => continue 'candidate,
                Err(e) if e.kind() == io::ErrorKind::NotFound => (),
                Err(e) => return Err(e),
            }
        }
        return Ok(backups);
    }
    Err(io::ErrorKind::AlreadyExists.into())
}

fn quarantine(path: &Path) -> io::Result<()> {
    let info = path.symlink_metadata()?;
    if !info.is_file() || info.len() == 0 || !zero_filled(path, &info)? {
        return Ok(());
    }
    let mut paths = Vec::new();
    for suffix in ["-wal", "-journal", "-shm"] {
        let sidecar = suffixed(path, suffix);
        let info = match sidecar.symlink_metadata() {
            Ok(info) => info,
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e),
        };
        // A WAL or rollback journal might hold the only good copy of
        // committed pages. Shared memory is just the transient WAL index.
        if !info.is_file() || (suffix != "-shm" && !zero_filled(&sidecar, &info)?) {
            return Ok(());
        }
        paths.push(sidecar);
    }
    // Move the main file last so an interrupted run leaves it available
    // to trigger a retry. Roll back the sidecars if any rename fails.
    paths.push(path.to_owned());
    let backups = backup_names(&paths)?;
    for (i, (src, dst)) in paths.iter().zip(&backups).enumerate() {
        if let Err(e) = fs::rename(src, dst) {
            for j in (0..i).rev() {
                let _ = fs::rename(&backups[j], &paths[j]);
            }
            return Err(e);
        }
    }
    eprintln!("fwprep: zero-filled {} saved as {}", path.display(), backups.last().unwrap().display());
    Ok(())
}

/// Only for a stopped guest. A failed optional repair must not prevent
/// launchd preparation or the repair of other databases.
pub(crate) fn quarantine_zeroed_databases(root: &Path) {
    if !root.canonicalize().is_ok_and(|dir| dir.parent().is_some()) {
        return;
    }
    for rel in DIRECTORIES {
        let Some(dir) = crate::identity::real_dir(root, rel) else { continue };
        let entries = match fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(e) => {
                eprintln!("fwprep: cannot inspect {rel}: {e}");
                continue;
            }
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if matches!(path.extension().and_then(|s| s.to_str()), Some("sqlite3" | "sqlite" | "db")) {
                if let Err(e) = quarantine(&path) {
                    eprintln!("fwprep: cannot check {}: {e}", path.display());
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::util::testutil::TempDir;
    use std::os::unix::fs::symlink;

    #[test]
    fn job_keeps_a_consistent_backup_and_leaves_rebuilt_databases_alone() {
        let root = TempDir::new();
        let dir = root.join(DIRECTORIES[0]);
        fs::create_dir_all(&dir).unwrap();
        let db = dir.join("references.sqlite3");
        fs::write(&db, [0; 32769]).unwrap();
        fs::write(suffixed(&db, "-shm"), b"index").unwrap();
        fs::write(suffixed(&db, "-wal"), [0; 20]).unwrap();
        fs::write(suffixed(&db, "-journal"), []).unwrap();
        fs::write(suffixed(&db, "-wal.corrupt"), b"old").unwrap();
        let job = || crate::launchd::job_cmd(&["-root".into(), root.path().display().to_string()]).unwrap();
        job();
        for suffix in ["", "-shm", "-wal", "-journal"] {
            assert!(!suffixed(&db, suffix).exists());
            assert!(suffixed(&db, &format!("{suffix}.corrupt.2")).is_file());
        }
        assert_eq!(fs::read(suffixed(&db, "-wal.corrupt")).unwrap(), b"old");
        fs::write(&db, b"SQLite format 3\0").unwrap();
        job();
        assert_eq!(fs::read(db).unwrap(), b"SQLite format 3\0");
    }

    #[test]
    fn preserve_possible_recovery_data_empty_files_and_links() {
        let root = TempDir::new();
        let dir = root.join(DIRECTORIES[1]);
        fs::create_dir_all(&dir).unwrap();
        let outside = TempDir::new();
        let other = outside.join("other.db");
        fs::write(&other, [0; 16]).unwrap();
        let redirect = root.join(DIRECTORIES[2]);
        fs::create_dir_all(redirect.parent().unwrap()).unwrap();
        symlink(outside.path(), &redirect).unwrap();
        symlink(&other, dir.join("link.db")).unwrap();
        fs::write(dir.join("empty.sqlite"), []).unwrap();
        fs::write(dir.join("other.txt"), [0; 12]).unwrap();
        let mut damaged = vec![0; 32769];
        damaged[32768] = 1;
        fs::write(dir.join("partial.db"), &damaged).unwrap();
        for name in ["a.db", "b.sqlite", "c.sqlite3"] {
            fs::write(dir.join(name), [0; 512]).unwrap();
        }
        fs::write(dir.join("a.db-wal"), b"transaction").unwrap();
        fs::write(dir.join("b.sqlite-journal"), b"journal").unwrap();
        symlink(&other, dir.join("c.sqlite3-wal")).unwrap();
        quarantine_zeroed_databases(root.path());
        for name in ["a.db", "b.sqlite", "c.sqlite3", "empty.sqlite", "other.txt", "partial.db"] {
            assert!(dir.join(name).is_file(), "{name}");
        }
        assert!(dir.join("link.db").is_symlink());
        assert!(other.exists());
    }
}
