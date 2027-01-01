//! Build-time fetch + verify of the sapd SAP/NAC engine flavors.
//!
//! This is the Rust replacement (no Python) for the retired AppleAuthStore
//! scripts `sapd/scripts/fetch-fp-engines.py`, `extract-fp-engines.py`,
//! `fetch-aoskit.py` and the asset-fetch parts of `build-sapd.py`. It stages the
//! git-ignored `fp-engines` directory that `sapd` loads at runtime
//! (`tools/sapd/src/engines.rs`).
//!
//! Two flavors:
//!
//! - [`fetch_macos`]: the x86-64 CoreFP flavor. Delegates to the host `sapd`
//!   binary (`sapd assets fetch --flavor macos DIR`), which fetches the four
//!   pinned CoreFP/CommerceKit files and the AOSKit x86-64 NAC slice using
//!   sapd's own verified byte-range + XAR/cpio/bzip2 readers. Keeping that in
//!   sapd avoids a second Apple-package decoder in the build crate.
//! - [`fetch_android`]: the arm64-v8a flavor. Downloads Apple's public Apple
//!   Music APK (or reuses a local archive/dir), extracts the `arm64-v8a`
//!   `libCoreFP.so` and `libstoreapi.so` (or `libstoreservicescore.so` staged as
//!   `libstoreapi.so`), verifies the ELF64 AArch64 header and the five required
//!   exported SAP symbols, and stages the verified pair into `DIR/fp-engines`.
//!   The APK is never retained and never committed.
//!
//! Downloads shell out to `curl` and archive extraction to `unzip`, matching the
//! rest of the sapd build (build_sapd.rs); no new crates.io dependency is added.
//! The ELF verification mirrors `sapd::engines` so the build host rejects a bad
//! engine before it is ever staged (the two live in different workspaces).

use std::error::Error;
use std::path::{Path, PathBuf};
use std::process::Command;

type Result<T> = std::result::Result<T, Box<dyn Error + Send + Sync>>;

/// Apple's public Android Apple Music APK (the arm64-v8a SAP engines live here).
pub const DEFAULT_APK_URL: &str = "https://apps.mzstatic.com/content/android-apple-music-apk/applemusic.apk";

/// The staged engine library names.
pub const CORE_FP: &str = "libCoreFP.so";
pub const STORE_API: &str = "libstoreapi.so";
/// Additional Android Apple Music FairPlay/LSKD/ADI/FPDI libraries extracted when present
/// for the native AArch64 helper. The Music Radio observer does not load these libraries.
pub const EXTRA_COREFP_LIBS: [&str; 4] = ["libCoreLSKD.so", "libCoreADI.so", "libFPDIFor3P.so", "libc++_shared.so"];
/// Accepted store libraries, in preference order (staged as `libstoreapi.so`).
const STORE_CANDIDATES: [&str; 2] = ["libstoreapi.so", "libstoreservicescore.so"];
/// The five SAP symbols `libstoreapi.so` must export (same set as `sapd::engines`).
const REQUIRED_SAP_SYMBOLS: [&str; 5] = ["N8jdR29h", "cp2g1b9ro", "Mib5yocT", "Fc3vhtJDvr", "IPaI1oem5iL"];

/// The macOS (x86-64 CoreFP + AOSKit NAC) flavor: run the host `sapd` binary's
/// verified fetch into `dir` (which must be the sapd-home/kit root; sapd stages
/// the CoreFP cache under it and `fp-engines/AOSKit_x86_64.zlib`).
pub fn fetch_macos(sapd_bin: &Path, dir: &Path) -> Result<()> {
    std::fs::create_dir_all(dir)?;
    run(Command::new(sapd_bin).arg("assets").arg("fetch").arg("--flavor").arg("macos").arg(dir))
}

/// The Android (arm64-v8a) flavor: fetch/reuse, extract, verify and stage the
/// SAP engines into `fp_engines_dir`. `reuse` is searched (local APK/archive or
/// a directory holding the `.so` files) before downloading `apk_url`.
pub fn fetch_android(fp_engines_dir: &Path, apk_url: &str, reuse: &[PathBuf]) -> Result<()> {
    std::fs::create_dir_all(fp_engines_dir)?;

    // Reuse an already-verified staged set (including libCoreLSKD.so for native corefp-helper).
    if verify_staged_pair(fp_engines_dir).is_ok()
        && EXTRA_COREFP_LIBS.iter().all(|name| fp_engines_dir.join(name).is_file())
    {
        eprintln!("sapd-android: using verified fp-engines already in {}", fp_engines_dir.display());
        return Ok(());
    }

    for cand in reuse {
        if !cand.exists() {
            continue;
        }
        match collect_and_stage(cand, fp_engines_dir) {
            Ok(()) => {
                eprintln!("sapd-android: reused verified fp-engines from {}", cand.display());
                return Ok(());
            }
            Err(e) => eprintln!("sapd-android: skipping reuse candidate {}: {e}", cand.display()),
        }
    }

    let tmp = tempdir(fp_engines_dir)?;
    let apk = tmp.path.join("applemusic.apk");
    eprintln!("sapd-android: downloading Apple Music APK from {apk_url} ...");
    curl_download(apk_url, &apk)?;
    collect_and_stage(&apk, fp_engines_dir)?;
    eprintln!("sapd-android: staged verified fp-engines into {}", fp_engines_dir.display());
    Ok(())
}

