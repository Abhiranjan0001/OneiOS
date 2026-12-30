// SPDX-License-Identifier: MIT
//! Automated Voice Memos and Siri microphone test/benchmark runner and offline log classifier.
//!
//! Both live runs (`phone benchmark voice-memos OUT_DIR`, `phone benchmark siri OUT_DIR`,
//! `phone benchmark mic-suite OUT_DIR`) and offline post-mortem checks (`--analyze DIR`) share the exact same
//! pure-Rust classifier (`classify_voice_memos`, `classify_siri`).

use super::{guard, read_device, snap, stamp, CASE_STOP, LIMIT};
use crate::{
    adb::{session_check_script, Adb},
    log, pulllog, session, snapshot,
};
use anyhow::{anyhow, bail, ensure, Context, Result};
use regex::Regex;
use std::{
    fmt::Write as _,
    fs::{self, DirBuilder, OpenOptions},
    io::Write as _,
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::{Path, PathBuf},
    time::Duration,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub enum OpenVia {
    /// Swipe down Spotlight on Home, type the app name over the native keyboard link, and tap the top result.
    Spotlight,
    /// Tap an explicit Home Screen icon coordinate (`--app-xy X,Y`).
    Coords,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub enum SiriTrigger {
    /// Swipe down Spotlight, type "Siri", and tap the top result.
    Spotlight,
    /// Hold the guest side/power button (`pmic_pwrkey`) for 1.0 s inside verified Android takeover.
    SideButton,
    /// Tap an explicit Siri shortcut/icon coordinate (`--siri-xy X,Y`).
    Coords,
}

#[derive(clap::Args, Debug, Clone)]
pub struct VoiceMemosArgs {
    /// Output directory for a live phone run (created privately with mode 0700).
    #[arg(value_name = "OUT_DIR", required_unless_present = "analyze", conflicts_with = "analyze")]
    pub out: Option<PathBuf>,
    /// Analyze a saved directory containing `xnuhost.log` and `ioslog.txt` offline (no phone required).
    #[arg(long, value_name = "DIR")]
    pub analyze: Option<PathBuf>,
    /// Recording duration in seconds (default 4, range 1..=60).
    #[arg(long, default_value_t = 4, value_parser = clap::value_parser!(u64).range(1..=60))]
    pub record_secs: u64,
    /// How to open Voice Memos during a live run.
    #[arg(long, value_enum, default_value = "spotlight")]
    pub open_via: OpenVia,
    /// Home Screen icon coordinate `X,Y` in 1..99 percent (required when `--open-via coords`).
    #[arg(long, value_name = "X,Y", value_parser = parse_xy)]
    pub app_xy: Option<(f64, f64)>,
    /// Top Spotlight result tap coordinate `X,Y` in 1..99 percent (default `50,24`).
    #[arg(long, value_name = "X,Y", value_parser = parse_xy, default_value = "50,24")]
    pub spotlight_result_xy: (f64, f64),
    /// Record button coordinate `X,Y` in 1..99 percent (default `50,88.5`).
    #[arg(long, value_name = "X,Y", value_parser = parse_xy, default_value = "50,88.5")]
    pub record_xy: (f64, f64),
    /// Stop button coordinate `X,Y` in 1..99 percent (defaults to `--record-xy`).
    #[arg(long, value_name = "X,Y", value_parser = parse_xy)]
    pub stop_xy: Option<(f64, f64)>,
    /// Skip capturing before/during/after iOS screenshots.
    #[arg(long)]
    pub no_screenshots: bool,
    /// Emit structured JSON instead of plain text.
    #[arg(long)]
    pub json: bool,
}

#[derive(clap::Args, Debug, Clone)]
pub struct SiriArgs {
    /// Output directory for a live phone run (created privately with mode 0700).
    #[arg(value_name = "OUT_DIR", required_unless_present = "analyze", conflicts_with = "analyze")]
    pub out: Option<PathBuf>,
    /// Analyze a saved directory containing `xnuhost.log` and `ioslog.txt` offline (no phone required).
    #[arg(long, value_name = "DIR")]
    pub analyze: Option<PathBuf>,
    /// Bounded Siri listening window in seconds (default 4, range 1..=30).
    #[arg(long, default_value_t = 4, value_parser = clap::value_parser!(u64).range(1..=30))]
    pub listen_secs: u64,
    /// How to invoke Siri during a live run.
    #[arg(long, value_enum, default_value = "spotlight")]
    pub trigger: SiriTrigger,
    /// Coordinate `X,Y` in 1..99 percent (required when `--trigger coords`).
    #[arg(long, value_name = "X,Y", value_parser = parse_xy)]
    pub siri_xy: Option<(f64, f64)>,
    /// Top Spotlight result tap coordinate `X,Y` in 1..99 percent (default `50,24`).
    #[arg(long, value_name = "X,Y", value_parser = parse_xy, default_value = "50,24")]
    pub spotlight_result_xy: (f64, f64),
    /// Skip capturing before/during/after iOS screenshots.
    #[arg(long)]
    pub no_screenshots: bool,
    /// Emit structured JSON instead of plain text.
    #[arg(long)]
    pub json: bool,
}

#[derive(clap::Args, Debug, Clone)]
pub struct MicSuiteArgs {
    /// Output directory for a live suite run (`voice-memos/` and `siri/` created inside).
    #[arg(value_name = "OUT_DIR", required_unless_present = "analyze", conflicts_with = "analyze")]
    pub out: Option<PathBuf>,
    /// Analyze a saved suite directory containing `voice-memos/` and `siri/` offline.
    #[arg(long, value_name = "DIR")]
    pub analyze: Option<PathBuf>,
    /// Voice Memos recording duration in seconds (default 4).
    #[arg(long, default_value_t = 4, value_parser = clap::value_parser!(u64).range(1..=60))]
    pub record_secs: u64,
    /// Siri listening window in seconds (default 4).
    #[arg(long, default_value_t = 4, value_parser = clap::value_parser!(u64).range(1..=30))]
    pub listen_secs: u64,
    /// How to open Voice Memos during a live run.
    #[arg(long, value_enum, default_value = "spotlight")]
    pub open_via: OpenVia,
    /// Voice Memos Home Screen icon coordinate `X,Y` in 1..99 percent (required when `--open-via coords`).
    #[arg(long, value_name = "X,Y", value_parser = parse_xy)]
    pub app_xy: Option<(f64, f64)>,
    /// Voice Memos Record button coordinate `X,Y` in 1..99 percent (default `50,88.5`).
    #[arg(long, value_name = "X,Y", value_parser = parse_xy, default_value = "50,88.5")]
    pub record_xy: (f64, f64),
    /// Voice Memos Stop button coordinate `X,Y` in 1..99 percent (defaults to `--record-xy`).
    #[arg(long, value_name = "X,Y", value_parser = parse_xy)]
    pub stop_xy: Option<(f64, f64)>,
    /// How to invoke Siri during a live run.
    #[arg(long, value_enum, default_value = "spotlight")]
    pub siri_trigger: SiriTrigger,
    /// Siri coordinate `X,Y` in 1..99 percent (required when `--siri-trigger coords`).
    #[arg(long, value_name = "X,Y", value_parser = parse_xy)]
    pub siri_xy: Option<(f64, f64)>,
    /// Top Spotlight result tap coordinate `X,Y` in 1..99 percent (default `50,24`).
    #[arg(long, value_name = "X,Y", value_parser = parse_xy, default_value = "50,24")]
    pub spotlight_result_xy: (f64, f64),
    /// Skip capturing before/during/after iOS screenshots.
    #[arg(long)]
    pub no_screenshots: bool,
    /// Emit structured JSON instead of plain text.
    #[arg(long)]
    pub json: bool,
}

/// Parse `"X,Y"` screen percentage coordinates (each finite and in `1.0..=99.0`).
pub fn parse_xy(s: &str) -> Result<(f64, f64)> {
    let (xs, ys) = s.split_once(',').ok_or_else(|| anyhow!("expected X,Y percentages, got {s:?}"))?;
    let x: f64 = xs.trim().parse().with_context(|| format!("invalid X percentage {xs:?}"))?;
    let y: f64 = ys.trim().parse().with_context(|| format!("invalid Y percentage {ys:?}"))?;
    if !x.is_finite() || !y.is_finite() || !(1.0..=99.0).contains(&x) || !(1.0..=99.0).contains(&y) {
        bail!("coordinates must be finite percentages in 1..=99 (got {x}, {y})");
    }
    Ok((x, y))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CheckResult {
    pub id: &'static str,
    pub title: &'static str,
    pub passed: bool,
    pub detail: String,
    pub evidence: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MicMetrics {
    pub open_to_capture_ms: Option<u64>,
    pub capture_asked_ms: Option<u64>,
    pub capture_frames: Option<u64>,
    pub recording_duration_s: Option<f64>,
    pub peak_pcm: Option<u32>,
    pub peak_pcm_scale: Option<u32>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MicVerdict {
    pub test: &'static str,
    pub passed: bool,
    pub failure_stage: Option<String>,
    pub metrics: MicMetrics,
    pub checks: Vec<CheckResult>,
}

impl MicVerdict {
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "test": self.test,
            "verdict": if self.passed { "PASS" } else { "FAIL" },
            "passed": self.passed,
            "failure_stage": self.failure_stage,
            "metrics": {
                "open_to_capture_ms": self.metrics.open_to_capture_ms,
                "capture_asked_ms": self.metrics.capture_asked_ms,
                "capture_frames": self.metrics.capture_frames,
                "recording_duration_s": self.metrics.recording_duration_s,
                "peak_pcm": self.metrics.peak_pcm,
                "peak_pcm_scale": self.metrics.peak_pcm_scale,
            },
            "checks": self.checks.iter().map(|c| {
                serde_json::json!({
                    "id": c.id,
                    "title": c.title,
                    "passed": c.passed,
                    "detail": c.detail,
                    "evidence": c.evidence,
                })
            }).collect::<Vec<_>>(),
        })
    }

    pub fn format_text(&self) -> String {
        let mut out = String::new();
        let _ = writeln!(out, "{}: {}", self.test, if self.passed { "PASS" } else { "FAIL" });
        if let Some(stage) = &self.failure_stage {
            let _ = writeln!(out, "  failure stage: {stage}");
        }
        let mut metric_parts = Vec::new();
        if let Some(ms) = self.metrics.open_to_capture_ms {
            metric_parts.push(format!("open-to-capture {ms} ms"));
        }
        if let Some(ms) = self.metrics.capture_asked_ms {
            metric_parts.push(format!("capture-ask {ms} ms"));
        }
        if let Some(frames) = self.metrics.capture_frames {
            metric_parts.push(format!("frames {frames}"));
        }
        if let Some(dur) = self.metrics.recording_duration_s {
            metric_parts.push(format!("duration {dur:.1} s"));
        }
        if let Some(pk) = self.metrics.peak_pcm {
            let scale = self.metrics.peak_pcm_scale.unwrap_or(32768);
            metric_parts.push(format!("peak PCM {pk}/{scale}"));
        }
        if !metric_parts.is_empty() {
            let _ = writeln!(out, "  metrics: {}", metric_parts.join(", "));
        }
        for c in &self.checks {
            let _ = writeln!(out, "  [{}] {}: {}", if c.passed { "PASS" } else { "FAIL" }, c.id, c.detail);
            for line in c.evidence.iter().take(4) {
                let _ = writeln!(out, "        {line}");
            }
        }
        out
    }
}

/// Optional monotonic time window (`start_s`, `end_s`) recorded by a live run in `window.tsv`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TimeWindow {
    pub start_s: Option<f64>,
    pub end_s: Option<f64>,
}

impl TimeWindow {
    fn contains(&self, t: Option<f64>) -> bool {
        let Some(t) = t else { return true };
        if let Some(a) = self.start_s {
            if t + 0.5 < a {
                return false;
            }
        }
        if let Some(b) = self.end_s {
            if t > b + 3.0 {
                return false;
            }
        }
        true
    }
}

fn push_capped(dst: &mut Vec<String>, line: &str, max: usize) {
    if dst.len() < max {
        dst.push(line.trim().to_owned());
    }
}

/// Extract host-side mic telemetry from `xnuhost.log`.
struct HostMicSignals {
    demand_lines: Vec<String>,
    demand_errors: Vec<String>,
    first_demand_ts: Option<f64>,
    capture_asked_ms: Option<u64>,
    audio_record_lines: Vec<String>,
    audio_record_errors: Vec<String>,
    ended_lines: Vec<String>,
    frames_to_ios: Option<u64>,
    running_frames: Option<u64>,
    recording_duration_s: Option<f64>,
    peak_pcm: Option<(u32, u32)>,
}

fn parse_host_mic(xnuhost_log: &str, window: TimeWindow) -> HostMicSignals {
    let re_ask = Regex::new(r"ikernel: mic: iOS started recording: capture asked in ([0-9]+) ms").unwrap();
    let re_ended =
        Regex::new(r"ikernel: mic: recording ended after ([0-9]+(?:\.[0-9]+)?) s: ([0-9]+) frames to iOS").unwrap();
    let re_running = Regex::new(
        r"oneios-audio: microphone (?:running|stopped|paused|ended)[^:]*: ([0-9]+(?:\.[0-9]+)?) s, ([0-9]+) frames",
    )
    .unwrap();
    let re_peak = Regex::new(r"mic PCM peak ([0-9]+)/([0-9]+)").unwrap();

    let mut sig = HostMicSignals {
        demand_lines: Vec::new(),
        demand_errors: Vec::new(),
        first_demand_ts: None,
        capture_asked_ms: None,
        audio_record_lines: Vec::new(),
        audio_record_errors: Vec::new(),
        ended_lines: Vec::new(),
        frames_to_ios: None,
        running_frames: None,
        recording_duration_s: None,
        peak_pcm: None,
    };

    for line in xnuhost_log.lines() {
        let ts = stamp(line);
        let in_win = window.contains(ts);
        let lower = line.to_ascii_lowercase();

        // Boot-time shared AudioRecord preparation can happen before the test window; running/errors happen in-window.
        if line.contains("oneios-audio: microphone:") || line.contains("oneios-audio: microphone ") {
            let is_err = lower.contains("failed")
                || lower.contains("error")
                || lower.contains("cannot")
                || lower.contains("errno");
            if is_err {
                if in_win {
                    push_capped(&mut sig.audio_record_errors, line, 6);
                }
            } else if line.contains("shared AudioRecord")
                || (in_win && (line.contains("microphone running") || line.contains("microphone stopped")))
            {
                push_capped(&mut sig.audio_record_lines, line, 6);
            }
            if in_win {
                if let Some(c) = re_running.captures(line) {
                    if let Ok(frames) = c[2].parse::<u64>() {
                        sig.running_frames = Some(sig.running_frames.map_or(frames, |p| p.max(frames)));
                    }
                    if sig.recording_duration_s.is_none() {
                        if let Ok(dur) = c[1].parse::<f64>() {
                            sig.recording_duration_s = Some(dur);
                        }
                    }
                }
                if let Some(c) = re_peak.captures(line) {
                    if let (Ok(pk), Ok(sc)) = (c[1].parse::<u32>(), c[2].parse::<u32>()) {
                        sig.peak_pcm = Some(match sig.peak_pcm {
                            Some((prev, psc)) if prev >= pk => (prev, psc),
                            _ => (pk, sc),
                        });
                    }
                }
            }
        }

        if !in_win {
            continue;
        }
        if line.contains("ikernel: mic: iOS started recording") {
            push_capped(&mut sig.demand_lines, line, 6);
            if sig.first_demand_ts.is_none() {
                sig.first_demand_ts = ts;
            }
            if let Some(c) = re_ask.captures(line) {
                if let Ok(ms) = c[1].parse::<u64>() {
                    sig.capture_asked_ms = Some(sig.capture_asked_ms.map_or(ms, |p| p.min(ms)));
                }
            }
        }
        if line.contains("ikernel: mic: cannot start the capture")
            || line.contains("ikernel: mic: the capture helper is gone")
            || line.contains("ikernel: mic: off:")
        {
            push_capped(&mut sig.demand_errors, line, 6);
        }
        if let Some(c) = re_ended.captures(line) {
            push_capped(&mut sig.ended_lines, line, 6);
            if let Ok(dur) = c[1].parse::<f64>() {
                sig.recording_duration_s = Some(dur);
            }
            if let Ok(frames) = c[2].parse::<u64>() {
                sig.frames_to_ios = Some(sig.frames_to_ios.map_or(frames, |p| p.saturating_add(frames)));
            }
        }
    }
    sig
}

fn check_digital_mic(ioslog: &str, xnuhost_log: &str) -> CheckResult {
    let mut ready_ev = Vec::new();
    let mut err_ev = Vec::new();
    for line in ioslog.lines().chain(xnuhost_log.lines()) {
        if !line.contains("DigitalMic") {
            continue;
        }
        if line.contains("endpoint open failed") || line.contains("open failed") {
            push_capped(&mut err_ev, line, 4);
        } else if line.contains("device 'DigitalMic': input ready")
            || line.contains("DigitalMic: published")
            || (line.contains("activating device") && line.contains("DigitalMic"))
            || line.contains("DigitalMic: ") && line.contains("data source")
        {
            push_capped(&mut ready_ev, line, 4);
        }
    }
    if !err_ev.is_empty() {
        return CheckResult {
            id: "digital_mic_published",
            title: "DigitalMic published in audiomxd",
            passed: false,
            detail: "DigitalMic endpoint open failed in audiomxd".to_owned(),
            evidence: err_ev,
        };
    }
    if !ready_ev.is_empty() {
        return CheckResult {
            id: "digital_mic_published",
            title: "DigitalMic published in audiomxd",
            passed: true,
            detail: "DigitalMic input ready / activated in audiomxd".to_owned(),
            evidence: ready_ev,
        };
    }
    CheckResult {
        id: "digital_mic_published",
        title: "DigitalMic published in audiomxd",
        passed: false,
        detail: if ioslog.trim().is_empty() {
            "ioslog.txt is empty or missing; no DigitalMic publication line found".to_owned()
        } else {
            "no DigitalMic input ready / published / activating device line found in ioslog".to_owned()
        },
        evidence: Vec::new(),
    }
}

fn compute_open_to_capture_ms(window: TimeWindow, sig: &HostMicSignals) -> Option<u64> {
    match (window.start_s, sig.first_demand_ts) {
        (Some(start), Some(cap)) if cap >= start => Some(((cap - start) * 1000.0).round() as u64),
        _ => sig.capture_asked_ms,
    }
}

/// Pure offline classifier for a Voice Memos microphone test.
pub fn classify_voice_memos(xnuhost_log: &str, ioslog: &str, window: TimeWindow) -> MicVerdict {
    let sig = parse_host_mic(xnuhost_log, window);

    // 1. DigitalMic published in audiomxd
    let c1 = check_digital_mic(ioslog, xnuhost_log);

    // 2. Host mic demand triggered
    let c2 = if !sig.demand_errors.is_empty() {
        CheckResult {
            id: "host_mic_demand",
            title: "Host mic demand triggered",
            passed: false,
            detail: "xnuhost reported a mic capture error".to_owned(),
            evidence: sig.demand_errors.clone(),
        }
    } else if !sig.demand_lines.is_empty() {
        let ask = sig.capture_asked_ms.map(|ms| format!(" (capture asked in {ms} ms)")).unwrap_or_default();
        CheckResult {
            id: "host_mic_demand",
            title: "Host mic demand triggered",
            passed: true,
            detail: format!("iOS started recording demand seen{ask}"),
            evidence: sig.demand_lines.clone(),
        }
    } else {
        CheckResult {
            id: "host_mic_demand",
            title: "Host mic demand triggered",
            passed: false,
            detail: "no `ikernel: mic: iOS started recording` line observed in xnuhost.log".to_owned(),
            evidence: Vec::new(),
        }
    };

    // 3. Host oneios-audio started AudioRecord capture without error
    let c3 = if !sig.audio_record_errors.is_empty() {
        CheckResult {
            id: "audio_record_started",
            title: "Host AudioRecord capture started without error",
            passed: false,
            detail: "oneios-audio reported a microphone error".to_owned(),
            evidence: sig.audio_record_errors.clone(),
        }
    } else if !sig.audio_record_lines.is_empty() {
        CheckResult {
            id: "audio_record_started",
            title: "Host AudioRecord capture started without error",
            passed: true,
            detail: "oneios-audio shared AudioRecord / microphone capture active without error".to_owned(),
            evidence: sig.audio_record_lines.clone(),
        }
    } else {
        CheckResult {
            id: "audio_record_started",
            title: "Host AudioRecord capture started without error",
            passed: false,
            detail: "no `oneios-audio: microphone: shared AudioRecord` or `microphone running` line in xnuhost.log"
                .to_owned(),
            evidence: Vec::new(),
        }
    };

    // 4. Non-zero audio frames delivered to iOS
    let frames = sig.frames_to_ios.or(sig.running_frames);
    let peak_note = sig.peak_pcm.map(|(pk, sc)| format!(", mic PCM peak {pk}/{sc}")).unwrap_or_default();
    let c4 = match frames {
        Some(n) if n > 0 => {
            let mut ev = sig.ended_lines.clone();
            if ev.is_empty() {
                ev = sig.audio_record_lines.clone();
            }
            CheckResult {
                id: "audio_frames_delivered",
                title: "Non-zero audio frames delivered to iOS",
                passed: true,
                detail: format!("{n} audio frames delivered to iOS{peak_note}"),
                evidence: ev,
            }
        }
        Some(0) => CheckResult {
            id: "audio_frames_delivered",
            title: "Non-zero audio frames delivered to iOS",
            passed: false,
            detail: format!("recording ended with 0 frames delivered to iOS{peak_note}"),
            evidence: sig.ended_lines.clone(),
        },
        None => CheckResult {
            id: "audio_frames_delivered",
            title: "Non-zero audio frames delivered to iOS",
            passed: false,
            detail: "no `ikernel: mic: recording ended ... frames to iOS` line observed".to_owned(),
            evidence: Vec::new(),
        },
        _ => unreachable!(),
    };

    // 5. Voice Memos app launched without crash / audio-route / AVAudioRecorder / CaptureSession / FileCoordinator error
    let mut vm_seen = Vec::new();
    let mut vm_errors = Vec::new();
    for line in ioslog.lines() {
        let lower = line.to_ascii_lowercase();
        let mentions_vm =
            line.contains("VoiceMemos") || line.contains("com.apple.VoiceMemos") || line.contains("voicememod");
        let mentions_audio_api = line.contains("AVAudioSession")
            || line.contains("AVAudioRecorder")
            || line.contains("AURemoteIO")
            || line.contains("kAudioSessionError");
        if mentions_vm {
            push_capped(&mut vm_seen, line, 4);
        }
        let is_vm_specific_err = line.contains("VoiceMemos.CaptureSessionRecorder.CaptureSessionRecorderError")
            || line.contains("CaptureSessionRecorderError")
            || line.contains("voicememod.DaemonFileCoordinator.DaemonFileCoordinatorError")
            || line.contains("DaemonFileCoordinatorError");
        let is_crash = mentions_vm
            && (lower.contains("crash")
                || lower.contains("exc_bad_access")
                || lower.contains("exc_crash")
                || lower.contains("terminating")
                || lower.contains("memorystatus: killing")
                || line.contains(" Fault "));
        let is_audio_err = (mentions_vm || mentions_audio_api)
            && (line.contains("kAudioSessionError")
                || (line.contains("AURemoteIO")
                    && (lower.contains("error")
                        || lower.contains("fail")
                        || line.contains("-10851")
                        || line.contains("-66637")
                        || line.contains("-50")))
                || ((line.contains("AVAudioSession") || line.contains("AVAudioRecorder"))
                    && (lower.contains("error") || lower.contains("failed") || line.contains("OSStatus = -")))
                || (mentions_vm && (lower.contains("audio route") && lower.contains("fail"))));
        if is_vm_specific_err || is_crash || is_audio_err {
            push_capped(&mut vm_errors, line, 6);
        }
    }
    let c5 = if ioslog.trim().is_empty() {
        CheckResult {
            id: "voice_memos_healthy",
            title: "Voice Memos launched without crash or audio-route error",
            passed: false,
            detail: "ioslog.txt is empty or missing; cannot verify Voice Memos health".to_owned(),
            evidence: Vec::new(),
        }
    } else if !vm_errors.is_empty() {
        let headline = if vm_errors.iter().any(|l| l.contains("CaptureSessionRecorderError")) {
            "VoiceMemos.CaptureSessionRecorder.CaptureSessionRecorderError"
        } else if vm_errors.iter().any(|l| l.contains("DaemonFileCoordinatorError")) {
            "voicememod.DaemonFileCoordinator.DaemonFileCoordinatorError"
        } else {
            "Voice Memos / audio-route error"
        };
        CheckResult {
            id: "voice_memos_healthy",
            title: "Voice Memos launched without crash or audio-route error",
            passed: false,
            detail: format!("{headline} ({} error line(s))", vm_errors.len()),
            evidence: vm_errors,
        }
    } else if vm_seen.is_empty() {
        CheckResult {
            id: "voice_memos_healthy",
            title: "Voice Memos launched without crash or audio-route error",
            passed: false,
            detail: "no VoiceMemos activity observed in ioslog.txt".to_owned(),
            evidence: Vec::new(),
        }
    } else {
        CheckResult {
            id: "voice_memos_healthy",
            title: "Voice Memos launched without crash or audio-route error",
            passed: true,
            detail: "Voice Memos active with no crash, AURemoteIO, AVAudioSession, AVAudioRecorder, CaptureSessionRecorderError, or DaemonFileCoordinatorError".to_owned(),
            evidence: vm_seen,
        }
    };

    let checks = vec![c1, c2, c3, c4, c5];
    let failure_stage = checks.iter().find(|c| !c.passed).map(|c| format!("{}: {}", c.id, c.detail));
    let passed = failure_stage.is_none();
    let metrics = MicMetrics {
        open_to_capture_ms: compute_open_to_capture_ms(window, &sig),
        capture_asked_ms: sig.capture_asked_ms,
        capture_frames: frames,
        recording_duration_s: sig.recording_duration_s,
        peak_pcm: sig.peak_pcm.map(|(pk, _)| pk),
        peak_pcm_scale: sig.peak_pcm.map(|(_, sc)| sc),
    };
    MicVerdict { test: "voice-memos", passed, failure_stage, metrics, checks }
}

/// Pure offline classifier for a Siri microphone test.
pub fn classify_siri(xnuhost_log: &str, ioslog: &str, window: TimeWindow) -> MicVerdict {
    let sig = parse_host_mic(xnuhost_log, window);
    let digital_mic = check_digital_mic(ioslog, xnuhost_log);

    // 1. Siri UI / assistantd / corespeechd activation seen
    let mut siri_activation = Vec::new();
    let mut speech_errors = Vec::new();

    for line in ioslog.lines() {
        let lower = line.to_ascii_lowercase();
        let is_siri_domain = line.contains("com.apple.siri.activation")
            || line.contains("assistantd")
            || line.contains("corespeechd")
            || line.contains("SiriUI")
            || line.contains("SiriActivation")
            || line.contains("Siri[")
            || line.contains("SiriAudioSupport")
            || line.contains("CoreSpeech")
            || line.contains("CSAudioRecorder")
            || line.contains("AVVoiceController");

        if line.contains("com.apple.siri.activation")
            || line.contains("SiriActivation")
            || line.contains("SiriUI")
            || line.contains("Siri[")
            || line.contains("assistantd")
            || line.contains("corespeechd")
        {
            push_capped(&mut siri_activation, line, 6);
        }

        // Explicit speech / audio capture error detection
        let uod_err = line.contains("Device does not support full Siri UoD");
        let audio_component_err = (line.contains("AVVoiceController")
            || line.contains("CSAudioRecorder")
            || line.contains("CoreSpeech")
            || line.contains("SiriAudioSupport"))
            && (lower.contains("error")
                || lower.contains("fail")
                || lower.contains("invalid")
                || lower.contains("unable")
                || lower.contains("denied")
                || line.contains(" Fault ")
                || line.contains(" Error ")
                || line.contains("code=")
                || line.contains("OSStatus"));
        let generic_siri_audio_err = is_siri_domain
            && (line.contains("kAudioSessionError")
                || line.contains("AURemoteIO")
                || line.contains("Error Domain=")
                || lower.contains("failed to start recording")
                || lower.contains("audio session failed"));

        if uod_err || audio_component_err || generic_siri_audio_err {
            push_capped(&mut speech_errors, line, 8);
        }
    }

    let c1 = if ioslog.trim().is_empty() {
        CheckResult {
            id: "siri_activation",
            title: "Siri / assistantd / corespeechd activation observed",
            passed: false,
            detail: "ioslog.txt is empty or missing; no Siri activation observed".to_owned(),
            evidence: Vec::new(),
        }
    } else if !siri_activation.is_empty() {
        CheckResult {
            id: "siri_activation",
            title: "Siri / assistantd / corespeechd activation observed",
            passed: true,
            detail: "Siri / assistantd / corespeechd activation seen in ioslog".to_owned(),
            evidence: siri_activation,
        }
    } else {
        CheckResult {
            id: "siri_activation",
            title: "Siri / assistantd / corespeechd activation observed",
            passed: false,
            detail: "no Siri / com.apple.siri.activation / assistantd / corespeechd activity in ioslog".to_owned(),
            evidence: Vec::new(),
        }
    };

    // 2. Microphone capture started (demand + AudioRecord + DigitalMic)
    let frames = sig.frames_to_ios.or(sig.running_frames);
    let mut mic_ev = Vec::new();
    mic_ev.extend(sig.demand_lines.iter().take(2).cloned());
    mic_ev.extend(sig.audio_record_lines.iter().take(2).cloned());
    mic_ev.extend(digital_mic.evidence.iter().take(1).cloned());
    let c2 = if !sig.demand_errors.is_empty() || !sig.audio_record_errors.is_empty() {
        let mut errs = sig.demand_errors.clone();
        errs.extend(sig.audio_record_errors.clone());
        CheckResult {
            id: "mic_capture_started",
            title: "Microphone capture started",
            passed: false,
            detail: "host mic capture reported an error".to_owned(),
            evidence: errs,
        }
    } else if !digital_mic.passed {
        CheckResult {
            id: "mic_capture_started",
            title: "Microphone capture started",
            passed: false,
            detail: format!("DigitalMic not ready: {}", digital_mic.detail),
            evidence: digital_mic.evidence,
        }
    } else if sig.demand_lines.is_empty() {
        CheckResult {
            id: "mic_capture_started",
            title: "Microphone capture started",
            passed: false,
            detail: "Siri did not trigger `ikernel: mic: iOS started recording`".to_owned(),
            evidence: mic_ev,
        }
    } else if sig.audio_record_lines.is_empty() {
        CheckResult {
            id: "mic_capture_started",
            title: "Microphone capture started",
            passed: false,
            detail: "host `oneios-audio` AudioRecord capture not observed".to_owned(),
            evidence: mic_ev,
        }
    } else if frames == Some(0) {
        CheckResult {
            id: "mic_capture_started",
            title: "Microphone capture started",
            passed: false,
            detail: "mic capture ended with 0 frames delivered to iOS".to_owned(),
            evidence: sig.ended_lines.clone(),
        }
    } else {
        let frames_str = frames.map(|n| format!(", {n} frames")).unwrap_or_default();
        let pk_str = sig.peak_pcm.map(|(pk, sc)| format!(", peak PCM {pk}/{sc}")).unwrap_or_default();
        CheckResult {
            id: "mic_capture_started",
            title: "Microphone capture started",
            passed: true,
            detail: format!("DigitalMic + host AudioRecord capture active{frames_str}{pk_str}"),
            evidence: mic_ev,
        }
    };

    // 3. No speech / audio capture errors
    let c3 = if !speech_errors.is_empty() {
        let headline = if speech_errors.iter().any(|l| l.contains("Device does not support full Siri UoD")) {
            "Device does not support full Siri UoD"
        } else if speech_errors.iter().any(|l| l.contains("AVVoiceController")) {
            "AVVoiceController error"
        } else if speech_errors.iter().any(|l| l.contains("CSAudioRecorder")) {
            "CSAudioRecorder error"
        } else if speech_errors.iter().any(|l| l.contains("SiriAudioSupport")) {
            "SiriAudioSupport error"
        } else if speech_errors.iter().any(|l| l.contains("CoreSpeech")) {
            "CoreSpeech error"
        } else {
            "Siri audio capture error"
        };
        CheckResult {
            id: "no_speech_capture_errors",
            title: "No Siri speech/audio capture errors",
            passed: false,
            detail: format!("{headline} ({} error line(s))", speech_errors.len()),
            evidence: speech_errors,
        }
    } else {
        CheckResult {
            id: "no_speech_capture_errors",
            title: "No Siri speech/audio capture errors",
            passed: true,
            detail: "no Siri UoD, AVVoiceController, CSAudioRecorder, CoreSpeech, or SiriAudioSupport errors detected"
                .to_owned(),
            evidence: Vec::new(),
        }
    };

    let checks = vec![c1, c2, c3];
    // Prefer surfacing explicit speech/audio errors when Siri activated and failed before starting mic capture.
    let failure_stage = if !checks[0].passed {
        Some(format!("{}: {}", checks[0].id, checks[0].detail))
    } else if !checks[2].passed {
        Some(format!("{}: {}", checks[2].id, checks[2].detail))
    } else if !checks[1].passed {
        Some(format!("{}: {}", checks[1].id, checks[1].detail))
    } else {
        None
    };
    let passed = failure_stage.is_none();
    let metrics = MicMetrics {
        open_to_capture_ms: compute_open_to_capture_ms(window, &sig),
        capture_asked_ms: sig.capture_asked_ms,
        capture_frames: frames,
        recording_duration_s: sig.recording_duration_s,
        peak_pcm: sig.peak_pcm.map(|(pk, _)| pk),
        peak_pcm_scale: sig.peak_pcm.map(|(_, sc)| sc),
    };
    MicVerdict { test: "siri", passed, failure_stage, metrics, checks }
}

fn read_window_tsv(dir: &Path) -> TimeWindow {
    let Ok(raw) = fs::read_to_string(dir.join("window.tsv")) else { return TimeWindow::default() };
    for line in raw.lines() {
        let mut parts = line.split('\t');
        let (Some(a), Some(b)) = (parts.next(), parts.next()) else { continue };
        let start_s = a.trim().parse::<f64>().ok().filter(|v| v.is_finite());
        let end_s = b.trim().parse::<f64>().ok().filter(|v| v.is_finite());
        if start_s.is_some() || end_s.is_some() {
            return TimeWindow { start_s, end_s };
        }
    }
    TimeWindow::default()
}

fn load_dir_logs(dir: &Path) -> Result<(String, String, TimeWindow)> {
    let xnuhost_path = dir.join("xnuhost.log");
    let xnuhost_log =
        fs::read_to_string(&xnuhost_path).with_context(|| format!("reading {}", xnuhost_path.display()))?;
    let ioslog_path = dir.join("ioslog.txt");
    let ioslog = match fs::read_to_string(&ioslog_path) {
        Ok(s) => s,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e).with_context(|| format!("reading {}", ioslog_path.display())),
    };
    let window = read_window_tsv(dir);
    Ok((xnuhost_log, ioslog, window))
}

