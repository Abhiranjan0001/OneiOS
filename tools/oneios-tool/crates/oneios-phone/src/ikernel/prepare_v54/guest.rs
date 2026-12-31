//! Apply the matching guest side of an installed runtime once, before takeover.
//! Keep signed files and launchd's DNS-SD ownership together. Only touch the
//! known V54 default root or a verified upgrade candidate.

use super::super::{
    airplay_clock_default, camera_lens_map, current_cellular_host, pin_bundle_in_icon_state,
    sync_native_cellular_for_host, CameraLenses, CellularHost, AIRPLAY_PREFS, AUTH_HELPERS, CAMERA_PREFS,
    ONEIOS_APP_BUNDLE_ID,
};
use super::{check_bundle, optional, regular, upgrade, TREE_24C69_SHA, TREE_24C69_SIZE, TREE_SHA};
use anyhow::{ensure, Context, Result};
use oneios_fwprep::{camera, launchd};
use oneios_package::pack;
use std::fs::{self, DirBuilder, Permissions};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::Command;

pub(super) const STAMP: &str = "System/Library/Caches/idroid/oneios-guest.sha256";
pub(super) const TREE: &str = "System/Library/Caches/idroid/DeviceTree";
const LAUNCHD: &str = "System/Library/xpc/launchd.plist";
const UICACHE: &str = "/var/jb/usr/bin/uicache";
const UICACHE_JOB: &str = "/System/Library/LaunchDaemons/com.oneios.uicache.plist";
const PWDB_JOB: &str = "/System/Library/LaunchDaemons/com.oneios.pwdb.plist";
const PWDB_SCRIPT: &str = include_str!("pwdb.sh");
const STOCK: &str = "System/Library/xpc/launchd.plist.orig";
const DISABLED: &str = "private/var/db/com.apple.xpc.launchd/disabled.plist";
const CAM: &str = "System/Library/PrivateFrameworks/CMCapture.framework/V54/AVCaptureSession.plist";
const CAM_ORIG: &str =
    "System/Library/PrivateFrameworks/CMCapture.framework/V54/AVCaptureSession.plist.idroid-original";
const REGISTRY: &str = "System/Library/Caches/idroid/registry.bin";
const SMS_RECORD_STORE: &str = oneios_fwprep::data::NATIVE_CELLULAR_MIGRATION_PREFS;
const ICON_STATES: [&str; 2] = [
    "private/var/mobile/Library/SpringBoard/IconState.plist",
    "private/var/mobile/Library/SpringBoard/DesiredIconState.plist",
];

pub(super) fn v54(stage: &Path, root: &Path) -> Result<bool> {
    let dt = root.join(TREE);
    if optional(&dt)?.is_none() {
        return Ok(false);
    }
    let size = regular(&dt)?;
    if size > 4 * 1024 * 1024 {
        return Ok(false);
    }
    let hash = oneios_common::sha256_file(&dt)?.1;
    if size == 68_474 && hash == TREE_SHA && oneios_fwprep::install::root_build(root).is_ok_and(|b| b == "24B156") {
        return Ok(true);
    }
    if size == TREE_24C69_SIZE
        && hash == TREE_24C69_SHA
        && oneios_fwprep::install::root_build(root).is_ok_and(|b| b == "24C69")
    {
        return Ok(true);
    }
    upgrade::matches_tree(stage, root, size, &hash)
}

const NATIVEMETAL_PUBLISH: &str = "System/Library/Extensions/NativeAdrenoMetal.publish";
const LEGACY_CELL_DATA: &str = "usr/libexec/ikernel-cell-data";

pub(super) struct Payload {
    files: Vec<(PathBuf, String, u32)>,
    stamp: String,
    manifest_hash: String,
    camera_zoom: bool,
    cellular_host: CellularHost,
    pub(super) native_cellular: bool,
    jailbreak: bool,
    nativemetal: bool,
    synthesized_sums: bool,
}

fn uicache_enabled(root: &Path, jailbreak: bool) -> Result<bool> {
    let tool = root.join(format!("private{UICACHE}"));
    Ok(jailbreak
        && optional(&tool)?
            .is_some_and(|m| m.is_file() && m.mode() & 0o111 != 0 && tool.canonicalize().is_ok_and(|p| p == tool)))
}

// Setup can change the launchd job without changing the runtime manifest.
fn stamp_jailbreak(stamp: &mut String, root: &Path, config: &str) -> Result<bool> {
    let marker = root.join("private/var/jb/.oneios_jb_enabled");
    let jailbreak = super::super::session_flag(config, "ikernel-jailbreak", marker.is_file())?;
    if jailbreak {
        stamp.push_str(":pwdb");
    }
    if uicache_enabled(root, jailbreak)? {
        stamp.push_str(":uicache");
    }
    Ok(jailbreak)
}

fn configure_bootstrap_jobs(cache: &Path, enabled: bool, uicache_enabled: bool) -> Result<()> {
    use oneios_fwprep::plistx::{b, dict, marshal_binary, s, strs, unmarshal};
    let mut doc = unmarshal(&fs::read(cache)?).map_err(|e| anyhow::anyhow!("reading launchd.plist: {e}"))?;
    let jobs = doc
        .as_dictionary_mut()
        .and_then(|d| d.get_mut("LaunchDaemons"))
        .and_then(|v| v.as_dictionary_mut())
        .context("missing LaunchDaemons")?;
    let uicache = dict([
        ("Label", s("com.oneios.uicache")),
        ("ProgramArguments", strs(&[UICACHE, "-a"])),
        ("UserName", s("mobile")),
        ("RunAtLoad", b(true)),
        ("ProcessType", s("Background")),
        ("StandardErrorPath", s("/private/var/tmp/oneios-uicache.log")),
        ("StandardOutPath", s("/private/var/tmp/oneios-uicache.log")),
    ]);
    let pwdb = dict([
        ("Label", s("com.oneios.pwdb")),
        ("ProgramArguments", strs(&["/var/jb/bin/sh", "-c", PWDB_SCRIPT])),
        ("UserName", s("root")),
        ("RunAtLoad", b(true)),
    ]);
    for (path, label, job) in [(UICACHE_JOB, "com.oneios.uicache", uicache), (PWDB_JOB, "com.oneios.pwdb", pwdb)] {
        let owned = jobs
            .get(path)
            .is_some_and(|v| v.as_dictionary().and_then(|d| d.get("Label")).and_then(|v| v.as_string()) == Some(label));
        if enabled && (path != UICACHE_JOB || uicache_enabled) {
            ensure!(!jobs.contains_key(path) || owned, "conflicting {label} launchd job");
            jobs.insert(path.into(), job);
        } else if owned {
            jobs.remove(path);
        }
    }
    fs::write(cache, marshal_binary(&doc).map_err(|e| anyhow::anyhow!("writing launchd.plist: {e}"))?)?;
    Ok(())
}

/// The launchd cache key prefix of the jobs mirrored from `/var/jb/Library/LaunchDaemons`: launchd loads only cache
/// keys under /System/Library/LaunchDaemons (a key under /var/jb is ignored; the Tab S9, 2026-12-25), and checks no
/// file behind the key.
const JB_DAEMONS: &str = "/System/Library/LaunchDaemons/oneios-jb.";
/// The prefix an earlier build used, which launchd ignored; such keys are removed.
const JB_DAEMONS_OLD: &str = "/var/jb/Library/LaunchDaemons/";

/// Packages' launchd jobs (`/var/jb/Library/LaunchDaemons/*.plist`, what a jailbreak's launchd hook loads on other
/// ports) mirrored into the launchd cache, which launchd reads at boot: each job whose program is under `/var/jb`
/// and whose label no system job uses goes in under `JB_DAEMONS` + its file name; jobs of removed packages, or all of
/// them when `enabled` is false, come out. Returns the labels loaded.
fn configure_jb_daemons(cache: &Path, root: &Path, enabled: bool) -> Result<Vec<String>> {
    use oneios_fwprep::plistx::{marshal_binary, unmarshal};
    let mut doc = unmarshal(&fs::read(cache)?).map_err(|e| anyhow::anyhow!("reading launchd.plist: {e}"))?;
    let jobs = doc
        .as_dictionary_mut()
        .and_then(|d| d.get_mut("LaunchDaemons"))
        .and_then(|v| v.as_dictionary_mut())
        .context("missing LaunchDaemons")?;
    let before = jobs.clone();
    let ours: Vec<String> =
        jobs.keys().filter(|k| k.starts_with(JB_DAEMONS) || k.starts_with(JB_DAEMONS_OLD)).cloned().collect();
    for key in &ours {
        jobs.remove(key);
    }
    let label_of = |v: &plist::Value| {
        v.as_dictionary().and_then(|d| d.get("Label")).and_then(|v| v.as_string()).map(str::to_owned)
    };
    let mut loaded = Vec::new();
    let dir = root.join("private/var/jb/Library/LaunchDaemons");
    if enabled && optional(&dir)?.is_some_and(|m| m.is_dir()) {
        let mut names: Vec<String> = fs::read_dir(&dir)?
            .filter_map(|e| e.ok())
            .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|n| n.ends_with(".plist") && !n.starts_with('.'))
            .collect();
        names.sort();
        let taken: Vec<String> = jobs.values().filter_map(label_of).collect();
        for name in names {
            let job = match fs::read(dir.join(&name))
                .map_err(|e| e.to_string())
                .and_then(|b| unmarshal(&b).map_err(|e| e.to_string()))
            {
                Ok(job) => job,
                Err(e) => {
                    println!("iKernel jailbreak jobs: skipping {name}: {e}");
                    continue;
                }
            };
            let Some(label) = label_of(&job) else {
                println!("iKernel jailbreak jobs: skipping {name}: no Label");
                continue;
            };
            let d = job.as_dictionary().expect("label_of read a dictionary");
            let program = d.get("Program").and_then(|v| v.as_string()).or_else(|| {
                d.get("ProgramArguments").and_then(|v| v.as_array()).and_then(|a| a.first()).and_then(|v| v.as_string())
            });
            if !program.is_some_and(|p| p.starts_with("/var/jb/") && !p.contains("/../")) {
                println!("iKernel jailbreak jobs: skipping {name}: its program is not under /var/jb");
                continue;
            }
            if taken.contains(&label) || loaded.contains(&label) {
                println!("iKernel jailbreak jobs: skipping {name}: label {label} is taken");
                continue;
            }
            jobs.insert(format!("{JB_DAEMONS}{name}"), job);
            loaded.push(label);
        }
    }
    if *jobs != before {
        fs::write(cache, marshal_binary(&doc).map_err(|e| anyhow::anyhow!("writing launchd.plist: {e}"))?)?;
    }
    Ok(loaded)
}

