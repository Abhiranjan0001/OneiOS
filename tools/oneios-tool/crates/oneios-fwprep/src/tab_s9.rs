// SPDX-License-Identifier: GPL-3.0-or-later

//! Install only the signed guest services supplied by the X710 runtime. The
//! switch has already checked the runtime manifest. No IPSW or APFS edits.

use crate::flags::FlagSet;
use crate::launchd::tablet_dns_cache;
use crate::plistx::{marshal_xml_indent, str_field, unmarshal};
use crate::util::{chmod, errorf, path_err, read_file, write_file_atomic, Error, Result};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

const CACHE: &str = "System/Library/xpc/launchd.plist";
const IDENTITY: &str = "System/Library/Caches/idroid/identity";
const DRIVER: &str = "Library/Audio/Plug-Ins/HAL/iDroidAudio.driver";
const DNS: &str = "usr/libexec/idroid-dns";

pub(crate) fn services_cmd(args: &[String]) -> Result<()> {
    let mut flags = FlagSet::new("tab-s9-services");
    flags.string("root", "", "prepared iPad17,3 guest root");
    flags.string("guest", "", "runtime TabS9Services.bundle");
    flags.bool("camera", false, "install the experimental J820 camera provider");
    flags.bool("restore-camera", false, "restore the pre-test camera configuration");
    flags.string("camera-inventory", "", "camctl --backend hal inventory output, required by -camera");
    flags.bool("check", false, "validate without writing");
    flags.parse(args)?;
    let root = flags.get_str("root");
    let guest = flags.get_str("guest");
    if root.is_empty() || guest.is_empty() || flags.narg() != 0 {
        return Err(Error::Usage);
    }
    let install = flags.get_bool("camera");
    let restore = flags.get_bool("restore-camera");
    if install && restore {
        return Err(Error::Usage);
    }
    if install || restore {
        check_identity(Path::new(&root))?;
        let file = flags.get_str("camera-inventory");
        let inventory = if file.is_empty() {
            None
        } else {
            Some(fs::read_to_string(&file).map_err(path_err("read", Path::new(&file)))?)
        };
        let (root, guest) = (Path::new(&root), Path::new(&guest));
        return camera(root, guest, inventory.as_deref(), restore, flags.get_bool("check"));
    }
    sync(Path::new(&root), Path::new(&guest), flags.get_bool("check"))
}

// All suffixes are fixed by this module. Never follow a guest symlink into the
// Android host. The caller has exclusive use of the offline root.
fn checked_file(base: &Path, suffix: &str) -> Result<PathBuf> {
    let mut at = base.to_path_buf();
    let file = base.join(suffix);
    for part in Path::new(suffix) {
        match fs::symlink_metadata(&at) {
            Ok(meta) if meta.is_dir() => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound && at != base => return Ok(file),
            _ => return Err(errorf!("expected a directory at {}", at.display())),
        }
        at.push(part);
    }
    match fs::symlink_metadata(&file) {
        Ok(meta) if meta.is_file() => Ok(file),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(file),
        _ => Err(errorf!("expected a regular file at {}", file.display())),
    }
}

fn payload(guest: &Path, name: &str, kind: u32) -> Result<Vec<u8>> {
    let bytes = read_file(checked_file(guest, name)?)?;
    // The builder verifies the signature and CDHash. Also catch wrong artifacts
    // before changing an existing root during a manual sync.
    if bytes.len() < 32
        || bytes[..8] != [0xcf, 0xfa, 0xed, 0xfe, 12, 0, 0, 1]
        || bytes[8..11] != [2, 0, 0]
        || bytes[12..16] != kind.to_le_bytes()
    {
        return Err(errorf!("invalid arm64e guest payload: {name}"));
    }
    Ok(bytes)
}

fn install_file(root: &Path, path: &Path, bytes: &[u8], mode: u32) -> Result<bool> {
    let mut dir = root.to_path_buf();
    for part in path.parent().unwrap().strip_prefix(root).unwrap() {
        dir.push(part);
        if !dir.is_dir() {
            fs::create_dir(&dir).map_err(path_err("mkdir", &dir))?;
            chmod(&dir, 0o755)?;
        }
    }
    if path.is_file()
        && read_file(path)? == bytes
        && fs::metadata(path).map_err(path_err("stat", path))?.permissions().mode() & 0o7777 == mode
    {
        return Ok(false);
    }
    write_file_atomic(path, bytes)?;
    chmod(path, mode)?;
    Ok(true)
}

const DISABLED: &str = "private/var/db/com.apple.xpc.launchd/disabled.plist";
const ASSET: &str = "com.apple.jetpackassetd";
// A Wi-Fi iPad runs CommCenter too, from its own job (the other one is for cellular models): it answers
// CoreTelephony's clients that there is no baseband. fwprep disables it for every guest; without it SpringBoard,
// locationd, identityservicesd, bluetoothd and wifid reconnect to com.apple.commcenter.coretelephony.xpc again and
// again (520 failed CoreTelephony calls in one Tab S9 boot, 2026-12-23).
const COMMCENTER: &str = "com.apple.CommCenter";
const COMMCENTER_JOB: &str = "com.apple.CommCenter-noncellular.plist";
// The context store (com.apple.coreduetd.context) is contextstored's, which fwprep disables for every guest
// against boot storms. On the tablet dasd then failed 8021 context reads in one boot (24C69, loop-taps), and
// SpringBoard, backboardd, chronod, duetexpertd and others could not look it up. On demand, without its launch
// events, it starts only when a client asks.
const CONTEXTSTORED: &str = "com.apple.contextstored";
// A Wi-Fi iPad has no NFC controller, but its nfcd answers passd that there is none. fwprep disables nfcd for every
// guest; without it passd reconnected to com.apple.nfcd.hwmanager in a loop, 5109 log lines in the first minute of
// one Tab S9 boot (24C69, loop-appleid). On demand, without its launch events, it starts only when asked.
const NFCD: &str = "com.apple.nfcd";

// iPad17,3 is an iPad Pro, so iOS expects Face ID: backboardd's AttentionAwareness Pearl sampler starts a presence
// detection about every 1.5 seconds for the whole session, each fails on the tablet (no TrueDepth camera), and
// SpringBoard's idle timer and Home grabber receive the attention-lost events (about 1300 log lines a 2.5 minute
// boot, loop-tabletrt). Settings' "Attention Aware Features" is Accessibility's AXSAttentionAwarenessFeatures
// (the key table beside GuidedAccessEnabled and InvertColorsEnabled in the 24C69 shared cache); off, the sampler
// says "User has AttentionAware features off, cannot start streaming operation with Pearl" instead.
const ACCESSIBILITY: &str = "private/var/mobile/Library/Preferences/com.apple.Accessibility.plist";
const ATTENTION: &str = "AXSAttentionAwarenessFeatures";

