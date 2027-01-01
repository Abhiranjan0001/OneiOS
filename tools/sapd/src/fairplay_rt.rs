//! Paired macOS 27.0.1 (`26A434`) `FairPlayIOKit` kext + `fairplayd` daemon
//! Unicorn ARM64 runtime.
//!
//! Ported from the FairPlay kext + daemon pair of `ModernADI`
//! (`londek/ipadecrypt` via `brunostjohn/ios-on-switch-lmao`), built on top of
//! `tools/sapd/corefp/nac_arm64.cpp`. No Apple binaries are committed: the
//! pinned `fairplayd_26A434` and `FairPlayIOKit_26A434` images are staged in
//! `fp-engines` by `oneios-tool sapd fairplay-fetch` and verified before they
//! are mapped.

use crate::engines;
use anyhow::{bail, Context};
use sha2::{Digest, Sha256};
use std::ffi::c_char;
use std::os::raw::{c_int, c_void};
use std::path::Path;
use std::ptr;

/// Pinned filename for the thinned macOS 27.0.1 (`26A434`) arm64e `fairplayd` slice.
pub const FAIRPLAYD_FILENAME: &str = "fairplayd_26A434";
/// Pinned filename for the exported macOS 27.0.1 (`26A434`) `FairPlayIOKit` kext.
pub const FAIRPLAY_KEXT_FILENAME: &str = "FairPlayIOKit_26A434";
/// Pinned filename for the thinned macOS 27.0.1 (`26A434`) arm64e `adid` slice.
pub const ADID_FILENAME: &str = "adid_26A434";
/// Pinned filename for the thinned macOS 27.0.1 (`26A434`) arm64e `lskdd` slice.
pub const LSKDD_FILENAME: &str = "lskdd_26A434";

/// Exact pinned size of the macOS 27.0.1 (`26A434`) arm64e `fairplayd` slice.
pub const FAIRPLAYD_SIZE: usize = 17_389_744;
/// Exact pinned SHA-256 of the macOS 27.0.1 (`26A434`) arm64e `fairplayd` slice.
pub const FAIRPLAYD_SHA256: &str = "1e58d37e9602dd0ca5e24b14762063b6c310248b4d3a94272771d815e4ea1784";
/// Exact pinned size of the macOS 27.0.1 (`26A434`) arm64e `adid` slice.
pub const ADID_SIZE: usize = 3_047_808;
/// Exact pinned SHA-256 of the macOS 27.0.1 (`26A434`) arm64e `adid` slice.
pub const ADID_SHA256: &str = "43419a206c28bc93ecb8884256088d18306a0a462350f83adbced8e60a94e390";
/// Exact pinned size of the macOS 27.0.1 (`26A434`) arm64e `lskdd` slice.
pub const LSKDD_SIZE: usize = 15_252_800;
/// Exact pinned SHA-256 of the macOS 27.0.1 (`26A434`) arm64e `lskdd` slice.
pub const LSKDD_SHA256: &str = "958c01884bba34fa9be65ed8278d1e0236db58ca02a8c40b2e805cc6f730c24a";

extern "C" {
    fn oneios_fairplay_rt_create(
        fairplayd_image: *const u8,
        fairplayd_len: usize,
        kext_image: *const u8,
        kext_len: usize,
        host_uuid_16: *const u8,
        out: *mut *mut c_void,
        err_buf: *mut c_char,
        err_cap: usize,
    ) -> c_int;
    fn oneios_fairplay_rt_destroy(rt: *mut c_void);
    fn oneios_fairplay_rt_mach_rpc(
        rt: *mut c_void,
        request: *const u8,
        request_len: usize,
        receive_cap: usize,
        out_reply: *mut *mut u8,
        out_reply_len: *mut usize,
        err_buf: *mut c_char,
        err_cap: usize,
    ) -> c_int;
    fn oneios_fairplay_rt_mach_rpc_envelope(
        rt: *mut c_void,
        env: *const u8,
        env_len: usize,
        receive_cap: usize,
        out_env: *mut *mut u8,
        out_env_len: *mut usize,
        err_buf: *mut c_char,
        err_cap: usize,
    ) -> c_int;
    fn oneios_fairplay_rt_xpc_rpc(
        rt: *mut c_void,
        env: *const u8,
        env_len: usize,
        out_env: *mut *mut u8,
        out_env_len: *mut usize,
        err_buf: *mut c_char,
        err_cap: usize,
    ) -> c_int;
    fn oneios_fairplay_rt_last_trace(rt: *mut c_void, out_buf: *mut c_char, out_cap: usize) -> usize;
    fn oneios_fairplay_rt_set_vfs_dir(
        rt: *mut c_void,
        dir_path: *const c_char,
        err_buf: *mut c_char,
        err_cap: usize,
    ) -> c_int;
    fn oneios_fairplay_rt_seed_vfs_file(
        rt: *mut c_void,
        guest_path: *const c_char,
        data: *const u8,
        len: usize,
        err_buf: *mut c_char,
        err_cap: usize,
    ) -> c_int;
    fn oneios_fairplay_rt_vfs_file_count(rt: *mut c_void) -> usize;
    fn oneios_fairplay_rt_set_mac(rt: *mut c_void, mac_6: *const u8) -> c_int;
    fn oneios_fairplay_rt_load_adid(
        rt: *mut c_void,
        adid_image: *const u8,
        adid_len: usize,
        err_buf: *mut c_char,
        err_cap: usize,
    ) -> c_int;
    fn oneios_fairplay_rt_load_lskdd(
        rt: *mut c_void,
        lskdd_image: *const u8,
        lskdd_len: usize,
        err_buf: *mut c_char,
        err_cap: usize,
    ) -> c_int;
    fn oneios_fairplay_rt_lskd_mach_rpc_envelope(
        rt: *mut c_void,
        env: *const u8,
        env_len: usize,
        receive_cap: usize,
        out_env: *mut *mut u8,
        out_len: *mut usize,
        err_buf: *mut c_char,
        err_cap: usize,
    ) -> c_int;
    fn oneios_fairplay_rt_lskd_xpc_rpc(
        rt: *mut c_void,
        env: *const u8,
        env_len: usize,
        out_env: *mut *mut u8,
        out_env_len: *mut usize,
        err_buf: *mut c_char,
        err_cap: usize,
    ) -> c_int;
    fn oneios_fairplay_rt_has_adid(rt: *mut c_void) -> c_int;
    fn oneios_fairplay_rt_has_lskdd(rt: *mut c_void) -> c_int;
    fn oneios_fairplay_rt_iokit_call(
        rt: *mut c_void,
        selector: u32,
        input: *const u8,
        input_len: usize,
        indirect: *const u8,
        indirect_len: usize,
        output_cap: usize,
        out_buf: *mut *mut u8,
        out_len: *mut usize,
        out_indirect: *mut *mut u8,
        out_indirect_len: *mut usize,
        out_code: *mut i32,
        err_buf: *mut c_char,
        err_cap: usize,
    ) -> c_int;
    fn oneios_nac_arm64_free_buf(buf: *mut u8);
    fn oneios_nac_arm64_validate_macho(buf: *const u8, len: usize) -> c_int;
    fn oneios_fairplay_emulate_ioaes(
        src: *const u8,
        len: usize,
        iv: *const u8,
        op: u32,
        key_data: *const u8,
        dst: *mut u8,
        out_iv: *mut u8,
    ) -> c_int;
}

