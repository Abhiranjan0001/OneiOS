//! Auto-detecting progress, stage, and ETA reporting for AK Code, OSC 9;4 terminals,
//! and coding agents reading command output.
//!
//! Wraps [`akcode_progress`] with environment auto-detection and dual visibility:
//! - **Human UI (AK Code & OSC 9;4 terminals):** drives `akcode_progress::Progress` via
//!   HTTP to AK Code's verified listener (`T3CODE_PROGRESS_URL` / `AKCODE_PROGRESS_URL`) or OSC 9;4 on
//!   interactive terminals, with RAII cleanup on `Drop` so interrupted or failed runs
//!   never leave stuck bars.
//! - **Coding agents (non-TTY stderr or `T3CODE_THREAD_ID` set):** emits throttled,
//!   single-line plain-text milestones to `stderr` only on stage transitions, every >=10%
//!   step, every >=15s elapsed, and on done/error:
//!   `[oneios progress] 42% | Stage 2/4: Packing super.img | 2.1 GB / 5.0 GB | ETA 1m 20s`
//! - **Machine-readable suppression:** automatically disables both AK Code transport and
//!   agent milestones when `--quiet`, `--json`, `--progress off`, `--progress json`, or
//!   `AKCODE_PROGRESS=0` is active so stdout and JSON protocols are never polluted.

use std::io::{self, IsTerminal, Read, Write};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub use akcode_progress::{
    format_eta, parse_progress_line, BuildPayload, BuildReporter, BuildState, EnvConfig, LaneHandle, LanePayload,
    LaneUpsertReporter, ParsedProgress, ProcessTreeSampler, Progress, ProgressIteratorExt, ProgressState,
    ResourceMetrics, StageProgress, TransportMode,
};

use crate::job::{self, Reading, Sink, Snapshot};

/// Plain-text prefix for coding-agent milestone lines written to stderr.
pub const MILESTONE_PREFIX: &str = "[oneios progress]";
/// Minimum percentage delta between consecutive non-forced milestone lines.
pub const MILESTONE_STEP_PCT: u8 = 10;
/// Maximum wall-clock gap between consecutive milestone lines while active.
pub const MILESTONE_INTERVAL: Duration = Duration::from_secs(15);

static SUPPRESSED_QUIET: AtomicBool = AtomicBool::new(false);
static SUPPRESSED_JSON: AtomicBool = AtomicBool::new(false);
static SUPPRESSED_PROGRESS_OFF: AtomicBool = AtomicBool::new(false);
static SUPPRESSED_PROGRESS_JSON: AtomicBool = AtomicBool::new(false);

/// Suppress all AK Code and agent milestone emission for the rest of this process.
pub fn suppress() {
    SUPPRESSED_PROGRESS_OFF.store(true, Ordering::SeqCst);
}

/// Record CLI suppression flags discovered during top-level argument handling.
pub fn set_cli_flags(quiet: bool, json_mode: bool, progress_off: bool, progress_json: bool) {
    SUPPRESSED_QUIET.store(quiet, Ordering::SeqCst);
    SUPPRESSED_JSON.store(json_mode, Ordering::SeqCst);
    SUPPRESSED_PROGRESS_OFF.store(progress_off, Ordering::SeqCst);
    SUPPRESSED_PROGRESS_JSON.store(progress_json, Ordering::SeqCst);
}

/// Update only the `--progress off` / `--progress json` suppression flags.
pub fn set_progress_mode_flags(progress_off: bool, progress_json: bool) {
    SUPPRESSED_PROGRESS_OFF.store(progress_off, Ordering::SeqCst);
    SUPPRESSED_PROGRESS_JSON.store(progress_json, Ordering::SeqCst);
}

/// Update only the `--quiet` suppression flag.
pub fn set_quiet(quiet: bool) {
    SUPPRESSED_QUIET.store(quiet, Ordering::SeqCst);
}

/// Whether CLI flags currently suppress progress reporting.
pub fn is_cli_suppressed() -> bool {
    SUPPRESSED_QUIET.load(Ordering::Relaxed)
        || SUPPRESSED_JSON.load(Ordering::Relaxed)
        || SUPPRESSED_PROGRESS_OFF.load(Ordering::Relaxed)
        || SUPPRESSED_PROGRESS_JSON.load(Ordering::Relaxed)
}

/// Inspect raw CLI argv and return `(quiet, json_mode, progress_off, progress_json)`.
pub fn detect_cli_suppression(args: &[String]) -> (bool, bool, bool, bool) {
    let mut quiet = false;
    let mut json_mode = false;
    let mut progress_off = false;
    let mut progress_json = false;

    if let Some(sub) = args.get(1).map(String::as_str) {
        if matches!(sub, "serve" | "mcp" | "json" | "switches" | "devices" | "checks" | "release-notes" | "debug") {
            json_mode = true;
        }
    }

    let mut i = 1;
    while i < args.len() {
        let arg = args[i].as_str();
        if arg == "--" {
            break;
        }
        match arg {
            "--quiet" | "-q" => quiet = true,
            "--json" => json_mode = true,
            "--progress" => {
                if let Some(val) = args.get(i + 1).map(String::as_str) {
                    match val {
                        "off" => progress_off = true,
                        "json" => progress_json = true,
                        _ => {}
                    }
                    i += 1;
                }
            }
            other if other.starts_with("--progress=") => match &other["--progress=".len()..] {
                "off" => progress_off = true,
                "json" => progress_json = true,
                _ => {}
            },
            _ => {}
        }
        i += 1;
    }

    (quiet, json_mode, progress_off, progress_json)
}

/// Snapshot of environment variables, TTY state, and CLI flags used to decide how to emit progress.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Environment {
    pub akcode_url: Option<String>,
    pub akcode_thread_id: Option<String>,
    pub disabled_env: bool,
    pub stderr_is_tty: bool,
    pub term_is_dumb: bool,
    pub quiet: bool,
    pub json_mode: bool,
    pub progress_off: bool,
    pub progress_json: bool,
}

impl Environment {
    /// Detect the current process environment.
    pub fn detect() -> Self {
        let non_empty = |key: &str| std::env::var(key).ok().map(|v| v.trim().to_owned()).filter(|v| !v.is_empty());
        let akcode_url = non_empty("AKCODE_PROGRESS_URL").or_else(|| non_empty("T3CODE_PROGRESS_URL"));
        let akcode_thread_id = non_empty("T3CODE_THREAD_ID");
        let disabled_env = std::env::var("AKCODE_PROGRESS")
            .map(|v| v.trim() == "0" || v.trim().eq_ignore_ascii_case("false"))
            .unwrap_or(false);
        let stderr_is_tty = io::stderr().is_terminal();
        let term_is_dumb = std::env::var_os("TERM").as_deref() == Some(std::ffi::OsStr::new("dumb"));
        Self {
            akcode_url,
            akcode_thread_id,
            disabled_env,
            stderr_is_tty,
            term_is_dumb,
            quiet: SUPPRESSED_QUIET.load(Ordering::Relaxed),
            json_mode: SUPPRESSED_JSON.load(Ordering::Relaxed),
            progress_off: SUPPRESSED_PROGRESS_OFF.load(Ordering::Relaxed),
            progress_json: SUPPRESSED_PROGRESS_JSON.load(Ordering::Relaxed),
        }
    }

    /// True when running under AK Code / T3 Code.
    pub fn in_akcode(&self) -> bool {
        self.akcode_url.is_some() || self.akcode_thread_id.is_some()
    }

    /// True when stderr is captured by a pipe/agent or `T3CODE_THREAD_ID` is present.
    pub fn is_agent_stderr(&self) -> bool {
        !self.stderr_is_tty || self.akcode_thread_id.is_some()
    }

    /// True when any flag or env var disables AK Code / agent progress emission.
    pub fn is_suppressed(&self) -> bool {
        self.disabled_env || self.quiet || self.json_mode || self.progress_off || self.progress_json
    }

    /// Derive the effective emission policy.
    pub fn policy(&self) -> Policy {
        let in_akcode = self.in_akcode();
        if self.is_suppressed() {
            return Policy { transport: TransportMode::Off, agent_milestones: false, in_akcode };
        }
        let transport = if self.stderr_is_tty && !self.term_is_dumb {
            TransportMode::Auto
        } else if self.akcode_url.is_some() {
            TransportMode::HttpOnly
        } else {
            TransportMode::Off
        };
        Policy { transport, agent_milestones: self.is_agent_stderr(), in_akcode }
    }
}

/// Resolved emission policy for a progress reporter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Policy {
    pub transport: TransportMode,
    pub agent_milestones: bool,
    pub in_akcode: bool,
}

impl Policy {
    pub fn detect() -> Self {
        Environment::detect().policy()
    }

    pub fn off() -> Self {
        Self { transport: TransportMode::Off, agent_milestones: false, in_akcode: false }
    }
}

/// True when running inside AK Code / T3 Code (`T3CODE_PROGRESS_URL`, `AKCODE_PROGRESS_URL`,
/// or `T3CODE_THREAD_ID` present).
pub fn is_akcode_env() -> bool {
    Environment::detect().in_akcode()
}

