//! Android `arm64-v8a` FairPlay SAP (v1 / mode 200) engine wrapper.
//!
//! Runs Apple Music's `libCoreFP.so` + `libstoreapi.so` inside the Unicorn
//! ARM64 runtime implemented in `tools/sapd/corefp/android_sap_arm64.cpp`
//! (ported from `UniXNU/AppleAuthStore` `sapd/unixnu_sapd.mm`, MIT).
//!
//! Selected explicitly with `SAPD_FLAVOR=android`, or automatically as a
//! fallback when macOS x86-64 CoreFP assets are absent and verified Android
//! libraries are staged in `fp-engines` ([`crate::engines::verify_android_engines`]).

use crate::engines::Flavor;
use anyhow::{bail, Context};
use std::ffi::{c_char, CStr, CString};
use std::os::raw::{c_int, c_void};
use std::path::Path;
use std::ptr;

extern "C" {
    fn oneios_android_sap_create(lib_dir: *const c_char, out: *mut *mut c_void) -> c_int;
    fn oneios_android_sap_destroy(eng: *mut c_void);
    fn oneios_android_sap_init(eng: *mut c_void, hw_info: *const u8, hw_len: usize, out_session: *mut u64) -> c_int;
    fn oneios_android_sap_exchange(
        eng: *mut c_void,
        version: u32,
        hw_info: *const u8,
        hw_len: usize,
        session: u64,
        input: *const u8,
        input_len: usize,
        out_data: *mut *mut u8,
        out_len: *mut usize,
        out_state: *mut i32,
    ) -> c_int;
    fn oneios_android_sap_sign(
        eng: *mut c_void,
        session: u64,
        data: *const u8,
        data_len: usize,
        out_sig: *mut *mut u8,
        out_sig_len: *mut usize,
    ) -> c_int;
    fn oneios_android_sap_teardown(eng: *mut c_void, session: u64) -> c_int;
    fn oneios_android_sap_free_buf(buf: *mut u8);

    #[cfg(test)]
    fn oneios_android_sap_validate_elf64(buf: *const u8, len: usize) -> c_int;
    #[cfg(test)]
    fn oneios_android_sap_translate_oflags(linux_flags: c_int) -> c_int;
    #[cfg(test)]
    fn oneios_android_sap_build_hwinfo(hw_id: *const u8, hw_len: usize, out_block: *mut u8) -> c_int;
}

/// Log sink called by `corefp/android_sap_arm64.cpp`. Routes diagnostics to
/// sapd's standard logger (stderr + `/dev/console` mirror on iOS).
///
/// # Safety
/// `msg` is a valid NUL-terminated C string owned by the C++ engine for the
/// duration of the call.
#[no_mangle]
pub extern "C" fn oneios_android_sap_log(msg: *const c_char) {
    if msg.is_null() {
        return;
    }
    // SAFETY: the C++ engine passes a NUL-terminated buffer that outlives this call.
    let text = unsafe { CStr::from_ptr(msg) };
    crate::service::log(&format!("sapd[android-sap]: {}", text.to_string_lossy()));
}

/// Resolve the configured SAP engine flavor from `SAPD_FLAVOR` (default:
/// [`Flavor::Macos`]).
pub fn resolve_flavor() -> crate::Result<Flavor> {
    let raw = std::env::var("SAPD_FLAVOR").ok();
    parse_flavor_env(raw.as_deref())
}

/// Parse an optional `SAPD_FLAVOR` value into a [`Flavor`].
pub fn parse_flavor_env(raw: Option<&str>) -> crate::Result<Flavor> {
    match raw.map(str::trim).filter(|s| !s.is_empty()) {
        None => Ok(Flavor::Macos),
        Some(s) => Flavor::parse(&s.to_ascii_lowercase()),
    }
}

/// Validate a FairPlay hardware identifier (1..=20 bytes).
pub fn validate_hardware_id(hardware_id: &[u8]) -> crate::Result<()> {
    if hardware_id.is_empty() || hardware_id.len() > 20 {
        bail!("SAP hardware ID must contain between 1 and 20 bytes");
    }
    Ok(())
}

