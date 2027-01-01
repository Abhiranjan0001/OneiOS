//! The HTTP surface: `POST /sign` answers the AMS Mescal signing requests from
//! the store daemons with the SAP signature; `GET /healthz` is the heartbeat
//! the boot evidence can check. Listens on the loopback address only
//! (`127.0.0.1:8099`) — sapd is meant to be reached from the phone's own
//! processes, never from another machine.
//!
//! The signer is built lazily behind a lock (the first `/sign` may have to do
//! the SAP setup handshake if the warm-up before Wi-Fi failed). A failed sign
//! drops the signer so the next request rebuilds it — the reference `signer.go`
//! `get`/`drop` behaviour.

use crate::fairplay_rt::FairPlayRuntime;
use crate::nac::NacSigner;
use crate::signer::{Config, Signer};
use anyhow::Context;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

pub const LISTEN_ADDR: &str = "127.0.0.1:8099";
const MAX_BODY: usize = 1 << 20;
/// `POST /corefp/rpc` carries framed `CFP1` payloads (up to 4 MiB for ALAC `KD_DECRYPT_BATCH`).
const MAX_COREFP_BODY: usize =
    crate::corefp_helper::COREFP_IPC_HEADER_LEN + crate::corefp_helper::COREFP_IPC_MAX_PAYLOAD;
/// The longest `POST /note` line kept.
const MAX_NOTE: usize = 600;
const WARM_WAIT_TIMEOUT: Duration = Duration::from_secs(95);

struct SignerState {
    signer: Option<Signer>,
    warming: bool,
}

/// The Absinthe/NAC engine's state. The engine must be used single-threaded, so
/// its lock is held across a sign; the iCloud handshake lives inside the signer.
/// `degraded` records a non-recoverable reason (a missing/invalid AOSKit slice)
/// so `/health` reports it and `/nac/sign` fails fast instead of rebuilding.
#[derive(Default)]
struct NacState {
    signer: Option<NacSigner>,
    degraded: Option<String>,
}

/// The paired macOS 27.0.1 (`26A434`) FairPlayIOKit + fairplayd Unicorn runtime.
/// Built lazily (and prebuilt in the background) when `fairplayd_26A434` and
/// `FairPlayIOKit_26A434` are staged in `fp-engines`; missing assets health-degrade
/// FairPlay without affecting SAP or NAC.
#[derive(Default)]
struct FairPlayState {
    runtime: Option<FairPlayRuntime>,
    degraded: Option<String>,
}

/// Native AArch64 ELF loader for Android Apple Music's `libCoreFP.so` + `libCoreLSKD.so` +
/// `libstoreapi.so` (`POST /corefp/rpc`). Prebuilt in the background at startup when staged in
/// `fp-engines`; missing `.so` libraries leave it unconfigured without affecting SAP or NAC.
#[derive(Default)]
struct CoreFpHelperState {
    helper: Option<crate::corefp_helper::CoreFpHelper>,
    degraded: Option<String>,
}

enum SignError {
    Warming,
    Unavailable(anyhow::Error),
    Sign(anyhow::Error),
}

struct WarmingGuard<'a> {
    service: &'a Service,
    armed: bool,
}

impl<'a> WarmingGuard<'a> {
    fn new(service: &'a Service) -> Self {
        Self { service, armed: true }
    }

    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for WarmingGuard<'_> {
    fn drop(&mut self) {
        if self.armed {
            if let Ok(mut guard) = self.service.state.lock() {
                guard.warming = false;
                self.service.ready.notify_all();
            }
        }
    }
}

pub struct Service {
    config: Config,
    home_override: Option<std::path::PathBuf>,
    state: Mutex<SignerState>,
    ready: Condvar,
    nac: Mutex<NacState>,
    fairplay: Mutex<FairPlayState>,
    corefp_helper: Mutex<CoreFpHelperState>,
}

impl Service {
    pub fn new(config: Config, home_override: Option<std::path::PathBuf>) -> Service {
        Service {
            config,
            home_override,
            state: Mutex::new(SignerState { signer: None, warming: false }),
            ready: Condvar::new(),
            nac: Mutex::new(NacState::default()),
            fairplay: Mutex::new(FairPlayState::default()),
            corefp_helper: Mutex::new(CoreFpHelperState::default()),
        }
    }

    fn is_ready(&self) -> bool {
        self.state.lock().map(|g| g.signer.is_some()).unwrap_or(false)
    }

    fn sap_flavor(&self) -> Option<crate::engines::Flavor> {
        self.state.lock().ok().and_then(|g| g.signer.as_ref().map(Signer::flavor))
    }

    /// Ensure the signer is built without holding the state mutex across the
    /// slow Unicorn/network SAP setup handshake. Concurrent callers coalesce
    /// onto `ready` instead of spawning duplicate Unicorn instances or stalling
    /// `/healthz`.
    fn ensure_signer_warm(&self, wait_timeout: Duration) -> Result<(), SignError> {
        {
            let guard =
                self.state.lock().map_err(|_| SignError::Unavailable(anyhow::anyhow!("signer lock poisoned")))?;
            if guard.signer.is_some() {
                return Ok(());
            }
            if guard.warming {
                let (guard, timed_out) = self
                    .ready
                    .wait_timeout_while(guard, wait_timeout, |s| s.signer.is_none() && s.warming)
                    .map_err(|_| SignError::Unavailable(anyhow::anyhow!("signer lock poisoned")))?;
                if guard.signer.is_some() {
                    return Ok(());
                }
                if timed_out.timed_out() || guard.warming {
                    return Err(SignError::Warming);
                }
                return Err(SignError::Unavailable(anyhow::anyhow!("signer warm-up did not complete")));
            }
            // No other thread is warming; claim the warm slot and release the lock before
            // running Signer::new().
            let mut guard = guard;
            guard.warming = true;
        }

        let mut warm_guard = WarmingGuard::new(self);
        let built = Signer::new(&self.config, self.home_override.clone());
        let mut guard =
            self.state.lock().map_err(|_| SignError::Unavailable(anyhow::anyhow!("signer lock poisoned")))?;
        guard.warming = false;
        warm_guard.disarm();
        match built {
            Ok(signer) => {
                guard.signer = Some(signer);
                self.ready.notify_all();
                Ok(())
            }
            Err(e) => {
                self.ready.notify_all();
                Err(SignError::Unavailable(e))
            }
        }
    }

