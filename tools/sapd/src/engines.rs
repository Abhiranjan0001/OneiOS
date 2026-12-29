//! The CoreFP / NAC *engine flavors* and the `fp-engines` directory that holds
//! them on the phone, plus the build-time fetch of the macOS NAC slice and the
//! runtime verification of the Android SAP engines.
//!
//! Two flavors of Apple FairPlay/SAP engine are supported:
//!
//! - **macos** (default, unchanged): Apple's x86-64 CoreFP/CommerceKit from the
//!   OS X 10.9 update ([`crate::assets`]), run under Unicorn x86-64. The NAC
//!   whitebox for this flavor is the OS X 10.9 **AOSKit x86-64** slice, staged
//!   as `AOSKit_x86_64.zlib` in the `fp-engines` directory and driven by
//!   [`crate::nac`].
//! - **android**: Apple Music's `arm64-v8a` `libCoreFP.so` + `libstoreapi.so`
//!   (from the public Apple Music APK), run under Unicorn aarch64. Those ELFs
//!   are fetched at build/kit time by the Rust build
//!   (`oneios-tool build guest sapd --flavor android`, ported from the retired
//!   `fetch-fp-engines.py`/`extract-fp-engines.py`), staged into `fp-engines`,
//!   and verified here before use.
//!
//! No Apple code is committed: every file named here is fetched into the
//! git-ignored `fp-engines` directory and verified by digest or by ELF
//! header + exported-symbol set before it is loaded.
//!
//! `fp-engines` resolution (first that exists wins):
//!   1. `$ONEIOS_FP_ENGINES`
//!   2. `<sapd-home>/fp-engines` (the build/host layout, beside `sapd-home`)
//!   3. `/private/var/oneios/fp-engines` (the phone runtime override)
//!   4. `/usr/libexec/oneios-fp-engines` (the shipped fallback)

use crate::httpc;
use anyhow::{bail, Context};
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};

/// The phone runtime override directory for the SAP/NAC engines.
pub const FP_ENGINES_OVERRIDE: &str = "/private/var/oneios/fp-engines";
/// The shipped fallback directory for the SAP/NAC engines.
pub const FP_ENGINES_FALLBACK: &str = "/usr/libexec/oneios-fp-engines";

/// The Android SAP engine library names (staged in `fp-engines`).
pub const ANDROID_CORE_FP: &str = "libCoreFP.so";
pub const ANDROID_STORE_API: &str = "libstoreapi.so";

/// The five SAP symbols `libstoreapi.so` must export (the reference set; ported
/// from `extract-fp-engines.py`).
pub const REQUIRED_SAP_SYMBOLS: [&str; 5] = ["N8jdR29h", "cp2g1b9ro", "Mib5yocT", "Fc3vhtJDvr", "IPaI1oem5iL"];

/// Which Apple engine flavor to fetch/stage.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flavor {
    /// x86-64 CoreFP (OS X 10.9) + AOSKit NAC slice. The default.
    Macos,
    /// arm64-v8a Apple Music `libCoreFP.so` + `libstoreapi.so`.
    Android,
}

impl Flavor {
    pub fn parse(s: &str) -> crate::Result<Flavor> {
        match s {
            "macos" => Ok(Flavor::Macos),
            "android" => Ok(Flavor::Android),
            other => bail!("unknown engine flavor {other:?} (expected macos or android)"),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Flavor::Macos => "macos",
            Flavor::Android => "android",
        }
    }
}

/// The `fp-engines` directories to look in, highest priority first. `home` is
/// the sapd-home override (the build/host layout).
pub fn fp_engine_dirs(home: Option<&Path>) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(env) = std::env::var_os("ONEIOS_FP_ENGINES") {
        if !env.is_empty() {
            dirs.push(PathBuf::from(env));
        }
    }
    if let Some(h) = home {
        dirs.push(h.join("fp-engines"));
    }
    dirs.push(PathBuf::from(FP_ENGINES_OVERRIDE));
    dirs.push(PathBuf::from(FP_ENGINES_FALLBACK));
    dirs
}

