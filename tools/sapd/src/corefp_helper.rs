// SPDX-License-Identifier: BSD-2-Clause-Patent
//! In-process native AArch64 ELF loader for Android Apple Music's `libCoreFP.so` +
//! `libCoreLSKD.so` + `libstoreapi.so` (`UniXNU`'s `corefp-helper`, ported into `sapd`).
//!
//! Exposes the 24-byte framed `CFP1` IPC protocol over `sapd`'s loopback HTTP endpoint.
//! The Music Radio observer has no dependency on this helper.

#[cfg(has_corefp_helper)]
use std::ffi::{CStr, CString};
#[cfg(has_corefp_helper)]
use std::os::raw::{c_char, c_int, c_void};
use std::path::{Path, PathBuf};

use anyhow::{bail, ensure};

pub const COREFP_IPC_MAGIC: u32 = 0x4346_5031; // "CFP1"
pub const COREFP_IPC_VERSION: u16 = 1;
pub const COREFP_IPC_HEADER_LEN: usize = 24;
pub const COREFP_IPC_MAX_PAYLOAD: usize = 4 * 1024 * 1024;

#[cfg(has_corefp_helper)]
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct CoreFpIpcHeader {
    magic: u32,
    version: u16,
    opcode: u16,
    status: u32,
    session_id: u32,
    payload_len: u32,
    reserved: u32,
}

#[cfg(has_corefp_helper)]
unsafe extern "C" {
    fn corefp_ipc_server_create(adi_root: *const c_char) -> *mut c_void;
    fn corefp_ipc_server_destroy(srv: *mut c_void);
    fn corefp_ipc_server_set_device_id(srv: *mut c_void, device_id: *const c_char);
    fn corefp_ipc_server_set_hw_guid(srv: *mut c_void, guid6: *const u8);
    fn corefp_ipc_server_load_lib(
        srv: *mut c_void,
        lib_path: *const c_char,
        err_buf: *mut c_char,
        err_buf_size: usize,
    ) -> u32;
    fn corefp_ipc_server_dispatch(
        srv: *mut c_void,
        req_hdr: *const CoreFpIpcHeader,
        req_payload: *const u8,
        out_resp_hdr: *mut CoreFpIpcHeader,
        out_resp_payload: *mut *mut u8,
    ) -> c_int;
    fn free(ptr: *mut c_void);
}

/// Candidate paths for Android Apple Music's `libCoreFP.so` (sibling `libCoreLSKD.so`
/// and `libstoreapi.so` are auto-loaded from the same directory).
pub fn candidate_lib_paths(home_override: Option<&Path>) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Ok(p) = std::env::var("ONEIOS_COREFP_LIB") {
        let p = p.trim();
        if !p.is_empty() {
            out.push(PathBuf::from(p));
        }
    }
    for dir in crate::engines::fp_engine_dirs(home_override) {
        out.push(dir.join("libCoreFP.so"));
    }
    out.push(PathBuf::from("/private/var/db/oneios-corefp/lib/libCoreFP.so"));
    out.push(PathBuf::from("/private/var/db/unixnu-corefp/lib/libCoreFP.so"));
    out
}

#[cfg(has_corefp_helper)]
fn default_adi_root() -> PathBuf {
    if let Ok(dir) = std::env::var("ONEIOS_COREFP_ADI_DIR") {
        let dir = dir.trim();
        if !dir.is_empty() {
            return PathBuf::from(dir);
        }
    }
    if cfg!(target_os = "ios") {
        let persistent_parent = Path::new(crate::nac::ADI_STATE_DIR);
        if persistent_parent.is_dir() {
            let persistent = persistent_parent.join("corefp");
            if std::fs::create_dir_all(&persistent).is_ok() {
                return persistent;
            }
        }
        PathBuf::from("/private/var/mobile/Library/Caches/oneios-corefp-adi")
    } else {
        std::env::temp_dir().join("oneios-corefp-adi")
    }
}