/// Pack a 1..=20 byte hardware identifier into the 24-byte `FairPlayHWInfo`
/// structure (`u32` little-endian length followed by 20 zero-padded bytes).
pub fn build_fairplay_hwinfo(hardware_id: &[u8]) -> crate::Result<[u8; 24]> {
    validate_hardware_id(hardware_id)?;
    let mut block = [0u8; 24];
    block[0..4].copy_from_slice(&(hardware_id.len() as u32).to_le_bytes());
    block[4..4 + hardware_id.len()].copy_from_slice(hardware_id);
    Ok(block)
}

/// Safe wrapper around an active Unicorn ARM64 Android CoreFP engine handle.
///
/// Used single-threaded behind [`crate::service::Service`]'s signer mutex;
/// `Send` allows background warm-up to construct the engine off the request
/// thread.
#[derive(Debug)]
pub struct AndroidSapMachine {
    handle: *mut c_void,
    closed: bool,
}

// SAFETY: The opaque C++ engine is never shared concurrently across threads;
// ownership moves cleanly from the warm-up thread into the mutex-guarded slot.
unsafe impl Send for AndroidSapMachine {}

impl AndroidSapMachine {
    /// Load `libCoreFP.so` + `libstoreapi.so` from `lib_dir` into a fresh
    /// Unicorn ARM64 guest and run `N8jdR29h(lib_dir)`.
    pub fn open(lib_dir: &Path) -> crate::Result<AndroidSapMachine> {
        let dir_str = lib_dir
            .to_str()
            .ok_or_else(|| anyhow::anyhow!("Android SAP lib_dir is not valid UTF-8: {}", lib_dir.display()))?;
        let c_dir = CString::new(dir_str).with_context(|| format!("invalid Android SAP lib_dir {dir_str:?}"))?;

        let mut handle: *mut c_void = ptr::null_mut();
        // SAFETY: `c_dir` is a valid NUL-terminated C string; `handle` is written on success.
        let rc = unsafe { oneios_android_sap_create(c_dir.as_ptr(), &mut handle) };
        if rc != 0 || handle.is_null() {
            bail!("Android SAP engine create failed for {} (rc={rc})", lib_dir.display());
        }
        Ok(AndroidSapMachine { handle, closed: false })
    }

    /// Call `cp2g1b9ro(&session, &hw_info)` and return the opaque session handle.
    pub fn initialize(&mut self, hardware_id: &[u8]) -> crate::Result<u64> {
        if self.closed || self.handle.is_null() {
            bail!("Android SAP engine is closed");
        }
        validate_hardware_id(hardware_id)?;

        let mut session: u64 = 0;
        // SAFETY: `self.handle` is live and `hardware_id` lives for the call.
        let rc = unsafe { oneios_android_sap_init(self.handle, hardware_id.as_ptr(), hardware_id.len(), &mut session) };
        if rc != 0 {
            bail!("Android SAP initialization returned {rc}");
        }
        if session == 0 {
            bail!("Android SAP initialization returned a null context");
        }
        Ok(session)
    }

    /// Call `Mib5yocT(version, &hw_info, session, input, ...)` and return
    /// `(output_bytes, state)`.
    pub fn exchange(
        &mut self,
        version: u32,
        hardware_id: &[u8],
        context: u64,
        input: &[u8],
    ) -> crate::Result<(Vec<u8>, i32)> {
        if self.closed || self.handle.is_null() {
            bail!("Android SAP engine is closed");
        }
        if context == 0 {
            bail!("Android SAP exchange: null session context");
        }
        validate_hardware_id(hardware_id)?;

        let mut out_ptr: *mut u8 = ptr::null_mut();
        let mut out_len: usize = 0;
        let mut state: i32 = 0;
        let in_ptr = if input.is_empty() { ptr::null() } else { input.as_ptr() };

        // SAFETY: all pointers live for the duration of the FFI call.
        let rc = unsafe {
            oneios_android_sap_exchange(
                self.handle,
                version,
                hardware_id.as_ptr(),
                hardware_id.len(),
                context,
                in_ptr,
                input.len(),
                &mut out_ptr,
                &mut out_len,
                &mut state,
            )
        };

        let output = if !out_ptr.is_null() && out_len > 0 {
            // SAFETY: `out_ptr` points to `out_len` bytes allocated by the C++ layer.
            unsafe { std::slice::from_raw_parts(out_ptr, out_len).to_vec() }
        } else {
            Vec::new()
        };
        if !out_ptr.is_null() {
            // SAFETY: `out_ptr` was allocated by `oneios_android_sap_exchange`.
            unsafe { oneios_android_sap_free_buf(out_ptr) };
        }

        if rc != 0 {
            bail!("Android SAP exchange returned {rc}");
        }
        Ok((output, state))
    }

