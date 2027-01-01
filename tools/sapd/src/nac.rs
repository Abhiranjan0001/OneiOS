//! The Absinthe / NAC signer: the second engine behind sapd's loopback service.
//!
//! Where [`crate::signer`] runs Apple's x86-64 CoreFP to produce the App Store
//! Mescal `X-Apple-ActionSignature`, this module produces the iCloud *Absinthe*
//! (NAC) session request and signatures that AuthKit's Anisette v3 / GrandSlam
//! validation-data flow needs.
//!
//! Two NAC backends are supported (selected automatically in [`NacSigner::new`]):
//! - **arm64 `AppleAccount_26A434`** (preferred when staged/cached): runs macOS
//!   27.0.1 (`26A434`) `AppleAccount.framework` inside Unicorn ARM64 via
//!   `tools/sapd/corefp/nac_arm64.cpp` (GPL-3.0-or-later, ported from
//!   `tiann/iauth@88c16e9` and `WindySha/iOSStore@9883225`).
//! - **x86-64 `AOSKit`** (fallback): runs OS X 10.9 `AOSKit` inside Unicorn
//!   x86-64 via `tools/sapd/corefp/absinthe_nac.c` (MPL-2.0) and
//!   `corefp/nac_uc_api.c`.
//!
//! This Rust module is the safe wrapper plus the live handshake against
//! `setup.icloud.com/setup/qualify/{cert,session}`.
//!
//! The engine is a *signer*: it makes the validation data a recognized Mac
//! would make. It is not a DRM bypass — content decryption stays in fpdec/the
//! kernel pager (docs/sapd.md). No Apple code is committed: the engine binaries
//! are fetched at build/kit time into git-ignored `fp-engines` or state
//! directories and verified by SHA-256 here before they are ever mapped.

use crate::engines;
use anyhow::{bail, Context};
use sha2::{Digest, Sha256};
use std::ffi::c_char;
use std::os::raw::{c_int, c_void};
use std::path::Path;
use std::ptr;
use std::time::{Duration, Instant};

/// Expected SHA-256 of the AOSKit x86-64 Mach-O slice (OSXUpd10.9
/// `AOSKit.framework/Versions/A/AOSKit`, x86-64 slice). Pins Apple's exact file.
pub const AOSKIT_SHA256: &str = "86c2474b9fedd54e5624afb5907d5cae3b2b51c2cd012eeed1503eac30788a94";

/// Apple's live iCloud NAC endpoints (`setup.icloud.com`).
pub const NAC_CERT_URL: &str = "https://setup.icloud.com/setup/qualify/cert?ver=P3.13.0";
pub const NAC_SESSION_URL: &str = "https://setup.icloud.com/setup/qualify/session";

/// The `X-MMe-Client-Info` the x86-64 engine's handshake sends. Matches that engine's
/// default (MacBookPro13,3 / Mac OS X 26.6 / 25F84) identity.
pub const NAC_CLIENT_INFO: &str = "<MacBookPro13,3> <Mac OS X;26.6;25F84> <com.apple.AOSKit/282>";

/// A NAC session is re-established after nine minutes (the reference TTL).
const SESSION_TTL: Duration = Duration::from_secs(540);

/// Maximum AOSKit slice size we will read/inflate (the real slice is ~3 MiB).
const MAX_AOSKIT_BYTES: usize = 16 * 1024 * 1024;

/// The per-device NAC identity fields passed to the C shim
/// (`oneios_nac_identity_fields_t` in `corefp/nac_uc_api.c`). A `has_*` of 0
/// leaves the engine's default (MacBookPro13,3) value for that field.
#[repr(C)]
#[derive(Clone)]
pub struct NacIdentityFields {
    serial_number: [c_char; 32],
    mlb: [c_char; 32],
    platform_uuid: [c_char; 64],
    mac_address: [u8; 6],
    has_serial: u8,
    has_mlb: u8,
    has_uuid: u8,
    has_mac: u8,
}

/// Synthetic Apple Silicon identity passed to `corefp/nac_arm64.cpp`
/// (`oneios_nac_arm64_identity_t` in `corefp/nac_arm64.h`).
#[repr(C)]
#[derive(Clone)]
pub struct NacArm64Identity {
    os_version: [c_char; 32],
    os_revision: u32,
    hw_model: [c_char; 32],
    platform_uuid: [c_char; 64],
    boot_uuid: [c_char; 64],
    serial_number: [c_char; 32],
    mlb: [c_char; 32],
    board_id: [u8; 4],
    wifi_mac: [u8; 6],
    ecid_le: [u8; 8],
    unique_device_id: [c_char; 40],
}