/// com.oneios.uicache on a root the V54 guest kit does not cover (the Galaxy Tab S9's iPadOS root): adds or removes
/// the job in the root's launchd cache as the session switch and the installed helper say. Returns whether the cache
/// needed a change; with `write` false nothing is written.
pub(super) fn tablet_jailbreak_jobs(stage: &Path, root: &Path, config: &str, write: bool) -> Result<bool> {
    let marker = stage.join("ikernel-root/private/var/jb/.oneios_jb_enabled");
    let jailbreak = super::super::session_flag(config, "ikernel-jailbreak", marker.is_file())?;
    let helper = root.join(format!("private{UICACHE}"));
    let uicache = jailbreak
        && optional(&helper)?
            .is_some_and(|m| m.is_file() && m.mode() & 0o111 != 0 && helper.canonicalize().is_ok_and(|p| p == helper));
    let cache = root.join(LAUNCHD);
    if !jailbreak && optional(&cache)?.is_none() {
        // No launchd cache holds no job to remove.
        return Ok(false);
    }
    regular(&cache)?;
    let before = fs::read(&cache)?;
    let tmp = root.join("System/Library/xpc/.launchd.plist.oneios-jb");
    fs::write(&tmp, &before)?;
    let result = configure_bootstrap_jobs(&tmp, jailbreak, uicache).and_then(|()| configure_jb_daemons(&tmp, root, jailbreak));
    let (changed, daemons) = match result {
        Ok(daemons) => (fs::read(&tmp)? != before, daemons),
        Err(e) => {
            let _ = fs::remove_file(&tmp);
            return Err(e);
        }
    };
    if changed && write {
        fs::set_permissions(&tmp, Permissions::from_mode(0o644))?;
        fs::rename(&tmp, &cache)?;
        println!("iKernel jailbreak jobs: com.oneios.uicache {uicache}, packages' daemons [{}]", daemons.join(", "));
    } else {
        fs::remove_file(&tmp)?;
    }
    Ok(changed)
}

/// Locate the mandatory verified UniXNU/NativeMetal bundle in the staged runtime matching `os_build`
/// (rejecting missing bundles or legacy `metal2vulkan` bundles so Reims and NativeMetal are both
/// always staged and never conflated).
fn require_nativemetal_bundle(runtime: &Path, os_build: &str) -> Result<PathBuf> {
    let guest_root = runtime.join("lib/guest");
    let candidates = [
        (
            guest_root.join(os_build).join("NativeAdrenoMetal.bundle"),
            guest_root.join(os_build).join("NativeAdrenoMetal.build.json"),
        ),
        (guest_root.join("NativeAdrenoMetal.bundle"), guest_root.join("NativeAdrenoMetal.build.json")),
    ];
    for (bundle, record) in candidates {
        if optional(&bundle)?.is_none() || optional(&record)?.is_none() {
            continue;
        }
        let target_path = bundle.join("oneios-target");
        let bin_path = bundle.join("NativeAdrenoMetal");
        let plist_path = bundle.join("Info.plist");
        if optional(&target_path)?.is_none() || optional(&bin_path)?.is_none() || optional(&plist_path)?.is_none() {
            continue;
        }
        regular(&record)?;
        regular(&target_path)?;
        regular(&bin_path)?;
        regular(&plist_path)?;
        let target = fs::read_to_string(&target_path)?;
        let target_build = target.trim().split_once(' ').map(|(_, b)| b).unwrap_or("");
        if target_build != os_build {
            continue;
        }
        let rec_bytes = fs::read(&record)?;
        let Ok(json) = serde_json::from_slice::<serde_json::Value>(&rec_bytes) else {
            continue;
        };
        let sources = json.get("sources").and_then(|s| s.as_object());
        let is_unixnu =
            sources.is_some_and(|m| m.contains_key("UniXNU-NativeMetal") && !m.contains_key("metal2vulkan"));
        if is_unixnu {
            return Ok(bundle);
        }
    }
    anyhow::bail!(
        "UniXNU/NativeMetal bundle for {os_build} is missing or invalid in runtime. Update the OneiOS runtime"
    )
}

/// Compute the `runtime.sha256` manifest text (`<sha256>  <rel>\n`, sorted) for every regular
/// file inside `runtime_dir`. Refuses symlinks at `runtime_dir` or anywhere within it.
pub fn compute_runtime_sha256(runtime_dir: &Path) -> Result<String> {
    let meta = runtime_dir.symlink_metadata().with_context(|| runtime_dir.display().to_string())?;
    ensure!(meta.is_dir(), "expected a runtime directory at {}", runtime_dir.display());
    let canonical = runtime_dir.canonicalize().with_context(|| runtime_dir.display().to_string())?;
    fn walk(top: &Path, rel: &str, out: &mut Vec<String>) -> Result<()> {
        let here = if rel.is_empty() { top.to_path_buf() } else { top.join(rel) };
        for entry in fs::read_dir(&here).with_context(|| here.display().to_string())? {
            let entry = entry?;
            let name = entry
                .file_name()
                .into_string()
                .map_err(|n| anyhow::anyhow!("{}: non-UTF-8 runtime entry {n:?}", here.display()))?;
            let path = if rel.is_empty() { name } else { format!("{rel}/{name}") };
            let kind = entry.file_type()?;
            ensure!(!kind.is_symlink(), "refusing symlink in staged runtime: {path}");
            if kind.is_dir() {
                walk(top, &path, out)?;
            } else if kind.is_file() {
                out.push(path);
            }
        }
        Ok(())
    }
    let mut rels = Vec::new();
    walk(&canonical, "", &mut rels)?;
    rels.sort();
    ensure!(!rels.is_empty(), "staged runtime directory {} is empty", runtime_dir.display());
    let mut sums = String::new();
    for rel in rels {
        let hash = oneios_common::sha256_file(canonical.join(&rel))?.1;
        sums.push_str(&format!("{hash}  {rel}\n"));
    }
    Ok(sums)
}

/// Compute and atomically write `runtime.sha256` (mode 0600) for `runtime_dir` to `sha_path`.
/// Used by `phone ikernel stage`, `phone gsi stage`, and Treble runtime staging so `prepare-v54`
/// always has a verified manifest beside `runtime/`. Returns the written manifest text.
pub fn write_runtime_sha256(runtime_dir: &Path, sha_path: &Path) -> Result<String> {
    let sums = compute_runtime_sha256(runtime_dir)?;
    let parent = sha_path.parent().context("runtime.sha256 path has no parent")?;
    ensure!(parent.symlink_metadata()?.is_dir(), "expected a directory at {}", parent.display());
    if let Some(m) = optional(sha_path)? {
        ensure!(m.is_file(), "refusing non-regular file at {}", sha_path.display());
    }
    oneios_fwprep::util::write_file_atomic(sha_path, sums.as_bytes()).map_err(|e| anyhow::anyhow!("{e}"))?;
    fs::set_permissions(sha_path, Permissions::from_mode(0o600))?;
    Ok(sums)
}

fn native_cellular_stamp(mut stamp: String, enabled: bool) -> String {
    if enabled {
        stamp.push_str(":native-cell");
    }
    stamp
}

fn verify_runtime_file(sums: &str, file: &str, path: &Path) -> Result<()> {
    let hash = oneios_common::sha256_file(path)?.1;
    let mut entries = sums.lines().filter_map(|line| {
        let mut fields = line.split_ascii_whitespace();
        let digest = fields.next()?;
        (fields.next() == Some(file) && fields.next().is_none()).then_some(digest)
    });
    ensure!(entries.next() == Some(hash.as_str()) && entries.next().is_none(), "unverified runtime file {file}");
    Ok(())
}

// Updating an Android helper, runtime.json or a boot add-on does not change
// the installed System tree. Keep the installer itself in the key because it
// generates launchd, registry and preference updates, and camctl supplies the
// lens inventory. The full manifest still guards changes during preparation.
fn guest_stamp(
    runtime: &Path,
    files: &[(PathBuf, String, u32)],
    sums: &str,
    model: &str,
    build: &str,
) -> Result<String> {
    let mut inputs = std::collections::BTreeSet::new();
    for (source, _, _) in files {
        inputs.insert(source.strip_prefix(runtime)?.to_str().context("guest file name")?);
    }
    let mut entries = Vec::new();
    for line in sums.lines() {
        let mut fields = line.split_ascii_whitespace();
        let (Some(hash), Some(path), None) = (fields.next(), fields.next(), fields.next()) else {
            // Keep the conservative whole-manifest behavior for nonstandard manifests.
            return Ok(oneios_common::sha256_hex(sums.as_bytes()));
        };
        if inputs.contains(path) || matches!(path, "bin/oneios-tool" | "bin/camctl") {
            entries.push((path, hash));
        }
    }
    entries.sort_unstable();
    let mut key = format!("v54\n{model}\n{build}\n");
    for (path, hash) in entries {
        key.push_str(&format!("{hash}  {path}\n"));
    }
    Ok(oneios_common::sha256_hex(key.as_bytes()))
}

impl Payload {
    pub(super) fn load(stage: &Path, config: &str, model: &str, os_build: &str) -> Result<Self> {
        Self::load_for_host(stage, config, model, os_build, current_cellular_host())
    }