fn save_private(out: &Path, name: &str, data: &str) -> Result<()> {
    OpenOptions::new()
        .mode(0o600)
        .create(true)
        .truncate(true)
        .write(true)
        .open(out.join(name))
        .with_context(|| format!("writing {}", out.join(name).display()))?
        .write_all(data.as_bytes())?;
    Ok(())
}

fn create_private_dir(dir: &Path) -> Result<()> {
    DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
        .with_context(|| format!("creating private output directory {}", dir.display()))
}

fn latest_stamp(raw: &str) -> Option<f64> {
    raw.lines().filter_map(stamp).reduce(f64::max)
}

fn try_screenshot(adb: &Adb, out: &Path, filename: &str, skip: bool) {
    if skip {
        return;
    }
    let target = out.join(filename);
    if let Err(err) = snapshot::run(adb, &target) {
        let note = format!("{filename}: screenshot skipped ({err:#})\n");
        eprintln!("mic benchmark: {note}");
        if let Ok(mut f) = OpenOptions::new().mode(0o600).create(true).append(true).open(out.join("screenshots.log")) {
            let _ = f.write_all(note.as_bytes());
        }
    }
}

fn bounded_sleep(adb: &Adb, out: &Path, ms: u64) -> Result<()> {
    let mut remain = ms;
    while remain > 0 {
        let chunk = remain.min(3000);
        if log::sleep_or_stop(Duration::from_millis(chunk)) {
            bail!("mic benchmark interrupted");
        }
        remain -= chunk;
        let _ = guard(adb, out, CASE_STOP);
    }
    Ok(())
}