extern "C" {
    /// ARM64 AppleAccount 26A434 engine (`corefp/nac_arm64.cpp`).
    fn oneios_nac_arm64_create(
        image: *const u8,
        image_len: usize,
        identity: *const NacArm64Identity,
        out: *mut *mut c_void,
    ) -> c_int;
    fn oneios_nac_arm64_destroy(eng: *mut c_void);
    fn oneios_nac_arm64_init(
        eng: *mut c_void,
        cert: *const u8,
        cert_len: usize,
        out_ctx: *mut u64,
        out_req: *mut *mut u8,
        out_req_len: *mut usize,
    ) -> c_int;
    fn oneios_nac_arm64_key_establishment(
        eng: *mut c_void,
        ctx: u64,
        session_info: *const u8,
        session_info_len: usize,
    ) -> c_int;
    fn oneios_nac_arm64_sign(
        eng: *mut c_void,
        ctx: u64,
        data: *const u8,
        data_len: usize,
        out_sig: *mut *mut u8,
        out_sig_len: *mut usize,
    ) -> c_int;
    fn oneios_nac_arm64_dispose(eng: *mut c_void, ctx: u64) -> c_int;
    fn oneios_nac_arm64_free_buf(buf: *mut u8);

    /// OneiOS shim (`corefp/nac_uc_api.c`): build the x86-64 engine with sapd's
    /// Unicorn vtable, platform callbacks and either a per-device identity
    /// (`fields`) or the engine default (`fields` null).
    fn oneios_nac_engine_create_id(
        aoskit: *const u8,
        aoskit_len: usize,
        fields: *const NacIdentityFields,
        out: *mut *mut c_void,
    ) -> c_int;
    /// Vendored x86-64 engine (`corefp/absinthe_nac.c`).
    fn fuxi_nac_engine_destroy(eng: *mut c_void);
    fn fuxi_nac_init(
        eng: *mut c_void,
        cert: *const u8,
        cert_len: usize,
        out_ctx: *mut u64,
        out_req: *mut *mut u8,
        out_req_len: *mut usize,
    ) -> c_int;
    fn fuxi_nac_key_establishment(
        eng: *mut c_void,
        ctx: u64,
        session_info: *const u8,
        session_info_len: usize,
    ) -> c_int;
    fn fuxi_nac_sign(
        eng: *mut c_void,
        ctx: u64,
        data: *const u8,
        data_len: usize,
        out_sig: *mut *mut u8,
        out_sig_len: *mut usize,
    ) -> c_int;
    fn fuxi_nac_dispose(eng: *mut c_void, ctx: u64) -> c_int;
    fn fuxi_nac_free_buf(buf: *mut u8);
}

/// The one log sink the vendored engine calls (`corefp/nac_uc_api.c`
/// `shim_log`). Routed through sapd's logger so it reaches stderr and the
/// kernel console mirror like every other sapd line.
///
/// # Safety
/// `msg` is a C string pointer owned by the engine for the duration of the call.
#[no_mangle]
pub extern "C" fn oneios_nac_log(msg: *const c_char) {
    if msg.is_null() {
        return;
    }
    // SAFETY: the engine passes a valid NUL-terminated C string that outlives this call.
    let text = unsafe { std::ffi::CStr::from_ptr(msg) };
    crate::service::log(&format!("sapd[nac]: {}", text.to_string_lossy()));
}

/// The on-device Anisette provider's state directory (oneios-anisetted). The NAC
/// identity is bound to the identity provisioned there so the `X-Mme-Device-Id`,
/// serial, MLB and Wi-Fi MAC the NAC presents match the rest of the stack.
pub const ADI_STATE_DIR: &str = "/private/var/oneios/adi";

/// Apple-silicon serial alphabet (uppercase alphanumerics without I/O/L/U).
const SERIAL_ALPHA: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

/// A per-device NAC identity derived from oneios-anisetted's provisioned state.
/// Matches `SyntheticIdentity` in `tiann/iauth@88c16e9` (`src/idroid_nacd.mm`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NacIdentity {
    /// `IOPlatformUUID` == `X-Mme-Device-Id` (the provisioned `device_id`).
    pub platform_uuid: String,
    /// Deterministic UUIDv4 for `IODeviceTree:/chosen boot-uuid`.
    pub boot_uuid: String,
    /// A 10-character Apple-silicon serial.
    pub serial_number: String,
    /// A 17-character MLB serial.
    pub mlb: String,
    /// A locally-administered Wi-Fi MAC.
    pub mac_address: [u8; 6],
    /// Consistent 56-bit ECID in little-endian (`IODeviceTree:/chosen unique-chip-id`).
    pub ecid_le: [u8; 8],
    /// `MGCopyAnswer("UniqueDeviceID")` (`"00008112-<16-hex-ECID>"`).
    pub unique_device_id: String,
}

fn format_uuid_v4(bytes: &[u8]) -> String {
    let mut u = [0u8; 16];
    u.copy_from_slice(&bytes[..16]);
    u[6] = (u[6] & 0x0f) | 0x40;
    u[8] = (u[8] & 0x3f) | 0x80;
    format!(
        "{:02X}{:02X}{:02X}{:02X}-{:02X}{:02X}-{:02X}{:02X}-{:02X}{:02X}-{:02X}{:02X}{:02X}{:02X}{:02X}{:02X}",
        u[0], u[1], u[2], u[3], u[4], u[5], u[6], u[7], u[8], u[9], u[10], u[11], u[12], u[13], u[14], u[15]
    )
}

