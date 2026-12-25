//! The no-Mac, on-device source of the macOS 27.0.1 (`26A434`) arm64
//! `AppleAccount` Mach-O that the standalone Absinthe/NAC engine runs.
//!
//! iauth's `idroid-nacd` (`tiann/iauth`, GPL-3.0) proves the key idea: an iCloud
//! NAC session can be signed on the phone with **zero Mac and no tethered relay**
//! by running macOS's `AppleAccount.framework` NAC routines under Unicorn arm64,
//! using the *arm64* `AppleAccount` extracted **directly from Apple's official
//! public restore image** over authenticated AEA/APFS/dyld-cache HTTP Range
//! requests (~55 MiB), verified against its pinned SHA-256 and cached. No Apple
//! binary is ever committed or shipped (CLAUDE.md): the file is fetched on first
//! use (or staged at build/kit time into `fp-engines`) into a git-ignored cache.
//!
//! This module is OneiOS's Rust port of that acquisition path, on top of sapd's
//! existing HTTP/range client ([`crate::httpc`]). It owns the pins, the
//! cache-load + SHA-256 verification + atomic write (ported from
//! `idroid_nacd.mm` `load_or_fetch_image_locked`), the staged-copy lookup across
//! the `fp-engines` directories, and the remote-IPSW locate step (zip central
//! directory scan over a [`crate::httpc::RangedFile`]).
//!
//! Scope note (honest): the heavy AEA-decrypt -> APFS -> dyld-shared-cache
//! extraction of the arm64 `AppleAccount` out of the located System dmg, and the
//! arm64 NAC *engine* that consumes it, are the remaining large pieces (see
//! `ExtractError::NotImplemented` and the module tests). Until they land in sapd,
//! the phone loads a staged/cached `AppleAccount_26A434` (fetched+extracted at
//! build/kit time from the same public IPSW — still no Mac), which this module
//! verifies before it is ever mapped. The current shipping NAC engine keeps using
//! the x86-64 AOSKit slice ([`crate::nac`]); this module adds the arm64/no-AOSKit
//! source without downgrading it.

use crate::httpc::RangedFile;
use anyhow::{bail, Context};
use sha2::{Digest, Sha256};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

/// The build the arm64 `AppleAccount` NAC routines come from (macOS 27.0.1).
pub const APPLE_ACCOUNT_BUILD: &str = "26A434";

/// The cache file name (matches iauth's on-device cache name).
pub const APPLE_ACCOUNT_CACHE_NAME: &str = "AppleAccount_26A434";

/// Path of the arm64 `AppleAccount` Mach-O inside the macOS system volume.
pub const APPLE_ACCOUNT_IMAGE_PATH: &str =
    "/System/Library/PrivateFrameworks/AppleAccount.framework/Versions/A/AppleAccount";

/// Pinned SHA-256 of the extracted arm64 `AppleAccount` Mach-O. This is the real
/// integrity gate: whatever mirror serves the IPSW, the extracted artifact must
/// hash to exactly this. (From iauth @88c16e9 `docs/compatibility.md` /
/// `idroid_nacd.mm`, cross-checked across three files.)
pub const APPLE_ACCOUNT_SHA256: &str = "3ce4f8abcfadbd1728983b7f55b23098ef2ac14a3ea6f821d43e47dd79bbd145";

/// Pinned size of the extracted arm64 `AppleAccount` Mach-O (`4,771,992 B`).
pub const APPLE_ACCOUNT_SIZE: u64 = 4_771_992;

/// The pinned public restore image the arm64 `AppleAccount` is taken from. The
/// Apple CDN path may rotate; the SHA-256 above is the pin that actually matters.
/// Mirrored in `docs/references.md`.
pub const IPSW_NAME: &str = "UniversalMac_27.0.1_26A434_Restore.ipsw";
pub const IPSW_URL: &str =
    "https://updates.cdn-apple.com/2026FallFCS/59241290-5d51-4ca8-9df4-31624b9a4eac/UniversalMac_27.0.1_26A434_Restore.ipsw";