    /// Call `Fc3vhtJDvr(session, input, ...)` and return the signature bytes.
    pub fn sign(&mut self, context: u64, input: &[u8]) -> crate::Result<Vec<u8>> {
        if self.closed || self.handle.is_null() {
            bail!("Android SAP engine is closed");
        }
        if context == 0 {
            bail!("Android SAP sign: null session context");
        }

        let mut sig_ptr: *mut u8 = ptr::null_mut();
        let mut sig_len: usize = 0;
        let in_ptr = if input.is_empty() { ptr::null() } else { input.as_ptr() };

        // SAFETY: all pointers live for the duration of the FFI call.
        let rc =
            unsafe { oneios_android_sap_sign(self.handle, context, in_ptr, input.len(), &mut sig_ptr, &mut sig_len) };

        let sig = if !sig_ptr.is_null() && sig_len > 0 {
            // SAFETY: `sig_ptr` points to `sig_len` bytes allocated by the C++ layer.
            unsafe { std::slice::from_raw_parts(sig_ptr, sig_len).to_vec() }
        } else {
            Vec::new()
        };
        if !sig_ptr.is_null() {
            // SAFETY: `sig_ptr` was allocated by `oneios_android_sap_sign`.
            unsafe { oneios_android_sap_free_buf(sig_ptr) };
        }

        if rc != 0 {
            bail!("Android SAP signing returned {rc}");
        }
        if sig.is_empty() {
            bail!("Android SAP signing returned an empty signature");
        }
        Ok(sig)
    }

    /// Call `IPaI1oem5iL(session)` to tear down the session.
    pub fn teardown(&mut self, context: u64) -> crate::Result<()> {
        if self.closed || self.handle.is_null() || context == 0 {
            return Ok(());
        }
        // SAFETY: `self.handle` is live and `context` was created by this engine.
        let rc = unsafe { oneios_android_sap_teardown(self.handle, context) };
        if rc != 0 {
            bail!("Android SAP teardown returned {rc}");
        }
        Ok(())
    }
}

