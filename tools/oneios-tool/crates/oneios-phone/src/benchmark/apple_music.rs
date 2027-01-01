// SPDX-License-Identifier: MIT
//! Fast automated Apple Music Radio & stream playback check (`oneios-tool phone benchmark apple-music`).
//!
//! Optimized for rapid fix-and-verify cycles on a live iKernel session:
//! - checks `sapd /health` (`sap`, `nac`, `fairplay`),
//! - records byte offsets in `oneios-sapd.log`, `xnuhost.log`, and the MusicBridge plaintext diagnostic log
//!   (`oneios-music-bridge.log` inside Music.app's data container) plus the phone's UTC clock,
//! - optionally dismisses an "Unable to Play" dialog and injects a single tap (Radio station or Play),
//! - transfers ONLY `.tracev3` files modified during the run window and decodes only Music/FairPlay/DRM/audio
//!   processes since `since_utc` (auto-using the local `dyld_shared_cache_arm64e` when present),
//! - captures a direct GPU framebuffer snapshot (`snapshot::run`, never `--photos`),
//! - runs the pure-Rust classifier (`classify_apple_music`) for both live runs and `--analyze DIR`.
//!
//! MusicBridge errors remain useful when unified-log strings are unavailable. Playback requires both a Music
//! playing state and a speaker report with played frames and a nonzero guest PCM peak in the capture window.

use super::mic::parse_xy;
use crate::{
    adb::{Adb, STAGE},
    pulllog, session, snapshot,
};
use anyhow::{bail, ensure, Context, Result};
use std::{
    collections::BTreeMap,
    fmt::Write as _,
    fs::{self, DirBuilder, OpenOptions},
    io::Write as _,
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::{Path, PathBuf},
    sync::LazyLock,
    time::Instant,
};

const SAPD_LOG_REL: &str = "ikernel-root/private/var/tmp/oneios-sapd.log";
const DEFAULT_DYLD_CACHE: &str = "out/private/visible-test/log-formats/dyld_shared_cache_arm64e";

#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub enum Mode {
    /// Tap a Radio tile (top left by default). Check the current grid before selecting a station.
    Radio,
    /// Tap the mini-player / stream Play button (`79,88.5` default) and verify stream DRM + playback.
    Stream,
    /// Do not inject a tap; inspect the current Music/FairPlay/lskd/audio state over the wait window.
    Observe,
}

#[derive(clap::Args, Debug, Clone)]
pub struct Args {
    /// Output directory for a live run (created privately with mode 0700).
    #[arg(value_name = "OUT_DIR", required_unless_present = "analyze", conflicts_with = "analyze")]
    pub out: Option<PathBuf>,
    /// Analyze a saved directory containing `ioslog.txt`, `sapd.log`, `xnuhost.log`, `bridge.log`, and
    /// `sapd-health.json` offline.
    #[arg(long, value_name = "DIR")]
    pub analyze: Option<PathBuf>,
    /// Workload mode: `radio`, `stream`, or `observe`.
    #[arg(long, value_enum, default_value = "radio")]
    pub mode: Mode,
    /// Override tap coordinate `X,Y` in 1..99 percent (default: `18,19` for radio, `79,88.5` for stream).
    #[arg(long, value_name = "X,Y", value_parser = parse_xy)]
    pub tap_xy: Option<(f64, f64)>,
    /// Tap OK (`50,55.5`) first to dismiss an existing "Unable to Play" alert before tapping the target.
    #[arg(long)]
    pub dismiss_alert: bool,
    /// Capture window in seconds. The speaker reports every 10 seconds or on stop.
    #[arg(long, default_value_t = 12, value_parser = clap::value_parser!(u64).range(1..=30))]
    pub wait_secs: u64,
    /// Local `dyld_shared_cache_arm64e` path for string recovery (auto-detected if omitted).
    #[arg(long, value_name = "MAIN")]
    pub dyld_cache: Option<PathBuf>,
    /// Skip capturing the direct GPU screenshot.
    #[arg(long)]
    pub no_screenshots: bool,
    /// Emit structured JSON instead of plain text.
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckResult {
    pub id: &'static str,
    pub title: &'static str,
    pub passed: bool,
    pub detail: String,
    pub evidence: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct Verdict {
    pub mode: Mode,
    pub passed: bool,
    pub blocking_stage: Option<String>,
    pub checks: Vec<CheckResult>,
    pub fairplay_mig_counts: BTreeMap<String, usize>,
    pub lskd_sigill_count: usize,
    pub elapsed_ms: Option<u64>,
}

fn write_private(path: &Path, data: &[u8]) -> Result<()> {
    let mut f = OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(path)?;
    f.write_all(data)?;
    Ok(())
}

fn auto_dyld_cache(explicit: Option<&Path>) -> Option<PathBuf> {
    if let Some(p) = explicit {
        return Some(p.to_path_buf());
    }
    let candidate = PathBuf::from(DEFAULT_DYLD_CACHE);
    candidate.is_file().then_some(candidate)
}

/// Phone state captured once, before the workload: the session pid, the three logs' pre-run byte offsets, the
/// phone's UTC clock and `sapd /health`. The MusicBridge log path is dynamic (Music.app's data container UUID), so
/// it is resolved on-device under UUID-named containers. An empty path means no log exists yet.
struct PreState {
    session_pid: String,
    sapd_off: u64,
    xnu_off: u64,
    since_utc: String,
    since_epoch: u64,
    health: String,
    bridge_path: String,
    bridge_off: u64,
}

fn snapshot_pre_state(adb: &Adb, sapd_path: &str, xnu_path: &str) -> Result<PreState> {
    let bridge_find = crate::log::music_bridge_find_cmd();
    let cmd = format!(
        "pid=$(cat {STAGE}/session/xnuhost.pid 2>/dev/null || true); \
         sapd_sz=$(stat -c %s {sapd_path} 2>/dev/null || echo 0); \
         xnu_sz=$(stat -c %s {xnu_path} 2>/dev/null || echo 0); \
         clk=$(date -u '+%s %Y-%m-%dT%H:%M:%SZ'); \
         health=$(printf 'GET /health HTTP/1.0\\r\\nHost: 127.0.0.1\\r\\n\\r\\n' | toybox nc 127.0.0.1 8099 2>/dev/null | tail -n 1); \
         bridge=$({bridge_find}); \
         bridge_sz=0; if [ -n \"$bridge\" ]; then bridge_sz=$(stat -c %s \"$bridge\") || exit 1; fi; \
         printf '%s\\n%s\\n%s\\n%s\\n%s\\n%s\\n%s\\n' \"$pid\" \"$sapd_sz\" \"$xnu_sz\" \"$clk\" \"$health\" \"$bridge\" \"$bridge_sz\""
    );
    let raw = adb.root_ok(&cmd, "snapshotting phone clock, log offsets, bridge log, and sapd health")?;
    let mut lines = raw.lines();
    let session_pid = lines.next().unwrap_or_default().trim().to_owned();
    let sapd_off = lines.next().and_then(|s| s.trim().parse::<u64>().ok()).unwrap_or(0);
    let xnu_off = lines.next().and_then(|s| s.trim().parse::<u64>().ok()).unwrap_or(0);
    let clk = lines.next().unwrap_or_default();
    let mut clk_parts = clk.split_whitespace();
    let since_epoch: u64 = clk_parts.next().context("missing phone epoch")?.parse().context("invalid phone epoch")?;
    let since_utc = clk_parts.next().context("missing phone UTC time")?.to_owned();
    let health = lines.next().unwrap_or_default().trim().to_owned();
    let bridge_path = lines.next().context("missing MusicBridge path field")?.to_owned();
    ensure!(bridge_path.is_empty() || crate::log::valid_music_bridge_path(&bridge_path), "unexpected MusicBridge path");
    let bridge_off =
        lines.next().context("missing MusicBridge offset")?.parse().context("invalid MusicBridge offset")?;
    ensure!(lines.next().is_none(), "unexpected extra fields in Music benchmark preflight");
    Ok(PreState { session_pid, sapd_off, xnu_off, since_utc, since_epoch, health, bridge_path, bridge_off })
}

fn remote_tail_from(adb: &Adb, abs_path: &str, offset: u64) -> String {
    let start = offset.saturating_add(1);
    adb.root_ok(&format!("tail -c +{start} {abs_path} 2>/dev/null || true"), "reading new log bytes")
        .unwrap_or_default()
}

/// Request errors can explain a failed run even when ioslog has no decoded messages.
#[derive(Default)]
struct BridgeSignals {
    /// `ICRadioGetTracksRequest(<id>) FAILED err=<domain>/<code>(...)`: (surfaced `DOMAIN CODE`, full line).
    radio_fail: Option<(String, String)>,
    /// A later successful callback must not hide a station that returned no tracks.
    radio_tracks: Option<(usize, String)>,
    /// Playback-blocking lines: `ICURLResponse ... http=<non-200>`, `Unable to Play`, lease prevention.
    playback_errors: Vec<String>,
}

/// Read domain/code pairs only. Localized descriptions may contain spaces and other punctuation.
fn radio_error_pair(field: &str) -> Option<String> {
    let (domain, code) = field.split_once('/')?;
    if domain.is_empty() || domain == "-" || !domain.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b)) {
        return None;
    }
    let code = code.split(['(', ' ']).next()?.parse::<i64>().ok()?;
    Some(format!("{domain} {code}"))
}

