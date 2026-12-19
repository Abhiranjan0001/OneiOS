//! Build and verify the source-only native kernel and its assembly inputs.

use super::{adt, policies, sha256_file, Ctx, Result, IOS_BUILD};
use oneios_common::job;
use serde_json::{json, Map, Value};
use std::fs;
use std::path::Path;
use std::process::Command;

const REQUIRED: &[&str] = &[
    "xnu.macho",
    "xnu.macho.build.json",
    "base.adt",
    "kb/profile.toml",
    "kb/pairs.json",
    "kb/reviewed.json",
    "kb/stubs.json",
    "kb/match/fixtures/fileset-24A446-symbols.json",
];

fn json_file(path: &Path) -> Result<Value> {
    let bytes = fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    serde_json::from_slice(&bytes).map_err(|e| format!("{}: {e}", path.display()))
}

fn permitted(name: &str) -> bool {
    REQUIRED.contains(&name)
        || matches!(name, "kb/lead.json" | "kb/user.json")
        || name
            .strip_prefix("kb/match/fixtures/fileset-")
            .and_then(|n| n.strip_suffix("-symbols.json"))
            .is_some_and(|id| !id.is_empty() && id.bytes().all(|c| c.is_ascii_alphanumeric()))
}

fn record(dir: &Path) -> Result<()> {
    let doc = json_file(&dir.join("xnu.macho.build.json"))?;
    if doc["profile"] != format!("ios-27.0.1-{IOS_BUILD}")
        || doc["defconfig"] != "oneios_defconfig"
        || doc["config"]["XNU_HOSTED"] == "y"
        || doc["releasable"] != true
        || doc["prelinked"] != false
        || doc["kernelcache_kexts_added"] != false
        || !doc["apple_binary_inputs"].as_array().is_some_and(Vec::is_empty)
        || !doc["restricted_sources"].as_array().is_some_and(Vec::is_empty)
        || doc["sha256"].as_str() != Some(sha256_file(&dir.join("xnu.macho"))?.as_str())
    {
        return Err("Gunyah seed kernel must be a recorded, distributable native 24A446 XNU build".into());
    }
    let kernel = fs::read(dir.join("xnu.macho")).map_err(|e| format!("Gunyah seed kernel: {e}"))?;
    if !kernel.starts_with(&[0xcf, 0xfa, 0xed, 0xfe, 0x0c, 0, 0, 1]) {
        return Err("Gunyah seed kernel is not an ARM64 Mach-O".into());
    }
    policies::bind_kernel(&kernel, &policies::template_anchor())?;
    Ok(())
}

/// Release packager and phone use the same allowlist and verification.
pub(crate) fn verify(dir: &Path) -> Result<Vec<String>> {
    let manifest = json_file(&dir.join("manifest.json"))?;
    if manifest["format"] != 1 || manifest["build"] != IOS_BUILD {
        return Err("unsupported Gunyah kernel seed manifest".into());
    }
    let files = manifest["files"].as_object().ok_or("Gunyah seed manifest has no files")?;
    for name in REQUIRED {
        if !files.contains_key(*name) {
            return Err(format!("Gunyah seed manifest lacks {name}"));
        }
    }
    for (name, digest) in files {
        if !permitted(name) {
            return Err(format!("Gunyah seed cannot carry {name}"));
        }
        let path = dir.join(name);
        let meta = path.symlink_metadata().map_err(|e| format!("{}: {e}", path.display()))?;
        if !meta.is_file() || meta.len() == 0 || digest.as_str() != Some(sha256_file(&path)?.as_str()) {
            return Err(format!("invalid Gunyah seed file {}", path.display()));
        }
    }
    record(dir)?;
    Ok(files.keys().cloned().chain(["manifest.json".into()]).collect())
}

pub(super) fn build(ctx: &Ctx) -> Result<()> {
    if ctx.build != IOS_BUILD {
        return Err(format!("the Gunyah kernel seed is pinned to {IOS_BUILD}"));
    }
    job::step("Gunyah native kernel seed");
    let work = ctx.work("kernel-seed");
    fs::create_dir_all(&work).map_err(|e| format!("{}: {e}", work.display()))?;
    let anchor = work.join("RootAnchor.c");
    fs::write(&anchor, policies::anchor_c(&policies::template_anchor())).map_err(|e| e.to_string())?;
    let target = work.join("native");
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    crate::build_ikernel::logged(
        Command::new("bash")
            .arg(ctx.root.join("kernel/build-native-vm.sh"))
            .current_dir(&ctx.root)
            .env("KERNEL_OUT", &target)
            .env("KERNEL_DEFCONFIG", "oneios_defconfig")
            .env("ONEIOS_TOOL", exe)
            .env("GUNYAH_OVERLAY", "1")
            .env("ONEIOS_GUNYAH_SEED", "1")
            .env("ONEIOS_GUNYAH_ANCHOR", &anchor)
            .env("JOBS", ctx.jobs.to_string()),
        &ctx.log("kernel-seed"),
        "native Gunyah kernel seed",
        |_| {},
    )?;

    let output = ctx.out.join("kernel-seed");
    let temp = job::temp(work.join(format!("seed.{}.partial", std::process::id())));
    fs::create_dir(temp.path()).map_err(|e| format!("{}: {e}", temp.path().display()))?;
    let mut names = vec!["xnu.macho".to_owned(), "xnu.macho.build.json".into(), "base.adt".into()];
    for name in &names[..2] {
        fs::copy(target.join("current").join(name), temp.path().join(name)).map_err(|e| format!("{name}: {e}"))?;
    }
    adt::template(ctx, &temp.path().join("base.adt"))?;
    for (name, source) in oneios_phone::kb::sources(&ctx.root, IOS_BUILD).map_err(|e| format!("{e:#}"))? {
        let name = format!("kb/{name}");
        if !permitted(&name) {
            continue;
        }
        let dest = temp.path().join(&name);
        // The native overlay substitutes its own pairing table for the hosted one.
        let source = if name == "kb/pairs.json" { target.join("src/kernel/prelink/pairs-24A446.json") } else { source };
        fs::create_dir_all(dest.parent().ok_or("seed path has no parent")?).map_err(|e| e.to_string())?;
        fs::copy(&source, &dest).map_err(|e| format!("{}: {e}", source.display()))?;
        names.push(name);
    }
    let mut files = Map::new();
    for name in names {
        files.insert(name.clone(), Value::String(sha256_file(&temp.path().join(&name))?));
    }
    let doc = json!({"format": 1, "build": IOS_BUILD, "files": files});
    fs::write(temp.path().join("manifest.json"), doc.to_string()).map_err(|e| e.to_string())?;
    verify(temp.path())?;
    if output.exists() {
        let previous = ctx.out.join(format!("kernel-seed.previous.{}", std::process::id()));
        fs::rename(&output, &previous).map_err(|e| format!("{}: {e}", output.display()))?;
        if let Err(e) = fs::rename(temp.path(), &output) {
            fs::rename(&previous, &output)
                .map_err(|restore| format!("publish seed: {e}; restore failed: {restore}"))?;
            return Err(format!("publish Gunyah seed: {e}"));
        }
    } else {
        fs::rename(temp.path(), &output).map_err(|e| format!("publish Gunyah seed: {e}"))?;
    }
    temp.keep();
    println!("Gunyah kernel seed: {}", output.display());
    Ok(())
}
