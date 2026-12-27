// SPDX-License-Identifier: MIT

//! Cross-compile OneInstaller's UI with xtool's Darwin SDK. The staged
//! release supplies the compiled storyboard, icons and signed helper.

use crate::build_guest::IosEnv;
use crate::build_ikernel::{copy_into_place, ios_allocator, logged, run_parallel, Ctx, Result};
use oneios_common::job;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

// Match TrollStoreLite/Makefile, including the deployment target for the SwiftUI views.
const TARGET: &str = "arm64e-apple-ios26.0";

/// Export only the UI sources at the superproject's gitlink. A different or
/// locally edited submodule checkout must not change the packaged executable.
fn export_ui(root: &Path, work: &Path) -> Result<()> {
    let pin = Command::new("git")
        .current_dir(root)
        .args(["rev-parse", "--verify", "HEAD:userland/OneInstaller"])
        .output()
        .map_err(|e| format!("read OneInstaller revision: {e}"))?;
    if !pin.status.success() {
        return Err(format!("read OneInstaller revision: {}", String::from_utf8_lossy(&pin.stderr)));
    }
    let pin = String::from_utf8_lossy(&pin.stdout);
    let pin = pin.trim();
    let source = root.join("userland/OneInstaller");
    let init = "git submodule update --init userland/OneInstaller";
    if !source.join(".git").exists() {
        return Err(format!("missing OneInstaller submodule, run {init}"));
    }
    let archive = Command::new("git")
        .current_dir(source)
        .args(["archive", "--format=tar", pin, "--", "TrollStore", "Shared", "TrollStoreLite/entitlements.plist"])
        .output()
        .map_err(|e| format!("archive OneInstaller {pin}: {e}"))?;
    if !archive.status.success() {
        return Err(format!("archive OneInstaller {pin} (run {init}): {}", String::from_utf8_lossy(&archive.stderr)));
    }
    tar::Archive::new(archive.stdout.as_slice()).unpack(work).map_err(|e| format!("unpack OneInstaller {pin}: {e}"))
}

fn sources(dir: &Path, extension: &str) -> Result<Vec<PathBuf>> {
    let fail = |e| format!("list {}: {e}", dir.display());
    let mut files = Vec::new();
    for entry in fs::read_dir(dir).map_err(fail)? {
        let path = entry.map_err(fail)?.path();
        if path.extension().is_some_and(|ext| ext == extension) {
            files.push(path);
        }
    }
    files.sort();
    Ok(files)
}

