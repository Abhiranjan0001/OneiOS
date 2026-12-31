// SPDX-License-Identifier: MIT
//! Fast automated Apple Music Radio & stream playback check (`oneios-tool phone benchmark apple-music`).
//!
//! Optimized for rapid fix-and-verify cycles on a live iKernel session:
//! - checks `sapd /health` (`sap`, `nac`, `fairplay`),
//! - records byte offsets in `oneios-sapd.log` and `xnuhost.log` plus the phone's UTC clock,
//! - optionally dismisses an "Unable to Play" dialog and injects a single tap (Radio station or Play),
//! - transfers ONLY `.tracev3` files modified during the run window and decodes only Music/FairPlay/DRM/audio
//!   processes since `since_utc` (auto-using the local `dyld_shared_cache_arm64e` when present),
//! - captures a direct GPU framebuffer snapshot (`snapshot::run`, never `--photos`),
//! - runs the pure-Rust classifier (`classify_apple_music`) for both live runs and `--analyze DIR`.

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
    time::Instant,
};

const SAPD_LOG_REL: &str = "ikernel-root/private/var/tmp/oneios-sapd.log";
const DEFAULT_DYLD_CACHE: &str = "out/private/visible-test/log-formats/dyld_shared_cache_arm64e";

#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub enum Mode {
    /// Tap Apple Music 1 Radio (`18,19` default) and verify Radio `getTracks` + FairPlay + playback.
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
    /// Analyze a saved directory containing `ioslog.txt`, `sapd.log`, `xnuhost.log`, and `sapd-health.json` offline.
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
    /// Seconds to wait after tapping before capturing screenshot and recent logs (default 4, range 1..=30).
    #[arg(long, default_value_t = 4, value_parser = clap::value_parser!(u64).range(1..=30))]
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

fn snapshot_pre_state(adb: &Adb, sapd_path: &str, xnu_path: &str) -> Result<(String, u64, u64, String, u64, String)> {
    let cmd = format!(
        "pid=$(cat {STAGE}/session/xnuhost.pid 2>/dev/null || true); \
         sapd_sz=$(stat -c %s {sapd_path} 2>/dev/null || echo 0); \
         xnu_sz=$(stat -c %s {xnu_path} 2>/dev/null || echo 0); \
         clk=$(date -u '+%s %Y-%m-%dT%H:%M:%SZ'); \
         health=$(printf 'GET /health HTTP/1.0\\r\\nHost: 127.0.0.1\\r\\n\\r\\n' | toybox nc 127.0.0.1 8099 2>/dev/null | tail -n 1); \
         printf '%s\\n%s\\n%s\\n%s\\n%s\\n' \"$pid\" \"$sapd_sz\" \"$xnu_sz\" \"$clk\" \"$health\""
    );
    let raw = adb.root_ok(&cmd, "snapshotting phone clock, log offsets, and sapd health")?;
    let mut lines = raw.lines();
    let pid = lines.next().unwrap_or_default().trim().to_owned();
    let sapd_off = lines.next().and_then(|s| s.trim().parse::<u64>().ok()).unwrap_or(0);
    let xnu_off = lines.next().and_then(|s| s.trim().parse::<u64>().ok()).unwrap_or(0);
    let clk = lines.next().unwrap_or_default();
    let mut clk_parts = clk.split_whitespace();
    let since_epoch: u64 = clk_parts.next().context("missing phone epoch")?.parse().context("invalid phone epoch")?;
    let since_utc = clk_parts.next().context("missing phone UTC time")?.to_owned();
    let health = lines.next().unwrap_or_default().trim().to_owned();
    Ok((pid, sapd_off, xnu_off, since_utc, since_epoch, health))
}

fn remote_tail_from(adb: &Adb, abs_path: &str, offset: u64) -> String {
    let start = offset.saturating_add(1);
    adb.root_ok(&format!("tail -c +{start} {abs_path} 2>/dev/null || true"), "reading new log bytes")
        .unwrap_or_default()
}