    fn load_for_host(
        stage: &Path,
        config: &str,
        model: &str,
        os_build: &str,
        cellular_host: CellularHost,
    ) -> Result<Self> {
        let runtime = stage.join("runtime");
        let bundle = check_bundle(stage)?;
        let camera_zoom = model.starts_with("SM-S948") && os_build == "24B156";
        let native_cellular = sync_native_cellular_for_host(config, cellular_host)?;
        let mut files = Vec::new();
        let mut camera_zoom_found = false;
        for (rel, mode) in pack::ikernel_guest_files_in(&runtime.join(pack::IKERNEL_GUEST)) {
            if rel == pack::IKERNEL_CAMERA_ZOOM {
                if !camera_zoom {
                    continue;
                }
                camera_zoom_found = true;
            }
            let dest = pack::ikernel_guest_destination(rel);
            files.push((runtime.join(pack::IKERNEL_GUEST).join(rel), dest.to_owned(), mode));
        }
        ensure!(
            !camera_zoom || camera_zoom_found,
            "SM-S948/24B156 camera zoom shim missing. Update the OneiOS runtime"
        );
        for name in ["Info.plist", "reims-graphics", "wire-version-3"] {
            let mode = if name == "reims-graphics" { 0o755 } else { 0o644 };
            files.push((bundle.join(name), format!("System/Library/Extensions/reims-graphics.bundle/{name}"), mode));
        }
        let nm = require_nativemetal_bundle(&runtime, os_build)?;
        let nativemetal = true;
        files.push((
            nm.join("Info.plist"),
            "System/Library/Extensions/NativeAdrenoMetal.bundle/Info.plist".to_owned(),
            0o644,
        ));
        files.push((
            nm.join("NativeAdrenoMetal"),
            "System/Library/Extensions/NativeAdrenoMetal.bundle/NativeAdrenoMetal".to_owned(),
            0o755,
        ));
        let sums = stage.join("runtime.sha256");
        let (manifest, synthesized_sums) = if optional(&sums)?.is_some() {
            regular(&sums)?;
            (fs::read_to_string(sums)?, false)
        } else {
            // Treble / GSI staging may omit stage/runtime.sha256; compute a deterministic
            // manifest over the staged runtime directory without modifying the stage.
            let computed = compute_runtime_sha256(&runtime)?;
            (computed, true)
        };
        let manifest_hash = oneios_common::sha256_hex(manifest.as_bytes());
        let mut stamp = guest_stamp(&runtime, &files, &manifest, model, os_build)?;
        // Regenerate V54 profiles that still advertise the iPhone recording array on the PCM bridge.
        stamp.push_str(if std::env::var("ONEIOS_IKERNEL_MIC").as_deref() == Ok("0") { ":cam3-muted" } else { ":cam3" });
        if nativemetal {
            stamp.push_str(":nm");
        }
        stamp = native_cellular_stamp(stamp, native_cellular);
        if !super::super::session_flag(config, "ikernel-home-grid", true)? {
            stamp.push_str(":stock-grid");
        }
        if cellular_host == CellularHost::S25Ultra {
            // Migrate old roots once and refresh when the effective setting changes.
            stamp.push_str(if native_cellular { ":s25-cell-on" } else { ":s25-cell-off" });
        }
        for (src, _, _) in &files {
            let size = regular(src).context("incomplete iKernel guest kit. Update the runtime")?;
            ensure!(size > 0 || src.ends_with("wire-version-3"), "empty guest file {}", src.display());
        }
        let jailbreak = stamp_jailbreak(&mut stamp, &stage.join("ikernel-root"), config)?;
        Ok(Self {
            files,
            stamp,
            manifest_hash,
            camera_zoom,
            cellular_host,
            native_cellular,
            jailbreak,
            nativemetal,
            synthesized_sums,
        })
    }

    pub(super) fn sync_cellular_overrides(&self, root: &Path) -> Result<()> {
        if self.cellular_host == CellularHost::S25Ultra {
            parent_dirs(root, DISABLED)?;
            launchd::sync_cellular_overrides(root, self.native_cellular)
                .map_err(|e| anyhow::anyhow!("native cellular overrides: {e}"))?;
        }
        Ok(())
    }

    fn runtime_sums(&self, stage: &Path) -> Result<String> {
        let path = stage.join("runtime.sha256");
        let sums = if optional(&path)?.is_some() {
            regular(&path)?;
            fs::read_to_string(path)?
        } else if self.synthesized_sums {
            compute_runtime_sha256(&stage.join("runtime"))?
        } else {
            regular(&path)?;
            unreachable!()
        };
        ensure!(
            self.manifest_hash == oneios_common::sha256_hex(sums.as_bytes()),
            "runtime changed during iOS preparation. Try again"
        );
        Ok(sums)
    }

    pub(super) fn native_cellular_enabled(&self) -> bool {
        self.native_cellular
    }

    fn has_companion(&self) -> bool {
        self.files.iter().any(|(_, rel, _)| Path::new(rel).starts_with(pack::IKERNEL_APP))
    }

    /// OneOS upgrades always need the bundled app, even from a guest that
    /// predates it. Check the package identities before fetching any firmware.
    pub(super) fn require_companion(&self, stage: &Path) -> Result<()> {
        ensure!(self.has_companion(), "OneiOS.app is missing. Update the OneiOS runtime before upgrading iOS");
        let sums = self.runtime_sums(stage)?;
        let guest = stage.join("runtime").join(pack::IKERNEL_GUEST);
        for (name, _) in pack::IKERNEL_APP_FILES {
            let src = guest.join(name);
            regular(&src).context("incomplete OneiOS.app. Update the OneiOS runtime")?;
            verify_runtime_file(&sums, &format!("{}/{name}", pack::IKERNEL_GUEST), &src)?;
        }
        pack::check_ikernel_guest(&guest).map_err(|e| match e {
            pack::Stop::Failed(s) | pack::Stop::Refused(s) => anyhow::anyhow!(s),
        })
    }

    // Legacy host-assisted upgrades may use an older kit only if there is
    // no installed companion that the new System volume would leave behind.
    pub(super) fn check_upgrade_kit(&self, stage: &Path, old: &Path) -> Result<()> {
        if self.has_companion() || optional(&old.join(pack::IKERNEL_APP))?.is_some() {
            self.require_companion(stage)?;
        }
        Ok(())
    }

    /// install() checked the signed bundle in the private update directory.
    /// Re-read the final System copy against that same manifest before publication.
    pub(super) fn verify_migrated_companion(&self, stage: &Path, old: &Path, root: &Path) -> Result<()> {
        self.verify_optional_dylib_copy(stage, root, pack::IKERNEL_PASSCODE)?;
        self.verify_optional_dylib_copy(stage, root, pack::IKERNEL_FACE_ID)?;
        self.verify_optional_dylib_copy(stage, root, pack::IKERNEL_FACE_UNLOCK)?;
        if !self.has_companion() {
            self.check_upgrade_kit(stage, old)?;
            return self.verify_optional_dylib_copy(stage, root, pack::IKERNEL_CAMERA_ZOOM);
        }
        let sums = self.runtime_sums(stage)?;
        let app = root.join(pack::IKERNEL_APP);
        upgrade::directory(&app)?;
        ensure!(fs::read_dir(&app)?.count() == pack::IKERNEL_APP_FILES.len(), "unexpected OneiOS.app members");
        for (name, mode) in pack::IKERNEL_APP_FILES {
            let target = root.join(pack::ikernel_guest_destination(name));
            regular(&target).context("incomplete migrated OneiOS.app")?;
            let meta = target.symlink_metadata()?;
            ensure!(meta.nlink() == 1 && meta.mode() & 0o7777 == mode, "unexpected migrated OneiOS.app metadata");
            verify_runtime_file(&sums, &format!("{}/{name}", pack::IKERNEL_GUEST), &target)
                .context("migrated OneiOS.app differs from the verified runtime")?;
        }
        self.verify_optional_dylib_copy(stage, root, pack::IKERNEL_CAMERA_ZOOM)
    }

    fn verify_optional_dylib_copy(&self, stage: &Path, root: &Path, path: &str) -> Result<()> {
        let target = root.join(path);
        let payload = self.files.iter().find(|(_, rel, _)| rel == path);
        let installed = optional(&target)?;
        ensure!(installed.is_some() == payload.is_some(), "migrated {path} presence differs from the payload");
        let (Some(installed), Some((source, _, mode))) = (installed, payload) else { return Ok(()) };
        ensure!(
            installed.is_file()
                && installed.len() == regular(source)?
                && installed.permissions().mode() & 0o777 == *mode,
            "migrated {path} metadata differs from the verified runtime"
        );
        let sums = self.runtime_sums(stage)?;
        let relative = source.strip_prefix(stage.join("runtime"))?.to_str().context("guest file name")?;
        verify_runtime_file(&sums, relative, &target)?;
        Ok(())
    }

    fn absent_auth_helpers(&self) -> impl Iterator<Item = &'static str> + '_ {
        AUTH_HELPERS.into_iter().filter(|path| !self.files.iter().any(|(_, rel, _)| rel == path))
    }

    pub(super) fn current(&self, root: &Path) -> Result<bool> {
        let stamp = root.join(STAMP);
        if optional(&stamp)?.is_none() {
            return Ok(false);
        }
        regular(&stamp)?;
        if fs::read_to_string(stamp)? != self.stamp {
            return Ok(false);
        }
        // A restored System tree can retain the stamp without the matching helpers.
        // Only check files supplied by this kit so older kits still work.
        for (src, rel, mode) in &self.files {
            if Path::new(rel).starts_with(pack::IKERNEL_APP)
                || rel == pack::IKERNEL_CAMERA_ZOOM
                || rel == pack::IKERNEL_VPN_AUTH
                || rel == pack::IKERNEL_BOOT_GUARD
                || rel == pack::IKERNEL_PASSCODE
                || rel == pack::IKERNEL_FACE_ID
                || rel == pack::IKERNEL_FACE_UNLOCK
                || rel == pack::IKERNEL_INSTALLER
                || rel == pack::IKERNEL_STATUS_BAR
                || rel == "System/Library/Extensions/NativeAdrenoMetal.bundle/NativeAdrenoMetal"
            {
                let Some(installed) = optional(&root.join(rel))? else { return Ok(false) };
                if !installed.is_file()
                    || installed.len() != regular(src)?
                    || installed.permissions().mode() & 0o777 != *mode
                    || oneios_common::sha256_file(root.join(rel))?.1 != oneios_common::sha256_file(src)?.1
                {
                    return Ok(false);
                }
            }
        }
        if self.nativemetal && optional(&root.join(NATIVEMETAL_PUBLISH))?.is_none() {
            return Ok(false);
        }
        if !self.camera_zoom && optional(&root.join(pack::IKERNEL_CAMERA_ZOOM))?.is_some() {
            return Ok(false);
        }
        for path in self.absent_auth_helpers() {
            if optional(&root.join(path))?.is_some() {
                return Ok(false);
            }
        }
        if optional(&root.join(LEGACY_CELL_DATA))?.is_some() {
            return Ok(false);
        }
        if self.cellular_host == CellularHost::S26Ultra
            && !oneios_fwprep::cache::v54_native_cellular_dual_sim_patch_is_current(root, self.native_cellular)?
        {
            return Ok(false);
        }
        Ok(true)
    }

