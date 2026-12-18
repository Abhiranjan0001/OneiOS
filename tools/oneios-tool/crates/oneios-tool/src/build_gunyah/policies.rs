// SPDX-License-Identifier: Apache-2.0
//! `build gunyah policies`: the owner key and the verified root of the three system images.
//!
//! Ported from Cris's build-root-policies.py (crisazas/OneOS 732c97e, Apache-2.0) and VerifiedRoot's
//! tools/manifest.py (external/Droid-VM-UniXNU/kits/VerifiedRoot, BSD-2-Clause-Patent, VerifiedRoot contributors):
//! the same keys, anchor, manifests and bundle, byte for byte. openssl makes the key and the signature, as there.
//!
//! out/gunyah/verified-root:
//!   keys/owner.pem, keys/owner-public.pem   the owner's RSA-3072 key (made once, kept)
//!   RootAnchor.c                           the public key the kernel trusts (kernel/build-native-vm.sh reads it)
//!   BUILD/{OS,SystemOS,App}/manifest.bin   each image's signed block hashes
//!   root-policies.bin                      the three manifests in one bundle (the boot disk's kernel.kc.vroot)

use super::{need, Ctx, Result};
use oneios_common::job;
use rayon::prelude::*;
use sha2::{Digest, Sha256};
use std::fs;
use std::io::{Read, Write};
use std::path::Path;
use std::process::Command;

/// VerifiedRoot's block: one SHA-256 per 4 KiB of the image.
const BLOCK: usize = 4096;
/// The verified roots, in the order the bundle holds them: the image manifest's role and the folder name.
const ROLES: [(&str, &str); 3] = [("os", "OS"), ("systemos", "SystemOS"), ("app", "App")];

/// One image of the image set's manifest.json.
#[derive(Debug, PartialEq)]
pub(crate) struct Image {
    pub path: String,
    pub size: u64,
    pub sha256: String,
    pub volume_uuid: [u8; 16],
}

fn openssl(args: &[&str], what: &str) -> Result<Vec<u8>> {
    let out = Command::new("openssl").args(args).output().map_err(|e| format!("openssl: {e}"))?;
    if out.status.success() {
        Ok(out.stdout)
    } else {
        Err(format!("{what}: openssl {}: {}", args.join(" "), String::from_utf8_lossy(&out.stderr).trim()))
    }
}

/// manifest.py's public_anchor: "VROOTKEY", the 384-byte modulus, then the exponent 65537 (3 bytes).
pub(crate) fn anchor_from(modulus_line: &str, text: &str) -> Result<Vec<u8>> {
    let exponent_ok = text.lines().any(|line| {
        let line = line.trim().to_ascii_lowercase();
        line.strip_prefix("exponent: 65537").is_some_and(|rest| !rest.starts_with(|c: char| c.is_ascii_digit()))
    });
    if !exponent_ok {
        return Err("the owner key's exponent is not 65537".into());
    }
    let hex = modulus_line.trim().split_once('=').map(|(_, h)| h).ok_or("openssl printed no modulus")?;
    let modulus = decode_hex(hex)?;
    if modulus.len() != 384 || modulus[0] & 0x80 == 0 || modulus[383] & 1 == 0 {
        return Err("the owner key is not a 3072-bit RSA key".into());
    }
    let mut anchor = b"VROOTKEY".to_vec();
    anchor.extend_from_slice(&modulus);
    anchor.extend_from_slice(&[1, 0, 1]);
    Ok(anchor)
}

pub(crate) fn decode_hex(text: &str) -> Result<Vec<u8>> {
    let text = text.trim();
    if text.len() % 2 != 0 || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(format!("not hex: {text:.40}"));
    }
    Ok((0..text.len()).step_by(2).map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap()).collect())
}

/// Cris's RootAnchor.c, which kernel/build-native-vm.sh compiles into the kernel's verified root.
pub(crate) fn anchor_c(anchor: &[u8]) -> String {
    let bytes: Vec<String> = anchor.iter().map(u8::to_string).collect();
    format!("#include <stdint.h>\nconst uint8_t verified_root_key[{}] = {{{}}};\n", anchor.len(), bytes.join(","))
}