pub fn classify_apple_music(
    mode: Mode,
    sapd_health_json: &str,
    sapd_delta: &str,
    ioslog: &str,
    xnuhost_delta: &str,
    elapsed_ms: Option<u64>,
) -> Verdict {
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

    if mode == Mode::Radio {
        let radio_ok = build_errors.is_empty() && (get_tracks_http_ok || !get_tracks_seen);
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
        checks.push(CheckResult {
            id: "radio_get_tracks",
            title: "Apple Music Radio getTracks request succeeded",
            passed: build_errors.is_empty() && get_tracks_http_ok,
            detail,
            evidence: ev,
        });
        let _ = radio_ok;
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
    let mut playback_playing = Vec::new();
    let mut audio_active = Vec::new();
    for line in ioslog.lines() {
        if line.contains("Unable to Play")
            || line.contains("Lease prevention error")
            || line.contains("MPCEnginePlayerError Code=")
            || line.contains("Failed to playWithRate:")
            || line.contains("Failed to add with error=")
            || line.contains("Failed to load queue")
            || line.contains("failed to play")
        {
            playback_errors.push(line.to_owned());
        }
        if (line.contains("PlayerController state did change:") && line.contains("-> playing"))
            || line.contains("playbackState=Playing")
            || line.contains("Enter state: PlayingState")
            || line.contains("rate = 1.0")
        {
            playback_playing.push(line.to_owned());
        }
    }
    for line in xnuhost_delta.lines() {
        if line.contains("oneios-audio:")
            && !line.contains("microphone")
            && (line.contains("AudioTrack") || line.contains("playback") || line.contains("speaker"))
            && !line.contains("error")
        {
            audio_active.push(line.to_owned());
        }
    }
    let playback_passed = playback_errors.is_empty() && (!playback_playing.is_empty() || !audio_active.is_empty());
    let mut pb_ev = playback_errors.iter().take(4).cloned().collect::<Vec<_>>();
    if pb_ev.is_empty() {
        pb_ev.extend(playback_playing.iter().take(3).cloned());
        pb_ev.extend(audio_active.iter().take(2).cloned());
    }
    checks.push(CheckResult {
        id: "playback_active",
        title: "Apple Music entered playing state / active audio",
        passed: playback_passed,
        detail: if !playback_errors.is_empty() {
            format!("playback failed ({} error lines)", playback_errors.len())
        } else if !playback_playing.is_empty() {
            format!(
                "Music playing state observed ({} lines{})",
                playback_playing.len(),
                if audio_active.is_empty() { "" } else { ", host audio active" }
            )
        } else if !audio_active.is_empty() {
            format!("host audio output active ({} lines)", audio_active.len())
        } else {
            "no playing state or active audio output observed yet".to_owned()
        },
        evidence: pb_ev,
    });

    let blocking_stage = checks.iter().find(|c| !c.passed).map(|c| format!("{}: {}", c.id, c.detail));
    let passed = blocking_stage.is_none();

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
            let trimmed = if ev.len() > 220 { &ev[..220] } else { ev.as_str() };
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
        let v = classify_apple_music(args.mode, &health, &sapd_delta, &ioslog, &xnuhost, None);
        if args.json {
            print!("{}", format_json(&v, dir)?);
        } else {
            print!("{}", format_text(&v, dir));
        }
        return if v.passed { Ok(()) } else { bail!("apple-music check failed") };
    }

    let out = args.out.as_deref().context("OUT_DIR is required for a live run")?;
    ensure!(!out.try_exists()?, "choose a fresh output directory (already exists: {})", out.display());
    let started = Instant::now();
    let adb = Adb::connect(serial)?;
    adb.need_root()?;
    ensure!(adb.session_open()?, "no open iOS session; boot iOS first");

    DirBuilder::new().recursive(true).mode(0o700).create(out)?;

    let sapd_path = format!("{STAGE}/{SAPD_LOG_REL}");
    let xnu_path = format!("{STAGE}/session/xnuhost.log");
    let (session_pid, sapd_off, xnu_off, since_utc, since_epoch, health) =
        snapshot_pre_state(&adb, &sapd_path, &xnu_path)?;
    write_private(&out.join("sapd-health.json"), health.as_bytes())?;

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
    session::inject_seq(&adb, &steps)?;

    if !args.no_screenshots {
        let shot = out.join("after.png");
        let _ = snapshot::run(&adb, &shot);
    }

    let sapd_delta = remote_tail_from(&adb, &sapd_path, sapd_off);
    let xnu_delta = remote_tail_from(&adb, &xnu_path, xnu_off);
    write_private(&out.join("sapd.log"), sapd_delta.as_bytes())?;
    write_private(&out.join("xnuhost.log"), xnu_delta.as_bytes())?;

    let cache = auto_dyld_cache(args.dyld_cache.as_deref());
    let (traces, bytes) = pulllog::pull_music_window(
        &adb,
        out,
        since_epoch.saturating_sub(2),
        &since_utc,
        cache.as_deref(),
        (!session_pid.is_empty()).then_some(session_pid.as_str()),
    )?;
    let ioslog = fs::read_to_string(out.join("ioslog.txt")).unwrap_or_default();
    let elapsed_ms = Some(started.elapsed().as_millis() as u64);

    let v = classify_apple_music(args.mode, &health, &sapd_delta, &ioslog, &xnu_delta, elapsed_ms);
    let report_text = format_text(&v, out);
    write_private(&out.join("report.txt"), report_text.as_bytes())?;
    write_private(&out.join("report.json"), format_json(&v, out)?.as_bytes())?;
    eprintln!("apple-music: pulled {traces} recent trace(s) ({bytes} B) since {since_utc}");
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
        let v = classify_apple_music(Mode::Radio, HEALTH_OK, sapd, ioslog, "", Some(4200));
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
        let v = classify_apple_music(Mode::Stream, HEALTH_OK, "", ioslog, "", Some(5100));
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
        let xnu = "[283000.100] xnuhost I oneios-audio: AudioTrack running frames=48000\n";
        let v = classify_apple_music(Mode::Radio, HEALTH_OK, sapd, ioslog, xnu, Some(5100));
        assert!(v.passed, "expected pass, got blocker {:?}", v.blocking_stage);
        assert_eq!(v.lskd_sigill_count, 0);
    }
}