pub(crate) fn build(ctx: &Ctx, dest: &Path) -> Result<()> {
    let ios = IosEnv::load(&ctx.root).map_err(|e| e.to_string())?;
    let allocate = ios_allocator(&ctx.root)?;
    // Use the toolchain accompanying the selected SDK, including its Darwin
    // compiler-rt (Swift emits availability checks even at the iOS 26 minimum).
    let sdk = std::path::absolute(&ios.sdk).map_err(|e| format!("{}: {e}", ios.sdk.display()))?;
    let resources = sdk
        .ancestors()
        .map(|dir| dir.join("Toolchains/XcodeDefault.xctoolchain/usr/lib/swift"))
        .find(|dir| dir.join("iphoneos").is_dir())
        .ok_or_else(|| format!("missing xtool Swift resources for {}", ios.sdk.display()))?;
    if !ios.tbd.join("System/Library/PrivateFrameworks/Preferences.framework/Preferences.tbd").is_file() {
        return Err(format!(
            "OneInstaller needs iOS private framework stubs in {} (set IOS_TBD or run scripts/setup/ios-toolchain.sh --tbd)",
            ios.tbd.display()
        ));
    }
    let cache = ctx.cache.join("guest/oneinstaller");
    let logs = ctx.cache.join("logs/oneinstaller");
    let work = cache.join(format!("build-{}", std::process::id()));
    fs::create_dir_all(&cache).and_then(|_| fs::create_dir(&work)).map_err(|e| format!("{}: {e}", work.display()))?;
    let _cleanup = job::temp(work.clone());
    export_ui(&ctx.root, &work)?;
    let ui = work.join("TrollStore");
    let shared = work.join("Shared");
    let compat = ctx.root.join("userland/oneinstaller-compat");
    let swift_obj = work.join("swift.o");
    let mut objc = sources(&ui, "m")?;
    objc.extend(sources(&shared, "m")?);

    job::step("compile OneInstaller SwiftUI with xtool");
    let mut swift = Command::new("swiftc");
    swift
        // Keep swiftc's module sidecars out of the caller's working directory.
        .current_dir(&work)
        .arg("-sdk")
        .arg(&sdk)
        .arg("-resource-dir")
        .arg(&resources)
        .args(["-target", TARGET, "-module-name", "TrollStoreLite", "-Xfrontend", "-enable-cross-import-overlays"])
        .arg("-module-cache-path")
        .arg(cache.join("swift-modules"))
        .args(["-Xcc", "-DTROLLSTORE_LITE", "-I"])
        .arg(&shared)
        .arg("-I")
        .arg(&compat)
        .arg("-import-objc-header")
        .arg(ui.join("TrollStoreLite-Bridging-Header.h"))
        .arg("-emit-objc-header-path")
        .arg(work.join("TrollStoreLite-Swift.h"))
        .args(["-whole-module-optimization", "-O", "-c"])
        .args(sources(&ui, "swift")?)
        .arg("-o")
        .arg(&swift_obj);
    logged(&mut swift, &logs.join("swift.log"), "OneInstaller swiftc", |_| {})?;

    let clang = || {
        let mut cmd = Command::new(ios.dir.join("ios-clang"));
        ios.apply(&mut cmd).env("IOS_TARGET", TARGET).env("IOS_MIN", "26.0");
        cmd
    };
    job::step("compile OneInstaller Objective-C");
    let progress = job::Progress::new("OneInstaller Objective-C", "objects", objc.len() as u64);
    run_parallel(&objc, ctx.jobs, |src| {
        let mut cmd = clang();
        cmd.args([
            "-Os",
            "-fobjc-arc",
            "-fmodules",
            "-fno-objc-msgsend-selector-stubs",
            "-Wno-deprecated-declarations",
            "-DTROLLSTORE_LITE",
        ])
        .arg(format!("-fmodules-cache-path={}", cache.join("clang-modules").display()))
        .arg("-I")
        .arg(&shared)
        .arg("-I")
        .arg(&compat)
        .arg("-I")
        .arg(&work)
        .arg("-c")
        .arg(src)
        .arg("-o")
        .arg(src.with_extension("o"));
        let name = src.file_name().unwrap().to_string_lossy();
        logged(&mut cmd, &logs.join(format!("{name}.log")), &format!("OneInstaller {name}"), |_| {})?;
        progress.add(1);
        Ok(())
    })?;
    progress.finish();

    job::step("link and sign OneInstaller");
    let binary = work.join("TrollStoreLite/TrollStoreLite");
    let mut link = clang();
    link.arg(&swift_obj)
        .args(objc.iter().map(|src| src.with_extension("o")))
        .arg(resources.join("clang/lib/darwin/libclang_rt.ios.a"))
        .args([
            "-F/System/Library/PrivateFrameworks",
            "-F/System/Library/SubFrameworks",
            "-L/usr/lib/swift",
            "-larchive",
            "-lswiftUIKit",
        ]);
    for framework in [
        "UIKit",
        "CoreGraphics",
        "CoreServices",
        "CoreTelephony",
        "Preferences",
        "MobileIcons",
        "MobileContainerManager",
    ] {
        link.arg("-framework").arg(framework);
    }
    link.arg("-o").arg(&binary);
    logged(&mut link, &logs.join("link.log"), "OneInstaller link", |_| {})?;
    let entitlements = fs::read(work.join("TrollStoreLite/entitlements.plist"))
        .map_err(|e| format!("OneInstaller entitlements: {e}"))?;
    let path = binary.to_str().ok_or_else(|| format!("non-UTF-8 path: {}", binary.display()))?;
    let signed = oneios_ios::sign::sign(path, "com.opa334.TrollStoreLite", Some(&entitlements), &allocate)
        .map_err(|e| format!("sign OneInstaller: {e}"))?;
    copy_into_place(&binary, &dest.join("TrollStoreLite"), 0o755)?;
    println!("build ikernel: OneInstaller UI (xtool SDK {}, {}): {}", ios.sdk_version, signed.arch, signed.cdhash);
    Ok(())
}