    pub(super) fn install(&self, stage: &Path, root: &Path, config: &str) -> Result<()> {
        ensure!(v54(stage, root)?, "unexpected iKernel DeviceTree");
        if !self.camera_zoom {
            let stale = root.join(pack::IKERNEL_CAMERA_ZOOM);
            if optional(&stale)?.is_some() {
                fs::remove_file(&stale).context("removing unsupported Camera zoom shim")?;
            }
        }
        let base = stage.join(".ikernel-guest-update");
        DirBuilder::new().mode(0o700).create(&base).context("check for an interrupted .ikernel-guest-update")?;
        let cleanup = oneios_common::job::temp(&base);
        let tmp = base.join("new");
        fs::create_dir(&tmp)?;
        let sums = self.runtime_sums(stage)?;
        let mut updates = Vec::new();
        for (source, rel, mode) in &self.files {
            let file = source.strip_prefix(stage.join("runtime"))?.to_str().context("guest file name")?;
            let target = tmp.join(rel);
            fs::create_dir_all(target.parent().unwrap())?;
            fs::copy(source, &target)?;
            verify_runtime_file(&sums, file, &target)?;
            updates.push((rel.as_str(), *mode));
        }
        pack::check_ikernel_guest_destination(&tmp).map_err(|e| match e {
            pack::Stop::Failed(s) | pack::Stop::Refused(s) => anyhow::anyhow!(s),
        })?;
        // Prepare the same stock job migration as sync-v54, without rewriting
        // system-wide preferences or resetting user launchctl overrides.
        for rel in [LAUNCHD, STOCK, DISABLED, CAMERA_PREFS, AIRPLAY_PREFS, REGISTRY] {
            let path = tmp.join(rel);
            fs::create_dir_all(path.parent().unwrap())?;
            if optional(&root.join(rel))?.is_some() {
                regular(&root.join(rel))?;
                fs::copy(root.join(rel), path)?;
            }
        }
        ensure!(tmp.join(LAUNCHD).is_file(), "missing native launchd cache");
        launchd::restore_pruned_jobs(&tmp, self.native_cellular).map_err(|e| anyhow::anyhow!("{e}"))?;
        self.sync_cellular_overrides(&tmp)?;
        if self.native_cellular {
            let build = oneios_fwprep::install::root_build(root).map_err(|e| anyhow::anyhow!("{e}"))?;
            let sms = root.join(SMS_RECORD_STORE);
            let existing = if optional(&sms)?.is_some() {
                regular(&sms)?;
                Some(fs::read(&sms)?)
            } else {
                None
            };
            if let Some(bytes) = oneios_fwprep::data::preference_default(
                existing.as_deref(),
                oneios_fwprep::data::NATIVE_CELLULAR_MIGRATION_KEY,
                oneios_fwprep::plistx::s(&build),
            )
            .map_err(|e| anyhow::anyhow!("{e}"))?
            {
                let target = tmp.join(SMS_RECORD_STORE);
                fs::create_dir_all(target.parent().unwrap())?;
                fs::write(target, bytes)?;
                updates.push((SMS_RECORD_STORE, 0o600));
            }
        }
        launchd::ensure_own_jobs(&tmp).map_err(|e| anyhow::anyhow!("{e}"))?;
        configure_bootstrap_jobs(&tmp.join(LAUNCHD), self.jailbreak, uicache_enabled(root, self.jailbreak)?)?;
        configure_jb_daemons(&tmp.join(LAUNCHD), root, self.jailbreak)?;
        let grid = tmp.join(pack::IKERNEL_ISLAND);
        let model = if grid.is_file() && super::super::session_flag(config, "ikernel-home-grid", true)? {
            Some(android_model()?)
        } else {
            None
        };
        let job = tmp.join(LAUNCHD);
        let change = super::super::IslandInstall::Home {
            model: model.as_deref(),
            installed: optional(&root.join(pack::IKERNEL_ISLAND))?.is_some(),
        };
        let layout = super::super::configure_island(&fs::read(&job)?, change)?;
        if layout.is_none() || !model.as_deref().is_some_and(super::super::home_grid_model) {
            updates.retain(|(path, _)| *path != pack::IKERNEL_ISLAND);
        }
        if let Some(bytes) = layout {
            fs::write(job, bytes)?;
        }
        launchd::validate_native_dns(&tmp.join(LAUNCHD)).map_err(|e| anyhow::anyhow!("{e}"))?;
        if tmp.join(DISABLED).is_file() {
            updates.push((DISABLED, 0o644));
        }
        let airplay = tmp.join(AIRPLAY_PREFS);
        let prior = if airplay.exists() { Some(fs::read(&airplay)?) } else { None };
        if let Some(bytes) = airplay_clock_default(prior.as_deref()).map_err(|e| anyhow::anyhow!("{e}"))? {
            fs::write(airplay, bytes)?;
            updates.push((AIRPLAY_PREFS, 0o600));
        }
        camera::default_camera_encoding(&tmp).map_err(|e| anyhow::anyhow!("{e}"))?;
        let model = android_model()?;
        if model.starts_with("SM-S948") {
            camera::disable_s26_smart_framing(&tmp).map_err(|e| anyhow::anyhow!("{e}"))?;
        }
        updates.push((CAMERA_PREFS, 0o600));
        camera::publish_camera_services(&tmp.join(REGISTRY)).map_err(|e| anyhow::anyhow!("{e}"))?;
        updates.push((REGISTRY, 0o644));
        // A busy or unavailable camera HAL must not block startup or
        // substitute another phone's lenses. Leave its saved profile alone.
        match prepare_camera(stage, root, &tmp, config) {
            Ok(()) => {
                if tmp.join(CAM_ORIG).is_file() {
                    updates.push((CAM_ORIG, 0o644));
                }
                updates.push((CAM, 0o644));
            }
            Err(e) => eprintln!("iKernel: retaining current camera profile ({e})"),
        }
        updates.push((LAUNCHD, 0o644));
        if self.nativemetal {
            let marker = tmp.join(NATIVEMETAL_PUBLISH);
            fs::create_dir_all(marker.parent().unwrap())?;
            fs::write(&marker, b"1\n")?;
            updates.push((NATIVEMETAL_PUBLISH, 0o644));
        }
        updates.extend(companion_registration(root, &tmp, root, &tmp)?);
        fs::create_dir_all(tmp.join(STAMP).parent().unwrap())?;
        fs::write(tmp.join(STAMP), &self.stamp)?;
        updates.push((STAMP, 0o600));

        oneios_fwprep::data::restore_wallpapers(root)?;
        let mut removals = vec![LEGACY_CELL_DATA];
        removals.extend(self.absent_auth_helpers());
        publish(cleanup, root, &updates, &removals)?;
        if self.cellular_host == CellularHost::S26Ultra {
            let supported = oneios_fwprep::cache::sync_v54_native_cellular_dual_sim_patch(root, self.native_cellular)
                .map_err(|e| anyhow::anyhow!("native dual-SIM capability: {e}"))?;
            if self.native_cellular && !supported {
                eprintln!("iKernel: native cellular dual-SIM adaptation unsupported; continuing without cache patch");
            }
        }
        oneios_fwprep::data::seed_screen_recording(root);
        Ok(())
    }
}

// The system and Data directories are different during a firmware migration.
// Invalidate only on a bundle change. A user can move or hide the app after
// installation, so never pin it again on a later runtime refresh.
fn companion_registration(
    previous: &Path,
    candidate: &Path,
    data: &Path,
    tmp: &Path,
) -> Result<Vec<(&'static str, u32)>> {
    let mut updates = Vec::new();
    if optional(&candidate.join(pack::IKERNEL_APP))?.is_none() {
        return Ok(updates);
    }
    let mut changed = false;
    for (rel, _) in pack::IKERNEL_APP_FILES {
        let path = pack::ikernel_guest_destination(rel);
        let old = previous.join(path);
        let new = candidate.join(path);
        if optional(&old)?.is_none()
            || regular(&old)? != regular(&new)?
            || oneios_common::sha256_file(old)?.1 != oneios_common::sha256_file(new)?.1
        {
            changed = true;
            break;
        }
    }
    if !changed {
        return Ok(updates);
    }
    oneios_fwprep::data::invalidate_app_registration(data)?;
    if optional(&previous.join(pack::IKERNEL_APP).join("OneiOS"))?.is_some() {
        return Ok(updates);
    }
    for rel in ICON_STATES {
        let src = data.join(rel);
        if optional(&src)?.is_none() {
            continue;
        }
        if regular(&src)? > 4 * 1024 * 1024 {
            continue;
        }
        let raw = fs::read(src)?;
        let Ok(pinned) = pin_bundle_in_icon_state(&raw, ONEIOS_APP_BUNDLE_ID) else { continue };
        if pinned != raw {
            let dst = tmp.join(rel);
            fs::create_dir_all(dst.parent().unwrap())?;
            fs::write(dst, pinned)?;
            updates.push((rel, 0o644));
        }
    }
    Ok(updates)
}

/// The candidate's initial Data volume was replaced after guest installation.
/// Only the private migration copy may be changed. The outer preparation
/// guard discards this entire candidate on failure.
pub(super) fn register_migrated_companion(old: &Path, root: &Path, work: &Path) -> Result<()> {
    let updates = companion_registration(old, root, root, &work.join("new"))?;
    publish_files(work, root, &updates, &mut Vec::new())
}

fn publish(cleanup: oneios_common::job::Temp, root: &Path, updates: &[(&str, u32)], removals: &[&str]) -> Result<()> {
    let base = cleanup.path();
    let mut applied = Vec::new();
    let result = remove_files(base, root, removals, &mut applied)
        .and_then(|()| publish_files(base, root, updates, &mut applied));
    if let Err(error) = result {
        for (dst, old) in applied.into_iter().rev() {
            let rollback = if let Some(src) = old { fs::rename(src, dst) } else { fs::remove_file(dst) };
            if let Err(e) = rollback {
                let base = base.to_owned();
                cleanup.keep();
                return Err(error.context(format!("rollback failed ({e}). Saved prior files in {}", base.display())));
            }
        }
        return Err(error);
    }
    Ok(())
}

pub(super) fn android_model() -> Result<String> {
    for prop_name in ["ro.product.model", "ro.product.vendor.model", "ro.product.odm.model", "ro.product.device"] {
        match Command::new("/system/bin/getprop").arg(prop_name).output() {
            Ok(prop) if prop.status.success() => {
                let model = std::str::from_utf8(&prop.stdout)?.trim();
                if !model.is_empty() {
                    return Ok(model.to_owned());
                }
            }
            Ok(_) => {}
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                if let Ok(model) = std::env::var("ONEIOS_HOST_MODEL") {
                    let trimmed = model.trim();
                    if !trimmed.is_empty() {
                        return Ok(trimmed.to_owned());
                    }
                }
                return Ok("treble-gsi".to_owned());
            }
            Err(err) => return Err(err.into()),
        }
    }
    Ok("treble-gsi".to_owned())
}

fn prepare_camera(stage: &Path, root: &Path, tmp: &Path, config: &str) -> Result<()> {
    let product = android_model()?;
    let model = product.as_str();
    let camctl = stage.join("runtime/bin/camctl");
    regular(&camctl)?;
    let inventory = Command::new("/system/bin/toybox")
        .args(["timeout", "-k", "1", "12"])
        .arg(&camctl)
        .args(["--backend", "hal", "inventory"])
        .output()?;
    ensure!(inventory.status.success(), "camera HAL inventory unavailable");
    let mut records = std::str::from_utf8(&inventory.stdout)?.to_owned();
    if super::super::session_flag(config, "ikernel-camera-video-probe", false)? && model.starts_with("SM-S948") {
        let probe = Command::new("/system/bin/toybox")
            .args([
                "sh",
                "-c",
                "if pidof xnuhost ikernel >/dev/null 2>&1; then exit 2; fi; exec timeout -k 1 17 \"$@\"",
                "oneios-camera-probe",
            ])
            .arg(&camctl)
            .args(["--backend", "ndk", "--camera", "wide", "--size", "3840x2160", "--fps", "60", "probe-video"])
            .output()?;
        ensure!(probe.status.success(), "4K60 wide-camera probe unavailable");
        let probe_record = std::str::from_utf8(&probe.stdout)?;
        records = merge_video_probe_record(&records, probe_record, "wide")?;
    }
    let driver = stage.join("runtime").join(pack::IKERNEL_GUEST).join(super::super::CAMERA_AUDIO_DRIVER);
    let microphone = std::env::var("ONEIOS_IKERNEL_MIC").as_deref() != Ok("0")
        && fs::read(driver).is_ok_and(|bytes| super::super::driver_has_microphone(&bytes));
    stage_camera_profile(root, tmp, model, &records, microphone)
}

