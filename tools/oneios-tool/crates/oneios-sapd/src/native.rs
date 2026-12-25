//! Prepare the two read-only mounts used by one native iPhone session.
//! The image set, the live launchd cache and its original backup are inputs only.
use super::{
    kit, nac_fetch, ACTIVATION_ADDON_PATH, ACTIVATION_DYLIB, AOSKIT_REL, AOSKIT_SHA256, AOSKIT_ZLIB_REL,
    APPLEID_ADDON_PATH, APPLEID_DYLIB, APPLE_ACCOUNT_REL, FAIRPLAY_ADDON_PATH, FAIRPLAY_DYLIB, LOCATION_ADDON_PATH,
    LOCATION_DYLIB, MESCAL_DYLIB, SAPD_ASSETS_DIR, SAPD_DAEMON,
};
use anyhow::{ensure, Context, Result};
use oneios_common::{json, sha256_hex};
use oneios_ios::addon;
use oneios_tweaks::{
    macho,
    plist::{self, P},
};
use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

const LABEL: &str = "org.oneios.sapd";
const JOB: &str = "/System/Library/LaunchDaemons/org.oneios.sapd.plist";
const MARKER: &str = "oneios/enabled/sapd";
const CONF: &str = "oneios/services.d/sapd.conf";
const OVERLAY: &str = "overlay/userland/sapd";
const CACHE: &str = "System/Library/xpc/launchd.plist";
const TRUST: &str = "overlay/userland/owner-trust.json";
const BIN_LIMIT: u64 = 16 << 20;

// The on-device Anisette/ADI provider (Stream A), staged beside sapd-ios and started on 127.0.0.1:6969.
const ANISETTE_DAEMON: &str = kit::ANISETTE_DAEMON;
const ANISETTE_ADDON_PATH: &str = "addons/oneios-anisetted";
const ANISETTE_LABEL: &str = "com.oneios.anisetted";
const ANISETTE_JOB: &str = "/System/Library/LaunchDaemons/com.oneios.anisetted.plist";

// The optional AppleAuthStore compat members: OneiOS's split Apple ID / activation / location / FairPlay shims
// (injected per program by runtime/ikernel/src/proc.rs) and the Anisette provider. Each is staged when present in
// the source and cleaned from the scratch payload when absent; none is required, so older sets still prepare.
// `(payload rel under /private/var/oneios/native-sapd, addon-entry name)`.
const OPTIONAL_COMPAT: [(&str, &str); 5] = [
    (APPLEID_DYLIB, APPLEID_ADDON_PATH),
    (ACTIVATION_DYLIB, ACTIVATION_ADDON_PATH),
    (LOCATION_DYLIB, LOCATION_ADDON_PATH),
    (FAIRPLAY_DYLIB, FAIRPLAY_ADDON_PATH),
    (ANISETTE_DAEMON, ANISETTE_ADDON_PATH),
];

const OPTIONAL_NAC_ASSETS: [&str; 3] = [AOSKIT_REL, AOSKIT_ZLIB_REL, APPLE_ACCOUNT_REL];

fn is_optional_compat_addon_entry(name: &str) -> bool {
    OPTIONAL_COMPAT.iter().any(|(rel, addon_rel)| name == *addon_rel || name == format!("oneios/sapd/{rel}"))
}

fn is_optional_nac_addon_entry(name: &str) -> bool {
    OPTIONAL_NAC_ASSETS.iter().any(|rel| name == format!("oneios/sapd/{rel}"))
}

fn verify_nac_asset(rel: &str, data: &[u8]) -> Result<()> {
    if rel == AOSKIT_REL {
        ensure!(sha256_hex(data) == AOSKIT_SHA256, "{rel} SHA-256 mismatch");
    } else if rel == AOSKIT_ZLIB_REL {
        let plain = kit::inflate_zlib_bytes(data).with_context(|| format!("inflate {rel}"))?;
        ensure!(sha256_hex(&plain) == AOSKIT_SHA256, "{rel} inflated SHA-256 mismatch");
    } else if rel == APPLE_ACCOUNT_REL {
        let _ = nac_fetch::verify_appleaccount(data)?;
    }
    Ok(())
}

/// True for an optional member that must land in the guest with an execute bit (the Anisette daemon and the shim
/// dylibs under `lib/`).
fn optional_is_executable(rel: &str) -> bool {
    rel == ANISETTE_DAEMON || rel.starts_with("lib/")
}

fn read(path: &Path, limit: u64) -> Result<Vec<u8>> {
    let meta = path.symlink_metadata().with_context(|| path.display().to_string())?;
    ensure!(meta.is_file() && meta.len() <= limit, "invalid input {}", path.display());
    Ok(fs::read(path)?)
}

fn document(path: &Path) -> Result<P> {
    plist::loads(&read(path, 32 << 20)?).map_err(anyhow::Error::msg)
}

/// Builds one keep-alive launchd daemon job (mobile, background, 30 s throttle).
fn daemon_job(label: &str, program: &str, log: &str, env: &[(&str, &str)]) -> P {
    let mut job = P::dict();
    job.set("Label", P::Str(label.into()));
    job.set("ProgramArguments", P::Array(vec![P::Str(program.into())]));
    job.set("UserName", P::Str("mobile".into()));
    job.set("ProcessType", P::Str("Background".into()));
    job.set("RunAtLoad", P::Bool(true));
    job.set("KeepAlive", P::Bool(true));
    job.set("ThrottleInterval", P::Int(30));
    job.set("StandardErrorPath", P::Str(log.into()));
    if !env.is_empty() {
        let mut vars = P::dict();
        for (k, v) in env {
            vars.set(k, P::Str((*v).into()));
        }
        job.set("EnvironmentVariables", vars);
    }
    job
}