/// Extract the required libraries from `src` (an APK/zip/dir), verify them, and
/// stage into `out_dir`.
fn collect_and_stage(src: &Path, out_dir: &Path) -> Result<()> {
    let tmp = tempdir(out_dir)?;
    let (core, store, store_source, extras) = collect_from_archive(src, tmp.path())?;

    verify_aarch64_elf(CORE_FP, &core)?;
    verify_sap_symbols(&store_source, &store)?;
    for (name, bytes) in &extras {
        verify_aarch64_elf(name, bytes)?;
    }

    stage_atomic(out_dir, CORE_FP, &core)?;
    stage_atomic(out_dir, STORE_API, &store)?;
    let mut staged_extras = Vec::new();
    for (name, bytes) in &extras {
        stage_atomic(out_dir, name, bytes)?;
        staged_extras.push(format!("{name} ({} B)", bytes.len()));
    }
    eprintln!(
        "sapd-android: verified {CORE_FP} ({} B) and {STORE_API} ({} B, from {store_source}, {} SAP exports){}",
        core.len(),
        store.len(),
        REQUIRED_SAP_SYMBOLS.len(),
        if staged_extras.is_empty() { String::new() } else { format!(" + {}", staged_extras.join(", ")) }
    );
    Ok(())
}

/// Find `libCoreFP.so`, a store library, and any sibling FairPlay/LSKD/ADI/FPDI
/// libraries under an `arm64-v8a/` path inside `src` (a directory, or a `.apk`/`.zip`
/// extracted with `unzip`, including one level of nested split APKs).
fn collect_from_archive(src: &Path, work: &Path) -> Result<(Vec<u8>, Vec<u8>, String, Vec<(String, Vec<u8>)>)> {
    let search_root: PathBuf = if src.is_dir() {
        src.to_path_buf()
    } else {
        let ex = work.join("extract");
        std::fs::create_dir_all(&ex)?;
        unzip_into(src, &ex)?;
        // Unpack one level of nested split APKs (config.arm64_v8a.apk, base.apk).
        let nested: Vec<PathBuf> = find_files(&ex, &|name| {
            let n = name.to_ascii_lowercase();
            name.ends_with(".apk") && (n.contains("arm64") || n.contains("config") || name == "base.apk")
        });
        for apk in nested {
            let sub = ex.join(format!(".nested-{}", apk.file_name().unwrap().to_string_lossy()));
            std::fs::create_dir_all(&sub)?;
            // A nested extract failure is not fatal; the base APK may hold the libs.
            let _ = unzip_into(&apk, &sub);
        }
        ex
    };

    let core_path = best_candidate(&search_root, CORE_FP)
        .ok_or_else(|| format!("{}: no arm64-v8a {CORE_FP} found", src.display()))?;
    let core = std::fs::read(&core_path)?;

    let mut extras = Vec::new();
    for extra in EXTRA_COREFP_LIBS {
        if let Some(p) = best_candidate(&search_root, extra) {
            extras.push((extra.to_string(), std::fs::read(&p)?));
        }
    }

    for cand in STORE_CANDIDATES {
        if let Some(p) = best_candidate(&search_root, cand) {
            let store = std::fs::read(&p)?;
            return Ok((core, store, cand.to_string(), extras));
        }
    }
    Err(format!("{}: no arm64-v8a store library ({})", src.display(), STORE_CANDIDATES.join(" or ")).into())
}

/// The best match for `base` under `root`, preferring one on an `arm64-v8a` path.
fn best_candidate(root: &Path, base: &str) -> Option<PathBuf> {
    let matches = find_files(root, &|name| name == base);
    matches.iter().find(|p| p.components().any(|c| c.as_os_str() == "arm64-v8a")).or_else(|| matches.first()).cloned()
}

/// Recursively collect files under `root` whose file name satisfies `want`.
fn find_files(root: &Path, want: &dyn Fn(&str) -> bool) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                if want(name) {
                    out.push(path.clone());
                }
            }
        }
    }
    out.sort();
    out
}

