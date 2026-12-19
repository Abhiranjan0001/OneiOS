//! Prepare a first Gunyah installation using the release's assembly kit and a pinned IPSW.

use super::{adt, firmware, need, policies, says::Says, seed, sha256_file, stage, workers, Ctx, Result, IOS_BUILD};
use oneios_common::job;
use serde_json::Value;
use std::fs::{self, File, OpenOptions};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

const IPSW_PROFILE: &str = "lib/profiles/ios-27.0.1-iPhone18-2.toml";
const USAGE: &str = "usage: oneios-tool build gunyah prepare --runtime DIR [--source IPSW] [--stage DIR]";

fn checked_path(path: &Path) -> Result<&str> {
    path.to_str().ok_or_else(|| format!("path is not UTF-8: {}", path.display()))
}

fn read_json(path: &Path) -> Result<Value> {
    let bytes = fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    serde_json::from_slice(&bytes).map_err(|e| format!("{}: {e}", path.display()))
}

fn verify_loaders(dir: &Path) -> Result<()> {
    let doc = read_json(&dir.join("manifest.json"))?;
    if doc["format"] != 1 || doc["architecture"] != "aarch64" {
        return Err("unsupported Gunyah EFI loader manifest".into());
    }
    for name in firmware::LOADER_FILES {
        let file = dir.join(name);
        let meta = file.symlink_metadata().map_err(|e| format!("{}: {e}", file.display()))?;
        if !meta.is_file() || meta.len() == 0 || meta.len() > 32 << 20 {
            return Err(format!("{}: invalid Gunyah loader file", file.display()));
        }
        if doc["files"][name].as_str() != Some(sha256_file(&file)?.as_str()) {
            return Err(format!("{}: Gunyah loader checksum mismatch", file.display()));
        }
    }
    Ok(())
}

fn lock_workspace(dir: &Path) -> Result<File> {
    let mut builder = fs::DirBuilder::new();
    builder.mode(0o700);
    match builder.create(dir) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(e) => return Err(format!("{}: {e}", dir.display())),
    }
    use std::os::unix::fs::MetadataExt;
    let meta = dir.symlink_metadata().map_err(|e| format!("{}: {e}", dir.display()))?;
    if !meta.is_dir() || meta.uid() != unsafe { libc::geteuid() } || meta.mode() & 0o022 != 0 {
        return Err(format!("{} must be a real directory owned by the installer", dir.display()));
    }
    let lock = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(dir.join("prepare.lock"))
        .map_err(|e| format!("{}: {e}", dir.display()))?;
    if unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
        let error = std::io::Error::last_os_error();
        if error.kind() == std::io::ErrorKind::WouldBlock {
            return Err("Gunyah setup is already running on this phone. Wait for it to finish, then check again".into());
        }
        return Err(format!("could not lock {}: {error}", dir.display()));
    }
    Ok(lock)
}