fn home_swipe(adb: &Adb) -> Result<()> {
    session::inject(adb, &session::Gesture::Swipe { x1: 50.0, y1: 99.5, x2: 50.0, y2: 60.0, steps: 12, ms: 200 })
}

fn open_via_spotlight(adb: &Adb, serial: Option<&str>, out: &Path, query: &str, result_xy: (f64, f64)) -> Result<()> {
    home_swipe(adb)?;
    bounded_sleep(adb, out, 800)?;
    session::inject(adb, &session::Gesture::Swipe { x1: 50.0, y1: 35.0, x2: 50.0, y2: 65.0, steps: 12, ms: 250 })?;
    bounded_sleep(adb, out, 900)?;
    crate::send_text(serial, query)?;
    bounded_sleep(adb, out, 900)?;
    session::inject(adb, &session::Gesture::Tap { x: result_xy.0, y: result_xy.1 })?;
    Ok(())
}

/// Strictly bounded 1.0 s hold of `pmic_pwrkey` (`KEY_POWER`) inside a verified takeover session,
/// always releasing via `trap release EXIT` (mirrors `screenshot.rs`'s `guest_chord_script`).
pub fn siri_side_button_script() -> String {
    format!(
        "OPEN=$( {} );\n{}",
        session_check_script(),
        r#"
[ "$OPEN" = open ] || { echo 'guest session closed'; exit 2; }
p=$(cat /data/local/tmp/oneios/session/xnuhost.pid 2>/dev/null)
case "$p" in ""|*[!0-9]*) exit 2 ;; esac
grep -q "xnuhost: session ABI 1, mode takeover, pid ${p}$" /data/local/tmp/oneios/session/xnuhost.log ||
grep -q 'session: Android takeover' /data/local/tmp/oneios/session/xnuhost.log ||
    { echo 'side-button trigger requires Android takeover'; exit 2; }
D=
for n in /sys/class/input/event*; do
    [ "$(cat "$n/device/name" 2>/dev/null)" = pmic_pwrkey ] || continue
    dev=/dev/input/${n##*/}
    getevent -lp "$dev" 2>/dev/null | grep -qw KEY_POWER || continue
    [ -z "$D" ] || { echo 'ambiguous power key'; exit 2; }
    D=$dev
done
[ -n "$D" ] || { echo 'no pmic_pwrkey KEY_POWER node'; exit 2; }
release() {
    set +e
    sendevent "$D" 1 116 0
    sendevent "$D" 0 0 0
}
trap release EXIT
sendevent "$D" 1 116 1 && sendevent "$D" 0 0 0
usleep 1000000
"#
    )
}