/// Seeds Attention Aware Features off unless the user's preferences already say either way, keeping the file's
/// guest owner, mode and format (`update_preference`). Only in a mobile home iOS has made: before the first boot
/// there is none, and this never creates it.
fn attention_off(root: &Path) -> Result<()> {
    let path = checked_file(root, ACCESSIBILITY)?;
    if !path.parent().is_some_and(Path::is_dir) {
        return Ok(());
    }
    crate::data::update_preference(path, 0o644, |old| {
        crate::data::preference_default(old, ATTENTION, plist::Value::Boolean(false))
    })
}

// fwprep disables the JetEngine asset service in the data volume and can also
// prune its system job. Only lift the override if a stock listener is available.
fn asset_service(root: &Path, cache: &[u8]) -> Result<(Option<Vec<u8>>, bool)> {
    on_demand_job(root, cache, ASSET, "")
}

// The stock job `label` (its key ending in `key_suffix`) in the launchd cache, started on demand: restored from
// launchd.plist.orig if fwprep pruned it. Whether it has a Mach listener (only then may its override be lifted),
// and the new cache if it changed.
fn on_demand_job(root: &Path, cache: &[u8], label: &str, key_suffix: &str) -> Result<(Option<Vec<u8>>, bool)> {
    use plist::Value;
    let mut doc = unmarshal(cache)?;
    let jobs = doc
        .as_dictionary_mut()
        .and_then(|d| d.get_mut("LaunchDaemons"))
        .and_then(Value::as_dictionary_mut)
        .ok_or_else(|| errorf!("missing LaunchDaemons"))?;
    let matches = |key: &str, v: &Value| str_field(v, "Label") == label && key.ends_with(key_suffix);
    if let Some(current) = jobs.iter_mut().find(|(key, job)| matches(key, job)).map(|(_, job)| job) {
        let Some(spec) = current.as_dictionary_mut() else {
            return Ok((None, false));
        };
        if !spec.get("MachServices").and_then(Value::as_dictionary).is_some_and(|services| !services.is_empty()) {
            return Ok((None, false));
        }
        let before = spec.len();
        crate::launchd::make_on_demand(spec, false);
        if before != spec.len() {
            return Ok((Some(crate::plistx::marshal_binary(&doc)?), true));
        }
        return Ok((None, true));
    }
    let original = checked_file(root, "System/Library/xpc/launchd.plist.orig")?;
    if !original.is_file() {
        return Ok((None, false));
    }
    let stock = unmarshal(&read_file(original)?)?;
    let Some(daemons) = stock.as_dictionary().and_then(|d| d.get("LaunchDaemons")).and_then(Value::as_dictionary)
    else {
        return Ok((None, false));
    };
    for (key, v) in daemons {
        if !matches(key, v) || jobs.contains_key(key) {
            continue;
        }
        let mut job = v.clone();
        let Some(spec) = job.as_dictionary_mut() else {
            continue;
        };
        if !spec.get("MachServices").and_then(Value::as_dictionary).is_some_and(|d| !d.is_empty()) {
            continue;
        }
        crate::launchd::make_on_demand(spec, false);
        jobs.insert(key.clone(), job);
        return Ok((Some(crate::plistx::marshal_binary(&doc)?), true));
    }
    Ok((None, false))
}

// Only the J820 capture profile belongs to this tablet. Never fall back to
// iPhone calibration or overwrite capture preferences. Keep the exact before
// and after images together so interrupted installs can be retried or undone.
const CAM_PATHS: [&str; 3] = [
    "System/Library/MediaCapture/ISP.mediacapture",
    "System/Library/PrivateFrameworks/CMCapture.framework/J820/AVCaptureSession.plist",
    "System/Library/Caches/idroid/registry.bin",
];
const CAM_BACKUP: &str = "System/Library/Caches/idroid/tab-s9-camera.plist";