/// True when stderr is non-interactive or `T3CODE_THREAD_ID` is set (avoid ANSI cursor redraws).
pub fn is_agent_env() -> bool {
    Environment::detect().is_agent_stderr()
}

/// State of a plain-text agent milestone line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MilestoneState {
    Running,
    Paused,
    Done,
    Error,
}

fn sanitize_single_line(text: &str) -> String {
    text.chars().map(|ch| if ch.is_control() { ' ' } else { ch }).collect::<String>().trim().to_owned()
}

/// Format a byte count into a compact human-readable string (e.g. `2.1 GB`, `512.0 MB`).
pub fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 6] = ["B", "KB", "MB", "GB", "TB", "PB"];
    let mut amount = bytes as f64;
    let mut unit = 0;
    while amount >= 1000.0 && unit + 1 < UNITS.len() {
        amount /= 1000.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{amount:.1} {}", UNITS[unit])
    }
}

/// Format a done/total pair with units (`bytes` as human sizes, other units as integer counts).
pub fn format_counts(done: u64, total: u64, unit: &str) -> String {
    let is_bytes = matches!(unit, "B" | "byte" | "bytes");
    if is_bytes {
        if total > 0 {
            format!("{} / {}", format_bytes(done), format_bytes(total))
        } else {
            format_bytes(done)
        }
    } else if total > 0 {
        format!("{done} / {total} {unit}")
    } else {
        format!("{done} {unit}")
    }
}

/// Format one compact, parseable coding-agent milestone line.
///
/// Example: `[oneios progress] 42% | Stage 2/4: Packing super.img | 2.1 GB / 5.0 GB | ETA 1m 20s`
pub fn format_milestone(
    percent: Option<u8>,
    state: MilestoneState,
    stage: &str,
    detail: Option<&str>,
    eta: Option<Duration>,
) -> String {
    let stage = sanitize_single_line(stage);
    let detail = detail.map(sanitize_single_line).filter(|d| !d.is_empty());

    let mut line = String::with_capacity(96);
    line.push_str(MILESTONE_PREFIX);
    line.push(' ');
    match state {
        MilestoneState::Running => {
            if let Some(pct) = percent {
                line.push_str(&format!("{}%", pct.min(100)));
            } else {
                line.push_str("...");
            }
        }
        MilestoneState::Paused => line.push_str("PAUSED"),
        MilestoneState::Done => line.push_str("100%"),
        MilestoneState::Error => line.push_str("ERROR"),
    }
    if !stage.is_empty() {
        line.push_str(" | ");
        line.push_str(&stage);
    }
    if let Some(detail) = detail {
        line.push_str(" | ");
        line.push_str(&detail);
    }
    match state {
        MilestoneState::Done => line.push_str(" | done"),
        MilestoneState::Running => {
            if let Some(eta) = eta.filter(|d| !d.is_zero()) {
                line.push_str(" | ETA ");
                line.push_str(&format_eta(eta));
            }
        }
        MilestoneState::Paused | MilestoneState::Error => {}
    }
    line
}

/// Fields of a plain-text agent milestone line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Milestone<'a> {
    pub percent: Option<u8>,
    pub state: MilestoneState,
    pub stage: &'a str,
    pub detail: Option<&'a str>,
    pub eta: Option<Duration>,
}

/// Throttled emitter for coding-agent plain-text milestone lines.
pub struct MilestoneEmitter {
    enabled: bool,
    last_emitted_at: Option<Instant>,
    last_percent: Option<u8>,
    last_stage: Option<String>,
    writer: Option<Box<dyn Write + Send>>,
}

impl MilestoneEmitter {
    pub fn new(enabled: bool) -> Self {
        Self { enabled, last_emitted_at: None, last_percent: None, last_stage: None, writer: None }
    }

    pub fn with_writer(mut self, writer: Box<dyn Write + Send>) -> Self {
        self.writer = Some(writer);
        self
    }

    /// Evaluate throttling rules at `now` and write a milestone line if due.
    /// Returns `true` when a line was emitted.
    pub fn maybe_emit_at(&mut self, now: Instant, force: bool, milestone: &Milestone<'_>) -> bool {
        if !self.enabled {
            return false;
        }
        let pct = milestone.percent.map(|p| p.min(100));
        let stage_changed = self.last_stage.as_deref() != Some(milestone.stage);
        let pct_step = match (self.last_percent, pct) {
            (None, Some(_)) => true,
            (Some(prev), Some(curr)) => {
                curr >= prev.saturating_add(MILESTONE_STEP_PCT) || (curr == 100 && prev < 100) || curr < prev
            }
            _ => false,
        };
        let elapsed_due =
            self.last_emitted_at.is_none_or(|last| now.saturating_duration_since(last) >= MILESTONE_INTERVAL);

        if !(force || stage_changed || pct_step || elapsed_due) {
            return false;
        }

        let line = format_milestone(pct, milestone.state, milestone.stage, milestone.detail, milestone.eta);
        if let Some(writer) = &mut self.writer {
            let _ = writeln!(writer, "{line}");
            let _ = writer.flush();
        } else {
            let mut stderr = io::stderr().lock();
            let _ = writeln!(stderr, "{line}");
            let _ = stderr.flush();
        }
        self.last_emitted_at = Some(now);
        self.last_percent = pct;
        self.last_stage = Some(milestone.stage.to_owned());
        true
    }
}

/// Parse one line of child process output, combining `akcode_progress::parse_progress_line`
/// with OneiOS-specific patterns (`@@BUILD_PROGRESS` JSON records and Cargo `Compiling` lines).
pub fn parse_child_line(line: &str) -> Option<ParsedProgress> {
    if let Some(parsed) = parse_progress_line(line) {
        return Some(parsed);
    }
    if let Some(body) = line.trim().strip_prefix("@@BUILD_PROGRESS ") {
        if let Ok(value) = serde_json::from_str::<serde_json::Value>(body) {
            let phase =
                value.get("phase").and_then(serde_json::Value::as_str).filter(|s| !s.is_empty()).map(str::to_owned);
            let done = value.get("done").and_then(serde_json::Value::as_u64);
            let total = value.get("total").and_then(serde_json::Value::as_u64).filter(|t| *t > 0);
            let unit = value.get("unit").and_then(serde_json::Value::as_str).unwrap_or("items");
            let percent = done.zip(total).map(|(d, t)| ((d.min(t) as f64 * 100.0) / t as f64).round() as u8);
            let detail = done.map(|d| format_counts(d, total.unwrap_or(0), unit));
            let eta = value.get("eta_secs").and_then(serde_json::Value::as_u64).map(Duration::from_secs);
            return Some(ParsedProgress { state: ProgressState::Running, percent, label: phase, detail, eta });
        }
    }
    let trimmed = line.trim();
    if let Some(rest) = trimmed.strip_prefix("Compiling ") {
        let crate_name = rest.split_whitespace().next().unwrap_or(rest);
        return Some(ParsedProgress {
            state: ProgressState::Running,
            percent: None,
            label: None,
            detail: Some(format!("Compiling {crate_name}")),
            eta: None,
        });
    }
    None
}

fn slug_id(prefix: &str, title: &str) -> String {
    let mut slug = String::with_capacity(title.len().min(32));
    let mut prev_dash = false;
    for ch in title.chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if !prev_dash && !slug.is_empty() {
            slug.push('-');
            prev_dash = true;
        }
        if slug.len() >= 32 {
            break;
        }
    }
    let slug = slug.trim_matches('-');
    let pid = std::process::id();
    if slug.is_empty() {
        format!("{prefix}-{pid}")
    } else {
        format!("{prefix}-{slug}-{pid}")
    }
}

struct TaskState {
    label: String,
    unit: Option<String>,
    total: Option<u64>,
    current: u64,
    detail: Option<String>,
    progress: Option<Progress>,
    transport: TransportMode,
    custom_id: Option<String>,
    group_id: String,
    build: Option<BuildReporter>,
    lane: Option<LaneHandle>,
    milestones: MilestoneEmitter,
    finished: bool,
}

impl TaskState {
    fn ensure_lane(&mut self) -> Option<&LaneHandle> {
        if self.transport == TransportMode::Off || self.finished {
            return None;
        }
        if self.build.is_none() {
            let id = self.custom_id.clone().unwrap_or_else(|| slug_id("oneios-task", &self.label));
            let build = BuildReporter::new(id, self.label.clone())
                .group_id(self.group_id.clone())
                .pid(std::process::id())
                .with_transport(self.transport)
                .with_resource_sampling(Duration::from_secs(2));
            let lane = build.lane("task", self.label.clone());
            self.build = Some(build);
            self.lane = Some(lane);
        }
        self.lane.as_ref()
    }

    fn emit_milestone(&mut self, now: Instant, force: bool, state: MilestoneState, override_detail: Option<&str>) {
        let percent = self.progress.as_ref().and_then(Progress::percent);
        let eta = self.progress.as_ref().and_then(Progress::eta);
        let detail_owned = override_detail.map(str::to_owned).or_else(|| self.detail.clone());
        self.milestones.maybe_emit_at(
            now,
            force,
            &Milestone { percent, state, stage: &self.label, detail: detail_owned.as_deref(), eta },
        );
    }