fn capture_ioslog(adb: &Adb, out: &Path) {
    // Prefer pulling the live os_log stream quickly; fall back to normal pull-log if live isn't available.
    if let Ok(live_path) = log::resolve_path(adb, "ioslog") {
        if let Ok(raw) = read_device(adb, &format!("head -c {} {live_path}", LIMIT + 1), LIMIT) {
            if !raw.is_empty() {
                let _ = save_private(out, pulllog::TEXT_FILE, &raw);
                return;
            }
        }
    }
    let out_str = out.display().to_string();
    if let Err(err) = pulllog::pull_log(adb, &out_str, "last", false, true) {
        let _ = pulllog::pull_log(adb, &out_str, "last", false, false).map_err(|e2| {
            eprintln!("mic benchmark: unable to pull ioslog ({err:#}; fallback: {e2:#})");
        });
    }
}

fn save_and_emit(out: Option<&Path>, verdict: &MicVerdict, json: bool) -> Result<()> {
    let text = verdict.format_text();
    let json_text = serde_json::to_string_pretty(&verdict.to_json())? + "\n";
    if let Some(dir) = out {
        save_private(dir, "report.txt", &text)?;
        save_private(dir, "report.json", &json_text)?;
    }
    if json {
        print!("{json_text}");
    } else {
        print!("{text}");
    }
    if !verdict.passed {
        let stage = verdict.failure_stage.as_deref().unwrap_or("unknown");
        bail!("{} FAILED ({stage})", verdict.test);
    }
    Ok(())
}