fn session_cache(root: &Path, include_sapd: bool, include_anisette: bool) -> Result<Option<Vec<u8>>> {
    if !include_sapd && !include_anisette {
        return Ok(None);
    }
    let version = document(&root.join("System/Library/CoreServices/SystemVersion.plist"))?;
    if version.get("ProductName").and_then(P::as_str) != Some("iPhone OS") {
        return Ok(None);
    }
    let disabled = root.join("private/var/db/com.apple.xpc.launchd/disabled.plist");
    let disabled_doc = if disabled.try_exists()? { Some(document(&disabled)?) } else { None };
    if include_sapd && disabled_doc.as_ref().is_some_and(|d| d.get(LABEL).is_some_and(P::truthy)) {
        return Ok(None);
    }
    let mut cache = document(&root.join(CACHE))?;
    let jobs = cache.get_mut("LaunchDaemons").filter(|p| p.is_dict()).context("missing LaunchDaemons")?;
    let has_existing_sapd =
        jobs.contains(JOB) || jobs.items().iter().any(|(_, job)| job.get("Label").and_then(P::as_str) == Some(LABEL));
    let has_existing_anisette = jobs.contains(ANISETTE_JOB)
        || jobs.items().iter().any(|(_, job)| job.get("Label").and_then(P::as_str) == Some(ANISETTE_LABEL));
    if include_sapd && has_existing_sapd {
        return Ok(None);
    }
    let mut added = false;
    // launchd supplies the bootstrap port needed by DNS. Throttle failed launches, including a busy port.
    if include_sapd {
        jobs.set(
            JOB,
            daemon_job(
                LABEL,
                "/private/var/oneios/native-sapd/sapd-ios",
                "/private/var/tmp/oneios-sapd.log",
                &[("SAPD_HOME", "/private/var/oneios/native-sapd/sapd-home")],
            ),
        );
        added = true;
    }
    // The on-device Anisette/ADI + fpdec provider on 127.0.0.1:6969.
    let anisette_disabled = disabled_doc.as_ref().is_some_and(|d| d.get(ANISETTE_LABEL).is_some_and(P::truthy));
    if include_anisette && !anisette_disabled && !has_existing_anisette {
        jobs.set(
            ANISETTE_JOB,
            daemon_job(
                ANISETTE_LABEL,
                "/private/var/oneios/native-sapd/oneios-anisetted",
                "/private/var/tmp/oneios-anisetted.log",
                &[("ONEIOS_ADI_DIR", "/private/var/oneios/adi")],
            ),
        );
        added = true;
    }
    if !added {
        return Ok(None);
    }
    Ok(Some(plist::dumps_binary(&cache).map_err(anyhow::Error::msg)?))
}

fn listed(manifest: &json::Value, path: &str, data: &[u8]) -> Result<()> {
    let entry = manifest
        .get("files")
        .and_then(json::Value::as_list)
        .and_then(|rows| rows.iter().find(|row| row.get("path").and_then(json::Value::as_str) == Some(path)))
        .with_context(|| format!("{path} absent from manifest"))?;
    ensure!(entry.get("sha256").and_then(json::Value::as_str) == Some(&sha256_hex(data)), "{path} digest mismatch");
    Ok(())
}

fn read_under(base: &Path, rel: &str, limit: u64) -> Result<Vec<u8>> {
    ensure!(
        base.symlink_metadata().with_context(|| base.display().to_string())?.is_dir(),
        "invalid directory {}",
        base.display()
    );
    let mut cur = base.to_path_buf();
    let parts: Vec<_> = Path::new(rel).components().collect();
    for (idx, part) in parts.iter().enumerate() {
        cur.push(part);
        let meta = cur.symlink_metadata().with_context(|| cur.display().to_string())?;
        if idx + 1 < parts.len() {
            ensure!(meta.is_dir(), "invalid subdirectory {}", cur.display());
        } else {
            ensure!(meta.is_file() && meta.len() <= limit, "invalid input {}", cur.display());
        }
    }
    Ok(fs::read(&cur)?)
}

/// A payload member: a kit asset by its recorded size and hash, else one of sapd's iOS binaries.
fn verify_member(rel: &str, data: &[u8], assets: &[kit::Asset], trust: Option<&json::Value>) -> Result<()> {
    if let Some(asset) = assets.iter().find(|a| rel == format!("{SAPD_ASSETS_DIR}/{}", a.name)) {
        return kit::check_asset(asset, data.len() as u64, &sha256_hex(data));
    }
    verify_binary(rel, data, trust)
}

fn verify_binary(rel: &str, data: &[u8], trust: Option<&json::Value>) -> Result<()> {
    let kind: u32 = if rel == SAPD_DAEMON || rel == ANISETTE_DAEMON { 2 } else { 6 };
    let slices = macho::describe(data).map_err(anyhow::Error::msg)?;
    ensure!(data.get(12..16) == Some(&kind.to_le_bytes()) && slices.len() == 1, "wrong Mach-O type for {rel}");
    let slice = &slices[0];
    ensure!(
        matches!(slice.arch.as_str(), "arm64" | "arm64e") && slice.platform.as_deref() == Some("ios"),
        "wrong platform for {rel}"
    );
    if let Some(trust) = trust {
        let hashes = trust.get("cdhashes").and_then(json::Value::as_list).context("missing owner trust")?;
        ensure!(
            hashes.iter().filter_map(json::Value::as_str).any(|h| h.eq_ignore_ascii_case(&slice.cdhash)),
            "untrusted {rel}"
        );
    }
    Ok(())
}