fn camera(root: &Path, guest: &Path, inventory: Option<&str>, restore: bool, check: bool) -> Result<()> {
    use crate::camera::{camera_registry, configure_camera_profile, CameraLens};
    let backup = checked_file(root, CAM_BACKUP)?;
    let paths = CAM_PATHS.iter().map(|name| checked_file(root, name)).collect::<Result<Vec<_>>>()?;
    let mut current = Vec::new();
    for (index, path) in paths.iter().enumerate() {
        if index == 0 && !path.exists() {
            current.push((Vec::new(), 0u32));
            continue;
        }
        let data = read_file(path)?;
        if data.is_empty() {
            return Err(errorf!("empty {}", path.display()));
        }
        let mode = fs::metadata(path).map_err(path_err("stat", path))?.permissions().mode() & 0o777;
        current.push((data, mode));
    }
    let exists = backup.is_file();
    type Snapshot = Vec<(Vec<u8>, u32)>;
    let (old, new): (Snapshot, Snapshot) = if exists {
        let doc = unmarshal(&read_file(&backup)?)?;
        let items = doc.as_array().filter(|v| v.len() == 6).ok_or_else(|| errorf!("invalid camera backup"))?;
        let mut both = Vec::new();
        for entry in items {
            let fields =
                entry.as_array().filter(|v| v.len() == 2).ok_or_else(|| errorf!("invalid camera backup entry"))?;
            let data = fields[0].as_data().ok_or_else(|| errorf!("invalid camera backup bytes"))?;
            let mode = fields[1]
                .as_unsigned_integer()
                .filter(|v| *v <= 0o777)
                .ok_or_else(|| errorf!("invalid camera backup mode"))?;
            both.push((data.to_vec(), mode as u32));
        }
        let after = both.split_off(3);
        (both, after)
    } else {
        if restore {
            return Err(errorf!("no Tab S9 camera backup"));
        }
        let provider = payload(guest, "ISP.mediacapture", 6)?;
        // The host bridge scales and rotates both lenses into 1920x1080 NV12. The
        // capture graph needs each lens's PixelSize, FocalLength and LensFNumber:
        // without them cameracaptured fails the stream and the Camera app retries
        // forever. Take them from Android's HAL, never from a guess.
        let text = inventory.ok_or_else(|| errorf!("the camera trial needs camctl --backend hal inventory"))?;
        // Only the optics come from the HAL: the bridge delivers 1920x1080 whatever
        // the sensor's still size (the rear 13 MP still exceeds the native still lane).
        let text: String = text
            .lines()
            .map(|line| {
                let words = line.split(' ').map(|w| match w.split_once('=') {
                    Some(("still_w", _)) => "still_w=1920",
                    Some(("still_h", _)) => "still_h=1080",
                    _ => w,
                });
                words.collect::<Vec<_>>().join(" ") + "\n"
            })
            .collect();
        let hal = crate::camera_inventory::parse_inventory(&text)?;
        let lenses = ["Back Camera", "Front Camera"]
            .into_iter()
            .map(|name| {
                let m = &hal[name];
                if m.pixel_size.is_none() || m.focal_length.is_none() || m.lens_f_number.is_none() {
                    return Err(errorf!("HAL inventory lacks the {name} optics"));
                }
                let lens = CameraLens {
                    width: 1920,
                    height: 1080,
                    pixel_size: m.pixel_size,
                    focal_length: m.focal_length,
                    lens_f_number: m.lens_f_number,
                    equiv35_mm: m.equiv35_mm,
                    has_auto_focus: m.has_auto_focus,
                    minimum_focus_distance_mm: m.minimum_focus_distance_mm,
                    ..Default::default()
                };
                Ok((name.to_owned(), lens))
            })
            .collect::<Result<std::collections::HashMap<_, _>>>()?;
        let profile = configure_camera_profile(&current[1].0, &lenses, "SM-X710")?;
        let doc = unmarshal(&profile)?;
        let devices = doc
            .as_dictionary()
            .and_then(|d| d.get("AVCaptureDevices"))
            .and_then(plist::Value::as_array)
            .ok_or_else(|| errorf!("missing J820 camera devices"))?;
        if !lenses.keys().all(|name| devices.iter().any(|v| str_field(v, "uniqueName") == *name)) {
            return Err(errorf!("J820 profile does not expose both physical cameras"));
        }
        let registry = camera_registry(&paths[2])?;
        (current.clone(), vec![(provider, 0o755), (profile, 0o644), (registry, 0o644)])
    };
    if old.len() != 3
        || new.len() != 3
        || old[1..].iter().any(|v| v.0.is_empty())
        || new.iter().any(|v| v.0.is_empty())
        || old.iter().chain(new.iter()).any(|v| v.1 > 0o777)
    {
        return Err(errorf!("incomplete Tab S9 camera backup"));
    }
    if !restore && new[0].0 != payload(guest, "ISP.mediacapture", 6)? {
        return Err(errorf!("restore the previous camera test before upgrading the provider"));
    }
    for (i, (data, _)) in current.iter().enumerate() {
        if *data != old[i].0 && *data != new[i].0 {
            return Err(errorf!("{} changed outside camera setup, refusing to overwrite", paths[i].display()));
        }
    }
    if check {
        return Ok(());
    }
    if !exists {
        use plist::Value;
        let items = old
            .iter()
            .chain(new.iter())
            .map(|(data, mode)| Value::Array(vec![Value::Data(data.clone()), Value::from(*mode)]))
            .collect();
        let bytes = crate::plistx::marshal_binary(&Value::Array(items))?;
        write_file_atomic(&backup, &bytes)?;
        chmod(&backup, 0o600)?;
    }
    let desired = if restore { &old } else { &new };
    for (path, (data, mode)) in paths.iter().zip(desired) {
        if data.is_empty() {
            if path.exists() {
                fs::remove_file(path).map_err(path_err("remove", path))?;
            }
        } else {
            install_file(root, path, data, *mode)?;
        }
    }
    if restore {
        fs::remove_file(&backup).map_err(path_err("remove", &backup))?;
    }
    println!("Tab S9 camera {}", if restore { "restored" } else { "installed" });
    Ok(())
}

/// Whether root is the Galaxy Tab S9's prepared iPadOS (iPad17,3 24A446 or 24C69 in its guest identity).
pub fn tablet_root(root: &Path) -> bool {
    tablet_build(root).is_ok()
}

fn tablet_build(root: &Path) -> Result<&'static str> {
    let identity = read_file(checked_file(root, IDENTITY)?)?;
    let identity = std::str::from_utf8(&identity).map_err(|e| errorf!("invalid guest identity: {e}"))?;
    let value = |key| {
        let mut entries = identity.lines().filter_map(|line| line.strip_prefix(key));
        let first = entries.next()?;
        entries.next().is_none().then_some(first)
    };
    if value("machine=") == Some("iPad17,3") {
        match value("os_build=") {
            Some("24A446") => return Ok("24A446"),
            Some("24C69") => return Ok("24C69"),
            _ => {}
        }
    }
    Err(errorf!("expected an iPad17,3 24A446 or 24C69 root"))
}

fn check_identity(root: &Path) -> Result<()> {
    tablet_build(root).map(|_| ())
}

const METAL_EXTENSIONS: &str = "System/Library/Extensions";
const METAL_PUBLISH: &str = "NativeAdrenoMetal.publish";
const METAL_CLIENTS: &str = "NativeAdrenoMetal.clients";
const METAL_FILES: [(&str, u32, u64); 5] = [
    ("NativeAdrenoMetal.bundle/Info.plist", 0o644, 16 << 10),
    ("NativeAdrenoMetal.bundle/oneios-target", 0o644, 128),
    ("NativeAdrenoMetal.bundle/NativeAdrenoMetal", 0o755, 32 << 20),
    ("NativeAdrenoMetal.bundle/libvulkan_freedreno.dylib", 0o644, 32 << 20),
    (METAL_PUBLISH, 0o644, 2),
];
/// metal2vulkan-rt's Turnip. UniXNU/NativeMetal (V2) is one binary and has none.
const METAL_TURNIP: &str = "NativeAdrenoMetal.bundle/libvulkan_freedreno.dylib";

pub(crate) fn metal_cmd(args: &[String]) -> Result<()> {
    let mut flags = FlagSet::new("tab-s9-metal");
    flags.string("root", "", "prepared iPad17,3 guest root");
    flags.string("addon", "", "verified runtime GPU add-on for this iPadOS build");
    flags.string(
        "apps",
        "Calculator,MercuryPosterExtension",
        "comma-separated apps the Metal plug-in serves (ikernel-native-adreno-apps)",
    );
    flags.bool("check", false, "validate without writing");
    flags.parse(args)?;
    let root = flags.get_str("root");
    let addon = flags.get_str("addon");
    let apps = flags.get_str("apps");
    if root.is_empty() || addon.is_empty() || flags.narg() != 0 {
        return Err(Error::Usage);
    }
    let path = Path::new(&addon);
    let metadata = fs::symlink_metadata(path).map_err(path_err("stat", path))?;
    if !metadata.is_file() || metadata.len() > oneios_ios::addon::ADDON_MAX as u64 {
        return Err(errorf!("invalid GPU add-on file: {}", path.display()));
    }
    stage_metal(Path::new(&root), &read_file(path)?, &apps, flags.get_bool("check"))
}

/// A comma-separated list of 1 to 8 distinct app names, each 1 to 64 ASCII letters, digits, `-` or `_`, never
/// `backboardd`, or `*` alone, which the plug-in reads as every client (xnuhost's `valid_native_adreno_apps`).
fn valid_apps(apps: &str) -> bool {
    if apps == "*" {
        return true;
    }
    let names: Vec<&str> = apps.split(',').collect();
    names.len() <= 8
        && names.iter().enumerate().all(|(i, name)| {
            (1..=64).contains(&name.len())
                && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
                && *name != "backboardd"
                && !names[..i].contains(name)
        })
}