#[cfg(has_corefp_helper)]
fn resolve_persistent_device_id(adi_dir: &Path) -> Option<String> {
    if let Ok(override_id) = std::env::var("ONEIOS_COREFP_DEVICE_ID") {
        let trimmed = override_id.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_owned());
        }
    }
    if let Some(id) = crate::nac::load_identity(None) {
        if !id.platform_uuid.is_empty() {
            return Some(id.platform_uuid);
        }
    }
    let id_file = adi_dir.join("device_id");
    if let Ok(existing) = std::fs::read_to_string(&id_file) {
        let trimmed = existing.trim();
        if !trimmed.is_empty() && trimmed.len() < 120 {
            return Some(trimmed.to_owned());
        }
    }
    let mut rnd = [0u8; 16];
    if let Ok(mut f) = std::fs::File::open("/dev/urandom") {
        use std::io::Read as _;
        if f.read_exact(&mut rnd).is_ok() {
            let hex: String = rnd.iter().map(|b| format!("{b:02x}")).collect();
            #[cfg(unix)]
            {
                use std::io::Write as _;
                use std::os::unix::fs::OpenOptionsExt as _;
                if let Ok(mut out) =
                    std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&id_file)
                {
                    let _ = out.write_all(hex.as_bytes());
                }
            }
            return Some(hex);
        }
    }
    None
}

/// Stateful in-process Android CoreFP/CoreLSKD helper.
///
/// Must be accessed behind a `Mutex` (all `libCoreLSKD.so` / `libstoreapi.so` calls are
/// serialized through the server handle).
pub struct CoreFpHelper {
    #[cfg(has_corefp_helper)]
    raw: *mut c_void,
    loaded: bool,
    lib_path: Option<PathBuf>,
}

// SAFETY: Access is serialized by `Mutex<Option<CoreFpHelper>>` in `service.rs`.
unsafe impl Send for CoreFpHelper {}

