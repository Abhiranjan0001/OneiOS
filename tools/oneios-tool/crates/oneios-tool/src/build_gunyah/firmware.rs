// SPDX-License-Identifier: Apache-2.0
//! `build gunyah edk2`, `loaders` and `disk`: the UEFI firmware crosvm boots and the boot disk it reads.
//!
//! Ported from Cris's build-edk2-gunyah.sh, build-uefi-loaders.sh and build-efi-disk.sh (crisazas/OneOS 732c97e,
//! Apache-2.0). edk2's own `build` and UniXNU's package/build.sh do the work; this module puts their sources at the
//! pins, applies runtime/gunyah/patches/{edk2,darwinboot} and checks the outputs.

use super::{checked, copy, fetch, git, git_head, need, patch_files, pin, Ctx, Result, EDK2_SUBMODULE};
use oneios_common::job;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// edk2's environment script wants no arguments and unset variables; the build then runs in the same shell.
const EDK2_BUILD: &str = r#"set +u; set --; . "$EDK2_DIR/edksetup.sh"; set -u
mkdir -p "$WORKSPACE"
make -C "$EDK_TOOLS_PATH" -j1 >/dev/null
build -n "$JOBS" -t GCC -a AARCH64 -b RELEASE -D DISABLE_NEW_DEPRECATED_INTERFACES=TRUE -D PCI_CAM_MODE=FALSE \
  -p GunyahPkg/GunyahKernel.dsc"#;

/// Applies a patch unless it is already in (Cris's reverse dry run), whitespace ignored (edk2 has CRLF files).
fn apply_once(dir: &Path, file: &Path) -> Result<()> {
    let input = |f: &Path| fs::File::open(f).map_err(|e| format!("{}: {e}", f.display()));
    let applied = Command::new("patch")
        .arg("-d")
        .arg(dir)
        .args(["-sfRp1", "--dry-run", "--ignore-whitespace"])
        .stdin(input(file)?)
        .output()
        .is_ok_and(|o| o.status.success());
    if applied {
        return Ok(());
    }
    checked(
        Command::new("patch")
            .arg("-d")
            .arg(dir)
            .args(["-tNp1", "--ignore-whitespace", "--no-backup-if-mismatch"])
            .stdin(input(file)?),
        &format!("patch {}", file.display()),
    )
}

pub(crate) fn edk2(ctx: &Ctx) -> Result<()> {
    let src = ctx.out.join("src/edk2-gunyah");
    fetch(&pin("edk2-gunyah"), &src, &ctx.log("fetch-edk2-gunyah"))?;
    let edk2 = src.join("edk2");
    if !edk2.join("edksetup.sh").is_file() {
        job::step("edk2-gunyah submodules");
        git(&src, &["submodule", "update", "--init", "--recursive", "--depth", "1"])?;
    }
    match git_head(&edk2) {
        Some(head) if head == EDK2_SUBMODULE => {}
        head => return Err(format!("edk2-gunyah's edk2 is at {head:?}, the pin is {EDK2_SUBMODULE}")),
    }
    job::step("edk2 patches");
    git(&edk2, &["checkout", "--", "."])?;
    checked(Command::new("bash").arg("scripts/patch.sh").current_dir(&src), "edk2-gunyah scripts/patch.sh")?;
    for file in patch_files(&ctx.root, &["edk2"])? {
        apply_once(&edk2, &file)?;
    }
    job::step("edk2 GunyahKernel (RELEASE)");
    let workspace = src.join("build");
    crate::build_ikernel::logged(
        Command::new("bash")
            .arg("-ec")
            .arg(EDK2_BUILD)
            .current_dir(&src)
            .env("EDK2_DIR", &edk2)
            .env("EDK2_TARGET", "RELEASE")
            .env("EDK_TOOLS_PATH", edk2.join("BaseTools"))
            .env("PACKAGES_PATH", format!("{}:{}", edk2.display(), src.display()))
            .env("WORKSPACE", &workspace)
            .env("GCC_AARCH64_PREFIX", "aarch64-linux-gnu-")
            .env("JOBS", ctx.jobs.to_string()),
        &ctx.log("edk2"),
        "edk2 build",
        |_| {},
    )?;
    let fv = workspace.join("Build/GunyahKernel-AARCH64/RELEASE_GCC/FV");
    copy(&fv.join("GUNYAH_EFI.fd"), &ctx.host().join("edk2-gunyah.fd"))?;
    println!("edk2: {}", ctx.host().join("edk2-gunyah.fd").display());
    Ok(())
}