fn supplement_from_runtime(
    image: &Path,
    runtime_dir: Option<&Path>,
    payload: &mut BTreeMap<String, Vec<u8>>,
) -> Result<bool> {
    let Some(runtime) = runtime_dir else { return Ok(false) };
    if OPTIONAL_COMPAT.iter().all(|(rel, _)| payload.contains_key(*rel)) {
        return Ok(false);
    }
    let build = json::load(image.join("manifest.json"))
        .ok()
        .and_then(|m| m.get("build").and_then(json::Value::as_str).map(str::to_owned));
    let mut candidates = Vec::new();
    if let Some(build) = build {
        if !build.is_empty() && build.bytes().all(|b| b.is_ascii_alphanumeric()) {
            candidates.push(runtime.join("kernel").join(build).join("gpuaddon"));
        }
    }
    candidates.push(runtime.join("kernel/gpuaddon"));
    let Some(addon_path) = candidates.into_iter().find(|p| p.is_file()) else {
        return Ok(false);
    };
    let blob = read(&addon_path, addon::ADDON_MAX as u64)?;
    let mut added_anisette = false;
    for (name, _, data) in addon::read_selected(&blob, |name, size| {
        if !is_optional_compat_addon_entry(name) {
            return Ok(false);
        }
        ensure!(size <= BIN_LIMIT, "{name} too large");
        Ok(true)
    })? {
        for (rel, addon_rel) in OPTIONAL_COMPAT {
            if !payload.contains_key(rel) && (name == addon_rel || name == format!("oneios/sapd/{rel}")) {
                verify_binary(rel, &data, None)?;
                if rel == ANISETTE_DAEMON {
                    added_anisette = true;
                }
                payload.insert(rel.to_owned(), data);
                break;
            }
        }
    }
    Ok(added_anisette)
}

// Only fixed names reach disk. Do not expand Metal, camera, auth or other service records.
#[cfg(test)]
fn prepare(
    image: &Path,
    root: &Path,
    out: &Path,
    kit_dir: Option<&Path>,
    assets: &[kit::Asset],
) -> Result<&'static str> {
    prepare_with_runtime(image, root, out, kit_dir, None, assets)
}

