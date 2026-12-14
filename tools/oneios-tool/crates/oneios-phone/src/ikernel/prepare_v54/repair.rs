//! Explicit, non-destructive recovery of the staged V54 firmware cryptex.

use super::{disk_space, optional, regular, verify_root, VOLUMES};
use anyhow::{bail, ensure, Context, Result};
use oneios_fwprep::install;
use std::fs::{self, File};
use std::os::unix::fs::DirBuilderExt;
use std::path::Path;

pub(super) fn refuse_live_repair(stage: &Path) -> Result<()> {
    let path = stage.join("session/xnuhost.pid");
    if optional(&path)?.is_none() {
        return Ok(());
    }
    regular(&path)?;
    if let Ok(pid) = fs::read_to_string(path)?.trim().parse::<u32>() {
        match fs::read(format!("/proc/{pid}/cmdline")) {
            Ok(cmd) => ensure!(
                !cmd.split(|&b| b == 0).any(|arg| arg.ends_with(b"xnuhost")),
                "an iOS session is running: return to One UI before repairing iKernel"
            ),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
            Err(e) => return Err(e).context("checking whether iOS is running before repair"),
        }
    }
    Ok(())
}

pub(super) fn repair_cryptex(
    stage: &Path,
    stage_fd: &File,
    kernel: &Path,
    root: &Path,
    problem: &anyhow::Error,
) -> Result<()> {
    ensure!(root == stage.join("ikernel-root"), "{problem}. Automatic repair does not change a custom iKernel root");
    let message = problem.to_string();
    ensure!(
        message.contains("cache directory ") || message.contains("dyld_shared_cache_arm64e"),
        "{problem}. This repair restores the dyld cache only"
    );
    regular(&root.join(".system-volume")).context("no standard firmware install marker; existing files kept")?;
    let build = install::root_build(root).map_err(|e| anyhow::anyhow!("checking the installed iKernel build: {e}"))?;
    ensure!(
        build == "24B156",
        "automatic iKernel repair needs an existing 24B156 root; found {build}. Existing files kept"
    );
    let info = stage.join("image.conf");
    regular(&info)?;
    ensure!(
        fs::read_to_string(&info)?.lines().any(|line| line == "build=24B156"),
        "automatic iKernel repair needs the original 24B156 image; existing files kept"
    );
    let (name, len, hash) = VOLUMES[1];
    let image = stage.join("image").join(name);
    ensure!(regular(&image)? == len, "unexpected {name} size; existing files kept");
    disk_space(stage_fd, 10)?;
    println!("iKernel: checking the original 24B156 cryptex");
    ensure!(oneios_common::sha256_file(&image)?.1 == hash, "unexpected 24B156 {name} SHA-256; existing files kept");

    let work = stage.join(".ikernel-cryptex-repair");
    fs::DirBuilder::new().mode(0o700).create(&work).context(
        "cannot start iKernel repair; check for a previous .ikernel-cryptex-repair backup (never removed automatically)",
    )?;
    let cleanup = oneios_common::job::temp(&work);
    let candidate = work.join("OS");
    fs::create_dir(&candidate)?;
    println!("iKernel: restoring the 24B156 cryptex and shared cache");
    install::extract_v54_os_cryptex(&image, &candidate)
        .map_err(|e| anyhow::anyhow!("restoring the OS cryptex: {e}"))?;
    disk_space(stage_fd, 2)?;

    // Never follow a redirected directory or go near private/var or the native APFS disk.
    let mut parent = root.to_owned();
    for part in ["private", "preboot", "Cryptexes"] {
        parent.push(part);
        if optional(&parent)?.is_none() {
            fs::create_dir(&parent)?;
        }
        require_direct_dir(&parent)?;
    }
    let live = parent.join("OS");
    let had_old = optional(&live)?.is_some();
    refuse_live_repair(stage)?;
    if had_old {
        require_direct_dir(&live)?;
    }

    // From this point the work folder may hold the old firmware. Never let cleanup remove it,
    // even if the process is interrupted or the rollback fails.
    cleanup.keep();
    publish_cryptex(&candidate, &live, had_old, || verify_root(kernel, root))?;
    if had_old {
        println!("iKernel: original OS cryptex preserved at {}", candidate.display());
    } else {
        fs::remove_dir(&work).ok();
    }
    println!("iKernel: repaired the OS cryptex; iOS data was not changed");
    Ok(())
}