    /// Sign `body`. If a previously ready signer fails to sign (e.g. wedged
    /// emulator session), drop and rebuild it once; if the initial warm-up
    /// itself failed or is still in progress, fail fast with 503 without
    /// running a second back-to-back `Signer::new()`.
    fn sign(&self, body: &[u8]) -> Result<Vec<u8>, SignError> {
        self.ensure_signer_warm(WARM_WAIT_TIMEOUT)?;
        match self.sign_with_ready(body) {
            Ok(sig) => Ok(sig),
            Err(SignError::Sign(first)) => {
                if let Ok(mut guard) = self.state.lock() {
                    guard.signer = None;
                }
                self.ensure_signer_warm(WARM_WAIT_TIMEOUT)?;
                self.sign_with_ready(body).map_err(|_| SignError::Sign(first))
            }
            Err(other) => Err(other),
        }
    }

    fn sign_with_ready(&self, body: &[u8]) -> Result<Vec<u8>, SignError> {
        let mut guard =
            self.state.lock().map_err(|_| SignError::Unavailable(anyhow::anyhow!("signer lock poisoned")))?;
        let Some(signer) = guard.signer.as_mut() else {
            return Err(SignError::Warming);
        };
        signer.sign(body).map_err(SignError::Sign)
    }

    /// Sign `body` with the Absinthe/NAC engine (the second engine). The engine
    /// is built lazily from the AOSKit slice; a missing/invalid slice latches a
    /// `degraded` reason so later requests fail fast with 503 rather than
    /// rebuilding. The iCloud handshake and its retry live inside the signer.
    fn nac_sign(&self, body: &[u8]) -> Result<Vec<u8>, SignError> {
        let mut guard = self.nac.lock().map_err(|_| SignError::Unavailable(anyhow::anyhow!("NAC lock poisoned")))?;
        if guard.signer.as_ref().is_some_and(NacSigner::is_outdated) {
            log("sapd[nac]: the provider provisioned another machine, rebuilding the engine");
            guard.signer = None;
        }
        if guard.signer.is_none() {
            if let Some(reason) = &guard.degraded {
                return Err(SignError::Unavailable(anyhow::anyhow!("{reason}")));
            }
            match NacSigner::new(self.home_override.as_deref()) {
                Ok(s) => guard.signer = Some(s),
                Err(e) => {
                    let msg = format!("{e:#}");
                    log(&format!("warning: NAC engine unavailable (health-degraded): {msg}"));
                    guard.degraded = Some(msg.clone());
                    return Err(SignError::Unavailable(anyhow::anyhow!(msg)));
                }
            }
        }
        guard.signer.as_mut().unwrap().sign(body).map_err(SignError::Sign)
    }

    /// Build the NAC engine (loads + verifies + maps the AOSKit slice) without a
    /// handshake, so the first `/nac/sign` only pays for the network. A missing
    /// slice latches `degraded` and is not retried (it will not appear by
    /// itself); the handshake's own transient failures are retried per request.
    fn nac_prebuild(&self) {
        let Ok(mut guard) = self.nac.lock() else { return };
        if guard.signer.is_some() || guard.degraded.is_some() {
            return;
        }
        match NacSigner::new(self.home_override.as_deref()) {
            Ok(s) => {
                guard.signer = Some(s);
                log("sapd: NAC engine ready");
            }
            Err(e) => {
                let msg = format!("{e:#}");
                log(&format!("warning: NAC engine unavailable (health-degraded): {msg}"));
                guard.degraded = Some(msg);
            }
        }
    }

    fn nac_ready(&self) -> bool {
        self.nac.try_lock().map(|g| g.signer.is_some()).unwrap_or(false)
    }

    fn nac_degraded(&self) -> Option<String> {
        self.nac.try_lock().ok().and_then(|g| g.degraded.clone())
    }