fn prepare_with_runtime(
    image: &Path,
    root: &Path,
    out: &Path,
    kit_dir: Option<&Path>,
    runtime_dir: Option<&Path>,
    assets: &[kit::Asset],
) -> Result<&'static str> {
    let mut wanted = BTreeMap::from([(SAPD_DAEMON.to_owned(), BIN_LIMIT), (MESCAL_DYLIB.to_owned(), BIN_LIMIT)]);
    for asset in assets {
        wanted.insert(format!("{SAPD_ASSETS_DIR}/{}", asset.name), asset.size);
    }
    let mut files = BTreeMap::new();
    let addon_path = image.join("kernel.kc.gpuaddon");
    if addon_path.try_exists()? {
        let blob = read(&addon_path, addon::ADDON_MAX as u64)?;
        for (name, _, data) in addon::read_selected(&blob, |name, size| {
            let limit = match name {
                CONF | MARKER => 4096,
                _ if is_optional_compat_addon_entry(name) => BIN_LIMIT,
                _ if is_optional_nac_addon_entry(name) => BIN_LIMIT,
                _ => match name.strip_prefix("oneios/sapd/").and_then(|key| wanted.get(key)) {
                    Some(limit) => *limit,
                    None => return Ok(false),
                },
            };
            ensure!(size <= limit, "{name} too large");
            Ok(true)
        })? {
            files.insert(name, data);
        }
    }
    let sidecar = !files.is_empty();
    let overlay = image.join(OVERLAY);
    let overlay_enabled = !sidecar && overlay.join(MARKER).try_exists()?;
    // --disable-sapd leaves the configuration without its marker in either the sidecar or the overlay.
    // A separately downloaded kit must never undo that choice.
    let sidecar_disabled = sidecar && !files.contains_key(MARKER);
    let overlay_disabled = !sidecar && !overlay_enabled && overlay.join(CONF).try_exists()?;
    if sidecar_disabled || overlay_disabled {
        return Ok("off (no enabled service)");
    }
    let kit_ready = kit_dir.is_some_and(|dir| dir.join(SAPD_DAEMON).is_file());
    let sidecar_has_anisette = sidecar
        && (files.contains_key(ANISETTE_ADDON_PATH) || files.contains_key(&format!("oneios/sapd/{ANISETTE_DAEMON}")));
    let overlay_has_anisette =
        overlay_enabled && overlay.join(format!("oneios/sapd/{ANISETTE_DAEMON}")).try_exists()?;
    let kit_has_anisette = kit_dir.is_some_and(|dir| dir.join(ANISETTE_DAEMON).is_file());
    // Use the staged /data/sapd-kit when the image carries no SAPD payload, OR when the staged kit provides
    // oneios-anisetted (and updated Apple ID compat shims) that an older image add-on/overlay lacks (issue #563).
    let use_kit = kit_ready
        && ((!sidecar && !overlay_enabled) || (kit_has_anisette && !sidecar_has_anisette && !overlay_has_anisette));
    let mut payload = BTreeMap::new();
    let source = if !sidecar && !overlay_enabled && !use_kit {
        // Even before sapd-kit is fetched, start oneios-anisetted + Apple ID/FairPlay compat shims directly from
        // the staged runtime's kernel/gpuaddon so Apple ID works out of the box on runtime update.
        let added_anisette = supplement_from_runtime(image, runtime_dir, &mut payload)?;
        if !added_anisette {
            return Ok("off (no enabled service)");
        }
        "ready (runtime anisette)"
    } else if use_kit {
        let dir = kit_dir.expect("checked above");
        for (rel, limit) in wanted {
            let data = read_under(dir, &rel, limit)?;
            verify_member(&rel, &data, assets, None)?;
            payload.insert(rel, data);
        }
        // Optional AppleAuthStore shims + Anisette provider: staged when the kit carries them, verified like any
        // other guest binary. Never required, so a kit without them still prepares.
        for (rel, _) in OPTIONAL_COMPAT {
            if dir.join(rel).try_exists()? {
                let data = read_under(dir, rel, BIN_LIMIT)?;
                verify_binary(rel, &data, None)?;
                payload.insert(rel.to_owned(), data);
            }
        }
        // Absinthe/NAC whitebox slices (iCloud qualify handshake): staged and SHA-256 verified when present.
        for rel in OPTIONAL_NAC_ASSETS {
            if dir.join(rel).try_exists()? {
                let data = read_under(dir, rel, BIN_LIMIT)?;
                verify_nac_asset(rel, &data)?;
                payload.insert(rel.to_owned(), data);
            }
        }
        "ready (staged kit)"
    } else {
        let manifest = json::load(image.join("manifest.json"))?;
        let trust = if sidecar {
            let data = read(&image.join(TRUST), 8 << 20)?;
            listed(&manifest, TRUST, &data)?;
            Some(json::parse(std::str::from_utf8(&data)?).map_err(anyhow::Error::msg)?)
        } else {
            for (name, limit) in [(MARKER, 0), (CONF, 4096)] {
                let data = read(&overlay.join(name), limit)?;
                listed(&manifest, &format!("{OVERLAY}/{name}"), &data)?;
                files.insert(name.into(), data);
            }
            None
        };
        ensure!(files.get(CONF).is_some_and(|data| !data.is_empty()), "missing sapd.conf");
        for (rel, limit) in wanted {
            let name = format!("oneios/sapd/{rel}");
            let data = if sidecar {
                files.remove(&name).with_context(|| format!("missing {name}"))?
            } else {
                let data = read(&overlay.join(&name), limit)?;
                listed(&manifest, &format!("{OVERLAY}/{name}"), &data)?;
                data
            };
            verify_member(&rel, &data, assets, trust.as_ref())?;
            payload.insert(rel, data);
        }
        for (rel, addon_rel) in OPTIONAL_COMPAT {
            let sapd_rel = format!("oneios/sapd/{rel}");
            let opt_data = if sidecar {
                files.remove(addon_rel).or_else(|| files.remove(&sapd_rel))
            } else if overlay.join(&sapd_rel).try_exists()? {
                let data = read(&overlay.join(&sapd_rel), BIN_LIMIT)?;
                listed(&manifest, &format!("{OVERLAY}/{sapd_rel}"), &data)?;
                Some(data)
            } else {
                None
            };
            if let Some(data) = opt_data {
                verify_binary(rel, &data, trust.as_ref())?;
                payload.insert(rel.to_owned(), data);
            }
        }
        for rel in OPTIONAL_NAC_ASSETS {
            let sapd_rel = format!("oneios/sapd/{rel}");
            let opt_data = if sidecar {
                files.remove(&sapd_rel)
            } else if overlay.join(&sapd_rel).try_exists()? {
                let data = read(&overlay.join(&sapd_rel), BIN_LIMIT)?;
                listed(&manifest, &format!("{OVERLAY}/{sapd_rel}"), &data)?;
                Some(data)
            } else {
                None
            };
            if let Some(data) = opt_data {
                verify_nac_asset(rel, &data)?;
                payload.insert(rel.to_owned(), data);
            }
        }
        if sidecar {
            "ready (image add-on)"
        } else {
            "ready (image overlay)"
        }
    };
    let _ = supplement_from_runtime(image, runtime_dir, &mut payload)?;
    let has_sapd = payload.contains_key(SAPD_DAEMON);
    let has_anisette = payload.contains_key(ANISETTE_DAEMON);
    let Some(cache) = session_cache(root, has_sapd, has_anisette)? else {
        return Ok("off (unsupported root or existing job policy)");
    };
    // The caller mounts only after a successful ready response. Never activate a previous session on error. Remove any
    // optional shim or stale daemon left from a previous session that no longer stages it.
    if !has_sapd {
        for rel in [SAPD_DAEMON, MESCAL_DYLIB] {
            let stale = out.join(format!("payload/{rel}"));
            if stale.try_exists()? {
                fs::remove_file(stale)?;
            }
        }
    }
    for (rel, _) in OPTIONAL_COMPAT {
        if !payload.contains_key(rel) {
            let stale = out.join(format!("payload/{rel}"));
            if stale.try_exists()? {
                fs::remove_file(stale)?;
            }
        }
    }
    for rel in OPTIONAL_NAC_ASSETS {
        if !payload.contains_key(rel) {
            let stale = out.join(format!("payload/{rel}"));
            if stale.try_exists()? {
                fs::remove_file(stale)?;
            }
        }
    }
    for (rel, data) in payload {
        let mode =
            if rel == SAPD_DAEMON || rel == MESCAL_DYLIB || optional_is_executable(&rel) { 0o755 } else { 0o644 };
        install(out, &format!("payload/{rel}"), &data, mode)?;
    }
    install(out, "launchd.plist", &cache, 0o644)?;
    Ok(source)
}