impl CoreFpHelper {
    pub fn try_new(home_override: Option<&Path>) -> crate::Result<Self> {
        #[cfg(not(has_corefp_helper))]
        {
            let _ = home_override;
            bail!("native AArch64 corefp-helper is only available on Apple AArch64 targets");
        }

        #[cfg(has_corefp_helper)]
        {
            let adi_dir = default_adi_root();
            let _ = std::fs::create_dir_all(&adi_dir);
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt as _;
                let _ = std::fs::set_permissions(&adi_dir, std::fs::Permissions::from_mode(0o700));
            }
            let c_adi = CString::new(adi_dir.to_string_lossy().as_bytes())
                .map_err(|_| anyhow::anyhow!("invalid ADI root path"))?;
            // SAFETY: valid NUL-terminated path.
            let raw = unsafe { corefp_ipc_server_create(c_adi.as_ptr()) };
            if raw.is_null() {
                bail!("corefp_ipc_server_create returned null");
            }
            if let Some(ref dev_id) = resolve_persistent_device_id(&adi_dir) {
                if let Ok(c_id) = CString::new(dev_id.as_bytes()) {
                    // SAFETY: `raw` is live and `c_id` is NUL-terminated.
                    unsafe { corefp_ipc_server_set_device_id(raw, c_id.as_ptr()) };
                }
            }
            if let Some(mac) = crate::nac::load_store_guid_mac(None) {
                // SAFETY: `raw` is live and `mac` is a valid 6-byte GUID matching oneios-anisetted's store_guid.
                unsafe { corefp_ipc_server_set_hw_guid(raw, mac.as_ptr()) };
            }
            let mut helper = Self { raw, loaded: false, lib_path: None };
            for cand in candidate_lib_paths(home_override) {
                if !cand.is_file() {
                    continue;
                }
                match helper.load_lib(&cand) {
                    Ok(()) => {
                        crate::service::log(&format!(
                            "sapd[corefp-helper]: loaded native Android CoreFP/LSKD from {}",
                            cand.display()
                        ));
                        break;
                    }
                    Err(e) => {
                        crate::service::log(&format!("sapd[corefp-helper]: skipping {}: {e:#}", cand.display()));
                    }
                }
            }
            Ok(helper)
        }
    }

    #[cfg(has_corefp_helper)]
    pub fn load_lib(&mut self, path: &Path) -> crate::Result<()> {
        let c_path =
            CString::new(path.to_string_lossy().as_bytes()).map_err(|_| anyhow::anyhow!("invalid libCoreFP path"))?;
        let mut err_buf = [0 as c_char; 256];
        // SAFETY: `self.raw` is valid and buffers are valid for the call.
        let status =
            unsafe { corefp_ipc_server_load_lib(self.raw, c_path.as_ptr(), err_buf.as_mut_ptr(), err_buf.len()) };
        if status != 0 {
            let detail = unsafe { CStr::from_ptr(err_buf.as_ptr()) }.to_string_lossy().into_owned();
            bail!(
                "load {} failed (status {status}): {}",
                path.display(),
                if detail.is_empty() { "unknown error" } else { &detail }
            );
        }
        self.loaded = true;
        self.lib_path = Some(path.to_path_buf());
        Ok(())
    }

    pub fn is_loaded(&self) -> bool {
        self.loaded
    }

    pub fn lib_path(&self) -> Option<&Path> {
        self.lib_path.as_deref()
    }

    /// Dispatch a raw framed `CFP1` request (`24B header + payload`) and return the framed
    /// `CFP1` response (`24B header + payload`).
    pub fn dispatch_raw_frame(&mut self, frame: &[u8]) -> crate::Result<Vec<u8>> {
        ensure!(frame.len() >= COREFP_IPC_HEADER_LEN, "CFP1 frame shorter than 24-byte header");
        let magic = u32::from_le_bytes(frame[0..4].try_into().unwrap());
        let version = u16::from_le_bytes(frame[4..6].try_into().unwrap());
        let opcode = u16::from_le_bytes(frame[6..8].try_into().unwrap());
        let status = u32::from_le_bytes(frame[8..12].try_into().unwrap());
        let session_id = u32::from_le_bytes(frame[12..16].try_into().unwrap());
        let payload_len = u32::from_le_bytes(frame[16..20].try_into().unwrap()) as usize;
        let reserved = u32::from_le_bytes(frame[20..24].try_into().unwrap());
        ensure!(magic == COREFP_IPC_MAGIC, "invalid CFP1 magic {magic:#x}");
        ensure!(version == COREFP_IPC_VERSION, "unsupported CFP1 version {version}");
        ensure!(payload_len <= COREFP_IPC_MAX_PAYLOAD, "CFP1 payload exceeds max");
        ensure!(
            frame.len() == COREFP_IPC_HEADER_LEN + payload_len,
            "CFP1 length mismatch: header={payload_len} actual={}",
            frame.len() - COREFP_IPC_HEADER_LEN
        );

        #[cfg(not(has_corefp_helper))]
        {
            let _ = (opcode, status, session_id, reserved);
            bail!("native AArch64 corefp-helper is unavailable on this host");
        }

        #[cfg(has_corefp_helper)]
        {
            let req_hdr = CoreFpIpcHeader {
                magic,
                version,
                opcode,
                status,
                session_id,
                payload_len: payload_len as u32,
                reserved,
            };
            let req_payload = &frame[COREFP_IPC_HEADER_LEN..];
            let mut resp_hdr = CoreFpIpcHeader::default();
            let mut resp_ptr: *mut u8 = std::ptr::null_mut();
            // SAFETY: `self.raw` is valid and pointers are valid for the call.
            let rc = unsafe {
                corefp_ipc_server_dispatch(
                    self.raw,
                    &req_hdr,
                    if req_payload.is_empty() { std::ptr::null() } else { req_payload.as_ptr() },
                    &mut resp_hdr,
                    &mut resp_ptr,
                )
            };
            if rc != 0 {
                if !resp_ptr.is_null() {
                    unsafe { free(resp_ptr.cast::<c_void>()) };
                }
                bail!("corefp_ipc_server_dispatch failed ({rc})");
            }
            let rlen = resp_hdr.payload_len as usize;
            let mut out = Vec::with_capacity(COREFP_IPC_HEADER_LEN + rlen);
            out.extend_from_slice(&resp_hdr.magic.to_le_bytes());
            out.extend_from_slice(&resp_hdr.version.to_le_bytes());
            out.extend_from_slice(&resp_hdr.opcode.to_le_bytes());
            out.extend_from_slice(&resp_hdr.status.to_le_bytes());
            out.extend_from_slice(&resp_hdr.session_id.to_le_bytes());
            out.extend_from_slice(&resp_hdr.payload_len.to_le_bytes());
            out.extend_from_slice(&resp_hdr.reserved.to_le_bytes());
            if rlen > 0 && !resp_ptr.is_null() {
                // SAFETY: `corefp_ipc_server_dispatch` allocated `rlen` bytes.
                let slice = unsafe { std::slice::from_raw_parts(resp_ptr, rlen) };
                out.extend_from_slice(slice);
            }
            if !resp_ptr.is_null() {
                // SAFETY: allocated by `malloc` inside `corefp_ipc.c`.
                unsafe { free(resp_ptr.cast::<c_void>()) };
            }
            Ok(out)
        }
    }
}