    fn ensure_fairplay_locked<'a>(&self, guard: &'a mut FairPlayState) -> Result<&'a FairPlayRuntime, SignError> {
        if guard.runtime.is_none() {
            if let Some(reason) = &guard.degraded {
                return Err(SignError::Unavailable(anyhow::anyhow!("{reason}")));
            }
            match FairPlayRuntime::open(self.home_override.as_deref()) {
                Ok(rt) => guard.runtime = Some(rt),
                Err(e) => {
                    let msg = format!("{e:#}");
                    log(&format!("warning: FairPlay runtime unavailable (health-degraded): {msg}"));
                    guard.degraded = Some(msg.clone());
                    return Err(SignError::Unavailable(anyhow::anyhow!(msg)));
                }
            }
        }
        Ok(guard.runtime.as_ref().unwrap())
    }

    fn fairplay_mach_rpc(&self, body: &[u8], recv_cap: usize) -> Result<Vec<u8>, SignError> {
        let mut guard =
            self.fairplay.lock().map_err(|_| SignError::Unavailable(anyhow::anyhow!("FairPlay lock poisoned")))?;
        let rt = self.ensure_fairplay_locked(&mut guard)?;
        if body.len() >= 12 && &body[..4] == b"FPME" {
            rt.mach_rpc_envelope(body, recv_cap).map_err(SignError::Sign)
        } else {
            rt.mach_rpc(body, recv_cap).map_err(SignError::Sign)
        }
    }

    fn fairplay_xpc_rpc(&self, body: &[u8]) -> Result<(Vec<u8>, String), SignError> {
        let mut guard =
            self.fairplay.lock().map_err(|_| SignError::Unavailable(anyhow::anyhow!("FairPlay lock poisoned")))?;
        let rt = self.ensure_fairplay_locked(&mut guard)?;
        let reply = rt.xpc_rpc(body).map_err(SignError::Sign)?;
        let trace = rt.last_trace();
        Ok((reply, trace))
    }

    /// Binary wire format for `POST /fairplay/iokit`:
    ///   req:  [u32 selector][u32 in_len][u32 indirect_len][u32 out_cap][in_bytes][indirect_bytes]
    ///   resp: [i32 code][u32 out_len][u32 indirect_out_len][out_bytes][indirect_out_bytes]
    fn fairplay_iokit_rpc(&self, body: &[u8]) -> Result<Vec<u8>, SignError> {
        if body.len() < 16 {
            return Err(SignError::Sign(anyhow::anyhow!("FairPlay IOKit request shorter than 16-byte header")));
        }
        let selector = u32::from_le_bytes(body[0..4].try_into().unwrap());
        let in_len = u32::from_le_bytes(body[4..8].try_into().unwrap()) as usize;
        let ind_len = u32::from_le_bytes(body[8..12].try_into().unwrap()) as usize;
        let out_cap = u32::from_le_bytes(body[12..16].try_into().unwrap()) as usize;
        if 16usize.saturating_add(in_len).saturating_add(ind_len) > body.len() {
            return Err(SignError::Sign(anyhow::anyhow!("FairPlay IOKit request payload truncated")));
        }
        let input = &body[16..16 + in_len];
        let indirect = &body[16 + in_len..16 + in_len + ind_len];
        let mut guard =
            self.fairplay.lock().map_err(|_| SignError::Unavailable(anyhow::anyhow!("FairPlay lock poisoned")))?;
        let rt = self.ensure_fairplay_locked(&mut guard)?;
        let reply = rt.iokit_call(selector, input, indirect, out_cap).map_err(SignError::Sign)?;
        let mut out = Vec::with_capacity(12 + reply.output.len() + reply.indirect.len());
        out.extend_from_slice(&reply.code.to_le_bytes());
        out.extend_from_slice(&(reply.output.len() as u32).to_le_bytes());
        out.extend_from_slice(&(reply.indirect.len() as u32).to_le_bytes());
        out.extend_from_slice(&reply.output);
        out.extend_from_slice(&reply.indirect);
        Ok(out)
    }

    fn fairplay_lskd_mach_rpc(&self, body: &[u8], receive_cap: usize) -> Result<Vec<u8>, SignError> {
        let mut guard =
            self.fairplay.lock().map_err(|_| SignError::Unavailable(anyhow::anyhow!("FairPlay lock poisoned")))?;
        let rt = self.ensure_fairplay_locked(&mut guard)?;
        rt.lskd_mach_rpc_envelope(body, receive_cap).map_err(SignError::Sign)
    }

    fn fairplay_lskd_xpc_rpc(&self, body: &[u8]) -> Result<(Vec<u8>, String), SignError> {
        let mut guard =
            self.fairplay.lock().map_err(|_| SignError::Unavailable(anyhow::anyhow!("FairPlay lock poisoned")))?;
        let rt = self.ensure_fairplay_locked(&mut guard)?;
        let reply = rt.lskd_xpc_rpc(body).map_err(SignError::Sign)?;
        let trace = rt.last_trace();
        Ok((reply, trace))
    }

    fn corefp_rpc(&self, body: &[u8]) -> Result<Vec<u8>, SignError> {
        let mut guard = self
            .corefp_helper
            .lock()
            .map_err(|_| SignError::Unavailable(anyhow::anyhow!("corefp-helper lock poisoned")))?;
        if guard.helper.is_none() {
            if let Some(reason) = &guard.degraded {
                return Err(SignError::Unavailable(anyhow::anyhow!("{reason}")));
            }
            match crate::corefp_helper::CoreFpHelper::try_new(self.home_override.as_deref()) {
                Ok(helper) => guard.helper = Some(helper),
                Err(e) => {
                    let msg = format!("{e:#}");
                    guard.degraded = Some(msg.clone());
                    return Err(SignError::Unavailable(anyhow::anyhow!(msg)));
                }
            }
        }
        guard.helper.as_mut().unwrap().dispatch_raw_frame(body).map_err(SignError::Sign)
    }

    fn corefp_prebuild(&self) {
        let Ok(mut guard) = self.corefp_helper.lock() else { return };
        if guard.helper.is_some() || guard.degraded.is_some() {
            return;
        }
        match crate::corefp_helper::CoreFpHelper::try_new(self.home_override.as_deref()) {
            Ok(helper) => {
                if let Some(path) = helper.lib_path() {
                    log(&format!("sapd: native corefp-helper ready ({})", path.display()));
                }
                guard.helper = Some(helper);
            }
            Err(e) => {
                let msg = format!("{e:#}");
                log(&format!("warning: corefp-helper unavailable: {msg}"));
                guard.degraded = Some(msg);
            }
        }
    }

    fn corefp_ready(&self) -> bool {
        self.corefp_helper.try_lock().map(|g| g.helper.as_ref().is_some_and(|h| h.is_loaded())).unwrap_or(false)
    }

    fn corefp_degraded(&self) -> Option<String> {
        self.corefp_helper.try_lock().ok().and_then(|g| g.degraded.clone())
    }

    fn corefp_lib_path(&self) -> Option<String> {
        self.corefp_helper
            .try_lock()
            .ok()
            .and_then(|g| g.helper.as_ref().and_then(|h| h.lib_path().map(|p| p.display().to_string())))
    }

    fn fairplay_reload_scinfo(&self, body: &[u8]) -> Result<usize, SignError> {
        let mut guard =
            self.fairplay.lock().map_err(|_| SignError::Unavailable(anyhow::anyhow!("FairPlay lock poisoned")))?;
        let rt = self.ensure_fairplay_locked(&mut guard)?;
        if !body.is_empty() {
            return rt.seed_from_fpauth_bytes(body).map_err(SignError::Sign);
        }
        let fpauth = crate::fairplay_rt::resolve_fpauth_path();
        if !fpauth.is_file() {
            return Ok(0);
        }
        rt.seed_from_fpauth_path(&fpauth).map_err(SignError::Sign)
    }

    fn fairplay_prebuild(&self) {
        let Ok(mut guard) = self.fairplay.lock() else { return };
        if guard.runtime.is_some() || guard.degraded.is_some() {
            return;
        }
        match FairPlayRuntime::open(self.home_override.as_deref()) {
            Ok(rt) => {
                guard.runtime = Some(rt);
                log("sapd: FairPlay Unicorn runtime ready (FairPlayIOKit + fairplayd)");
            }
            Err(e) => {
                let msg = format!("{e:#}");
                log(&format!("warning: FairPlay runtime unavailable (health-degraded): {msg}"));
                guard.degraded = Some(msg);
            }
        }
    }

    fn fairplay_ready(&self) -> bool {
        self.fairplay.try_lock().map(|g| g.runtime.is_some()).unwrap_or(false)
    }

    fn fairplay_degraded(&self) -> Option<String> {
        self.fairplay.try_lock().ok().and_then(|g| g.degraded.clone())
    }

    /// A one-line JSON health summary of the engines for `/health`.
    fn health_json(&self) -> String {
        let sap_ready = self.is_ready();
        let sap_flavor =
            self.sap_flavor().or_else(|| crate::android_sap::resolve_flavor().ok()).map(crate::engines::Flavor::as_str);
        let sap_status = match sap_flavor {
            Some(flavor) => format!("\"ready\":{sap_ready},\"flavor\":{}", json_quote(flavor)),
            None => format!("\"ready\":{sap_ready}"),
        };
        let nac_ready = self.nac_ready();
        let nac_reason = self.nac_degraded();
        let nac_status = if nac_ready {
            "\"ready\":true,\"available\":true".to_string()
        } else if let Some(reason) = nac_reason {
            format!("\"ready\":false,\"available\":false,\"reason\":{}", json_quote(&reason))
        } else {
            "\"ready\":false,\"available\":true".to_string()
        };
        let fp_ready = self.fairplay_ready();
        let fp_reason = self.fairplay_degraded();
        let fp_status = if fp_ready {
            "\"ready\":true,\"available\":true".to_string()
        } else if let Some(reason) = fp_reason {
            format!("\"ready\":false,\"available\":false,\"reason\":{}", json_quote(&reason))
        } else {
            "\"ready\":false,\"available\":true".to_string()
        };
        let corefp_ready = self.corefp_ready();
        let corefp_reason = self.corefp_degraded();
        let corefp_status = if corefp_ready {
            match self.corefp_lib_path() {
                Some(path) => format!("\"ready\":true,\"available\":true,\"lib_path\":{}", json_quote(&path)),
                None => "\"ready\":true,\"available\":true".to_string(),
            }
        } else if let Some(reason) = corefp_reason {
            format!("\"ready\":false,\"available\":false,\"reason\":{}", json_quote(&reason))
        } else {
            "\"ready\":false,\"available\":true".to_string()
        };
        format!(
            "{{\"mandatory\":true,\"sap\":{{{sap_status}}},\"nac\":{{{nac_status}}},\"fairplay\":{{{fp_status}}},\"corefp_helper\":{{{corefp_status}}}}}\n"
        )
    }

    /// On iOS, `getaddrinfo()` blocks for 60 s inside `dnssd_clientstub` if called
    /// before `mDNSResponder` is accepting connections, stalling `guard.warming`
    /// even after Wi-Fi comes up. Wait briefly for `/var/run/mDNSResponder` to
    /// accept a socket connection before starting the first warm-up attempt.
    #[cfg(target_os = "ios")]
    fn wait_for_dns_ready() {
        use std::os::unix::net::UnixStream;
        // Native takeover resolves through iKernel without mDNSResponder.
        if crate::httpc::uses_ikernel_dns() {
            return;
        }
        for _ in 0..45 {
            if UnixStream::connect("/var/run/mDNSResponder").is_ok() {
                return;
            }
            std::thread::sleep(Duration::from_secs(1));
        }
    }

    #[cfg(not(target_os = "ios"))]
    fn wait_for_dns_ready() {}

    /// The warm-up: build the signer in the background so the first real
    /// request is fast. sapd starts early, often before Wi-Fi/DNS is up, so
    /// wait for mDNSResponder on hosted iOS and retry with short backoff until Wi-Fi is ready
    /// and the SAP setup handshake succeeds.
    fn warm(service: Arc<Self>) {
        std::thread::spawn(move || {
            Self::wait_for_dns_ready();
            for attempt in 1..=90u32 {
                match service.ensure_signer_warm(WARM_WAIT_TIMEOUT) {
                    Ok(()) => {
                        let flavor = service.sap_flavor().map(crate::engines::Flavor::as_str).unwrap_or("unknown");
                        log(&format!("sapd: signer ready (flavor={flavor})"));
                        return;
                    }
                    Err(SignError::Warming) => {
                        std::thread::sleep(Duration::from_secs(1));
                    }
                    Err(SignError::Unavailable(e)) | Err(SignError::Sign(e)) => {
                        if attempt == 1 || attempt % 10 == 0 {
                            log(&format!("warning: signer warm-up attempt {attempt} failed (will retry): {e:#}"));
                        }
                        std::thread::sleep(Duration::from_secs(3));
                    }
                }
            }
            log("warning: signer warm-up exhausted retries (will retry on first request)");
        });
    }

    /// Serve until the process is stopped. The listener is bound to the
    /// loopback address; each accepted connection runs on its own thread so
    /// `/healthz` and concurrent `/sign` clients do not stall behind one
    /// connection's read/handshake.
    pub fn serve(self) -> crate::Result<()> {
        let listener = TcpListener::bind(LISTEN_ADDR).context("bind 127.0.0.1:8099")?;
        log(&format!("sapd: listening on {LISTEN_ADDR}"));
        log("sapd: mandatory signer active (SAP/Mescal + Absinthe/NAC)");
        let service = Arc::new(self);
        Self::warm(Arc::clone(&service));
        // Build the NAC engine in the background too; a missing AOSKit slice
        // health-degrades NAC without affecting SAP or the way back to One UI.
        let nac_service = Arc::clone(&service);
        std::thread::spawn(move || nac_service.nac_prebuild());
        let fp_service = Arc::clone(&service);
        std::thread::spawn(move || fp_service.fairplay_prebuild());
        let corefp_service = Arc::clone(&service);
        std::thread::spawn(move || corefp_service.corefp_prebuild());
        for stream in listener.incoming() {
            match stream {
                Ok(stream) => {
                    let svc = Arc::clone(&service);
                    std::thread::spawn(move || {
                        let _ = svc.handle(stream);
                    });
                }
                Err(e) => log(&format!("sapd: accept error: {e}")),
            }
        }
        Ok(())
    }

    fn handle(&self, mut stream: TcpStream) -> crate::Result<()> {
        stream.set_read_timeout(Some(std::time::Duration::from_secs(60)))?;
        let mut request = Vec::new();
        let mut buf = [0u8; 4096];
        // Read until the headers end; then the Content-Length body.
        let header_end = loop {
            let n = stream.read(&mut buf)?;
            if n == 0 {
                return Ok(());
            }
            request.extend_from_slice(&buf[..n]);
            if let Some(pos) = find_header_end(&request) {
                break pos;
            }
            if request.len() > 1 << 20 {
                return self.respond(&mut stream, 431, b"Request too large");
            }
        };

        let head = String::from_utf8_lossy(&request[..header_end]).into_owned();
        let mut lines = head.lines();
        let request_line = lines.next().unwrap_or("").to_string();
        let mut content_length = 0usize;
        let mut fairplay_recv_cap = 0usize;
        for line in lines {
            if let Some((k, v)) = line.split_once(':') {
                if k.eq_ignore_ascii_case("content-length") {
                    content_length = v.trim().parse().unwrap_or(0);
                } else if k.eq_ignore_ascii_case("x-fairplay-recv-size") {
                    fairplay_recv_cap = v.trim().parse::<usize>().unwrap_or(0).min(MAX_BODY);
                }
            }
        }
        let mut parts = request_line.split_whitespace();
        let method = parts.next().unwrap_or("").to_string();
        let path = parts.next().unwrap_or("").to_string();
        let max_body = if path == "/corefp/rpc" { MAX_COREFP_BODY } else { MAX_BODY };
        if content_length > max_body {
            return self.respond(&mut stream, 413, b"Body too large");
        }
        // Read the body (headers are followed by \r\n\r\n).
        let body_start = header_end + 4;
        while request.len() < body_start + content_length {
            let n = stream.read(&mut buf)?;
            if n == 0 {
                break;
            }
            request.extend_from_slice(&buf[..n]);
        }
        let body = &request[body_start..(body_start + content_length).min(request.len())];

        match (method.as_str(), path.as_str()) {
            ("POST", "/sign") => match self.sign(body) {
                Ok(sig) => {
                    log(&format!("sign({} bytes) -> signature {} bytes", body.len(), sig.len()));
                    self.respond_bytes(&mut stream, 200, "application/octet-stream", &sig)
                }
                Err(SignError::Warming) => {
                    log(&format!("sign({} bytes) deferred: signer warming up", body.len()));
                    self.respond(&mut stream, 503, b"signer warming up\n")
                }
                Err(SignError::Unavailable(e)) => {
                    log(&format!("sign({} bytes) unavailable: {e:#}", body.len()));
                    self.respond(&mut stream, 503, format!("{e:#}").as_bytes())
                }
                Err(SignError::Sign(e)) => {
                    log(&format!("sign({} bytes) failed: {e:#}", body.len()));
                    self.respond(&mut stream, 500, format!("{e:#}").as_bytes())
                }
            },
            ("POST", "/nac/sign" | "/absinthe-sign" | "/absinthe") => match self.nac_sign(body) {
                Ok(sig) => {
                    log(&format!("nac-sign({} bytes) -> signature {} bytes", body.len(), sig.len()));
                    self.respond_bytes(&mut stream, 200, "application/octet-stream", &sig)
                }
                Err(SignError::Warming) => {
                    log(&format!("nac-sign({} bytes) deferred: engine warming up", body.len()));
                    self.respond(&mut stream, 503, b"NAC engine warming up\n")
                }
                Err(SignError::Unavailable(e)) => {
                    log(&format!("nac-sign({} bytes) unavailable: {e:#}", body.len()));
                    self.respond(&mut stream, 503, format!("{e:#}").as_bytes())
                }
                Err(SignError::Sign(e)) => {
                    log(&format!("nac-sign({} bytes) failed: {e:#}", body.len()));
                    self.respond(&mut stream, 500, format!("{e:#}").as_bytes())
                }
            },
            ("POST", "/fairplay/mach") => {
                let recv_cap = fairplay_recv_cap.max(body.len()).max(8192);
                let req_id = if body.len() >= 36 && &body[..4] == b"FPME" {
                    u32::from_le_bytes(body[32..36].try_into().unwrap_or([0; 4]))
                } else if body.len() >= 24 {
                    u32::from_le_bytes(body[20..24].try_into().unwrap_or([0; 4]))
                } else {
                    0
                };
                match self.fairplay_mach_rpc(body, recv_cap) {
                    Ok(reply) => {
                        let (rep_id, rep_rc, rep_ools) = if reply.len() >= 48 && &reply[..4] == b"FPME" {
                            let ools = u32::from_le_bytes(reply[8..12].try_into().unwrap_or([0; 4]));
                            let id = u32::from_le_bytes(reply[32..36].try_into().unwrap_or([0; 4]));
                            let rc = i32::from_le_bytes(reply[44..48].try_into().unwrap_or([0; 4]));
                            (id, rc, ools)
                        } else if reply.len() >= 36 {
                            let id = u32::from_le_bytes(reply[20..24].try_into().unwrap_or([0; 4]));
                            let rc = i32::from_le_bytes(reply[32..36].try_into().unwrap_or([0; 4]));
                            (id, rc, 0)
                        } else {
                            (0, 0, 0)
                        };
                        if rep_rc != 0 && body.len() >= 36 && &body[..4] == b"FPME" {
                            let msz = u32::from_le_bytes(body[4..8].try_into().unwrap_or([0; 4]));
                            let in_ools = u32::from_le_bytes(body[8..12].try_into().unwrap_or([0; 4]));
                            let lport = u32::from_le_bytes(body[24..28].try_into().unwrap_or([0; 4]));
                            log(&format!(
                                "fairplay-mach({}B id={req_id} lport={lport:#x} msz={msz} in_ools={in_ools}) -> rep={}B id={rep_id} rc={rep_rc} ools={rep_ools}",
                                body.len(),
                                reply.len()
                            ));
                        } else {
                            log(&format!(
                                "fairplay-mach({}B id={req_id}) -> rep={}B id={rep_id} rc={rep_rc} ools={rep_ools}",
                                body.len(),
                                reply.len()
                            ));
                        }
                        self.respond_bytes(&mut stream, 200, "application/octet-stream", &reply)
                    }
                    Err(SignError::Warming) => self.respond(&mut stream, 503, b"FairPlay runtime warming up\n"),
                    Err(SignError::Unavailable(e)) => self.respond(&mut stream, 503, format!("{e:#}").as_bytes()),
                    Err(SignError::Sign(e)) => {
                        log(&format!("fairplay-mach({}B id={req_id}) failed: {e:#}", body.len()));
                        self.respond(&mut stream, 500, format!("{e:#}").as_bytes())
                    }
                }
            }
            ("POST", "/fairplay/xpc") => {
                let req_summary = summarize_fpxe(body);
                match self.fairplay_xpc_rpc(body) {
                    Ok((reply, trace)) => {
                        let rep_summary = summarize_fpxe(&reply);
                        if trace.is_empty() {
                            log(&format!(
                                "fairplay-xpc({}B {req_summary}) -> rep={}B {rep_summary}",
                                body.len(),
                                reply.len()
                            ));
                        } else {
                            log(&format!(
                                "fairplay-xpc({}B {req_summary}) -> rep={}B {rep_summary} [{trace}]",
                                body.len(),
                                reply.len()
                            ));
                        }
                        self.respond_bytes(&mut stream, 200, "application/octet-stream", &reply)
                    }
                    Err(SignError::Warming) => self.respond(&mut stream, 503, b"FairPlay runtime warming up\n"),
                    Err(SignError::Unavailable(e)) => self.respond(&mut stream, 503, format!("{e:#}").as_bytes()),
                    Err(SignError::Sign(e)) => {
                        log(&format!("fairplay-xpc({}B {req_summary}) failed: {e:#}", body.len()));
                        self.respond(&mut stream, 500, format!("{e:#}").as_bytes())
                    }
                }
            }
            ("POST", "/fairplay/iokit") => match self.fairplay_iokit_rpc(body) {
                Ok(reply) => {
                    log(&format!("fairplay-iokit({} bytes) -> reply {} bytes", body.len(), reply.len()));
                    self.respond_bytes(&mut stream, 200, "application/octet-stream", &reply)
                }
                Err(SignError::Warming) => self.respond(&mut stream, 503, b"FairPlay runtime warming up\n"),
                Err(SignError::Unavailable(e)) => self.respond(&mut stream, 503, format!("{e:#}").as_bytes()),
                Err(SignError::Sign(e)) => {
                    log(&format!("fairplay-iokit({} bytes) failed: {e:#}", body.len()));
                    self.respond(&mut stream, 500, format!("{e:#}").as_bytes())
                }
            },
            ("POST", "/fairplay/lskd-mach") => {
                let recv_cap = 16384usize;
                let req_id = if body.len() >= 36 && &body[..4] == b"FPME" {
                    u32::from_le_bytes(body[32..36].try_into().unwrap_or([0; 4]))
                } else {
                    0
                };
                match self.fairplay_lskd_mach_rpc(body, recv_cap) {
                    Ok(reply) => {
                        let (rep_id, rep_rc, rep_ools) = if reply.len() >= 48 && &reply[..4] == b"FPME" {
                            let ools = u32::from_le_bytes(reply[8..12].try_into().unwrap_or([0; 4]));
                            let id = u32::from_le_bytes(reply[32..36].try_into().unwrap_or([0; 4]));
                            let rc = i32::from_le_bytes(reply[44..48].try_into().unwrap_or([0; 4]));
                            (id, rc, ools)
                        } else {
                            (0, 0, 0)
                        };
                        log(&format!(
                            "lskd-mach({}B id={req_id}) -> rep={}B id={rep_id} rc={rep_rc} ools={rep_ools}",
                            body.len(),
                            reply.len()
                        ));
                        self.respond_bytes(&mut stream, 200, "application/octet-stream", &reply)
                    }
                    Err(SignError::Warming) => self.respond(&mut stream, 503, b"FairPlay runtime warming up\n"),
                    Err(SignError::Unavailable(e)) => self.respond(&mut stream, 503, format!("{e:#}").as_bytes()),
                    Err(SignError::Sign(e)) => {
                        log(&format!("lskd-mach({}B id={req_id}) failed: {e:#}", body.len()));
                        self.respond(&mut stream, 500, format!("{e:#}").as_bytes())
                    }
                }
            }
            ("POST", "/fairplay/lskd-xpc") => {
                let req_summary = summarize_fpxe(body);
                match self.fairplay_lskd_xpc_rpc(body) {
                    Ok((reply, trace)) => {
                        let rep_summary = summarize_fpxe(&reply);
                        if trace.is_empty() {
                            log(&format!(
                                "lskd-xpc({}B {req_summary}) -> rep={}B {rep_summary}",
                                body.len(),
                                reply.len()
                            ));
                        } else {
                            log(&format!(
                                "lskd-xpc({}B {req_summary}) -> rep={}B {rep_summary} [{trace}]",
                                body.len(),
                                reply.len()
                            ));
                        }
                        self.respond_bytes(&mut stream, 200, "application/octet-stream", &reply)
                    }
                    Err(SignError::Warming) => self.respond(&mut stream, 503, b"FairPlay runtime warming up\n"),
                    Err(SignError::Unavailable(e)) => self.respond(&mut stream, 503, format!("{e:#}").as_bytes()),
                    Err(SignError::Sign(e)) => {
                        log(&format!("lskd-xpc({}B {req_summary}) failed: {e:#}", body.len()));
                        self.respond(&mut stream, 500, format!("{e:#}").as_bytes())
                    }
                }
            }
            ("POST", "/corefp/rpc") => match self.corefp_rpc(body) {
                Ok(reply) => self.respond_bytes(&mut stream, 200, "application/octet-stream", &reply),
                Err(SignError::Warming) => self.respond(&mut stream, 503, b"corefp-helper warming up\n"),
                Err(SignError::Unavailable(e)) => self.respond(&mut stream, 503, format!("{e:#}").as_bytes()),
                Err(SignError::Sign(e)) => {
                    log(&format!("corefp-rpc({}B) failed: {e:#}", body.len()));
                    self.respond(&mut stream, 500, format!("{e:#}").as_bytes())
                }
            },
            ("POST", "/fairplay/reload-scinfo") => match self.fairplay_reload_scinfo(body) {
                Ok(n) => {
                    log(&format!("fairplay-reload-scinfo: seeded {n} SC Info file(s)"));
                    self.respond_bytes(&mut stream, 200, "application/json", format!("{{\"seeded\":{n}}}").as_bytes())
                }
                Err(SignError::Warming) => self.respond(&mut stream, 503, b"FairPlay runtime warming up\n"),
                Err(SignError::Unavailable(e)) => self.respond(&mut stream, 503, format!("{e:#}").as_bytes()),
                Err(SignError::Sign(e)) => {
                    log(&format!("fairplay-reload-scinfo failed: {e:#}"));
                    self.respond(&mut stream, 500, format!("{e:#}").as_bytes())
                }
            },
            ("GET", "/fairplay/readyz") => {
                if self.fairplay_ready() {
                    self.respond(&mut stream, 200, b"ok\n")
                } else {
                    self.respond(&mut stream, 503, b"warming\n")
                }
            }
            ("GET", "/corefp/readyz") => {
                if self.corefp_ready() {
                    self.respond(&mut stream, 200, b"ok\n")
                } else {
                    self.respond(&mut stream, 503, b"warming\n")
                }
            }
            ("POST", "/note") => {
                log(&format!("note: {}", note_line(body)));
                self.respond(&mut stream, 200, b"ok\n")
            }
            ("GET", "/identity") => match crate::nac::machine_json(None) {
                Some(json) => self.respond_bytes(&mut stream, 200, "application/json", json.as_bytes()),
                None => self.respond(&mut stream, 404, b"not provisioned\n"),
            },
            ("GET", "/healthz") => self.respond(&mut stream, 200, b"ok\n"),
            ("GET", "/nac/healthz" | "/absinthe-healthz") => self.respond(&mut stream, 200, b"ok\n"),
            ("GET", "/health") => {
                self.respond_bytes(&mut stream, 200, "application/json", self.health_json().as_bytes())
            }
            ("GET", "/readyz") => {
                if self.is_ready() {
                    self.respond(&mut stream, 200, b"ok\n")
                } else {
                    self.respond(&mut stream, 503, b"warming\n")
                }
            }
            ("GET", "/nac/readyz") => {
                if self.nac_ready() {
                    self.respond(&mut stream, 200, b"ok\n")
                } else {
                    self.respond(&mut stream, 503, b"warming\n")
                }
            }
            _ => self.respond(&mut stream, 404, b"not found"),
        }
    }

    fn respond(&self, stream: &mut TcpStream, status: u16, body: &[u8]) -> crate::Result<()> {
        self.respond_bytes(stream, status, "text/plain", body)
    }

    fn respond_bytes(&self, stream: &mut TcpStream, status: u16, content_type: &str, body: &[u8]) -> crate::Result<()> {
        let reason = status_reason(status);
        let head = format!(
            "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        );
        stream.write_all(head.as_bytes())?;
        stream.write_all(body)?;
        stream.flush()?;
        Ok(())
    }
}