/// Output of an emulated `FairPlayIOKit` `IOConnectCallStructMethod` call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IoKitReply {
    pub output: Vec<u8>,
    pub indirect: Vec<u8>,
    pub code: i32,
}

/// Resident Unicorn ARM64 runtime hosting the paired macOS 27.0.1 (`26A434`)
/// `FairPlayIOKit` kext and `fairplayd` daemon.
pub struct FairPlayRuntime {
    raw: *mut c_void,
}

// SAFETY: The underlying C++ `FairPlayRuntime` serializes all engine calls with an internal `std::mutex`.
unsafe impl Send for FairPlayRuntime {}
unsafe impl Sync for FairPlayRuntime {}

impl Drop for FairPlayRuntime {
    fn drop(&mut self) {
        if !self.raw.is_null() {
            // SAFETY: `self.raw` was created by `oneios_fairplay_rt_create` and is destroyed once.
            unsafe { oneios_fairplay_rt_destroy(self.raw) };
            self.raw = ptr::null_mut();
        }
    }
}

fn c_err_string(buf: &[c_char]) -> String {
    let bytes: Vec<u8> = buf.iter().take_while(|&&c| c != 0).map(|&c| c as u8).collect();
    String::from_utf8_lossy(&bytes).into_owned()
}

fn hex_digest(data: &[u8]) -> String {
    let digest = Sha256::digest(data);
    let mut out = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write as _;
        let _ = write!(out, "{b:02x}");
    }
    out
}

/// Verify the pinned macOS 27.0.1 (`26A434`) arm64e `fairplayd` slice.
pub fn verify_fairplayd(data: &[u8]) -> crate::Result<()> {
    if data.len() != FAIRPLAYD_SIZE {
        bail!("fairplayd_26A434 has size {}, expected {FAIRPLAYD_SIZE}", data.len());
    }
    let got = hex_digest(data);
    if got != FAIRPLAYD_SHA256 {
        bail!("fairplayd_26A434 SHA-256 mismatch: got {got}, expected {FAIRPLAYD_SHA256}");
    }
    Ok(())
}

/// Verify the pinned macOS 27.0.1 (`26A434`) arm64e `adid` slice.
pub fn verify_adid(data: &[u8]) -> crate::Result<()> {
    if data.len() != ADID_SIZE {
        bail!("adid_26A434 has size {}, expected {ADID_SIZE}", data.len());
    }
    let got = hex_digest(data);
    if got != ADID_SHA256 {
        bail!("adid_26A434 SHA-256 mismatch: got {got}, expected {ADID_SHA256}");
    }
    Ok(())
}

/// Verify the pinned macOS 27.0.1 (`26A434`) arm64e `lskdd` slice.
pub fn verify_lskdd(data: &[u8]) -> crate::Result<()> {
    if data.len() != LSKDD_SIZE {
        bail!("lskdd_26A434 has size {}, expected {LSKDD_SIZE}", data.len());
    }
    let got = hex_digest(data);
    if got != LSKDD_SHA256 {
        bail!("lskdd_26A434 SHA-256 mismatch: got {got}, expected {LSKDD_SHA256}");
    }
    Ok(())
}

/// Load optional verified `adid_26A434` or `lskdd_26A434` from the `fp-engines` directories.
fn load_optional_image(
    home_override: Option<&Path>,
    names: &[&str],
    verify: fn(&[u8]) -> crate::Result<()>,
) -> Option<Vec<u8>> {
    for dir in engines::fp_engine_dirs(home_override) {
        let Some(path) = names.iter().map(|n| dir.join(n)).find(|p| p.is_file()) else {
            continue;
        };
        match std::fs::read(&path).and_then(|b| verify(&b).map(|()| b).map_err(std::io::Error::other)) {
            Ok(bytes) => return Some(bytes),
            Err(e) => eprintln!("sapd[fairplay]: warning: skipping {}: {e}", path.display()),
        }
    }
    None
}

/// Verify that `FairPlayIOKit_26A434` is a valid arm64/arm64e Mach-O image.
pub fn verify_fairplay_kext(data: &[u8]) -> crate::Result<()> {
    if data.is_empty() {
        bail!("FairPlayIOKit_26A434 is empty");
    }
    // SAFETY: `data` is a valid readable slice for the duration of the call.
    let rc = unsafe { oneios_nac_arm64_validate_macho(data.as_ptr(), data.len()) };
    if rc != 0 {
        bail!("FairPlayIOKit_26A434 failed arm64 Mach-O validation");
    }
    Ok(())
}