fn install(out: &Path, rel: &str, data: &[u8], mode: u32) -> Result<()> {
    let mut dir = out.to_path_buf();
    fs::create_dir_all(out)?;
    ensure!(dir.symlink_metadata()?.is_dir(), "invalid output directory");
    for part in Path::new(rel).parent().unwrap().components() {
        dir.push(part);
        if !dir.try_exists()? {
            fs::create_dir(&dir)?;
        }
        ensure!(dir.symlink_metadata()?.is_dir(), "invalid output subdirectory");
        // The switch uses umask 077. Only the payload is mounted into the guest.
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o755))?;
    }
    let path = out.join(rel);
    if let Ok(meta) = path.symlink_metadata() {
        ensure!(meta.is_file(), "invalid destination {rel}");
        if meta.len() == data.len() as u64 && meta.permissions().mode() & 0o7777 == mode && fs::read(&path)? == data {
            return Ok(());
        }
    }
    let tmp = dir.join(format!(".native-{}", std::process::id()));
    let mut file = fs::File::create_new(&tmp)?;
    file.write_all(data)?;
    file.set_permissions(fs::Permissions::from_mode(mode))?;
    fs::rename(tmp, path)?;
    Ok(())
}

pub fn main(args: &[String]) -> i32 {
    let (mut image, mut root, mut out, mut kit_dir, mut runtime_dir) = (None, None, None, None, None);
    let mut i = 0;
    while i < args.len() {
        let Some(value) = args.get(i + 1) else { return usage() };
        match args[i].as_str() {
            "--image" => image = Some(Path::new(value)),
            "--root" => root = Some(Path::new(value)),
            "--out" => out = Some(Path::new(value)),
            "--kit" => kit_dir = Some(Path::new(value)),
            "--runtime" => runtime_dir = Some(Path::new(value)),
            _ => return usage(),
        }
        i += 2;
    }
    let (Some(image), Some(root), Some(out)) = (image, root, out) else { return usage() };
    match prepare_with_runtime(image, root, out, kit_dir, runtime_dir, &kit::ASSETS) {
        Ok(state) => {
            println!("sapd-native: {state}");
            0
        }
        Err(e) => {
            eprintln!("sapd-native: {e:#}");
            1
        }
    }
}

