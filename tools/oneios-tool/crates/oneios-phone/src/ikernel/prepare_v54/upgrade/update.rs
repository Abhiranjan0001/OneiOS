//! The Android app supplies no profile, URLs, paths inside the slot or version choices.
//! Keep the same preparation lock through the download, Data copy and verified exchange.
use super::{
    available_bytes, configured_root, data_bytes, directory, guest, lock_stage, optional, prepare_locked, profile,
    regular, select_locked, source_build, stopped, verify_root, GIB,
};
use anyhow::{ensure, Context, Result};
use std::fs::{self, File};
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::{Path, PathBuf};

const BUILD: &str = "24C69";
const PROFILE: &[u8] =
    include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../../profiles/ios-27.3-iPhone18,2.toml"));

fn private_dir(path: &Path, owner: u32) -> Result<()> {
    if optional(path)?.is_none() {
        fs::DirBuilder::new().mode(0o700).create(path)?;
    }
    let meta = directory(path)?;
    ensure!(meta.uid() == owner && meta.mode() & 0o077 == 0, "expected a private iOS update directory");
    Ok(())
}

fn download_dir(stage: &Path) -> Result<PathBuf> {
    let owner = if cfg!(target_os = "android") { 0 } else { stage.metadata()?.uid() };
    let slot = stage.join(format!(".v54-{BUILD}"));
    private_dir(&slot, owner)?;
    for name in ["root", "disks", ".prepare"] {
        ensure!(optional(&slot.join(name))?.is_none(), "a previous {BUILD} {name} exists. Preserve it before retrying");
    }
    let inputs = slot.join("firmware");
    private_dir(&inputs, owner)?;
    // The range downloader resumes ordinary partial files. Reject redirects,
    // including state files and cached AEA keys, before opening any for writing.
    for entry in fs::read_dir(&inputs)? {
        let meta = entry?.metadata()?;
        ensure!(meta.is_file() && meta.uid() == owner && meta.nlink() == 1, "unexpected firmware cache entry");
    }
    let profile = inputs.join("profile.toml");
    if optional(&profile)?.is_none() {
        ensure!(fs::read_dir(&inputs)?.next().is_none(), "unidentified firmware cache");
        File::create_new(&profile)?.write_all(PROFILE)?;
    }
    ensure!(
        regular(&profile)? == PROFILE.len() as u64 && fs::read(profile)? == PROFILE,
        "different staged firmware profile"
    );
    Ok(inputs)
}

fn room(inputs: &Path, target: &profile::Target) -> Result<u64> {
    // Count already allocated stored ranges only. Sparse partials can have
    // their final logical size after the very first range.
    let mut required = 24 * GIB;
    for member in &target.members {
        let file = inputs.join(&member.name);
        let partial = inputs.join(format!("{}.part", member.name));
        let allocated = optional(&file)?.or(optional(&partial)?).map_or(0, |m| m.blocks().saturating_mul(512));
        required += member.size.saturating_sub(allocated);
    }
    Ok(required)
}

pub(in crate::ikernel) fn update(stage: &Path, check: bool) -> Result<()> {
    let lock = lock_stage(stage, check)?;
    stopped(stage)?;
    let (root, config) = configured_root(stage)?;
    ensure!(root == stage.join("ikernel-root"), "update requires the default native root");
    let build = source_build(stage, &root)?;
    regular(&root.join(".system-volume"))?;
    regular(&root.join("private/var/.data-volume"))?;
    ensure!(build == "24B156" || build == BUILD, "unsupported native iOS build {build}");
    if check {
        println!("iKernel: installed {build}");
        return Ok(());
    }
    if build != BUILD {
        verify_root(&stage.join("runtime/bin/ikernel"), &root)?;
        let payload = guest::Payload::load(stage, &config)?;
        payload.require_companion(stage)?;
        let inputs = download_dir(stage)?;
        let manifest = inputs.join("profile.toml");
        let target = profile::load(&manifest)?;
        ensure!(target.build == BUILD, "wrong native upgrade target");
        let free = available_bytes(&lock.0)?;
        let need = room(&inputs, &target)?.checked_add(data_bytes(&root)?).context("invalid total update size")?;
        ensure!(free >= need, "iOS 27.3 needs at least {} GiB free ({} GiB available)", need.div_ceil(GIB), free / GIB);
        println!("iKernel: downloading iOS 27.3 from Apple");
        oneios_image::fetch(
            manifest.to_str().context("profile path")?,
            inputs.to_str().context("firmware directory")?,
            oneios_common::job::default_jobs(),
            Some("os,systemos,devicetree"),
            None,
            true,
        )
        .map_err(|e| anyhow::anyhow!("iOS 27.3 download failed: {e}"))?;
        payload.require_companion(stage)?;
        prepare_locked(stage, BUILD, &lock)?;
    }
    select_locked(stage, BUILD, &lock)?;
    println!("iKernel: installed {BUILD}");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ikernel::prepare_v54::tests::fixture;
    use std::os::unix::fs::symlink;

    #[test]
    fn app_update_resumes_only_a_matching_private_download() {
        let (stage, _guard) = fixture();
        let dir = download_dir(&stage).unwrap();
        let target = profile::load(&dir.join("profile.toml")).unwrap();
        assert_eq!(target.build, BUILD);
        let required = room(&dir, &target).unwrap();
        assert_eq!(required, 24 * GIB + target.members.iter().map(|m| m.size).sum::<u64>());
        let partial = dir.join(format!("{}.part", target.members[1].name));
        File::create(&partial).unwrap().set_len(target.members[1].size).unwrap();
        assert_eq!(room(&dir, &target).unwrap(), required);
        assert_eq!(download_dir(&stage).unwrap(), dir);
        fs::write(dir.join("profile.toml"), "changed").unwrap();
        assert!(download_dir(&stage).is_err());
        assert_eq!(fs::read(dir.join("profile.toml")).unwrap(), b"changed");
    }

    #[test]
    fn app_update_preserves_old_slots_and_rejects_linked_partial_files() {
        let (stage, _guard) = fixture();
        let dir = download_dir(&stage).unwrap();
        symlink(stage.join("runtime/bin/ikernel"), dir.join("inputs.json")).unwrap();
        assert!(download_dir(&stage).is_err());
        fs::remove_file(dir.join("inputs.json")).unwrap();
        fs::create_dir(dir.parent().unwrap().join("root")).unwrap();
        assert!(download_dir(&stage).is_err());
    }

    #[test]
    fn app_update_refuses_unprepared_and_custom_roots_before_download() {
        let (stage, _guard) = fixture();
        assert!(update(&stage, true).is_err());
        assert!(update(&stage, false).is_err());
        fs::create_dir(stage.join("config")).unwrap();
        fs::write(stage.join("config/xnuhost.conf"), "ikernel-root=/data/custom\n").unwrap();
        assert!(update(&stage, false).unwrap_err().to_string().contains("default native root"));
        assert!(!stage.join(".v54-24C69").exists());
    }
}