fn copy_c_array<const N: usize>(s: &str) -> ([c_char; N], u8) {
    let mut buf = [0 as c_char; N];
    let bytes = s.as_bytes();
    let n = bytes.len().min(N - 1);
    for (i, &b) in bytes.iter().take(n).enumerate() {
        buf[i] = b as c_char;
    }
    (buf, u8::from(n > 0))
}

impl NacIdentity {
    /// Derive the identity from the provisioned device id (36-char UUID ==
    /// `X-Mme-Device-Id`) and hardware hex. Deterministic per device so the NAC
    /// presents a stable Mac identity bound to oneios-anisetted's provisioning.
    /// Matches the AppleAuthStore/iauth `SyntheticIdentity` derivation.
    pub fn derive(device_id: &str, hw_hex: &str) -> NacIdentity {
        let mut seed = String::with_capacity(hw_hex.len() + device_id.len() + 16);
        seed.push_str(hw_hex);
        seed.push(':');
        seed.push_str(device_id);
        seed.push_str(":nac-arm64-v1");
        let d1 = Sha256::digest(seed.as_bytes());
        let d2 = Sha256::digest(format!("{seed}:2").as_bytes());

        let boot_uuid = format_uuid_v4(&d1[..16]);

        let mut serial = String::with_capacity(10);
        for i in 0..10 {
            serial.push(SERIAL_ALPHA[(d1[16 + i] & 31) as usize] as char);
        }
        let mut mlb = String::with_capacity(17);
        mlb.push_str("C02");
        for i in 0..14 {
            mlb.push(SERIAL_ALPHA[(d2[i] & 31) as usize] as char);
        }
        let mac = [0x02, d2[14], d2[15], d2[16], d2[17], d2[18]];

        let mut ecid: u64 = 0;
        for &b in &d2[19..26] {
            ecid = (ecid << 8) | (b as u64);
        }
        if ecid == 0 {
            ecid = 0x0011_2233_4455_6677u64;
        }
        let ecid_le = ecid.to_le_bytes();
        let unique_device_id = format!("00008112-{ecid:016X}");

        NacIdentity {
            platform_uuid: device_id.to_string(),
            boot_uuid,
            serial_number: serial,
            mlb,
            mac_address: mac,
            ecid_le,
            unique_device_id,
        }
    }

    fn to_fields(&self) -> NacIdentityFields {
        let (serial_number, has_serial) = copy_c_array::<32>(&self.serial_number);
        let (mlb, has_mlb) = copy_c_array::<32>(&self.mlb);
        let (platform_uuid, has_uuid) = copy_c_array::<64>(&self.platform_uuid);
        NacIdentityFields {
            serial_number,
            mlb,
            platform_uuid,
            mac_address: self.mac_address,
            has_serial,
            has_mlb,
            has_uuid,
            has_mac: 1,
        }
    }

    fn to_arm64_identity(&self) -> NacArm64Identity {
        let (os_version, _) = copy_c_array::<32>(crate::ipsw::APPLE_ACCOUNT_BUILD);
        let (hw_model, _) = copy_c_array::<32>("Mac14,2");
        let (platform_uuid, _) = copy_c_array::<64>(&self.platform_uuid);
        let (boot_uuid, _) = copy_c_array::<64>(&self.boot_uuid);
        let (serial_number, _) = copy_c_array::<32>(&self.serial_number);
        let (mlb, _) = copy_c_array::<32>(&self.mlb);
        let (unique_device_id, _) = copy_c_array::<40>(&self.unique_device_id);
        NacArm64Identity {
            os_version,
            os_revision: 199_506,
            hw_model,
            platform_uuid,
            boot_uuid,
            serial_number,
            mlb,
            board_id: [0x04, 0x00, 0x00, 0x00],
            wifi_mac: self.mac_address,
            ecid_le: self.ecid_le,
            unique_device_id,
        }
    }
}

/// Load the per-device NAC identity from oneios-anisetted's `state.json` in
/// `state_dir` (default [`ADI_STATE_DIR`], or `$ONEIOS_ADI_DIR`). Returns `None`
/// when the provider has not provisioned yet, so the engine keeps its default
/// identity rather than failing.
pub fn load_identity(state_dir: Option<&Path>) -> Option<NacIdentity> {
    identity_from_state(&read_provider_state(state_dir)?)
}

fn read_provider_state(state_dir: Option<&Path>) -> Option<Vec<u8>> {
    let dir = state_dir
        .map(Path::to_path_buf)
        .or_else(|| std::env::var_os("ONEIOS_ADI_DIR").map(std::path::PathBuf::from))
        .unwrap_or_else(|| std::path::PathBuf::from(ADI_STATE_DIR));
    std::fs::read(dir.join("state.json")).ok()
}

fn identity_from_state(state: &[u8]) -> Option<NacIdentity> {
    let device_id = json_string_field(state, "device_id").ok()?;
    let hw_hex = json_string_field(state, "hw_hex").ok()?;
    if device_id.len() != 36 || hw_hex.is_empty() {
        return None;
    }
    Some(NacIdentity::derive(&device_id, &hw_hex))
}