    fn finish_with(&mut self, now: Instant) {
        if self.finished {
            return;
        }
        self.finished = true;
        if let Some(lane) = self.lane.take() {
            lane.finish();
        }
        if let Some(build) = self.build.take() {
            build.finish();
        }
        if let Some(p) = self.progress.take() {
            p.finish();
        }
        self.milestones.maybe_emit_at(
            now,
            true,
            &Milestone {
                percent: Some(100),
                state: MilestoneState::Done,
                stage: &self.label,
                detail: self.detail.as_deref(),
                eta: None,
            },
        );
    }

    fn fail_with(&mut self, now: Instant, reason: &str) {
        if self.finished {
            return;
        }
        self.finished = true;
        if let Some(lane) = self.lane.take() {
            lane.fail(reason);
        }
        if let Some(build) = self.build.take() {
            build.fail(reason);
        }
        if let Some(p) = self.progress.take() {
            p.fail(reason);
        }
        self.milestones.maybe_emit_at(
            now,
            true,
            &Milestone {
                percent: None,
                state: MilestoneState::Error,
                stage: &self.label,
                detail: Some(reason),
                eta: None,
            },
        );
    }
}

/// Auto-detecting single-task progress tracker for AK Code, OSC 9;4, and coding agents.
///
/// Safe to share across threads (`Send + Sync`); drives AK Code v2 [`BuildReporter`]
/// with process-tree resource telemetry lazily on first update so unused fallback
/// trackers never emit empty cards, and automatically clears progress on `Drop`
/// so early returns or errors never leave stuck bars.
pub struct TaskProgress {
    state: Mutex<TaskState>,
}

impl TaskProgress {
    pub fn new(label: impl Into<String>) -> Self {
        Self::with_policy(label, Policy::detect())
    }

    pub fn with_policy(label: impl Into<String>, policy: Policy) -> Self {
        let label = label.into();
        let progress = Progress::new(label.clone()).with_transport(TransportMode::Off);
        Self {
            state: Mutex::new(TaskState {
                label,
                unit: None,
                total: None,
                current: 0,
                detail: None,
                progress: Some(progress),
                transport: policy.transport,
                custom_id: None,
                group_id: "oneios-tool".to_owned(),
                build: None,
                lane: None,
                milestones: MilestoneEmitter::new(policy.agent_milestones),
                finished: false,
            }),
        }
    }

    pub fn with_id(self, id: impl Into<String>) -> Self {
        let id = id.into();
        let mut s = self.lock();
        s.custom_id = Some(id.clone());
        if let Some(p) = s.progress.take() {
            s.progress = Some(p.with_id(id));
        }
        drop(s);
        self
    }

    pub fn with_group_id(self, group_id: impl Into<String>) -> Self {
        self.lock().group_id = group_id.into();
        self
    }

    pub fn set_child_pid(&self, pid: u32) {
        let mut s = self.lock();
        if let Some(lane) = s.ensure_lane() {
            lane.set_pid(pid);
        }
    }

    pub fn with_total(self, total: u64) -> Self {
        let mut s = self.lock();
        s.total = (total > 0).then_some(total);
        if let Some(p) = s.progress.take() {
            s.progress = Some(if total > 0 { p.with_total(total) } else { p });
        }
        drop(s);
        self
    }

    pub fn with_unit(self, unit: impl Into<String>) -> Self {
        self.lock().unit = Some(unit.into());
        self
    }

    pub fn with_writer(self, writer: Box<dyn Write + Send>) -> Self {
        let mut s = self.lock();
        let enabled = s.milestones.enabled;
        s.milestones = MilestoneEmitter::new(enabled).with_writer(writer);
        drop(s);
        self
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, TaskState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn set_label(&self, label: impl Into<String>) {
        let mut s = self.lock();
        let label = label.into();
        s.label = label.clone();
        if let Some(p) = &mut s.progress {
            p.set_label(label);
        }
    }

    pub fn set_detail(&self, detail: impl Into<String>) {
        let mut s = self.lock();
        let d = detail.into();
        s.detail = if d.trim().is_empty() { None } else { Some(d.clone()) };
        if let Some(p) = &mut s.progress {
            p.set_detail(d.clone());
        }
        if let Some(lane) = s.ensure_lane() {
            lane.set_detail(d);
        }
    }

    pub fn set_eta(&self, eta: Duration) {
        let mut s = self.lock();
        if let Some(p) = &mut s.progress {
            p.set_eta(eta);
        }
        if let Some(lane) = s.ensure_lane() {
            lane.set_eta(eta);
        }
    }

    pub fn set_total(&self, total: u64) {
        let mut s = self.lock();
        s.total = (total > 0).then_some(total);
        if let Some(p) = s.progress.take() {
            s.progress = Some(if total > 0 { p.with_total(total) } else { p });
        }
    }

    pub fn set(&self, value: u64) {
        self.set_at(value, Instant::now());
    }

    pub fn set_at(&self, value: u64, now: Instant) {
        let mut s = self.lock();
        if s.finished {
            return;
        }
        s.current = value;
        let unit = s.unit.clone();
        if let Some(unit) = unit.as_deref() {
            let detail = format_counts(value, s.total.unwrap_or(0), unit);
            s.detail = Some(detail.clone());
            if let Some(p) = &mut s.progress {
                p.set_detail(detail);
            }
        }
        let total = s.total;
        let label = s.label.clone();
        if let Some(p) = &mut s.progress {
            if total.is_some() {
                p.set(value);
            } else {
                p.set_indeterminate(label.clone());
            }
        }
        if let Some(lane) = s.ensure_lane() {
            if let Some(tot) = total {
                lane.set_progress(value, tot, unit.as_deref().unwrap_or("items"));
            } else {
                lane.set_state(BuildState::Indeterminate);
                lane.set_detail(label);
            }
        }
        s.emit_milestone(now, false, MilestoneState::Running, None);
    }

    pub fn inc(&self, delta: u64) {
        let next = self.lock().current.saturating_add(delta);
        self.set(next);
    }

    pub fn set_percent(&self, percent: u8) {
        self.set_percent_at(percent, Instant::now());
    }

    pub fn set_percent_at(&self, percent: u8, now: Instant) {
        let mut s = self.lock();
        if s.finished {
            return;
        }
        if let Some(p) = &mut s.progress {
            p.set_percent(percent);
        }
        if let Some(lane) = s.ensure_lane() {
            lane.set_percent(percent as f64);
        }
        s.emit_milestone(now, false, MilestoneState::Running, None);
    }

    pub fn set_indeterminate(&self, label: impl Into<String>) {
        self.set_indeterminate_at(label, Instant::now());
    }

    pub fn set_indeterminate_at(&self, label: impl Into<String>, now: Instant) {
        let mut s = self.lock();
        if s.finished {
            return;
        }
        let label = label.into();
        let changed = s.label != label;
        s.label = label.clone();
        s.detail = None;
        if let Some(p) = &mut s.progress {
            p.set_indeterminate(label.clone());
        }
        if let Some(lane) = s.ensure_lane() {
            lane.set_state(BuildState::Indeterminate);
            lane.set_detail(label);
        }
        s.emit_milestone(now, changed, MilestoneState::Running, None);
    }

    pub fn set_paused(&self, reason: impl Into<String>) {
        let mut s = self.lock();
        if s.finished {
            return;
        }
        let reason = reason.into();
        s.detail = Some(reason.clone());
        if let Some(p) = &mut s.progress {
            p.set_paused(reason.clone());
        }
        if let Some(lane) = s.ensure_lane() {
            lane.set_detail(reason.clone());
            lane.pause();
        }
        s.emit_milestone(Instant::now(), true, MilestoneState::Paused, Some(&reason));
    }

    /// Feed one line of subprocess output (`curl`, `wget`, `aria2c`, `rsync`, `git`, `ninja`,
    /// `cmake`, `cargo`, Soong, `@@BUILD_PROGRESS`, OSC 9;4) into this tracker.
    pub fn feed_line(&self, line: &str) -> bool {
        self.feed_line_at(line, Instant::now())
    }

    pub fn feed_line_at(&self, line: &str, now: Instant) -> bool {
        let Some(parsed) = parse_child_line(line) else {
            return false;
        };
        let mut s = self.lock();
        if s.finished {
            return false;
        }
        let mut stage_changed = false;
        if let Some(label) = parsed.label.clone() {
            if !label.is_empty() && s.label != label {
                s.label = label.clone();
                if let Some(p) = &mut s.progress {
                    p.set_label(label);
                }
                stage_changed = true;
            }
        }
        if let Some(detail) = parsed.detail.clone() {
            s.detail = Some(detail.clone());
            if let Some(p) = &mut s.progress {
                p.set_detail(detail);
            }
        }
        if let Some(eta) = parsed.eta {
            if let Some(p) = &mut s.progress {
                p.set_eta(eta);
            }
        }
        if let Some(pct) = parsed.percent {
            if let Some(p) = &mut s.progress {
                p.set_percent(pct);
            }
        } else if parsed.state == ProgressState::Indeterminate {
            let label = s.label.clone();
            if let Some(p) = &mut s.progress {
                p.set_indeterminate(label);
            }
        }
        let lane_detail = parsed.detail.or(parsed.label);
        if let Some(lane) = s.ensure_lane() {
            if let Some(detail) = lane_detail {
                lane.set_detail(detail);
            }
            if let Some(eta) = parsed.eta {
                lane.set_eta(eta);
            }
            if let Some(pct) = parsed.percent {
                lane.set_percent(pct as f64);
            } else if parsed.state == ProgressState::Indeterminate {
                lane.set_state(BuildState::Indeterminate);
            }
        }
        let mstate = match parsed.state {
            ProgressState::Clear => MilestoneState::Done,
            ProgressState::Error => MilestoneState::Error,
            ProgressState::Paused => MilestoneState::Paused,
            ProgressState::Running | ProgressState::Indeterminate => MilestoneState::Running,
        };
        s.emit_milestone(now, stage_changed || mstate != MilestoneState::Running, mstate, None);
        true
    }

    /// Apply a `oneios_common::job::Snapshot` update.
    pub fn apply_snapshot(&self, snapshot: &Snapshot) {
        let mut s = self.lock();
        if s.finished {
            return;
        }
        let stage_changed = !snapshot.step.is_empty() && s.label != snapshot.step;
        if stage_changed {
            s.label = snapshot.step.clone();
            if let Some(p) = &mut s.progress {
                p.set_label(snapshot.step.clone());
            }
        }
        let detail = format_counts(snapshot.done, snapshot.total, snapshot.unit);
        s.detail = Some(detail.clone());
        let label = s.label.clone();
        if let Some(p) = &mut s.progress {
            p.set_detail(detail.clone());
            if let Some(eta) = snapshot.eta {
                p.set_eta(Duration::from_secs(eta));
            }
            if snapshot.total > 0 {
                let pct = ((snapshot.done.min(snapshot.total) as f64 * 100.0) / snapshot.total as f64).round() as u8;
                p.set_percent(pct);
            } else {
                p.set_indeterminate(label);
            }
        }
        if let Some(lane) = s.ensure_lane() {
            lane.set_detail(detail);
            if let Some(eta) = snapshot.eta {
                lane.set_eta(Duration::from_secs(eta));
            }
            if snapshot.total > 0 {
                lane.set_progress(snapshot.done, snapshot.total, snapshot.unit);
            } else {
                lane.set_state(BuildState::Indeterminate);
            }
        }
        s.emit_milestone(Instant::now(), stage_changed, MilestoneState::Running, None);
    }

    pub fn finish_ref(&self) {
        self.lock().finish_with(Instant::now());
    }

    pub fn fail_ref(&self, reason: impl Into<String>) {
        self.lock().fail_with(Instant::now(), &reason.into());
    }

    pub fn finish(self) {
        self.finish_ref();
    }

    pub fn fail(self, reason: impl Into<String>) {
        self.fail_ref(reason);
    }
}

impl Drop for TaskProgress {
    fn drop(&mut self) {
        let mut s = self.lock();
        if !s.finished {
            s.finished = true;
            if let Some(lane) = s.lane.take() {
                lane.finish();
            }
            if let Some(build) = s.build.take() {
                build.finish();
            }
            let _ = s.progress.take();
        }
    }
}

struct StageState {
    title: String,
    stages: Vec<String>,
    current_stage: usize,
    detail: Option<String>,
    progress: Option<Progress>,
    transport: TransportMode,
    custom_id: Option<String>,
    group_id: String,
    build: Option<BuildReporter>,
    stage_lanes: Vec<LaneHandle>,
    milestones: MilestoneEmitter,
    finished: bool,
}

impl StageState {
    fn ensure_build(&mut self) -> Option<&BuildReporter> {
        if self.transport == TransportMode::Off || self.finished {
            return None;
        }
        if self.build.is_none() {
            let id = self.custom_id.clone().unwrap_or_else(|| slug_id("oneios-stage", &self.title));
            let build = BuildReporter::new(id, self.title.clone())
                .group_id(self.group_id.clone())
                .pid(std::process::id())
                .with_transport(self.transport)
                .with_resource_sampling(Duration::from_secs(2));
            let lanes: Vec<LaneHandle> = if self.stages.is_empty() {
                vec![build.lane("stage-1", self.title.clone())]
            } else {
                self.stages
                    .iter()
                    .enumerate()
                    .map(|(idx, name)| {
                        let lh = build.lane(format!("stage-{}", idx + 1), name.clone());
                        lh.set_percent(0.0);
                        if idx > self.current_stage {
                            lh.set_detail("queued");
                        }
                        lh
                    })
                    .collect()
            };
            self.stage_lanes = lanes;
            self.build = Some(build);
        }
        self.build.as_ref()
    }