fn stage_camera_profile(root: &Path, tmp: &Path, model: &str, records: &str, microphone: bool) -> Result<()> {
    let lenses = camera_lens_map(model, CameraLenses::Auto, Some(records))?;
    let saved = optional(&root.join(CAM_ORIG))?.is_some();
    let source = root.join(if saved { CAM_ORIG } else { CAM });
    regular(&source)?;
    let original = fs::read(source)?;
    let input = camera::CameraMicrophone::idroid_pcm(microphone);
    let patched = camera::configure_camera_profile_with_input(&original, &lenses, model, input)
        .map_err(|e| anyhow::anyhow!("{e}"))?;
    fs::create_dir_all(tmp.join(CAM).parent().unwrap())?;
    if !saved {
        fs::write(tmp.join(CAM_ORIG), original)?;
    }
    fs::write(tmp.join(CAM), patched)?;
    Ok(())
}

fn merge_video_probe_record(inventory: &str, probe: &str, role: &str) -> Result<String> {
    fn fields(record: &str) -> Result<std::collections::HashMap<&str, &str>> {
        let mut words = record.split_ascii_whitespace();
        ensure!(words.next() == Some("oneios-camera-v1"), "invalid camera probe record");
        let mut fields = std::collections::HashMap::new();
        for word in words {
            let (key, value) = word.split_once('=').context("invalid camera probe field")?;
            ensure!(
                !key.is_empty() && !value.is_empty() && fields.insert(key, value).is_none(),
                "duplicate or empty camera probe field"
            );
        }
        Ok(fields)
    }

    let probe = probe.trim();
    ensure!(!probe.contains('\n'), "camera probe returned multiple records");
    let probed_fields = fields(probe)?;
    ensure!(probed_fields.get("role") == Some(&role), "camera probe returned an unexpected role");
    ensure!(probed_fields.contains_key("measuredVideoModes"), "camera probe omitted measured modes");

    let mut result = String::with_capacity(inventory.len() + probe.len());
    let mut matched = false;
    for line in inventory.lines() {
        let current_fields = fields(line)?;
        if current_fields.get("role") == Some(&role) {
            ensure!(!matched, "HAL inventory contains a duplicate camera role");
            matched = true;
            let mut expected = current_fields.clone();
            let mut actual = probed_fields.clone();
            expected.remove("measuredVideoModes");
            actual.remove("measuredVideoModes");
            ensure!(actual == expected, "camera probe identity differs from HAL inventory");
            let modes = probed_fields["measuredVideoModes"];
            result.push_str(
                line.split_ascii_whitespace()
                    .filter(|word| !word.starts_with("measuredVideoModes="))
                    .collect::<Vec<_>>()
                    .join(" ")
                    .as_str(),
            );
            result.push_str(" measuredVideoModes=");
            result.push_str(modes);
            result.push('\n');
        } else {
            result.push_str(line);
            result.push('\n');
        }
    }
    ensure!(matched, "HAL inventory has no requested camera role");
    Ok(result)
}

// Only constant relative names enter here. Never create through a guest link.
fn parent_dirs(root: &Path, rel: &str) -> Result<()> {
    let mut path = root.to_path_buf();
    for name in Path::new(rel).parent().unwrap().components() {
        path.push(name);
        if let Some(meta) = optional(&path)? {
            ensure!(meta.is_dir(), "expected a directory at {}", path.display());
        } else {
            fs::create_dir(&path)?;
            fs::set_permissions(&path, Permissions::from_mode(0o755))?;
        }
    }
    Ok(())
}

fn publish_files(
    base: &Path,
    root: &Path,
    updates: &[(&str, u32)],
    applied: &mut Vec<(PathBuf, Option<PathBuf>)>,
) -> Result<()> {
    for &(rel, mode) in updates {
        parent_dirs(root, rel)?;
        let src = base.join("new").join(rel);
        let dst = root.join(rel);
        let old = if optional(&dst)?.is_some() {
            regular(&dst)?;
            let bytes = fs::read(&src)?;
            let preserve_mobile =
                matches!(rel, CAMERA_PREFS | AIRPLAY_PREFS | SMS_RECORD_STORE) || ICON_STATES.contains(&rel);
            if fs::read(&dst)? == bytes && (preserve_mobile || fs::metadata(&dst)?.permissions().mode() & 0o777 == mode)
            {
                continue;
            }
            if preserve_mobile {
                // Preserve mobile ownership and Darwin uid/mode xattrs as in sync-v54.
                let mut cp = Command::new("cp");
                cp.arg("-p");
                if !cfg!(target_os = "macos") {
                    cp.arg("--preserve=xattr");
                }
                let status = cp.arg(&dst).arg(&src).status()?;
                ensure!(status.success(), "could not preserve the original {rel} metadata");
                fs::write(&src, bytes)?;
            } else {
                fs::set_permissions(&src, Permissions::from_mode(mode))?;
            }
            let backup = base.join("old").join(rel);
            fs::create_dir_all(backup.parent().unwrap())?;
            fs::hard_link(&dst, &backup)?;
            Some(backup)
        } else {
            fs::set_permissions(&src, Permissions::from_mode(mode))?;
            None
        };
        fs::rename(&src, &dst)?;
        applied.push((dst, old));
    }
    Ok(())
}