/// Quote a string as a JSON value (escapes `"`, `\\` and control characters).
/// Enough for the short error reasons `/health` carries.
fn json_quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn status_reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        404 => "Not Found",
        413 => "Payload Too Large",
        431 => "Request Header Fields Too Large",
        500 => "Internal Server Error",
        503 => "Service Unavailable",
        _ => "Error",
    }
}

/// A note from another process as one log line: printable ASCII only, so it cannot forge a line of its own.
fn note_line(body: &[u8]) -> String {
    body.iter().take(MAX_NOTE).map(|&b| if (0x20..0x7f).contains(&b) { char::from(b) } else { '?' }).collect()
}

fn find_header_end(request: &[u8]) -> Option<usize> {
    request.windows(4).position(|w| w == b"\r\n\r\n")
}

/// The one log line format the boot evidence greps for.
///
/// `eprintln!` reaches the service manager's per-service file
/// (`/private/var/oneios/log/sapd.log`), which no `oneios-tool phone` command can read. On the phone
/// the line is also mirrored to the kernel console (`/dev/console`), so it surfaces in
/// `oneios-tool phone log` / `xnuhost.log` as a `guest ...` line (the same path the guest's own serial
/// output takes). Best-effort: a missing or unwritable console never blocks a sign. The console handle
/// is opened once and cached. See docs/sapd.md, "Reading sapd's output".
pub fn log(line: &str) {
    eprintln!("{line}");
    #[cfg(target_os = "ios")]
    console_mirror(line);
}