fn stage_metal(root: &Path, blob: &[u8], apps: &str, check: bool) -> Result<()> {
    if !valid_apps(apps) {
        return Err(errorf!(
            "invalid NativeAdreno app list {apps:?}: 1 to 8 distinct app names, comma-separated, or *"
        ));
    }
    let clients = format!("{apps}\n");
    let build = tablet_build(root)?;
    let files = oneios_ios::addon::read_selected(blob, |name, size| {
        let Some(name) = name.strip_prefix("addons/") else { return Ok(false) };
        Ok(METAL_FILES.iter().any(|(wanted, _, max)| name == *wanted && (1..=*max).contains(&size)))
    })
    .map_err(|e| errorf!("could not read NativeAdrenoMetal add-on: {e}"))?;
    let get = |name: &str, mode| {
        let path = format!("addons/{name}");
        files
            .iter()
            .find(|(file, found_mode, _)| file == &path && *found_mode == mode)
            .map(|(_, _, bytes)| bytes.as_slice())
            .ok_or_else(|| errorf!("missing or invalid NativeAdrenoMetal entry: {path}"))
    };
    let selected = METAL_FILES
        .iter()
        .filter_map(|&(name, mode, _)| match get(name, mode) {
            Err(_) if name == METAL_TURNIP => None,
            found => Some(found.map(|bytes| (name, bytes, mode))),
        })
        .collect::<Result<Vec<_>>>()?;
    let (publish, payloads) = (selected[selected.len() - 1].1, &selected[..selected.len() - 1]);
    let turnip = payloads.iter().any(|(name, _, _)| *name == METAL_TURNIP);
    let target = std::str::from_utf8(selected[1].1).ok().map(str::trim_end);
    let expected = format!("iPad17,3 {build}");
    // App-only trial: DisplayWide.inc and ScreenRecord.inc only run inside backboardd, which the app list
    // never names, so the iPad17,3 24A446 add-on can be staged for apps on 24C69 without QuartzCore hooks.
    let allowed = target == Some(expected.as_str()) || (build == "24C69" && target == Some("iPad17,3 24A446"));
    if !allowed {
        return Err(errorf!("NativeAdrenoMetal requires an iPad17,3 {build} add-on (found {target:?})"));
    }
    let info = unmarshal(selected[0].1)?;
    if str_field(&info, "CFBundleIdentifier") != "org.blu-sharky.NativeAdrenoMetal"
        || str_field(&info, "CFBundleExecutable") != "NativeAdrenoMetal"
        || str_field(&info, "NSPrincipalClass") != "NativeAdrenoMetalDevice"
        || publish != b"1\n"
    {
        return Err(errorf!("invalid NativeAdrenoMetal bundle or publish marker"));
    }
    for (kind, (_, bytes, _)) in [8u32, 6u32].into_iter().zip(&payloads[2..]) {
        if bytes.len() < 32
            || bytes[..8] != [0xcf, 0xfa, 0xed, 0xfe, 12, 0, 0, 1]
            || bytes[8..11] != [2, 0, 0]
            || bytes[12..16] != kind.to_le_bytes()
        {
            return Err(errorf!("invalid NativeAdrenoMetal arm64e payload"));
        }
    }

    // Resolve all fixed destinations before writing. Install the publish marker last.
    let mut destinations = Vec::new();
    for &(name, bytes, mode) in payloads {
        destinations.push((checked_file(root, &format!("{METAL_EXTENSIONS}/{name}"))?, bytes, mode));
    }
    destinations.push((checked_file(root, &format!("{METAL_EXTENSIONS}/{METAL_CLIENTS}"))?, clients.as_bytes(), 0o644));
    destinations.push((checked_file(root, &format!("{METAL_EXTENSIONS}/{METAL_PUBLISH}"))?, publish, 0o644));
    let stale = if turnip { None } else { Some(checked_file(root, &format!("{METAL_EXTENSIONS}/{METAL_TURNIP}"))?) };
    if !check {
        // A Turnip left by an earlier metal2vulkan-rt bundle is not part of a NativeMetal bundle.
        if let Some(stale) = stale {
            match fs::remove_file(&stale) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(path_err("remove", &stale)(e)),
                _ => {}
            }
        }
        for (path, data, mode) in destinations {
            install_file(root, &path, data, mode)?;
        }
    }
    println!("Tab S9: NativeAdrenoMetal for iPad17,3 {build} {}", if check { "checked" } else { "staged" });
    Ok(())
}

