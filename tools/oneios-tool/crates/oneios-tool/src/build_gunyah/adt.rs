// SPDX-License-Identifier: Apache-2.0
//! `build gunyah adt`: kernel.kc.adt and kernel.kc.trustcache for the boot disk.
//!
//! The device tree comes from UniXNU-droidvm's own generator (external/UniXNU-droidvm, the kernel's pin), run as
//! pinned code of that project with `python3 -I`, with Cris's arguments (build-oneios.sh stage adt-tc). The edits after
//! it are Cris's patch-adt-trustcache.py (crisazas/OneOS 732c97e, Apache-2.0) in Rust, on the XNU loader's ADT codec:
//! the GPU add-on's memory-map slot, the iPhone 15 Pro identity at 1179x2556 @3x, the SSD I/O throttle table, and the
//! image set's three trust caches merged with the GPU add-on's owner module.

use super::{checked, need, policies::decode_hex, Ctx, Result};
use oneios_common::job;
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::fs;
use std::path::Path;
use std::process::Command;
use xnuloader::Node;

/// The APFS volume UUID the boot matches as the root (Cris's ROOT_VOL_UUID).
const ROOT_VOLUME_UUID: &str = "BBA627F7-F5DC-47E9-BD09-F4186021465B";

/// Cris's make-droidvm-adt.py arguments: the S25's 4 GiB guest at 0x80000000, the SM8750 chip id.
const GENERATOR_ARGS: &[&str] = &[
    "--dram-base",
    "0x80000000",
    "--dram-size",
    "0x100000000",
    "--owned-memory-size",
    "0x18000000",
    "--panic-region",
    "top",
    "--dynamic",
    "--reclaim-memory",
    "--boot-video-mib",
    "32",
    "--kernel-ctrr-to-be-enabled",
    "0",
    "--chip-id",
    "0x8150",
    "--unique-chip-id",
    "0x1122334455667788",
    "--root-match-volume-uuid",
    ROOT_VOLUME_UUID,
    "--root-policies",
    "--trust-cache",
    "--ipad-identity",
    "--text-fixup",
    "dyld_shared_cache_arm64e.01,40b17a8,49008052,69008052",
    "--text-fixup",
    "dyld_shared_cache_arm64e.01,40b17bc,280080520895889a,680080521f2003d5",
];

/// The identity patch-adt-trustcache.py writes (Cris's build-oneios.sh): an iPhone 15 Pro (iPhone16,1).
pub(crate) struct Identity<'a> {
    pub artwork_subtype: u32,
    pub display_scale: u32,
    pub corner_radius: u32,
    pub memory_class: u32,
    pub product_id: &'a str,
    pub product_name: &'a str,
    pub serial: [(&'a str, &'a str); 5],
}

pub(crate) const IPHONE_15_PRO: Identity<'static> = Identity {
    artwork_subtype: 2556,
    display_scale: 3,
    corner_radius: 28,
    memory_class: 8,
    product_id: "4f2b231e0de7fd321395ca8a6a1d67fd435ab76f",
    product_name: "iPhone 15 Pro",
    serial: [
        ("serial-number", "G6T15PRO0001"),
        ("mlb-serial-number", "F1740100123456789"),
        ("model-number", "MTUX3LL/A"),
        ("region-info", "LL/A"),
        ("regulatory-model-number", "A2848"),
    ],
};

/// The Pro Max layout keys Cris removes, so UIKit lays out the 393x852 pt screen natively.
const PRO_MAX_KEYS: [&str; 7] = [
    "framebuffer-identifier",
    "chrome-identifier",
    "compatible-device-fallback",
    "sub-product-type",
    "fdr-product-type",
    "unique-model",
    "baseband-chipset",
];

/// iPhone18,2's NAND throttle table, so XNU does not use its rotating-disk delays on the virtio-mmio disks.
const SSD_THROTTLE: [(&str, u32); 4] = [
    ("kern.io_throttle_period_tier1", 5),
    ("kern.io_throttle_period_tier2", 15),
    ("kern.io_throttle_period_tier3", 20),
    ("kern.io_throttle_window_tier3", 100),
];