fn parse_uuid(text: &str) -> Result<[u8; 16]> {
    let hex: String = text.chars().filter(|c| *c != '-').collect();
    let bytes = decode_hex(&hex)?;
    bytes.try_into().map_err(|_| format!("not a UUID: {text}"))
}

/// The os, systemos and app entries of the image set's manifest.json.
pub(crate) fn images(manifest: &serde_json::Value) -> Result<Vec<Image>> {
    let files = manifest["files"].as_array().ok_or("manifest.json has no files list")?;
    ROLES
        .iter()
        .map(|(role, _)| {
            let entry = files
                .iter()
                .find(|f| f["role"].as_str() == Some(role))
                .ok_or_else(|| format!("manifest.json has no {role} image"))?;
            let text = |key: &str| entry[key].as_str().map(str::to_owned).ok_or(format!("{role}: no {key}"));
            Ok(Image {
                path: text("path")?,
                size: entry["size"].as_u64().ok_or(format!("{role}: no size"))?,
                sha256: text("sha256")?.to_ascii_lowercase(),
                volume_uuid: parse_uuid(
                    entry["apfs"]["volumes"][0]["uuid"].as_str().ok_or(format!("{role}: no APFS volume UUID"))?,
                )?,
            })
        })
        .collect()
}

/// manifest.py's header: '<8s4I2Q16s32s32s32sQ' (160 bytes).
pub(crate) fn header(image: &Image, count: u64, image_hash: &[u8], table_hash: &[u8], anchor: &[u8]) -> Vec<u8> {
    let mut h = Vec::with_capacity(160);
    h.extend_from_slice(b"VROOT01\0");
    for n in [1u32, 160, BLOCK as u32, 0] {
        h.extend_from_slice(&n.to_le_bytes());
    }
    h.extend_from_slice(&image.size.to_le_bytes());
    h.extend_from_slice(&count.to_le_bytes());
    h.extend_from_slice(&image.volume_uuid);
    h.extend_from_slice(image_hash);
    h.extend_from_slice(table_hash);
    h.extend_from_slice(&Sha256::digest(anchor));
    h.extend_from_slice(&1u64.to_le_bytes());
    debug_assert_eq!(h.len(), 160);
    h
}

/// Cris's bundle: "VROOTB01", version 1, the count and the total size, then (offset, length) of each manifest.
pub(crate) fn bundle(manifests: &[Vec<u8>]) -> Vec<u8> {
    let mut cursor = 32 + 16 * manifests.len() as u64;
    let mut table = Vec::new();
    for m in manifests {
        table.extend_from_slice(&cursor.to_le_bytes());
        table.extend_from_slice(&(m.len() as u64).to_le_bytes());
        cursor += m.len() as u64;
    }
    let mut out = Vec::with_capacity(cursor as usize);
    out.extend_from_slice(b"VROOTB01");
    for n in [1u64, manifests.len() as u64, cursor] {
        out.extend_from_slice(&n.to_le_bytes());
    }
    out.extend_from_slice(&table);
    for m in manifests {
        out.extend_from_slice(m);
    }
    out
}

/// The block hashes of an image of exactly `image.size` bytes, its SHA-256 and the hash table's SHA-256.
fn hash_blocks(path: &Path, image: &Image, name: &str) -> Result<(Vec<u8>, Vec<u8>, Vec<u8>)> {
    let actual = fs::metadata(path).map_err(|e| format!("{}: {e}", path.display()))?.len();
    if actual != image.size || image.size == 0 {
        return Err(format!("{}: {actual} bytes, manifest.json says {}", path.display(), image.size));
    }
    let mut file = fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let count = image.size.div_ceil(BLOCK as u64);
    let progress = job::Progress::new(&format!("hash {name}"), "MiB", image.size >> 20);
    let (mut image_hash, mut table_hash) = (Sha256::new(), Sha256::new());
    let mut table = Vec::with_capacity(count as usize * 32);
    let mut chunk = vec![0u8; 64 << 20];
    let mut left = image.size;
    while left > 0 {
        let n = left.min(chunk.len() as u64) as usize;
        file.read_exact(&mut chunk[..n]).map_err(|e| format!("{}: {e}", path.display()))?;
        image_hash.update(&chunk[..n]);
        let digests: Vec<[u8; 32]> = chunk[..n].par_chunks(BLOCK).map(|b| Sha256::digest(b).into()).collect();
        for d in &digests {
            table_hash.update(d);
            table.extend_from_slice(d);
        }
        left -= n as u64;
        progress.add((n >> 20) as u64);
    }
    Ok((table, image_hash.finalize().to_vec(), table_hash.finalize().to_vec()))
}