/// Append one line to the kernel console, best-effort. iOS only; the host build logs to stderr alone.
#[cfg(target_os = "ios")]
fn console_mirror(line: &str) {
    use std::fs::OpenOptions;
    use std::io::Write;
    use std::sync::{Mutex, OnceLock};
    static CONSOLE: OnceLock<Option<Mutex<std::fs::File>>> = OnceLock::new();
    let console = CONSOLE.get_or_init(|| OpenOptions::new().write(true).open("/dev/console").ok().map(Mutex::new));
    if let Some(console) = console {
        if let Ok(mut file) = console.lock() {
            let _ = writeln!(file, "{line}");
        }
    }
}

/// Concisely summarizes an `"FPXE"` FairPlay XPC dictionary envelope for logging
/// without exposing opaque payload bytes (e.g. `keys=2 status=0 data=352B`).
fn summarize_fpxe(env: &[u8]) -> String {
    if env.len() < 8 || &env[..4] != b"FPXE" {
        return "keys=0".to_owned();
    }
    let count = u32::from_le_bytes(env[4..8].try_into().unwrap_or([0; 4]));
    let mut parts = vec![format!("keys={count}")];
    let mut pos = 8usize;
    for _ in 0..count.min(16) {
        if pos + 7 > env.len() {
            break;
        }
        let tag = env[pos];
        let klen = u16::from_le_bytes([env[pos + 1], env[pos + 2]]) as usize;
        let vlen = u32::from_le_bytes(env[pos + 3..pos + 7].try_into().unwrap_or([0; 4])) as usize;
        pos += 7;
        if klen == 0 || pos + klen + vlen > env.len() {
            break;
        }
        let key = std::str::from_utf8(&env[pos..pos + klen]).unwrap_or("?");
        pos += klen;
        let val = &env[pos..pos + vlen];
        pos += vlen;
        match tag {
            1 if key == "data" && vlen >= 16 => {
                let w0 = u32::from_le_bytes(val[0..4].try_into().unwrap_or([0; 4]));
                let w1 = i32::from_le_bytes(val[4..8].try_into().unwrap_or([0; 4]));
                let w2 = i32::from_le_bytes(val[8..12].try_into().unwrap_or([0; 4]));
                let w3 = i32::from_le_bytes(val[12..16].try_into().unwrap_or([0; 4]));
                parts.push(format!("{key}={vlen}B[{w0:#x},{w1},{w2},{w3}]"));
            }
            1 => parts.push(format!("{key}={vlen}B")),
            2 if vlen == 8 => {
                let n = i64::from_le_bytes(val.try_into().unwrap_or([0; 8]));
                parts.push(format!("{key}={n}"));
            }
            3 if vlen == 8 => {
                let n = u64::from_le_bytes(val.try_into().unwrap_or([0; 8]));
                parts.push(format!("{key}={n}"));
            }
            4 if vlen == 1 => parts.push(format!("{key}={}", val[0] != 0)),
            5 => parts.push(format!("{key}=str({vlen}B)")),
            _ => parts.push(format!("{key}=tag{tag}({vlen}B)")),
        }
    }
    parts.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summarize_fpxe_reports_status_and_data_lengths() {
        let mut buf = Vec::new();
        buf.extend_from_slice(b"FPXE");
        buf.extend_from_slice(&2u32.to_le_bytes());
        // status = -42003 (i64)
        buf.push(2);
        buf.extend_from_slice(&6u16.to_le_bytes());
        buf.extend_from_slice(&8u32.to_le_bytes());
        buf.extend_from_slice(b"status");
        buf.extend_from_slice(&(-42003i64).to_le_bytes());
        // data = 352 bytes
        buf.push(1);
        buf.extend_from_slice(&4u16.to_le_bytes());
        buf.extend_from_slice(&352u32.to_le_bytes());
        buf.extend_from_slice(b"data");
        buf.extend_from_slice(&vec![0u8; 352]);
        assert_eq!(summarize_fpxe(&buf), "keys=2 status=-42003 data=352B[0x0,0,0,0]");
        assert_eq!(summarize_fpxe(b"bad"), "keys=0");
    }

    #[test]
    fn header_end_found() {
        let req = b"POST /sign HTTP/1.1\r\nContent-Length: 3\r\n\r\nabc";
        assert_eq!(find_header_end(req), Some(38));
        assert_eq!(find_header_end(b"no end here"), None);
    }

    #[test]
    fn note_stays_one_short_line() {
        assert_eq!(
            note_line(b"store sign-in: HTTP 200\nsapd: signer ready"),
            "store sign-in: HTTP 200?sapd: signer ready"
        );
        assert_eq!(note_line(&[b'a'; MAX_NOTE + 1]).len(), MAX_NOTE);
    }

    #[test]
    fn loopback_constant() {
        assert!(LISTEN_ADDR.starts_with("127.0.0.1:"));
    }

    #[test]
    fn status_reasons_cover_503() {
        assert_eq!(status_reason(200), "OK");
        assert_eq!(status_reason(503), "Service Unavailable");
        assert_eq!(status_reason(500), "Internal Server Error");
    }

    #[test]
    fn health_json_reports_sap_flavor() {
        let svc = Service::new(Config::oneios(), None);
        let json = svc.health_json();
        assert!(json.contains("\"mandatory\":true"), "{json}");
        assert!(json.contains("\"sap\":{\"ready\":false"), "{json}");
        assert!(json.contains("\"nac\":{"), "{json}");
        assert!(json.contains("\"fairplay\":{\"ready\":false"), "{json}");
        assert!(json.contains("\"corefp_helper\":{\"ready\":false"), "{json}");
    }

    #[test]
    fn warming_waiters_time_out_and_wake_without_blocking_readiness() {
        let invalid = Config { version: 210, ..Config::oneios() };
        let svc = Arc::new(Service::new(invalid, None));
        assert!(!svc.is_ready());
        {
            let mut g = svc.state.lock().unwrap();
            g.warming = true;
        }
        // State lock is NOT held while warming, so readiness checks return immediately.
        assert!(!svc.is_ready());

        // While warming continues past the wait deadline, callers get Warming (HTTP 503).
        assert!(matches!(svc.ensure_signer_warm(Duration::from_millis(20)), Err(SignError::Warming)));

        // When warming completes with failure, waiting callers wake and receive Unavailable.
        let svc_waker = Arc::clone(&svc);
        let waker = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(25));
            let mut g = svc_waker.state.lock().unwrap();
            g.warming = false;
            svc_waker.ready.notify_all();
        });
        let res = svc.ensure_signer_warm(Duration::from_secs(2));
        waker.join().unwrap();
        assert!(matches!(res, Err(SignError::Unavailable(_))));
    }
}