/// Parse the 12-hex-digit `store_guid` from `oneios-anisetted`'s `state.json` into 6 MAC bytes.
pub fn load_store_guid_mac(state_dir: Option<&Path>) -> Option<[u8; 6]> {
    let state = read_provider_state(state_dir)?;
    let guid = json_string_field(&state, "store_guid").ok()?;
    if guid.len() != 12 || !guid.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut out = [0u8; 6];
    let raw = guid.as_bytes();
    for i in 0..6 {
        let hi = (raw[i * 2] as char).to_digit(16)?;
        let lo = (raw[i * 2 + 1] as char).to_digit(16)?;
        out[i] = ((hi << 4) | lo) as u8;
    }
    Some(out)
}

/// What the sign-in shims must say about the provisioned machine so that a request agrees with its NAC signature:
/// the serial the engine signs with, and the store GUID (a Mac's: 12 hex digits) when the provider has one. `None`
/// before provisioning.
pub fn machine_json(state_dir: Option<&Path>) -> Option<String> {
    let state = read_provider_state(state_dir)?;
    let serial = identity_from_state(&state)?.serial_number;
    let guid = json_string_field(&state, "store_guid")
        .ok()
        .filter(|g| g.len() == 12 && g.bytes().all(|b| b.is_ascii_hexdigit()))
        .map(|g| format!(",\"store_guid\":\"{}\"", g.to_ascii_uppercase()))
        .unwrap_or_default();
    Some(format!("{{\"serial\":\"{serial}\"{guid}}}\n"))
}

/// A live NAC engine (opaque C/C++ handle): either the ARM64 `AppleAccount_26A434`
/// backend (`corefp/nac_arm64.cpp`) or the legacy x86-64 `AOSKit` backend
/// (`corefp/absinthe_nac.c`). Used from one thread at a time behind the service
/// lock; `Send` lets the warm-up build it on a background thread.
pub enum NacEngine {
    Arm64(*mut c_void),
    X86_64(*mut c_void),
}

unsafe impl Send for NacEngine {}

impl NacEngine {
    /// Load, verify and map the AOSKit x86-64 slice into a fresh Unicorn engine
    /// with the engine's default identity.
    pub fn new(aoskit: &[u8]) -> crate::Result<NacEngine> {
        NacEngine::new_with_identity(aoskit, None)
    }

    /// Load, verify and map the AOSKit x86-64 slice, binding `identity`
    /// (per-device) when present, else the engine's default (MacBookPro13,3)
    /// identity.
    pub fn new_with_identity(aoskit: &[u8], identity: Option<&NacIdentity>) -> crate::Result<NacEngine> {
        verify_aoskit(aoskit)?;
        let fields = identity.map(NacIdentity::to_fields);
        let fields_ptr = fields.as_ref().map(|f| f as *const NacIdentityFields).unwrap_or(ptr::null());
        let mut handle: *mut c_void = ptr::null_mut();
        // SAFETY: aoskit and fields live for the call; handle is written on success only.
        let rc = unsafe { oneios_nac_engine_create_id(aoskit.as_ptr(), aoskit.len(), fields_ptr, &mut handle) };
        if rc != 0 || handle.is_null() {
            bail!("NAC engine create failed (rc={rc})");
        }
        Ok(NacEngine::X86_64(handle))
    }

    /// Load, verify and map the macOS 27.0.1 (`26A434`) arm64e `AppleAccount`
    /// binary into a fresh Unicorn ARM64 engine, binding `identity` when
    /// present, else the engine's default (Mac14,2) synthetic identity.
    pub fn new_arm64(image: &[u8], identity: Option<&NacIdentity>) -> crate::Result<NacEngine> {
        crate::ipsw::verify_appleaccount(image)?;
        let arm_id = identity.map(NacIdentity::to_arm64_identity);
        let id_ptr = arm_id.as_ref().map(|id| id as *const NacArm64Identity).unwrap_or(ptr::null());
        let mut handle: *mut c_void = ptr::null_mut();
        // SAFETY: image and arm_id live for the call; handle is written on success only.
        let rc = unsafe { oneios_nac_arm64_create(image.as_ptr(), image.len(), id_ptr, &mut handle) };
        if rc != 0 || handle.is_null() {
            bail!("ARM64 NAC engine create failed (rc={rc})");
        }
        Ok(NacEngine::Arm64(handle))
    }

    /// True if this engine is backed by the arm64 `AppleAccount_26A434` runtime.
    pub fn is_arm64(&self) -> bool {
        matches!(self, NacEngine::Arm64(_))
    }