fn prepare(runtime: &Path, destination: &Path, source: Option<&str>) -> Result<()> {
    let parent = destination.parent().filter(|p| p.is_dir()).ok_or("Gunyah stage parent is missing")?;
    let stage_name = destination.file_name().and_then(|n| n.to_str()).ok_or("invalid Gunyah stage name")?;
    let work = parent.join(format!(".{stage_name}.prepare"));
    let _lock = lock_workspace(&work)?;
    stage::check_destination(destination)?;
    let says = Says::start("Checking the Gunyah setup kit");
    let progress = |message: &str| says.step(message);
    // A setup the app stopped listening to may have finished by itself.
    if stage::complete(destination) {
        progress("Gunyah guest is ready");
        return Ok(());
    }

    let loaders = runtime.join("lib/gunyah/loaders");
    let kernel = runtime.join("lib/gunyah/kernel-seed");
    let profile = runtime.join(IPSW_PROFILE);
    let profile = checked_path(&profile)?;
    if oneios_image::profile_os(profile).is_none_or(|os| os.build != IOS_BUILD || os.device != "iPhone18,2") {
        return Err("the runtime lacks the pinned Gunyah IPSW profile".into());
    }
    verify_loaders(&loaders)?;
    seed::verify(&kernel)?;
    let addon = firmware::guest_addon(runtime)?;
    need(&addon, "reinstall a runtime with the 24A446 GPU boot add-on")?;
    need(&addon.with_file_name("gpuaddon.cdhashes"), "reinstall the matching 24A446 GPU boot add-on hashes")?;
    let ctx = Ctx {
        root: runtime.to_path_buf(),
        out: work.clone(),
        build: IOS_BUILD.to_owned(),
        images: work.join("images"),
        kernel_kc: work.join("prelink/kernel.kc"),
        addon,
        serial: None,
        data_gb: 16,
        force: false,
        jobs: workers(),
    };
    let indir = work.join("ipsw");
    let inputs = checked_path(&indir)?;
    if ctx.images.exists() {
        let manifest = read_json(&ctx.images.join("manifest.json"))?;
        if manifest["build"] != IOS_BUILD
            || manifest["device"] != "iPhone18,2"
            || manifest["profile"]["sha256"].as_str() != Some(sha256_file(Path::new(profile))?.as_str())
        {
            return Err("cached guest images use a different IPSW profile".into());
        }
        progress("Verifying the prepared guest images");
        oneios_image::verify_set(checked_path(&ctx.images)?, false)
            .map_err(|e| format!("cached guest images failed verification: {e}"))?;
    } else {
        progress("Downloading and preparing iOS 27.0.1 guest images");
        let mut args = [
            profile,
            "--indir",
            inputs,
            "--out",
            checked_path(&ctx.images)?,
            "--vm-backend",
            "gunyah",
            "--no-kernel",
            "--no-tweaks",
            "--no-fairplay",
            "--no-sapd",
            "--resume",
        ]
        .map(str::to_owned)
        .to_vec();
        if let Some(source) = source {
            args.extend(["--source".into(), source.into()]);
        }
        if oneios_imagebuild::main(&args) != 0 {
            return Err("iOS guest image preparation failed; the resumable download was kept".into());
        }
    }

    progress("Verifying the kernelcache and device tree from the IPSW");
    oneios_image::fetch(profile, inputs, ctx.jobs, Some("kernelcache,devicetree,buildmanifest"), source, true)
        .map_err(|e| e.to_string())?;
    let members = oneios_image::profile_text(profile, "members").map_err(|e| e.to_string())?;
    let member = |role| -> Result<PathBuf> {
        members
            .lines()
            .filter_map(|line| line.split_once('\t').and_then(|(name, tail)| (name == role).then_some(tail)))
            .filter_map(|tail| tail.split('\t').next())
            .next()
            // (`image fetch` keeps a member under its file name, not its path in the IPSW)
            .and_then(|path| path.rsplit('/').next())
            .map(|name| indir.join(name))
            .ok_or_else(|| format!("IPSW profile has no {role} member"))
    };
    let cache = work.join("kernelcache.macho");
    let identity = work.join("devicetree.bin");
    for (role, dest) in [("kernelcache", &cache), ("devicetree", &identity)] {
        oneios_image::im4p::cmd(checked_path(&member(role)?)?, checked_path(dest)?).map_err(|e| e.to_string())?;
    }

    progress("Signing the guest's verified root");
    policies::build(&ctx)?;
    let owner_path = ctx.verified_root().join("trusted-key.bin");
    let owner = fs::read(&owner_path).map_err(|e| format!("{}: {e}", owner_path.display()))?;
    let template = fs::read(kernel.join("xnu.macho")).map_err(|e| format!("Gunyah kernel seed: {e}"))?;
    let xnu = work.join("xnu.macho");
    fs::write(&xnu, policies::bind_kernel(&template, &owner)?).map_err(|e| format!("{}: {e}", xnu.display()))?;

    progress("Prelinking the Gunyah kernel");
    let kb = kernel.join("kb");
    let pl = oneios_imagebuild::Prelink::from_kb(checked_path(&xnu)?, checked_path(&kb)?);
    oneios_prelink::build::build(&oneios_prelink::build::Args {
        kernel: pl.xnu,
        kernelcache: checked_path(&cache)?.into(),
        profile: pl.profile,
        reviewed: pl.reviewed,
        more_reviewed: pl.more_reviewed,
        pairs: pl.pairs,
        stubs: pl.stubs,
        xnuprelink: pl.xnuprelink,
        reference: None,
        out: checked_path(&work.join("prelink"))?.into(),
        repo: None,
        no_git: true,
        oneios_commit: None,
        xnuprelink_commit: None,
        remove_work: true,
        native: true,
    })
    .map_err(|e| format!("prelink Gunyah kernel: {e:#}"))?;

    progress("Assembling the Gunyah boot disk");
    let efi = ctx.efi();
    fs::create_dir_all(&efi).map_err(|e| format!("{}: {e}", efi.display()))?;
    for name in ["UniXNU.efi", "DarwinBoot.efi"] {
        fs::copy(loaders.join(name), efi.join(name)).map_err(|e| format!("copy {name}: {e}"))?;
    }
    adt::build_local(&ctx, &kernel.join("base.adt"), &identity)?;
    firmware::disk_with_config(&ctx, &loaders.join("unixnu.toml"))?;

    job::check().map_err(|_| "Gunyah setup stopped before installing the guest".to_owned())?;
    progress("Installing the Gunyah guest");
    stage::place(&ctx, destination)?;
    progress("Gunyah guest is ready");
    Ok(())
}

pub(super) fn run(args: &[String]) -> Result<()> {
    let (mut runtime, mut source, mut destination) = (None, None, PathBuf::from(stage::STAGE));
    let mut words = args.iter();
    while let Some(option) = words.next() {
        let value = words.next().ok_or(USAGE)?;
        match option.as_str() {
            "--runtime" => runtime = Some(PathBuf::from(value)),
            "--source" => source = Some(value.as_str()),
            "--stage" => destination = PathBuf::from(value),
            _ => return Err(USAGE.into()),
        }
    }
    let runtime = runtime.ok_or(USAGE)?;
    prepare(&runtime, &destination, source)
}
