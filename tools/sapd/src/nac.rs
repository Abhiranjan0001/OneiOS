//! The Absinthe / NAC signer: the second engine behind sapd's loopback service.
//!
//! Where [`crate::signer`] runs Apple's x86-64 CoreFP to produce the App Store
//! Mescal `X-Apple-ActionSignature`, this module runs Apple's OS X 10.9 AOSKit
//! x86-64 slice (the "whitebox NAC") in the same Unicorn x86-64 engine to
//! produce the iCloud *Absinthe* (NAC) session request and signatures that
//! AuthKit's Anisette v3 / GrandSlam validation-data flow needs.
//!
//! The emulator and Mach-O work live in the vendored, platform-neutral C engine
//! (`tools/sapd/corefp/absinthe_nac.c`, MPL-2.0); the Unicorn vtable and
//! platform callbacks are the small OneiOS C shim (`corefp/nac_uc_api.c`). This
//! Rust module is the safe wrapper plus the live handshake against
//! `setup.icloud.com/setup/qualify/{cert,session}` (the reference
//! `unixnu_sapd.mm` NacService, ported).
//!
//! The engine is a *signer*: it makes the validation data a recognized Mac
//! would make. It is not a DRM bypass — content decryption stays in fpdec/the
//! kernel pager (docs/sapd.md). No Apple code is committed: the AOSKit slice is
//! fetched at build/kit time into git-ignored `fp-engines` directories and
//! verified by SHA-256 here before it is ever mapped.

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

/// The `X-MMe-Client-Info` the NAC handshake sends. Matches the engine's default
/// (MacBookPro13,3 / Mac OS X 26.6 / 25F84) identity.
pub const NAC_CLIENT_INFO: &str = "<MacBookPro13,3> <Mac OS X;26.6;25F84> <com.apple.AOSKit/282>";

/// A NAC session is re-established after nine minutes (the reference TTL).
const SESSION_TTL: Duration = Duration::from_secs(540);

/// Maximum AOSKit slice size we will read/inflate (the real slice is ~3 MiB).
const MAX_AOSKIT_BYTES: usize = 16 * 1024 * 1024;

extern "C" {
    /// OneiOS shim (`corefp/nac_uc_api.c`): build the engine with sapd's Unicorn
    /// vtable, platform callbacks and the default identity.
    fn oneios_nac_engine_create(aoskit: *const u8, aoskit_len: usize, out: *mut *mut c_void) -> c_int;
    /// Vendored engine (`corefp/absinthe_nac.c`).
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

/// A live NAC engine (opaque C handle). Used from one thread at a time behind
/// the service lock; `Send` lets the warm-up build it on a background thread.
pub struct NacEngine {
    handle: *mut c_void,
}

unsafe impl Send for NacEngine {}

impl NacEngine {
    /// Load, verify and map the AOSKit slice into a fresh Unicorn engine.
    pub fn new(aoskit: &[u8]) -> crate::Result<NacEngine> {
        verify_aoskit(aoskit)?;
        let mut handle: *mut c_void = ptr::null_mut();
        // SAFETY: aoskit lives for the call; handle is written on success only.
        let rc = unsafe { oneios_nac_engine_create(aoskit.as_ptr(), aoskit.len(), &mut handle) };
        if rc != 0 || handle.is_null() {
            bail!("NAC engine create failed (rc={rc})");
        }
        Ok(NacEngine { handle })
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
        let rc = unsafe { fuxi_nac_init(self.handle, cert.as_ptr(), cert.len(), &mut ctx, &mut req, &mut req_len) };
        if rc != 0 || ctx == 0 || req.is_null() || req_len == 0 {
            if !req.is_null() {
                // SAFETY: req was allocated by the engine.
                unsafe { fuxi_nac_free_buf(req) };
            }
            bail!("NACInit failed (rc={rc}, req_len={req_len})");
        }
        // SAFETY: req points to req_len bytes the engine allocated; copy then free.
        let out = unsafe { std::slice::from_raw_parts(req, req_len).to_vec() };
        unsafe { fuxi_nac_free_buf(req) };
        Ok((ctx, out))
    }

    /// `NACKeyEstablishment(ctx, sessionInfo)`.
    pub fn key_establishment(&mut self, ctx: u64, session_info: &[u8]) -> crate::Result<()> {
        if ctx == 0 || session_info.is_empty() {
            bail!("NAC key establishment: bad arguments");
        }
        // SAFETY: session_info lives for the call.
        let rc = unsafe { fuxi_nac_key_establishment(self.handle, ctx, session_info.as_ptr(), session_info.len()) };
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
        let rc = unsafe { fuxi_nac_sign(self.handle, ctx, data.as_ptr(), data.len(), &mut sig, &mut sig_len) };
        if rc != 0 || sig.is_null() || sig_len == 0 {
            if !sig.is_null() {
                // SAFETY: sig was allocated by the engine.
                unsafe { fuxi_nac_free_buf(sig) };
            }
            bail!("NACSign failed (rc={rc}, sig_len={sig_len})");
        }
        // SAFETY: sig points to sig_len bytes the engine allocated; copy then free.
        let out = unsafe { std::slice::from_raw_parts(sig, sig_len).to_vec() };
        unsafe { fuxi_nac_free_buf(sig) };
        Ok(out)
    }

    /// `NACDispose(ctx)`.
    pub fn dispose(&mut self, ctx: u64) {
        if ctx != 0 {
            // SAFETY: handle is valid; ctx is a session the engine owns.
            unsafe { fuxi_nac_dispose(self.handle, ctx) };
        }
    }
}

impl Drop for NacEngine {
    fn drop(&mut self) {
        if !self.handle.is_null() {
            // SAFETY: handle was produced by oneios_nac_engine_create and is dropped once.
            unsafe { fuxi_nac_engine_destroy(self.handle) };
            self.handle = ptr::null_mut();
        }
    }
}

/// The NAC signer: a loaded engine plus the live iCloud session it signs with.
pub struct NacSigner {
    engine: NacEngine,
    ctx: u64,
    established: Option<Instant>,
    cached_cert: Vec<u8>,
}

impl NacSigner {
    /// Build the signer: resolve and verify the AOSKit slice, then create the
    /// engine. The iCloud handshake is deferred to the first `sign` (or the
    /// warm-up) so a build with no network still constructs.
    pub fn new(home_override: Option<&Path>) -> crate::Result<NacSigner> {
        let aoskit = engines::load_aoskit(home_override)?;
        let engine = NacEngine::new(&aoskit)?;
        Ok(NacSigner { engine, ctx: 0, established: None, cached_cert: Vec::new() })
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
            let (code, body) = crate::httpc::get(NAC_CERT_URL, &[("X-MMe-Client-Info", NAC_CLIENT_INFO)])
                .context("NAC qualify/cert")?;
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
        let (code, body) = crate::httpc::post_headers(
            NAC_SESSION_URL,
            &[("X-MMe-Client-Info", NAC_CLIENT_INFO), ("X-MMe-Nas-Session", &request_b64)],
            &[],
        )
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
}