    /// What the handshake says about the machine. The arm64 engine's session request already carries its own
    /// (Mac14,2) hardware, so naming the x86-64 engine's machine beside it would describe two different Macs.
    fn handshake_headers(&self) -> &'static [(&'static str, &'static str)] {
        if self.is_arm64() {
            &[]
        } else {
            &[("X-MMe-Client-Info", NAC_CLIENT_INFO)]
        }
    }

    /// `NACInit(cert)` -> `(ctx, sessionInfoRequest)`.
    pub fn init(&mut self, cert: &[u8]) -> crate::Result<(u64, Vec<u8>)> {
        if cert.is_empty() {
            bail!("NAC init: empty certificate");
        }
        let mut ctx: u64 = 0;
        let mut req: *mut u8 = ptr::null_mut();
        let mut req_len: usize = 0;
        // SAFETY: all buffers live for the call; the engine writes req/req_len on success.
        let rc = match *self {
            NacEngine::Arm64(h) => unsafe {
                oneios_nac_arm64_init(h, cert.as_ptr(), cert.len(), &mut ctx, &mut req, &mut req_len)
            },
            NacEngine::X86_64(h) => unsafe {
                fuxi_nac_init(h, cert.as_ptr(), cert.len(), &mut ctx, &mut req, &mut req_len)
            },
        };
        if rc != 0 || ctx == 0 || req.is_null() || req_len == 0 {
            if !req.is_null() {
                self.free_buf(req);
            }
            bail!("NACInit failed (rc={rc}, req_len={req_len})");
        }
        // SAFETY: req points to req_len bytes the engine allocated; copy then free.
        let out = unsafe { std::slice::from_raw_parts(req, req_len).to_vec() };
        self.free_buf(req);
        Ok((ctx, out))
    }

    /// `NACKeyEstablishment(ctx, sessionInfo)`.
    pub fn key_establishment(&mut self, ctx: u64, session_info: &[u8]) -> crate::Result<()> {
        if ctx == 0 || session_info.is_empty() {
            bail!("NAC key establishment: bad arguments");
        }
        // SAFETY: session_info lives for the call.
        let rc = match *self {
            NacEngine::Arm64(h) => unsafe {
                oneios_nac_arm64_key_establishment(h, ctx, session_info.as_ptr(), session_info.len())
            },
            NacEngine::X86_64(h) => unsafe {
                fuxi_nac_key_establishment(h, ctx, session_info.as_ptr(), session_info.len())
            },
        };
        if rc != 0 {
            bail!("NACKeyEstablishment failed (rc={rc})");
        }
        Ok(())
    }

    /// `NACSign(ctx, data)` -> signature.
    pub fn sign(&mut self, ctx: u64, data: &[u8]) -> crate::Result<Vec<u8>> {
        if ctx == 0 {
            bail!("NAC sign: no session");
        }
        let mut sig: *mut u8 = ptr::null_mut();
        let mut sig_len: usize = 0;
        // SAFETY: data lives for the call; the engine writes sig/sig_len on success.
        let rc = match *self {
            NacEngine::Arm64(h) => unsafe {
                oneios_nac_arm64_sign(h, ctx, data.as_ptr(), data.len(), &mut sig, &mut sig_len)
            },
            NacEngine::X86_64(h) => unsafe { fuxi_nac_sign(h, ctx, data.as_ptr(), data.len(), &mut sig, &mut sig_len) },
        };
        if rc != 0 || sig.is_null() || sig_len == 0 {
            if !sig.is_null() {
                self.free_buf(sig);
            }
            bail!("NACSign failed (rc={rc}, sig_len={sig_len})");
        }
        // SAFETY: sig points to sig_len bytes the engine allocated; copy then free.
        let out = unsafe { std::slice::from_raw_parts(sig, sig_len).to_vec() };
        self.free_buf(sig);
        Ok(out)
    }

    /// `NACDispose(ctx)`.
    pub fn dispose(&mut self, ctx: u64) {
        if ctx != 0 {
            // SAFETY: handle is valid; ctx is a session the engine owns.
            match *self {
                NacEngine::Arm64(h) => unsafe {
                    oneios_nac_arm64_dispose(h, ctx);
                },
                NacEngine::X86_64(h) => unsafe {
                    fuxi_nac_dispose(h, ctx);
                },
            }
        }
    }

    fn free_buf(&self, buf: *mut u8) {
        // SAFETY: buf was allocated by the matching engine backend.
        match *self {
            NacEngine::Arm64(_) => unsafe { oneios_nac_arm64_free_buf(buf) },
            NacEngine::X86_64(_) => unsafe { fuxi_nac_free_buf(buf) },
        }
    }
}

impl Drop for NacEngine {
    fn drop(&mut self) {
        match *self {
            NacEngine::Arm64(ref mut h) => {
                if !h.is_null() {
                    // SAFETY: handle was produced by oneios_nac_arm64_create and is dropped once.
                    unsafe { oneios_nac_arm64_destroy(*h) };
                    *h = ptr::null_mut();
                }
            }
            NacEngine::X86_64(ref mut h) => {
                if !h.is_null() {
                    // SAFETY: handle was produced by oneios_nac_engine_create_id and is dropped once.
                    unsafe { fuxi_nac_engine_destroy(*h) };
                    *h = ptr::null_mut();
                }
            }
        }
    }
}

/// The NAC signer: a loaded engine plus the live iCloud session it signs with.
pub struct NacSigner {
    engine: NacEngine,
    identity: Option<NacIdentity>,
    ctx: u64,
    established: Option<Instant>,
    cached_cert: Vec<u8>,
}