pub fn execute_voice_memos(serial: Option<&str>, args: VoiceMemosArgs) -> Result<()> {
    if let Some(dir) = args.analyze {
        let (xnuhost_log, ioslog, window) = load_dir_logs(&dir)?;
        let verdict = classify_voice_memos(&xnuhost_log, &ioslog, window);
        return save_and_emit(None, &verdict, args.json);
    }
    if args.open_via == OpenVia::Coords && args.app_xy.is_none() {
        bail!("--open-via coords requires --app-xy X,Y");
    }
    let out = args.out.as_deref().expect("clap enforces OUT_DIR");
    let adb = Adb::connect(serial)?;
    adb.need_root()?;
    ensure!(adb.session_open()?, "start an iOS session first (`oneios-tool phone switch`)");
    create_private_dir(out)?;
    log::catch_stop();

    let before_log = snap(&adb)?;
    let start_ts = latest_stamp(&before_log);

    match args.open_via {
        OpenVia::Spotlight => open_via_spotlight(&adb, serial, out, "Voice Memos", args.spotlight_result_xy)?,
        OpenVia::Coords => {
            let (x, y) = args.app_xy.unwrap();
            session::inject(&adb, &session::Gesture::Tap { x, y })?;
        }
    }
    bounded_sleep(&adb, out, 2500)?;
    try_screenshot(&adb, out, "before.png", args.no_screenshots);

    // Tap Record
    session::inject(&adb, &session::Gesture::Tap { x: args.record_xy.0, y: args.record_xy.1 })?;
    bounded_sleep(&adb, out, args.record_secs * 1000)?;
    try_screenshot(&adb, out, "during.png", args.no_screenshots);

    // Tap Stop
    let (stop_x, stop_y) = args.stop_xy.unwrap_or(args.record_xy);
    session::inject(&adb, &session::Gesture::Tap { x: stop_x, y: stop_y })?;
    bounded_sleep(&adb, out, 1500)?;
    try_screenshot(&adb, out, "after.png", args.no_screenshots);

    let after_log = snap(&adb)?;
    let end_ts = latest_stamp(&after_log);
    save_private(out, "xnuhost.log", &after_log)?;
    if after_log.starts_with(&before_log) {
        save_private(out, "xnuhost-window.log", &after_log[before_log.len()..])?;
    }
    if let (Some(a), Some(b)) = (start_ts, end_ts) {
        save_private(out, "window.tsv", &format!("{a:.3}\t{b:.3}\n"))?;
    }
    capture_ioslog(&adb, out);

    let (xnuhost_log, ioslog, window) = load_dir_logs(out)?;
    let verdict = classify_voice_memos(&xnuhost_log, &ioslog, window);
    save_and_emit(Some(out), &verdict, args.json)
}