    fn active_lane(&mut self) -> Option<&LaneHandle> {
        self.ensure_build()?;
        let idx = self.current_stage.min(self.stage_lanes.len().saturating_sub(1));
        self.stage_lanes.get(idx)
    }

    fn stage_label_agent(&self) -> String {
        let count = self.stages.len().max(1);
        let idx = self.current_stage.min(count - 1);
        let name = self.stages.get(idx).map(String::as_str).unwrap_or(self.title.as_str());
        if self.stages.len() <= 1 {
            name.to_owned()
        } else {
            format!("Stage {}/{count}: {name}", idx + 1)
        }
    }

    fn stage_label_akcode(&self) -> String {
        let count = self.stages.len().max(1);
        let idx = self.current_stage.min(count - 1);
        let name = self.stages.get(idx).map(String::as_str).unwrap_or("");
        if name.is_empty() {
            self.title.clone()
        } else {
            format!("{} ({}/{count}: {name})", self.title, idx + 1)
        }
    }

    fn overall_percent(&self, stage_percent: u8) -> u8 {
        let count = self.stages.len().max(1);
        let stage_pct = stage_percent.min(100) as f64;
        ((self.current_stage as f64 * 100.0 + stage_pct) / count as f64).round().clamp(0.0, 100.0) as u8
    }

    fn apply_stage_percent(&mut self, stage_percent: u8, force: bool, now: Instant) {
        if self.finished {
            return;
        }
        let overall = self.overall_percent(stage_percent);
        let ak_label = self.stage_label_akcode();
        if let Some(p) = &mut self.progress {
            p.set_label(ak_label);
            p.set_percent(overall);
        }
        if let Some(lane) = self.active_lane() {
            lane.set_percent(stage_percent.min(100) as f64);
        }
        let eta = self.progress.as_ref().and_then(Progress::eta);
        let agent_label = self.stage_label_agent();
        self.milestones.maybe_emit_at(
            now,
            force,
            &Milestone {
                percent: Some(overall),
                state: MilestoneState::Running,
                stage: &agent_label,
                detail: self.detail.as_deref(),
                eta,
            },
        );
    }

    fn finish_with(&mut self, now: Instant) {
        if self.finished {
            return;
        }
        self.finished = true;
        for lane in self.stage_lanes.drain(..) {
            lane.finish();
        }
        if let Some(build) = self.build.take() {
            build.finish();
        }
        if let Some(p) = self.progress.take() {
            p.finish();
        }
        let label = if self.stages.is_empty() { self.title.clone() } else { self.stage_label_agent() };
        self.milestones.maybe_emit_at(
            now,
            true,
            &Milestone { percent: Some(100), state: MilestoneState::Done, stage: &label, detail: None, eta: None },
        );
    }

    fn fail_with(&mut self, now: Instant, reason: &str) {
        if self.finished {
            return;
        }
        self.finished = true;
        let idx = self.current_stage.min(self.stage_lanes.len().saturating_sub(1));
        if let Some(lane) = self.stage_lanes.get(idx) {
            lane.fail(reason);
        }
        self.stage_lanes.clear();
        if let Some(build) = self.build.take() {
            build.fail(reason);
        }
        if let Some(p) = self.progress.take() {
            p.fail(reason);
        }
        let label = if self.stages.is_empty() { self.title.clone() } else { self.stage_label_agent() };
        self.milestones.maybe_emit_at(
            now,
            true,
            &Milestone { percent: None, state: MilestoneState::Error, stage: &label, detail: Some(reason), eta: None },
        );
    }
}

/// Auto-detecting multi-stage pipeline tracker backed by AK Code v2 [`BuildReporter`]
/// (per-stage lanes, EWMA ETAs, and live process-tree CPU/RAM/Disk I/O sampling)
/// plus throttled coding-agent milestones:
/// `[oneios progress] 42% | Stage 2/4: Packing super.img | 2.1 GB / 5.0 GB | ETA 1m 20s`
pub struct StageTracker {
    state: Mutex<StageState>,
}

impl StageTracker {
    pub fn new<S: Into<String> + Clone>(title: impl Into<String>, stages: &[S]) -> Self {
        Self::with_policy(title, stages, Policy::detect())
    }