fn usage() -> i32 {
    eprintln!(
        "usage: oneios-tool sapd native --image IMAGE --root IKERNEL_ROOT --out SCRATCH_DIR [--kit KIT_DIR] [--runtime RUNTIME_DIR]"
    );
    2
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::signed_manager;
    use std::os::unix::fs::{symlink, MetadataExt};
    use std::path::PathBuf;

    const ASSET: kit::Asset = kit::Asset {
        name: "sample",
        path: "",
        size: 3,
        sha256: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
    };

    fn fixture(case: &str) -> (PathBuf, Vec<addon::AddonFile>) {
        let dir = std::env::temp_dir().join(format!("sapd-native-{case}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("System/Library/CoreServices")).unwrap();
        fs::create_dir_all(dir.join("System/Library/xpc")).unwrap();
        fs::create_dir_all(dir.join("overlay/userland")).unwrap();
        fs::write(
            dir.join("System/Library/CoreServices/SystemVersion.plist"),
            b"<plist><dict><key>ProductName</key><string>iPhone OS</string></dict></plist>",
        )
        .unwrap();
        fs::write(
            dir.join(CACHE),
            b"<plist><dict><key>LaunchDaemons</key><dict><key>stock</key><true/></dict></dict></plist>",
        )
        .unwrap();
        let mut lib = signed_manager();
        lib[12..16].copy_from_slice(&6u32.to_le_bytes());
        let mut files = vec![
            (MARKER.into(), 0o644, Vec::new()),
            (CONF.into(), 0o644, b"keepalive=1".to_vec()),
            (format!("oneios/sapd/{SAPD_DAEMON}"), 0o755, signed_manager()),
            (format!("oneios/sapd/{MESCAL_DYLIB}"), 0o755, lib),
            (format!("oneios/sapd/{SAPD_ASSETS_DIR}/sample"), 0o644, b"abc".to_vec()),
            // A decoy that is neither a wanted member nor an optional compat shim: it must never be staged.
            ("oneios/sapd/lib/libunrelated.dylib".into(), 0o755, b"unrelated".to_vec()),
        ];
        let hash = &macho::describe(&files[2].2).unwrap()[0].cdhash;
        files.push((TRUST.into(), 0o644, format!(r#"{{"cdhashes":["{hash}"]}}"#).into_bytes()));
        let mut entries = vec![];
        for (key, _, data) in &files {
            let rel = if key == TRUST { TRUST.to_owned() } else { format!("{OVERLAY}/{key}") };
            fs::create_dir_all(dir.join(&rel).parent().unwrap()).unwrap();
            fs::write(dir.join(&rel), data).unwrap();
            entries.push(format!(r#"{{"path":"{rel}","sha256":"{}"}}"#, sha256_hex(data)));
        }
        fs::write(dir.join("manifest.json"), format!(r#"{{"files":[{}]}}"#, entries.join(","))).unwrap();
        files.pop();
        (dir, files)
    }

    #[test]
    fn sidecar_and_overlay_stage_only_the_service_and_preserve_the_stock_cache() {
        let (dir, files) = fixture("enabled");
        let orig = fs::read(dir.join(CACHE)).unwrap();
        let out = dir.join("out");
        assert_eq!(prepare(&dir, &dir, &out, None, &[ASSET]).unwrap(), "ready (image overlay)");
        let bin = out.join("payload/sapd-ios");
        let ino = bin.metadata().unwrap().ino();
        fs::write(dir.join("kernel.kc.gpuaddon"), addon::pack(&files).unwrap()).unwrap();
        fs::set_permissions(out.join("payload"), fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(prepare(&dir, &dir, &out, None, &[ASSET]).unwrap(), "ready (image add-on)");
        assert_eq!(bin.metadata().unwrap().ino(), ino);
        assert_eq!(out.join("payload").metadata().unwrap().mode() & 0o777, 0o755);
        assert!(!out.join("payload/lib/libunrelated.dylib").exists());
        let cache = document(&out.join("launchd.plist")).unwrap();
        let jobs = cache.get("LaunchDaemons").unwrap();
        assert!(jobs.get("stock").unwrap().truthy());
        assert_eq!(jobs.items().len(), 2);
        let job = jobs.get(JOB).unwrap();
        assert_eq!(job.get("Label").unwrap().as_str(), Some(LABEL));
        assert!(job.get("RunAtLoad").unwrap().truthy());
        assert!(job.get("KeepAlive").unwrap().truthy());
        assert_eq!(fs::read(dir.join(CACHE)).unwrap(), orig);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn stages_verified_appleid_dylib_when_present() {
        let (dir, mut files) = fixture("appleid");
        let appleid = files[3].2.clone();
        files.push((format!("oneios/sapd/{APPLEID_DYLIB}"), 0o755, appleid));
        fs::write(dir.join("kernel.kc.gpuaddon"), addon::pack(&files).unwrap()).unwrap();
        let out = dir.join("out");
        assert_eq!(prepare(&dir, &dir, &out, None, &[ASSET]).unwrap(), "ready (image add-on)");
        assert!(out.join("payload/lib/liboneios-appleid.dylib").is_file());
        assert_eq!(out.join("payload/lib/liboneios-appleid.dylib").metadata().unwrap().mode() & 0o777, 0o755);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn disabled_or_broken_sidecar_never_falls_back_to_an_enabled_overlay() {
        let (dir, mut files) = fixture("disabled");
        let out = dir.join("out");
        let sidecar = dir.join("kernel.kc.gpuaddon");
        fs::write(&sidecar, addon::pack(&files[1..]).unwrap()).unwrap();
        assert!(prepare(&dir, &dir, &out, None, &[ASSET]).unwrap().starts_with("off"));
        files[4].2[0] = b'd';
        fs::write(&sidecar, addon::pack(&files).unwrap()).unwrap();
        assert!(prepare(&dir, &dir, &out, None, &[ASSET]).unwrap_err().to_string().contains("SHA-256"));
        files[4].2[0] = b'a';
        fs::write(&sidecar, addon::pack(&files).unwrap()).unwrap();
        fs::write(dir.join(TRUST), b"{}").unwrap();
        assert!(prepare(&dir, &dir, &out, None, &[ASSET]).unwrap_err().to_string().contains("digest mismatch"));
        assert!(!out.exists());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn honors_disabled_jobs_and_excludes_watch_and_output_links() {
        let (dir, _) = fixture("policy");
        let db = dir.join("private/var/db/com.apple.xpc.launchd");
        fs::create_dir_all(&db).unwrap();
        let disabled = db.join("disabled.plist");
        fs::write(&disabled, b"<plist><dict><key>org.oneios.sapd</key><true/></dict></plist>").unwrap();
        let out = dir.join("out");
        assert!(prepare(&dir, &dir, &out, None, &[ASSET]).unwrap().starts_with("off"));
        fs::remove_file(disabled).unwrap();
        fs::create_dir(&out).unwrap();
        symlink(&dir, out.join("payload")).unwrap();
        assert!(prepare(&dir, &dir, &out, None, &[ASSET]).is_err());
        assert!(!dir.join(SAPD_DAEMON).exists());
        fs::write(
            dir.join("System/Library/CoreServices/SystemVersion.plist"),
            b"<plist><dict><key>ProductName</key><string>Watch OS</string></dict></plist>",
        )
        .unwrap();
        assert!(prepare(&dir, &dir, &out, None, &[ASSET]).unwrap().starts_with("off"));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn staged_kit_fallback_supports_24c69_ikernel_sets_without_overriding_disabled_sidecar() {
        let (dir, files) = fixture("kit-24c69");
        // iKernel-only 24C69 set without kernel.kc.gpuaddon or overlay/userland/sapd.
        fs::remove_dir_all(dir.join("overlay/userland/sapd")).unwrap();
        fs::write(
            dir.join("System/Library/CoreServices/SystemVersion.plist"),
            b"<plist><dict><key>ProductName</key><string>iPhone OS</string><key>ProductBuildVersion</key><string>24C69</string></dict></plist>",
        )
        .unwrap();
        let kit_dir = dir.join("sapd-kit");
        fs::create_dir_all(kit_dir.join("lib")).unwrap();
        fs::create_dir_all(kit_dir.join(SAPD_ASSETS_DIR)).unwrap();
        fs::write(kit_dir.join(SAPD_DAEMON), &files[2].2).unwrap();
        fs::write(kit_dir.join(MESCAL_DYLIB), &files[3].2).unwrap();
        fs::write(kit_dir.join(SAPD_ASSETS_DIR).join("sample"), &files[4].2).unwrap();

        let out = dir.join("out");
        assert_eq!(prepare(&dir, &dir, &out, Some(&kit_dir), &[ASSET]).unwrap(), "ready (staged kit)");
        assert!(out.join("payload/sapd-ios").is_file());
        assert!(out.join("payload/lib/libhakios-mescal.dylib").is_file());
        assert!(out.join("launchd.plist").is_file());

        // A disabled SAPD sidecar (--disable-sapd) must never fall back to the staged kit folder.
        let sidecar = dir.join("kernel.kc.gpuaddon");
        fs::write(&sidecar, addon::pack(&files[1..]).unwrap()).unwrap();
        assert!(prepare(&dir, &dir, &out, Some(&kit_dir), &[ASSET]).unwrap().starts_with("off"));
        fs::remove_file(&sidecar).unwrap();

        // The same --disable-sapd choice can be stored in the image overlay.
        let conf = dir.join(OVERLAY).join(CONF);
        fs::create_dir_all(conf.parent().unwrap()).unwrap();
        fs::write(&conf, b"configuration without an enable marker").unwrap();
        assert!(prepare(&dir, &dir, &out, Some(&kit_dir), &[ASSET]).unwrap().starts_with("off"));
        fs::remove_file(conf).unwrap();

        // Symlinks inside the kit folder are rejected.
        let bad_kit = dir.join("bad-kit");
        fs::create_dir_all(&bad_kit).unwrap();
        fs::write(bad_kit.join(SAPD_DAEMON), &files[2].2).unwrap();
        symlink(kit_dir.join("lib"), bad_kit.join("lib")).unwrap();
        assert!(prepare(&dir, &dir, &dir.join("out-bad"), Some(&bad_kit), &[ASSET]).is_err());

        // Corrupted Apple asset in the kit folder is rejected.
        fs::write(kit_dir.join(SAPD_ASSETS_DIR).join("sample"), b"xyz").unwrap();
        assert!(prepare(&dir, &dir, &dir.join("out-corrupt"), Some(&kit_dir), &[ASSET])
            .unwrap_err()
            .to_string()
            .contains("SHA-256"));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn staged_kit_stages_verified_compat_shims_and_anisette_then_cleans_them_when_absent() {
        let (dir, files) = fixture("compat-kit");
        fs::remove_dir_all(dir.join("overlay/userland/sapd")).unwrap();
        let kit_dir = dir.join("sapd-kit");
        fs::create_dir_all(kit_dir.join("lib")).unwrap();
        fs::create_dir_all(kit_dir.join(SAPD_ASSETS_DIR)).unwrap();
        fs::write(kit_dir.join(SAPD_DAEMON), &files[2].2).unwrap(); // kind-2 exe
        fs::write(kit_dir.join(MESCAL_DYLIB), &files[3].2).unwrap(); // kind-6 dylib
        fs::write(kit_dir.join(APPLEID_DYLIB), &files[3].2).unwrap();
        fs::write(kit_dir.join(ACTIVATION_DYLIB), &files[3].2).unwrap();
        fs::write(kit_dir.join(LOCATION_DYLIB), &files[3].2).unwrap();
        fs::write(kit_dir.join(FAIRPLAY_DYLIB), &files[3].2).unwrap();
        fs::write(kit_dir.join(ANISETTE_DAEMON), &files[2].2).unwrap(); // the daemon is a kind-2 exe
        fs::write(kit_dir.join(SAPD_ASSETS_DIR).join("sample"), &files[4].2).unwrap();

        let out = dir.join("out");
        assert_eq!(prepare(&dir, &dir, &out, Some(&kit_dir), &[ASSET]).unwrap(), "ready (staged kit)");
        for shim in [
            "liboneios-appleid.dylib",
            "liboneios-activation.dylib",
            "liboneios-location.dylib",
            "liboneios-fairplay.dylib",
        ] {
            let p = out.join(format!("payload/lib/{shim}"));
            assert!(p.is_file(), "{shim} staged");
            assert_eq!(p.metadata().unwrap().mode() & 0o777, 0o755, "{shim} executable");
        }
        let daemon = out.join("payload/oneios-anisetted");
        assert!(daemon.is_file() && daemon.metadata().unwrap().mode() & 0o777 == 0o755);
        // The native session cache carries the Anisette launchd job when the daemon is staged.
        let cache = document(&out.join("launchd.plist")).unwrap();
        let jobs = cache.get("LaunchDaemons").unwrap();
        assert_eq!(jobs.get(ANISETTE_JOB).unwrap().get("Label").unwrap().as_str(), Some(ANISETTE_LABEL));

        // Removing the shims from the kit cleans the previously staged copies and drops the Anisette job.
        for rel in [APPLEID_DYLIB, ACTIVATION_DYLIB, LOCATION_DYLIB, FAIRPLAY_DYLIB, ANISETTE_DAEMON] {
            fs::remove_file(kit_dir.join(rel)).unwrap();
        }
        assert_eq!(prepare(&dir, &dir, &out, Some(&kit_dir), &[ASSET]).unwrap(), "ready (staged kit)");
        assert!(out.join("payload/lib/libhakios-mescal.dylib").is_file());
        assert!(!out.join("payload/lib/liboneios-appleid.dylib").exists());
        assert!(!out.join("payload/oneios-anisetted").exists());
        let cache = document(&out.join("launchd.plist")).unwrap();
        assert!(cache.get("LaunchDaemons").unwrap().get(ANISETTE_JOB).is_none());

        // A corrupt compat shim is rejected (not valid Mach-O).
        fs::write(kit_dir.join(APPLEID_DYLIB), b"not-a-macho").unwrap();
        assert!(prepare(&dir, &dir, &dir.join("out-bad-compat"), Some(&kit_dir), &[ASSET]).is_err());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn staged_kit_with_anisette_upgrades_older_image_addon_without_overriding_disable() {
        let (dir, mut files) = fixture("kit-upgrade-addon");
        let sidecar = dir.join("kernel.kc.gpuaddon");
        // Image has an older pre-v0.1.115 enabled SAPD add-on (no oneios-anisetted).
        fs::write(&sidecar, addon::pack(&files).unwrap()).unwrap();

        let kit_dir = dir.join("sapd-kit");
        fs::create_dir_all(kit_dir.join("lib")).unwrap();
        fs::create_dir_all(kit_dir.join(SAPD_ASSETS_DIR)).unwrap();
        fs::write(kit_dir.join(SAPD_DAEMON), &files[2].2).unwrap();
        fs::write(kit_dir.join(MESCAL_DYLIB), &files[3].2).unwrap();
        fs::write(kit_dir.join(APPLEID_DYLIB), &files[3].2).unwrap();
        fs::write(kit_dir.join(ANISETTE_DAEMON), &files[2].2).unwrap();
        fs::write(kit_dir.join(SAPD_ASSETS_DIR).join("sample"), &files[4].2).unwrap();

        let out = dir.join("out");
        assert_eq!(prepare(&dir, &dir, &out, Some(&kit_dir), &[ASSET]).unwrap(), "ready (staged kit)");
        assert!(out.join("payload/oneios-anisetted").is_file());
        assert!(out.join("payload/lib/liboneios-appleid.dylib").is_file());
        let cache = document(&out.join("launchd.plist")).unwrap();
        assert!(cache.get("LaunchDaemons").unwrap().get(ANISETTE_JOB).is_some());

        // When the image add-on itself already carries oneios-anisetted, keep using the image add-on.
        files.push((format!("oneios/sapd/{ANISETTE_DAEMON}"), 0o755, files[2].2.clone()));
        fs::write(&sidecar, addon::pack(&files).unwrap()).unwrap();
        assert_eq!(prepare(&dir, &dir, &out, Some(&kit_dir), &[ASSET]).unwrap(), "ready (image add-on)");

        // An explicit --disable-sapd sidecar (missing MARKER) is still honored even with a newer staged kit.
        fs::write(&sidecar, addon::pack(&files[1..]).unwrap()).unwrap();
        assert!(prepare(&dir, &dir, &out, Some(&kit_dir), &[ASSET]).unwrap().starts_with("off"));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn runtime_addon_supplements_missing_anisette_for_stale_staged_kit() {
        let (dir, files) = fixture("runtime-supplement-anisette");
        fs::remove_dir_all(dir.join("overlay/userland/sapd")).unwrap();
        // Stale pre-v0.1.115 staged kit: has sapd-ios + Mescal + assets, NO oneios-anisetted or compat shims.
        let kit_dir = dir.join("sapd-kit");
        fs::create_dir_all(kit_dir.join("lib")).unwrap();
        fs::create_dir_all(kit_dir.join(SAPD_ASSETS_DIR)).unwrap();
        fs::write(kit_dir.join(SAPD_DAEMON), &files[2].2).unwrap();
        fs::write(kit_dir.join(MESCAL_DYLIB), &files[3].2).unwrap();
        fs::write(kit_dir.join(SAPD_ASSETS_DIR).join("sample"), &files[4].2).unwrap();

        // New runtime package carries addons/oneios-anisetted + addons/liboneios-appleid.dylib in kernel/gpuaddon.
        let runtime_dir = dir.join("runtime");
        fs::create_dir_all(runtime_dir.join("kernel")).unwrap();
        let rt_addon = vec![
            (ANISETTE_ADDON_PATH.to_owned(), 0o755, files[2].2.clone()),
            (APPLEID_ADDON_PATH.to_owned(), 0o755, files[3].2.clone()),
        ];
        fs::write(runtime_dir.join("kernel/gpuaddon"), addon::pack(&rt_addon).unwrap()).unwrap();

        let out = dir.join("out");
        assert_eq!(
            prepare_with_runtime(&dir, &dir, &out, Some(&kit_dir), Some(&runtime_dir), &[ASSET]).unwrap(),
            "ready (staged kit)"
        );
        assert!(out.join("payload/oneios-anisetted").is_file());
        assert!(out.join("payload/lib/liboneios-appleid.dylib").is_file());
        let cache = document(&out.join("launchd.plist")).unwrap();
        assert!(cache.get("LaunchDaemons").unwrap().get(ANISETTE_JOB).is_some());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn runtime_addon_starts_anisette_and_compat_shims_even_without_sapd_kit() {
        let (dir, files) = fixture("runtime-only-anisette");
        fs::remove_dir_all(dir.join("overlay/userland/sapd")).unwrap();
        let runtime_dir = dir.join("runtime");
        fs::create_dir_all(runtime_dir.join("kernel")).unwrap();
        let rt_addon = vec![
            (ANISETTE_ADDON_PATH.to_owned(), 0o755, files[2].2.clone()),
            (APPLEID_ADDON_PATH.to_owned(), 0o755, files[3].2.clone()),
            (FAIRPLAY_ADDON_PATH.to_owned(), 0o755, files[3].2.clone()),
        ];
        fs::write(runtime_dir.join("kernel/gpuaddon"), addon::pack(&rt_addon).unwrap()).unwrap();

        let out = dir.join("out");
        assert_eq!(
            prepare_with_runtime(&dir, &dir, &out, None, Some(&runtime_dir), &[ASSET]).unwrap(),
            "ready (runtime anisette)"
        );
        assert!(out.join("payload/oneios-anisetted").is_file());
        assert!(out.join("payload/lib/liboneios-appleid.dylib").is_file());
        assert!(out.join("payload/lib/liboneios-fairplay.dylib").is_file());
        assert!(!out.join("payload/sapd-ios").exists());
        let cache = document(&out.join("launchd.plist")).unwrap();
        let daemons = cache.get("LaunchDaemons").unwrap();
        assert!(daemons.get(JOB).is_none());
        assert!(daemons.get(ANISETTE_JOB).is_some());
        fs::remove_dir_all(dir).unwrap();
    }
}