/// patch-adt-trustcache.py's set_prop: replace or append, and the length of the flat form becomes the value's (the
/// placeholder flag goes).
fn set(node: &mut Node, name: &str, value: &[u8]) -> Result<()> {
    node.set(name, value).map_err(|e| format!("/{name}: {e:?}"))?;
    if let Some(p) = node.props.iter_mut().find(|p| p.name == name.as_bytes()) {
        p.placeholder = false;
    }
    Ok(())
}

fn pad32(text: &str, name: &str) -> Result<Vec<u8>> {
    if text.is_empty() || text.len() >= 32 || !text.is_ascii() {
        return Err(format!("{name} must be 1 to 31 ASCII characters"));
    }
    let mut v = text.as_bytes().to_vec();
    v.resize(32, 0);
    Ok(v)
}

fn cstr(text: &str) -> Vec<u8> {
    let mut v = text.as_bytes().to_vec();
    v.push(0);
    v
}

/// Cris's patch_adt with the build's arguments: true when the tree changed.
pub(crate) fn patch_adt(root: &mut Node, id: &Identity) -> Result<bool> {
    let before = root.flatten();
    {
        let chosen = root.child_mut("chosen").ok_or("the ADT has no /chosen")?;
        let map = chosen.child_mut("memory-map").ok_or("the ADT has no /chosen/memory-map")?;
        if map.get("GpuAddon").is_none() {
            set(map, "GpuAddon", &[0; 16])?;
        }
        set(chosen, "display-scale", &id.display_scale.to_le_bytes())?;
    }
    {
        let product = root.child_mut("product").ok_or("the ADT has no /product")?;
        product.props.retain(|p| !PRO_MAX_KEYS.iter().any(|k| p.name == k.as_bytes()));
        set(product, "artwork-display-gamut", b"sRGB\0")?;
        set(product, "large-format-phone", &0u32.to_le_bytes())?;
        set(product, "product-name", &cstr(id.product_name))?;
        set(product, "product-description", &cstr(id.product_name))?;
        let pid = decode_hex(id.product_id)?;
        if pid.len() != 20 {
            return Err(format!("the product id is {} bytes, not 20", pid.len()));
        }
        set(product, "product-id", &pid)?;
        set(product, "device-perf-memory-class", &id.memory_class.to_le_bytes())?;
        set(product, "artwork-device-subtype", &id.artwork_subtype.to_le_bytes())?;
        let mut radius = id.corner_radius.to_le_bytes().to_vec();
        radius.extend_from_slice(&1u32.to_le_bytes());
        set(product, "display-corner-radius", &radius)?;
    }
    for (name, value) in id.serial {
        set(root, name, &pad32(value, name)?)?;
    }
    if let Some(defaults) = root.child_mut("defaults") {
        for (key, value) in SSD_THROTTLE {
            if defaults.get(key).map(|p| p.value.as_slice()) != Some(&value.to_le_bytes()[..]) {
                set(defaults, key, &value.to_le_bytes())?;
            }
        }
    }
    Ok(root.flatten() != before)
}

/// Cris's load_cdhashes: a .json file's "cdhashes", or the first 40-hex-digit word of each line (# comments).
pub(crate) fn cdhashes(path: &Path) -> Result<BTreeSet<[u8; 20]>> {
    let text = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let words: Vec<String> = if path.extension().and_then(|e| e.to_str()) == Some("json") {
        let json: serde_json::Value = serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
        json["cdhashes"]
            .as_array()
            .map(|a| a.iter().filter_map(|v| v.as_str()).map(|s| s.trim().to_owned()).collect())
            .unwrap_or_default()
    } else {
        text.lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
            .filter_map(|l| l.split_whitespace().next())
            .filter(|w| w.len() == 40)
            .map(str::to_owned)
            .collect()
    };
    words
        .iter()
        .map(|w| decode_hex(w)?.try_into().map_err(|_| format!("{}: a CDHash is not 20 bytes", path.display())))
        .collect()
}