impl NacSigner {
    /// Build the signer: prefer a verified staged/cached arm64 `AppleAccount_26A434`
    /// binary when present, falling back cleanly to the x86-64 `AOSKit` slice.
    /// The iCloud handshake is deferred to the first `sign` (or the warm-up) so
    /// a build with no network still constructs.
    pub fn new(home_override: Option<&Path>) -> crate::Result<NacSigner> {
        // Bind the NAC identity to oneios-anisetted's provisioned state when present; otherwise
        // the engine keeps its default identity (a no-provisioning build still constructs).
        let identity = load_identity(None);
        if let Some(id) = &identity {
            crate::service::log(&format!(
                "sapd[nac]: per-device identity bound (uuid={} serial={})",
                id.platform_uuid, id.serial_number
            ));
        }
        if let Some(bytes) = crate::ipsw::find_staged_appleaccount(home_override, None) {
            let engine = NacEngine::new_arm64(&bytes, identity.as_ref())?;
            crate::service::log("NAC engine ready (arm64 AppleAccount 26A434)");
            return Ok(NacSigner { engine, identity, ctx: 0, established: None, cached_cert: Vec::new() });
        }
        let aoskit = engines::load_aoskit(home_override)?;
        let engine = NacEngine::new_with_identity(&aoskit, identity.as_ref())?;
        Ok(NacSigner { engine, identity, ctx: 0, established: None, cached_cert: Vec::new() })
    }

    /// Whether the provider has provisioned another machine since this engine was built: sapd starts before the
    /// first provisioning, and a signature that names the old machine contradicts the request it signs.
    pub fn is_outdated(&self) -> bool {
        load_identity(None).is_some_and(|now| self.identity.as_ref() != Some(&now))
    }

    fn session_fresh(&self) -> bool {
        self.ctx != 0 && self.established.map(|t| t.elapsed() < SESSION_TTL).unwrap_or(false)
    }

    /// Fetch the NAC certificate, run `NACInit`, POST the session request to
    /// Apple, and establish the key — the reference `ensure_session_locked`.
    fn ensure_session(&mut self) -> crate::Result<()> {
        if self.session_fresh() {
            return Ok(());
        }
        self.teardown();

        if self.cached_cert.is_empty() {
            let (code, body) =
                crate::httpc::get(NAC_CERT_URL, self.engine.handshake_headers()).context("NAC qualify/cert")?;
            if code != 200 || body.len() < 100 {
                bail!("NAC qualify/cert failed (status={code}, {} bytes)", body.len());
            }
            self.cached_cert = body;
        }

        let (ctx, request) = match self.engine.init(&self.cached_cert) {
            Ok(v) => v,
            Err(e) => {
                // A rejected cert is worth re-fetching next time.
                self.cached_cert.clear();
                return Err(e);
            }
        };

        let request_b64 = b64_encode(&request);
        let mut headers = self.engine.handshake_headers().to_vec();
        headers.push(("X-MMe-Nas-Session", &request_b64));
        let (code, body) = if self.engine.is_arm64() {
            crate::httpc::get(NAC_SESSION_URL, &headers)
        } else {
            crate::httpc::post_headers(NAC_SESSION_URL, &headers, &[])
        }
        .context("NAC qualify/session")?;
        if code != 200 || body.is_empty() {
            self.engine.dispose(ctx);
            bail!("NAC qualify/session failed (status={code})");
        }

        let session_b64 =
            json_string_field(&body, "session-info").context("NAC session response missing session-info")?;
        let session = b64_decode(session_b64.trim()).context("NAC session-info is not valid base64")?;
        if session.is_empty() {
            self.engine.dispose(ctx);
            bail!("NAC session-info decoded empty");
        }

        if let Err(e) = self.engine.key_establishment(ctx, &session) {
            self.engine.dispose(ctx);
            self.cached_cert.clear();
            return Err(e);
        }

        self.ctx = ctx;
        self.established = Some(Instant::now());
        Ok(())
    }

    /// Sign `data` with the NAC session, (re)establishing it if needed. One
    /// retry if the live session has gone stale on the server (the reference's
    /// two-attempt loop).
    pub fn sign(&mut self, data: &[u8]) -> crate::Result<Vec<u8>> {
        let mut last = None;
        for attempt in 0..2 {
            if let Err(e) = self.ensure_session() {
                last = Some(e);
                continue;
            }
            match self.engine.sign(self.ctx, data) {
                Ok(sig) => return Ok(sig),
                Err(e) => {
                    last = Some(e);
                    // Drop the session so the next attempt re-handshakes.
                    self.teardown();
                    if attempt == 0 {
                        // Keep the cached cert; only the session expired.
                        continue;
                    }
                }
            }
        }
        Err(last.unwrap_or_else(|| anyhow::anyhow!("NAC sign failed")))
    }

    fn teardown(&mut self) {
        if self.ctx != 0 {
            self.engine.dispose(self.ctx);
            self.ctx = 0;
        }
        self.established = None;
    }
}

impl Drop for NacSigner {
    fn drop(&mut self) {
        self.teardown();
    }
}