pub fn execute_siri(serial: Option<&str>, args: SiriArgs) -> Result<()> {
    if let Some(dir) = args.analyze {
        let (xnuhost_log, ioslog, window) = load_dir_logs(&dir)?;
        let verdict = classify_siri(&xnuhost_log, &ioslog, window);
        return save_and_emit(None, &verdict, args.json);
    }
    if args.trigger == SiriTrigger::Coords && args.siri_xy.is_none() {
        bail!("--trigger coords requires --siri-xy X,Y");
    }
    let out = args.out.as_deref().expect("clap enforces OUT_DIR");
    let adb = Adb::connect(serial)?;
    adb.need_root()?;
    ensure!(adb.session_open()?, "start an iOS session first (`oneios-tool phone switch`)");
    create_private_dir(out)?;
    log::catch_stop();

    let before_log = snap(&adb)?;
    let start_ts = latest_stamp(&before_log);
    try_screenshot(&adb, out, "before.png", args.no_screenshots);

    match args.trigger {
        SiriTrigger::Spotlight => open_via_spotlight(&adb, serial, out, "Siri", args.spotlight_result_xy)?,
        SiriTrigger::SideButton => {
            adb.root_ok(&siri_side_button_script(), "holding the guest side button for Siri")?;
        }
        SiriTrigger::Coords => {
            let (x, y) = args.siri_xy.unwrap();
            session::inject(&adb, &session::Gesture::Tap { x, y })?;
        }
    }

    bounded_sleep(&adb, out, args.listen_secs * 1000)?;
    try_screenshot(&adb, out, "during.png", args.no_screenshots);

    // Dismiss Siri
    let _ = home_swipe(&adb);
    bounded_sleep(&adb, out, 1500)?;
    try_screenshot(&adb, out, "after.png", args.no_screenshots);

    let after_log = snap(&adb)?;
    let end_ts = latest_stamp(&after_log);
    save_private(out, "xnuhost.log", &after_log)?;
    if after_log.starts_with(&before_log) {
        save_private(out, "xnuhost-window.log", &after_log[before_log.len()..])?;
    }
    if let (Some(a), Some(b)) = (start_ts, end_ts) {
        save_private(out, "window.tsv", &format!("{a:.3}\t{b:.3}\n"))?;
    }
    capture_ioslog(&adb, out);

    let (xnuhost_log, ioslog, window) = load_dir_logs(out)?;
    let verdict = classify_siri(&xnuhost_log, &ioslog, window);
    save_and_emit(Some(out), &verdict, args.json)
}