/// Parse the `[bridge]` lines of the MusicBridge log delta.
fn parse_bridge(bridge_delta: &str) -> BridgeSignals {
    let mut sig = BridgeSignals::default();
    for line in bridge_delta.lines() {
        let t = line.trim();
        if !t.contains("[bridge]") {
            continue;
        }
        if let Some((_, request)) = t.split_once("[bridge] ICRadioGetTracksRequest(") {
            if let Some((_, fields)) = request.split_once(") FAILED ") {
                let mut chain = Vec::new();
                if let Some(code) = fields.strip_prefix("err=").and_then(radio_error_pair) {
                    chain.push(code);
                }
                // Read the final fields so text inside the error description cannot supply the cause.
                if let Some((before, second)) = fields.rsplit_once(" u2=") {
                    if let Some((_, first)) = before.rsplit_once(" u1=") {
                        chain.extend([first, second].into_iter().filter_map(radio_error_pair));
                    }
                }
                let detail = if chain.is_empty() { "unknown error".to_owned() } else { chain.join(" -> ") };
                sig.radio_fail = Some((detail, t.to_owned()));
            } else if let Some((_, count)) = request.split_once(") OK tracks=") {
                if let Ok(n) = count.parse() {
                    if !matches!(sig.radio_tracks, Some((0, _))) {
                        sig.radio_tracks = Some((n, t.to_owned()));
                    }
                }
            }
        }
        if t.contains("ICURLResponse") {
            let http = t
                .split("http=")
                .nth(1)
                .and_then(|s| s.split(|c: char| !c.is_ascii_digit()).find(|p| !p.is_empty()))
                .and_then(|s| s.parse::<u32>().ok());
            if let Some(code) = http {
                if code != 200 {
                    sig.playback_errors.push(t.to_owned());
                }
            }
        }
        if t.contains("Unable to Play") || t.contains("Lease prevention") {
            sig.playback_errors.push(t.to_owned());
        }
    }
    sig
}

/// Accept the decoded log's timestamp or a bare Music[pid] record. A reference to Music in another
/// process's message must never establish playback or close an earlier queue cancellation.
fn music_record(line: &str) -> Option<(u32, &str)> {
    let (timestamp, record) = line.trim_start().split_once("Music[")?;
    if !timestamp.is_empty()
        && (!timestamp.ends_with(' ') || !timestamp.bytes().all(|b| b.is_ascii_digit() || b"-.: TZ+".contains(&b)))
    {
        return None;
    }
    let (pid, message) = record.split_once("] ")?;
    if !pid.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let pid = pid.parse::<u32>().ok().filter(|&pid| pid != 0)?;
    Some((pid, message))
}

/// Music logs the same reset in Playback and PlaybackEvents. Match the complete cancellation so that
/// an accompanying failure, an unknown reason, or an unrelated code 8 still fails the run.
fn queue_replaced(message: &str) -> bool {
    static RESET: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(concat!(
            r"^(?:(?:Default |Error )?(?:Error Domain=)?|",
            r"Default \[com\.apple\.amp\.mediaplaybackcore:Playback\] \[PL:[a-zA-Z0-9]+\] ",
            r"TRANSITION: Reset transition with reason: Error Domain=|",
            r"Default \[com\.apple\.amp\.mediaplaybackcore:PlaybackEvents\] \|[0-9:. +\-]+ ",
            r"mus:[a-zA-Z0-9]+ [0-9]+ [^a-zA-Z0-9]*reason: reset \[error: Error Domain=)",
            r#"MPCEnginePlayerError Code=8 "(Queue [a-zA-Z0-9_-]+ has been cancelled \[Queue replaced\])""#,
            r"(?: UserInfo=\{NSDebugDescription=([^}]+)\})?(?: \[nil\]|\])?$",
        ))
        .unwrap()
    });
    RESET.captures(message).is_some_and(|c| c.get(2).is_none_or(|debug| debug.as_str() == &c[1]))
}

/// Only Music's actual state counts. Loading with playing:true and a requested rate of 1 are both pre-roll.
fn music_playing(line: &str) -> Option<bool> {
    let state = if let Some((_, change)) = line.split_once("PlayerController state did change:") {
        change.split_once("->")?.1
    } else if let Some((_, state)) = line.split_once("playbackState=") {
        state
    } else {
        line.split_once("Enter state:")?.1
    };
    let token = state.trim_start().split(|c: char| !c.is_ascii_alphanumeric()).next()?;
    match token {
        "playing" | "Playing" | "PlayingState" => Some(true),
        "" => None,
        _ => Some(false),
    }
}