/// The directory the build/host should stage `fp-engines` into (the first
/// candidate, resolving `home` relative). Used by `sapd assets fetch`.
pub fn stage_dir(home: Option<&Path>) -> PathBuf {
    if let Some(env) = std::env::var_os("ONEIOS_FP_ENGINES") {
        if !env.is_empty() {
            return PathBuf::from(env);
        }
    }
    if let Some(h) = home {
        return h.join("fp-engines");
    }
    PathBuf::from(FP_ENGINES_OVERRIDE)
}

/// Load the AOSKit x86-64 NAC slice from the first `fp-engines` directory that
/// has it, accepting the zlib-compressed `AOSKit_x86_64.zlib` (the staged form)
/// or a raw `AOSKit_x86_64`. The caller ([`crate::nac`]) verifies the digest.
pub fn load_aoskit(home: Option<&Path>) -> crate::Result<Vec<u8>> {
    let dirs = fp_engine_dirs(home);
    for dir in &dirs {
        let zlib = dir.join("AOSKit_x86_64.zlib");
        if zlib.is_file() {
            let raw = std::fs::read(&zlib).with_context(|| format!("read {}", zlib.display()))?;
            return inflate_zlib(&raw).with_context(|| format!("inflate {}", zlib.display()));
        }
        let plain = dir.join("AOSKit_x86_64");
        if plain.is_file() {
            return std::fs::read(&plain).with_context(|| format!("read {}", plain.display()));
        }
    }
    bail!(
        "no AOSKit NAC slice (AOSKit_x86_64.zlib) found in any fp-engines dir: {}",
        dirs.iter().map(|d| d.display().to_string()).collect::<Vec<_>>().join(", ")
    );
}

fn inflate_zlib(data: &[u8]) -> crate::Result<Vec<u8>> {
    let mut out = Vec::new();
    flate2::read::ZlibDecoder::new(Cursor::new(data)).read_to_end(&mut out).context("zlib inflate")?;
    if out.is_empty() {
        bail!("zlib stream decompressed to nothing");
    }
    Ok(out)
}

// ----------------------------------------------------------------------------
// macOS flavor: fetch + stage the AOSKit x86-64 NAC slice.
// Ported from the retired sapd/scripts/fetch-aoskit.py (no Python).
// ----------------------------------------------------------------------------

/// Exact file offset of the byte-aligned bzip2 block in OSXUpd10.9.pkg that
/// immediately precedes the AOSKit cpio entry (XAR Payload @ 0x3FC574 + bzip2
/// block @ 0x32D8587A).
const AOSKIT_RANGE_START: u64 = 0x3FC574 + 0x32D8587A;
// The bzip2 block holding the AOSKit cpio entry is larger than the old 12 MiB
// window, which cut the block short and made the decoder fail on a truncated
// Huffman stream before the entry completed. Read a generous span; the decoder
// stops at the block's natural end.
const AOSKIT_RANGE_LEN: u64 = 64 * 1024 * 1024;
const AOSKIT_CPIO_TARGET: &[u8] = b"./System/Library/PrivateFrameworks/AOSKit.framework/Versions/A/AOSKit";
const MAX_DECOMP: usize = 128 * 1024 * 1024;

/// Fetch, verify and stage `AOSKit_x86_64.zlib` into the `fp-engines` directory
/// for `home`. Only the ~12 MiB byte range is downloaded; nothing is committed.
pub fn fetch_aoskit(home: Option<&Path>) -> crate::Result<PathBuf> {
    let dir = stage_dir(home);
    std::fs::create_dir_all(&dir).with_context(|| format!("create {}", dir.display()))?;
    let staged = dir.join("AOSKit_x86_64.zlib");

    // A verified staged slice is reused (digest-checked by load+verify).
    if let Ok(existing) = load_aoskit(home) {
        if crate::nac::verify_aoskit(&existing).is_ok() {
            return Ok(staged);
        }
    }

    let slice = download_aoskit()?;
    crate::nac::verify_aoskit(&slice).context("fetched AOSKit failed digest verification")?;

    let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::best());
    use std::io::Write;
    z.write_all(&slice).context("compress AOSKit")?;
    let compressed = z.finish().context("finish AOSKit compression")?;

    // Remove any stale raw slice so the kit scanner never sees a bare Mach-O.
    let _ = std::fs::remove_file(dir.join("AOSKit_x86_64"));
    let tmp = dir.join(".AOSKit_x86_64.zlib.tmp");
    std::fs::write(&tmp, &compressed).with_context(|| format!("write {}", tmp.display()))?;
    std::fs::rename(&tmp, &staged).with_context(|| format!("install {}", staged.display()))?;
    Ok(staged)
}