pub fn execute_mic_suite(serial: Option<&str>, args: MicSuiteArgs) -> Result<()> {
    if let Some(dir) = args.analyze {
        let vm_dir = dir.join("voice-memos");
        let siri_dir = dir.join("siri");
        let (vm_xnu, vm_ios, vm_win) = load_dir_logs(&vm_dir)?;
        let (siri_xnu, siri_ios, siri_win) = load_dir_logs(&siri_dir)?;
        let vm_v = classify_voice_memos(&vm_xnu, &vm_ios, vm_win);
        let siri_v = classify_siri(&siri_xnu, &siri_ios, siri_win);
        if args.json {
            let suite = serde_json::json!({
                "suite": "mic-suite",
                "passed": vm_v.passed && siri_v.passed,
                "voice_memos": vm_v.to_json(),
                "siri": siri_v.to_json(),
            });
            println!("{}", serde_json::to_string_pretty(&suite)?);
        } else {
            print!("{}", vm_v.format_text());
            println!();
            print!("{}", siri_v.format_text());
        }
        if !vm_v.passed || !siri_v.passed {
            bail!(
                "mic-suite FAILED (voice-memos={}, siri={})",
                if vm_v.passed { "PASS" } else { "FAIL" },
                if siri_v.passed { "PASS" } else { "FAIL" }
            );
        }
        return Ok(());
    }

    let out = args.out.as_deref().expect("clap enforces OUT_DIR");
    create_private_dir(out)?;
    let vm_args = VoiceMemosArgs {
        out: Some(out.join("voice-memos")),
        analyze: None,
        record_secs: args.record_secs,
        open_via: args.open_via,
        app_xy: args.app_xy,
        spotlight_result_xy: args.spotlight_result_xy,
        record_xy: args.record_xy,
        stop_xy: args.stop_xy,
        no_screenshots: args.no_screenshots,
        json: args.json,
    };
    let siri_args = SiriArgs {
        out: Some(out.join("siri")),
        analyze: None,
        listen_secs: args.listen_secs,
        trigger: args.siri_trigger,
        siri_xy: args.siri_xy,
        spotlight_result_xy: args.spotlight_result_xy,
        no_screenshots: args.no_screenshots,
        json: args.json,
    };
    let vm_res = execute_voice_memos(serial, vm_args);
    let siri_res = execute_siri(serial, siri_args);
    match (vm_res, siri_res) {
        (Ok(()), Ok(())) => Ok(()),
        (Err(e1), Ok(())) => Err(e1),
        (Ok(()), Err(e2)) => Err(e2),
        (Err(e1), Err(e2)) => bail!("mic-suite FAILED: {e1:#}; {e2:#}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOOD_XNUHOST: &str = "\
[   10.100] xnuhost I oneios-audio: microphone: shared AudioRecord prepared in 14 ms
[  100.000] xnuhost I frame: 10 s: 100 guest frames (10.0/s)
[  102.450] xnuhost I ikernel: mic: iOS started recording: capture asked in 12 ms
[  104.500] xnuhost I oneios-audio: microphone running: 2.0 s, 96000 frames, 100 periods sent, 0 lost (xnuhost behind), 0 short, 0 xruns; mic PCM peak 14200/32768 in 96000 frames
[  106.550] xnuhost I ikernel: mic: recording ended after 4.1 s: 196800 frames to iOS, 0 read away (latency bound 1920 frames)
[  106.560] xnuhost I oneios-audio: microphone stopped: 4.1 s, 196800 frames, 205 periods sent, 0 lost, 0 short; mic PCM peak 18450/32768 in 196800 frames
";

    const GOOD_VM_IOSLOG: &str = "\
2026-12-30 01:00:05.000000Z audiomxd[45] Default [com.apple.coreaudio:driver] device 'DigitalMic': input ready
2026-12-30 01:00:05.010000Z audiomxd[45] Default [com.apple.coreaudio:hal] activating device 0x42 DigitalMic
2026-12-30 01:01:40.000000Z VoiceMemos[312] Default [com.apple.VoiceMemos:recording] starting new memo recording
2026-12-30 01:01:44.200000Z VoiceMemos[312] Default [com.apple.VoiceMemos:recording] stopped memo recording
";

    const GOOD_SIRI_IOSLOG: &str = "\
2026-12-30 01:00:05.000000Z audiomxd[45] Default [com.apple.coreaudio:driver] device 'DigitalMic': input ready
2026-12-30 01:02:00.100000Z SpringBoard[66] Default [com.apple.siri.activation:request] activating Siri UI
2026-12-30 01:02:00.180000Z assistantd[140] Default [com.apple.siri:session] starting speech request
2026-12-30 01:02:00.220000Z corespeechd[155] Default [com.apple.corespeech:audio] CSAudioRecorder started
";

    #[test]
    fn voice_memos_passes_with_full_chain_and_metrics() {
        let win = TimeWindow { start_s: Some(100.0), end_s: Some(108.0) };
        let v = classify_voice_memos(GOOD_XNUHOST, GOOD_VM_IOSLOG, win);
        assert!(v.passed, "{}", v.format_text());
        assert_eq!(v.failure_stage, None);
        assert_eq!(v.checks.len(), 5);
        assert!(v.checks.iter().all(|c| c.passed));
        assert_eq!(v.metrics.open_to_capture_ms, Some(2450));
        assert_eq!(v.metrics.capture_asked_ms, Some(12));
        assert_eq!(v.metrics.capture_frames, Some(196_800));
        assert_eq!(v.metrics.peak_pcm, Some(18_450));
        assert_eq!(v.metrics.peak_pcm_scale, Some(32_768));
        assert_eq!(v.metrics.recording_duration_s, Some(4.1));
        let j = v.to_json();
        assert_eq!(j["verdict"], "PASS");
        assert_eq!(j["metrics"]["capture_frames"], 196_800);
    }

    #[test]
    fn voice_memos_detects_missing_digital_mic_zero_frames_and_audio_errors() {
        // 1. DigitalMic open failed
        let bad_mic_ios = "audiomxd[45] Error device 'DigitalMic': pcm endpoint open failed (errno 2)\nVoiceMemos[312] Default open\n";
        let v = classify_voice_memos(GOOD_XNUHOST, bad_mic_ios, TimeWindow::default());
        assert!(!v.passed);
        assert!(v.failure_stage.as_deref().unwrap().starts_with("digital_mic_published:"));

        // 2. Zero frames delivered
        let zero_xnu = "\
[  10.000] xnuhost I oneios-audio: microphone: shared AudioRecord prepared in 10 ms
[ 102.000] xnuhost I ikernel: mic: iOS started recording: capture asked in 5 ms
[ 106.000] xnuhost I ikernel: mic: recording ended after 4.0 s: 0 frames to iOS, 0 read away
";
        let v = classify_voice_memos(zero_xnu, GOOD_VM_IOSLOG, TimeWindow::default());
        assert!(!v.passed);
        assert!(v.failure_stage.as_deref().unwrap().starts_with("audio_frames_delivered:"));

        // 3. AURemoteIO / AVAudioRecorder error in ioslog
        let err_ios = format!(
            "{GOOD_VM_IOSLOG}2026-12-30 01:01:41.000Z VoiceMemos[312] Error AURemoteIO -10851 failed to start\n"
        );
        let v = classify_voice_memos(GOOD_XNUHOST, &err_ios, TimeWindow::default());
        assert!(!v.passed);
        assert!(v.failure_stage.as_deref().unwrap().starts_with("voice_memos_healthy:"));

        // 4. Host mic demand error
        let demand_err = "\
[  10.000] xnuhost I oneios-audio: microphone: shared AudioRecord prepared in 10 ms
[ 102.000] xnuhost E ikernel: mic: cannot start the capture: errno 32
";
        let v = classify_voice_memos(demand_err, GOOD_VM_IOSLOG, TimeWindow::default());
        assert!(!v.passed);
        assert!(v.failure_stage.as_deref().unwrap().starts_with("host_mic_demand:"));

        // 5. Live S24 Ultra errors: CaptureSessionRecorderError and DaemonFileCoordinatorError
        let cap_err = format!(
            "{GOOD_VM_IOSLOG}2026-12-30 01:01:41.500Z VoiceMemos[312] Error VoiceMemos.CaptureSessionRecorder.CaptureSessionRecorderError(0)\n"
        );
        let v = classify_voice_memos(GOOD_XNUHOST, &cap_err, TimeWindow::default());
        assert!(!v.passed);
        assert!(v
            .failure_stage
            .as_deref()
            .unwrap()
            .contains("VoiceMemos.CaptureSessionRecorder.CaptureSessionRecorderError"));

        let fc_err = format!(
            "{GOOD_VM_IOSLOG}2026-12-30 01:01:42.000Z voicememod[198] Error voicememod.DaemonFileCoordinator.DaemonFileCoordinatorError(1)\n"
        );
        let v = classify_voice_memos(GOOD_XNUHOST, &fc_err, TimeWindow::default());
        assert!(!v.passed);
        assert!(v
            .failure_stage
            .as_deref()
            .unwrap()
            .contains("voicememod.DaemonFileCoordinator.DaemonFileCoordinatorError"));
    }

    #[test]
    fn siri_passes_and_detects_uod_and_corespeech_errors() {
        let win = TimeWindow { start_s: Some(101.0), end_s: Some(108.0) };
        let v = classify_siri(GOOD_XNUHOST, GOOD_SIRI_IOSLOG, win);
        assert!(v.passed, "{}", v.format_text());
        assert_eq!(v.metrics.open_to_capture_ms, Some(1450));
        assert_eq!(v.metrics.capture_frames, Some(196_800));
        assert_eq!(v.metrics.peak_pcm, Some(18_450));

        // UoD unsupported error (typical failure before mic starts)
        let uod_ios = "\
2026-12-30 01:00:05.000Z audiomxd[45] Default device 'DigitalMic': input ready
2026-12-30 01:02:00.100Z SpringBoard[66] Default [com.apple.siri.activation] activating Siri
2026-12-30 01:02:00.200Z assistantd[140] Error Device does not support full Siri UoD
";
        let v = classify_siri(
            "[  10.000] xnuhost I oneios-audio: microphone: shared AudioRecord prepared in 12 ms\n",
            uod_ios,
            TimeWindow::default(),
        );
        assert!(!v.passed);
        assert!(v.failure_stage.as_deref().unwrap().contains("Device does not support full Siri UoD"));
        assert!(v.checks.iter().any(|c| c.id == "no_speech_capture_errors" && !c.passed));

        // CSAudioRecorder / AVVoiceController error
        let cs_ios = format!(
            "{GOOD_SIRI_IOSLOG}2026-12-30 01:02:00.500Z corespeechd[155] Error CSAudioRecorder failed to start AVVoiceController error code=-66637\n"
        );
        let v = classify_siri(GOOD_XNUHOST, &cs_ios, win);
        assert!(!v.passed);
        assert!(v.failure_stage.as_deref().unwrap().starts_with("no_speech_capture_errors:"));
    }

    #[test]
    fn offline_analyze_reads_saved_directory_with_window_tsv() {
        let dir = std::env::temp_dir().join(format!("oneios-mic-bench-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("xnuhost.log"), GOOD_XNUHOST).unwrap();
        fs::write(dir.join("ioslog.txt"), GOOD_VM_IOSLOG).unwrap();
        fs::write(dir.join("window.tsv"), "100.000\t108.000\n").unwrap();

        let (xnu, ios, win) = load_dir_logs(&dir).unwrap();
        let v = classify_voice_memos(&xnu, &ios, win);
        assert!(v.passed);
        assert_eq!(v.metrics.open_to_capture_ms, Some(2450));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn parse_xy_and_side_button_script_guard_safety() {
        assert_eq!(parse_xy("50,88.5").unwrap(), (50.0, 88.5));
        assert!(parse_xy("0.5,50").is_err());
        assert!(parse_xy("50,100").is_err());
        assert!(parse_xy("bad").is_err());

        let script = siri_side_button_script();
        assert!(script.contains("trap release EXIT"));
        assert!(script.contains("pmic_pwrkey"));
        assert!(script.contains("usleep 1000000"));
        assert!(script.contains("mode takeover, pid ${p}$"));
    }
}
