//! The supported OneiOS host phones, as `lib/devices.json` for the OneOS app's device-support check and the switch's
//! host-row warning. The source of truth is `runtime/bridges/hw/host_device.rs`; [`crate::host::TABLE`] mirrors it and
//! `table_matches_the_bridges` keeps the two in sync, so this manifest always says what this tree's xnuhost knows.
//!
//! `oneios-tool devices --json` prints the manifest; `runtime/package.sh` writes it as `lib/devices.json` in every
//! runtime package, beside `lib/switches.json`. A phone added to the host table is in the manifest with no other change.
//! The same manifest is committed at the repo root as `devices.json` (the OneOS app fetches it from
//! raw.githubusercontent.com before any runtime is staged); `the_committed_devices_json_matches_the_table` below keeps
//! that committed copy byte for byte with this tree's host table.

use std::path::PathBuf;

use clap::Parser;
use serde_json::{json, Value};

use crate::host::HostDevice;

#[derive(Parser)]
pub struct DevicesCli {
    /// print the device manifest as JSON (`lib/devices.json`), else a human table
    #[arg(long)]
    pub json: bool,
    /// a runtime folder the manifest is for; accepted for symmetry with `switches` (the table here is built-in)
    #[arg(long)]
    pub runtime: Option<PathBuf>,
}

pub fn devices_main(cli: DevicesCli) -> i32 {
    let table = crate::host::TABLE;
    if cli.json {
        println!("{}", serde_json::to_string_pretty(&manifest_json()).unwrap_or_default());
    } else {
        for e in table {
            println!("{:<22} {}", e.name, e.label);
        }
    }
    0
}

/// The complete `devices.json` / `lib/devices.json` manifest: supported host devices (with per-device
/// `tested`, `takeover`, `note`, and offered `images` build ids) plus the `images` catalog (`24C69`, `24B156`, `24A446`, `20F66`).
pub fn manifest_json() -> Value {
    let list: Vec<Value> = crate::host::TABLE.iter().map(device_json).collect();
    json!({
        "devices": list,
        "images": images_json(),
    })
}

/// Offered iOS / iPadOS image build choices, recommended/latest first (moved out of OneOS's hardcoded Kotlin `OneiosImageChoice` table).
fn images_json() -> Vec<Value> {
    vec![
        json!({
            "build": "24C69",
            "version": "27.3",
            "kernel_build": "24C69",
            "profile": "runtime/lib/profiles/ios-27.3-iPhone18-2.toml",
            "download_bytes": 11_921_783_934u64,
            "room_bytes": 36u64 << 30,
            "not_booted": false,
        }),
        json!({
            "build": "24B156",
            "version": "27.2.1",
            "kernel_build": "24B156",
            "profile": "runtime/lib/profiles/ios-27.2.1-iPhone18-2.toml",
            "download_bytes": 11_718_249_424u64,
            "room_bytes": 36u64 << 30,
            "not_booted": false,
        }),
        json!({
            "build": "24A446",
            "version": "27.0.1",
            "kernel_build": "24A446",
            "profile": "runtime/lib/profiles/ios-27.0.1-iPhone18-2.toml",
            "download_bytes": 11_382_548_957u64,
            "room_bytes": 34u64 << 30,
            "not_booted": false,
        }),
        json!({
            "build": "20F66",
            "version": "16.5",
            "kernel_build": "24A446",
            "profile": "runtime/lib/profiles/ios-16.5-a56.toml",
            "download_bytes": 5_825_842_914u64,
            "room_bytes": 24u64 << 30,
            "not_booted": true,
        }),
        json!({
            "build": "ipados-24B156",
            "version": "27.2.1",
            "os": "iPadOS",
            "kernel_build": "ipados-24B156",
            "profile": "runtime/lib/profiles/ipados-27.2.1-iPad17-3.toml",
            "download_bytes": 10_848_660_040u64,
            "room_bytes": 34u64 << 30,
            "not_booted": true,
        }),
        json!({
            "build": "ipados-24A446",
            "version": "27.0.1",
            "os": "iPadOS",
            "kernel_build": "ipados-24A446",
            "profile": "runtime/lib/profiles/ipados-27.0.1-iPad17-3.toml",
            "download_bytes": 10_647_176_989u64,
            "room_bytes": 32u64 << 30,
            "not_booted": true,
        }),
    ]
}

fn device_tested(name: &str) -> bool {
    name == "galaxy-s24-ultra"
}

const NATIVE_IMAGES: &[&str] = &["24C69", "24B156"];