fn require_direct_dir(path: &Path) -> Result<()> {
    ensure!(
        fs::symlink_metadata(path)?.is_dir() && path.canonicalize()? == path,
        "refusing to change linked or non-directory firmware path {}",
        path.display()
    );
    Ok(())
}

fn publish_cryptex(candidate: &Path, live: &Path, had_old: bool, verify: impl FnOnce() -> Result<()>) -> Result<()> {
    if had_old {
        exchange(candidate, live).context("could not swap in the repaired cryptex; original left in place")?;
    } else {
        fs::rename(candidate, live).context("could not install the missing cryptex")?;
    }
    if let Err(problem) = verify() {
        let restored = if had_old { exchange(live, candidate) } else { fs::rename(live, candidate) };
        if let Err(err) = restored {
            bail!(
                "{problem:#}; rollback failed ({err}). Firmware copies kept at {} and {}",
                live.display(),
                candidate.display()
            );
        }
        bail!("{problem:#}; previous firmware restored and the iOS data was not changed");
    }
    Ok(())
}

#[cfg(any(target_os = "linux", target_os = "android"))]
fn exchange(a: &Path, b: &Path) -> std::io::Result<()> {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    let a = CString::new(a.as_os_str().as_bytes())?;
    let b = CString::new(b.as_os_str().as_bytes())?;
    // SAFETY: two live, NUL-terminated path strings. On error the exchange changes neither path.
    let rc = unsafe {
        libc::syscall(
            libc::SYS_renameat2,
            libc::AT_FDCWD,
            a.as_ptr(),
            libc::AT_FDCWD,
            b.as_ptr(),
            libc::RENAME_EXCHANGE,
        )
    };
    if rc == 0 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error())
    }
}

#[cfg(not(any(target_os = "linux", target_os = "android")))]
fn exchange(_: &Path, _: &Path) -> std::io::Result<()> {
    Err(std::io::Error::other("repair needs atomic directory exchange on the phone"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(any(target_os = "linux", target_os = "android"))]
    fn repair_swaps_only_the_firmware_and_rolls_back_a_bad_replacement() {
        let (stage, _cleanup) = super::super::tests::fixture();
        let root = stage.join("ikernel-root");
        let live = root.join("private/preboot/Cryptexes/OS");
        let candidate = stage.join(".ikernel-cryptex-repair/OS");
        fs::create_dir_all(root.join("private/var")).unwrap();
        fs::create_dir_all(&live).unwrap();
        fs::create_dir_all(&candidate).unwrap();
        fs::create_dir(stage.join("disks")).unwrap();
        fs::write(root.join("private/var/keep"), b"user data").unwrap();
        fs::write(stage.join("disks/disk0s1"), b"native disk").unwrap();
        fs::write(live.join("cache"), b"old").unwrap();
        fs::write(candidate.join("cache"), b"new").unwrap();

        let err = publish_cryptex(&candidate, &live, true, || {
            assert_eq!(fs::read(live.join("cache")).unwrap(), b"new");
            bail!("bad replacement")
        })
        .unwrap_err();
        assert!(err.to_string().contains("previous firmware restored"));
        assert_eq!(fs::read(live.join("cache")).unwrap(), b"old");

        publish_cryptex(&candidate, &live, true, || Ok(())).unwrap();
        assert_eq!(fs::read(live.join("cache")).unwrap(), b"new");
        assert_eq!(fs::read(candidate.join("cache")).unwrap(), b"old");
        assert_eq!(fs::read(root.join("private/var/keep")).unwrap(), b"user data");
        assert_eq!(fs::read(stage.join("disks/disk0s1")).unwrap(), b"native disk");
    }

    #[test]
    fn missing_firmware_is_installed_and_failed_check_reverts_it() {
        let (stage, _cleanup) = super::super::tests::fixture();
        let live = stage.join("missing");
        let candidate = stage.join("staged");
        fs::create_dir(&candidate).unwrap();
        assert!(publish_cryptex(&candidate, &live, false, || bail!("bad replacement")).is_err());
        assert!(!live.exists());
        assert!(candidate.exists());
        publish_cryptex(&candidate, &live, false, || Ok(())).unwrap();
        assert!(live.is_dir());
        assert!(!candidate.exists());
    }
}