fn download_aoskit() -> crate::Result<Vec<u8>> {
    let end = AOSKIT_RANGE_START + AOSKIT_RANGE_LEN - 1;
    let range = format!("bytes={AOSKIT_RANGE_START}-{end}");
    let (status, raw) = httpc::get(crate::assets::UPDATE_URL, &[("Range", &range)])?;
    if status != 206 && status != 200 {
        bail!("AOSKit range fetch returned HTTP {status}");
    }
    if !raw.starts_with(b"1AY&SY") {
        bail!("unexpected bzip2 block magic at AOSKit range start");
    }
    // The byte-aligned block lacks the "BZh9" stream header; prepend it.
    let mut stream = Vec::with_capacity(raw.len() + 4);
    stream.extend_from_slice(b"BZh9");
    stream.extend_from_slice(&raw);

    let mut decoder = bzip2_rs::DecoderReader::new(Cursor::new(stream));
    let mut decomp = Vec::new();
    let mut buf = [0u8; 65536];
    loop {
        match decoder.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                decomp.extend_from_slice(&buf[..n]);
                if decomp.len() > MAX_DECOMP {
                    bail!("AOSKit payload decompressed past {MAX_DECOMP} bytes");
                }
            }
            // The ranged slice ends mid-block: the decoder reports a truncated
            // Huffman stream. The AOSKit cpio entry is complete well before the
            // block's end, so extract from what decoded and stop here.
            Err(e) => {
                if extract_aoskit_cpio(&decomp).is_err() {
                    return Err(anyhow::anyhow!("decompress AOSKit payload: {e}"));
                }
                break;
            }
        }
    }

    let fat = extract_aoskit_cpio(&decomp)?;
    extract_x86_64_slice(&fat)
}

/// Find the AOSKit file in the decompressed cpio stream by its path, parse the
/// ASCII (`070707`) cpio header, and return the file bytes.
fn extract_aoskit_cpio(stream: &[u8]) -> crate::Result<Vec<u8>> {
    let marker = find_subslice(stream, AOSKIT_CPIO_TARGET)
        .ok_or_else(|| anyhow::anyhow!("AOSKit cpio entry not found in decompressed payload"))?;
    if marker < 76 {
        bail!("AOSKit cpio header underflow");
    }
    let hdr = marker - 76;
    if &stream[hdr..hdr + 6] != b"070707" {
        bail!("unexpected cpio header at {hdr}");
    }
    let namesize = parse_octal(&stream[hdr + 59..hdr + 65])?;
    let filesize = parse_octal(&stream[hdr + 65..hdr + 76])?;
    let data_off = hdr + 76 + namesize as usize;
    let end = data_off.checked_add(filesize as usize).ok_or_else(|| anyhow::anyhow!("cpio size overflow"))?;
    if end > stream.len() {
        bail!("truncated AOSKit cpio entry: need {end}, have {}", stream.len());
    }
    Ok(stream[data_off..end].to_vec())
}