    pub fn with_policy<S: Into<String> + Clone>(title: impl Into<String>, stages: &[S], policy: Policy) -> Self {
        let title = title.into();
        let stage_list: Vec<String> = stages.iter().cloned().map(Into::into).collect();
        let progress = Progress::new(title.clone()).with_total(100).with_transport(TransportMode::Off);
        Self {
            state: Mutex::new(StageState {
                title,
                stages: stage_list,
                current_stage: 0,
                detail: None,
                progress: Some(progress),
                transport: policy.transport,
                custom_id: None,
                group_id: "oneios-tool".to_owned(),
                build: None,
                stage_lanes: Vec::new(),
                milestones: MilestoneEmitter::new(policy.agent_milestones),
                finished: false,
            }),
        }
    }

    pub fn with_id(self, id: impl Into<String>) -> Self {
        let id = id.into();
        let mut s = self.lock();
        s.custom_id = Some(id.clone());
        if let Some(p) = s.progress.take() {
            s.progress = Some(p.with_id(id));
        }
        drop(s);
        self
    }

    pub fn with_group_id(self, group_id: impl Into<String>) -> Self {
        self.lock().group_id = group_id.into();
        self
    }

    pub fn set_child_pid(&self, pid: u32) {
        let mut s = self.lock();
        if let Some(lane) = s.active_lane() {
            lane.set_pid(pid);
        }
    }

    pub fn with_writer(self, writer: Box<dyn Write + Send>) -> Self {
        let mut s = self.lock();
        let enabled = s.milestones.enabled;
        s.milestones = MilestoneEmitter::new(enabled).with_writer(writer);
        drop(s);
        self
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, StageState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn enter_stage(&self, index: usize) {
        self.enter_stage_at(index, Instant::now());
    }

    pub fn enter_stage_at(&self, index: usize, now: Instant) {
        let mut s = self.lock();
        if s.stages.is_empty() || s.finished {
            return;
        }
        let next_idx = index.min(s.stages.len() - 1);
        s.current_stage = next_idx;
        s.detail = None;
        if let Some(p) = &mut s.progress {
            p.set_detail("");
            p.clear_explicit_eta();
        }
        if s.ensure_build().is_some() {
            for (idx, lane) in s.stage_lanes.iter().enumerate() {
                if idx < next_idx {
                    lane.finish();
                } else if idx == next_idx {
                    lane.set_state(BuildState::Normal);
                    lane.set_detail("");
                    lane.set_percent(0.0);
                }
            }
        }
        s.apply_stage_percent(0, true, now);
    }

    pub fn set_stage_percent(&self, stage_percent: u8) {
        self.set_stage_percent_at(stage_percent, Instant::now());
    }

    pub fn set_stage_percent_at(&self, stage_percent: u8, now: Instant) {
        self.lock().apply_stage_percent(stage_percent, false, now);
    }

    pub fn set_stage_counts(&self, done: u64, total: u64, unit: &str) {
        self.set_stage_counts_at(done, total, unit, Instant::now());
    }

    pub fn set_stage_counts_at(&self, done: u64, total: u64, unit: &str, now: Instant) {
        let mut s = self.lock();
        if s.finished {
            return;
        }
        let detail = format_counts(done, total, unit);
        s.detail = Some(detail.clone());
        if let Some(p) = &mut s.progress {
            p.set_detail(detail.clone());
        }
        if let Some(lane) = s.active_lane() {
            lane.set_detail(detail);
            if total > 0 {
                lane.set_progress(done, total, unit);
            }
        }
        let pct = if total > 0 { ((done.min(total) as f64 * 100.0) / total as f64).round() as u8 } else { 0 };
        s.apply_stage_percent(pct, false, now);
    }

    pub fn set_stage_detail(&self, detail: impl Into<String>) {
        let mut s = self.lock();
        let d = detail.into();
        s.detail = if d.trim().is_empty() { None } else { Some(d.clone()) };
        if let Some(p) = &mut s.progress {
            p.set_detail(d.clone());
        }
        if let Some(lane) = s.active_lane() {
            lane.set_detail(d);
        }
    }

    pub fn set_eta(&self, eta: Duration) {
        let mut s = self.lock();
        if let Some(p) = &mut s.progress {
            p.set_eta(eta);
        }
        if let Some(lane) = s.active_lane() {
            lane.set_eta(eta);
        }
    }

    /// Apply a `oneios_common::job::Snapshot` update to the active stage.
    pub fn apply_snapshot(&self, snapshot: &Snapshot) {
        let mut s = self.lock();
        if s.finished {
            return;
        }
        let detail = format_counts(snapshot.done, snapshot.total, snapshot.unit);
        s.detail = Some(detail.clone());
        if let Some(p) = &mut s.progress {
            p.set_detail(detail.clone());
            if let Some(eta) = snapshot.eta {
                p.set_eta(Duration::from_secs(eta));
            }
        }
        if let Some(lane) = s.active_lane() {
            lane.set_detail(detail);
            if let Some(eta) = snapshot.eta {
                lane.set_eta(Duration::from_secs(eta));
            }
            if snapshot.total > 0 {
                lane.set_progress(snapshot.done, snapshot.total, snapshot.unit);
            }
        }
        if snapshot.total > 0 {
            let pct = ((snapshot.done.min(snapshot.total) as f64 * 100.0) / snapshot.total as f64).round() as u8;
            s.apply_stage_percent(pct, false, Instant::now());
        } else {
            let overall = s.progress.as_ref().and_then(Progress::percent);
            let eta = s.progress.as_ref().and_then(Progress::eta);
            let agent_label = s.stage_label_agent();
            let detail = s.detail.clone();
            s.milestones.maybe_emit_at(
                Instant::now(),
                false,
                &Milestone {
                    percent: overall,
                    state: MilestoneState::Running,
                    stage: &agent_label,
                    detail: detail.as_deref(),
                    eta,
                },
            );
        }
    }

    /// Feed one line of child process output into the active stage.
    pub fn feed_line(&self, line: &str) -> bool {
        self.feed_line_at(line, Instant::now())
    }

    pub fn feed_line_at(&self, line: &str, now: Instant) -> bool {
        let Some(parsed) = parse_child_line(line) else {
            return false;
        };
        let mut s = self.lock();
        if s.finished {
            return false;
        }
        let detail = parsed.detail.or(parsed.label);
        if let Some(detail) = detail.clone() {
            s.detail = Some(detail.clone());
            if let Some(p) = &mut s.progress {
                p.set_detail(detail);
            }
        }
        if let Some(eta) = parsed.eta {
            if let Some(p) = &mut s.progress {
                p.set_eta(eta);
            }
        }
        if let Some(lane) = s.active_lane() {
            if let Some(detail) = detail {
                lane.set_detail(detail);
            }
            if let Some(eta) = parsed.eta {
                lane.set_eta(eta);
            }
        }
        if let Some(pct) = parsed.percent {
            s.apply_stage_percent(pct, false, now);
        } else {
            // Still allow time-based heartbeat if no percent is reported.
            let overall = s.progress.as_ref().and_then(Progress::percent);
            let eta = s.progress.as_ref().and_then(Progress::eta);
            let agent_label = s.stage_label_agent();
            let detail = s.detail.clone();
            s.milestones.maybe_emit_at(
                now,
                false,
                &Milestone {
                    percent: overall,
                    state: MilestoneState::Running,
                    stage: &agent_label,
                    detail: detail.as_deref(),
                    eta,
                },
            );
        }
        true
    }

    pub fn finish_ref(&self) {
        self.lock().finish_with(Instant::now());
    }

    pub fn fail_ref(&self, reason: impl Into<String>) {
        self.lock().fail_with(Instant::now(), &reason.into());
    }

    pub fn finish(self) {
        self.finish_ref();
    }

    pub fn fail(self, reason: impl Into<String>) {
        self.fail_ref(reason);
    }
}

impl Drop for StageTracker {
    fn drop(&mut self) {
        let mut s = self.lock();
        if !s.finished {
            s.finished = true;
            for lane in s.stage_lanes.drain(..) {
                lane.finish();
            }
            if let Some(build) = s.build.take() {
                build.finish();
            }
            let _ = s.progress.take();
        }
    }
}

/// Iterator adapter that reports progress through [`TaskProgress`] as items are consumed.
pub struct OneiosProgressIter<I> {
    inner: I,
    progress: TaskProgress,
}

impl<I: Iterator> Iterator for OneiosProgressIter<I> {
    type Item = I::Item;