fn clang_dir() -> Result<String> {
    let out = Command::new("sh").args(["-c", "command -v clang"]).output().map_err(|e| format!("sh: {e}"))?;
    let path = PathBuf::from(String::from_utf8_lossy(&out.stdout).trim());
    let dir = path.parent().filter(|_| out.status.success()).ok_or("no clang on PATH (the loaders use CLANGPDB)")?;
    Ok(format!("{}/", dir.display()))
}

/// UniXNU.efi and DarwinBoot.efi, in out/gunyah/efi.
pub(crate) fn loaders(ctx: &Ctx) -> Result<()> {
    // The kernel's pin of UniXNU (kernel/pins.sh): the same commit as Cris's UNIXNU_COMMIT.
    let unixnu = ctx.external("Droid-VM-UniXNU")?;
    need(&unixnu.join("package/build.sh"), "kernel/fetch.sh")?;
    let mu = ctx.out.join("src/Mu_Basecore");
    fetch(&pin("Mu_Basecore"), &mu, &ctx.log("fetch-Mu_Basecore"))?;
    if !mu.join("MdePkg/Library/BaseFdtLib/libfdt/libfdt/fdt.c").is_file()
        || !mu.join("MdePkg/Library/MipiSysTLib/mipisyst/library/include").is_dir()
    {
        job::step("Mu_Basecore submodules");
        git(
            &mu,
            &[
                "submodule",
                "update",
                "--init",
                "--depth",
                "1",
                "MdePkg/Library/BaseFdtLib/libfdt",
                "MdePkg/Library/MipiSysTLib/mipisyst",
                "BaseTools/Source/C/BrotliCompress/brotli",
            ],
        )?;
    }
    let darwinboot = ctx.source("DarwinBoot", &["darwinboot"])?;
    let build = ctx.work("efi");
    fs::create_dir_all(&build).map_err(|e| format!("{}: {e}", build.display()))?;

    job::step("UniXNU.efi");
    crate::build_ikernel::logged(
        Command::new("bash")
            .arg(unixnu.join("package/build.sh"))
            .args(["-b", "RELEASE", "-t", "CLANGPDB"])
            .env("UNIXNU_EDK2", &mu)
            .env("UNIXNU_BUILD_DIR", &build)
            .env("JOBS", ctx.jobs.to_string()),
        &ctx.log("unixnu"),
        "UniXNU package/build.sh",
        |_| {},
    )?;

    job::step("DarwinBoot.efi");
    let tools = mu.join("BaseTools");
    let path = format!(
        "{}:{}:{}",
        tools.join("BinWrappers/PosixLike").display(),
        tools.join("Source/C/bin").display(),
        std::env::var("PATH").unwrap_or_default()
    );
    crate::build_ikernel::logged(
        Command::new("build")
            .args(["-p", "DarwinBootPkg/DarwinBoot.dsc", "-a", "AARCH64", "-b", "RELEASE", "-t", "CLANGPDB", "-n"])
            .arg(ctx.jobs.to_string())
            .current_dir(&build)
            .env("WORKSPACE", &build)
            .env(
                "PACKAGES_PATH",
                format!("{}:{}:{}", darwinboot.display(), unixnu.join("package").display(), mu.display()),
            )
            .env("EDK_TOOLS_PATH", &tools)
            .env("CONF_PATH", build.join("Build/Conf"))
            .env("PYTHON_COMMAND", "python3")
            .env("CLANG_BIN", clang_dir()?)
            .env("PATH", path),
        &ctx.log("darwinboot"),
        "DarwinBoot build",
        |_| {},
    )?;
    let out = build.join("Build/Out/AARCH64-RELEASE");
    let darwin = find(&build.join("Build"), "DarwinBoot.efi", "RELEASE_CLANGPDB")
        .ok_or_else(|| format!("no DarwinBoot.efi under {}", build.display()))?;
    copy(&out.join("UniXNU.efi"), &ctx.efi().join("UniXNU.efi"))?;
    copy(&darwin, &ctx.efi().join("DarwinBoot.efi"))?;
    println!("loaders: {}", ctx.efi().display());
    Ok(())
}