fn stage_atomic(out_dir: &Path, name: &str, data: &[u8]) -> Result<()> {
    let dst = out_dir.join(name);
    let tmp = out_dir.join(format!(".{name}.tmp"));
    std::fs::write(&tmp, data)?;
    set_mode_644(&tmp);
    std::fs::rename(&tmp, &dst)?;
    Ok(())
}

fn verify_staged_pair(dir: &Path) -> Result<()> {
    let core = std::fs::read(dir.join(CORE_FP))?;
    let store = std::fs::read(dir.join(STORE_API))?;
    verify_aarch64_elf(CORE_FP, &core)?;
    verify_sap_symbols(STORE_API, &store)?;
    Ok(())
}

// ----------------------------------------------------------------------------
// ELF64 AArch64 verification (ported from extract-fp-engines.py).
// ----------------------------------------------------------------------------

pub fn verify_aarch64_elf(name: &str, data: &[u8]) -> Result<()> {
    if data.len() < 64 || &data[..4] != b"\x7fELF" {
        return Err(format!("{name}: not an ELF binary").into());
    }
    let (ei_class, ei_data) = (data[4], data[5]);
    let e_machine = u16::from_le_bytes([data[18], data[19]]);
    if ei_class != 2 || ei_data != 1 || e_machine != 183 {
        return Err(format!(
            "{name}: expected ELF64 little-endian AArch64 (class=2 data=1 machine=183), got \
             class={ei_class} data={ei_data} machine={e_machine}"
        )
        .into());
    }
    Ok(())
}

fn elf_defined_dynsyms(name: &str, data: &[u8]) -> Result<std::collections::BTreeSet<String>> {
    verify_aarch64_elf(name, data)?;
    let rd64 = |o: usize| u64::from_le_bytes(data[o..o + 8].try_into().unwrap()) as usize;
    let rd32 = |o: usize| u32::from_le_bytes(data[o..o + 4].try_into().unwrap());
    let rd16 = |o: usize| u16::from_le_bytes(data[o..o + 2].try_into().unwrap());

    let e_shoff = rd64(40);
    let e_shentsize = rd16(58) as usize;
    let e_shnum = rd16(60) as usize;
    if e_shoff == 0 || e_shnum == 0 || e_shentsize < 64 {
        return Err(format!("{name}: missing ELF section header table").into());
    }
    if e_shoff + e_shnum * e_shentsize > data.len() {
        return Err(format!("{name}: truncated ELF section header table").into());
    }

    let mut sections: Vec<(u32, usize, usize, usize, usize)> = Vec::with_capacity(e_shnum);
    for i in 0..e_shnum {
        let off = e_shoff + i * e_shentsize;
        sections.push((rd32(off + 4), rd64(off + 24), rd64(off + 32), rd32(off + 40) as usize, rd64(off + 56)));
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
            return Err(format!("{name}: invalid .dynsym sh_link={sh_link}").into());
        }
        let (_, str_off, str_size, _, _) = sections[sh_link];
        if sh_offset + sh_size > data.len() || str_off + str_size > data.len() {
            return Err(format!("{name}: truncated .dynsym or .dynstr section").into());
        }
        let dynstr = &data[str_off..str_off + str_size];
        for j in 0..(sh_size / sh_entsize) {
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

pub fn verify_sap_symbols(name: &str, data: &[u8]) -> Result<()> {
    let exports = elf_defined_dynsyms(name, data)?;
    let missing: Vec<&str> = REQUIRED_SAP_SYMBOLS.iter().copied().filter(|s| !exports.contains(*s)).collect();
    if !missing.is_empty() {
        return Err(format!("{name}: missing required exported SAP symbol(s): {}", missing.join(", ")).into());
    }
    Ok(())
}

// ----------------------------------------------------------------------------
// Small process + fs helpers (curl / unzip, like the rest of the sapd build).
// ----------------------------------------------------------------------------

fn curl_download(url: &str, output: &Path) -> Result<()> {
    require_tool("curl")?;
    run(Command::new("curl")
        .args(["-fL", "--retry", "3", "-A", "oneios-fp-engines-fetcher/1.0", url, "-o"])
        .arg(output))
}

fn unzip_into(archive: &Path, dir: &Path) -> Result<()> {
    require_tool("unzip")?;
    run(Command::new("unzip").arg("-oq").arg(archive).arg("-d").arg(dir))
}

fn require_tool(name: &str) -> Result<()> {
    if Command::new(name).arg("--version").output().is_ok() {
        return Ok(());
    }
    // `unzip -v` is the version form; try a bare spawn as a fallback probe.
    if Command::new(name).output().is_ok() {
        return Ok(());
    }
    Err(format!("required tool `{name}` not found on PATH").into())
}

fn run(cmd: &mut Command) -> Result<()> {
    let status = cmd.status().map_err(|e| format!("spawn {cmd:?}: {e}"))?;
    if !status.success() {
        return Err(format!("command failed ({status}): {cmd:?}").into());
    }
    Ok(())
}

fn set_mode_644(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o644));
    }
    #[cfg(not(unix))]
    let _ = path;
}