    fn next(&mut self) -> Option<Self::Item> {
        let item = self.inner.next();
        if item.is_some() {
            self.progress.inc(1);
        } else {
            self.progress.finish_ref();
        }
        item
    }
}

/// Extension trait adding `.with_oneios_progress("Label")` to any [`ExactSizeIterator`].
pub trait OneiosProgressIterExt: ExactSizeIterator + Sized {
    fn with_oneios_progress(self, label: impl Into<String>) -> OneiosProgressIter<Self> {
        let total = self.len() as u64;
        OneiosProgressIter { inner: self, progress: TaskProgress::new(label).with_total(total) }
    }
}

impl<I: ExactSizeIterator> OneiosProgressIterExt for I {}

/// Read `\n`- or `\r`-delimited lines from a child stdout/stderr pipe so progress meters
/// (`curl`, `wget`, `git clone`, `rsync`, `ninja`, `cmake`, `cargo`) stream live.
pub fn read_lines_cr_lf<R: Read>(mut reader: R, mut on_line: impl FnMut(&str)) -> io::Result<()> {
    let mut buf = [0u8; 4096];
    let mut pending = Vec::with_capacity(256);
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            if !pending.is_empty() {
                on_line(&String::from_utf8_lossy(&pending));
                pending.clear();
            }
            return Ok(());
        }
        for &byte in &buf[..n] {
            if byte == b'\n' || byte == b'\r' {
                if !pending.is_empty() {
                    on_line(&String::from_utf8_lossy(&pending));
                    pending.clear();
                }
            } else {
                pending.push(byte);
                // Guard against unbounded memory on binary/non-delimited streams.
                if pending.len() >= 16 * 1024 {
                    on_line(&String::from_utf8_lossy(&pending));
                    pending.clear();
                }
            }
        }
    }
}

/// Output captured by [`run_command_capture_with_progress`].
#[derive(Debug)]
pub struct CommandOutput {
    pub status: ExitStatus,
    pub stdout: String,
    pub stderr: String,
}

/// Run a child command with piped stdout/stderr, streaming every `\r`/`\n`-delimited line
/// live into `on_line` while capturing stdout and stderr for error diagnostics.
pub fn run_command_capture_with_progress(
    command: &mut Command,
    on_line: impl Fn(&str) + Send + Sync,
) -> io::Result<CommandOutput> {
    let mut child = command.stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
    let stdout = child.stdout.take().expect("piped stdout");
    let stderr = child.stderr.take().expect("piped stderr");
    let (out_text, err_text, status) = std::thread::scope(|scope| {
        let on_line = &on_line;
        let out_h = scope.spawn(move || {
            let mut buf = String::new();
            let _ = read_lines_cr_lf(stdout, |line| {
                on_line(line);
                buf.push_str(line);
                buf.push('\n');
            });
            buf
        });
        let err_h = scope.spawn(move || {
            let mut buf = String::new();
            let _ = read_lines_cr_lf(stderr, |line| {
                on_line(line);
                buf.push_str(line);
                buf.push('\n');
            });
            buf
        });
        let status = child.wait();
        (out_h.join().unwrap_or_default(), err_h.join().unwrap_or_default(), status)
    });
    Ok(CommandOutput { status: status?, stdout: out_text, stderr: err_text })
}

/// Run a child command while forwarding its stdout/stderr lines and process-tree PID
/// into a [`TaskProgress`]. When `echo_output` is true, non-progress lines are echoed
/// to stderr/stdout as appropriate.
pub fn run_command_with_progress(
    command: &mut Command,
    progress: &TaskProgress,
    echo_output: bool,
) -> io::Result<ExitStatus> {
    run_command_streaming(command, |pid| progress.set_child_pid(pid), |line| progress.feed_line(line), echo_output)
}

/// Run a child command while forwarding its stdout/stderr lines and process-tree PID
/// into a [`StageTracker`].
pub fn run_command_with_stage(
    command: &mut Command,
    stage: &StageTracker,
    echo_output: bool,
) -> io::Result<ExitStatus> {
    run_command_streaming(command, |pid| stage.set_child_pid(pid), |line| stage.feed_line(line), echo_output)
}

fn run_command_streaming(
    command: &mut Command,
    on_spawn: impl FnOnce(u32),
    feed: impl Fn(&str) -> bool + Send + Sync,
    echo_output: bool,
) -> io::Result<ExitStatus> {
    let mut child = command.stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
    on_spawn(child.id());
    let stdout = child.stdout.take().expect("piped stdout");
    let stderr = child.stderr.take().expect("piped stderr");
    std::thread::scope(|scope| {
        let feed = &feed;
        let out_h = scope.spawn(move || {
            let _ = read_lines_cr_lf(stdout, |line| {
                let parsed = feed(line);
                if echo_output && !parsed {
                    let mut out = io::stdout().lock();
                    let _ = writeln!(out, "{line}");
                }
            });
        });
        let err_h = scope.spawn(move || {
            let _ = read_lines_cr_lf(stderr, |line| {
                let parsed = feed(line);
                if echo_output && !parsed {
                    let mut err = io::stderr().lock();
                    let _ = writeln!(err, "{line}");
                }
            });
        });
        let status = child.wait();
        let _ = out_h.join();
        let _ = err_h.join();
        status
    })
}

struct JobProgressSink {
    progress: TaskProgress,
    used: AtomicBool,
}

impl Sink for JobProgressSink {
    fn step(&self, step: &str) {
        if let Some(stage) = active_stage() {
            stage.set_stage_detail(step);
        } else {
            self.used.store(true, Ordering::Relaxed);
            self.progress.set_indeterminate(step);
        }
    }

    fn progress(&self, snapshot: &Snapshot) {
        if let Some(stage) = active_stage() {
            stage.apply_snapshot(snapshot);
        } else {
            self.used.store(true, Ordering::Relaxed);
            self.progress.apply_snapshot(snapshot);
        }
    }

    fn row(&self, _: &str, _: &[(&str, serde_json::Value)]) {}
    fn heat(&self, _: &str, _: &str, _: &str, _: &Reading) {}
}

static ACTIVE_STAGE: std::sync::RwLock<Option<Arc<StageTracker>>> = std::sync::RwLock::new(None);