fn device_images(name: &str) -> &'static [&'static str] {
    match name {
        "galaxy-a56" | "galaxy-a55" | "galaxy-a35" => &["20F66"],
        // 24B156 is unfinished groundwork (no J820 pins, class/prelink records or kernel build), so it is listed
        // in the image catalog but not offered to the device until those pieces exist.
        "galaxy-tab-s9-wifi" => &["ipados-24A446"],
        // iKernel has run iOS 27.3 (24C69, the default) and 27.2.1 (24B156) on the Exynos S24 (2026-12-21);
        // S25 FE shares Exynos 2400 (s5e9945) / Xclipse 940 and mirrors its iKernel defaults.
        "galaxy-s25-fe" | "galaxy-s24-exynos" => NATIVE_IMAGES,
        _ => &["24C69", "24B156", "24A446"],
    }
}

fn device_note(name: &str) -> Option<&'static str> {
    match name {
        "galaxy-s24-ultra" => None,
        "redmagic-11-pro-plus" => Some("REDMAGIC 11 Pro+ (NX809J) requires iKernel and hardware Metal. Home Screen, display, touch, GPU acceleration and Android return were reported on iOS 27.3 with the automatic profile. Native data, calls and microphone remain experimental."),
        "galaxy-s26-ultra" => Some("On the Galaxy S26 Ultra iOS ran only in another fork's root-only test, never through this switch; its watchdog hand-off and the return to One UI in place are not verified there. A return that fails restarts the phone into One UI."),
        "galaxy-s25-ultra" => Some("On the Galaxy S25 Ultra this app makes and starts iOS 27.2.1 (24B156) with OneiOS's galaxy-s25-ultra host row; another fork reports sessions and a return in place on an SM-S938B, but this switch, its watchdog hand-off and the return to One UI in place are not verified on a Galaxy S25 Ultra here. A return that fails restarts the phone into One UI."),
        "galaxy-s25-plus" => Some("On the Galaxy S25+ this app makes and starts iOS 27.2.1 (24B156) with OneiOS's galaxy-s25-plus host row (1440x3120@120 fallback); this switch, its watchdog hand-off and the return to One UI in place are not verified on a Galaxy S25+ here. A return that fails restarts the phone into One UI."),
        "galaxy-s25" => Some("On the Galaxy S25 this app makes and starts iOS 27.2.1 (24B156) with OneiOS's galaxy-s25 host row (1080x2340@120 fallback); this switch, its watchdog hand-off and the return to One UI in place are not verified on a Galaxy S25 here. A return that fails restarts the phone into One UI."),
        "galaxy-flip6" => Some("Galaxy Z Flip6 is an experimental hosted profile (1080x2640@120 main-panel fallback). An iOS boot, main-panel touch and in-place return to One UI are not verified. The cover screen and takeover are not supported."),
        "galaxy-s23" => Some("On the Galaxy S23 this app makes and starts iOS 27.2.1 (24B156) with OneiOS's galaxy-s23 host row (1080x2340@120 fallback; the SM-S911 base, dm1q, SM8550; the S23+ and S23 Ultra use their own galaxy-s23-plus and galaxy-s23-ultra host rows); this switch, its watchdog hand-off and the return to One UI in place are not verified on a Galaxy S23 here. A return that fails restarts the phone into One UI."),
        "galaxy-s23-ultra" => Some("On the Galaxy S23 Ultra (SM-S918 / dm3q, SM8550, 1440x3088@120 fallback), a report on SM-S918U1 (issue #531) booted iOS 27.3 (24C69) in iKernel with Home Screen, display, touch, and hardware GPU acceleration verified at 120 Hz. Post-0.1.114 App Store stability and clean in-place return to One UI are still being confirmed, so this profile stays experimental. A return that fails restarts the phone into One UI."),
        "galaxy-s22" => Some("Galaxy S22 (au SCG13 / SCG13 / SM8450) requires iKernel and hardware Metal. Home Screen, display, touch and return were reported on iOS 27.3 with the automatic profile."),
        "galaxy-s22-plus" => Some("The Snapdragon Galaxy S22+ (SM-S906 / g0q / SM8450) has an experimental hosted-only profile. Boot and graphics are unverified on hardware; takeover is not supported."),
        "galaxy-tab-s9-wifi" => Some("Galaxy Tab S9 Wi-Fi (SM-X710) with iPadOS 27.0.1 (iPad17,3). Hosted mode reached the Home Screen and returned to One UI. Native iKernel with DRM takeover is experimental and untested."),
        "galaxy-s22-ultra" => Some("The Snapdragon Galaxy S22 Ultra (SM-S908 / b0q / SM8450) has an experimental profile. Measured on SM-S908U1: 1440x3088@120 panel, 5.10 kernel, ~12 GB RAM. Takeover boots on SM-S908U1."),
        "galaxy-s26" | "galaxy-s26-exynos" => Some("On the Galaxy S26 this app makes and starts iOS 27.2.1 (24B156) with OneiOS's galaxy-s26 / galaxy-s26-exynos host row (1080x2340@120 fallback); another fork reports a session and a return in place on the SC-51G, but this switch, its watchdog hand-off and the return to One UI in place are not verified on a Galaxy S26 here. A return that fails restarts the phone into One UI."),
        "galaxy-s24-exynos" => Some("On the Exynos Galaxy S24 (SM-S921B) this app makes iOS 27.3 (24C69) or 27.2.1 (24B156) and starts it with engine=ikernel (iKernel takeover): a contributor's SM-S921B ran sessions of up to 30 minutes at 120 Hz with touch and the camera, reclaiming into zram during the session, and returned to One UI in place each time. Hosted XNU stays 2D. A return that fails restarts the phone into One UI."),
        "galaxy-a35" => Some("Experimental hosted-only Galaxy A35 5G (SM-A356B, Exynos 1380): iOS 16.5 (20F66), 2D display. A contributor reached the lock screen; touch and return to One UI still need verification."),
        "galaxy-a56" => Some("On the Galaxy A56 this app makes and starts iOS 16.5 (20F66), not iOS 27. iOS 16.5 reached the lock screen there only in another fork (Musicalista/OneiOS-A56), and touch did not work there; this app's A56 path has not run on an A56 yet. A return that fails restarts the phone into One UI."),
        "galaxy-s25-fe" => Some("Experimental Galaxy S25 FE (SM-S731* / r13s, Exynos 2400 / s5e9945): offers iOS 27.3 (24C69) and 27.2.1 (24B156) with iKernel settings aligned to the Exynos Galaxy S24 (1080x2340@120 fallback, treble display/haptics, pitch scanout, proactive zram reclaim); hosted XNU stays 2D. Boot, touch, hardware bridges, and in-place return to One UI are not yet verified on an S25 FE. A return that fails restarts the phone into One UI."),
        _ => None,
    }
}