fn extract_x86_64_slice(macho: &[u8]) -> crate::Result<Vec<u8>> {
    if macho.len() < 8 {
        bail!("truncated AOSKit Mach-O");
    }
    let magic_be = u32::from_be_bytes([macho[0], macho[1], macho[2], macho[3]]);
    if magic_be == 0xCAFEBABE {
        let nfat = u32::from_be_bytes([macho[4], macho[5], macho[6], macho[7]]);
        for i in 0..nfat as usize {
            let off = 8 + i * 20;
            if off + 20 > macho.len() {
                break;
            }
            let cputype = u32::from_be_bytes([macho[off], macho[off + 1], macho[off + 2], macho[off + 3]]);
            let foff = u32::from_be_bytes([macho[off + 8], macho[off + 9], macho[off + 10], macho[off + 11]]) as usize;
            let fsize =
                u32::from_be_bytes([macho[off + 12], macho[off + 13], macho[off + 14], macho[off + 15]]) as usize;
            if cputype == 0x01000007 {
                if foff + fsize > macho.len() {
                    bail!("truncated x86-64 slice in fat AOSKit");
                }
                return Ok(macho[foff..foff + fsize].to_vec());
            }
        }
        bail!("x86-64 slice not found in fat AOSKit");
    }
    // Thin x86-64 Mach-O (MH_MAGIC_64, little-endian).
    if u32::from_le_bytes([macho[0], macho[1], macho[2], macho[3]]) == 0xFEEDFACF {
        return Ok(macho.to_vec());
    }
    bail!("unexpected Mach-O magic in AOSKit");
}

fn parse_octal(bytes: &[u8]) -> crate::Result<u64> {
    let s = std::str::from_utf8(bytes).context("cpio octal field not ASCII")?;
    u64::from_str_radix(s.trim(), 8).context("cpio octal field")
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || haystack.len() < needle.len() {
        return None;
    }
    haystack.windows(needle.len()).position(|w| w == needle)
}

// ----------------------------------------------------------------------------
// Android flavor: verify the staged arm64-v8a SAP engines.
// ELF parsing ported from extract-fp-engines.py (verify_aarch64_elf /
// list_elf_defined_dynsyms). The download + archive extraction is the build's
// job (oneios-tool build_sapd_android.rs); sapd only verifies what is staged.
// ----------------------------------------------------------------------------

/// Verify the Android SAP engines staged in the first `fp-engines` directory
/// that has `libCoreFP.so`: both are ELF64 AArch64 and `libstoreapi.so` exports
/// all five required SAP symbols. Returns the directory that passed.
pub fn verify_android_engines(home: Option<&Path>) -> crate::Result<PathBuf> {
    let dirs = fp_engine_dirs(home);
    for dir in &dirs {
        let core = dir.join(ANDROID_CORE_FP);
        let store = dir.join(ANDROID_STORE_API);
        if !core.is_file() || !store.is_file() {
            continue;
        }
        let core_bytes = std::fs::read(&core).with_context(|| format!("read {}", core.display()))?;
        verify_aarch64_elf(ANDROID_CORE_FP, &core_bytes)?;
        let store_bytes = std::fs::read(&store).with_context(|| format!("read {}", store.display()))?;
        verify_sap_symbols(ANDROID_STORE_API, &store_bytes)?;
        return Ok(dir.clone());
    }
    bail!(
        "no verified Android SAP engines ({ANDROID_CORE_FP} + {ANDROID_STORE_API}) in any fp-engines dir; \
         stage them with `oneios-tool build guest sapd --flavor android`"
    )
}

/// Check the ELF header is a little-endian 64-bit AArch64 object.
pub fn verify_aarch64_elf(name: &str, data: &[u8]) -> crate::Result<()> {
    if data.len() < 64 || &data[..4] != b"\x7fELF" {
        bail!("{name}: not an ELF binary");
    }
    let ei_class = data[4];
    let ei_data = data[5];
    let e_machine = u16::from_le_bytes([data[18], data[19]]);
    if ei_class != 2 || ei_data != 1 || e_machine != 183 {
        bail!(
            "{name}: expected ELF64 little-endian AArch64 (class=2 data=1 machine=183), got class={ei_class} \
             data={ei_data} machine={e_machine}"
        );
    }
    Ok(())
}