/// Load `fairplayd_26A434` and `FairPlayIOKit_26A434` from the first `fp-engines`
/// directory that contains both (also accepting un-suffixed `fairplayd` / `FairPlayIOKit`).
pub fn load_images(home_override: Option<&Path>) -> crate::Result<(Vec<u8>, Vec<u8>)> {
    let dirs = engines::fp_engine_dirs(home_override);
    for dir in &dirs {
        let fp_path = [FAIRPLAYD_FILENAME, "fairplayd"].into_iter().map(|n| dir.join(n)).find(|p| p.is_file());
        let kext_path =
            [FAIRPLAY_KEXT_FILENAME, "FairPlayIOKit"].into_iter().map(|n| dir.join(n)).find(|p| p.is_file());
        let (Some(fp_path), Some(kext_path)) = (fp_path, kext_path) else {
            continue;
        };
        let fp_bytes = std::fs::read(&fp_path).with_context(|| format!("read {}", fp_path.display()))?;
        verify_fairplayd(&fp_bytes).with_context(|| format!("verify {}", fp_path.display()))?;
        let kext_bytes = std::fs::read(&kext_path).with_context(|| format!("read {}", kext_path.display()))?;
        verify_fairplay_kext(&kext_bytes).with_context(|| format!("verify {}", kext_path.display()))?;
        return Ok((fp_bytes, kext_bytes));
    }
    bail!(
        "no verified FairPlay runtime pair ({FAIRPLAYD_FILENAME} + {FAIRPLAY_KEXT_FILENAME}) in any fp-engines dir: {}",
        dirs.iter().map(|d| d.display().to_string()).collect::<Vec<_>>().join(", ")
    );
}

fn parse_uuid_bytes(text: &str) -> Option<[u8; 16]> {
    let hex: Vec<u8> = text.bytes().filter(|&b| b != b'-').collect();
    if hex.len() != 32 {
        return None;
    }
    let mut out = [0u8; 16];
    for i in 0..16 {
        let hi = (hex[i * 2] as char).to_digit(16)?;
        let lo = (hex[i * 2 + 1] as char).to_digit(16)?;
        out[i] = ((hi << 4) | lo) as u8;
    }
    Some(out)
}

fn default_host_uuid() -> [u8; 16] {
    if let Some(id) = crate::nac::load_identity(None) {
        if let Some(uuid) = parse_uuid_bytes(&id.platform_uuid) {
            return uuid;
        }
    }
    *b"OneiOSFP26A434\x00\x01"
}

/// Parsed `IPATFPA1` (`.fpauth`) export containing the 6-byte hardware binding
/// and 1..2 `SC Info` authorization database blobs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FpAuthBundle {
    pub hardware: [u8; 6],
    pub databases: Vec<Vec<u8>>,
}

const FPAUTH_MAGIC: &[u8; 8] = b"IPATFPA1";
const FPAUTH_MAX_DB_BYTES: usize = 4 << 20;
const DEFAULT_FPAUTH_PATH: &str = "/private/var/oneios/fairplay/authorization.fpauth";

/// Parse an `IPATFPA1` (`.fpauth`) authorization export.
pub fn parse_fpauth_scinfo(bytes: &[u8]) -> crate::Result<FpAuthBundle> {
    if bytes.len() < 15 || &bytes[..8] != FPAUTH_MAGIC {
        bail!("invalid IPATFPA1 .fpauth magic or header");
    }
    let mut hardware = [0u8; 6];
    hardware.copy_from_slice(&bytes[8..14]);
    let count = bytes[14] as usize;
    if count == 0 || count > 2 {
        bail!("invalid .fpauth database count: {count}");
    }
    let mut pos = 15usize;
    let mut databases = Vec::with_capacity(count);
    for _ in 0..count {
        if pos + 4 > bytes.len() {
            bail!("truncated .fpauth database length");
        }
        let len = u32::from_le_bytes(bytes[pos..pos + 4].try_into().unwrap()) as usize;
        pos += 4;
        if len == 0 || len > FPAUTH_MAX_DB_BYTES || pos + len > bytes.len() {
            bail!("invalid .fpauth database bounds: {len}");
        }
        databases.push(bytes[pos..pos + len].to_vec());
        pos += len;
    }
    if pos != bytes.len() {
        bail!("unexpected trailing bytes in .fpauth ({} extra)", bytes.len() - pos);
    }
    Ok(FpAuthBundle { hardware, databases })
}

/// Resolve the persistent VFS backing directory for Unicorn `fairplayd` (`/var/db/fpsd/SC Info`, `adi`, `dvp`).
/// Avoids read-only native-sapd mounts (`/private/var/oneios/native-sapd/...`) by preferring
/// `$ONEIOS_FPSD_VFS_DIR`, then a writable directory under `/private/var/mobile/Library/Caches/oneios-fpsd-vfs`
/// (since `sapd` runs as `mobile`), before falling back to `<home>/fpsd-vfs`.
pub fn resolve_vfs_dir(home_override: Option<&Path>) -> Option<std::path::PathBuf> {
    if let Ok(env_dir) = std::env::var("ONEIOS_FPSD_VFS_DIR") {
        if !env_dir.is_empty() {
            return Some(std::path::PathBuf::from(env_dir));
        }
    }
    let home_candidate = home_override.map(|h| h.join("fpsd-vfs")).or_else(|| {
        std::env::var("SAPD_HOME").ok().filter(|s| !s.is_empty()).map(|s| std::path::PathBuf::from(s).join("fpsd-vfs"))
    });
    if let Some(ref p) = home_candidate {
        let s = p.to_string_lossy();
        if !s.starts_with("/private/var/oneios/native-sapd/") && !s.starts_with("/var/oneios/native-sapd/") {
            return Some(p.clone());
        }
    }
    Some(std::path::PathBuf::from("/private/var/mobile/Library/Caches/oneios-fpsd-vfs"))
}