/// One host device as a manifest object (the fields the app's device-support check and the switch's warning read).
fn device_json(e: &HostDevice) -> Value {
    let mut obj = json!({
        "name": e.name,
        "label": e.label,
        // Older apps read 'models' as prefixes and unlock the engine picker on any match.
        // Leave those clients on automatic detection, which already requests ikernel-metal.
        "models": if e.requires_metal() { &[] } else { e.models },
        "devices": e.devices,
        "socs": e.socs,
        "platforms": e.platforms,
        "takeover": e.takeover,
        "tested": device_tested(e.name),
        "images": if e.requires_metal() { NATIVE_IMAGES } else { device_images(e.name) },
    });
    if e.requires_metal() {
        obj["exact_models"] = json!(e.models);
        obj["requires_metal"] = json!(true);
    }
    if let Some(vendor) = e.required_soc_manufacturer() {
        obj["soc_manufacturer"] = json!(vendor);
    }
    if let Some(note) = device_note(e.name) {
        obj["note"] = json!(note);
    }
    obj
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The manifest committed at the repo root as `devices.json` (the OneOS app fetches it from
    /// raw.githubusercontent.com/akshaynexus/OneiOS/main/devices.json when no runtime is staged yet) is exactly what
    /// this tree's host table prints: byte for byte, as `oneios-tool devices --json` writes it. A host-row change
    /// without a refreshed commit fails here, with the one command that refreshes it.
    #[test]
    fn the_committed_devices_json_matches_the_table() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../../devices.json");
        let committed = std::fs::read_to_string(&path).unwrap_or_else(|e| {
            panic!(
                "cannot read the repo's devices.json ({}): {e}; regenerate it with \
                 `cargo run --release --manifest-path tools/oneios-tool/Cargo.toml -- devices --json > devices.json` and commit it",
                path.display()
            )
        });
        let value = manifest_json();
        // `devices --json` prints the value pretty-printed with a trailing newline; the committed file is its output.
        let want = format!("{}\n", serde_json::to_string_pretty(&value).unwrap_or_default());
        assert!(
            committed == want,
            "the repo's devices.json is stale (the host table in runtime/bridges/hw/host_device.rs moved): regenerate it with \
             `cargo run --release --manifest-path tools/oneios-tool/Cargo.toml -- devices --json > devices.json` and commit it"
        );
    }

    #[test]
    fn a55_only_offers_ios_16() {
        assert_eq!(device_images("galaxy-a55"), &["20F66"]);
        assert_eq!(device_images("galaxy-a35"), &["20F66"]);
    }

    #[test]
    fn s25_fe_offers_24c69_and_24b156_and_stays_experimental() {
        assert_eq!(device_images("galaxy-s25-fe"), &["24C69", "24B156"]);
        assert!(!device_tested("galaxy-s25-fe"));
        let v = manifest_json();
        let devices = v["devices"].as_array().expect("devices array");
        let fe = devices.iter().find(|d| d["name"] == "galaxy-s25-fe").expect("galaxy-s25-fe row in manifest");
        assert_eq!(fe["models"], json!(["SM-S731"]));
        assert_eq!(fe["devices"], json!(["r13s"]));
        assert_eq!(fe["socs"], json!(["s5e9945"]));
        assert_eq!(fe["platforms"], json!(["erd9945"]));
        assert_eq!(fe["takeover"], false);
        assert_eq!(fe["tested"], false);
        assert_eq!(fe["images"], json!(["24C69", "24B156"]));
        let note = fe["note"].as_str().expect("galaxy-s25-fe warning note");
        assert!(
            note.contains("Galaxy S25 FE")
                && note.contains("24C69")
                && note.contains("24B156")
                && note.contains("iKernel")
        );
    }

    #[test]
    fn native_only_rows_keep_legacy_clients_on_automatic_detection() {
        let manifest = manifest_json();
        let devices = manifest["devices"].as_array().unwrap();
        for (name, model, soc, platform, vendor) in [
            ("galaxy-s22", "SCG13", "SM8450", "taro", None),
            ("redmagic-11-pro-plus", "NX809J", "SM8850", "canoe", Some("QTI")),
        ] {
            let row = devices.iter().find(|row| row["name"] == name).unwrap();
            assert_eq!(row["models"], json!([]));
            assert_eq!(row["exact_models"], json!([model]));
            assert_eq!(row["devices"], json!([model]));
            assert_eq!(row["socs"], json!([soc]));
            assert_eq!(row["platforms"], json!([platform]));
            assert_eq!(row["soc_manufacturer"].as_str(), vendor);
            assert_eq!(row["requires_metal"], true);
            assert_eq!(row["tested"], false);
            assert_eq!(row["takeover"], false);
            assert_eq!(row["images"], json!(["24C69", "24B156"]));
            let note = row["note"].as_str().unwrap();
            assert!(note.contains("iKernel and hardware Metal") && note.contains("automatic profile"));
        }
    }

    #[test]
    fn the_manifest_lists_every_host_row() {
        let v = manifest_json();
        let name = |i: usize| v["devices"][i]["name"].as_str().unwrap();
        // The home device first, and the S23 (issue #111) present among the host rows, matching host.rs's TABLE.
        assert_eq!(name(0), "galaxy-s24-ultra");
        assert_eq!(v["devices"][0]["tested"], true);
        assert_eq!(crate::host::TABLE.len(), v["devices"].as_array().unwrap().len());
        let devices = v["devices"].as_array().unwrap();
        let s23 =
            devices.iter().find(|d| d["name"] == "galaxy-s23").expect("the galaxy-s23 host row is in the manifest");
        assert_eq!(s23["models"][0], "SM-S911");
        assert_eq!(s23["socs"][0], "SM8550");
        assert_eq!(s23["takeover"], true);
        assert_eq!(s23["tested"], false);
        assert!(s23["note"].as_str().is_some_and(|n| n.contains("Galaxy S23")));
        let tabs9 = devices
            .iter()
            .find(|d| d["name"] == "galaxy-tab-s9-wifi")
            .expect("the galaxy-tab-s9-wifi host row is in the manifest");
        assert_eq!(tabs9["models"][0], "SM-X710");
        assert_eq!(tabs9["devices"][0], "gts9wifi");
        assert_eq!(tabs9["socs"][0], "SM8550");
        assert_eq!(tabs9["takeover"], true);
        assert_eq!(tabs9["tested"], false);
        assert_eq!(tabs9["images"], json!(["ipados-24A446"]));
        assert_eq!(v["images"].as_array().unwrap().len(), 6);
        assert!(s23["note"].as_str().is_some_and(|n| !n.contains("have no OneiOS host row yet")));
        let s23_ultra = devices
            .iter()
            .find(|d| d["name"] == "galaxy-s23-ultra")
            .expect("the galaxy-s23-ultra host row is in the manifest");
        assert_eq!(s23_ultra["models"], json!(["SM-S918"]));
        assert_eq!(s23_ultra["devices"], json!(["dm3q"]));
        assert_eq!(s23_ultra["socs"], json!(["SM8550"]));
        assert_eq!(s23_ultra["platforms"], json!(["kalama"]));
        assert_eq!(s23_ultra["takeover"], false);
        assert_eq!(s23_ultra["tested"], false);
        let note = s23_ultra["note"].as_str().expect("galaxy-s23-ultra note");
        assert!(note.contains("SM-S918U1") && note.contains("24C69") && note.contains("120 Hz"));
        assert_eq!(v["images"][0]["build"], "24C69");
    }
}