/// A scratch directory under `parent` that is removed on drop.
struct TempDir {
    path: PathBuf,
}
impl TempDir {
    fn path(&self) -> &Path {
        &self.path
    }
}
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

fn tempdir(parent: &Path) -> Result<TempDir> {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let path = parent.join(format!(".sapd-android-{}-{nanos}", std::process::id()));
    std::fs::create_dir_all(&path)?;
    Ok(TempDir { path })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_non_aarch64_elf() {
        let mut e = vec![0u8; 128];
        e[..4].copy_from_slice(b"\x7fELF");
        e[4] = 2;
        e[5] = 1;
        e[18..20].copy_from_slice(&62u16.to_le_bytes()); // x86-64, not AArch64
        assert!(verify_aarch64_elf("x", &e).is_err());
        assert!(verify_aarch64_elf("x", b"short").is_err());
    }

    #[test]
    fn sap_symbol_verification() {
        let good = synthetic_elf(&REQUIRED_SAP_SYMBOLS);
        verify_sap_symbols(STORE_API, &good).expect("all symbols present");
        let partial = synthetic_elf(&["N8jdR29h", "cp2g1b9ro"]);
        assert!(verify_sap_symbols(STORE_API, &partial).is_err());
    }

    #[test]
    fn best_candidate_prefers_arm64() {
        let tmp = tempdir(Path::new(".")).unwrap();
        let a = tmp.path().join("x86_64");
        let b = tmp.path().join("arm64-v8a");
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        std::fs::write(a.join(CORE_FP), b"x").unwrap();
        std::fs::write(b.join(CORE_FP), b"y").unwrap();
        let picked = best_candidate(tmp.path(), CORE_FP).unwrap();
        assert!(picked.components().any(|c| c.as_os_str() == "arm64-v8a"), "{picked:?}");
    }

    /// Minimal valid ELF64 AArch64 with a `.dynstr` + `.dynsym` defining `syms`.
    fn synthetic_elf(syms: &[&str]) -> Vec<u8> {
        let mut dynstr = vec![0u8];
        let mut offs = Vec::new();
        for s in syms {
            offs.push(dynstr.len() as u32);
            dynstr.extend_from_slice(s.as_bytes());
            dynstr.push(0);
        }
        let ehdr = 64usize;
        let dynstr_off = ehdr;
        let dynsym_off = dynstr_off + dynstr.len();
        let mut dynsym = vec![0u8; 24]; // null symbol
        for off in &offs {
            dynsym.extend_from_slice(&off.to_le_bytes());
            dynsym.push(0x12);
            dynsym.push(0);
            dynsym.extend_from_slice(&1u16.to_le_bytes()); // st_shndx
            dynsym.extend_from_slice(&0x1000u64.to_le_bytes()); // st_value
            dynsym.extend_from_slice(&0u64.to_le_bytes());
        }
        let shoff = dynsym_off + dynsym.len();
        let shentsize = 64usize;
        let shnum = 3usize;
        let mut buf = vec![0u8; shoff + shnum * shentsize];
        buf[..4].copy_from_slice(b"\x7fELF");
        buf[4] = 2;
        buf[5] = 1;
        buf[18..20].copy_from_slice(&183u16.to_le_bytes());
        buf[40..48].copy_from_slice(&(shoff as u64).to_le_bytes());
        buf[58..60].copy_from_slice(&(shentsize as u16).to_le_bytes());
        buf[60..62].copy_from_slice(&(shnum as u16).to_le_bytes());
        buf[dynstr_off..dynstr_off + dynstr.len()].copy_from_slice(&dynstr);
        buf[dynsym_off..dynsym_off + dynsym.len()].copy_from_slice(&dynsym);
        let put = |buf: &mut [u8], idx: usize, ty: u32, off: u64, size: u64, link: u32, ent: u64| {
            let b = shoff + idx * shentsize;
            buf[b + 4..b + 8].copy_from_slice(&ty.to_le_bytes());
            buf[b + 24..b + 32].copy_from_slice(&off.to_le_bytes());
            buf[b + 32..b + 40].copy_from_slice(&size.to_le_bytes());
            buf[b + 40..b + 44].copy_from_slice(&link.to_le_bytes());
            buf[b + 56..b + 64].copy_from_slice(&ent.to_le_bytes());
        };
        put(&mut buf, 1, 3, dynstr_off as u64, dynstr.len() as u64, 0, 0);
        put(&mut buf, 2, 11, dynsym_off as u64, dynsym.len() as u64, 1, 24);
        buf
    }
}