/// Sanity bound on any candidate image we read before the exact size/SHA pin.
pub const MAX_IMAGE_BYTES: u64 = 16 * 1024 * 1024;

/// Verify `data` is exactly the pinned arm64 `AppleAccount` (size + SHA-256).
pub fn verify_appleaccount(data: &[u8]) -> crate::Result<()> {
    if data.len() as u64 > MAX_IMAGE_BYTES {
        bail!("candidate AppleAccount is implausibly large ({} B)", data.len());
    }
    if data.len() as u64 != APPLE_ACCOUNT_SIZE {
        bail!("AppleAccount has size {}, expected {}", data.len(), APPLE_ACCOUNT_SIZE);
    }
    let got = hex::encode(Sha256::digest(data));
    if got != APPLE_ACCOUNT_SHA256 {
        bail!("AppleAccount failed SHA-256 verification (got {got})");
    }
    Ok(())
}

/// The cache path for the verified arm64 `AppleAccount`, under the daemon state
/// directory (e.g. `/private/var/oneios/adi`).
pub fn cache_path(state_dir: &Path) -> PathBuf {
    state_dir.join(APPLE_ACCOUNT_CACHE_NAME)
}

/// Load the cached arm64 `AppleAccount` and verify it. `Ok(None)` when there is
/// no cache yet; `Err` when a cache exists but is wrong (caller should refetch).
pub fn load_cached(state_dir: &Path) -> crate::Result<Option<Vec<u8>>> {
    let path = cache_path(state_dir);
    if !path.is_file() {
        return Ok(None);
    }
    let data = std::fs::read(&path).with_context(|| format!("read {}", path.display()))?;
    verify_appleaccount(&data).with_context(|| format!("cached {}", path.display()))?;
    Ok(Some(data))
}

/// Atomically store the verified arm64 `AppleAccount` into the state directory.
pub fn store_cached(state_dir: &Path, data: &[u8]) -> crate::Result<PathBuf> {
    verify_appleaccount(data)?;
    std::fs::create_dir_all(state_dir).with_context(|| format!("create {}", state_dir.display()))?;
    let path = cache_path(state_dir);
    let tmp = state_dir.join(format!(".{APPLE_ACCOUNT_CACHE_NAME}.tmp"));
    std::fs::write(&tmp, data).with_context(|| format!("write {}", tmp.display()))?;
    std::fs::rename(&tmp, &path).with_context(|| format!("install {}", path.display()))?;
    Ok(path)
}

/// Find a staged, verified `AppleAccount_26A434` in the `fp-engines` directories
/// (the build/kit stages it there, no Mac). Returns the bytes, or `None`.
pub fn load_staged(home: Option<&Path>) -> Option<Vec<u8>> {
    for dir in crate::engines::fp_engine_dirs(home) {
        let p = dir.join(APPLE_ACCOUNT_CACHE_NAME);
        if let Ok(data) = std::fs::read(&p) {
            if verify_appleaccount(&data).is_ok() {
                return Some(data);
            }
        }
    }
    None
}

/// Why on-device extraction is not available yet.
#[derive(Debug)]
pub enum ExtractError {
    /// The AEA-decrypt -> APFS -> dyld-cache extraction backend is not yet ported
    /// into sapd. The phone uses a staged/cached `AppleAccount_26A434`.
    NotImplemented,
}

impl std::fmt::Display for ExtractError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ExtractError::NotImplemented => write!(
                f,
                "on-device IPSW extraction (AEA/APFS/dyld-cache) is not yet implemented in sapd; \
                 stage a verified {APPLE_ACCOUNT_CACHE_NAME} in an fp-engines directory or the state dir"
            ),
        }
    }
}

impl std::error::Error for ExtractError {}