fn sync(root: &Path, guest: &Path, check: bool) -> Result<()> {
    check_identity(root)?;
    let audio = payload(guest, "iDroidAudio.driver/iDroidAudio", 8)?;
    let dns = payload(guest, "idroid-dns", 2)?;
    let info = read_file(checked_file(guest, "iDroidAudio.driver/Info.plist")?)?;
    let plist = unmarshal(&info)?;
    if str_field(&plist, "CFBundleIdentifier") != "dev.idroid.audio"
        || str_field(&plist, "CFBundleExecutable") != "iDroidAudio"
    {
        return Err(errorf!("wrong CoreAudio plug-in"));
    }
    let cache = checked_file(root, CACHE)?;
    let raw = read_file(&cache)?;
    let dns_update = tablet_dns_cache(&raw, &dns)?;
    let (assets, available) = asset_service(root, dns_update.as_deref().unwrap_or(&raw))?;
    let updated = assets.or(dns_update);
    let (commcenter, telephony) = on_demand_job(root, updated.as_deref().unwrap_or(&raw), COMMCENTER, COMMCENTER_JOB)?;
    let updated = commcenter.or(updated);
    let (context, context_store) = on_demand_job(root, updated.as_deref().unwrap_or(&raw), CONTEXTSTORED, "")?;
    let updated = context.or(updated);
    let (nfc, nfc_service) = on_demand_job(root, updated.as_deref().unwrap_or(&raw), NFCD, "")?;
    let updated = nfc.or(updated);
    let disabled = checked_file(root, DISABLED)?;
    let mut overrides = None;
    let lift: Vec<&str> =
        [(ASSET, available), (COMMCENTER, telephony), (CONTEXTSTORED, context_store), (NFCD, nfc_service)]
            .into_iter()
            .filter_map(|(label, listener)| listener.then_some(label))
            .collect();
    if !lift.is_empty() && disabled.is_file() {
        let mut doc = unmarshal(&read_file(&disabled)?)?;
        let flags = doc.as_dictionary_mut().ok_or_else(|| errorf!("expected disabled.plist dictionary"))?;
        let lifted: Vec<String> = flags
            .iter()
            .filter(|(label, v)| lift.contains(&label.as_str()) && v.as_boolean() == Some(true))
            .map(|(label, _)| label.clone())
            .collect();
        for label in &lifted {
            flags.remove(label);
        }
        if !lifted.is_empty() {
            overrides = Some(marshal_xml_indent(&doc)?);
        }
    }
    println!(
        "Tab S9: JetEngine asset job {}, CommCenter job {}, context store job {}, nfcd job {}, disabled override change={}",
        if available { "present" } else { "missing" },
        if telephony { "present" } else { "missing" },
        if context_store { "present" } else { "missing" },
        if nfc_service { "present" } else { "missing" },
        overrides.is_some()
    );
    let driver = checked_file(root, &format!("{DRIVER}/iDroidAudio"))?;
    let metadata = checked_file(root, &format!("{DRIVER}/Info.plist"))?;
    let daemon = checked_file(root, DNS)?;
    if check {
        println!("Tab S9: CoreAudio and DNS payloads checked (read only)");
        return Ok(());
    }
    let mut changed = install_file(root, &driver, &audio, 0o755)?;
    changed |= install_file(root, &metadata, &info, 0o644)?;
    changed |= install_file(root, &daemon, &dns, 0o755)?;
    // Publish the launchd change last, only once the executable is in place.
    if let Some(bytes) = updated {
        write_file_atomic(&cache, &bytes)?;
        changed = true;
    }
    if let Some(bytes) = overrides {
        write_file_atomic(&disabled, &bytes)?;
        changed = true;
    }
    println!("Tab S9: iDroidAudio.driver and idroid-dns {}", if changed { "updated" } else { "already current" });
    if let Err(err) = attention_off(root) {
        eprintln!("Tab S9: keeping the Attention Aware Features preference: {err}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plistx::{b, dict, marshal_binary, s};
    use crate::util::testutil::TempDir;
    use std::os::unix::fs::{symlink, MetadataExt};

    const RESPONDER: &str = "/System/Library/LaunchDaemons/com.apple.mDNSResponder.reloaded.plist";
    const JOB: &str = "/System/Library/LaunchDaemons/dev.idroid.dns.plist";
    const SERVICE: &str = "com.apple.dnssd.service";
    const CONTROL: &str = "com.apple.mDNSResponder.control";

    fn setup() -> (TempDir, TempDir) {
        let root = TempDir::new();
        let guest = TempDir::new();
        let mdns = dict([
            ("Label", s("com.apple.mDNSResponder.reloaded")),
            ("MachServices", dict([(SERVICE, b(true)), (CONTROL, b(true))])),
        ]);
        let doc = dict([("LaunchDaemons", dict([(RESPONDER, mdns)])), ("Other", s("keep"))]);
        let plist = dict([("CFBundleIdentifier", s("dev.idroid.audio")), ("CFBundleExecutable", s("iDroidAudio"))]);
        let macho = |kind| {
            [0xfeed_facfu32, 0x0100_000c, 0x8000_0002, kind, 0, 0, 0, 0]
                .into_iter()
                .flat_map(u32::to_le_bytes)
                .collect::<Vec<_>>()
        };
        for (path, data) in [
            (root.join(CACHE), marshal_binary(&doc).unwrap()),
            (root.join(IDENTITY), b"machine=iPad17,3\nos_build=24A446\n".to_vec()),
            (guest.join("iDroidAudio.driver/Info.plist"), marshal_binary(&plist).unwrap()),
            (guest.join("iDroidAudio.driver/iDroidAudio"), macho(8)),
            (guest.join("idroid-dns"), macho(2)),
        ] {
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, data).unwrap();
        }
        (root, guest)
    }

    fn metal_fixture(target: &str) -> Vec<u8> {
        let macho = |kind| {
            [0xfeed_facfu32, 0x0100_000c, 0x8000_0002, kind, 0, 0, 0, 0]
                .into_iter()
                .flat_map(u32::to_le_bytes)
                .collect::<Vec<_>>()
        };
        let info = dict([
            ("CFBundleIdentifier", s("org.blu-sharky.NativeAdrenoMetal")),
            ("CFBundleExecutable", s("NativeAdrenoMetal")),
            ("NSPrincipalClass", s("NativeAdrenoMetalDevice")),
        ]);
        let data = [marshal_binary(&info).unwrap(), target.as_bytes().to_vec(), macho(8), macho(6), b"1\n".to_vec()];
        let mut files = METAL_FILES
            .into_iter()
            .zip(data)
            .map(|((name, mode, _), bytes)| (format!("addons/{name}"), mode, bytes))
            .collect::<Vec<_>>();
        files.push(("addons/NativeAdrenoMetal.bundle/stray".into(), 0o644, vec![1]));
        oneios_ios::addon::pack(&files).unwrap()
    }

    #[test]
    fn attention_aware_features_start_off_and_a_users_choice_is_kept() {
        let (root, guest) = setup();
        let prefs = root.join(ACCESSIBILITY);
        // Before the first boot there is no mobile home, and sync makes none.
        sync(root.path(), guest.path(), false).unwrap();
        assert!(!prefs.parent().unwrap().exists());
        fs::create_dir_all(prefs.parent().unwrap()).unwrap();
        sync(root.path(), guest.path(), true).unwrap();
        assert!(!prefs.exists(), "a check writes nothing");
        sync(root.path(), guest.path(), false).unwrap();
        assert_eq!(unmarshal(&fs::read(&prefs).unwrap()).unwrap(), dict([(ATTENTION, b(false))]));
        // Turned on in Settings, it stays on; other keys are kept.
        let chosen = marshal_binary(&dict([(ATTENTION, b(true)), ("InvertColorsEnabled", b(true))])).unwrap();
        fs::write(&prefs, &chosen).unwrap();
        sync(root.path(), guest.path(), false).unwrap();
        assert_eq!(fs::read(&prefs).unwrap(), chosen);
        // Another key alone: the default joins it.
        fs::write(&prefs, marshal_binary(&dict([("InvertColorsEnabled", b(true))])).unwrap()).unwrap();
        sync(root.path(), guest.path(), false).unwrap();
        assert_eq!(
            unmarshal(&fs::read(&prefs).unwrap()).unwrap(),
            dict([("InvertColorsEnabled", b(true)), (ATTENTION, b(false))])
        );
    }

    #[test]
    fn native_metal_stages_exact_members_only_and_is_idempotent() {
        let (root, _) = setup();
        let addon = metal_fixture("iPad17,3 24A446\n");
        let extensions = root.join(METAL_EXTENSIONS);
        stage_metal(root.path(), &addon, "Calculator", true).unwrap();
        assert!(!extensions.exists());
        stage_metal(root.path(), &addon, "Calculator", false).unwrap();
        assert_eq!(fs::read(extensions.join(METAL_CLIENTS)).unwrap(), b"Calculator\n");
        assert!(!extensions.join("NativeAdrenoMetal.bundle/stray").exists());
        let binary = extensions.join(METAL_FILES[2].0);
        let before = fs::metadata(&binary).unwrap();
        assert_eq!(before.mode() & 0o777, 0o755);
        stage_metal(root.path(), &addon, "Calculator", false).unwrap();
        assert_eq!(before.ino(), fs::metadata(binary).unwrap().ino());

        // Several apps share the plug-in through its comma-separated client list.
        stage_metal(root.path(), &addon, "Calculator,MobileNotes", false).unwrap();
        assert_eq!(fs::read(extensions.join(METAL_CLIENTS)).unwrap(), b"Calculator,MobileNotes\n");
        for bad in ["", "Calculator,", "A b", "backboardd", "Notes,Notes", "a,b,c,d,e,f,g,h,i", "*,Calculator", "**"] {
            assert!(stage_metal(root.path(), &addon, bad, false).is_err(), "{bad:?}");
        }
        assert_eq!(fs::read(extensions.join(METAL_CLIENTS)).unwrap(), b"Calculator,MobileNotes\n");
        // `*` alone: the plug-in serves every client (the whole session on NativeMetal V2).
        stage_metal(root.path(), &addon, "*", false).unwrap();
        assert_eq!(fs::read(extensions.join(METAL_CLIENTS)).unwrap(), b"*\n");
    }

    #[test]
    fn native_metal_v2_bundle_without_turnip_is_staged_and_drops_a_stale_one() {
        let (root, _) = setup();
        let extensions = root.join(METAL_EXTENSIONS);
        stage_metal(root.path(), &metal_fixture("iPad17,3 24A446\n"), "Calculator", false).unwrap();
        assert!(extensions.join(METAL_TURNIP).is_file());
        let mut files = oneios_ios::addon::read_selected(&metal_fixture("iPad17,3 24A446\n"), |_, _| Ok(true)).unwrap();
        files.retain(|(name, _, _)| name != &format!("addons/{METAL_TURNIP}"));
        let v2 = oneios_ios::addon::pack(&files).unwrap();
        stage_metal(root.path(), &v2, "Preferences,Calculator", true).unwrap();
        assert!(extensions.join(METAL_TURNIP).is_file(), "check mode writes nothing");
        stage_metal(root.path(), &v2, "Preferences,Calculator", false).unwrap();
        assert!(!extensions.join(METAL_TURNIP).exists());
        assert!(extensions.join(METAL_FILES[2].0).is_file());
        assert_eq!(fs::read(extensions.join(METAL_PUBLISH)).unwrap(), b"1\n");
        stage_metal(root.path(), &v2, "Calculator", false).unwrap();
    }

    #[test]
    fn native_metal_refuses_wrong_build_and_symlink_before_writing() {
        let (root, _) = setup();
        let extensions = root.join(METAL_EXTENSIONS);
        fs::write(root.join(IDENTITY), b"machine=iPad17,3\nos_build=24C69\n").unwrap();
        // Mismatched device or unrelated build is still rejected before writing.
        assert!(stage_metal(root.path(), &metal_fixture("iPhone18,2 24A446\n"), "Calculator", false).is_err());
        assert!(stage_metal(root.path(), &metal_fixture("iPad17,3 24B156\n"), "Calculator", false).is_err());
        assert!(!extensions.exists());
        // Calculator-only 24C69 trial accepts the iPad17,3 24A446 add-on in check mode.
        assert!(stage_metal(root.path(), &metal_fixture("iPad17,3 24A446\n"), "Calculator", true).is_ok());
        assert!(!extensions.exists());
        let outside = TempDir::new();
        fs::create_dir_all(&extensions).unwrap();
        symlink(outside.path(), extensions.join("NativeAdrenoMetal.bundle")).unwrap();
        assert!(stage_metal(root.path(), &metal_fixture("iPad17,3 24C69\n"), "Calculator", false).is_err());
        assert_eq!(fs::read_dir(outside.path()).unwrap().count(), 0);
        assert!(!extensions.join(METAL_PUBLISH).exists());
    }

    #[test]
    fn camera_trial_checks_installs_and_restores_both_lenses() {
        use crate::registry::{install_registry, u32 as word};
        use plist::Value;
        let (root, guest) = setup();
        let mut tree = word(1);
        tree.extend(word(0));
        let mut name = [0; 32];
        name[..4].copy_from_slice(b"name");
        tree.extend(name);
        tree.extend(word(12));
        tree.extend(b"device-tree\0");
        let dt = guest.join("tree");
        fs::write(&dt, tree).unwrap();
        install_registry(root.path(), &dt).unwrap();
        let devices = ["Back Camera", "Front Camera"]
            .into_iter()
            .map(|name| {
                dict([
                    ("uniqueName", s(name)),
                    (
                        "MultiStream",
                        dict([("AVCaptureSessionPresets", dict([("AVCaptureSessionPresetHigh", dict([]))]))]),
                    ),
                ])
            })
            .collect();
        let profile = marshal_binary(&dict([("AVCaptureDevices", Value::Array(devices))])).unwrap();
        let target = root.join(CAM_PATHS[1]);
        fs::create_dir_all(target.parent().unwrap()).unwrap();
        fs::write(&target, &profile).unwrap();
        let registry = fs::read(root.join(CAM_PATHS[2])).unwrap();
        let mut provider = fs::read(guest.join("idroid-dns")).unwrap();
        const HAL: &str = "oneios-camera-v1 role=wide id_hex=30 parent_hex=- facing=back logical=0 orientation=90 still_w=4128 still_h=3096 min_focus_d=10 equiv35_mm=26 pixel_um=1.12 focal_mm=4.3 aperture=2.0\noneios-camera-v1 role=front id_hex=31 parent_hex=- facing=front logical=0 orientation=270 still_w=4000 still_h=3000 min_focus_d=5 equiv35_mm=13 pixel_um=1.12 focal_mm=2.2 aperture=2.4\n";
        let run = |restore, check| camera(root.path(), guest.path(), Some(HAL), restore, check);
        // Without measured optics the capture graph fails every stream: refuse.
        let bare = HAL.replace(" pixel_um=1.12", "");
        assert!(camera(root.path(), guest.path(), None, false, true).is_err());
        assert!(camera(root.path(), guest.path(), Some(&bare), false, true).is_err());
        fs::write(guest.join("ISP.mediacapture"), &provider).unwrap();
        assert!(run(false, false).is_err());
        provider[12..16].copy_from_slice(&6u32.to_le_bytes());
        fs::write(guest.join("ISP.mediacapture"), &provider).unwrap();
        run(false, true).unwrap();
        assert!(!root.join(CAM_BACKUP).exists());
        assert_eq!(fs::read(&target).unwrap(), profile);
        run(false, false).unwrap();
        assert_eq!(fs::read(root.join(CAM_PATHS[0])).unwrap(), provider);
        let changed = fs::read(&target).unwrap();
        assert_ne!(changed, profile);
        let doc = unmarshal(&changed).unwrap();
        let devices = doc.as_dictionary().unwrap()["AVCaptureDevices"].as_array().unwrap();
        for (name, focal) in [("Back Camera", 4.3), ("Front Camera", 2.2)] {
            let device = devices.iter().find(|d| str_field(d, "uniqueName") == name).unwrap();
            let optics = device.as_dictionary().unwrap()["iDroidLensProperties"].as_dictionary().unwrap();
            assert_eq!(optics["PixelSize"].as_real(), Some(1.12));
            assert_eq!(optics["FocalLength"].as_real(), Some(focal));
        }
        run(false, false).unwrap();
        fs::write(&target, b"external change").unwrap();
        assert!(run(true, false).is_err());
        assert_eq!(fs::read(&target).unwrap(), b"external change");
        fs::write(&target, changed).unwrap();
        run(true, false).unwrap();
        assert_eq!(fs::read(&target).unwrap(), profile);
        assert_eq!(fs::read(root.join(CAM_PATHS[2])).unwrap(), registry);
        assert!(!root.join(CAM_PATHS[0]).exists() && !root.join(CAM_BACKUP).exists());
    }

    #[test]
    fn current_asset_job_needs_a_listener_and_runs_on_demand() {
        let (root, _) = setup();
        let cache = |services| {
            marshal_binary(&dict([(
                "LaunchDaemons",
                dict([("asset", dict([("Label", s(ASSET)), ("MachServices", services), ("KeepAlive", b(true))]))]),
            )]))
            .unwrap()
        };
        assert_eq!(asset_service(root.path(), &cache(dict([]))).unwrap(), (None, false));
        let (changed, available) = asset_service(root.path(), &cache(dict([(ASSET, b(true))]))).unwrap();
        assert!(available);
        let raw = changed.unwrap();
        assert_eq!(asset_service(root.path(), &raw).unwrap(), (None, true));
        let doc = unmarshal(&raw).unwrap();
        let job =
            doc.as_dictionary().unwrap()["LaunchDaemons"].as_dictionary().unwrap()["asset"].as_dictionary().unwrap();
        assert!(!job.contains_key("KeepAlive") && job.contains_key("MachServices"));
    }

    #[test]
    fn restore_asset_listener_only_and_preserve_overrides() {
        let (root, guest) = setup();
        let disabled = root.join(DISABLED);
        fs::create_dir_all(disabled.parent().unwrap()).unwrap();
        let flags = marshal_binary(&dict([(ASSET, b(true)), ("other", b(true))])).unwrap();
        fs::write(&disabled, &flags).unwrap();
        let job = dict([("Label", s(ASSET)), ("MachServices", dict([(ASSET, b(true))])), ("RunAtLoad", b(true))]);
        let stock = dict([("LaunchDaemons", dict([("asset", job), ("other", dict([("Label", s("other"))]))]))]);
        let cache = root.join(CACHE);
        let run = |check| sync(root.path(), guest.path(), check).unwrap();
        run(false);
        assert_eq!(fs::read(&disabled).unwrap(), flags);
        fs::write(root.join("System/Library/xpc/launchd.plist.orig"), marshal_binary(&stock).unwrap()).unwrap();
        run(true);
        assert_eq!(fs::read(&disabled).unwrap(), flags);
        run(false);
        let doc = unmarshal(&fs::read(&cache).unwrap()).unwrap();
        let jobs = doc.as_dictionary().unwrap()["LaunchDaemons"].as_dictionary().unwrap();
        assert!(jobs.contains_key(JOB) && !jobs.contains_key("other"));
        let spec = jobs["asset"].as_dictionary().unwrap();
        assert!(spec.contains_key("MachServices") && !spec.contains_key("RunAtLoad"));
        assert_eq!(unmarshal(&fs::read(&disabled).unwrap()).unwrap(), dict([("other", b(true))]));
        let ino = fs::metadata(&cache).unwrap().ino();
        run(false);
        assert_eq!(fs::metadata(&cache).unwrap().ino(), ino);
    }

    #[test]
    fn wifi_commcenter_job_returns_on_demand_and_its_override_is_lifted() {
        let (root, guest) = setup();
        let disabled = root.join(DISABLED);
        fs::create_dir_all(disabled.parent().unwrap()).unwrap();
        fs::write(&disabled, marshal_binary(&dict([(COMMCENTER, b(true)), ("other", b(true))])).unwrap()).unwrap();
        let services = || dict([("com.apple.commcenter.coretelephony.xpc", b(true))]);
        let cellular = "/System/Library/LaunchDaemons/com.apple.CommCenter.plist";
        let wifi = format!("/System/Library/LaunchDaemons/{COMMCENTER_JOB}");
        let stock = dict([(
            "LaunchDaemons",
            dict([
                (cellular, dict([("Label", s(COMMCENTER)), ("MachServices", services()), ("RunAtLoad", b(true))])),
                (wifi.as_str(), dict([("Label", s(COMMCENTER)), ("MachServices", services()), ("KeepAlive", b(true))])),
            ]),
        )]);
        fs::write(root.join("System/Library/xpc/launchd.plist.orig"), marshal_binary(&stock).unwrap()).unwrap();
        sync(root.path(), guest.path(), false).unwrap();
        let doc = unmarshal(&fs::read(root.join(CACHE)).unwrap()).unwrap();
        let jobs = doc.as_dictionary().unwrap()["LaunchDaemons"].as_dictionary().unwrap();
        assert!(!jobs.contains_key(cellular));
        let spec = jobs[&wifi].as_dictionary().unwrap();
        assert!(spec.contains_key("MachServices") && !spec.contains_key("KeepAlive"));
        assert_eq!(unmarshal(&fs::read(&disabled).unwrap()).unwrap(), dict([("other", b(true))]));
        // Without a listener the override stays.
        let (root, guest) = setup();
        let disabled = root.join(DISABLED);
        fs::create_dir_all(disabled.parent().unwrap()).unwrap();
        let flags = marshal_binary(&dict([(COMMCENTER, b(true))])).unwrap();
        fs::write(&disabled, &flags).unwrap();
        let bare = dict([("LaunchDaemons", dict([(wifi.as_str(), dict([("Label", s(COMMCENTER))]))]))]);
        fs::write(root.join("System/Library/xpc/launchd.plist.orig"), marshal_binary(&bare).unwrap()).unwrap();
        sync(root.path(), guest.path(), false).unwrap();
        assert_eq!(fs::read(&disabled).unwrap(), flags);
    }

    #[test]
    fn context_store_returns_as_a_listener_without_its_launch_events() {
        let (root, guest) = setup();
        let disabled = root.join(DISABLED);
        fs::create_dir_all(disabled.parent().unwrap()).unwrap();
        fs::write(&disabled, marshal_binary(&dict([(CONTEXTSTORED, b(true))])).unwrap()).unwrap();
        let key = "/System/Library/LaunchDaemons/com.apple.contextstored.plist";
        let job = dict([
            ("Label", s(CONTEXTSTORED)),
            ("MachServices", dict([("com.apple.coreduetd.context", b(true))])),
            ("LaunchEvents", dict([("com.apple.notifyd.matching", dict([("boot", dict([]))]))])),
        ]);
        let stock = dict([("LaunchDaemons", dict([(key, job)]))]);
        fs::write(root.join("System/Library/xpc/launchd.plist.orig"), marshal_binary(&stock).unwrap()).unwrap();
        sync(root.path(), guest.path(), false).unwrap();
        let doc = unmarshal(&fs::read(root.join(CACHE)).unwrap()).unwrap();
        let spec = doc.as_dictionary().unwrap()["LaunchDaemons"].as_dictionary().unwrap()[key].as_dictionary().unwrap();
        assert!(spec.contains_key("MachServices") && !spec.contains_key("LaunchEvents"));
        assert_eq!(unmarshal(&fs::read(&disabled).unwrap()).unwrap(), dict([]));
        // A second sync changes nothing.
        let ino = fs::metadata(root.join(CACHE)).unwrap().ino();
        sync(root.path(), guest.path(), false).unwrap();
        assert_eq!(fs::metadata(root.join(CACHE)).unwrap().ino(), ino);
    }

    #[test]
    fn nfcd_returns_as_a_listener_without_its_launch_events() {
        let (root, guest) = setup();
        let disabled = root.join(DISABLED);
        fs::create_dir_all(disabled.parent().unwrap()).unwrap();
        fs::write(&disabled, marshal_binary(&dict([(NFCD, b(true))])).unwrap()).unwrap();
        let key = "/System/Library/LaunchDaemons/com.apple.nfcd.plist";
        let job = dict([
            ("Label", s(NFCD)),
            ("Program", s("/usr/libexec/nfcd")),
            ("MachServices", dict([("com.apple.nfcd.hwmanager", b(true))])),
            ("LaunchEvents", dict([("com.apple.xpc.event", dict([("boot", dict([]))]))])),
        ]);
        let stock = dict([("LaunchDaemons", dict([(key, job)]))]);
        fs::write(root.join("System/Library/xpc/launchd.plist.orig"), marshal_binary(&stock).unwrap()).unwrap();
        sync(root.path(), guest.path(), false).unwrap();
        let doc = unmarshal(&fs::read(root.join(CACHE)).unwrap()).unwrap();
        let spec = doc.as_dictionary().unwrap()["LaunchDaemons"].as_dictionary().unwrap()[key].as_dictionary().unwrap();
        assert!(spec.contains_key("MachServices") && !spec.contains_key("LaunchEvents"));
        assert_eq!(unmarshal(&fs::read(&disabled).unwrap()).unwrap(), dict([]));
    }

    #[test]
    fn upgrade_dns_transport_restores_stock_responder() {
        let (root, guest) = setup();
        sync(root.path(), guest.path(), false).unwrap();
        let cache = fs::read(root.join(CACHE)).unwrap();
        let marker = crate::launchd::DNS_UDP_MARKER.as_bytes();
        let updated = tablet_dns_cache(&cache, marker).unwrap().unwrap();
        assert!(tablet_dns_cache(&updated, marker).unwrap().is_none());
        let doc = unmarshal(&updated).unwrap();
        let jobs = doc.as_dictionary().unwrap()["LaunchDaemons"].as_dictionary().unwrap();
        let mdns = jobs[RESPONDER].as_dictionary().unwrap()["MachServices"].as_dictionary().unwrap();
        assert_eq!(mdns[CONTROL].as_boolean(), Some(true));
        assert_eq!(mdns[SERVICE].as_boolean(), Some(true));
        assert!(!jobs[JOB].as_dictionary().unwrap().contains_key("MachServices"));
    }

    #[test]
    fn read_only_then_install_and_repeat_without_rewriting() {
        let (root, guest) = setup();
        let run = |check| sync(root.path(), guest.path(), check).unwrap();
        let cache = root.join(CACHE);
        let driver = root.join(DRIVER).join("iDroidAudio");
        let before = fs::read(&cache).unwrap();
        run(true);
        assert_eq!(fs::read(&cache).unwrap(), before);
        assert!(!root.join("Library").exists() && !root.join("usr").exists());
        run(false);
        let doc = unmarshal(&fs::read(&cache).unwrap()).unwrap();
        let doc = doc.as_dictionary().unwrap();
        assert_eq!(doc["Other"].as_string(), Some("keep"));
        let jobs = doc["LaunchDaemons"].as_dictionary().unwrap();
        assert_eq!(jobs.len(), 2);
        let mdns = jobs[RESPONDER].as_dictionary().unwrap()["MachServices"].as_dictionary().unwrap();
        assert_eq!(mdns[CONTROL].as_boolean(), Some(true));
        assert!(!mdns.contains_key(SERVICE));
        let dns = jobs[JOB].as_dictionary().unwrap();
        assert_eq!(dns["MachServices"].as_dictionary().unwrap()[SERVICE].as_boolean(), Some(true));
        assert_eq!(dns["UserName"].as_string(), Some("mobile"));
        let files = [cache, driver, root.join(DNS), root.join(DRIVER).join("Info.plist")];
        let inodes = || files.each_ref().map(|p| fs::metadata(p).unwrap().ino());
        let first = inodes();
        run(false);
        assert_eq!(inodes(), first);
        for (path, mode) in files.iter().zip([0o644, 0o755, 0o755, 0o644]) {
            assert_eq!(fs::metadata(path).unwrap().mode() & 0o777, mode);
        }
    }

    #[test]
    fn refuse_bad_inputs_before_writing_any_guest_file() {
        for case in 0..5 {
            let (root, guest) = setup();
            let outside = TempDir::new();
            match case {
                0 => fs::write(root.join(IDENTITY), b"machine=iPad17,3\nos_build=24B156\n").unwrap(),
                1 => fs::write(guest.join("idroid-dns"), b"truncated").unwrap(),
                2 => fs::write(root.join(CACHE), b"invalid").unwrap(),
                3 => symlink(outside.path(), root.join("usr")).unwrap(),
                _ => {
                    fs::write(root.join(CACHE), marshal_binary(&dict([("LaunchDaemons", dict([]))])).unwrap()).unwrap()
                }
            }
            let before = fs::read(root.join(CACHE)).unwrap();
            assert!(sync(root.path(), guest.path(), false).is_err(), "case {case}");
            assert_eq!(fs::read(root.join(CACHE)).unwrap(), before);
            assert!(!root.join("Library").exists());
            assert!(!outside.join("libexec").exists());
        }
    }
}