#[cfg(has_corefp_helper)]
impl Drop for CoreFpHelper {
    fn drop(&mut self) {
        if !self.raw.is_null() {
            // SAFETY: created by `corefp_ipc_server_create`.
            unsafe { corefp_ipc_server_destroy(self.raw) };
            self.raw = std::ptr::null_mut();
        }
    }
}

#[cfg(test)]
fn xml_plist_string(xml: &str, key: &str) -> Option<String> {
    let pat = format!("<key>{key}</key>");
    let idx = xml.find(&pat)? + pat.len();
    let rest = &xml[idx..];
    let s_start = rest.find("<string>")? + "<string>".len();
    let s_rest = &rest[s_start..];
    let s_end = s_rest.find("</string>")?;
    Some(s_rest[..s_end].trim().to_owned())
}

#[cfg(test)]
fn base64_encode_std(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let v = (b0 << 16) | (b1 << 8) | b2;
        out.push(T[((v >> 18) & 0x3f) as usize] as char);
        out.push(T[((v >> 12) & 0x3f) as usize] as char);
        out.push(if chunk.len() > 1 { T[((v >> 6) & 0x3f) as usize] as char } else { '=' });
        out.push(if chunk.len() > 2 { T[(v & 0x3f) as usize] as char } else { '=' });
    }
    out
}