/// The set of symbol names defined (not undefined) in the ELF's `.dynsym`.
pub fn elf_defined_dynsyms(name: &str, data: &[u8]) -> crate::Result<std::collections::BTreeSet<String>> {
    verify_aarch64_elf(name, data)?;
    let rd64 = |o: usize| u64::from_le_bytes(data[o..o + 8].try_into().unwrap()) as usize;
    let rd32 = |o: usize| u32::from_le_bytes(data[o..o + 4].try_into().unwrap());
    let rd16 = |o: usize| u16::from_le_bytes(data[o..o + 2].try_into().unwrap());

    let e_shoff = rd64(40);
    let e_shentsize = rd16(58) as usize;
    let e_shnum = rd16(60) as usize;
    if e_shoff == 0 || e_shnum == 0 || e_shentsize < 64 {
        bail!("{name}: missing ELF section header table");
    }
    if e_shoff + e_shnum * e_shentsize > data.len() {
        bail!("{name}: truncated ELF section header table");
    }

    // (sh_type, sh_offset, sh_size, sh_link, sh_entsize) per section.
    let mut sections: Vec<(u32, usize, usize, usize, usize)> = Vec::with_capacity(e_shnum);
    for i in 0..e_shnum {
        let off = e_shoff + i * e_shentsize;
        let sh_type = rd32(off + 4);
        let sh_offset = rd64(off + 24);
        let sh_size = rd64(off + 32);
        let sh_link = rd32(off + 40) as usize;
        let sh_entsize = rd64(off + 56);
        sections.push((sh_type, sh_offset, sh_size, sh_link, sh_entsize));
    }

    const SHT_DYNSYM: u32 = 11;
    const SHN_UNDEF: u16 = 0;
    let mut exports = std::collections::BTreeSet::new();
    for &(sh_type, sh_offset, sh_size, sh_link, entsize) in &sections {
        if sh_type != SHT_DYNSYM {
            continue;
        }
        let sh_entsize = if entsize < 24 { 24 } else { entsize };
        if sh_link >= sections.len() {
            bail!("{name}: invalid .dynsym sh_link={sh_link}");
        }
        let (_, str_off, str_size, _, _) = sections[sh_link];
        if sh_offset + sh_size > data.len() || str_off + str_size > data.len() {
            bail!("{name}: truncated .dynsym or .dynstr section");
        }
        let dynstr = &data[str_off..str_off + str_size];
        let count = sh_size / sh_entsize;
        for j in 0..count {
            let sym_off = sh_offset + j * sh_entsize;
            let st_name = rd32(sym_off) as usize;
            let st_shndx = rd16(sym_off + 6);
            let st_value = rd64(sym_off + 8);
            if st_name == 0 || st_shndx == SHN_UNDEF || (st_shndx as usize) >= e_shnum || st_value == 0 {
                continue;
            }
            if st_name >= dynstr.len() {
                continue;
            }
            let end = dynstr[st_name..].iter().position(|&b| b == 0).map(|p| st_name + p).unwrap_or(dynstr.len());
            exports.insert(String::from_utf8_lossy(&dynstr[st_name..end]).into_owned());
        }
    }
    Ok(exports)
}