/// manifest.py's make: the signed header, the signature and the block hashes in manifest.bin; trusted-key.bin.
fn sign(ctx: &Ctx, image: &Image, name: &str, anchor: &[u8], keys: (&Path, &Path)) -> Result<Vec<u8>> {
    let path = ctx.images.join(&image.path);
    let (table, image_hash, table_hash) = hash_blocks(&path, image, name)?;
    let hex: String = image_hash.iter().map(|b| format!("{b:02x}")).collect();
    if hex != image.sha256 {
        return Err(format!("{name}: {} has SHA-256 {hex}, manifest.json says {}", path.display(), image.sha256));
    }
    let dir = ctx.verified_root().join(&ctx.build).join(name);
    fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let head = header(image, (table.len() / 32) as u64, &image_hash, &table_hash, anchor);
    let (header_path, signature_path) = (dir.join("header.bin"), dir.join("signature.bin"));
    fs::write(&header_path, &head).map_err(|e| format!("{}: {e}", header_path.display()))?;
    let (key, public) = keys;
    let (h, s, k, p) = (
        header_path.to_string_lossy().into_owned(),
        signature_path.to_string_lossy().into_owned(),
        key.to_string_lossy().into_owned(),
        public.to_string_lossy().into_owned(),
    );
    openssl(&["dgst", "-sha256", "-sign", &k, "-out", &s, &h], "sign")?;
    let signature = fs::read(&signature_path).map_err(|e| format!("{s}: {e}"))?;
    if signature.len() != 384 {
        return Err(format!("{name}: the signature is {} bytes, not 384", signature.len()));
    }
    openssl(&["dgst", "-sha256", "-verify", &p, "-signature", &s, &h], "verify")?;
    let mut manifest = head;
    manifest.extend_from_slice(&signature);
    manifest.extend_from_slice(&table);
    let mpath = dir.join("manifest.bin");
    let mut out = fs::File::create(&mpath).map_err(|e| format!("{}: {e}", mpath.display()))?;
    out.write_all(&manifest).map_err(|e| format!("{}: {e}", mpath.display()))?;
    fs::write(dir.join("trusted-key.bin"), anchor).map_err(|e| format!("{}: {e}", dir.display()))?;
    Ok(manifest)
}