/// The AAudio helper reports cumulative played frames and an interval peak. An open route, a running
/// microphone, dropped frames and a silence-only interval are all insufficient.
fn speaker_output(line: &str) -> bool {
    let Some((_, report)) = line.split_once("oneios-audio: speaker ") else { return false };
    let Some((kind, stats)) = report.split_once(": ") else { return false };
    if !matches!(kind, "running" | "stopped" | "stopped by the guest") {
        return false;
    }
    let Some((_, counts)) = stats.split_once(" frames in, ") else { return false };
    let Some((played, rest)) = counts.split_once(" played,") else { return false };
    let Some((_, signal)) = rest.split_once("guest PCM peak ") else { return false };
    let Some((peak, frames)) = signal.split_once("/32768 in ") else { return false };
    let Some((frames, _)) = frames.split_once(" frames") else { return false };
    matches!(played.parse::<u64>(), Ok(1..))
        && matches!(peak.parse::<u32>(), Ok(1..=32768))
        && matches!(frames.parse::<u64>(), Ok(1..))
}

pub fn classify_apple_music(
    mode: Mode,
    sapd_health_json: &str,
    sapd_delta: &str,
    ioslog: &str,
    xnuhost_delta: &str,
    bridge_delta: &str,
    elapsed_ms: Option<u64>,
) -> Verdict {
    let bridge = parse_bridge(bridge_delta);
    let mut checks = Vec::new();
    let mut fairplay_mig_counts: BTreeMap<String, usize> = BTreeMap::new();

    // 1. sapd health (SAP + NAC + FairPlay runtime ready)
    let sap_ready = sapd_health_json.contains("\"sap\":{\"ready\":true");
    let nac_ready = sapd_health_json.contains("\"nac\":{\"ready\":true");
    let fp_ready = sapd_health_json.contains("\"fairplay\":{\"ready\":true");
    checks.push(CheckResult {
        id: "sapd_health",
        title: "sapd SAP, NAC, and FairPlay runtimes ready",
        passed: sap_ready && nac_ready && fp_ready,
        detail: if sapd_health_json.is_empty() {
            "sapd /health returned empty response".to_owned()
        } else {
            format!("sap={sap_ready} nac={nac_ready} fairplay={fp_ready}")
        },
        evidence: if sapd_health_json.is_empty() { Vec::new() } else { vec![sapd_health_json.to_owned()] },
    });

    // 2. FairPlay Mach RPC health in sapd delta
    let mut fp_errors = Vec::new();
    let mut fp_total = 0usize;
    let mut fp_ok = 0usize;
    for line in sapd_delta.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("fairplay-mach(") {
            fp_total += 1;
            let key = trimmed.split(" -> ").next().unwrap_or(trimmed);
            let rc_part = trimmed.split("rc=").nth(1).and_then(|s| s.split_whitespace().next()).unwrap_or("err");
            let bucket = format!("{key} rc={rc_part}");
            *fairplay_mig_counts.entry(bucket).or_insert(0) += 1;
            if trimmed.contains("rc=0") {
                fp_ok += 1;
            } else {
                fp_errors.push(trimmed.to_owned());
            }
        } else if trimmed.contains("uc_emu_start:") || trimmed.contains("fairplay_mach_rpc_env:") {
            fp_errors.push(trimmed.to_owned());
        }
    }
    checks.push(CheckResult {
        id: "fairplay_mach",
        title: "FairPlay Mach RPC bridge healthy",
        passed: fp_errors.is_empty(),
        detail: if fp_total == 0 && fp_errors.is_empty() {
            "no new FairPlay Mach RPC calls in window".to_owned()
        } else if fp_errors.is_empty() {
            format!("{fp_ok}/{fp_total} FairPlay Mach RPC calls returned rc=0")
        } else {
            format!("{fp_ok}/{fp_total} returned rc=0; {} error/non-zero calls", fp_errors.len())
        },
        evidence: fp_errors.iter().take(6).cloned().collect(),
    });

    // 3. AMD / ADI header generation & URL request building (ICFairPlayError -45061 / ICError -7500)
    let mut amd_errors = Vec::new();
    let mut build_errors = Vec::new();
    let mut get_tracks_seen = false;
    let mut get_tracks_http_ok = false;
    let mut request_evidence = Vec::new();
    for line in ioslog.lines() {
        if line.contains("failed to generate AMD header data") || line.contains("ICFairPlayError Code=-45061") {
            amd_errors.push(line.to_owned());
        }
        if line.contains("MZTilt.woa/wa/getTracks") {
            get_tracks_seen = true;
            request_evidence.push(line.to_owned());
        }
        if line.contains("encountered error building url request")
            || line.contains("failed to build URL request")
            || line.contains("radio request failed")
        {
            build_errors.push(line.to_owned());
        }
        if (line.contains("ICRadioURLRequest") || line.contains("ICRadioGetTracksRequest"))
            && (line.contains("OK (200)") || line.contains("status code OK"))
        {
            get_tracks_http_ok = true;
            request_evidence.push(line.to_owned());
        }
    }
    checks.push(CheckResult {
        id: "amd_headers",
        title: "iTunesCloud AMD/ADI machine headers generated",
        passed: amd_errors.is_empty(),
        detail: if amd_errors.is_empty() {
            "no ICFairPlayError -45061 / AMD header failures".to_owned()
        } else {
            format!("{} AMD header failure(s)", amd_errors.len())
        },
        evidence: amd_errors.iter().take(4).cloned().collect(),
    });

    let mut explicit_failure = None;
    if mode == Mode::Radio {
        // A callback can precede the unified log flush. A positive count cannot clear an explicit
        // station failure elsewhere in the capture, but unrelated URL warnings do not veto it.
        let station_error = build_errors.iter().find(|line| {
            line.contains("radio request failed")
                || line.contains("ICRadioURLRequest")
                || line.contains("ICRadioGetTracksRequest")
                || line.contains("MZTilt.woa/wa/getTracks")
        });
        // The MusicBridge log is authoritative: a `[bridge] ICRadioGetTracksRequest(...) FAILED err=...` line fails
        // the check with the exact domain+code even when ioslog is empty (the dyld-cache decode produced nothing).
        let (passed, detail, ev) = if let Some((code, line)) = &bridge.radio_fail {
            (false, format!("Radio getTracks FAILED: {code} (MusicBridge log)"), vec![line.clone()])
        } else if let Some(line) = station_error {
            (false, "Radio getTracks failed (Music log)".to_owned(), vec![line.clone()])
        } else if let Some((count, line)) = &bridge.radio_tracks {
            (*count > 0, format!("Radio getTracks returned {count} track(s) (MusicBridge log)"), vec![line.clone()])
        } else {
            let detail = if !build_errors.is_empty() {
                format!("Radio getTracks failed ({} error lines)", build_errors.len())
            } else if get_tracks_http_ok {
                "Radio getTracks returned HTTP 200".to_owned()
            } else if get_tracks_seen {
                "Radio getTracks enqueued (no HTTP 200 yet)".to_owned()
            } else {
                "no Radio getTracks request observed in window".to_owned()
            };
            let mut ev = build_errors.iter().take(4).cloned().collect::<Vec<_>>();
            if ev.is_empty() {
                ev = request_evidence.iter().take(4).cloned().collect();
            }
            (build_errors.is_empty() && get_tracks_http_ok, detail, ev)
        };
        if !passed && (bridge.radio_fail.is_some() || bridge.radio_tracks.is_some() || station_error.is_some()) {
            explicit_failure = Some("radio_get_tracks");
        }
        checks.push(CheckResult {
            id: "radio_get_tracks",
            title: "Apple Music Radio getTracks request succeeded",
            passed,
            detail,
            evidence: ev,
        });
    }

    // 4. lskdP7d (FairPlay Streaming key daemon) & CoreMedia DRM key delivery
    let mut lskd_sigill_count = 0usize;
    let mut lskd_exit_count = 0usize;
    let mut lskd_errors = Vec::new();
    let mut drm_errors = Vec::new();
    let mut drm_ok = Vec::new();
    for line in ioslog.lines() {
        if line.contains("lskdP7d") {
            if line.contains("SIGILL") || line.contains("crashed") {
                lskd_sigill_count += 1;
                lskd_errors.push(line.to_owned());
            } else if line.contains("exited due to exit(") {
                lskd_exit_count += 1;
                lskd_errors.push(line.to_owned());
            }
        }
        if line.contains("Key load FAILED")
            || line.contains("CoreMediaErrorDomain Code=-19152")
            || line.contains("did fail content key request")
            || line.contains("Request timed out!")
        {
            drm_errors.push(line.to_owned());
        }
        if line.contains("com.apple.coremedia:DRM")
            && (line.contains("SUCCEEDED") || line.contains("Loaded key") || line.contains("keyReady"))
        {
            drm_ok.push(line.to_owned());
        }
    }
    checks.push(CheckResult {
        id: "lskd_drm",
        title: "lskdP7d healthy and FairPlay Streaming DRM keys loaded",
        passed: lskd_sigill_count == 0 && lskd_exit_count == 0 && drm_errors.is_empty(),
        detail: if lskd_sigill_count > 0 {
            format!("lskdP7d crashed with SIGILL ({lskd_sigill_count} lines)")
        } else if lskd_exit_count > 0 {
            format!("lskdP7d exited unexpectedly ({lskd_exit_count} lines)")
        } else if !drm_errors.is_empty() {
            format!("CoreMedia DRM key load failed ({} error lines)", drm_errors.len())
        } else if !drm_ok.is_empty() {
            format!("CoreMedia DRM key delivery succeeded ({} lines)", drm_ok.len())
        } else {
            "no lskdP7d exits or CoreMedia DRM errors in window".to_owned()
        },
        evidence: lskd_errors.into_iter().chain(drm_errors).chain(drm_ok).take(5).collect(),
    });

    // 5. Playback & Audio output
    let mut playback_errors = Vec::new();
    let mut pending_resets = BTreeMap::<u32, Vec<&str>>::new();
    let mut player_failure = None;
    let mut sign_in_dialog = false;
    let mut playing = None;
    for line in ioslog.lines() {
        let music = music_record(line);
        // Report the dialog without echoing account details or inferring that every asset error needs a login.
        sign_in_dialog |= music.is_some_and(|(_, message)| message.contains("Sign-In Required"));
        if line.contains("MPCEnginePlayerError Code=8 ") {
            if let Some((pid, _)) = music.filter(|(_, message)| queue_replaced(message)) {
                pending_resets.entry(pid).or_default().push(line);
                continue;
            }
        }
        if line.contains("Unable to Play")
            || line.contains("Lease prevention error")
            || line.contains("MPCEnginePlayerError Code=")
            || line.contains("Failed to playWithRate:")
            || line.contains("Failed to add with error=")
            || line.contains("Failed to load queue")
            || line.contains("failed to play")
        {
            // Nested native errors may be printed on an indented continuation line.
            let failure = if line.contains("MPCEnginePlayerError Code=20 ") && line.contains("Lease prevention error") {
                Some("MPCEnginePlayerError Code=20 Lease prevention error")
            } else if line.contains("MPCEnginePlayerError Code=13 ") && line.contains("Asset failed to load") {
                Some("MPCEnginePlayerError Code=13 Asset failed to load")
            } else {
                None
            };
            if let Some(reason) = failure {
                player_failure.get_or_insert((playback_errors.len(), reason));
                explicit_failure.get_or_insert("playback_active");
            }
            playback_errors.push(line.to_owned());
            continue;
        }
        if let Some((pid, message)) = music {
            if let Some(active) = music_playing(message) {
                if active {
                    pending_resets.remove(&pid);
                }
                playing = active.then_some(line);
            }
        }
    }
    let speaker = xnuhost_delta.lines().find(|line| speaker_output(line));
    playback_errors.extend(pending_resets.into_values().flatten().map(str::to_owned));
    playback_errors.extend(bridge.playback_errors);
    // Keep the specific failure in the short evidence list even after several generic errors.
    if let Some((index, _)) = player_failure {
        playback_errors.swap(0, index);
    }
    let playback_passed = playback_errors.is_empty() && playing.is_some() && speaker.is_some();
    checks.push(CheckResult {
        id: "playback_active",
        title: "Music playing with non-silent guest audio at the speaker",
        passed: playback_passed,
        detail: if let Some((_, reason)) = player_failure {
            let dialog = if sign_in_dialog { " (Music reported Sign-In Required)" } else { "" };
            format!("{reason}{dialog} ({} error lines)", playback_errors.len())
        } else if !playback_errors.is_empty() {
            format!("playback failed ({} error lines)", playback_errors.len())
        } else {
            match (playing, speaker) {
                (Some(_), Some(_)) => "Music playing and nonzero speaker PCM observed",
                (Some(_), None) => "Music playing, no nonzero speaker PCM confirmed",
                (None, Some(_)) => "speaker output observed, no Music playing state confirmed",
                (None, None) => "no Music playing state or nonzero speaker PCM confirmed",
            }
            .to_owned()
        },
        evidence: if playback_errors.is_empty() {
            playing.into_iter().chain(speaker).map(str::to_owned).collect()
        } else {
            playback_errors.into_iter().take(4).collect()
        },
    });

    // Keep every failed check fatal. Show an explicit playback failure ahead of an incidental AMD
    // warning, while preserving the ordering of the readiness checks.
    let blocking_stage = checks.iter().find(|c| !c.passed).map(|first| {
        let cause = if first.id == "amd_headers" {
            checks.iter().find(|c| !c.passed && Some(c.id) == explicit_failure).unwrap_or(first)
        } else {
            first
        };
        format!("{}: {}", cause.id, cause.detail)
    });
    let passed = checks.iter().all(|c| c.passed);

    Verdict { mode, passed, blocking_stage, checks, fairplay_mig_counts, lskd_sigill_count, elapsed_ms }
}