impl Drop for AndroidSapMachine {
    fn drop(&mut self) {
        self.closed = true;
        if !self.handle.is_null() {
            // SAFETY: `self.handle` was created by `oneios_android_sap_create` and is destroyed once.
            unsafe { oneios_android_sap_destroy(self.handle) };
            self.handle = ptr::null_mut();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fairplay_hwinfo_layout_matches_c_helper() {
        let rust_block = build_fairplay_hwinfo(crate::SAP_HARDWARE_ID).unwrap();
        assert_eq!(u32::from_le_bytes(rust_block[0..4].try_into().unwrap()) as usize, crate::SAP_HARDWARE_ID.len());
        assert_eq!(&rust_block[4..4 + crate::SAP_HARDWARE_ID.len()], crate::SAP_HARDWARE_ID);
        assert!(rust_block[4 + crate::SAP_HARDWARE_ID.len()..].iter().all(|&b| b == 0));

        let mut c_block = [0xAAu8; 24];
        let rc = unsafe {
            oneios_android_sap_build_hwinfo(
                crate::SAP_HARDWARE_ID.as_ptr(),
                crate::SAP_HARDWARE_ID.len(),
                c_block.as_mut_ptr(),
            )
        };
        assert_eq!(rc, 0);
        assert_eq!(c_block, rust_block);
    }

    #[test]
    fn fairplay_hwinfo_rejects_empty_and_overlong() {
        assert!(build_fairplay_hwinfo(&[]).is_err());
        assert!(build_fairplay_hwinfo(&[0u8; 21]).is_err());
        assert!(build_fairplay_hwinfo(&[0x11u8; 20]).is_ok());

        let mut c_block = [0u8; 24];
        assert!(unsafe { oneios_android_sap_build_hwinfo(ptr::null(), 6, c_block.as_mut_ptr()) } < 0);
        assert!(unsafe { oneios_android_sap_build_hwinfo(c_block.as_ptr(), 0, c_block.as_mut_ptr()) } < 0);
        assert!(unsafe { oneios_android_sap_build_hwinfo(c_block.as_ptr(), 21, c_block.as_mut_ptr()) } < 0);
    }

    #[test]
    fn elf64_validation_via_c_helper() {
        assert!(unsafe { oneios_android_sap_validate_elf64(ptr::null(), 64) } < 0);
        let bad = b"not-an-elf";
        assert!(unsafe { oneios_android_sap_validate_elf64(bad.as_ptr(), bad.len()) } < 0);

        // Minimal valid ELF64 AArch64 with one PT_LOAD segment (no sections).
        let mut elf = vec![0u8; 64 + 56 + 16];
        elf[..4].copy_from_slice(b"\x7fELF");
        elf[4] = 2; // ELFCLASS64
        elf[5] = 1; // ELFDATA2LSB
        elf[18..20].copy_from_slice(&183u16.to_le_bytes()); // EM_AARCH64
        elf[32..40].copy_from_slice(&64u64.to_le_bytes()); // e_phoff
        elf[54..56].copy_from_slice(&56u16.to_le_bytes()); // e_phentsize
        elf[56..58].copy_from_slice(&1u16.to_le_bytes()); // e_phnum

        // PT_LOAD
        elf[64..68].copy_from_slice(&1u32.to_le_bytes()); // p_type
        elf[72..80].copy_from_slice(&120u64.to_le_bytes()); // p_offset
        elf[96..104].copy_from_slice(&16u64.to_le_bytes()); // p_filesz
        elf[104..112].copy_from_slice(&0x1000u64.to_le_bytes()); // p_memsz
        assert_eq!(unsafe { oneios_android_sap_validate_elf64(elf.as_ptr(), elf.len()) }, 0);

        // Wrong architecture (x86-64 = 62) rejected.
        elf[18..20].copy_from_slice(&62u16.to_le_bytes());
        assert!(unsafe { oneios_android_sap_validate_elf64(elf.as_ptr(), elf.len()) } < 0);
    }

    #[test]
    fn oflags_translation_via_c_helper() {
        assert_eq!(unsafe { oneios_android_sap_translate_oflags(0) }, libc::O_RDONLY);
        assert_eq!(unsafe { oneios_android_sap_translate_oflags(1) }, libc::O_WRONLY);
        assert_eq!(unsafe { oneios_android_sap_translate_oflags(2) }, libc::O_RDWR);
        let flags = unsafe { oneios_android_sap_translate_oflags(2 | 0x0040 | 0x0200 | 0x0400 | 0x80000) };
        assert_eq!(flags & libc::O_ACCMODE, libc::O_RDWR);
        assert_ne!(flags & libc::O_CREAT, 0);
        assert_ne!(flags & libc::O_TRUNC, 0);
        assert_ne!(flags & libc::O_APPEND, 0);
        assert_ne!(flags & libc::O_CLOEXEC, 0);
    }

    #[test]
    fn parse_flavor_env_handles_defaults_and_errors() {
        assert_eq!(parse_flavor_env(None).unwrap(), Flavor::Macos);
        assert_eq!(parse_flavor_env(Some("")).unwrap(), Flavor::Macos);
        assert_eq!(parse_flavor_env(Some("  ")).unwrap(), Flavor::Macos);
        assert_eq!(parse_flavor_env(Some("macos")).unwrap(), Flavor::Macos);
        assert_eq!(parse_flavor_env(Some("ANDROID")).unwrap(), Flavor::Android);
        assert_eq!(parse_flavor_env(Some(" android ")).unwrap(), Flavor::Android);
        assert!(parse_flavor_env(Some("invalid")).is_err());
    }

    #[test]
    fn open_missing_dir_fails_cleanly() {
        let err = AndroidSapMachine::open(Path::new("/nonexistent-oneios-android-sap")).unwrap_err();
        assert!(err.to_string().contains("Android SAP engine create failed"), "{err}");
    }
}
