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
    flags.bool("check", false, "validate without writing");
    flags.parse(args)?;
    let root = flags.get_str("root");
    let guest = flags.get_str("guest");
    if root.is_empty() || guest.is_empty() || flags.narg() != 0 {
        return Err(Error::Usage);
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

// fwprep disables the JetEngine asset service in the data volume and can also
// prune its system job. Only lift the override if a stock listener is available.
fn asset_service(root: &Path, cache: &[u8]) -> Result<(Option<Vec<u8>>, bool)> {
    use plist::Value;
    let mut doc = unmarshal(cache)?;
    let jobs = doc
        .as_dictionary_mut()
        .and_then(|d| d.get_mut("LaunchDaemons"))
        .and_then(Value::as_dictionary_mut)
        .ok_or_else(|| errorf!("missing LaunchDaemons"))?;
    let matches = |v: &Value| str_field(v, "Label") == ASSET;
    if let Some(current) = jobs.values_mut().find(|job| matches(job)) {
        let Some(spec) = current.as_dictionary_mut() else {
            return Ok((None, false));
        };
        if !spec.get("MachServices").and_then(Value::as_dictionary).is_some_and(|services| !services.is_empty()) {
            return Ok((None, false));
        }
        let before = spec.len();
        crate::launchd::make_on_demand(spec);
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
        if !matches(v) || jobs.contains_key(key) {
            continue;
        }
        let mut job = v.clone();
        let Some(spec) = job.as_dictionary_mut() else {
            continue;
        };
        if !spec.get("MachServices").and_then(Value::as_dictionary).is_some_and(|d| !d.is_empty()) {
            continue;
        }
        crate::launchd::make_on_demand(spec);
        jobs.insert(key.clone(), job);
        return Ok((Some(crate::plistx::marshal_binary(&doc)?), true));
    }
    Ok((None, false))
}

fn sync(root: &Path, guest: &Path, check: bool) -> Result<()> {
    let identity = read_file(checked_file(root, IDENTITY)?)?;
    let identity = String::from_utf8_lossy(&identity);
    if !identity.lines().any(|v| v == "machine=iPad17,3") || !identity.lines().any(|v| v == "os_build=24A446") {
        return Err(errorf!("expected an iPad17,3 24A446 root"));
    }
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
    let dns_update = tablet_dns_cache(&raw)?;
    let (assets, available) = asset_service(root, dns_update.as_deref().unwrap_or(&raw))?;
    let updated = assets.or(dns_update);
    let disabled = checked_file(root, DISABLED)?;
    let mut overrides = None;
    if available && disabled.is_file() {
        let mut doc = unmarshal(&read_file(&disabled)?)?;
        let flags = doc.as_dictionary_mut().ok_or_else(|| errorf!("expected disabled.plist dictionary"))?;
        if flags.get(ASSET).and_then(plist::Value::as_boolean) == Some(true) {
            flags.remove(ASSET);
            overrides = Some(marshal_xml_indent(&doc)?);
        }
    }
    println!(
        "Tab S9: JetEngine asset job {}, disabled override change={}",
        if available { "present" } else { "missing" },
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