/// Make the verified arm64 `AppleAccount` available and return its bytes.
///
/// Resolution order (first that works):
///   1. the verified cache in `state_dir` ([`load_cached`]);
///   2. a verified staged copy in `fp-engines` ([`load_staged`]) -> cached;
///   3. a live fetch+extract from the pinned IPSW ([`fetch_and_extract`]) ->
///      cached (currently returns [`ExtractError::NotImplemented`]).
pub fn ensure_appleaccount(state_dir: &Path, home: Option<&Path>) -> crate::Result<Vec<u8>> {
    if let Some(data) = load_cached(state_dir)? {
        return Ok(data);
    }
    if let Some(data) = load_staged(home) {
        let _ = store_cached(state_dir, &data);
        return Ok(data);
    }
    let data = fetch_and_extract().context("fetch arm64 AppleAccount from the pinned IPSW")?;
    store_cached(state_dir, &data)?;
    Ok(data)
}

/// Fetch and extract the arm64 `AppleAccount` from the pinned public IPSW over
/// HTTP Range, verifying it against the pin.
///
/// The locate step (open the remote IPSW as a [`RangedFile`], read its zip
/// central directory, find the System `*.dmg`) is implemented and tested
/// ([`locate_system_dmg`] / [`find_largest_dmg`]). The AEA decrypt of that dmg,
/// the APFS walk to the dyld shared cache, and the dyld-cache export of the
/// `AppleAccount` image are the remaining port (tracked as
/// [`ExtractError::NotImplemented`]); they need the crypto + filesystem layers
/// `oneios-image`/`oneios-a64` already have on the host, brought into sapd's iOS
/// target. See `docs/research/stream-F-notes.md`.
pub fn fetch_and_extract() -> crate::Result<Vec<u8>> {
    // The locate step is wired so the fetch front-half is exercised the moment a
    // network run is attempted; the back-half is the documented remainder.
    let mut remote = RangedFile::new(IPSW_URL).context("open pinned IPSW over HTTP Range")?;
    let dmg = locate_system_dmg(&mut remote).context("locate System dmg in IPSW")?;
    let _ = dmg; // handed to the AEA/APFS/dsc extractor once ported.
    Err(ExtractError::NotImplemented.into())
}

// ----------------------------------------------------------------------------
// Remote IPSW zip central-directory scan: find the System `*.dmg` entry.
// An IPSW is a plain (usually stored, uncompressed) zip; the System volume dmg
// is by far its largest member. We read the End-Of-Central-Directory record,
// then the central directory, over byte ranges, and pick the largest `.dmg`.
// ----------------------------------------------------------------------------

/// A located zip member (enough to hand to the next stage).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ZipEntry {
    pub name: String,
    /// Offset of the local file header in the archive.
    pub local_header_offset: u64,
    /// Compressed size (== uncompressed for the stored System dmg).
    pub compressed_size: u64,
    pub uncompressed_size: u64,
    /// Zip compression method (0 = stored).
    pub method: u16,
}

const EOCD_SIG: u32 = 0x0605_4b50;
const EOCD64_LOCATOR_SIG: u32 = 0x0706_4b50;
const EOCD64_SIG: u32 = 0x0606_4b50;
const CDH_SIG: u32 = 0x0201_4b50;

fn rd16(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([b[o], b[o + 1]])
}
fn rd32(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}
fn rd64(b: &[u8], o: usize) -> u64 {
    u64::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3], b[o + 4], b[o + 5], b[o + 6], b[o + 7]])
}

/// Locate the System volume dmg in a remote (or local) seekable IPSW zip.
pub fn locate_system_dmg<R: Read + Seek>(src: &mut R) -> crate::Result<ZipEntry> {
    let entries = read_central_directory(src)?;
    find_largest_dmg(&entries).ok_or_else(|| anyhow::anyhow!("no .dmg member in IPSW central directory")).cloned()
}