/// Verify the AOSKit slice size/digest before it is mapped.
pub fn verify_aoskit(data: &[u8]) -> crate::Result<()> {
    if data.is_empty() || data.len() > MAX_AOSKIT_BYTES {
        bail!("AOSKit slice has implausible size {}", data.len());
    }
    let mut h = Sha256::new();
    h.update(data);
    let got = hex::encode(h.finalize());
    if got != AOSKIT_SHA256 {
        bail!("AOSKit slice failed integrity verification");
    }
    Ok(())
}

// ----------------------------------------------------------------------------
// Minimal base64 (standard alphabet) and JSON field extraction. Hand-rolled to
// avoid a new dependency for the two small values the NAC handshake carries.
// ----------------------------------------------------------------------------

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn b64_encode(input: &[u8]) -> String {
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = ((b[0] as u32) << 16) | ((b[1] as u32) << 8) | (b[2] as u32);
        out.push(B64[((n >> 18) & 63) as usize] as char);
        out.push(B64[((n >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 { B64[((n >> 6) & 63) as usize] as char } else { '=' });
        out.push(if chunk.len() > 2 { B64[(n & 63) as usize] as char } else { '=' });
    }
    out
}

fn b64_val(c: u8) -> Option<u32> {
    match c {
        b'A'..=b'Z' => Some((c - b'A') as u32),
        b'a'..=b'z' => Some((c - b'a' + 26) as u32),
        b'0'..=b'9' => Some((c - b'0' + 52) as u32),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}

fn b64_decode(input: &str) -> crate::Result<Vec<u8>> {
    let mut bits = 0u32;
    let mut nbits = 0u32;
    let mut out = Vec::with_capacity(input.len() / 4 * 3);
    for &c in input.as_bytes() {
        if c == b'=' || c.is_ascii_whitespace() {
            continue;
        }
        let v = b64_val(c).ok_or_else(|| anyhow::anyhow!("invalid base64 byte {c:#x}"))?;
        bits = (bits << 6) | v;
        nbits += 6;
        if nbits >= 8 {
            nbits -= 8;
            out.push((bits >> nbits) as u8);
        }
    }
    Ok(out)
}

/// Extract a JSON string field value (`"key": "value"`) from a flat object body.
/// Handles the `\"` and `\\` escapes Apple's reply may carry; sufficient for the
/// single `session-info` base64 value the NAC session endpoint returns.
fn json_string_field(body: &[u8], key: &str) -> crate::Result<String> {
    let text = std::str::from_utf8(body).context("NAC session response is not UTF-8")?;
    let needle = format!("\"{key}\"");
    let after_key = text.find(&needle).ok_or_else(|| anyhow::anyhow!("key {key:?} not found"))? + needle.len();
    let rest = &text[after_key..];
    let colon = rest.find(':').ok_or_else(|| anyhow::anyhow!("no ':' after {key:?}"))?;
    let rest = &rest[colon + 1..];
    let open = rest.find('"').ok_or_else(|| anyhow::anyhow!("no string value for {key:?}"))?;
    let bytes = rest.as_bytes();
    let mut i = open + 1;
    let mut value = String::new();
    while i < bytes.len() {
        match bytes[i] {
            b'\\' if i + 1 < bytes.len() => {
                let next = bytes[i + 1];
                value.push(next as char);
                i += 2;
            }
            b'"' => return Ok(value),
            c => {
                value.push(c as char);
                i += 1;
            }
        }
    }
    bail!("unterminated string value for {key:?}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_round_trips() {
        for case in [&b""[..], b"f", b"fo", b"foo", b"foob", b"fooba", b"foobar", &[0u8, 255, 16, 32, 0]] {
            let enc = b64_encode(case);
            assert_eq!(b64_decode(&enc).unwrap(), case, "{enc}");
        }
        assert_eq!(b64_encode(b"foobar"), "Zm9vYmFy");
        assert_eq!(b64_decode("Zm9vYmFy").unwrap(), b"foobar");
    }

    #[test]
    fn session_info_extracted() {
        let body = br#"{"status":0,"session-info":"Zm9vYmFy","other":"x"}"#;
        assert_eq!(json_string_field(body, "session-info").unwrap(), "Zm9vYmFy");
        assert!(json_string_field(body, "missing").is_err());
    }

    #[test]
    fn session_info_with_escapes() {
        let body = br#"{"session-info":"ab\/cd\\ef"}"#;
        assert_eq!(json_string_field(body, "session-info").unwrap(), "ab/cd\\ef");
    }

    #[test]
    fn aoskit_digest_pinned() {
        assert_eq!(AOSKIT_SHA256.len(), 64);
        assert!(verify_aoskit(b"too-short-not-aoskit").is_err());
        assert!(verify_aoskit(&[]).is_err());
    }

    #[test]
    fn nac_urls_are_icloud_setup() {
        assert!(NAC_CERT_URL.starts_with("https://setup.icloud.com/setup/qualify/cert"));
        assert!(NAC_SESSION_URL.starts_with("https://setup.icloud.com/setup/qualify/session"));
    }

    #[test]
    fn identity_derivation_is_deterministic_and_well_formed() {
        let dev = "A1B2C3D4-E5F6-4789-ABCD-EF0123456789";
        let hw = "0011223344556677889900aabbccddee";
        let a = NacIdentity::derive(dev, hw);
        let b = NacIdentity::derive(dev, hw);
        assert_eq!(a, b, "derivation must be stable per device");
        // IOPlatformUUID == X-Mme-Device-Id (the provisioned device_id).
        assert_eq!(a.platform_uuid, dev);
        // 10-char Apple-silicon serial, 17-char MLB starting C02, no I/O/L/U.
        assert_eq!(a.serial_number.len(), 10, "{}", a.serial_number);
        assert_eq!(a.mlb.len(), 17, "{}", a.mlb);
        assert!(a.mlb.starts_with("C02"), "{}", a.mlb);
        for c in a.serial_number.chars().chain(a.mlb.chars()) {
            assert!(SERIAL_ALPHA.contains(&(c as u8)), "serial char {c:?} not in alphabet");
        }
        // Locally-administered unicast Wi-Fi MAC (bit 1 set, bit 0 clear in the first octet).
        assert_eq!(a.mac_address[0], 0x02);
        // Boot UUID is a valid uppercase UUIDv4.
        assert_eq!(a.boot_uuid.len(), 36, "{}", a.boot_uuid);
        assert_eq!(&a.boot_uuid[14..15], "4", "{}", a.boot_uuid);
        assert!(matches!(&a.boot_uuid[19..20], "8" | "9" | "A" | "B"), "{}", a.boot_uuid);
        // Consistent 56-bit ECID shared between ecid_le and UniqueDeviceID.
        assert_eq!(a.ecid_le[7], 0);
        let ecid = u64::from_le_bytes(a.ecid_le);
        assert_eq!(a.unique_device_id, format!("00008112-{ecid:016X}"));
        // A different device id yields a different identity.
        assert_ne!(NacIdentity::derive("00000000-0000-4000-8000-000000000000", hw).serial_number, a.serial_number);
    }

    #[test]
    fn arm64_identity_abi_layout_and_nul_termination() {
        assert_eq!(std::mem::size_of::<NacArm64Identity>(), 320);
        let id = NacIdentity::derive("A1B2C3D4-E5F6-4789-ABCD-EF0123456789", "deadbeef");
        let arm = id.to_arm64_identity();
        assert_eq!(arm.os_revision, 199_506);
        assert_eq!(arm.board_id, [0x04, 0x00, 0x00, 0x00]);
        assert_eq!(arm.wifi_mac, id.mac_address);
        assert_eq!(arm.ecid_le, id.ecid_le);
        assert!(arm.os_version.iter().any(|&c| c == 0));
        assert!(arm.hw_model.iter().any(|&c| c == 0));
        assert!(arm.platform_uuid.iter().any(|&c| c == 0));
        assert!(arm.boot_uuid.iter().any(|&c| c == 0));
        assert!(arm.serial_number.iter().any(|&c| c == 0));
        assert!(arm.mlb.iter().any(|&c| c == 0));
        assert!(arm.unique_device_id.iter().any(|&c| c == 0));
    }

    #[test]
    fn identity_fields_are_nul_terminated_c_strings() {
        let id = NacIdentity::derive("A1B2C3D4-E5F6-4789-ABCD-EF0123456789", "deadbeef");
        let f = id.to_fields();
        assert_eq!(f.has_serial, 1);
        assert_eq!(f.has_mlb, 1);
        assert_eq!(f.has_uuid, 1);
        assert_eq!(f.has_mac, 1);
        // Every field must contain a NUL within its buffer.
        assert!(f.serial_number.iter().any(|&c| c == 0));
        assert!(f.mlb.iter().any(|&c| c == 0));
        assert!(f.platform_uuid.iter().any(|&c| c == 0));
    }

    #[test]
    fn identity_loads_from_state_json() {
        let dir = std::env::temp_dir().join(format!("sapd-nac-id-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("state.json"),
            br#"{"hw_hex":"0011223344556677","device_id":"A1B2C3D4-E5F6-4789-ABCD-EF0123456789","store_guid":"aabbccddeeff"}"#,
        )
        .unwrap();
        let id = load_identity(Some(&dir)).expect("identity from state.json");
        assert_eq!(id.platform_uuid, "A1B2C3D4-E5F6-4789-ABCD-EF0123456789");
        assert_eq!(id, NacIdentity::derive("A1B2C3D4-E5F6-4789-ABCD-EF0123456789", "0011223344556677"));
        // The shims are told the serial the engine signs with, and the store GUID as a Mac writes it.
        assert_eq!(
            machine_json(Some(&dir)).unwrap(),
            format!("{{\"serial\":\"{}\",\"store_guid\":\"AABBCCDDEEFF\"}}\n", id.serial_number)
        );
        // A missing/short device_id yields None (engine keeps its default identity).
        std::fs::write(dir.join("state.json"), br#"{"hw_hex":"00","device_id":"short"}"#).unwrap();
        assert!(load_identity(Some(&dir)).is_none());
        assert!(machine_json(Some(&dir)).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