/// Return the process's currently active [`StageTracker`], if any.
pub fn active_stage() -> Option<Arc<StageTracker>> {
    ACTIVE_STAGE.read().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Create a multi-lane AK Code v2 [`BuildReporter`] with automatic 2-second process-tree
/// resource sampling (CPU %, RSS/Peak RAM, Disk I/O, process & thread counts), respecting
/// `--quiet`, `--json`, `--progress off|json`, and `AKCODE_PROGRESS=0`.
///
/// Uses [`TransportMode::HttpOnly`] when `stderr` is non-TTY with an AK Code HTTP endpoint
/// so raw OSC `9;4` bytes never pollute piped stderr.
pub fn build_reporter(
    id: impl Into<String>,
    label: impl Into<String>,
    group_id: impl Into<String>,
) -> Option<BuildReporter> {
    build_reporter_for_env(id, label, group_id, &Environment::detect())
}

fn build_reporter_transport(env: &Environment) -> Option<TransportMode> {
    if env.is_suppressed() {
        return None;
    }
    if !env.stderr_is_tty || env.term_is_dumb {
        env.akcode_url.as_ref().map(|_| TransportMode::HttpOnly)
    } else {
        Some(TransportMode::Auto)
    }
}

fn build_reporter_for_env(
    id: impl Into<String>,
    label: impl Into<String>,
    group_id: impl Into<String>,
    env: &Environment,
) -> Option<BuildReporter> {
    let transport = build_reporter_transport(env)?;
    Some(
        BuildReporter::new(id, label)
            .group_id(group_id)
            .pid(std::process::id())
            .with_transport(transport)
            .with_resource_sampling(Duration::from_secs(2)),
    )
}

/// Apply a parsed `@@BUILD_PROGRESS` JSON record (`phase`, `done`, `total`, `unit`, `eta_secs`)
/// to an AK Code v2 [`LaneHandle`].
pub fn apply_build_progress_json(lane: &LaneHandle, value: &serde_json::Value) {
    if let Some(phase) = value.get("phase").and_then(serde_json::Value::as_str) {
        if !phase.trim().is_empty() {
            lane.set_detail(phase);
        }
    }
    if let Some(eta) = value.get("eta_secs").and_then(serde_json::Value::as_u64) {
        lane.set_eta(Duration::from_secs(eta));
    }
    if let (Some(done), Some(total)) =
        (value.get("done").and_then(serde_json::Value::as_u64), value.get("total").and_then(serde_json::Value::as_u64))
    {
        if total > 0 {
            let unit = value.get("unit").and_then(serde_json::Value::as_str).unwrap_or("items");
            lane.set_progress(done, total, unit);
        }
    }
}

/// RAII guard that registers a [`StageTracker`] as the process's active stage reporter so
/// nested `oneios_common::job` progress updates flow into the current stage instead of
/// creating a competing progress bar.
pub struct ActiveStageGuard {
    stage: Arc<StageTracker>,
    previous: Option<Arc<StageTracker>>,
    completed: bool,
}

impl ActiveStageGuard {
    /// Register `stage` as active for the lifetime of this guard.
    pub fn install(stage: Arc<StageTracker>) -> Self {
        let previous = ACTIVE_STAGE.write().unwrap_or_else(|e| e.into_inner()).replace(stage.clone());
        Self { stage, previous, completed: false }
    }

    pub fn stage(&self) -> &Arc<StageTracker> {
        &self.stage
    }

    pub fn enter_stage(&self, index: usize) {
        self.stage.enter_stage(index);
    }

    pub fn set_stage_percent(&self, percent: u8) {
        self.stage.set_stage_percent(percent);
    }

    pub fn set_stage_counts(&self, done: u64, total: u64, unit: &str) {
        self.stage.set_stage_counts(done, total, unit);
    }

    pub fn set_stage_detail(&self, detail: impl Into<String>) {
        self.stage.set_stage_detail(detail);
    }

    pub fn set_eta(&self, eta: Duration) {
        self.stage.set_eta(eta);
    }

    pub fn feed_line(&self, line: &str) -> bool {
        self.stage.feed_line(line)
    }

    pub fn finish(mut self) {
        self.completed = true;
        self.stage.finish_ref();
        *ACTIVE_STAGE.write().unwrap_or_else(|e| e.into_inner()) = self.previous.take();
    }

    pub fn fail(mut self, reason: impl Into<String>) {
        self.completed = true;
        self.stage.fail_ref(reason);
        *ACTIVE_STAGE.write().unwrap_or_else(|e| e.into_inner()) = self.previous.take();
    }
}

impl Drop for ActiveStageGuard {
    fn drop(&mut self) {
        if !self.completed {
            *ACTIVE_STAGE.write().unwrap_or_else(|e| e.into_inner()) = self.previous.take();
        }
    }
}

/// Convenience helper: construct a [`StageTracker`] and activate it with an [`ActiveStageGuard`].
pub fn stage_pipeline<S: Into<String> + Clone>(title: impl Into<String>, stages: &[S]) -> ActiveStageGuard {
    ActiveStageGuard::install(Arc::new(StageTracker::new(title, stages)))
}

/// Construct a [`StageTracker`] that emits only throttled `[oneios progress]` agent milestones
/// (`TransportMode::Off`), used by parallel orchestrators (`build all`, `release`) that own a
/// dedicated multi-lane [`BuildReporter`] so AK Code shows one unified card without duplicates.
pub fn stage_pipeline_milestones_only<S: Into<String> + Clone>(
    title: impl Into<String>,
    stages: &[S],
) -> ActiveStageGuard {
    let mut policy = Policy::detect();
    policy.transport = TransportMode::Off;
    ActiveStageGuard::install(Arc::new(StageTracker::with_policy(title, stages, policy)))
}

/// RAII guard that bridges `oneios_common::job` progress events to [`TaskProgress`]
/// for standalone commands (when no `build_progress` or `serve` sink is already installed).
pub struct JobSinkGuard {
    sink: Arc<JobProgressSink>,
    failed: bool,
}

impl JobSinkGuard {
    /// Mark the job failed before releasing the sink.
    pub fn fail(mut self, reason: impl Into<String>) {
        self.failed = true;
        if self.sink.used.load(Ordering::Relaxed) {
            self.sink.progress.fail_ref(reason);
        }
        job::set_sink(None);
    }
}

impl Drop for JobSinkGuard {
    fn drop(&mut self) {
        if !self.failed {
            if self.sink.used.load(Ordering::Relaxed) {
                self.sink.progress.finish_ref();
            }
            job::set_sink(None);
        }
    }
}

/// Install a `job::Sink` bridged to [`TaskProgress`] if no sink is currently active and
/// progress emission is not suppressed.
pub fn install_job_sink(title: impl Into<String>) -> Option<JobSinkGuard> {
    let policy = Policy::detect();
    if job::listening() || (policy.transport == TransportMode::Off && !policy.agent_milestones) {
        return None;
    }
    let sink =
        Arc::new(JobProgressSink { progress: TaskProgress::with_policy(title, policy), used: AtomicBool::new(false) });
    job::set_sink(Some(sink.clone()));
    Some(JobSinkGuard { sink, failed: false })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    #[derive(Clone, Default)]
    struct SharedBuf(Arc<Mutex<Vec<u8>>>);

    impl SharedBuf {
        fn text(&self) -> String {
            String::from_utf8(self.0.lock().unwrap().clone()).unwrap()
        }
    }

    impl Write for SharedBuf {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn auto_detects_akcode_agent_and_interactive_terminal() {
        // 1. AK Code with piped/agent stderr -> HttpOnly + agent milestones (no raw OSC on piped stderr).
        let env = Environment {
            akcode_url: Some("http://127.0.0.1:3773/api/progress".into()),
            akcode_thread_id: Some("thread-123".into()),
            stderr_is_tty: false,
            ..Default::default()
        };
        assert!(env.in_akcode());
        assert!(env.is_agent_stderr());
        assert_eq!(
            env.policy(),
            Policy { transport: TransportMode::HttpOnly, agent_milestones: true, in_akcode: true }
        );

        // 2. Interactive human terminal outside AK Code -> OSC/Auto, no duplicate agent milestones.
        let tty = Environment { stderr_is_tty: true, ..Default::default() };
        assert!(!tty.in_akcode());
        assert!(!tty.is_agent_stderr());
        assert_eq!(tty.policy(), Policy { transport: TransportMode::Auto, agent_milestones: false, in_akcode: false });

        // 3. AK Code interactive PTY -> Auto (HTTP + OSC) AND agent milestones (T3CODE_THREAD_ID set).
        let ak_tty = Environment {
            akcode_url: Some("http://127.0.0.1:3773/api/progress".into()),
            akcode_thread_id: Some("thread-123".into()),
            stderr_is_tty: true,
            ..Default::default()
        };
        assert_eq!(ak_tty.policy(), Policy { transport: TransportMode::Auto, agent_milestones: true, in_akcode: true });

        // 4. Plain piped stderr without AK Code URL -> TransportMode::Off (no raw OSC), agent milestones enabled.
        let pipe = Environment { stderr_is_tty: false, ..Default::default() };
        assert_eq!(pipe.policy(), Policy { transport: TransportMode::Off, agent_milestones: true, in_akcode: false });
    }

    #[test]
    fn suppresses_progress_on_json_quiet_progress_off_json_and_env() {
        let base = Environment {
            akcode_url: Some("http://127.0.0.1:3773/api/progress".into()),
            akcode_thread_id: Some("thread-123".into()),
            stderr_is_tty: true,
            ..Default::default()
        };
        for suppressed in [
            Environment { disabled_env: true, ..base.clone() },
            Environment { quiet: true, ..base.clone() },
            Environment { json_mode: true, ..base.clone() },
            Environment { progress_off: true, ..base.clone() },
            Environment { progress_json: true, ..base.clone() },
        ] {
            assert!(suppressed.is_suppressed());
            let p = suppressed.policy();
            assert_eq!(p.transport, TransportMode::Off);
            assert!(!p.agent_milestones);
        }
    }

    #[test]
    fn detects_cli_suppression_flags() {
        let argv = |items: &[&str]| items.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        assert_eq!(detect_cli_suppression(&argv(&["oneios-tool", "build", "all"])), (false, false, false, false));
        assert_eq!(
            detect_cli_suppression(&argv(&["oneios-tool", "--quiet", "build", "all"])),
            (true, false, false, false)
        );
        assert_eq!(
            detect_cli_suppression(&argv(&["oneios-tool", "phone", "gsi", "probe", "--json"])),
            (false, true, false, false)
        );
        assert_eq!(
            detect_cli_suppression(&argv(&["oneios-tool", "build", "--progress", "off", "kernel"])),
            (false, false, true, false)
        );
        assert_eq!(
            detect_cli_suppression(&argv(&["oneios-tool", "build", "--progress=json", "kernel"])),
            (false, false, false, true)
        );
        assert_eq!(
            detect_cli_suppression(&argv(&["oneios-tool", "serve", "--stage", "/tmp"])),
            (false, true, false, false)
        );
        assert_eq!(
            detect_cli_suppression(&argv(&["oneios-tool", "build", "kernel", "--", "--json"])),
            (false, false, false, false)
        );
    }

    #[test]
    fn formats_parseable_milestone_lines() {
        let line = format_milestone(
            Some(42),
            MilestoneState::Running,
            "Stage 2/4: Packing super.img",
            Some("2.1 GB / 5.0 GB"),
            Some(Duration::from_secs(80)),
        );
        assert_eq!(line, "[oneios progress] 42% | Stage 2/4: Packing super.img | 2.1 GB / 5.0 GB | ETA 1m 20s");

        let done = format_milestone(Some(100), MilestoneState::Done, "Stage 4/4: Verify", None, None);
        assert_eq!(done, "[oneios progress] 100% | Stage 4/4: Verify | done");

        let err =
            format_milestone(None, MilestoneState::Error, "Stage 2/4: Packing super.img", Some("disk full"), None);
        assert_eq!(err, "[oneios progress] ERROR | Stage 2/4: Packing super.img | disk full");
    }

    #[test]
    fn throttles_milestones_by_ten_percent_fifteen_seconds_and_stage_transitions() {
        let buf = SharedBuf::default();
        let policy = Policy { transport: TransportMode::Off, agent_milestones: true, in_akcode: false };
        let stages =
            StageTracker::with_policy("OneiOS", &["Download", "Pack"], policy).with_writer(Box::new(buf.clone()));

        let t0 = Instant::now();
        // Stage transition emits immediately (0%).
        stages.enter_stage_at(0, t0);
        // 1%..18% inside stage 0 maps to 1%..9% overall (< 10% step, < 15s) -> suppressed!
        for step in 1..=18u8 {
            stages.set_stage_percent_at(step, t0 + Duration::from_secs(1));
        }
        assert_eq!(buf.text().lines().count(), 1, "sub-10% updates within 15s must be throttled: {}", buf.text());

        // 20% in stage 0 -> 10% overall -> emits!
        stages.set_stage_percent_at(20, t0 + Duration::from_secs(2));
        assert_eq!(buf.text().lines().count(), 2, "10% step must emit: {}", buf.text());

        // Same percent after 16s -> elapsed >= 15s heartbeat emits!
        stages.set_stage_percent_at(22, t0 + Duration::from_secs(18));
        assert_eq!(buf.text().lines().count(), 3, ">=15s heartbeat must emit: {}", buf.text());

        // Entering stage 1 -> stage transition emits immediately!
        stages.enter_stage_at(1, t0 + Duration::from_secs(19));
        assert_eq!(buf.text().lines().count(), 4, "stage transition must emit: {}", buf.text());

        // Done emits immediately!
        stages.finish();
        let lines: Vec<String> = buf.text().lines().map(str::to_owned).collect();
        assert_eq!(lines.len(), 5, "finish must emit done line: {lines:?}");
        assert!(lines[0].contains("[oneios progress] 0% | Stage 1/2: Download"));
        assert!(lines[1].contains("[oneios progress] 10% | Stage 1/2: Download"));
        assert!(lines[3].contains("[oneios progress] 50% | Stage 2/2: Pack"));
        assert!(lines[4].contains("[oneios progress] 100% | Stage 2/2: Pack | done"));
    }

    #[test]
    fn emits_error_milestone_on_fail() {
        let buf = SharedBuf::default();
        let policy = Policy { transport: TransportMode::Off, agent_milestones: true, in_akcode: false };
        let stages =
            StageTracker::with_policy("Release", &["Build", "Publish"], policy).with_writer(Box::new(buf.clone()));
        stages.enter_stage(0);
        stages.fail("signing failed");
        let text = buf.text();
        assert!(text.contains("[oneios progress] ERROR | Stage 1/2: Build | signing failed"), "{text}");
    }

    #[test]
    fn forwards_subprocess_lines_and_cr_lf_streams() {
        let buf = SharedBuf::default();
        let policy = Policy { transport: TransportMode::Off, agent_milestones: true, in_akcode: false };
        let tracker = TaskProgress::with_policy("Syncing", policy).with_writer(Box::new(buf.clone()));
        let t0 = Instant::now();

        assert!(tracker.feed_line_at("[120/400] Compiling super.c", t0));
        assert!(tracker.feed_line_at(
            " 42 100M   42 42.0M    0     0  12.5M      0  0:00:08  0:00:03  0:00:05 12.5M",
            t0 + Duration::from_secs(1)
        ));
        assert!(tracker.feed_line_at(
            "@@BUILD_PROGRESS {\"phase\":\"pack\",\"done\":75,\"total\":100,\"unit\":\"files\",\"eta_secs\":12}",
            t0 + Duration::from_secs(2)
        ));
        assert!(!tracker.feed_line_at("unrelated log line", t0 + Duration::from_secs(2)));
        tracker.finish();

        let text = buf.text();
        assert!(text.contains("[oneios progress] 30% | Compiling super.c | 120/400"), "{text}");
        assert!(text.contains("[oneios progress] 42% | Downloading | 12.5M/s | ETA 5s"), "{text}");
        assert!(text.contains("[oneios progress] 75% | pack | 75 / 100 files | ETA 12s"), "{text}");
        assert!(text.contains("| done"), "{text}");

        // Verify CR-delimited curl/git progress lines split cleanly.
        let mut seen = Vec::new();
        read_lines_cr_lf("Receiving objects: 20% (2/10)\rReceiving objects: 80% (8/10)\r\n".as_bytes(), |line| {
            seen.push(line.to_owned());
        })
        .unwrap();
        assert_eq!(seen, vec!["Receiving objects: 20% (2/10)", "Receiving objects: 80% (8/10)"]);
    }

    #[test]
    fn iterator_adapter_completes_cleanly() {
        let buf = SharedBuf::default();
        let items: Vec<u32> = (0..5).collect();
        let mut iter = items.into_iter().with_oneios_progress("Checking");
        iter.progress = TaskProgress::with_policy(
            "Checking",
            Policy { transport: TransportMode::Off, agent_milestones: true, in_akcode: false },
        )
        .with_total(5)
        .with_writer(Box::new(buf.clone()));
        let collected: Vec<u32> = iter.collect();
        assert_eq!(collected, vec![0, 1, 2, 3, 4]);
        let text = buf.text();
        assert!(text.contains("[oneios progress] 20% | Checking"), "{text}");
        assert!(text.contains("[oneios progress] 100% | Checking | done"), "{text}");
    }

    #[cfg(unix)]
    #[test]
    fn streams_real_subprocess_progress_into_stage_tracker() {
        let buf = SharedBuf::default();
        let policy = Policy { transport: TransportMode::Off, agent_milestones: true, in_akcode: false };
        let stages =
            StageTracker::with_policy("Build", &["Compile", "Link"], policy).with_writer(Box::new(buf.clone()));
        stages.enter_stage(0);
        let mut cmd = Command::new("sh");
        cmd.args(["-c", "printf '[25/100] Compiling a.c\\n[80/100] Compiling b.c\\n'"]);
        let status = run_command_with_stage(&mut cmd, &stages, false).unwrap();
        assert!(status.success());
        stages.enter_stage(1);
        stages.finish();

        let text = buf.text();
        assert!(text.contains("[oneios progress] 0% | Stage 1/2: Compile"), "{text}");
        assert!(text.contains("[oneios progress] 13% | Stage 1/2: Compile | 25/100"), "{text}");
        assert!(text.contains("[oneios progress] 40% | Stage 1/2: Compile | 80/100"), "{text}");
        assert!(text.contains("[oneios progress] 50% | Stage 2/2: Link"), "{text}");
        assert!(text.contains("[oneios progress] 100% | Stage 2/2: Link | done"), "{text}");
    }

    #[test]
    fn active_stage_guard_restores_previous_stage_on_drop() {
        let buf = SharedBuf::default();
        let policy = Policy { transport: TransportMode::Off, agent_milestones: true, in_akcode: false };
        let outer =
            Arc::new(StageTracker::with_policy("Outer", &["A", "B"], policy).with_writer(Box::new(buf.clone())));
        let guard = ActiveStageGuard::install(outer.clone());
        assert!(active_stage().is_some());
        guard.enter_stage(0);
        guard.set_stage_counts(50, 100, "files");
        guard.finish();
        assert!(active_stage().is_none());
        let text = buf.text();
        assert!(text.contains("50 / 100 files"), "{text}");
        assert!(text.contains("| done"), "{text}");
    }

    #[test]
    fn build_reporter_transport_respects_suppression_and_tty() {
        let piped_akcode = Environment {
            akcode_url: Some("http://127.0.0.1:3773/api/progress".into()),
            stderr_is_tty: false,
            ..Default::default()
        };
        assert_eq!(build_reporter_transport(&piped_akcode), Some(TransportMode::HttpOnly));

        let piped_plain = Environment { stderr_is_tty: false, ..Default::default() };
        assert_eq!(build_reporter_transport(&piped_plain), None);

        let tty = Environment { stderr_is_tty: true, ..Default::default() };
        assert_eq!(build_reporter_transport(&tty), Some(TransportMode::Auto));

        let suppressed = Environment { quiet: true, ..piped_akcode.clone() };
        assert_eq!(build_reporter_transport(&suppressed), None);
        assert!(build_reporter_for_env("id", "label", "group", &suppressed).is_none());
    }

    #[test]
    fn apply_build_progress_json_updates_lane_snapshot() {
        let build = BuildReporter::new("test-build", "OneiOS · Test")
            .group_id("oneios-test")
            .with_transport(TransportMode::Off);
        let lane = build.lane("kernel", "Kernel");
        let record = serde_json::json!({
            "phase": "compile",
            "done": 40,
            "total": 80,
            "unit": "objs",
            "eta_secs": 35
        });
        apply_build_progress_json(&lane, &record);

        let snap = build.snapshot();
        assert_eq!(snap.id, "test-build");
        assert_eq!(snap.group_id.as_deref(), Some("oneios-test"));
        assert_eq!(snap.lanes.len(), 1);
        let l = &snap.lanes[0];
        assert_eq!(l.id, "kernel");
        assert_eq!(l.detail.as_deref(), Some("compile"));
        assert_eq!(l.current, Some(40));
        assert_eq!(l.total, Some(80));
        assert_eq!(l.unit.as_deref(), Some("objs"));
        assert_eq!(l.eta_seconds, Some(35));
        assert_eq!(l.percent, Some(50.0));
        lane.finish();
        build.finish();
    }
}