/// Resolve the path to an imported `IPATFPA1` `.fpauth` file (if any).
pub fn resolve_fpauth_path() -> std::path::PathBuf {
    if let Ok(env_path) = std::env::var("ONEIOS_FPAUTH_PATH") {
        if !env_path.is_empty() {
            return std::path::PathBuf::from(env_path);
        }
    }
    std::path::PathBuf::from(DEFAULT_FPAUTH_PATH)
}

impl FairPlayRuntime {
    /// Load verified `fairplayd_26A434` + `FairPlayIOKit_26A434` from `fp-engines`
    /// and boot the paired Unicorn ARM64 runtime.
    pub fn open(home_override: Option<&Path>) -> crate::Result<Self> {
        let (fp_bytes, kext_bytes) = load_images(home_override)?;
        let uuid = default_host_uuid();
        let rt = Self::from_bytes(&fp_bytes, &kext_bytes, Some(&uuid))?;
        if let Some(mac) = crate::nac::load_store_guid_mac(None) {
            // SAFETY: `rt.raw` is a live runtime handle; `mac` is 6 bytes matching `oneios-anisetted`'s `store_guid`.
            let _ = unsafe { oneios_fairplay_rt_set_mac(rt.raw, mac.as_ptr()) };
        }
        if let Some(vfs_dir) = resolve_vfs_dir(home_override) {
            if let Err(e) = rt.set_vfs_dir(&vfs_dir) {
                eprintln!("sapd[fairplay]: warning: persistent fpsd-vfs disabled ({}): {e:#}", vfs_dir.display());
            }
        }
        let fpauth = resolve_fpauth_path();
        if fpauth.is_file() {
            match rt.seed_from_fpauth_path(&fpauth) {
                Ok(n) if n > 0 => {
                    eprintln!("sapd[fairplay]: seeded {n} SC Info file(s) from {}", fpauth.display());
                }
                Ok(_) => {}
                Err(e) => {
                    eprintln!("sapd[fairplay]: warning: failed to seed SC Info from {}: {e:#}", fpauth.display());
                }
            }
        }
        if let Some(adid_bytes) = load_optional_image(home_override, &[ADID_FILENAME, "adid"], verify_adid) {
            match rt.load_adid(&adid_bytes) {
                Ok(()) => eprintln!("sapd[fairplay]: paired macOS adid_26A434 Unicorn daemon ready"),
                Err(e) => eprintln!("sapd[fairplay]: warning: paired adid_26A434 failed to boot: {e:#}"),
            }
        }
        if let Some(lskdd_bytes) = load_optional_image(home_override, &[LSKDD_FILENAME, "lskdd"], verify_lskdd) {
            match rt.load_lskdd(&lskdd_bytes) {
                Ok(()) => eprintln!("sapd[fairplay]: paired macOS lskdd_26A434 Unicorn daemon ready"),
                Err(e) => eprintln!("sapd[fairplay]: warning: paired lskdd_26A434 failed to boot: {e:#}"),
            }
        }
        Ok(rt)
    }

    /// Boot the paired Unicorn ARM64 runtime directly from verified image bytes.
    pub fn from_bytes(fairplayd: &[u8], kext: &[u8], host_uuid: Option<&[u8; 16]>) -> crate::Result<Self> {
        verify_fairplayd(fairplayd)?;
        verify_fairplay_kext(kext)?;
        let mut raw: *mut c_void = ptr::null_mut();
        let mut err_buf = [0 as c_char; 512];
        let uuid_ptr = host_uuid.map(|u| u.as_ptr()).unwrap_or(ptr::null());
        // SAFETY: input buffers and out/err pointers remain valid for the duration of the FFI call.
        let rc = unsafe {
            oneios_fairplay_rt_create(
                fairplayd.as_ptr(),
                fairplayd.len(),
                kext.as_ptr(),
                kext.len(),
                uuid_ptr,
                &mut raw,
                err_buf.as_mut_ptr(),
                err_buf.len(),
            )
        };
        if rc != 0 || raw.is_null() {
            let detail = c_err_string(&err_buf);
            bail!("boot FairPlay Unicorn runtime: {}", if detail.is_empty() { "unknown error" } else { &detail });
        }
        Ok(Self { raw })
    }

    /// Dispatch a Mach RPC request to the resident `fairplayd` `CFMachPort` callback.
    pub fn mach_rpc(&self, request: &[u8], receive_cap: usize) -> crate::Result<Vec<u8>> {
        if request.is_empty() {
            bail!("FairPlay Mach RPC request is empty");
        }
        let mut out_ptr: *mut u8 = ptr::null_mut();
        let mut out_len: usize = 0;
        let mut err_buf = [0 as c_char; 512];
        // SAFETY: `self.raw` is a live runtime handle; buffers remain valid across the call.
        let rc = unsafe {
            oneios_fairplay_rt_mach_rpc(
                self.raw,
                request.as_ptr(),
                request.len(),
                receive_cap.max(request.len()),
                &mut out_ptr,
                &mut out_len,
                err_buf.as_mut_ptr(),
                err_buf.len(),
            )
        };
        if rc != 0 || out_ptr.is_null() {
            if !out_ptr.is_null() {
                // SAFETY: allocated by `oneios_fairplay_rt_mach_rpc`.
                unsafe { oneios_nac_arm64_free_buf(out_ptr) };
            }
            let detail = c_err_string(&err_buf);
            bail!("FairPlay Mach RPC failed: {}", if detail.is_empty() { "unknown error" } else { &detail });
        }
        // SAFETY: `out_ptr` points to `out_len` bytes allocated by C++ malloc and freed immediately below.
        let reply = unsafe { std::slice::from_raw_parts(out_ptr, out_len) }.to_vec();
        // SAFETY: allocated by `oneios_fairplay_rt_mach_rpc`.
        unsafe { oneios_nac_arm64_free_buf(out_ptr) };
        Ok(reply)
    }