fn format_text(v: &Verdict, out: &Path) -> String {
    let mut s = String::new();
    let mode = match v.mode {
        Mode::Radio => "radio",
        Mode::Stream => "stream",
        Mode::Observe => "observe",
    };
    let status = if v.passed { "PASS" } else { "FAIL" };
    let timing = v.elapsed_ms.map(|ms| format!(" ({:.1} s)", ms as f64 / 1000.0)).unwrap_or_default();
    let _ = writeln!(s, "apple-music ({mode}): {status}{timing}");
    if let Some(blocker) = &v.blocking_stage {
        let _ = writeln!(s, "  blocker: {blocker}");
    }
    for c in &v.checks {
        let mark = if c.passed { "OK  " } else { "FAIL" };
        let _ = writeln!(s, "  [{mark}] {}: {}", c.id, c.detail);
        for ev in c.evidence.iter().take(3) {
            let trimmed: String = ev.chars().take(220).collect();
            let _ = writeln!(s, "         {trimmed}");
        }
    }
    if !v.fairplay_mig_counts.is_empty() {
        let _ = writeln!(s, "  fairplay-mach summary:");
        for (k, n) in &v.fairplay_mig_counts {
            let _ = writeln!(s, "    {n}x {k}");
        }
    }
    let _ = writeln!(s, "  artifacts: {}", out.display());
    s
}