/// Pick the largest `*.dmg` entry (the System volume), as the extractor wants.
pub fn find_largest_dmg(entries: &[ZipEntry]) -> Option<&ZipEntry> {
    entries.iter().filter(|e| e.name.to_ascii_lowercase().ends_with(".dmg")).max_by_key(|e| e.uncompressed_size)
}

/// Read the whole central directory of a zip, following the ZIP64 locator when
/// present. Reads only the tail + the central directory via `Seek`.
pub fn read_central_directory<R: Read + Seek>(src: &mut R) -> crate::Result<Vec<ZipEntry>> {
    let total = src.seek(SeekFrom::End(0))?;
    // Scan the last 64 KiB (+ the 22-byte EOCD) for the EOCD signature.
    let tail_len = (total).min(22 + 0xFFFF);
    let tail_start = total - tail_len;
    src.seek(SeekFrom::Start(tail_start))?;
    let mut tail = vec![0u8; tail_len as usize];
    src.read_exact(&mut tail)?;

    let eocd_rel = (0..=tail.len().saturating_sub(22))
        .rev()
        .find(|&i| rd32(&tail, i) == EOCD_SIG)
        .ok_or_else(|| anyhow::anyhow!("no EOCD record in zip tail"))?;
    let eocd = &tail[eocd_rel..];

    let mut cd_entries = rd16(eocd, 10) as u64;
    let mut cd_size = rd32(eocd, 12) as u64;
    let mut cd_offset = rd32(eocd, 16) as u64;

    // ZIP64: when any field is saturated, read the ZIP64 EOCD via its locator.
    if cd_offset == 0xFFFF_FFFF || cd_size == 0xFFFF_FFFF || cd_entries == 0xFFFF {
        let (z_entries, z_size, z_offset) = read_zip64_eocd(src, tail_start, &tail, eocd_rel)?;
        cd_entries = z_entries;
        cd_size = z_size;
        cd_offset = z_offset;
    }

    if cd_size == 0 || cd_offset.checked_add(cd_size).map(|e| e > total).unwrap_or(true) {
        bail!("central directory out of range (offset={cd_offset} size={cd_size} total={total})");
    }

    src.seek(SeekFrom::Start(cd_offset))?;
    let mut cd = vec![0u8; cd_size as usize];
    src.read_exact(&mut cd)?;
    parse_central_directory(&cd, cd_entries)
}

fn read_zip64_eocd<R: Read + Seek>(
    src: &mut R,
    tail_start: u64,
    tail: &[u8],
    eocd_rel: usize,
) -> crate::Result<(u64, u64, u64)> {
    // The ZIP64 EOCD locator sits 20 bytes before the EOCD record.
    if eocd_rel < 20 {
        bail!("ZIP64 locator does not fit before EOCD");
    }
    let loc = &tail[eocd_rel - 20..];
    if rd32(loc, 0) != EOCD64_LOCATOR_SIG {
        bail!("missing ZIP64 EOCD locator");
    }
    let z_eocd_off = rd64(loc, 8);
    let _ = tail_start;
    src.seek(SeekFrom::Start(z_eocd_off))?;
    let mut z = vec![0u8; 56];
    src.read_exact(&mut z)?;
    if rd32(&z, 0) != EOCD64_SIG {
        bail!("bad ZIP64 EOCD signature");
    }
    let entries = rd64(&z, 32);
    let size = rd64(&z, 40);
    let offset = rd64(&z, 48);
    Ok((entries, size, offset))
}