pub(crate) fn build(ctx: &Ctx) -> Result<()> {
    job::step("verified root");
    let manifest_path = ctx.images.join("manifest.json");
    need(&manifest_path, "oneios-tool build image ... --vm-backend gunyah")?;
    let manifest: serde_json::Value =
        serde_json::from_slice(&fs::read(&manifest_path).map_err(|e| format!("{}: {e}", manifest_path.display()))?)
            .map_err(|e| format!("{}: {e}", manifest_path.display()))?;
    let list = images(&manifest)?;

    let out = ctx.verified_root();
    let keys = out.join("keys");
    fs::create_dir_all(&keys).map_err(|e| format!("{}: {e}", keys.display()))?;
    let (key, public) = (keys.join("owner.pem"), keys.join("owner-public.pem"));
    let (k, p) = (key.to_string_lossy().into_owned(), public.to_string_lossy().into_owned());
    if !key.is_file() || !public.is_file() {
        job::step("owner key (RSA-3072)");
        openssl(&["genrsa", "-out", &k, "3072"], "owner key")?;
        openssl(&["rsa", "-in", &k, "-pubout", "-out", &p], "owner public key")?;
    }
    let text = String::from_utf8_lossy(&openssl(&["rsa", "-pubin", "-in", &p, "-text", "-noout"], "key")?).into_owned();
    let modulus =
        String::from_utf8_lossy(&openssl(&["rsa", "-pubin", "-in", &p, "-modulus", "-noout"], "key")?).into_owned();
    let anchor = anchor_from(&modulus, &text)?;
    let anchor_path = out.join("RootAnchor.c");
    fs::write(&anchor_path, anchor_c(&anchor)).map_err(|e| format!("{}: {e}", anchor_path.display()))?;

    let mut manifests = Vec::new();
    for (image, (_, name)) in list.iter().zip(ROLES) {
        let dir = out.join(&ctx.build).join(name);
        let cached = fs::read(dir.join("trusted-key.bin")).ok().as_deref() == Some(anchor.as_slice());
        match fs::read(dir.join("manifest.bin")) {
            Ok(data)
                if cached
                    && data
                        .get(56..88)
                        .is_some_and(|h| h.iter().map(|b| format!("{b:02x}")).collect::<String>() == image.sha256) =>
            {
                manifests.push(data)
            }
            _ => manifests.push(sign(ctx, image, name, &anchor, (&key, &public))?),
        }
    }
    let path = out.join("root-policies.bin");
    fs::write(&path, bundle(&manifests)).map_err(|e| format!("{}: {e}", path.display()))?;
    println!("verified root: {} and {}", anchor_path.display(), path.display());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn modulus() -> String {
        let mut m = vec![0x5au8; 384];
        m[0] = 0xc1;
        m[383] = 0x0f;
        format!("Modulus={}\n", m.iter().map(|b| format!("{b:02X}")).collect::<String>())
    }

    #[test]
    fn the_anchor_is_verified_roots() {
        let anchor =
            anchor_from(&modulus(), "Public-Key: (3072 bit)\nModulus:\n ...\nExponent: 65537 (0x10001)\n").unwrap();
        assert_eq!(anchor.len(), 395);
        assert_eq!(&anchor[..8], b"VROOTKEY");
        assert_eq!(anchor[8], 0xc1);
        assert_eq!(&anchor[392..], &[1, 0, 1]);
        assert!(anchor_from(&modulus(), "Exponent: 3 (0x3)").is_err());
        assert!(anchor_from(&modulus(), "Exponent: 655370").is_err());
        assert!(anchor_from("Modulus=C1", "Exponent: 65537").is_err());
    }

    #[test]
    fn root_anchor_c_is_cris_layout() {
        assert_eq!(anchor_c(&[1, 2, 255]), "#include <stdint.h>\nconst uint8_t verified_root_key[3] = {1,2,255};\n");
    }

    #[test]
    fn the_bundle_is_cris_layout() {
        let b = bundle(&[vec![0xaa; 3], vec![0xbb; 5]]);
        assert_eq!(&b[..8], b"VROOTB01");
        let word = |i: usize| u64::from_le_bytes(b[i..i + 8].try_into().unwrap());
        assert_eq!((word(8), word(16), word(24)), (1, 2, 32 + 32 + 8));
        assert_eq!((word(32), word(40), word(48), word(56)), (64, 3, 67, 5));
        assert_eq!(b.len(), 72);
        assert_eq!(&b[64..67], &[0xaa; 3]);
    }

    #[test]
    fn the_header_is_160_bytes_with_the_sha_at_56() {
        let image = Image { path: "os.img".into(), size: 8192, sha256: String::new(), volume_uuid: [7; 16] };
        let h = header(&image, 2, &[0x11; 32], &[0x22; 32], b"key");
        assert_eq!(h.len(), 160);
        assert_eq!(&h[..8], b"VROOT01\0");
        assert_eq!(&h[40..56], &[7; 16]);
        assert_eq!(&h[56..88], &[0x11; 32]);
        assert_eq!(&h[88..120], &[0x22; 32]);
        assert_eq!(u64::from_le_bytes(h[152..].try_into().unwrap()), 1);
    }

    #[test]
    fn the_image_manifest_gives_three_roots_in_order() {
        let entry = |role: &str, path: &str| {
            serde_json::json!({"role": role, "path": path, "size": 4096, "sha256": "AB",
                "apfs": {"volumes": [{"uuid": "BBA627F7-F5DC-47E9-BD09-F4186021465B"}]}})
        };
        let m = serde_json::json!({"files": [entry("app", "app.img"), entry("os", "os.img"),
            entry("seed", "data.seed"), entry("systemos", "systemos.img")]});
        let list = images(&m).unwrap();
        assert_eq!(list.iter().map(|i| i.path.as_str()).collect::<Vec<_>>(), ["os.img", "systemos.img", "app.img"]);
        assert_eq!(list[0].volume_uuid[0], 0xbb);
        assert_eq!(list[0].sha256, "ab");
        assert!(images(&serde_json::json!({"files": [entry("os", "os.img")]})).is_err());
    }
}