    /// Dispatch a serialized `"FPME"` Mach RPC envelope (with optional complex OOL descriptors)
    /// to the resident `fairplayd` `CFMachPort` callback and return an `"FPME"` reply envelope.
    pub fn mach_rpc_envelope(&self, env: &[u8], receive_cap: usize) -> crate::Result<Vec<u8>> {
        if env.len() < 12 || &env[..4] != b"FPME" {
            bail!("FairPlay Mach RPC envelope missing FPME header");
        }
        let mut out_ptr: *mut u8 = ptr::null_mut();
        let mut out_len: usize = 0;
        let mut err_buf = [0 as c_char; 512];
        // SAFETY: `self.raw` is a live runtime handle; buffers remain valid across the call.
        let rc = unsafe {
            oneios_fairplay_rt_mach_rpc_envelope(
                self.raw,
                env.as_ptr(),
                env.len(),
                receive_cap.max(env.len()),
                &mut out_ptr,
                &mut out_len,
                err_buf.as_mut_ptr(),
                err_buf.len(),
            )
        };
        if rc != 0 || out_ptr.is_null() {
            if !out_ptr.is_null() {
                // SAFETY: allocated by `oneios_fairplay_rt_mach_rpc_envelope`.
                unsafe { oneios_nac_arm64_free_buf(out_ptr) };
            }
            let detail = c_err_string(&err_buf);
            bail!("FairPlay Mach RPC envelope failed: {}", if detail.is_empty() { "unknown error" } else { &detail });
        }
        // SAFETY: `out_ptr` points to `out_len` bytes allocated by C++ malloc and freed immediately below.
        let reply = unsafe { std::slice::from_raw_parts(out_ptr, out_len) }.to_vec();
        // SAFETY: allocated by `oneios_fairplay_rt_mach_rpc_envelope`.
        unsafe { oneios_nac_arm64_free_buf(out_ptr) };
        Ok(reply)
    }

    /// Dispatch a serialized `"FPXE"` XPC dictionary RPC envelope to the resident
    /// `fairplayd` `com.apple.fairplayd.xpc` listener/peer handler and return an `"FPXE"` reply.
    pub fn xpc_rpc(&self, env: &[u8]) -> crate::Result<Vec<u8>> {
        if env.len() < 8 || &env[..4] != b"FPXE" {
            bail!("FairPlay XPC RPC envelope missing FPXE header");
        }
        let mut out_ptr: *mut u8 = ptr::null_mut();
        let mut out_len: usize = 0;
        let mut err_buf = [0 as c_char; 512];
        // SAFETY: `self.raw` is a live runtime handle; buffers remain valid across the call.
        let rc = unsafe {
            oneios_fairplay_rt_xpc_rpc(
                self.raw,
                env.as_ptr(),
                env.len(),
                &mut out_ptr,
                &mut out_len,
                err_buf.as_mut_ptr(),
                err_buf.len(),
            )
        };
        if rc != 0 || out_ptr.is_null() {
            if !out_ptr.is_null() {
                // SAFETY: allocated by `oneios_fairplay_rt_xpc_rpc`.
                unsafe { oneios_nac_arm64_free_buf(out_ptr) };
            }
            let detail = c_err_string(&err_buf);
            bail!("FairPlay XPC RPC failed: {}", if detail.is_empty() { "unknown error" } else { &detail });
        }
        // SAFETY: `out_ptr` points to `out_len` bytes allocated by C++ malloc and freed immediately below.
        let reply = unsafe { std::slice::from_raw_parts(out_ptr, out_len) }.to_vec();
        // SAFETY: allocated by `oneios_fairplay_rt_xpc_rpc`.
        unsafe { oneios_nac_arm64_free_buf(out_ptr) };
        Ok(reply)
    }

    /// Back the Unicorn `fairplayd` VFS with a persistent host directory and load existing files.
    pub fn set_vfs_dir(&self, dir: &Path) -> crate::Result<()> {
        let dir_c = std::ffi::CString::new(dir.to_string_lossy().as_bytes())
            .context("FairPlay VFS directory contains NUL byte")?;
        let mut err_buf = [0 as c_char; 512];
        // SAFETY: `self.raw` is a live runtime handle; CString and error buffer remain valid.
        let rc =
            unsafe { oneios_fairplay_rt_set_vfs_dir(self.raw, dir_c.as_ptr(), err_buf.as_mut_ptr(), err_buf.len()) };
        if rc != 0 {
            let detail = c_err_string(&err_buf);
            bail!("FairPlay set_vfs_dir failed: {}", if detail.is_empty() { "unknown error" } else { &detail });
        }
        Ok(())
    }

    /// Seed a file into the Unicorn `fairplayd` VFS (and persist it when a VFS directory is set).
    pub fn seed_vfs_file(&self, guest_path: &str, data: &[u8]) -> crate::Result<()> {
        let path_c = std::ffi::CString::new(guest_path).context("FairPlay VFS guest path contains NUL byte")?;
        let mut err_buf = [0 as c_char; 512];
        // SAFETY: `self.raw` is live; pointers stay valid for the call duration.
        let rc = unsafe {
            oneios_fairplay_rt_seed_vfs_file(
                self.raw,
                path_c.as_ptr(),
                if data.is_empty() { ptr::null() } else { data.as_ptr() },
                data.len(),
                err_buf.as_mut_ptr(),
                err_buf.len(),
            )
        };
        if rc != 0 {
            let detail = c_err_string(&err_buf);
            bail!("FairPlay seed_vfs_file failed: {}", if detail.is_empty() { "unknown error" } else { &detail });
        }
        Ok(())
    }

    /// Parse an `IPATFPA1` `.fpauth` buffer and seed its `SC Info` database(s) and 6-byte hardware MAC
    /// into the Unicorn `fairplayd` VFS.
    pub fn seed_from_fpauth_bytes(&self, bytes: &[u8]) -> crate::Result<usize> {
        let bundle = parse_fpauth_scinfo(bytes)?;
        // SAFETY: `self.raw` is a live runtime handle; `bundle.hardware` is 6 bytes.
        let _ = unsafe { oneios_fairplay_rt_set_mac(self.raw, bundle.hardware.as_ptr()) };
        let mut seeded = 0usize;
        if let Some(primary) = bundle.databases.first() {
            self.seed_vfs_file("/var/db/fpsd/SC Info/SC Info.sidb", primary)?;
            self.seed_vfs_file("/Users/Shared/SC Info/SC Info.sidb", primary)?;
            seeded += 2;
        }
        if let Some(secondary) = bundle.databases.get(1) {
            self.seed_vfs_file("/var/db/fpsd/SC Info/SC Info.sids", secondary)?;
            seeded += 1;
        }
        Ok(seeded)
    }