/// Verify an ELF exports all five required SAP symbols.
pub fn verify_sap_symbols(name: &str, data: &[u8]) -> crate::Result<()> {
    let exports = elf_defined_dynsyms(name, data)?;
    let missing: Vec<&str> = REQUIRED_SAP_SYMBOLS.iter().copied().filter(|s| !exports.contains(*s)).collect();
    if !missing.is_empty() {
        bail!("{name}: missing required exported SAP symbol(s): {}", missing.join(", "));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flavor_parse() {
        assert_eq!(Flavor::parse("macos").unwrap(), Flavor::Macos);
        assert_eq!(Flavor::parse("android").unwrap(), Flavor::Android);
        assert!(Flavor::parse("windows").is_err());
        assert_eq!(Flavor::Macos.as_str(), "macos");
    }

    #[test]
    fn fp_engine_dirs_priority() {
        std::env::remove_var("ONEIOS_FP_ENGINES");
        let dirs = fp_engine_dirs(Some(Path::new("/opt/sapd-home")));
        assert_eq!(dirs[0], Path::new("/opt/sapd-home/fp-engines"));
        assert_eq!(dirs[1], Path::new(FP_ENGINES_OVERRIDE));
        assert_eq!(dirs[2], Path::new(FP_ENGINES_FALLBACK));
    }

    #[test]
    fn rejects_non_aarch64_elf() {
        // 64-byte all-zero buffer with ELF magic but wrong class/machine.
        let mut e = vec![0u8; 128];
        e[..4].copy_from_slice(b"\x7fELF");
        assert!(verify_aarch64_elf("x", &e).is_err());
        assert!(verify_aarch64_elf("x", b"not-elf").is_err());
    }

    #[test]
    fn octal_and_subslice() {
        assert_eq!(parse_octal(b"000755").unwrap(), 0o755);
        assert_eq!(find_subslice(b"abcdefg", b"cde"), Some(2));
        assert_eq!(find_subslice(b"abc", b"xyz"), None);
    }

    #[test]
    fn dynsym_parses_a_synthetic_elf() {
        // A hand-built ELF64 AArch64 with one .dynsym exporting "N8jdR29h".
        let elf = synthetic_elf_with_symbol("N8jdR29h");
        let syms = elf_defined_dynsyms("t", &elf).unwrap();
        assert!(syms.contains("N8jdR29h"), "{syms:?}");
    }

    /// Build a minimal valid ELF64 AArch64 with a .dynstr + .dynsym defining one
    /// symbol, enough to exercise [`elf_defined_dynsyms`].
    fn synthetic_elf_with_symbol(sym: &str) -> Vec<u8> {
        // Layout: [ehdr 64][dynstr][dynsym 2 entries][shdr table 3 sections]
        let mut dynstr = vec![0u8]; // index 0 = empty name
        let name_off = dynstr.len() as u32;
        dynstr.extend_from_slice(sym.as_bytes());
        dynstr.push(0);

        let ehdr_size = 64usize;
        let dynstr_off = ehdr_size;
        let dynsym_off = dynstr_off + dynstr.len();
        let mut dynsym = Vec::new();
        // entry 0: null symbol
        dynsym.extend_from_slice(&[0u8; 24]);
        // entry 1: st_name, st_info, st_other, st_shndx=1, st_value!=0, st_size
        dynsym.extend_from_slice(&name_off.to_le_bytes());
        dynsym.push(0x12); // st_info
        dynsym.push(0); // st_other
        dynsym.extend_from_slice(&1u16.to_le_bytes()); // st_shndx
        dynsym.extend_from_slice(&0x1000u64.to_le_bytes()); // st_value
        dynsym.extend_from_slice(&0u64.to_le_bytes()); // st_size

        let shoff = dynsym_off + dynsym.len();
        let shentsize = 64usize;
        let shnum = 3usize; // 0=null, 1=.dynstr, 2=.dynsym

        let mut buf = vec![0u8; shoff + shnum * shentsize];
        buf[..4].copy_from_slice(b"\x7fELF");
        buf[4] = 2; // ELF64
        buf[5] = 1; // little-endian
        buf[18..20].copy_from_slice(&183u16.to_le_bytes()); // AArch64
        buf[40..48].copy_from_slice(&(shoff as u64).to_le_bytes()); // e_shoff
        buf[58..60].copy_from_slice(&(shentsize as u16).to_le_bytes()); // e_shentsize
        buf[60..62].copy_from_slice(&(shnum as u16).to_le_bytes()); // e_shnum
        buf[dynstr_off..dynstr_off + dynstr.len()].copy_from_slice(&dynstr);
        buf[dynsym_off..dynsym_off + dynsym.len()].copy_from_slice(&dynsym);

        let put_shdr = |buf: &mut [u8], idx: usize, sh_type: u32, off: u64, size: u64, link: u32, entsize: u64| {
            let base = shoff + idx * shentsize;
            buf[base + 4..base + 8].copy_from_slice(&sh_type.to_le_bytes());
            buf[base + 24..base + 32].copy_from_slice(&off.to_le_bytes());
            buf[base + 32..base + 40].copy_from_slice(&size.to_le_bytes());
            buf[base + 40..base + 44].copy_from_slice(&link.to_le_bytes());
            buf[base + 56..base + 64].copy_from_slice(&entsize.to_le_bytes());
        };
        // section 1 = .dynstr (SHT_STRTAB=3)
        put_shdr(&mut buf, 1, 3, dynstr_off as u64, dynstr.len() as u64, 0, 0);
        // section 2 = .dynsym (SHT_DYNSYM=11), link -> section 1
        put_shdr(&mut buf, 2, 11, dynsym_off as u64, dynsym.len() as u64, 1, 24);
        buf
    }
}