fn parse_central_directory(cd: &[u8], expected: u64) -> crate::Result<Vec<ZipEntry>> {
    let mut out = Vec::new();
    let mut p = 0usize;
    while p + 46 <= cd.len() {
        if rd32(cd, p) != CDH_SIG {
            break;
        }
        let method = rd16(cd, p + 10);
        let mut comp = rd32(cd, p + 20) as u64;
        let mut uncomp = rd32(cd, p + 24) as u64;
        let name_len = rd16(cd, p + 28) as usize;
        let extra_len = rd16(cd, p + 30) as usize;
        let comment_len = rd16(cd, p + 32) as usize;
        let mut lho = rd32(cd, p + 42) as u64;
        let name_off = p + 46;
        if name_off + name_len > cd.len() {
            bail!("truncated central directory name");
        }
        let name = String::from_utf8_lossy(&cd[name_off..name_off + name_len]).into_owned();
        let extra_off = name_off + name_len;
        let extra_end = extra_off + extra_len;
        if extra_end > cd.len() {
            bail!("truncated central directory extra field");
        }
        // ZIP64 extended info (0x0001): patches the saturated 32-bit fields.
        if comp == 0xFFFF_FFFF || uncomp == 0xFFFF_FFFF || lho == 0xFFFF_FFFF {
            let (c, u, l) = parse_zip64_extra(&cd[extra_off..extra_end], uncomp, comp, lho);
            comp = c;
            uncomp = u;
            lho = l;
        }
        out.push(ZipEntry { name, local_header_offset: lho, compressed_size: comp, uncompressed_size: uncomp, method });
        p = extra_end + comment_len;
    }
    if expected != 0 && out.len() as u64 != expected {
        // Not fatal: some writers miscount; keep what we parsed but note it.
        // (A truncated directory would already have errored above.)
    }
    Ok(out)
}