    /// Parse an `IPATFPA1` `.fpauth` file and seed its `SC Info` database(s) and 6-byte hardware MAC
    /// into the Unicorn `fairplayd` VFS.
    pub fn seed_from_fpauth_path(&self, path: &Path) -> crate::Result<usize> {
        let bytes = std::fs::read(path).with_context(|| format!("read {}", path.display()))?;
        self.seed_from_fpauth_bytes(&bytes)
    }

    /// Return the number of files currently present in the Unicorn `fairplayd` VFS.
    pub fn vfs_file_count(&self) -> usize {
        // SAFETY: `self.raw` is a live runtime handle.
        unsafe { oneios_fairplay_rt_vfs_file_count(self.raw) }
    }

    /// Boot the paired macOS 27.0.1 (`26A434`) `adid` daemon inside this runtime.
    pub fn load_adid(&self, adid_bytes: &[u8]) -> crate::Result<()> {
        verify_adid(adid_bytes)?;
        let mut err_buf = [0 as c_char; 512];
        // SAFETY: `self.raw` is live; slice pointer stays valid for the call duration.
        let rc = unsafe {
            oneios_fairplay_rt_load_adid(
                self.raw,
                adid_bytes.as_ptr(),
                adid_bytes.len(),
                err_buf.as_mut_ptr(),
                err_buf.len(),
            )
        };
        if rc != 0 {
            let detail = c_err_string(&err_buf);
            bail!("boot paired adid Unicorn daemon: {}", if detail.is_empty() { "unknown error" } else { &detail });
        }
        Ok(())
    }

    /// Boot the paired macOS 27.0.1 (`26A434`) `lskdd` daemon inside this runtime.
    pub fn load_lskdd(&self, lskdd_bytes: &[u8]) -> crate::Result<()> {
        verify_lskdd(lskdd_bytes)?;
        let mut err_buf = [0 as c_char; 512];
        // SAFETY: `self.raw` is live; slice pointer stays valid for the call duration.
        let rc = unsafe {
            oneios_fairplay_rt_load_lskdd(
                self.raw,
                lskdd_bytes.as_ptr(),
                lskdd_bytes.len(),
                err_buf.as_mut_ptr(),
                err_buf.len(),
            )
        };
        if rc != 0 {
            let detail = c_err_string(&err_buf);
            bail!("boot paired lskdd Unicorn daemon: {}", if detail.is_empty() { "unknown error" } else { &detail });
        }
        Ok(())
    }

    /// Dispatch a serialized `"FPME"` Mach MIG envelope to the paired `lskdd` daemon (`com.apple.lskdd`).
    pub fn lskd_mach_rpc_envelope(&self, env: &[u8], receive_cap: usize) -> crate::Result<Vec<u8>> {
        if env.len() < 12 || &env[..4] != b"FPME" {
            bail!("lskd Mach RPC envelope must start with FPME");
        }
        let mut out_ptr: *mut u8 = std::ptr::null_mut();
        let mut out_len: usize = 0;
        let mut err_buf = [0 as c_char; 512];
        // SAFETY: `self.raw` is valid for `&self`, buffers are valid for the call.
        let rc = unsafe {
            oneios_fairplay_rt_lskd_mach_rpc_envelope(
                self.raw,
                env.as_ptr(),
                env.len(),
                receive_cap,
                &mut out_ptr,
                &mut out_len,
                err_buf.as_mut_ptr(),
                err_buf.len(),
            )
        };
        if rc != 0 || out_ptr.is_null() {
            let detail = c_err_string(&err_buf);
            if !out_ptr.is_null() {
                // SAFETY: allocated by `oneios_fairplay_rt_lskd_mach_rpc_envelope`.
                unsafe { oneios_nac_arm64_free_buf(out_ptr) };
            }
            bail!("lskdd Mach RPC envelope failed: {}", if detail.is_empty() { "unknown error" } else { &detail });
        }
        // SAFETY: allocated by `oneios_fairplay_rt_lskd_mach_rpc_envelope`.
        let out = unsafe { std::slice::from_raw_parts(out_ptr, out_len).to_vec() };
        unsafe { oneios_nac_arm64_free_buf(out_ptr) };
        Ok(out)
    }

    /// Dispatch a serialized `"FPXE"` XPC dictionary envelope to the paired `lskdd` daemon.
    pub fn lskd_xpc_rpc(&self, env: &[u8]) -> crate::Result<Vec<u8>> {
        if env.len() < 8 || &env[..4] != b"FPXE" {
            bail!("LSKD XPC RPC envelope missing FPXE header");
        }
        let mut out_ptr: *mut u8 = ptr::null_mut();
        let mut out_len: usize = 0;
        let mut err_buf = [0 as c_char; 512];
        // SAFETY: `self.raw` is live; buffers stay valid across the FFI call.
        let rc = unsafe {
            oneios_fairplay_rt_lskd_xpc_rpc(
                self.raw,
                env.as_ptr(),
                env.len(),
                &mut out_ptr,
                &mut out_len,
                err_buf.as_mut_ptr(),
                err_buf.len(),
            )
        };
        if rc != 0 || out_ptr.is_null() {
            if !out_ptr.is_null() {
                // SAFETY: allocated by `oneios_fairplay_rt_lskd_xpc_rpc`.
                unsafe { oneios_nac_arm64_free_buf(out_ptr) };
            }
            let detail = c_err_string(&err_buf);
            bail!("LSKD XPC RPC failed: {}", if detail.is_empty() { "unknown error" } else { &detail });
        }
        // SAFETY: `out_ptr` points to `out_len` bytes allocated by C++ malloc.
        let reply = unsafe { std::slice::from_raw_parts(out_ptr, out_len) }.to_vec();
        // SAFETY: allocated by `oneios_fairplay_rt_lskd_xpc_rpc`.
        unsafe { oneios_nac_arm64_free_buf(out_ptr) };
        Ok(reply)
    }