/// Cris's build_v2_trustcache: the owner module (version 2, a UUID from the hashes, SHA-256 hash type).
pub(crate) fn owner_trust_cache(hashes: &BTreeSet<[u8; 20]>) -> Vec<u8> {
    let mut seed = b"oneos-ios-owner-tc:".to_vec();
    hashes.iter().for_each(|h| seed.extend_from_slice(h));
    let mut out = 2u32.to_le_bytes().to_vec();
    out.extend_from_slice(&Sha256::digest(&seed)[..16]);
    out.extend_from_slice(&(hashes.len() as u32).to_le_bytes());
    for h in hashes {
        out.extend_from_slice(h);
        out.extend_from_slice(&[2, 0, 0, 0]);
    }
    out
}

/// Cris's pack_multi_trustcache: the count, each module's offset, then the modules.
pub(crate) fn multi_trust_cache(modules: &[Vec<u8>]) -> Vec<u8> {
    let mut offset = 4 + 4 * modules.len() as u32;
    let mut out = (modules.len() as u32).to_le_bytes().to_vec();
    for m in modules {
        out.extend_from_slice(&offset.to_le_bytes());
        offset += m.len() as u32;
    }
    modules.iter().for_each(|m| out.extend_from_slice(m));
    out
}

pub(crate) fn build(ctx: &Ctx) -> Result<()> {
    let droidvm = ctx.external("UniXNU-droidvm")?;
    let generator = droidvm.join("scripts/make-droidvm-adt.py");
    let fdt = droidvm.join("package/crosvm-gunyah.dtb");
    let identity = ctx.root.join("out/kernel-inputs").join(&ctx.build).join("devicetree.bin");
    let trust = ctx.images.join("trust");
    need(&generator, "kernel/fetch.sh")?;
    need(&identity, "scripts/image/kernel-inputs.sh profiles/ios-27.0.1-iPhone18,2.toml")?;
    for n in ["static", "system", "app"] {
        need(&trust.join(format!("{n}.trustcache")), "oneios-tool build image ... --vm-backend gunyah")?;
    }
    let efi = ctx.efi();
    fs::create_dir_all(&efi).map_err(|e| format!("{}: {e}", efi.display()))?;
    let adt = efi.join("kernel.kc.adt");

    job::step("kernel.kc.adt (UniXNU-droidvm generator)");
    // Pinned code of UniXNU-droidvm, run in its own isolated mode (CLAUDE.md: other projects' pinned Python only).
    checked(
        Command::new("python3")
            .arg("-I")
            .arg(&generator)
            .arg("--fdt")
            .arg(&fdt)
            .args(GENERATOR_ARGS)
            .arg("--identity-tree")
            .arg(&identity)
            .arg("--output")
            .arg(&adt),
        "make-droidvm-adt.py",
    )?;
    let flat = fs::read(&adt).map_err(|e| format!("{}: {e}", adt.display()))?;
    let mut tree = Node::parse(&flat).map_err(|e| format!("{}: {e:?}", adt.display()))?;
    if patch_adt(&mut tree, &IPHONE_15_PRO)? {
        fs::write(&adt, tree.flatten()).map_err(|e| format!("{}: {e}", adt.display()))?;
    }

    job::step("kernel.kc.trustcache");
    let exe = std::env::current_exe().map_err(|e| format!("oneios-tool: {e}"))?;
    let mut modules = Vec::new();
    for n in ["static", "system", "app"] {
        let raw = efi.join(format!("{n}.raw.tc"));
        checked(
            Command::new(&exe).args(["image", "im4p"]).arg(trust.join(format!("{n}.trustcache"))).arg(&raw),
            "image im4p",
        )?;
        modules.push(fs::read(&raw).map_err(|e| format!("{}: {e}", raw.display()))?);
    }
    let owner =
        ctx.addon.with_file_name(format!("{}.cdhashes", ctx.addon.file_name().unwrap_or_default().to_string_lossy()));
    if owner.is_file() {
        let hashes = cdhashes(&owner)?;
        if !hashes.is_empty() {
            modules.push(owner_trust_cache(&hashes));
        }
    }
    let path = efi.join("kernel.kc.trustcache");
    fs::write(&path, multi_trust_cache(&modules)).map_err(|e| format!("{}: {e}", path.display()))?;
    println!("adt: {} and {} ({} modules)", adt.display(), path.display(), modules.len());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree() -> Node {
        let mut root = Node::new("device-tree");
        let chosen = root.add("chosen");
        chosen.add("memory-map");
        let product = root.add("product");
        product.set_str("unique-model", "D94").unwrap();
        product.set_u32("large-format-phone", 1).unwrap();
        product.set_u32("artwork-device-subtype", 2868).unwrap();
        let defaults = root.add("defaults");
        defaults.set_u32("kern.io_throttle_period_tier1", 85).unwrap();
        root
    }

    #[test]
    fn the_adt_gets_the_iphone_15_pro_identity() {
        let mut root = tree();
        assert!(patch_adt(&mut root, &IPHONE_15_PRO).unwrap());
        let chosen = root.child("chosen").unwrap();
        assert_eq!(chosen.child("memory-map").unwrap().get("GpuAddon").unwrap().value, [0; 16]);
        assert_eq!(chosen.get("display-scale").unwrap().u32(), Some(3));
        let product = root.child("product").unwrap();
        assert!(product.get("unique-model").is_none());
        assert_eq!(product.get("large-format-phone").unwrap().u32(), Some(0));
        assert_eq!(product.get("artwork-device-subtype").unwrap().u32(), Some(2556));
        assert_eq!(product.get("product-name").unwrap().str(), Some("iPhone 15 Pro"));
        assert_eq!(product.get("product-id").unwrap().value.len(), 20);
        assert_eq!(product.get("display-corner-radius").unwrap().value, [28, 0, 0, 0, 1, 0, 0, 0]);
        let serial = &root.get("serial-number").unwrap().value;
        assert_eq!((serial.len(), &serial[..12]), (32, &b"G6T15PRO0001"[..]));
        let defaults = root.child("defaults").unwrap();
        assert_eq!(defaults.get("kern.io_throttle_period_tier1").unwrap().u32(), Some(5));
        assert_eq!(defaults.get("kern.io_throttle_window_tier3").unwrap().u32(), Some(100));
        // A second run changes nothing, and the flat form reads back.
        assert!(!patch_adt(&mut root, &IPHONE_15_PRO).unwrap());
        assert_eq!(Node::parse(&root.flatten()).unwrap(), root);
    }

    #[test]
    fn a_tree_without_chosen_is_refused() {
        let mut root = Node::new("device-tree");
        root.add("product");
        assert!(patch_adt(&mut root, &IPHONE_15_PRO).is_err());
    }

    #[test]
    fn the_trust_caches_are_cris_layout() {
        let hashes: BTreeSet<[u8; 20]> = [[2u8; 20], [1u8; 20]].into();
        let owner = owner_trust_cache(&hashes);
        assert_eq!(owner.len(), 4 + 16 + 4 + 2 * 24);
        assert_eq!(&owner[..4], &2u32.to_le_bytes());
        assert_eq!(&owner[20..24], &2u32.to_le_bytes());
        assert_eq!(&owner[24..44], &[1u8; 20], "sorted");
        assert_eq!(&owner[44..48], &[2, 0, 0, 0]);
        let multi = multi_trust_cache(&[vec![9; 3], owner.clone()]);
        let word = |i: usize| u32::from_le_bytes(multi[i..i + 4].try_into().unwrap());
        assert_eq!((word(0), word(4), word(8)), (2, 12, 15));
        assert_eq!(&multi[15..], &owner[..]);
    }

    #[test]
    fn cdhashes_come_from_lines_or_json() {
        let dir = std::env::temp_dir().join(format!("gunyah-cdh-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let a = "aa".repeat(20);
        let b = "BB".repeat(20);
        let text = dir.join("x.cdhashes");
        fs::write(&text, format!("# owner\n{a} Metal\nshort one\n{b}\n{a}\n")).unwrap();
        assert_eq!(cdhashes(&text).unwrap().len(), 2);
        let json = dir.join("x.json");
        fs::write(&json, format!("{{\"cdhashes\": [\" {a} \"]}}")).unwrap();
        assert_eq!(cdhashes(&json).unwrap().into_iter().next(), Some([0xaa; 20]));
        fs::remove_dir_all(&dir).unwrap();
    }
}