/// The first FILE under DIR whose path holds PART (Cris's `find -path */DarwinBoot/RELEASE_*/AARCH64/...`).
fn find(dir: &Path, file: &str, part: &str) -> Option<PathBuf> {
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for entry in fs::read_dir(&d).ok()?.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if path.file_name().is_some_and(|n| n == file)
                && path.to_string_lossy().contains(part)
                && path.to_string_lossy().contains("/AARCH64/")
            {
                return Some(path);
            }
        }
    }
    None
}

/// The files of the boot disk: where each comes from and where it goes.
pub(crate) fn disk_files(ctx: &Ctx) -> Vec<(PathBuf, &'static str, bool)> {
    let efi = ctx.efi();
    vec![
        (efi.join("UniXNU.efi"), "::/EFI/BOOT/BOOTAA64.EFI", true),
        (ctx.root.join("kernel/native-vm/gunyah/efi/unixnu.toml"), "::/EFI/UniXNU/unixnu.toml", true),
        (efi.join("DarwinBoot.efi"), "::/EFI/UniXNU/Payloads/DarwinBoot.efi", true),
        (ctx.kernel_kc.clone(), "::/EFI/UniXNU/Payloads/kernel.kc", true),
        (efi.join("kernel.kc.adt"), "::/EFI/UniXNU/Payloads/kernel.kc.adt", true),
        (efi.join("kernel.kc.trustcache"), "::/EFI/UniXNU/Payloads/kernel.kc.trustcache", true),
        (ctx.verified_root().join("root-policies.bin"), "::/EFI/UniXNU/Payloads/kernel.kc.vroot", true),
        (ctx.addon.clone(), "::/EFI/UniXNU/Payloads/kernel.kc.gpuaddon", false),
    ]
}

/// droidvm-disk.img: 320 MiB FAT32 named UNIXNU (mtools, as Cris's script).
pub(crate) fn disk(ctx: &Ctx) -> Result<()> {
    let files = disk_files(ctx);
    for (path, _, required) in &files {
        if *required {
            need(path, "oneios-tool build gunyah loaders policies adt, and the native-VM kernel")?;
        }
    }
    job::step("droidvm-disk.img");
    let disk = ctx.disk();
    let temp = disk.with_extension("img.tmp");
    let _ = fs::remove_file(&temp);
    let result = (|| {
        let file = fs::File::create(&temp).map_err(|e| format!("{}: {e}", temp.display()))?;
        file.set_len(320 << 20).map_err(|e| format!("{}: {e}", temp.display()))?;
        drop(file);
        checked(Command::new("mkfs.vfat").args(["-F", "32", "-n", "UNIXNU"]).arg(&temp), "mkfs.vfat")?;
        checked(
            Command::new("mmd").arg("-i").arg(&temp).args([
                "::/EFI",
                "::/EFI/BOOT",
                "::/EFI/UniXNU",
                "::/EFI/UniXNU/Payloads",
            ]),
            "mmd",
        )?;
        for (path, target, _) in &files {
            if path.is_file() {
                checked(Command::new("mcopy").arg("-i").arg(&temp).arg(path).arg(target), "mcopy")?;
            }
        }
        fs::rename(&temp, &disk).map_err(|e| format!("{}: {e}", disk.display()))
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result?;
    println!("disk: {}", disk.display());
    Ok(())
}