    pub fn has_adid(&self) -> bool {
        // SAFETY: `self.raw` is a live runtime handle.
        unsafe { oneios_fairplay_rt_has_adid(self.raw) != 0 }
    }

    pub fn has_lskdd(&self) -> bool {
        // SAFETY: `self.raw` is a live runtime handle.
        unsafe { oneios_fairplay_rt_has_lskdd(self.raw) != 0 }
    }

    /// Return a concise summary of VFS / IOKit events observed during the last RPC.
    pub fn last_trace(&self) -> String {
        let mut buf = [0 as c_char; 1024];
        // SAFETY: `self.raw` is a live runtime handle; `buf` is valid for writes.
        let n = unsafe { oneios_fairplay_rt_last_trace(self.raw, buf.as_mut_ptr(), buf.len()) };
        if n == 0 {
            return String::new();
        }
        let bytes: Vec<u8> = buf[..n].iter().map(|&c| c as u8).collect();
        String::from_utf8_lossy(&bytes).into_owned()
    }

    /// Forward an IOKit selector call (e.g. selector 26 + indirect buffer) to `FairPlayIOKit`.
    pub fn iokit_call(
        &self,
        selector: u32,
        input: &[u8],
        indirect: &[u8],
        output_cap: usize,
    ) -> crate::Result<IoKitReply> {
        let mut out_ptr: *mut u8 = ptr::null_mut();
        let mut out_len: usize = 0;
        let mut ind_ptr: *mut u8 = ptr::null_mut();
        let mut ind_len: usize = 0;
        let mut code: i32 = -1;
        let mut err_buf = [0 as c_char; 512];
        // SAFETY: `self.raw` is live; slice pointers are valid for the call duration.
        let rc = unsafe {
            oneios_fairplay_rt_iokit_call(
                self.raw,
                selector,
                if input.is_empty() { ptr::null() } else { input.as_ptr() },
                input.len(),
                if indirect.is_empty() { ptr::null() } else { indirect.as_ptr() },
                indirect.len(),
                output_cap,
                &mut out_ptr,
                &mut out_len,
                &mut ind_ptr,
                &mut ind_len,
                &mut code,
                err_buf.as_mut_ptr(),
                err_buf.len(),
            )
        };
        let output = if !out_ptr.is_null() {
            // SAFETY: allocated by `oneios_fairplay_rt_iokit_call`.
            let v = unsafe { std::slice::from_raw_parts(out_ptr, out_len) }.to_vec();
            unsafe { oneios_nac_arm64_free_buf(out_ptr) };
            v
        } else {
            Vec::new()
        };
        let indirect_out = if !ind_ptr.is_null() {
            // SAFETY: allocated by `oneios_fairplay_rt_iokit_call`.
            let v = unsafe { std::slice::from_raw_parts(ind_ptr, ind_len) }.to_vec();
            unsafe { oneios_nac_arm64_free_buf(ind_ptr) };
            v
        } else {
            Vec::new()
        };
        if rc != 0 {
            let detail = c_err_string(&err_buf);
            bail!("FairPlay IOKit call failed: {}", if detail.is_empty() { "unknown error" } else { &detail });
        }
        Ok(IoKitReply { output, indirect: indirect_out, code })
    }
}