fn remove_files(
    base: &Path,
    root: &Path,
    removals: &[&str],
    applied: &mut Vec<(PathBuf, Option<PathBuf>)>,
) -> Result<()> {
    for &rel in removals {
        let dst = root.join(rel);
        let metadata = match fs::symlink_metadata(&dst) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error.into()),
        };
        parent_dirs(root, rel)?;
        ensure!(metadata.file_type().is_file(), "expected a regular file at {}", dst.display());
        regular(&dst)?;
        let backup = base.join("old").join(rel);
        fs::create_dir_all(backup.parent().unwrap())?;
        fs::hard_link(&dst, &backup)?;
        fs::remove_file(&dst)?;
        applied.push((dst, Some(backup)));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn installing_after_a_stock_boot_refreshes_the_registration_job_and_off_removes_it() {
        let (stage, _guard) = super::super::tests::fixture();
        let root = stage.join("ikernel-root");
        fs::create_dir(&root).unwrap();
        let state = |config| {
            let mut stamp = "runtime".to_owned();
            let on = stamp_jailbreak(&mut stamp, &root, config).unwrap();
            (on, stamp)
        };
        assert_eq!(state(""), (false, "runtime".into()));
        member(&root, "private/var/jb/.oneios_jb_enabled", b"1");
        assert_eq!(state(""), (true, "runtime:pwdb".into()));
        let rel = "private/var/jb/usr/bin/uicache";
        member(&root, rel, b"tool");
        fs::set_permissions(root.join(rel), Permissions::from_mode(0o755)).unwrap();
        assert_eq!(state(""), (true, "runtime:pwdb:uicache".into()));
        assert_eq!(state("ikernel-jailbreak=0"), (false, "runtime".into()));
        fs::remove_file(root.join(rel)).unwrap();
        symlink("/bin/sh", root.join(rel)).unwrap();
        assert_eq!(state("ikernel-jailbreak=1"), (true, "runtime:pwdb".into()));
    }

    #[test]
    fn native_cellular_stamp_refreshes_existing_root_on_both_toggles() {
        let (stage, _guard) = super::super::tests::fixture();
        let root = stage.join("root");
        fs::create_dir(&root).unwrap();
        let disabled = native_cellular_stamp("runtime".into(), false);
        let enabled = native_cellular_stamp("runtime".into(), true);
        let payload = |stamp: String, native_cellular| Payload {
            files: Vec::new(),
            stamp,
            camera_zoom: false,
            cellular_host: CellularHost::Other,
            native_cellular,
            jailbreak: false,
            nativemetal: false,
            manifest_hash: String::new(),
            synthesized_sums: false,
        };
        member(&root, STAMP, disabled.as_bytes());
        assert!(!payload(enabled.clone(), true).current(&root).unwrap());
        fs::write(root.join(STAMP), &enabled).unwrap();
        assert!(payload(enabled, true).current(&root).unwrap());
        assert!(!payload(disabled, false).current(&root).unwrap());
    }

    use super::*;
    use std::os::unix::fs::symlink;

    #[test]
    fn bootstrap_jobs_install_and_remove_password_database_job() {
        use oneios_fwprep::plistx::{dict, marshal_binary, unmarshal};
        let (stage, _guard) = super::super::tests::fixture();
        let cache = stage.join("launchd.plist");
        fs::write(&cache, marshal_binary(&dict([("LaunchDaemons", dict([]))])).unwrap()).unwrap();
        configure_bootstrap_jobs(&cache, true, true).unwrap();
        let doc = unmarshal(&fs::read(&cache).unwrap()).unwrap();
        let jobs = doc.as_dictionary().unwrap()["LaunchDaemons"].as_dictionary().unwrap();
        assert!(jobs.contains_key(UICACHE_JOB));
        let job = jobs[PWDB_JOB].as_dictionary().unwrap();
        assert_eq!(job["UserName"].as_string(), Some("root"));
        configure_bootstrap_jobs(&cache, false, false).unwrap();
        let doc = unmarshal(&fs::read(&cache).unwrap()).unwrap();
        let jobs = doc.as_dictionary().unwrap()["LaunchDaemons"].as_dictionary().unwrap();
        assert!(!jobs.contains_key(UICACHE_JOB) && !jobs.contains_key(PWDB_JOB));
    }

    fn setup_work(stage: &Path) -> oneios_common::job::Temp {
        let base = stage.join("work");
        fs::create_dir_all(base.join("new")).unwrap();
        oneios_common::job::temp(base)
    }

    fn member(root: &Path, rel: &str, bytes: &[u8]) {
        parent_dirs(root, rel).unwrap();
        fs::write(root.join(rel), bytes).unwrap();
    }

    fn companion(root: &Path) {
        for (name, _) in pack::IKERNEL_APP_FILES {
            member(root, pack::ikernel_guest_destination(name), b"guest");
        }
    }

    fn legacy_kit(stage: &Path) -> PathBuf {
        let guest = stage.join("runtime").join(pack::IKERNEL_GUEST);
        fs::create_dir_all(&guest).unwrap();
        for (name, _) in pack::ikernel_guest_files() {
            member(&guest, name, b"guest");
        }
        for name in ["Info.plist", "reims-graphics", "wire-version-3"] {
            member(stage, &format!("runtime/lib/guest/reims-graphics.bundle/{name}"), b"guest");
        }
        for (dir, build) in [("runtime/lib/guest", "24B156"), ("runtime/lib/guest/24C69", "24C69")] {
            member(stage, &format!("{dir}/NativeAdrenoMetal.bundle/Info.plist"), b"plist");
            member(stage, &format!("{dir}/NativeAdrenoMetal.bundle/NativeAdrenoMetal"), b"macho");
            member(
                stage,
                &format!("{dir}/NativeAdrenoMetal.bundle/oneios-target"),
                format!("iPhone18,2 {build}\n").as_bytes(),
            );
            member(
                stage,
                &format!("{dir}/NativeAdrenoMetal.build.json"),
                br#"{"sources":{"UniXNU-NativeMetal":"24d15979","mesa-unixnu":"85fda3b3"}}"#,
            );
        }
        fs::write(stage.join("runtime.sha256"), b"test").unwrap();
        guest
    }

    const INVENTORY: &str = "oneios-camera-v1 role=wide id_hex=30 parent_hex=- facing=back logical=1 orientation=90 still_w=4080 still_h=3060 min_focus_d=10 equiv35_mm=22 pixel_um=2.4 focal_mm=6.3 aperture=1.7 videoModes=- fpsRanges=-\noneios-camera-v1 role=front id_hex=31 parent_hex=- facing=front logical=0 orientation=270 still_w=4000 still_h=3000 min_focus_d=5 equiv35_mm=25 pixel_um=1.12 focal_mm=3.25 aperture=2.2 videoModes=- fpsRanges=-\n";

    #[test]
    fn camera_pcm_profile_refreshes_saved_and_fresh_roots() {
        use oneios_fwprep::plistx::unmarshal;
        let (stage, _guard) = super::super::tests::fixture();
        let guest = legacy_kit(&stage);
        member(&guest, pack::IKERNEL_CAMERA_ZOOM, b"camera zoom shim");
        let stock = br#"<plist version="1.0"><dict><key>AVCaptureDevices</key><array>
            <dict><key>uniqueName</key><string>Back Camera</string></dict>
            <dict><key>uniqueName</key><string>Front Camera</string></dict>
            <dict><key>uniqueName</key><string>Microphone</string>
            <key>cinematicAudioCaptureSupported</key><true/>
            <key>stereoAudioCaptureSupported</key><true/></dict></array></dict></plist>"#;
        let root = stage.join("root");
        fs::create_dir(&root).unwrap();
        member(&root, CAM, stock);
        let fresh = stage.join("fresh");
        stage_camera_profile(&root, &fresh, "SM-S948B", INVENTORY, true).unwrap();
        assert_eq!(fs::read(fresh.join(CAM_ORIG)).unwrap(), stock);
        let output = fs::read(fresh.join(CAM)).unwrap();
        let profile = unmarshal(&output).unwrap().into_dictionary().unwrap();
        let mic = profile["AVCaptureDevices"].as_array().unwrap()[2].as_dictionary().unwrap();
        assert_eq!(mic["cinematicAudioCaptureSupported"].as_boolean(), Some(false));
        assert_eq!(mic["stereoAudioCaptureSupported"].as_boolean(), Some(true));

        // Old roots can have a reduced profile with no microphone. Start from the saved stock file.
        member(&root, CAM_ORIG, stock);
        member(&root, CAM, b"previous profile");
        for build in ["24B156", "24C69"] {
            let payload = Payload::load(&stage, "", "SM-S928B", build).unwrap();
            assert!(payload.stamp.contains(":cam3"));
            assert!(payload.nativemetal && payload.stamp.contains(":nm"));
            member(&root, "System/Library/Extensions/NativeAdrenoMetal.bundle/NativeAdrenoMetal", b"macho");
            fs::set_permissions(
                root.join("System/Library/Extensions/NativeAdrenoMetal.bundle/NativeAdrenoMetal"),
                Permissions::from_mode(0o755),
            )
            .unwrap();
            member(&root, NATIVEMETAL_PUBLISH, b"1\n");
            member(&root, STAMP, payload.stamp.replace(":cam3", ":cam2").as_bytes());
            assert!(!payload.current(&root).unwrap());
            member(&root, STAMP, payload.stamp.as_bytes());
            assert!(payload.current(&root).unwrap());
        }
        let updated = stage.join("updated");
        stage_camera_profile(&root, &updated, "SM-S948B", INVENTORY, true).unwrap();
        assert_eq!(fs::read(updated.join(CAM)).unwrap(), output);
        assert!(!updated.join(CAM_ORIG).exists());
    }

    #[test]
    fn camera_probe_replaces_only_matching_hal_role_evidence() {
        let inventory = INVENTORY;
        let probe = "oneios-camera-v1 role=wide id_hex=30 parent_hex=- facing=back logical=1 orientation=90 still_w=4080 still_h=3060 min_focus_d=10 equiv35_mm=22 pixel_um=2.4 focal_mm=6.3 aperture=1.7 videoModes=- fpsRanges=- measuredVideoModes=[{\"requestedWidth\":3840,\"requestedHeight\":2160,\"width\":3840,\"height\":2160,\"fps\":60,\"frameTimestampsNs\":[1,2],\"missedFrames\":0}]";
        let merged = merge_video_probe_record(inventory, probe, "wide").unwrap();
        assert!(merged.contains("role=wide"));
        assert!(merged.contains("measuredVideoModes="));
        assert!(merged.contains("role=front"));
        assert!(merge_video_probe_record(inventory, &probe.replace("id_hex=30", "id_hex=32"), "wide").is_err());
        assert!(merge_video_probe_record(inventory, probe, "tele3").is_err());
    }

    fn check_restored_helper(name: &str, model: &str) {
        for build in ["24B156", "24C69"] {
            let (stage, _guard) = super::super::tests::fixture();
            let guest = legacy_kit(&stage);
            let legacy = Payload::load(&stage, "", model, build).unwrap();
            member(&guest, name, b"current");
            let payload = Payload::load(&stage, "", model, build).unwrap();
            let root = stage.join("restored");
            fs::create_dir(&root).unwrap();
            member(&root, STAMP, payload.stamp.as_bytes());
            member(&root, NATIVEMETAL_PUBLISH, b"1\n");
            for (src, rel, mode) in &legacy.files {
                member(&root, rel, &fs::read(src).unwrap());
                fs::set_permissions(root.join(rel), Permissions::from_mode(*mode)).unwrap();
            }
            assert!(legacy.current(&root).unwrap());
            assert!(!payload.current(&root).unwrap());
            member(&root, name, b"oldcode");
            let helper = root.join(name);
            fs::set_permissions(&helper, Permissions::from_mode(0o755)).unwrap();
            assert!(!payload.current(&root).unwrap());
            fs::write(&helper, b"current").unwrap();
            fs::set_permissions(&helper, Permissions::from_mode(0o644)).unwrap();
            assert!(!payload.current(&root).unwrap());
            fs::set_permissions(&helper, Permissions::from_mode(0o755)).unwrap();
            assert!(payload.current(&root).unwrap());
            if AUTH_HELPERS.contains(&name) {
                assert!(!legacy.current(&root).unwrap(), "a restored {name} must be removed from a stock kit");
            }
        }
    }

    #[test]
    fn restored_root_with_current_stamp_still_needs_the_matching_vpn_helper() {
        check_restored_helper(pack::IKERNEL_VPN_AUTH, "SM-S928B");
    }

    #[test]
    fn restored_root_with_current_stamp_still_needs_the_matching_boot_guard() {
        check_restored_helper(pack::IKERNEL_BOOT_GUARD, "SM-S731B");
        check_restored_helper(pack::IKERNEL_STATUS_BAR, "SM-A550");
        check_restored_helper(pack::IKERNEL_INSTALLER, "SM-S928B");
    }

    #[test]
    fn restored_root_with_current_stamp_still_needs_the_matching_auth_helpers() {
        for name in AUTH_HELPERS {
            check_restored_helper(name, "SM-S928B");
        }
    }

    #[test]
    fn camera_zoom_shim_is_prepared_only_for_s948_24b156() {
        let (stage, _guard) = super::super::tests::fixture();
        let guest = legacy_kit(&stage);
        let camera_zoom_rel = pack::IKERNEL_CAMERA_ZOOM;
        member(&guest, camera_zoom_rel, b"camera zoom shim");

        let supported = Payload::load(&stage, "", "SM-S948B", "24B156").unwrap();
        assert!(supported.camera_zoom);
        assert!(supported.files.iter().any(|(_, rel, _)| rel == camera_zoom_rel));

        let unsupported = Payload::load(&stage, "", "SM-S928B", "24B156").unwrap();
        assert!(!unsupported.camera_zoom);
        assert!(!unsupported.files.iter().any(|(_, rel, _)| rel == camera_zoom_rel));
        let newer_build = Payload::load(&stage, "", "SM-S948B", "24C69").unwrap();
        assert!(!newer_build.camera_zoom);
        assert!(newer_build.stamp.contains(":cam3"));
        assert!(!newer_build.files.iter().any(|(_, rel, _)| rel == camera_zoom_rel));

        let root = stage.join("root");
        fs::create_dir(&root).unwrap();
        member(&root, STAMP, supported.stamp.as_bytes());
        member(&root, "System/Library/Extensions/NativeAdrenoMetal.bundle/NativeAdrenoMetal", b"macho");
        fs::set_permissions(
            root.join("System/Library/Extensions/NativeAdrenoMetal.bundle/NativeAdrenoMetal"),
            Permissions::from_mode(0o755),
        )
        .unwrap();
        member(&root, NATIVEMETAL_PUBLISH, b"1\n");
        assert!(!supported.current(&root).unwrap());
        member(&root, camera_zoom_rel, b"camera zoom shim");
        fs::set_permissions(root.join(camera_zoom_rel), Permissions::from_mode(0o755)).unwrap();
        assert!(supported.current(&root).unwrap());
        assert!(!unsupported.current(&root).unwrap());

        fs::remove_file(guest.join(camera_zoom_rel)).unwrap();
        assert!(Payload::load(&stage, "", "SM-S948B", "24B156").is_err());
        assert!(!Payload::load(&stage, "", "SM-S928B", "24B156").unwrap().camera_zoom);
    }

    #[test]
    fn nativemetal_bundle_is_mandatory_and_must_be_verified_unixnu_matching_build() {
        let (stage, _guard) = super::super::tests::fixture();
        legacy_kit(&stage);

        // Verified UniXNU-NativeMetal bundle for 24B156 is staged alongside reims-graphics.bundle.
        let matched = Payload::load(&stage, "", "SM-S928B", "24B156").unwrap();
        assert!(matched.nativemetal);
        assert!(matched.stamp.contains(":nm"));
        assert!(matched
            .files
            .iter()
            .any(|(_, rel, mode)| rel == "System/Library/Extensions/NativeAdrenoMetal.bundle/NativeAdrenoMetal"
                && *mode == 0o755));

        // Missing build target is refused.
        assert!(Payload::load(&stage, "", "SM-S928B", "24A446").is_err());

        // Legacy metal2vulkan NativeAdrenoMetal.bundle is refused (never installed as NativeMetal).
        member(
            &stage,
            "runtime/lib/guest/NativeAdrenoMetal.build.json",
            br#"{"sources":{"metal2vulkan":"abc","NativeMetal":"def"}}"#,
        );
        assert!(Payload::load(&stage, "", "SM-S928B", "24B156").is_err());

        // Missing NativeAdrenoMetal.bundle altogether is refused.
        fs::remove_dir_all(stage.join("runtime/lib/guest/NativeAdrenoMetal.bundle")).unwrap();
        assert!(Payload::load(&stage, "", "SM-S928B", "24B156").is_err());
    }

    #[test]
    fn companion_upgrade_refuses_legacy_kit_if_app_would_be_lost() {
        let (stage, _guard) = super::super::tests::fixture();
        let old = stage.join("old");
        fs::create_dir(&old).unwrap();
        let guest = legacy_kit(&stage);
        let payload = Payload::load(&stage, "", "SM-S928B", "24B156").unwrap();
        assert!(payload.require_companion(&stage).is_err());
        payload.check_upgrade_kit(&stage, &old).unwrap();
        companion(&old);
        assert!(payload.check_upgrade_kit(&stage, &old).is_err());
        assert!(payload.verify_migrated_companion(&stage, &old, &stage.join("new")).is_err());
        member(&guest, "Applications/OneiOS.app/OneiOS", b"incomplete");
        assert!(Payload::load(&stage, "", "SM-S928B", "24B156").is_err());
        assert_eq!(fs::read(old.join("Applications/OneiOS.app/OneiOS")).unwrap(), b"guest");
    }

    #[test]
    fn companion_publication_requires_all_four_verified_members_and_original_runtime() {
        let (stage, _guard) = super::super::tests::fixture();
        let guest = legacy_kit(&stage);
        let old = stage.join("old");
        let root = stage.join("new");
        fs::create_dir(&root).unwrap();
        let mut sums = String::new();
        for (rel, mode) in pack::IKERNEL_APP_FILES {
            let dest = pack::ikernel_guest_destination(rel);
            member(&guest, rel, rel.as_bytes());
            member(&root, dest, rel.as_bytes());
            fs::set_permissions(root.join(dest), Permissions::from_mode(mode)).unwrap();
            let hash = oneios_common::sha256_hex(rel.as_bytes());
            sums.push_str(&format!("{hash}  {}/{rel}\n", pack::IKERNEL_GUEST));
        }
        fs::write(stage.join("runtime.sha256"), &sums).unwrap();
        let payload = Payload::load(&stage, "", "SM-S928B", "24B156").unwrap();
        // A matching digest alone cannot make this fake executable a signed app.
        assert!(payload.require_companion(&stage).is_err());
        let check = || payload.verify_migrated_companion(&stage, &old, &root);
        check().unwrap();
        for (rel, mode) in pack::IKERNEL_APP_FILES {
            let file = root.join(pack::ikernel_guest_destination(rel));
            fs::write(&file, vec![0; rel.len()]).unwrap();
            assert!(check().is_err(), "same-size change accepted for {rel}");
            fs::write(&file, rel.as_bytes()).unwrap();
            fs::set_permissions(&file, Permissions::from_mode(mode ^ 0o111)).unwrap();
            assert!(check().is_err());
            fs::set_permissions(&file, Permissions::from_mode(mode)).unwrap();
        }
        check().unwrap();
        fs::write(stage.join("runtime.sha256"), format!("{sums}\n")).unwrap();
        assert!(check().unwrap_err().to_string().contains("runtime changed"));
    }

    #[test]
    fn companion_uses_transport_names_for_checksums_and_uikit_names_on_disk() {
        let (stage, _guard) = super::super::tests::fixture();
        let guest = legacy_kit(&stage);
        let legacy = Payload::load(&stage, "", "SM-S928B", "24B156").unwrap();
        for (rel, _) in pack::IKERNEL_APP_FILES {
            member(&guest, rel, b"guest");
        }
        let payload = Payload::load(&stage, "", "SM-S928B", "24B156").unwrap();
        assert_eq!(payload.files.len(), legacy.files.len() + 4);
        let root = stage.join("root");
        fs::create_dir(&root).unwrap();
        member(&root, STAMP, payload.stamp.as_bytes());
        member(&root, "System/Library/Extensions/NativeAdrenoMetal.bundle/NativeAdrenoMetal", b"macho");
        fs::set_permissions(
            root.join("System/Library/Extensions/NativeAdrenoMetal.bundle/NativeAdrenoMetal"),
            Permissions::from_mode(0o755),
        )
        .unwrap();
        member(&root, NATIVEMETAL_PUBLISH, b"1\n");
        assert!(legacy.current(&root).unwrap());
        assert!(!payload.current(&root).unwrap());
        for (rel, mode) in pack::IKERNEL_APP_FILES {
            let dest = pack::ikernel_guest_destination(rel);
            member(&root, dest, b"guest");
            fs::set_permissions(root.join(dest), Permissions::from_mode(mode)).unwrap();
        }
        assert!(payload.current(&root).unwrap());
        fs::remove_file(root.join("Applications/OneiOS.app/AppIcon60x60@3x.png")).unwrap();
        assert!(!payload.current(&root).unwrap());
        for scale in [2, 3] {
            let src = guest.join(format!("Applications/OneiOS.app/AppIcon60x60-{scale}x.png"));
            let dst = format!("Applications/OneiOS.app/AppIcon60x60@{scale}x.png");
            assert!(payload.files.contains(&(src, dst, 0o644)));
        }
    }

    const LS: &str =
        "private/var/mobile/Containers/Data/InternalDaemon/ls/Library/Caches/com.apple.LaunchServices-1.csstore";

    #[test]
    fn packages_launch_daemons_follow_var_jb_and_the_jailbreak_switch() {
        use oneios_fwprep::plistx::{b, dict, marshal_binary, marshal_xml, s, strs, unmarshal};
        let (stage, _guard) = super::super::tests::fixture();
        let root = stage.as_path();
        let system = dict([("Label", s("com.apple.akd")), ("Program", s("/usr/libexec/akd"))]);
        let mut doc = dict([("LaunchDaemons", dict([("/System/Library/LaunchDaemons/akd.plist", system)]))]);
        let cache = root.join("launchd.plist");
        fs::write(&cache, marshal_binary(&doc).unwrap()).unwrap();
        let daemons = "private/var/jb/Library/LaunchDaemons";
        let job = |label: &str, program: &str| {
            marshal_xml(&dict([
                ("Label", s(label)),
                ("ProgramArguments", strs(&[program, "--port", "6969"])),
                ("RunAtLoad", b(true)),
            ]))
            .unwrap()
        };
        member(
            root,
            &format!("{daemons}/dev.idroid.ext.anisetted.plist"),
            &job("dev.idroid.ext.anisetted", "/var/jb/usr/libexec/idroid-anisetted"),
        );
        member(root, &format!("{daemons}/evil.plist"), &job("evil", "/usr/sbin/evil"));
        member(root, &format!("{daemons}/clash.plist"), &job("com.apple.akd", "/var/jb/usr/bin/x"));
        member(root, &format!("{daemons}/broken.plist"), b"not a plist");
        let read = || unmarshal(&fs::read(&cache).unwrap()).unwrap();
        let jobs = |v: &plist::Value| {
            let mut k: Vec<String> =
                v.as_dictionary().unwrap()["LaunchDaemons"].as_dictionary().unwrap().keys().cloned().collect();
            k.sort();
            k
        };
        assert_eq!(configure_jb_daemons(&cache, root, true).unwrap(), ["dev.idroid.ext.anisetted"]);
        assert_eq!(
            jobs(&read()),
            [
                "/System/Library/LaunchDaemons/akd.plist",
                "/System/Library/LaunchDaemons/oneios-jb.dev.idroid.ext.anisetted.plist"
            ]
        );
        // Unchanged input writes nothing new; a removed package's job comes out.
        let once = fs::read(&cache).unwrap();
        configure_jb_daemons(&cache, root, true).unwrap();
        assert_eq!(fs::read(&cache).unwrap(), once);
        fs::remove_file(root.join(format!("{daemons}/dev.idroid.ext.anisetted.plist"))).unwrap();
        assert!(configure_jb_daemons(&cache, root, true).unwrap().is_empty());
        assert_eq!(jobs(&read()), ["/System/Library/LaunchDaemons/akd.plist"]);
        // Turning the jailbreak off removes every mirrored job.
        doc.as_dictionary_mut().unwrap()["LaunchDaemons"]
            .as_dictionary_mut()
            .unwrap()
            .insert(format!("{JB_DAEMONS}old.plist"), dict([("Label", s("old"))]));
        doc.as_dictionary_mut().unwrap()["LaunchDaemons"]
            .as_dictionary_mut()
            .unwrap()
            .insert(format!("{JB_DAEMONS_OLD}older.plist"), dict([("Label", s("older"))]));
        fs::write(&cache, marshal_binary(&doc).unwrap()).unwrap();
        assert!(configure_jb_daemons(&cache, root, false).unwrap().is_empty());
        assert_eq!(jobs(&read()), ["/System/Library/LaunchDaemons/akd.plist"]);
    }

    #[test]
    fn companion_migration_registers_only_the_new_copy_and_keeps_mobile_metadata() {
        use oneios_fwprep::plistx::{dict, marshal_binary, strs};
        let (stage, _guard) = super::super::tests::fixture();
        let work = setup_work(&stage);
        let old = stage.join("old");
        let root = work.path().join("root");
        let mut pages = strs(&[]);
        pages.as_array_mut().unwrap().push(strs(&["com.apple.Preferences"]));
        let raw = marshal_binary(&dict([("iconLists", pages)])).unwrap();
        for dir in [&old, &root] {
            fs::create_dir(dir).unwrap();
            member(dir, LS, b"old");
            for rel in ICON_STATES {
                member(dir, rel, &raw);
                fs::set_permissions(dir.join(rel), Permissions::from_mode(0o640)).unwrap();
            }
        }
        companion(&root);
        register_migrated_companion(&old, &root, work.path()).unwrap();
        assert!(old.join(LS).is_file());
        assert!(!root.join(LS).exists());
        let pinned = pin_bundle_in_icon_state(&raw, ONEIOS_APP_BUNDLE_ID).unwrap();
        assert_ne!(pinned, raw);
        for rel in ICON_STATES {
            assert_eq!(fs::read(old.join(rel)).unwrap(), raw);
            assert_eq!(fs::read(root.join(rel)).unwrap(), pinned);
            assert_eq!(fs::metadata(root.join(rel)).unwrap().permissions().mode() & 0o777, 0o640);
        }
    }

    #[test]
    fn companion_refresh_respects_hidden_icons_and_only_invalidates_changed_bundles() {
        let (stage, _guard) = super::super::tests::fixture();
        let work = setup_work(&stage);
        let tmp = work.path().join("new");
        let root = stage.join("root");
        fs::create_dir(&root).unwrap();
        member(&root, LS, b"old");
        member(&root, ICON_STATES[0], br#"<plist><dict><key>iconLists</key><array><array/></array></dict></plist>"#);
        companion(&root);
        assert!(companion_registration(&root, &tmp, &root, &tmp).unwrap().is_empty());
        assert!(root.join(LS).is_file());
        companion(&tmp);
        assert!(companion_registration(&root, &tmp, &root, &tmp).unwrap().is_empty());
        assert!(root.join(LS).is_file());
        member(&tmp, "Applications/OneiOS.app/OneiOS", b"newer");
        assert!(companion_registration(&root, &tmp, &root, &tmp).unwrap().is_empty());
        assert!(!root.join(LS).exists());
        assert!(!tmp.join(ICON_STATES[0]).exists());
    }

    #[test]
    fn s25_cellular_refresh_migrates_disabled_data_and_tracks_effective_setting() {
        use oneios_fwprep::plistx::{b, dict, marshal_binary, unmarshal};
        let (stage, _guard) = super::super::tests::fixture();
        legacy_kit(&stage);
        let root = stage.join("root");
        fs::create_dir(&root).unwrap();
        let load = |conf, host| Payload::load_for_host(&stage, conf, "SM-S938B", "24C69", host).unwrap();
        let other = load("", CellularHost::Other);
        let default = load("", CellularHost::S25Ultra);
        let off = load("native-cellular=0", CellularHost::S25Ultra);
        assert!(default.native_cellular && !off.native_cellular && !other.native_cellular);
        assert_eq!(default.stamp, load("native-cellular=1", CellularHost::S25Ultra).stamp);
        assert_ne!(other.stamp, default.stamp);
        assert_ne!(default.stamp, off.stamp);
        let saved = dict([("com.apple.CommCenter", b(true)), ("com.example.unrelated", b(true))]);
        member(&root, DISABLED, &marshal_binary(&saved).unwrap());
        let flags = || unmarshal(&fs::read(root.join(DISABLED)).unwrap()).unwrap();
        other.sync_cellular_overrides(&root).unwrap();
        assert_eq!(flags(), saved);
        default.sync_cellular_overrides(&root).unwrap();
        assert_eq!(flags(), dict([("com.example.unrelated", b(true))]));
        off.sync_cellular_overrides(&root).unwrap();
        assert_eq!(flags().as_dictionary().unwrap()["com.apple.CommCenter"], b(true));
    }

    #[test]
    fn existing_guest_migration_removes_only_obsolete_cell_data_helper() {
        let (stage, _guard) = super::super::tests::fixture();
        let work = setup_work(&stage);
        let root = stage.join("ikernel-root");
        fs::create_dir(&root).unwrap();
        member(&root, LEGACY_CELL_DATA, b"obsolete helper");
        member(&root, "usr/libexec/idroid-dns", b"unrelated helper");
        let payload = Payload {
            files: Vec::new(),
            stamp: "current-runtime".into(),
            camera_zoom: false,
            cellular_host: CellularHost::Other,
            native_cellular: false,
            jailbreak: false,
            nativemetal: false,
            manifest_hash: String::new(),
            synthesized_sums: false,
        };
        member(&root, STAMP, payload.stamp.as_bytes());
        assert!(!payload.current(&root).unwrap());

        publish(work, &root, &[], &[LEGACY_CELL_DATA]).unwrap();

        assert!(!root.join(LEGACY_CELL_DATA).exists());
        assert!(payload.current(&root).unwrap());
        assert_eq!(fs::read(root.join("usr/libexec/idroid-dns")).unwrap(), b"unrelated helper");
        let repeat = setup_work(&stage);
        publish(repeat, &root, &[], &[LEGACY_CELL_DATA]).unwrap();
    }

    #[test]
    fn late_failure_restores_prior_files_and_does_not_publish_version() {
        let (stage, _guard) = super::super::tests::fixture();
        let work = setup_work(&stage);
        let tmp = work.path().join("new");
        let root = stage.join("ikernel-root");
        fs::create_dir(&root).unwrap();
        fs::write(root.join("existing"), b"old").unwrap();
        fs::write(tmp.join("existing"), b"new").unwrap();
        fs::write(tmp.join("helper"), b"new").unwrap();
        member(&root, "usr/libexec/ikernel-cell-data", b"obsolete helper");
        symlink(&stage, root.join("escape")).unwrap();
        assert!(publish(
            work,
            &root,
            &[("existing", 0o755), ("helper", 0o755), ("escape/file", 0o644), (STAMP, 0o600)],
            &["usr/libexec/ikernel-cell-data"]
        )
        .is_err());
        assert_eq!(fs::read(root.join("usr/libexec/ikernel-cell-data")).unwrap(), b"obsolete helper");
        assert_eq!(fs::read(root.join("existing")).unwrap(), b"old");
        assert!(!root.join("helper").exists());
        assert!(!root.join(STAMP).exists());
        assert!(!stage.join("file").exists());
    }

    #[test]
    fn release_marker_is_written_last_and_explicit_preferences_survive_updates() {
        let (stage, _guard) = super::super::tests::fixture();
        let work = setup_work(&stage);
        let tmp = work.path().join("new");
        let root = stage.join("ikernel-root");
        fs::create_dir(&root).unwrap();
        parent_dirs(&root, AIRPLAY_PREFS).unwrap();
        fs::write(root.join(AIRPLAY_PREFS), b"old").unwrap();
        fs::set_permissions(root.join(AIRPLAY_PREFS), Permissions::from_mode(0o640)).unwrap();
        parent_dirs(&tmp, AIRPLAY_PREFS).unwrap();
        parent_dirs(&tmp, STAMP).unwrap();
        fs::write(tmp.join(AIRPLAY_PREFS), b"merged").unwrap();
        fs::write(tmp.join(STAMP), b"installed").unwrap();
        let mut payload = Payload {
            files: Vec::new(),
            stamp: "installed".into(),
            camera_zoom: false,
            cellular_host: CellularHost::Other,
            native_cellular: false,
            jailbreak: false,
            nativemetal: false,
            manifest_hash: String::new(),
            synthesized_sums: false,
        };
        assert!(!payload.current(&root).unwrap());
        publish(work, &root, &[(AIRPLAY_PREFS, 0o600), (STAMP, 0o600)], &[]).unwrap();
        assert_eq!(fs::read(root.join(AIRPLAY_PREFS)).unwrap(), b"merged");
        assert_eq!(fs::metadata(root.join(AIRPLAY_PREFS)).unwrap().permissions().mode() & 0o777, 0o640);
        assert!(payload.current(&root).unwrap());
        payload.stamp = "upgrade".into();
        assert!(!payload.current(&root).unwrap());
    }

    #[test]
    fn only_installed_guest_inputs_invalidate_the_guest_but_all_manifest_changes_abort_an_install() {
        let (stage, _guard) = super::super::tests::fixture();
        legacy_kit(&stage);
        let runtime = stage.join("runtime");
        let load = || {
            write_runtime_sha256(&runtime, &stage.join("runtime.sha256")).unwrap();
            Payload::load(&stage, "", "SM-S928B", "24C69").unwrap()
        };
        let original = load();
        for path in ["runtime.json", "kernel/24C69/gpuaddon", "bin/xnuhost", "bin/ikernel"] {
            member(&runtime, path, b"new");
            assert_eq!(load().stamp, original.stamp);
            assert!(original.runtime_sums(&stage).unwrap_err().to_string().contains("runtime changed"));
        }
        let mut before = original.stamp;
        for path in [
            "bin/oneios-tool",
            "bin/camctl",
            "lib/guest/reims-graphics.bundle/reims-graphics",
            "lib/guest/24C69/NativeAdrenoMetal.bundle/NativeAdrenoMetal",
        ] {
            member(&runtime, path, b"new");
            let after = load().stamp;
            assert_ne!(before, after, "{path}");
            before = after;
        }
    }

    #[test]
    fn write_runtime_sha256_and_absent_sums_fallback_work_cleanly_for_treble() {
        let (stage, _guard) = super::super::tests::fixture();
        let _guest = legacy_kit(&stage);
        let sums_path = stage.join("runtime.sha256");
        fs::remove_file(&sums_path).unwrap();

        // Without runtime.sha256 (Treble / GSI stage), Payload::load synthesizes a deterministic
        // manifest over stage/runtime/ without modifying disk and still detects mid-run tampering.
        let payload = Payload::load(&stage, "", "Pixel 9 Pro", "24C69").unwrap();
        assert!(payload.synthesized_sums);
        assert!(!sums_path.exists());
        let sums = payload.runtime_sums(&stage).unwrap();
        assert!(sums.contains("  lib/guest/reims-graphics.bundle/reims-graphics\n"));

        // Modifying a runtime file after load is caught even without runtime.sha256 on disk.
        let bundle_bin = stage.join("runtime/lib/guest/reims-graphics.bundle/reims-graphics");
        let saved = fs::read(&bundle_bin).unwrap();
        fs::write(&bundle_bin, b"tampered").unwrap();
        assert!(payload.runtime_sums(&stage).unwrap_err().to_string().contains("runtime changed"));
        fs::write(&bundle_bin, &saved).unwrap();

        // write_runtime_sha256 produces the exact same manifest at mode 0600.
        let written = write_runtime_sha256(&stage.join("runtime"), &sums_path).unwrap();
        assert_eq!(written, sums);
        assert_eq!(fs::metadata(&sums_path).unwrap().permissions().mode() & 0o777, 0o600);
        let from_file = Payload::load(&stage, "", "Pixel 9 Pro", "24C69").unwrap();
        assert!(!from_file.synthesized_sums);
        assert_eq!(from_file.stamp, payload.stamp);

        // Symlinks inside runtime/ are rejected.
        symlink(stage.join("runtime/bin/ikernel"), stage.join("runtime/bad-link")).unwrap();
        assert!(compute_runtime_sha256(&stage.join("runtime")).unwrap_err().to_string().contains("symlink"));
    }
}