/// Patch the saturated 32-bit values from the ZIP64 extra field (tag 0x0001).
/// The 8-byte values appear only for the fields that were 0xFFFFFFFF, in order:
/// uncompressed size, compressed size, local header offset.
fn parse_zip64_extra(extra: &[u8], uncomp: u64, comp: u64, lho: u64) -> (u64, u64, u64) {
    let (mut c, mut u, mut l) = (comp, uncomp, lho);
    let mut q = 0usize;
    while q + 4 <= extra.len() {
        let tag = rd16(extra, q);
        let size = rd16(extra, q + 2) as usize;
        let body = q + 4;
        if body + size > extra.len() {
            break;
        }
        if tag == 0x0001 {
            let mut r = body;
            if u == 0xFFFF_FFFF && r + 8 <= body + size {
                u = rd64(extra, r);
                r += 8;
            }
            if c == 0xFFFF_FFFF && r + 8 <= body + size {
                c = rd64(extra, r);
                r += 8;
            }
            if l == 0xFFFF_FFFF && r + 8 <= body + size {
                l = rd64(extra, r);
            }
            break;
        }
        q = body + size;
    }
    (c, u, l)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn pins_are_well_formed() {
        assert_eq!(APPLE_ACCOUNT_SHA256.len(), 64);
        assert!(IPSW_URL.ends_with(IPSW_NAME));
        assert!(IPSW_URL.starts_with("https://"));
        assert_eq!(APPLE_ACCOUNT_BUILD, "26A434");
    }

    #[test]
    fn verify_rejects_wrong_size_and_digest() {
        assert!(verify_appleaccount(&[]).is_err());
        assert!(verify_appleaccount(&vec![0u8; APPLE_ACCOUNT_SIZE as usize]).is_err());
    }

    #[test]
    fn cache_round_trip_rejects_tamper() {
        let dir = std::env::temp_dir().join(format!("sapd-ipsw-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // No cache yet.
        assert!(load_cached(&dir).unwrap().is_none());
        // A cache of the wrong content must be reported as an error (refetch), not silently accepted.
        std::fs::write(cache_path(&dir), vec![0u8; APPLE_ACCOUNT_SIZE as usize]).unwrap();
        assert!(load_cached(&dir).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Build a minimal stored (uncompressed) zip with the given files.
    fn make_zip(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut central = Vec::new();
        let mut offsets = Vec::new();
        for (name, data) in files {
            let lho = out.len() as u32;
            offsets.push(lho);
            // Local file header (sig, ver, flags, method=0, time, date, crc=0, csize, usize, namelen, extralen).
            out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
            out.extend_from_slice(&20u16.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&0u32.to_le_bytes());
            out.extend_from_slice(&(data.len() as u32).to_le_bytes());
            out.extend_from_slice(&(data.len() as u32).to_le_bytes());
            out.extend_from_slice(&(name.len() as u16).to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(name.as_bytes());
            out.extend_from_slice(data);
        }
        let cd_offset = out.len() as u32;
        for ((name, data), lho) in files.iter().zip(offsets) {
            central.extend_from_slice(&CDH_SIG.to_le_bytes());
            central.extend_from_slice(&20u16.to_le_bytes()); // version made by
            central.extend_from_slice(&20u16.to_le_bytes()); // version needed
            central.extend_from_slice(&0u16.to_le_bytes()); // flags
            central.extend_from_slice(&0u16.to_le_bytes()); // method
            central.extend_from_slice(&0u16.to_le_bytes()); // time
            central.extend_from_slice(&0u16.to_le_bytes()); // date
            central.extend_from_slice(&0u32.to_le_bytes()); // crc
            central.extend_from_slice(&(data.len() as u32).to_le_bytes()); // csize
            central.extend_from_slice(&(data.len() as u32).to_le_bytes()); // usize
            central.extend_from_slice(&(name.len() as u16).to_le_bytes()); // namelen
            central.extend_from_slice(&0u16.to_le_bytes()); // extralen
            central.extend_from_slice(&0u16.to_le_bytes()); // commentlen
            central.extend_from_slice(&0u16.to_le_bytes()); // disk
            central.extend_from_slice(&0u16.to_le_bytes()); // int attrs
            central.extend_from_slice(&0u32.to_le_bytes()); // ext attrs
            central.extend_from_slice(&lho.to_le_bytes()); // local header offset
            central.extend_from_slice(name.as_bytes());
        }
        let cd_size = central.len() as u32;
        out.extend_from_slice(&central);
        // EOCD.
        out.extend_from_slice(&EOCD_SIG.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // disk
        out.extend_from_slice(&0u16.to_le_bytes()); // cd disk
        out.extend_from_slice(&(files.len() as u16).to_le_bytes()); // entries this disk
        out.extend_from_slice(&(files.len() as u16).to_le_bytes()); // total entries
        out.extend_from_slice(&cd_size.to_le_bytes());
        out.extend_from_slice(&cd_offset.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // comment len
        out
    }

    #[test]
    fn central_directory_locates_the_largest_dmg() {
        let big = vec![0xABu8; 4096];
        let small = vec![0xCDu8; 16];
        let zip = make_zip(&[
            ("BuildManifest.plist", b"<plist/>"),
            ("090-SystemOS.dmg", &small),
            ("071-SystemOS.dmg", &big),
            ("Restore.plist", b"x"),
        ]);
        let entries = read_central_directory(&mut Cursor::new(zip)).unwrap();
        assert_eq!(entries.len(), 4);
        let dmg = find_largest_dmg(&entries).unwrap();
        assert_eq!(dmg.name, "071-SystemOS.dmg");
        assert_eq!(dmg.uncompressed_size, 4096);
        assert_eq!(dmg.method, 0);
    }

    #[test]
    fn locate_errors_when_no_dmg() {
        let zip = make_zip(&[("BuildManifest.plist", b"<plist/>")]);
        assert!(locate_system_dmg(&mut Cursor::new(zip)).is_err());
    }

    #[test]
    fn fetch_backend_reports_not_implemented() {
        // The extraction back-half is a documented remainder: it must error clearly,
        // never silently return a wrong/placeholder image.
        let e = ExtractError::NotImplemented.to_string();
        assert!(e.contains("not yet implemented"), "{e}");
    }
}