fn format_json(v: &Verdict, out: &Path) -> Result<String> {
    let checks: Vec<_> = v
        .checks
        .iter()
        .map(|c| {
            serde_json::json!({
                "id": c.id,
                "title": c.title,
                "passed": c.passed,
                "detail": c.detail,
                "evidence": c.evidence,
            })
        })
        .collect();
    let val = serde_json::json!({
        "mode": match v.mode { Mode::Radio => "radio", Mode::Stream => "stream", Mode::Observe => "observe" },
        "passed": v.passed,
        "blocking_stage": v.blocking_stage,
        "lskd_sigill_count": v.lskd_sigill_count,
        "elapsed_ms": v.elapsed_ms,
        "fairplay_mig_counts": v.fairplay_mig_counts,
        "checks": checks,
        "out": out.display().to_string(),
    });
    Ok(serde_json::to_string_pretty(&val)? + "\n")
}

pub fn execute(serial: Option<&str>, args: Args) -> Result<()> {
    if let Some(dir) = &args.analyze {
        let health = fs::read_to_string(dir.join("sapd-health.json")).unwrap_or_default();
        let sapd_delta = fs::read_to_string(dir.join("sapd.log")).unwrap_or_default();
        let ioslog = fs::read_to_string(dir.join("ioslog.txt")).context("reading ioslog.txt")?;
        let xnuhost = fs::read_to_string(dir.join("xnuhost.log")).unwrap_or_default();
        let bridge = fs::read_to_string(dir.join("bridge.log")).unwrap_or_default();
        let v = classify_apple_music(args.mode, &health, &sapd_delta, &ioslog, &xnuhost, &bridge, None);
        if args.json {
            print!("{}", format_json(&v, dir)?);
        } else {
            print!("{}", format_text(&v, dir));
        }
        return if v.passed { Ok(()) } else { bail!("apple-music check failed") };
    }

    let out = args.out.as_deref().context("OUT_DIR is required for a live run")?;
    ensure!(
        args.mode != Mode::Observe || (args.tap_xy.is_none() && !args.dismiss_alert),
        "observe mode does not accept --tap-xy or --dismiss-alert"
    );
    ensure!(!out.try_exists()?, "choose a fresh output directory (already exists: {})", out.display());
    let started = Instant::now();
    let adb = Adb::connect(serial)?;
    adb.need_root()?;
    ensure!(adb.session_open()?, "no open iOS session; boot iOS first");

    DirBuilder::new().recursive(true).mode(0o700).create(out)?;

    let sapd_path = format!("{STAGE}/{SAPD_LOG_REL}");
    let xnu_path = format!("{STAGE}/session/xnuhost.log");
    let pre = snapshot_pre_state(&adb, &sapd_path, &xnu_path)?;
    write_private(&out.join("sapd-health.json"), pre.health.as_bytes())?;

    let mut steps: Vec<session::Step> = Vec::new();
    if args.dismiss_alert {
        steps.push(session::Step::Gesture(session::Gesture::Tap { x: 50.0, y: 55.5 }));
        steps.push(session::Step::Wait(500));
    }
    let tap = match (args.mode, args.tap_xy) {
        (_, Some(xy)) => Some(xy),
        (Mode::Radio, None) => Some((18.0, 19.0)),
        (Mode::Stream, None) => Some((79.0, 88.5)),
        (Mode::Observe, None) => None,
    };
    if let Some((x, y)) = tap {
        steps.push(session::Step::Gesture(session::Gesture::Tap { x, y }));
    }
    steps.push(session::Step::Wait((args.wait_secs * 1000) as u32));
    session::run_seq(&adb, &steps)?;

    if !args.no_screenshots {
        let shot = out.join("after.png");
        if let Err(err) = snapshot::run(&adb, &shot) {
            eprintln!("apple-music: screenshot skipped ({err:#})");
        }
    }

    let sapd_delta = remote_tail_from(&adb, &sapd_path, pre.sapd_off);
    let xnu_delta = remote_tail_from(&adb, &xnu_path, pre.xnu_off);
    // Use the same validated descriptor as 'phone log' for the dynamic, guest-writable path.
    let bridge_delta = if pre.bridge_path.is_empty() {
        String::new()
    } else {
        let tail = format!("tail -c +{}", pre.bridge_off.saturating_add(1));
        let cmd = crate::log::music_bridge_read_cmd(&pre.bridge_path, &tail)?;
        adb.root_ok(&cmd, "reading the MusicBridge log delta")?
    };
    write_private(&out.join("sapd.log"), sapd_delta.as_bytes())?;
    write_private(&out.join("xnuhost.log"), xnu_delta.as_bytes())?;
    write_private(&out.join("bridge.log"), bridge_delta.as_bytes())?;

    let cache = auto_dyld_cache(args.dyld_cache.as_deref());
    let (traces, bytes) = pulllog::pull_music_window(
        &adb,
        out,
        pre.since_epoch.saturating_sub(2),
        &pre.since_utc,
        cache.as_deref(),
        (!pre.session_pid.is_empty()).then_some(pre.session_pid.as_str()),
    )?;
    let ioslog = fs::read_to_string(out.join("ioslog.txt")).unwrap_or_default();
    let elapsed_ms = Some(started.elapsed().as_millis() as u64);

    let v = classify_apple_music(args.mode, &pre.health, &sapd_delta, &ioslog, &xnu_delta, &bridge_delta, elapsed_ms);
    let report_text = format_text(&v, out);
    write_private(&out.join("report.txt"), report_text.as_bytes())?;
    write_private(&out.join("report.json"), format_json(&v, out)?.as_bytes())?;
    eprintln!("apple-music: pulled {traces} recent trace(s) ({bytes} B) since {}", pre.since_utc);
    if args.json {
        print!("{}", format_json(&v, out)?);
    } else {
        print!("{report_text}");
    }
    if v.passed {
        Ok(())
    } else {
        bail!("apple-music check failed: {}", v.blocking_stage.as_deref().unwrap_or("unknown"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEALTH_OK: &str = r#"{"mandatory":true,"sap":{"ready":true,"flavor":"macos"},"nac":{"ready":true,"available":true},"fairplay":{"ready":true,"available":true}}"#;
    const PLAYING: &str =
        "2026-12-30 20:01:01.000Z Music[321] Default PlayerController state did change: paused -> playing";
    const RESET: &str = r#"2026-12-30 20:01:00.000Z Music[321] Default [com.apple.amp.mediaplaybackcore:Playback] [PL:PlayerID1] TRANSITION: Reset transition with reason: Error Domain=MPCEnginePlayerError Code=8 "Queue Old123 has been cancelled [Queue replaced]" UserInfo={NSDebugDescription=Queue Old123 has been cancelled [Queue replaced]} [nil]"#;
    const AMD_WARNING: &str = "Music[321] Error failed to generate AMD header data";
    const SPEAKER: &str = "oneios-audio: speaker running: 10.1 s, 96000 frames in, 94080 played, 0 underruns; guest PCM peak 12000/32768 in 96000 frames, L/R peaks 12000/11400";

    #[test]
    fn classifies_radio_failure_from_kbsync_and_lskd_sigill() {
        let sapd = "\
fairplay-mach(88B id=1203) -> rep=64B id=1303 rc=0 ools=0
fairplay-mach(172B id=1202) -> rep=48B id=1302 rc=5 ools=0
";
        let ioslog = "\
2026-12-30 19:57:43.125Z Music[321] Default <ICURLSession> enqueueing new Data request <ICRadioURLRequest> with url https://radio.itunes.apple.com:443/WebObjects/MZTilt.woa/wa/getTracks
2026-12-30 19:57:43.144Z Music[321] Error <ICStoreURLRequest> encountered error building url request contentDictionary=<private> error=Error Domain=ICError Code=-7500
2026-12-30 19:57:43.242Z Music[321] Error Failed to add with error=PlaybackError dialog=\"Unable to Play\"
2026-12-30 19:57:56.168Z launchd[1] Simpledump [user/501/com.apple.lskdP7d [376]:] exited due to SIGILL, ran for 0ms
";
        let v = classify_apple_music(Mode::Radio, HEALTH_OK, sapd, ioslog, "", "", Some(4200));
        assert!(!v.passed);
        assert_eq!(v.lskd_sigill_count, 1);
        assert_eq!(v.checks.iter().find(|c| c.id == "sapd_health").unwrap().passed, true);
        assert_eq!(v.checks.iter().find(|c| c.id == "fairplay_mach").unwrap().passed, false);
        assert_eq!(v.checks.iter().find(|c| c.id == "radio_get_tracks").unwrap().passed, false);
        assert_eq!(v.checks.iter().find(|c| c.id == "lskd_drm").unwrap().passed, false);
        assert_eq!(v.checks.iter().find(|c| c.id == "playback_active").unwrap().passed, false);
    }

    #[test]
    fn classifies_lskd_exit_and_lease_prevention_error() {
        let ioslog = "\
2026-12-30 20:07:34.881Z Music[321] Error Failed to playWithRate:1.0 error=MPCEnginePlayerError Code=20 \"Lease prevention error\"
2026-12-30 20:07:35.000Z launchd[1] Simpledump [user/501/com.apple.lskdP7d [410]:] exited due to exit(92), ran for 8ms
";
        let v = classify_apple_music(Mode::Stream, HEALTH_OK, "", ioslog, "", "", Some(5100));
        assert!(!v.passed);
        assert_eq!(v.checks.iter().find(|c| c.id == "lskd_drm").unwrap().passed, false);
        assert_eq!(v.checks.iter().find(|c| c.id == "playback_active").unwrap().passed, false);
    }

    #[test]
    fn classifies_passing_radio_playback() {
        let sapd = "\
fairplay-mach(88B id=1203) -> rep=64B id=1303 rc=0 ools=0
fairplay-mach(188B id=1202) -> rep=140B id=1302 rc=0 ools=1
";
        let ioslog = "\
2026-12-30 20:01:00.100Z Music[321] Default <ICRadioURLRequest> with url https://radio.itunes.apple.com:443/WebObjects/MZTilt.woa/wa/getTracks
2026-12-30 20:01:00.350Z Music[321] Default <ICRadioURLRequest> received response: OK (200)
2026-12-30 20:01:01.000Z Music[321] Default PLAYER CONTROLLER: PlayerController state did change: paused -> playing
";
        let v = classify_apple_music(Mode::Radio, HEALTH_OK, sapd, ioslog, SPEAKER, "", Some(12500));
        assert!(v.passed, "expected pass, got blocker {:?}", v.blocking_stage);
        assert_eq!(v.lskd_sigill_count, 0);
    }

    #[test]
    fn bridge_log_radio_failure_is_authoritative_over_empty_ioslog() {
        // The reliable MusicBridge plaintext log fails radio_get_tracks with the exact domain+code even when the
        // unified-log decode produced an empty ioslog (stub dyld cache). This is the real-device failure mode.
        let bridge = "\
[bridge] ICRadioGetTracksRequest(ra.978194965) FAILED err=ICFairPlayError/-42018(bag key missing) u1=-/0 u2=-/0
";
        let v = classify_apple_music(Mode::Radio, HEALTH_OK, "", "", "", bridge, Some(1200));
        assert!(!v.passed);
        let c = v.checks.iter().find(|c| c.id == "radio_get_tracks").unwrap();
        assert!(!c.passed, "radio_get_tracks must fail on a bridge FAILED line");
        assert!(c.detail.contains("ICFairPlayError -42018"), "detail was {:?}", c.detail);
        assert!(c.evidence.iter().any(|e| e.contains("ra.978194965")), "evidence was {:?}", c.evidence);
    }

    #[test]
    fn radio_request_reports_the_native_underlying_error() {
        assert_eq!(radio_error_pair("ICError/-7501 u1=-/0 u2=-/0").as_deref(), Some("ICError -7501"));
        assert!(radio_error_pair("-/0").is_none());
        let bridge = "[bridge] ICRadioGetTracksRequest(ra.978194965) FAILED err=ICError/-7501(The operation couldn’t be completed. (ICError error -7501.)) u1=ICFairPlayError/-42003 u2=-/0";
        let v = classify_apple_music(Mode::Radio, HEALTH_OK, "", "", "", bridge, None);
        assert!(v.blocking_stage.unwrap().contains("ICError -7501 -> ICFairPlayError -42003"));
    }

    #[test]
    fn radio_observer_reports_error_without_a_localized_description() {
        let line =
            "[bridge] ICRadioGetTracksRequest(ra.1740613859) FAILED err=ICError/-7501 u1=ICFairPlayError/-42003 u2=-/0";
        let v = classify_apple_music(Mode::Radio, HEALTH_OK, "", PLAYING, SPEAKER, line, None);
        assert!(!v.passed);
        assert!(v.blocking_stage.unwrap().contains("ICError -7501 -> ICFairPlayError -42003"));
    }

    #[test]
    fn explicit_station_and_lease_failures_take_precedence_over_amd_warnings() {
        let station = "[bridge] ICRadioGetTracksRequest(ra.1) FAILED err=ICError/-7501 u1=-/0 u2=-/0";
        let log = format!("{AMD_WARNING}\n{RESET}\n{PLAYING}");
        let v = classify_apple_music(Mode::Radio, HEALTH_OK, "", &log, SPEAKER, station, None);
        assert!(!v.passed);
        assert!(v.blocking_stage.unwrap().starts_with("radio_get_tracks: Radio getTracks FAILED: ICError -7501"));
        assert!(v.checks.iter().any(|c| c.id == "amd_headers" && !c.passed));

        let lease = r#"    "Error Domain=MPCEnginePlayerError Code=20 \"Lease prevention error\" UserInfo={NSDebugDescription=Lease prevention error}""#;
        let log = format!("{log}\n{}{}\n{PLAYING}", "Music[321] Failed to load queue\n".repeat(5), lease);
        let v = classify_apple_music(Mode::Stream, HEALTH_OK, "", &log, SPEAKER, "", None);
        assert!(!v.passed);
        assert!(v
            .blocking_stage
            .unwrap()
            .starts_with("playback_active: MPCEnginePlayerError Code=20 Lease prevention error"));
        let playback = v.checks.iter().find(|c| c.id == "playback_active").unwrap();
        assert_eq!(playback.evidence[0], lease);
        assert!(v.checks.iter().any(|c| c.id == "amd_headers" && !c.passed));
    }

    #[test]
    fn asset_error_reports_a_sign_in_dialog_only_when_music_logged_it() {
        let asset = r#"    "Error Domain=MPCEnginePlayerError Code=13 \"Asset failed to load\"""#;
        for (dialog, expected) in [
            ("", false),
            ("Other[1] Sign-In Required", false),
            ("Music[321] Error Sign-In Required for <private>", true),
        ] {
            let log = format!("{AMD_WARNING}\n{asset}\n{dialog}\n{PLAYING}");
            let v = classify_apple_music(Mode::Stream, HEALTH_OK, "", &log, SPEAKER, "", None);
            assert!(!v.passed);
            let cause = v.blocking_stage.unwrap();
            assert!(cause.starts_with("playback_active: MPCEnginePlayerError Code=13 Asset failed to load"));
            assert_eq!(cause.contains("Sign-In Required"), expected);
            assert!(!cause.contains("<private>"));
        }
    }

    #[test]
    fn only_station_specific_request_failures_outrank_amd_warnings() {
        for (failure, stage) in [
            ("<ICRadioURLRequest> failed to build URL request", "radio_get_tracks:"),
            ("radio request failed", "radio_get_tracks:"),
            ("<ICStoreURLRequest> failed to build URL request", "amd_headers:"),
            ("", "amd_headers:"),
        ] {
            let log = format!("{AMD_WARNING}\nMusic[321] Error {failure}\n{PLAYING}");
            let v = classify_apple_music(Mode::Radio, HEALTH_OK, "", &log, SPEAKER, "", None);
            assert!(!v.passed && v.blocking_stage.unwrap().starts_with(stage), "{failure}");
        }
    }

    #[test]
    fn replaced_queue_needs_later_playback_from_its_own_process() {
        let replay = r#"Music[321] Default [com.apple.amp.mediaplaybackcore:PlaybackEvents] |2026-12-30 20:01:00.002+0530 mus:PlayerID1 31 ┃   ╰ reason: reset [error: Error Domain=MPCEnginePlayerError Code=8 "Queue Old123 has been cancelled [Queue replaced]" UserInfo={NSDebugDescription=Queue Old123 has been cancelled [Queue replaced]}]"#;
        let log = format!("{RESET}\n{replay}\n{PLAYING}");
        let bridge = "[bridge] ICRadioGetTracksRequest(ra.1) OK tracks=1";
        let v = classify_apple_music(Mode::Radio, HEALTH_OK, "", &log, SPEAKER, bridge, None);
        assert!(v.passed, "{:?}", v.blocking_stage);
        assert!(!classify_apple_music(Mode::Radio, HEALTH_OK, "", &log, "", bridge, None).passed);
        assert!(!classify_apple_music(Mode::Radio, HEALTH_OK, "", &log, SPEAKER, "", None).passed);
        let empty = bridge.replace("tracks=1", "tracks=0");
        assert!(!classify_apple_music(Mode::Radio, HEALTH_OK, "", &log, SPEAKER, &empty, None).passed);
        assert!(!classify_apple_music(Mode::Stream, "", "", &log, SPEAKER, "", None).passed);
        let warning = format!("{AMD_WARNING}\n{log}");
        let v = classify_apple_music(Mode::Stream, HEALTH_OK, "", &warning, SPEAKER, "", None);
        assert!(!v.passed && v.blocking_stage.unwrap().starts_with("amd_headers:"));
        for log in [
            format!("{PLAYING}\n{RESET}"),
            format!("{RESET}\n{PLAYING}\n{replay}"),
            format!("{RESET}\nMusic[322] playbackState=Playing"),
            format!("{RESET}\n{}\n{PLAYING}", RESET.replace("Music[321]", "Music[322]")),
            format!("{RESET}\nOther[1] Music[321] playbackState=Playing\nMusic[322] playbackState=Playing"),
            format!("{RESET}\nMusic[321] Enter state: InitialPreLoadingState\nMusic[322] playbackState=Playing"),
            format!("{log}\nMusic[321] playbackState=Paused"),
        ] {
            let v = classify_apple_music(Mode::Stream, HEALTH_OK, "", &log, SPEAKER, "", None);
            assert!(!v.passed, "unexpectedly accepted {log}");
        }
    }

    #[test]
    fn playback_keeps_mixed_or_unrecognized_queue_errors() {
        for error in [
            RESET.replace("Music[321]", "OtherMusic[321]"),
            RESET.replace("Music[321]", "Music[bad]"),
            RESET.replace("Music[321]", "Music[+321]"),
            RESET.replace("Code=8 ", "Code=80 "),
            RESET.replace("Queue replaced", "Queue stopped"),
            RESET.replace("Reset transition", "Failed transition"),
            RESET.replace("NSDebugDescription=Queue Old123", "NSDebugDescription=Queue Other"),
            format!("{RESET} Unable to Play"),
            format!("{RESET} MPCEnginePlayerError Code=5"),
            format!("{RESET} MPCEnginePlayerError Code=20 \"Lease prevention error\""),
            format!("{RESET}\nMusic[321] Failed to load queue"),
            "Music[321] MPCEnginePlayerError Code=8 [Queue replaced]".to_owned(),
        ] {
            let log = format!("{error}\n{PLAYING}");
            let v = classify_apple_music(Mode::Stream, HEALTH_OK, "", &log, SPEAKER, "", None);
            assert!(!v.passed, "unexpectedly ignored {error}");
        }
    }

    #[test]
    fn radio_callback_needs_tracks_and_does_not_imply_playback() {
        let bridge = "[bridge] ICRadioGetTracksRequest(ra.1) OK tracks=1";
        let v = classify_apple_music(Mode::Radio, HEALTH_OK, "", "", "", bridge, None);
        assert!(v.blocking_stage.unwrap().starts_with("playback_active:"));
        let empty = bridge.replace("tracks=1", "tracks=0");
        let ioslog = format!("Music[321] <ICRadioURLRequest> received response: OK (200)\n{PLAYING}");
        let v = classify_apple_music(Mode::Radio, HEALTH_OK, "", &ioslog, SPEAKER, &empty, None);
        assert!(v.blocking_stage.unwrap().starts_with("radio_get_tracks:"));
    }

    #[test]
    fn mixed_radio_results_keep_the_station_failure_in_either_order() {
        let positive = "[bridge] ICRadioGetTracksRequest(ra.1) OK tracks=2";
        let empty = "[bridge] ICRadioGetTracksRequest(ra.2) OK tracks=0";
        let failed = "[bridge] ICRadioGetTracksRequest(ra.2) FAILED err=ICError/-7501 u1=-/0 u2=-/0";
        let success = "Music[321] <ICRadioURLRequest> received response: OK (200)";
        let good_log = format!("{success}\n{PLAYING}");
        for failure in [empty, failed] {
            for bridge in [format!("{positive}\n{failure}"), format!("{failure}\n{positive}")] {
                let v = classify_apple_music(Mode::Radio, HEALTH_OK, "", &good_log, SPEAKER, &bridge, None);
                assert!(!v.passed && v.blocking_stage.unwrap().starts_with("radio_get_tracks:"));
                assert_eq!(v.checks.iter().find(|c| c.id == "radio_get_tracks").unwrap().evidence, [failure]);
            }
        }
        for failure in [
            "Music[321] radio request failed",
            "Music[321] <ICRadioURLRequest> failed to build URL request",
            "Music[321] <ICRadioGetTracksRequest> encountered error building url request",
        ] {
            for log in [format!("{good_log}\n{failure}"), format!("{failure}\n{good_log}")] {
                let v = classify_apple_music(Mode::Radio, HEALTH_OK, "", &log, SPEAKER, positive, None);
                assert!(!v.passed && v.blocking_stage.unwrap().starts_with("radio_get_tracks:"));
                assert_eq!(v.checks.iter().find(|c| c.id == "radio_get_tracks").unwrap().evidence, [failure]);
            }
        }
        let unrelated = format!("Music[321] <ICStoreURLRequest> failed to build URL request\n{good_log}");
        assert!(classify_apple_music(Mode::Radio, HEALTH_OK, "", &unrelated, SPEAKER, positive, None).passed);
    }

    #[test]
    fn bridge_log_playback_401_fails_playback() {
        let bridge = "\
[bridge] ICURLResponse play.itunes.apple.com/WebObjects/MZPlay.woa/wa/subPlaybackDispatch http=401 len=0 ft=5115 msg=unauthorized keys= | req(sig=0 amd=1)
";
        let v = classify_apple_music(Mode::Stream, HEALTH_OK, "", PLAYING, SPEAKER, bridge, Some(1300));
        assert!(!v.passed);
        let c = v.checks.iter().find(|c| c.id == "playback_active").unwrap();
        assert!(!c.passed, "a non-200 ICURLResponse must fail playback");
        assert!(c.evidence.iter().any(|e| e.contains("http=401")), "evidence was {:?}", c.evidence);
    }

    #[test]
    fn request_success_is_not_playback() {
        let bridge = "\
[bridge] ICURLResponse play.itunes.apple.com/WebObjects/MZPlay.woa/wa/subPlaybackDispatch http=200 len=327 ft=5115 keys= | req(sig=0 amd=1)
[bridge] subPlaybackDispatch synthesized lease-start OK
";
        let v = classify_apple_music(Mode::Stream, HEALTH_OK, "", "", "", bridge, Some(1400));
        let c = v.checks.iter().find(|c| c.id == "playback_active").unwrap();
        assert!(!v.passed && !c.passed);
        assert!(c.evidence.is_empty());
    }

    #[test]
    fn speaker_activity_needs_a_music_playing_state() {
        for state in [
            "",
            "Music[321] rate = 1.0",
            "Music[321] PlayerController state did change: idle -> loading(playing:true, didSetRate:false)",
            "Music[321] Enter state: InitialPreLoadingState [rate: 1.0]",
            "OtherMusic[321] playbackState=Playing",
            "Music[321] playbackState=PlayingSoon",
            "Music[321] Enter state: PlayingState\nMusic[321] PlayerController state did change: playing -> paused",
        ] {
            let v = classify_apple_music(Mode::Stream, HEALTH_OK, "", state, SPEAKER, "", None);
            assert!(!v.passed, "unexpected playing state in {state:?}");
            assert!(v.blocking_stage.unwrap().starts_with("playback_active:"));
        }
    }

    #[test]
    fn music_playing_needs_non_silent_output() {
        for log in [
            "",
            "oneios-audio: microphone running: 630.7 s, 30270000 frames, 126125 periods sent; mic PCM peak 2543/32768 in 480000 frames",
            "oneios-audio: speaker: no stream: 48000 frames dropped in 1000 ms",
            "oneios-audio: AudioTrack running frames=48000",
            "oneios-audio: speaker prefill: 960/960 frames",
            &SPEAKER.replace("94080 played", "0 played"),
            &SPEAKER.replace("12000/32768", "0/32768"),
            &SPEAKER.replace("in 96000 frames", "in 0 frames"),
        ] {
            let v = classify_apple_music(Mode::Stream, HEALTH_OK, "", PLAYING, log, "", None);
            assert!(!v.passed, "unexpected speaker activity in {log:?}");
            assert!(v.blocking_stage.unwrap().contains("no nonzero speaker PCM"));
        }
    }

    #[test]
    fn stopped_speaker_report_can_confirm_a_playing_interval() {
        let log = SPEAKER.replace("running:", "stopped by the guest:");
        for state in [PLAYING, "Music[321] playbackState=Playing", "Music[321] Enter state: PlayingState"] {
            let v = classify_apple_music(Mode::Stream, HEALTH_OK, "", state, &log, "", None);
            assert!(v.passed, "unexpected blocker {:?}", v.blocking_stage);
            let c = v.checks.iter().find(|c| c.id == "playback_active").unwrap();
            assert_eq!(c.evidence, [state, &log]);
        }
    }

    #[test]
    fn long_localized_evidence_is_safe_to_print() {
        let ioslog = format!("{}音 Unable to Play", "A".repeat(219));
        let v = classify_apple_music(Mode::Stream, HEALTH_OK, "", &ioslog, "", "", None);
        assert!(format_text(&v, Path::new(".")).contains('音'));
    }

    #[test]
    fn observe_rejects_touch_options_before_connecting() {
        let mut args = Args {
            out: Some("capture".into()),
            analyze: None,
            mode: Mode::Observe,
            tap_xy: Some((50.0, 50.0)),
            dismiss_alert: false,
            wait_secs: 1,
            dyld_cache: None,
            no_screenshots: true,
            json: true,
        };
        assert!(execute(None, args.clone()).unwrap_err().to_string().contains("observe mode"));
        args.tap_xy = None;
        args.dismiss_alert = true;
        assert!(execute(None, args).unwrap_err().to_string().contains("observe mode"));
    }
}