/// Pure-logic wrapper around `oneios_fairplay_emulate_ioaes` for offline unit tests.
pub fn emulate_ioaes(src: &[u8], iv: &[u8; 16], op: u32, key_data: &[u8; 40]) -> crate::Result<(Vec<u8>, [u8; 16])> {
    if src.is_empty() {
        bail!("IOAES input is empty");
    }
    let mut dst = vec![0u8; src.len()];
    let mut out_iv = [0u8; 16];
    // SAFETY: all slices have verified lengths matching the C ABI.
    let rc = unsafe {
        oneios_fairplay_emulate_ioaes(
            src.as_ptr(),
            src.len(),
            iv.as_ptr(),
            op,
            key_data.as_ptr(),
            dst.as_mut_ptr(),
            out_iv.as_mut_ptr(),
        )
    };
    if rc != 0 {
        bail!("IOAES emulation rejected parameters");
    }
    Ok((dst, out_iv))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_fpauth_scinfo_accepts_one_and_two_databases_and_rejects_malformed() {
        let mut one = Vec::new();
        one.extend_from_slice(b"IPATFPA1");
        one.extend_from_slice(&[0xaa, 0xbb, 0xcc, 0xdd, 0xee, 0xff]);
        one.push(1);
        one.extend_from_slice(&4u32.to_le_bytes());
        one.extend_from_slice(b"SIDB");
        let parsed = parse_fpauth_scinfo(&one).expect("valid 1-db fpauth");
        assert_eq!(parsed.hardware, [0xaa, 0xbb, 0xcc, 0xdd, 0xee, 0xff]);
        assert_eq!(parsed.databases, vec![b"SIDB".to_vec()]);

        let mut two = Vec::new();
        two.extend_from_slice(b"IPATFPA1");
        two.extend_from_slice(&[1, 2, 3, 4, 5, 6]);
        two.push(2);
        two.extend_from_slice(&4u32.to_le_bytes());
        two.extend_from_slice(b"SIDB");
        two.extend_from_slice(&4u32.to_le_bytes());
        two.extend_from_slice(b"SIDS");
        let parsed2 = parse_fpauth_scinfo(&two).expect("valid 2-db fpauth");
        assert_eq!(parsed2.databases.len(), 2);
        assert_eq!(parsed2.databases[1], b"SIDS");

        // Reject bad magic, bad count, truncated payload, and trailing bytes.
        assert!(parse_fpauth_scinfo(b"BADMAGIC1234567").is_err());
        let mut bad_count = one.clone();
        bad_count[14] = 0;
        assert!(parse_fpauth_scinfo(&bad_count).is_err());
        let mut trailing = one.clone();
        trailing.push(0);
        assert!(parse_fpauth_scinfo(&trailing).is_err());
        assert!(parse_fpauth_scinfo(&one[..one.len() - 1]).is_err());
    }

    #[test]
    fn resolve_vfs_dir_avoids_readonly_native_sapd_mount() {
        let ro = Path::new("/private/var/oneios/native-sapd/sapd-home");
        assert_eq!(
            resolve_vfs_dir(Some(ro)),
            Some(std::path::PathBuf::from("/private/var/mobile/Library/Caches/oneios-fpsd-vfs"))
        );
        let rw = Path::new("/private/var/oneios/sapd-home");
        assert_eq!(resolve_vfs_dir(Some(rw)), Some(std::path::PathBuf::from("/private/var/oneios/sapd-home/fpsd-vfs")));
    }

    #[test]
    fn ioaes_zero_key_cbc_roundtrip_and_nist_vector() {
        // AES-128(key = 0^16, pt = 0^16) = 66e94bd4ef8a2c3b884cfa59ca342b2e (FIPS-197 / NIST SP 800-38A).
        let mut key_data = [0u8; 40];
        key_data[36..40].copy_from_slice(&0x89cu32.to_le_bytes());
        let iv = [0u8; 16];
        let pt = [0u8; 32];

        let (ct, enc_iv) = emulate_ioaes(&pt, &iv, 0, &key_data).expect("encrypt");
        let expected_blk0: [u8; 16] =
            [0x66, 0xe9, 0x4b, 0xd4, 0xef, 0x8a, 0x2c, 0x3b, 0x88, 0x4c, 0xfa, 0x59, 0xca, 0x34, 0x2b, 0x2e];
        assert_eq!(&ct[..16], &expected_blk0);
        assert_eq!(&enc_iv[..], &ct[16..32]);

        let (dec, dec_iv) = emulate_ioaes(&ct, &iv, 1, &key_data).expect("decrypt");
        assert_eq!(dec, pt);
        assert_eq!(&dec_iv[..], &ct[16..32]);

        // Wrong key handle must be rejected.
        key_data[36..40].copy_from_slice(&0x123u32.to_le_bytes());
        assert!(emulate_ioaes(&pt, &iv, 0, &key_data).is_err());
    }

    #[test]
    fn parse_uuid_bytes_accepts_canonical_and_rejects_short() {
        let u = parse_uuid_bytes("A1B2C3D4-E5F6-4789-ABCD-EF0123456789").unwrap();
        assert_eq!(u, [0xa1, 0xb2, 0xc3, 0xd4, 0xe5, 0xf6, 0x47, 0x89, 0xab, 0xcd, 0xef, 0x01, 0x23, 0x45, 0x67, 0x89]);
        assert!(parse_uuid_bytes("not-a-uuid").is_none());
    }

    #[test]
    fn paired_fairplay_runtime_boots_when_assets_staged() {
        let Ok(dir) = std::env::var("ONEIOS_FP_RT_DIR") else {
            return;
        };
        let rt = FairPlayRuntime::open(Some(Path::new(&dir))).expect("boot paired FairPlayIOKit + fairplayd");

        // Verify "FPME" envelope round-trip on both macOS MIG 1204 and iOS 27.3 MIG 1203 (remapped to 1204 -> 1303).
        for (req_id, expected_rep_id) in [(1204u32, 1304u32), (1203u32, 1303u32)] {
            let mut msg = vec![0u8; 24];
            msg[0..4].copy_from_slice(&((18u32) | (19u32 << 8)).to_le_bytes());
            msg[4..8].copy_from_slice(&24u32.to_le_bytes());
            msg[8..12].copy_from_slice(&0x1234u32.to_le_bytes());
            msg[12..16].copy_from_slice(&0x5678u32.to_le_bytes());
            msg[20..24].copy_from_slice(&req_id.to_le_bytes());
            let mut env = Vec::with_capacity(12 + msg.len());
            env.extend_from_slice(b"FPME");
            env.extend_from_slice(&(msg.len() as u32).to_le_bytes());
            env.extend_from_slice(&0u32.to_le_bytes());
            env.extend_from_slice(&msg);
            let rep_env = rt.mach_rpc_envelope(&env, 4096).expect("FPME MIG version query");
            assert_eq!(&rep_env[..4], b"FPME");
            let rep_len = u32::from_le_bytes(rep_env[4..8].try_into().unwrap()) as usize;
            assert_eq!(rep_len, 52);
            let rep = &rep_env[12..12 + rep_len];
            let rep_id = u32::from_le_bytes(rep[20..24].try_into().unwrap());
            let rep_rc = i32::from_le_bytes(rep[32..36].try_into().unwrap());
            assert_eq!(rep_id, expected_rep_id);
            assert_eq!(rep_rc, 0);
        }

        // Verify `com.apple.fairplayd.xpc` listener + peer handler round-trip with a `"data"` FPXE dictionary.
        let mut xpc_req = Vec::new();
        xpc_req.extend_from_slice(b"FPXE");
        xpc_req.extend_from_slice(&1u32.to_le_bytes());
        xpc_req.push(1u8); // DATA
        xpc_req.extend_from_slice(&4u16.to_le_bytes()); // len("data")
        xpc_req.extend_from_slice(&16u32.to_le_bytes()); // 16-byte dummy payload
        xpc_req.extend_from_slice(b"data");
        xpc_req.extend_from_slice(&[0u8; 16]);
        let xpc_rep = rt.xpc_rpc(&xpc_req).expect("FPXE XPC listener round-trip");
        assert!(xpc_rep.len() >= 8 && &xpc_rep[..4] == b"FPXE");
    }
}