#[cfg(test)]
fn base64_decode_std(s: &str) -> crate::Result<Vec<u8>> {
    let mut out = Vec::with_capacity((s.len() * 3) / 4);
    let mut buf = 0u32;
    let mut bits = 0u32;
    for b in s.bytes() {
        let val = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' | b' ' | b'\n' | b'\r' | b'\t' => continue,
            _ => bail!("invalid base64 byte {b:#x}"),
        };
        buf = (buf << 6) | (val as u32);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((buf >> bits) & 0xff) as u8);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(has_corefp_helper)]
    fn make_frame(opcode: u16, session_id: u32, payload: &[u8]) -> Vec<u8> {
        let mut req = Vec::with_capacity(COREFP_IPC_HEADER_LEN + payload.len());
        req.extend_from_slice(&COREFP_IPC_MAGIC.to_le_bytes());
        req.extend_from_slice(&COREFP_IPC_VERSION.to_le_bytes());
        req.extend_from_slice(&opcode.to_le_bytes());
        req.extend_from_slice(&0u32.to_le_bytes());
        req.extend_from_slice(&session_id.to_le_bytes());
        req.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        req.extend_from_slice(&0u32.to_le_bytes());
        req.extend_from_slice(payload);
        req
    }

    #[cfg(has_corefp_helper)]
    #[test]
    fn status_opcode_responds_with_valid_cfp1_json() {
        let mut h = CoreFpHelper::try_new(None).expect("create corefp helper");
        let req = make_frame(2, 0, &[]); // COREFP_OP_STATUS
        let resp = h.dispatch_raw_frame(&req).expect("dispatch status");
        assert!(resp.len() >= COREFP_IPC_HEADER_LEN);
        assert_eq!(u32::from_le_bytes(resp[0..4].try_into().unwrap()), COREFP_IPC_MAGIC);
        let body = std::str::from_utf8(&resp[COREFP_IPC_HEADER_LEN..]).expect("utf8 json");
        assert!(body.contains("\"kd_fps\""), "unexpected status json: {body}");
        assert!(
            body.contains("\"device_id_source\":\"override\""),
            "expected persistent device_id_source=override (not static fallback), got {body}"
        );
        if std::env::var_os("ONEIOS_COREFP_LIB").is_some() {
            eprintln!("corefp-helper status: {body}");
            assert!(body.contains("\"kd_fps\":true"), "expected kd_fps:true, got {body}");
            assert!(body.contains("\"kd_fps_decrypt\":true"), "expected kd_fps_decrypt:true, got {body}");
            assert!(body.contains("\"sap\":true"), "expected sap:true, got {body}");
            assert!(body.contains("\"adi\":true"), "expected adi:true, got {body}");
            assert!(body.contains("\"fpdi\":true"), "expected fpdi:true, got {body}");

            // Exercise real SAP_INIT (9) + SAP_TEARDOWN (12) against loaded libCoreFP.so + libstoreapi.so.
            let init_resp = h.dispatch_raw_frame(&make_frame(9, 0, &[])).expect("SAP_INIT");
            let init_status = u32::from_le_bytes(init_resp[8..12].try_into().unwrap());
            let sap_sid = u32::from_le_bytes(init_resp[12..16].try_into().unwrap());
            assert_eq!(init_status, 0, "SAP_INIT returned status {init_status}");
            assert_ne!(sap_sid, 0, "SAP_INIT returned zero session id");
            let td_resp = h.dispatch_raw_frame(&make_frame(12, sap_sid, &[])).expect("SAP_TEARDOWN");
            let td_status = u32::from_le_bytes(td_resp[8..12].try_into().unwrap());
            assert_eq!(td_status, 0, "SAP_TEARDOWN returned status {td_status}");

            // Exercise real FairPlay Subscription status (41) + bag request (38) against libCoreFP.so!
            assert!(body.contains("\"fp_sub\":true"), "expected fp_sub:true, got {body}");
            let st_resp = h.dispatch_raw_frame(&make_frame(41, 0, &[])).expect("FP_SUB_STATUS");
            let st_status = u32::from_le_bytes(st_resp[8..12].try_into().unwrap());
            let st_rc = i32::from_le_bytes(st_resp[24..28].try_into().unwrap());
            eprintln!("corefp-helper fp_sub_status: status={st_status} rc={st_rc} payload={}B", st_resp.len() - 24);
            assert_eq!(st_status, 0, "FP_SUB_STATUS failed rc={st_rc}");

            // Test provisioning libCoreADI.so when ONEIOS_COREFP_TEST_GSA=1 is set (uses macOS curl for Apple Root CA).
            if std::env::var_os("ONEIOS_COREFP_TEST_GSA").is_some() {
                let dsid: u64 = u64::MAX; // -1 = Store ADI (auth.itunes.apple.com/auth/v1/otp/1.5/finish)
                let st_resp = h.dispatch_raw_frame(&make_frame(14, 0, &dsid.to_le_bytes())).expect("ADI_STATUS");
                let already = st_resp.len() >= 28 && i32::from_le_bytes(st_resp[24..28].try_into().unwrap()) == 0;
                if !already {
                    let dev_id = "4D3F77E8-9A8E-4E55-A1AB-BB3D4A15FCF6";
                    let lu = "0000000000000000000000000000000000000000000000000000000000000001";
                    let ci = "<MacBookPro18,3> <macOS;15.0;24A335> <com.apple.AuthKit/1 (com.apple.akd/1.0)>";
                    let now_utc = String::from_utf8_lossy(
                        &std::process::Command::new("/bin/date")
                            .args(["-u", "+%Y-%m-%dT%H:%M:%SZ"])
                            .output()
                            .unwrap()
                            .stdout,
                    )
                    .trim()
                    .to_owned();
                    let curl = |url: &str, body: Option<&str>| -> String {
                        let mut cmd = std::process::Command::new("/usr/bin/curl");
                        cmd.args([
                            "-fsSL",
                            "-H",
                            "User-Agent: akd/1.0 CFNetwork/1404.0.5 Darwin/22.3.0",
                            "-H",
                            "Content-Type: application/x-www-form-urlencoded",
                            "-H",
                            &format!("X-Mme-Device-Id: {dev_id}"),
                            "-H",
                            &format!("X-Apple-I-MD-LU: {lu}"),
                            "-H",
                            &format!("X-MMe-Client-Info: {ci}"),
                            "-H",
                            "X-Apple-Client-App-Name: akd",
                            "-H",
                            &format!("X-Apple-I-Client-Time: {now_utc}"),
                            "-H",
                            "X-Apple-I-TimeZone: UTC",
                        ]);
                        if let Some(b) = body {
                            cmd.args(["-X", "POST", "--data-binary", b]);
                        }
                        cmd.arg(url);
                        let out = cmd.output().expect("curl");
                        assert!(out.status.success(), "curl {url} failed: {}", String::from_utf8_lossy(&out.stderr));
                        String::from_utf8_lossy(&out.stdout).into_owned()
                    };
                    let bag = curl("https://gsa.apple.com/grandslam/GsService2/lookup", None);
                    let start_url = xml_plist_string(&bag, "midStartProvisioning").expect("start_url");
                    let start_xml = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\"><dict><key>Header</key><dict/><key>Request</key><dict/></dict></plist>";
                    let resp1 = curl(&start_url, Some(start_xml));
                    let spim = base64_decode_std(&xml_plist_string(&resp1, "spim").expect("spim")).unwrap();
                    let mut p1 = Vec::new();
                    p1.extend_from_slice(&dsid.to_le_bytes());
                    p1.extend_from_slice(&spim);
                    let r1 = h.dispatch_raw_frame(&make_frame(17, 0, &p1)).expect("ADI_PROV_START");
                    let r1_st = u32::from_le_bytes(r1[8..12].try_into().unwrap());
                    let r1_sid = u32::from_le_bytes(r1[12..16].try_into().unwrap());
                    eprintln!("corefp-helper ADI_PROV_START: st={r1_st} sid={r1_sid} cpim={}B", r1.len() - 24);
                    assert_eq!(r1_st, 0);
                    let cpim_b64 = base64_encode_std(&r1[24..]);
                    let end_xml = format!(
                        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\"><dict><key>clientData</key><string>{cpim_b64}</string><key>guid</key><string>024d3f77e89a</string></dict></plist>"
                    );
                    let out2 = std::process::Command::new("/usr/bin/curl")
                        .args([
                            "-fsSL",
                            "-X",
                            "POST",
                            "-H",
                            "User-Agent: Configurator/2.17 (Macintosh; OS X 15.2; 24C101) AppleWebKit/0620.1.16.11.6",
                            "-H",
                            "Content-Type: application/x-apple-plist",
                            "-H",
                            "Accept-Language: en-US",
                            "--data-binary",
                            &end_xml,
                            "https://auth.itunes.apple.com/auth/v1/otp/1.5/finish",
                        ])
                        .output()
                        .expect("curl store finish");
                    assert!(out2.status.success(), "store finish failed: {}", String::from_utf8_lossy(&out2.stderr));
                    let resp2 = String::from_utf8_lossy(&out2.stdout).into_owned();
                    eprintln!("corefp-helper store finish resp2: {}", &resp2[..resp2.len().min(300)]);
                    let ptm = base64_decode_std(
                        &xml_plist_string(&resp2, "settingInfo")
                            .or_else(|| xml_plist_string(&resp2, "ptm"))
                            .expect("settingInfo"),
                    )
                    .unwrap();
                    let tk = base64_decode_std(
                        &xml_plist_string(&resp2, "transportKey")
                            .or_else(|| xml_plist_string(&resp2, "tk"))
                            .expect("transportKey"),
                    )
                    .unwrap();
                    // Test ADI_PROV_END with (ptm, tk)
                    let mut p2 = Vec::new();
                    p2.extend_from_slice(&(ptm.len() as u32).to_le_bytes());
                    p2.extend_from_slice(&ptm);
                    p2.extend_from_slice(&tk);
                    let r2 = h.dispatch_raw_frame(&make_frame(18, r1_sid, &p2)).expect("ADI_PROV_END");
                    let r2_st = u32::from_le_bytes(r2[8..12].try_into().unwrap());
                    let r2_rc = if r2.len() >= 28 { i32::from_le_bytes(r2[24..28].try_into().unwrap()) } else { 0 };
                    eprintln!(
                        "corefp-helper ADI_PROV_END(ptm,tk): st={r2_st} rc={r2_rc} ptm={}B tk={}B",
                        ptm.len(),
                        tk.len()
                    );
                    eprintln!("corefp-helper full resp2: {resp2}");
                    assert_eq!(r2_st, 0);
                }
                let otp_resp = h.dispatch_raw_frame(&make_frame(19, 0, &dsid.to_le_bytes())).expect("ADI_OTP");
                eprintln!(
                    "corefp-helper adi_otp: status={} len={}",
                    u32::from_le_bytes(otp_resp[8..12].try_into().unwrap()),
                    otp_resp.len() - 24
                );
            }

            // Also test FP_SUB_LEASE_REQ (40) with tx=310 right here on host!
            {
                let mut lp = Vec::new();
                lp.extend_from_slice(&1168781276u64.to_le_bytes());
                lp.extend_from_slice(&310u32.to_le_bytes());
                lp.extend_from_slice(&0u32.to_le_bytes());
                lp.extend_from_slice(&0u32.to_le_bytes());
                let lr = h.dispatch_raw_frame(&make_frame(40, 0, &lp)).expect("FP_SUB_LEASE_REQ");
                let l_st = u32::from_le_bytes(lr[8..12].try_into().unwrap());
                let l_rc = if lr.len() >= 28 { i32::from_le_bytes(lr[24..28].try_into().unwrap()) } else { 0 };
                let l_len = if lr.len() >= 32 { u32::from_le_bytes(lr[28..32].try_into().unwrap()) } else { 0 };
                let e_len = lr.len().saturating_sub(32 + l_len as usize);
                eprintln!("corefp-helper fp_sub_lease_req(tx=310): status={l_st} rc={l_rc} lease_len={l_len} extra_len={e_len} total={}", lr.len());
            }
            let mid: [u8; 60] = [
                0xaf, 0x09, 0x9f, 0xb3, 0x1e, 0xcd, 0x0d, 0xe8, 0x94, 0xef, 0x07, 0x2d, 0x9b, 0x83, 0xc8, 0xbb, 0xac,
                0x82, 0x4f, 0x59, 0x7c, 0x89, 0x94, 0x42, 0x3d, 0x7e, 0xe2, 0x78, 0xb4, 0x5f, 0x7a, 0x1c, 0xb4, 0x64,
                0x94, 0x2c, 0x7a, 0xe9, 0xf9, 0xb5, 0x57, 0x5f, 0xda, 0xeb, 0xa4, 0xf3, 0x07, 0xba, 0x5b, 0x1b, 0x2a,
                0x1c, 0xea, 0x08, 0x21, 0x96, 0xfd, 0x82, 0xc6, 0x80,
            ];
            for tx in [1u32, 2, 3, 301, 302, 303, 304, 305, 306, 307, 308, 309, 310, 311] {
                let mut bag_payload = Vec::new();
                bag_payload.extend_from_slice(&123456789u64.to_le_bytes());
                bag_payload.extend_from_slice(&tx.to_le_bytes());
                bag_payload.extend_from_slice(&(mid.len() as u32).to_le_bytes());
                bag_payload.extend_from_slice(&mid);
                let bag_resp = h.dispatch_raw_frame(&make_frame(38, 0, &bag_payload)).expect("FP_SUB_BAG_REQ");
                let bag_status = u32::from_le_bytes(bag_resp[8..12].try_into().unwrap());
                let bag_rc = i32::from_le_bytes(bag_resp[24..28].try_into().unwrap());
                eprintln!(
                    "corefp-helper fp_sub_bag_req(tx={tx}): status={bag_status} rc={bag_rc} bag_bytes={}",
                    bag_resp.len().saturating_sub(28)
                );
                if bag_status == 0 {
                    assert!(bag_resp.len() > 28, "expected non-empty FairPlay subscription bag request");
                    break;
                }
            }
        }
    }
}
