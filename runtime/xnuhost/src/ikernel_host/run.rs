// SPDX-License-Identifier: MIT
//! The session of `xnuhost --mode ikernel` (engine=ikernel), from the finished config to the exit code.
//!
//! 1. What iOS gets: every online CPU (this process's affinity widened to all of them before any thread or child
//!    exists, so ikernel and every iOS process inherit it), no RAM block, no lock, no prefault, no CPU or GPU cap of
//!    ours (options.rs `Resources`, the `ikernel: cpus=...` line), and the realtime policy (realtime.rs, its line).
//! 2. xnuhost becomes the child subreaper and takes the stop signals and SIGCHLD on a signalfd, before any thread.
//! 3. The panel by DRM takeover (display::init), at its own mode.
//! 4. The GPU host when one is set (it says `gpu-host: listening on ...` before ikernel may connect), then ikernel
//!    with the command line of options.rs. Each child's output goes to xnuhost.log on its own thread (childlog.rs).
//! 5. The main thread is the return guard: SCHED_FIFO 50 when the realtime band is granted, blocked in one poll on
//!    the signalfd and the graceful timer (supervisor::wait).
//! 6. The end, always: every descendant killed and reaped, the panel given back, the exit code (supervisor.rs).

use std::ffi::CString;
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use onebridges::hw::host_device::host_read;
use xh_core::{loge, logi};

use super::bridge::{Bridge, Paths, ReturnHook, TorchMode};
use super::childlog::{self, Event};
use super::control_link::{self, ControlLink, Display as ControlDisplay, Reports as ControlReports};
use super::gpu_warmup;
use super::options::{self, GpuEngine, GuestOs, InputModeSetting, Panel, RefreshSource, Resources, Settings};
use super::realtime::{self, Policy, Throttle};
use super::supervisor::{self, End};
use crate::config::{Config, Encoder10, SessionMode};
use crate::display;
use crate::session::{EXIT_RESTART, EXIT_SETUP};

/// Set by the control link's restart callback when the OneiOS app asks for an in-place "Restart OneiOS". The session
/// is then stopped gracefully (SIGTERM to self), and `main` returns [`EXIT_RESTART`] only AFTER every guard has
/// dropped (usb_mux restore, hid/control stop, bridge stop, display close, and the sapd session Drop unmount), so the
/// session owner relaunches xnuhost cleanly. The way back to One UI is never left wedged, and we never `exec` in place.
static GUEST_RESTART_REQUESTED: AtomicBool = AtomicBool::new(false);

/// Probes `/dev/kgsl-3d0` via `IOCTL_KGSL_DEVICE_GETPROPERTY(KGSL_PROP_DEVICE_INFO)` and returns
/// the raw hardware `chip_id` for `ikernel-gpu-engine=nativemetal` hardware gating.
fn probe_kgsl_chip_id() -> Result<u32, String> {
    use std::ffi::c_void;
    use std::mem::size_of;
    use std::os::fd::AsRawFd;

    #[repr(C)]
    struct KgslDeviceGetproperty {
        kind: u32,
        value: *mut c_void,
        sizebytes: usize,
    }
    #[repr(C)]
    #[derive(Default)]
    struct KgslDevinfo {
        device_id: u32,
        chip_id: u32,
        mmu_enabled: u32,
        gmem_gpubaseaddr: libc::c_ulong,
        gpu_id: u32,
        gmem_sizebytes: usize,
    }

    const KGSL_IOC_TYPE: u8 = 0x09;
    const KGSL_PROP_DEVICE_INFO: u32 = 0x01;
    const IOCTL_KGSL_DEVICE_GETPROPERTY: u32 =
        xh_core::ioctl::iowr(KGSL_IOC_TYPE, 0x02, size_of::<KgslDeviceGetproperty>());

    let file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open("/dev/kgsl-3d0")
        .map_err(|e| format!("open /dev/kgsl-3d0: {e}"))?;
    let mut info = KgslDevinfo::default();
    let mut prop = KgslDeviceGetproperty {
        kind: KGSL_PROP_DEVICE_INFO,
        value: (&raw mut info).cast::<c_void>(),
        sizebytes: size_of::<KgslDevinfo>(),
    };
    // SAFETY: `file` is an open `/dev/kgsl-3d0` fd and `prop`/`info` match KGSL UAPI layouts.
    let rc = unsafe { libc::ioctl(file.as_raw_fd(), IOCTL_KGSL_DEVICE_GETPROPERTY as _, &mut prop) };
    if rc != 0 {
        return Err(format!("KGSL_PROP_DEVICE_INFO: {}", std::io::Error::last_os_error()));
    }
    Ok(info.chip_id)
}
/// How long the GPU host may take to listen before setup fails (ms).
pub const GPU_HOST_START_MS: u64 = 15_000;
/// The scanout link's socket (abstract namespace): xnuhost listens, the GPU host connects (PROTOCOL.md).
pub const SCANOUT_SOCKET: &str = "@oneios-scanout";

// Android libc already returns a usize; Linux libc exposes a C int.
#[cfg(target_os = "android")]
const CPU_SET_LIMIT: usize = libc::CPU_SETSIZE;
#[cfg(not(target_os = "android"))]
const CPU_SET_LIMIT: usize = libc::CPU_SETSIZE as usize;

/// The CPUs a `/sys/devices/system/cpu/online` list names ("0-7", "0,2-3").
pub fn parse_cpu_list(text: &str) -> Vec<usize> {
    let mut out = Vec::new();
    for part in text.trim().split(',').filter(|p| !p.is_empty()) {
        let (a, b) = part.split_once('-').unwrap_or((part, part));
        let (Ok(a), Ok(b)) = (a.trim().parse::<usize>(), b.trim().parse::<usize>()) else { continue };
        if a <= b && b < CPU_SET_LIMIT {
            out.extend(a..=b);
        }
    }
    out.sort_unstable();
    out.dedup();
    out
}

/// Every online CPU, and this thread's affinity (inherited by every thread and child made after) widened to all of
/// them: a launcher's narrower mask never reaches iOS. The cgroup's cpuset still bounds it (xnuhost never leaves its
/// cgroup). Returns the CPUs.
pub fn claim_all_cpus() -> Vec<usize> {
    let cpus =
        std::fs::read_to_string("/sys/devices/system/cpu/online").map(|t| parse_cpu_list(&t)).unwrap_or_default();
    let cpus = if cpus.is_empty() {
        (0..std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1)).collect()
    } else {
        cpus
    };
    // SAFETY: a local cpu_set_t filled with CPU_SET, then sched_setaffinity of this thread.
    unsafe {
        let mut set: libc::cpu_set_t = std::mem::zeroed();
        for &c in &cpus {
            libc::CPU_SET(c, &mut set);
        }
        if libc::sched_setaffinity(0, std::mem::size_of::<libc::cpu_set_t>(), &set) != 0 {
            loge!("ikernel: the affinity to every CPU: {}", std::io::Error::last_os_error());
        }
    }
    cpus
}

/// The GPU host's command line: Vulkan for iOS on `GPU_SOCKET`, its frames to xnuhost's scanout link at the panel's
/// mode (runtime/ikernel-gpuhost/PROTOCOL.md), plus `--driver DIR` when a custom Vulkan driver (Mesa Turnip) is
/// staged or configured. Frame hints are on by default on every phone; `ikernel-features=-frame-hint` passes
/// `--no-frame-hint`.
///
/// `panel` is the guest's display. With `turn` (90 or 270 degrees clockwise) the GPU host draws it turned into a window
/// of the panel's own KMS mode, whose sides are the other way round.
pub fn gpu_host_argv(
    path: &str,
    panel: Panel,
    turn: u32,
    driver: Option<&str>,
    frame_hint: bool,
    scanout_mode: Option<(u32, u32)>,
    adapt: bool,
) -> Vec<String> {
    let mut argv = vec![
        path.to_owned(),
        "--scanout".into(),
        SCANOUT_SOCKET.into(),
        "--mode".into(),
        format!("{}x{}", panel.width, panel.height),
    ];
    if !frame_hint {
        argv.push("--no-frame-hint".into());
    }
    if turn != 0 {
        argv.push("--scanout-turn".into());
        argv.push(turn.to_string());
    }
    if let Some((width, height)) = scanout_mode {
        argv.push("--scanout-mode".into());
        argv.push(format!("{width}x{height}"));
    }
    if let Some(dir) = driver.filter(|d| !d.is_empty()) {
        argv.push("--driver".into());
        argv.push(dir.to_owned());
    }
    if adapt {
        argv.push("--adapt".into());
    }
    argv.push(options::GPU_SOCKET.into());
    argv
}

/// The display iOS gets on a panel of KMS mode `mode`, and the clockwise turn its picture takes there. Touch, the pen and
/// every report use the turned size: the digitizers already follow the upright phone.
fn guest_panel(mode: Panel, rotate: crate::config::PanelRotate) -> (Panel, u32) {
    match rotate.turn(mode.width, mode.height) {
        0 => (mode, 0),
        turn => (Panel { width: mode.height, height: mode.width, hz: mode.hz }, turn),
    }
}

/// Resolved guest display geometry, PPI, scanout turn, and touch rotation for an `ikernel` session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GuestDisplayPlan {
    pub panel: Panel,
    pub ppi: u32,
    pub scanout_turn: u32,
    pub touch_rotate: u32,
}

/// Resolves guest display size, PPI, GPU scanout turn, and touch rotation from the host KMS mode.
///
/// - [`GuestOs::Ios`]: identical to [`guest_panel`] (preserves Fold5 / S24 Ultra iOS behavior unchanged).
/// - [`GuestOs::MacOs`]: on a portrait phone (`kms_w < kms_h`, e.g. S24 Ultra `1440x3120`), defaults to `turn = 270`
///   (honoring explicit `panel-rotate=90|270`, or `0` for `panel-rotate=0|off`), caps default desktop width to
///   `<= 2560` preserving physical aspect ratio aligned to 2 pixels (`3120x1440` -> `2560x1182`), and uses default PPI
///   `416` for a 2x HiDPI `1280x591` logical desktop unless `ikernel-ppi` or `ikernel-panel` is explicitly set.
pub fn guest_display_plan(
    kms_w: u32,
    kms_h: u32,
    hz: u32,
    panel_rotate: crate::config::PanelRotate,
    guest_os: GuestOs,
    ikernel_panel: Option<(u32, u32)>,
    ikernel_ppi: Option<u32>,
) -> GuestDisplayPlan {
    match guest_os {
        GuestOs::Ios => {
            let (panel, turn) = guest_panel(Panel { width: kms_w, height: kms_h, hz }, panel_rotate);
            GuestDisplayPlan {
                panel,
                ppi: ikernel_ppi.unwrap_or(options::DEFAULT_PPI),
                scanout_turn: turn,
                touch_rotate: 0,
            }
        }
        GuestOs::MacOs => {
            use crate::config::PanelRotate;
            let turn = if kms_w < kms_h {
                match panel_rotate {
                    PanelRotate::Auto | PanelRotate::R270 => 270,
                    PanelRotate::R90 => 90,
                    PanelRotate::R0 => 0,
                }
            } else {
                0
            };
            let (phys_w, phys_h) = if turn == 90 || turn == 270 { (kms_h, kms_w) } else { (kms_w, kms_h) };
            let (width, height) = if let Some((w, h)) = ikernel_panel {
                (w, h)
            } else if phys_w > options::DEFAULT_MACOS_MAX_WIDTH {
                let w = options::DEFAULT_MACOS_MAX_WIDTH;
                let h = (((u64::from(phys_h) * u64::from(w) + u64::from(phys_w)) / (2 * u64::from(phys_w))) * 2) as u32;
                (w, h.max(240))
            } else {
                ((phys_w & !1).max(320), (phys_h & !1).max(240))
            };
            GuestDisplayPlan {
                panel: Panel { width, height, hz },
                ppi: ikernel_ppi.unwrap_or(options::DEFAULT_MACOS_PPI),
                scanout_turn: turn,
                touch_rotate: turn,
            }
        }
    }
}

/// Default `TU_DEBUG` for staged Mesa Turnip (`ikernel-gpu-driver`) on Adreno 750, matching hosted
/// `userland/metal/rt/RtSwitches.inc` (disables concurrent binning while letting Turnip select GMEM/sysmem).
pub const DEFAULT_TURNIP_TU_DEBUG: &str = "nocb";

pub(super) fn set_env_var(out: &mut Vec<String>, key: &str, value: &str) {
    let prefix = format!("{key}=");
    out.retain(|e| !e.starts_with(&prefix));
    out.push(format!("{prefix}{value}"));
}

// Android's inherited shell home may disappear behind the session's /data bind.
// Reims uses HOME/.cache. Android Mesa defaults its own cache off because EGL normally
// supplies a blob cache. Native Vulkan has no EGL layer to do that work.
fn gpu_cache_env(env: &mut Vec<String>, data: &str, usable: impl Fn(&str) -> bool) {
    if !data.starts_with('/') || data == "/" {
        return;
    }
    if !env.iter().any(|e| e.starts_with("MESA_SHADER_CACHE_DISABLE=")) {
        env.push("MESA_SHADER_CACHE_DISABLE=false".into());
    }
    if !env.iter().any(|e| e.starts_with("MESA_SHADER_CACHE_DIR=") || e.starts_with("MESA_GLSL_CACHE_DIR=")) {
        env.push(format!("MESA_SHADER_CACHE_DIR={}/.cache", data.trim_end_matches('/')));
    }
    if env
        .iter()
        .filter_map(|e| e.strip_prefix("HOME="))
        .any(|home| home.starts_with('/') && home != "/" && usable(home))
    {
        return;
    }
    set_env_var(env, "HOME", data);
    if !env.iter().any(|e| e.starts_with("XDG_CACHE_HOME=")) {
        env.push(format!("XDG_CACHE_HOME={}/.cache", data.trim_end_matches('/')));
    }
}

/// Child environment for `ikernel-gpuhost`:
/// - prepends `<runtime>/lib` (and `<runtime>/lib/ikernel-gpu` when present) to `LD_LIBRARY_PATH` so
///   `libreims_vgpu.so` resolves to the staged patched library before any system path;
/// - sets `TU_DEBUG=nocb` (hosted S24 Ultra Turnip default) when `custom_driver` (`ikernel-gpu-driver`) is active
///   and the caller did not already specify `TU_DEBUG`.
pub fn gpu_host_env(
    base_env: &[String],
    runtime: &str,
    custom_driver: bool,
    has_dir: &dyn Fn(&str) -> bool,
) -> Vec<String> {
    gpu_host_env_for_settings(base_env, runtime, custom_driver, &Settings::default(), has_dir)
}

/// Child environment for `ikernel-gpuhost` including 120 FPS rollback switches from `Settings`.
pub fn gpu_host_env_for_settings(
    base_env: &[String],
    runtime: &str,
    custom_driver: bool,
    settings: &Settings,
    has_dir: &dyn Fn(&str) -> bool,
) -> Vec<String> {
    let rt = runtime.trim_end_matches('/');
    let mut prefixes = Vec::new();
    if !rt.is_empty() {
        prefixes.push(format!("{rt}/lib"));
        let gpu_lib = format!("{rt}/lib/ikernel-gpu");
        if has_dir(&gpu_lib) {
            prefixes.push(gpu_lib);
        }
    }
    let has_tu_debug = base_env.iter().any(|e| e.starts_with("TU_DEBUG="));
    let add_tu_debug = custom_driver && !has_tu_debug;
    let has_native_fp16 = base_env.iter().any(|e| e.starts_with("ONEIOS_NATIVE_FP16="));
    let add_native_fp16 = custom_driver && !has_native_fp16;
    let mut out = Vec::with_capacity(base_env.len() + 5);
    let mut existing = Vec::new();
    for entry in base_env {
        if !prefixes.is_empty() {
            if let Some(val) = entry.strip_prefix("LD_LIBRARY_PATH=") {
                existing.extend(val.split(':').filter(|p| !p.is_empty()));
                continue;
            }
        }
        out.push(entry.clone());
    }
    if !prefixes.is_empty() {
        let mut combined: Vec<String> = Vec::with_capacity(prefixes.len() + existing.len());
        for dir in prefixes {
            if !combined.iter().any(|d| d == &dir) {
                combined.push(dir);
            }
        }
        for dir in existing {
            if !combined.iter().any(|d| d == dir) {
                combined.push(dir.to_owned());
            }
        }
        out.push(format!("LD_LIBRARY_PATH={}", combined.join(":")));
    }
    if add_tu_debug {
        out.push(format!("TU_DEBUG={DEFAULT_TURNIP_TU_DEBUG}"));
    }
    if add_native_fp16 {
        out.push("ONEIOS_NATIVE_FP16=1".to_owned());
    }
    if settings.refresh_source == RefreshSource::Legacy {
        set_env_var(&mut out, "IKERNEL_REFRESH_LEGACY", "1");
    }
    if !settings.gpu_deadline_submit {
        set_env_var(&mut out, "IKERNEL_GPU_DEADLINE_SUBMIT", "0");
    }
    if !settings.scanout_ubwc {
        set_env_var(&mut out, "IKERNEL_SCANOUT_UBWC", "0");
    }
    out
}

// The eventless swap queue belongs to ikernel. Enable pacing on every GPU-staged device
// (when both gpu-host and gpu-driver are active) while stripping inherited overrides when
// the GPU path is off.
fn swap_pacing_env(env: &mut Vec<String>, settings: &Settings) {
    if settings.gpu_host().is_none() || settings.gpu_driver().is_none() {
        env.retain(|e| !e.starts_with("IKERNEL_SWAP_PACING="));
    } else if settings.was_set("ikernel-swap-pacing") || !env.iter().any(|e| e.starts_with("IKERNEL_SWAP_PACING=")) {
        set_env_var(env, "IKERNEL_SWAP_PACING", if settings.swap_pacing { "1" } else { "0" });
    }
}

/// The GPU host's half of `queued-present`: the window's copy runs behind its writers on the GPU's queue instead of
/// waiting for them to finish. An inherited value stays.
fn queue_display_env(env: &mut Vec<String>, settings: &Settings) {
    if !env.iter().any(|e| e.starts_with("IKERNEL_QUEUE_DISPLAY=")) {
        let on = settings.feature_on("queued-present");
        env.push(format!("IKERNEL_QUEUE_DISPLAY={}", u8::from(on)));
    }
}

/// What ikernel took over from iDroid is on, on every phone; `ikernel-features=-NAME` is the way to switch one off.
/// xnuhost's own words of `ikernel-features`, kept out of what ikernel reads (it has no such feature).
const XNUHOST_FEATURES: &[&str] = &["guest-oom-first"];

fn features_env(env: &mut Vec<String>, settings: &Settings) {
    let ours = |w: &&str| XNUHOST_FEATURES.contains(&w.trim().trim_start_matches('-'));
    let list = settings.features.split(',').filter(|w| !w.trim().is_empty() && !ours(w)).collect::<Vec<_>>().join(",");
    if list.is_empty() {
        env.retain(|e| !e.starts_with("IKERNEL_FEATURES="));
    } else {
        set_env_var(env, "IKERNEL_FEATURES", &list);
    }
}

/// Child environment for `ikernel` including `IDROID_RESOLV_CONF` and 120 FPS rollback switches from `Settings`.
pub fn ikernel_env(
    base_env: &[String],
    settings: &Settings,
    resolv_conf: Option<&str>,
    return_reserve: u64,
) -> Vec<String> {
    let mut out = base_env.to_vec();
    // Guest memory queries must leave the configured One UI return headroom intact.
    set_env_var(&mut out, "ONEIOS_RETURN_RESERVE_BYTES", &return_reserve.to_string());
    if let Some(resolv) = resolv_conf
        .filter(|_| !base_env.iter().any(|v| v.strip_prefix("IDROID_RESOLV_CONF=").is_some_and(|p| !p.is_empty())))
    {
        set_env_var(&mut out, "IDROID_RESOLV_CONF", resolv);
    }
    if !settings.vsync {
        set_env_var(&mut out, "IKERNEL_VSYNC", "0");
    }
    if !settings.swap_release {
        set_env_var(&mut out, "IKERNEL_SWAP_RELEASE", "0");
    }
    if !settings.ram_lock {
        set_env_var(&mut out, "IKERNEL_RAM_LOCK", "0");
    }
    if settings.jailbreak {
        set_env_var(&mut out, "ONEIOS_IKERNEL_JAILBREAK", "1");
    } else if settings.was_set("ikernel-jailbreak") {
        set_env_var(&mut out, "ONEIOS_IKERNEL_JAILBREAK", "0");
    }
    if settings.jailbreak && settings.tweaks {
        set_env_var(&mut out, "ONEIOS_IKERNEL_TWEAKS", "1");
    } else if settings.was_set("ikernel-tweaks") || !settings.jailbreak {
        set_env_var(&mut out, "ONEIOS_IKERNEL_TWEAKS", "0");
    }
    if settings.carplay {
        set_env_var(&mut out, "ONEIOS_IKERNEL_CARPLAY", "1");
        set_env_var(&mut out, "ONEIOS_CARPLAY_SOCKET", &settings.carplay_socket());
        set_env_var(&mut out, "ONEIOS_AVC_SOCKET", &settings.avc_socket());
        if !settings.carplay_display_uuid.is_empty() {
            set_env_var(&mut out, "ONEIOS_CARPLAY_DISPLAY_UUID", &settings.carplay_display_uuid);
        }
    }
    out
}

fn env() -> Vec<String> {
    std::env::vars_os().filter_map(|(k, v)| Some(format!("{}={}", k.to_str()?, v.to_str()?))).collect()
}

fn baseband_enabled(config: &Config, env_requested: bool) -> bool {
    config.session_mode == crate::config::SessionMode::Takeover
        && config.native_cellular != Some(false)
        && (config.native_cellular_request() == Some(true) || env_requested)
}

fn baseband_disabled_reason(config: &Config, env_requested: bool) -> Option<&'static str> {
    if baseband_enabled(config, env_requested) {
        return None;
    }
    Some(if config.native_cellular == Some(false) {
        "explicitly disabled by native-cellular=0"
    } else if config.session_mode != crate::config::SessionMode::Takeover {
        "requires session-mode=takeover"
    } else if config.s26_ultra_cellular_profile() {
        "opt-in on Galaxy S26 Ultra; set s26-cellular=1 and re-run sync-v54"
    } else {
        "opt-in in iKernel; set native-cellular=1 and re-run sync-v54"
    })
}

fn native_pdn_allowed(profile: &str, facts: &onebridges::hw::HostFacts, enabled: bool, simulated: bool) -> bool {
    if !enabled || simulated {
        return false;
    }
    match profile {
        "galaxy-s25-ultra" | "galaxy-s26-ultra" => crate::session::native_cellular_host(profile, facts),
        // #642: the inherited rmnet link had no DNS. Bind the actual data SIM
        // via WDS instead of treating a leftover Android bearer as its uplink.
        "auto" | "redmagic-11-pro-plus" => {
            onebridges::hw::host_match(facts).is_some_and(|(host, _)| host.name == "redmagic-11-pro-plus")
        }
        "galaxy-s23-ultra" => {
            facts.model.eq_ignore_ascii_case("SM-S918B")
                && facts.device == "dm3q"
                && facts.soc_model.eq_ignore_ascii_case("SM8550")
        }
        // iKernel's opt-in covers the SM-S928 family. Hosted XNU's automatic
        // radio path in session::native_cellular_host remains SM-S928B only.
        "galaxy-s24-ultra" => {
            facts.model.get(..7).is_some_and(|prefix| prefix.eq_ignore_ascii_case("SM-S928"))
                && facts.device == "e3q"
                && facts.soc_model.eq_ignore_ascii_case("SM8650")
        }
        _ => false,
    }
}

fn pdn_profile(config: &Config) -> Option<&str> {
    if config.wifi == crate::config::Wifi::Cell {
        return None;
    }
    let profile = config
        .host
        .map(|host| host.0.name)
        .or_else(|| (config.host_device.eq_ignore_ascii_case("auto") && config.require_metal).then_some("auto"))?;
    // A baseband environment override alone must not take over the data connection of the phones
    // that have native cellular off by default.
    if matches!(profile, "auto" | "redmagic-11-pro-plus" | "galaxy-s23-ultra" | "galaxy-s24-ultra")
        && config.native_cellular != Some(true)
    {
        return None;
    }
    Some(profile)
}

fn sensor_hub_options(config: &Config) -> Option<onebridges::sensors::Options> {
    let enabled = |key| {
        config
            .boot_args
            .split_ascii_whitespace()
            .filter_map(|arg| arg.split_once('='))
            .rfind(|&(k, _)| k == key)
            .is_some_and(|(_, value)| value == "1")
    };
    (config.sensors != crate::config::Sensors::Off).then(|| onebridges::sensors::Options {
        hz: config.sensors_hz,
        light_index: config.sensors_light.map(|index| index as usize),
        coalesce_motion: true,
        mag_cal: true,
        pressure: enabled("oneios-baro"),
        proximity: enabled("oneios-prox"),
        ..onebridges::sensors::Options::default()
    })
}

fn follow_thread(child_log: std::os::fd::OwnedFd, who: &'static str, on_event: Arc<dyn Fn(Event) + Send + Sync>) {
    follow_thread_with_exit(childlog::reader(child_log), who, on_event, None);
}

fn follow_thread_with_exit(
    child_log: childlog::Log,
    who: &'static str,
    on_event: Arc<dyn Fn(Event) + Send + Sync>,
    on_exit: Option<Box<dyn FnOnce() + Send>>,
) {
    let spawned = std::thread::Builder::new().name(format!("xh-log-{who}")).spawn(move || {
        childlog::follow(child_log, who, |e| on_event(e));
        if let Some(cb) = on_exit {
            cb();
        }
    });
    if let Err(e) = spawned {
        loge!("ikernel: the {} log thread: {}", who, e);
    }
}

/// Sets `IKERNEL_SCANOUT_UBWC` when not already specified:
/// - Preserves any explicit user `IKERNEL_SCANOUT_UBWC` environment variable.
/// - On non-S24 Ultra devices (including Adreno 610v1 / Linux 4.14 Treble phones where `/dev/kgsl-3d0` exists),
///   non-Adreno hosts (`!has_kgsl`), or DRM drivers without `DRM_CAP_ADDFB2_MODIFIERS`, defaults
///   `IKERNEL_SCANOUT_UBWC=0` so gralloc allocates linear scanout buffers that KMS can scan out directly.
/// - On S24 Ultra with KGSL, `DRM_CAP_ADDFB2_MODIFIERS`, staged Turnip, and `ikernel-scanout-ubwc=1`, preserves
///   `IKERNEL_SCANOUT_UBWC=1` (unchanged).
fn apply_scanout_ubwc_env(
    gpu_env: &mut Vec<String>,
    settings: &Settings,
    s24_ultra: bool,
    custom_driver: bool,
    has_kgsl: bool,
    addfb2_modifiers: bool,
) {
    if gpu_env.iter().any(|e| e.starts_with("IKERNEL_SCANOUT_UBWC=")) {
        return;
    }
    if !s24_ultra || !has_kgsl || !addfb2_modifiers {
        gpu_env.push("IKERNEL_SCANOUT_UBWC=0".into());
    } else if custom_driver && settings.scanout_ubwc {
        gpu_env.push("IKERNEL_SCANOUT_UBWC=1".into());
    }
}

// On the standalone GSI a hard reset re-enters this oneshot service from init.
// Leave adbd up on the first attempt after an XPU reset. An explicit service
// start in the same Linux boot may retry without consuming another slot try.
fn hold_after_xpu_reset(cmdline: &str, boot_id: &str, session: &Path) -> std::io::Result<bool> {
    if !cmdline.split_ascii_whitespace().any(|s| s.eq_ignore_ascii_case("androidboot.bootreason=TZ-xpu-uio")) {
        return Ok(false);
    }
    let id = boot_id.trim();
    let mark = session.join("treble-xpu-boot");
    if !id.is_empty() && std::fs::read_to_string(&mark).as_deref().ok() == Some(id) {
        return Ok(false);
    }
    std::fs::write(mark, id)?;
    Ok(true)
}

// Keep the staged Vulkan driver and all Metal features. A610 has only one
// CCU and no fast GMEM clear. Render directly in system memory instead of
// binning and resolving the multi-attachment icon passes on this profile.
fn turnip_render_path(
    env: &mut Vec<String>,
    profile: &str,
    custom_driver: bool,
    session: &Path,
    boot_id: &str,
    uncompressed: bool,
) {
    // An empty, boot-scoped directory is an atomic one-shot request. No
    // config or Android property is changed, even if a GPU reset follows.
    let id = boot_id.trim();
    let valid =
        !session.as_os_str().is_empty() && id.len() == 36 && id.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-');
    let take = |mode: &str| valid && std::fs::remove_dir(session.join(format!("turnip-{mode}-{id}"))).is_ok();
    let sysmem = take("sysmem");
    let auto = take("auto");
    if custom_driver && profile == "xiaomi-mi-a3" && !env.iter().any(|v| v.starts_with("TU_DEBUG=")) {
        // Consume both on a conflict and prefer the proven system-memory path.
        let preset = match (sysmem, auto) {
            (false, true) => "noubwc",
            (true, _) => "sysmem,noubwc",
            _ if uncompressed => "sysmem,noubwc",
            _ => "nocb,sysmem",
        };
        env.push(format!("TU_DEBUG={preset}"));
    }
}

fn springboard_startup_guard(profile: &str, guest: GuestOs, boot_args: &str) -> bool {
    profile == "galaxy-s25-fe"
        && guest == GuestOs::Ios
        && !crate::config::boot_arg_is_zero(boot_args, "oneios-s25-fe-boot-guard")
}

fn phone_ui_env(env: &mut Vec<String>, profile: &str, settings: &Settings) {
    let mi_a3 = profile == "xiaomi-mi-a3";
    if mi_a3 || settings.was_set("ikernel-dynamic-island") {
        let island = settings.was_set("ikernel-dynamic-island") && settings.dynamic_island;
        set_env_var(env, "ONEIOS_PHONE_NOTCH", if island { "0" } else { "1" });
    }
    if mi_a3 {
        set_env_var(env, "ONEIOS_UI_NICE_FLOOR", "1");
    }
}

/// engine=ikernel: the whole session.
pub fn main(config: &Config) -> i32 {
    let s = &config.ikernel;
    if !config.host_line.is_empty() {
        logi!("{}", config.host_line);
    }
    if let Some(warning) = config.takeover_untested_warning() {
        logi!("{}", warning);
    }
    if !config.session.is_empty() && Path::new("/system/etc/init/oneios-treble.rc").is_file() {
        let cmdline = std::fs::read_to_string("/proc/cmdline").unwrap_or_default();
        let id = std::fs::read_to_string("/proc/sys/kernel/random/boot_id").unwrap_or_default();
        match hold_after_xpu_reset(&cmdline, &id, Path::new(&config.session)) {
            Ok(false) => {}
            Ok(true) => {
                loge!("ikernel: GSI held after TZ-xpu-uio reset; use phone gsi service start to retry");
                return EXIT_SETUP;
            }
            Err(e) => {
                loge!("ikernel: GSI held after TZ-xpu-uio reset: cannot record the boot: {}", e);
                return EXIT_SETUP;
            }
        }
    }
    // 1. what iOS gets, while this process has one thread
    crate::session::memory::treble_oom_adj(config);
    if let Some(h) = config.host {
        onebridges::hw::host_env_apply(h.0);
    }
    onebridges::haptics::set_native_impacts(config.haptics_native_impacts);
    let ten = match config.encoder_10bit {
        Encoder10::Main10 => oneencoder::switches::TenBit::Main10,
        Encoder10::EightBit => oneencoder::switches::TenBit::EightBit,
        Encoder10::Nv12 => oneencoder::switches::TenBit::Nv12,
    };
    oneencoder::switches::set(ten, config.encoder_warmup);
    let cpus = claim_all_cpus();
    logi!("{}", Resources::of(s, cpus.len(), config.ram_session_reserve).line());
    let throttle = Throttle::read("");
    let policy = Policy::decide(s.realtime, throttle);
    logi!("{}", policy.line(throttle));
    // 2. the subreaper and the stop signals
    if let Err(e) = supervisor::become_subreaper() {
        loge!("ikernel: child subreaper: {}", e);
        return EXIT_SETUP;
    }
    let signals = match supervisor::signal_fd() {
        Ok(fd) => fd,
        Err(e) => {
            loge!("ikernel: signalfd: {}", e);
            return EXIT_SETUP;
        }
    };
    if let Err(e) = std::fs::create_dir_all(&s.scratch) {
        loge!("ikernel: the scratch folder {}: {}", s.scratch, e);
        return EXIT_SETUP;
    }
    if !std::path::Path::new(&s.bin).is_file() {
        loge!("ikernel: no ikernel at {} (ikernel-bin=)", s.bin);
        return EXIT_SETUP;
    }
    let guest_os = options::detect_guest_os(Path::new(&s.root), s.os);
    let is_macos = guest_os == GuestOs::MacOs;
    let _package_apps = if is_macos { None } else { super::package_apps::start(config) };
    let sapd = if is_macos { None } else { super::sapd::start(config) };
    // 3. Hardware backends (hw-backend=samsung|treble|auto, hw-backend-<bridge>, hw-backend-fallback):
    // must be configured before display::init and before any onebridges driver opens (matching hosted board.rs).
    configure_hw_backends(&config.hw);
    // The 8 GB Exynos S24 row reclaims into zram for the session (docs/s24-exynos.md "Memory"); stopped at the end.
    if config.host.as_ref().is_some_and(|h| h.0.env.contains(&"ONEIOS_PROACTIVE_RECLAIM=1")) {
        super::s24_reclaim::start();
    }
    // 4. the panel
    let Ok((width, height, hz)) = display::init(config) else { return EXIT_SETUP };
    // Exynos DPU (`exynos-drm` / `exynos-drmdpu`) reads linear framebuffers at `width * 4` bytes per row regardless
    // of the `ADDFB2` pitch (docs/s24-exynos.md, #584). Enable pitch-derived framebuffer width automatically on all
    // Exynos DRM hosts (including automatic profiles like Galaxy A57 SM-A576B) as well as any row or env override,
    // leaving Qualcomm `msm_drm` / S24 Ultra untouched. Must be set before `Bridge` starts `scanout_link`.
    let row_env = config.host.as_ref().map_or(&[][..], |h| h.0.env);
    let pitch_override = std::env::var("ONEIOS_SCANOUT_FB_WIDTH_FROM_PITCH").ok();
    let exynos_drm = display::is_exynos_drm();
    let pitch_width = fb_width_from_pitch_enabled(is_macos, row_env, pitch_override.as_deref(), exynos_drm);
    super::scanout_link::set_fb_width_from_pitch(pitch_width);
    if pitch_width {
        let reason = if exynos_drm { "exynos-drm" } else { "ONEIOS_SCANOUT_FB_WIDTH_FROM_PITCH=1" };
        logi!("ikernel: scanout: {reason}: framebuffers as wide as their pitch");
    }
    start_boot_splash_monitor();
    // A profile's own PPI (the Tab S9's 274, config.rs) counts as set, as the command line's does.
    let explicit_ppi = (s.was_set("ikernel-ppi") || s.ppi != options::DEFAULT_PPI).then_some(s.ppi);
    let mut plan = guest_display_plan(width, height, hz, config.panel_rotate, guest_os, s.panel, explicit_ppi);
    let panel = plan.panel;
    if is_macos {
        logi!(
            "ikernel: guest OS macOS, desktop {}x{}@{}, scanout-turn {}",
            panel.width,
            panel.height,
            plan.ppi,
            plan.scanout_turn
        );
    } else if plan.scanout_turn != 0 {
        logi!(
            "ikernel: panel-rotate: iOS draws {}x{}, turned {} degrees clockwise onto the panel's {}x{}",
            panel.width,
            panel.height,
            plan.scanout_turn,
            width,
            height
        );
    }
    let host_root = if config.host_root.is_empty() { "/" } else { &config.host_root };
    let facts = host_read(&config.host_props, &config.host_root).unwrap_or_default();
    let s25_ultra = onebridges::thermal::is_s25_ultra(&facts);
    let model = facts.model;
    let layout = PanelLayout::new(&model, panel, display::drm_scanout_size(), s.gpu_host().is_some());
    let panel = layout.guest;
    if layout.turned() {
        logi!(
            "ikernel: X710 guest {}x{} portrait, KMS {}x{}, scanout 270, native digitizers",
            panel.width,
            panel.height,
            layout.scanout.width,
            layout.scanout.height
        );
    }
    let ultra = [
        ("SM-X710", "Galaxy Tab S9 Wi-Fi"),
        ("SM-S928", "Galaxy S24 Ultra"),
        ("SM-S938", "Galaxy S25 Ultra"),
        ("SM-S948", "Galaxy S26 Ultra"),
    ];
    let s24_or_ultra = ultra.iter().any(|(prefix, _)| model.starts_with(*prefix));
    let physical_mm = display::panel_physical_mm();
    // A PPI set on the command line or by the profile (the Tab S9's 274) stands.
    if !is_macos && explicit_ppi.is_none() {
        plan.ppi = s.effective_ppi(panel, physical_mm, s24_or_ultra);
    }
    let device = ultra
        .iter()
        .find(|(prefix, _)| model.starts_with(*prefix))
        .map(|(_, name)| format!("{name} ({model})"))
        .unwrap_or_else(|| if model.is_empty() { config.host_device.clone() } else { model.clone() });
    let return_hook = (!config.session.is_empty()).then(|| {
        let session = Path::new(&config.session).to_owned();
        ReturnHook(Arc::new(move || control_link::request_session_return(&session)))
    });
    let on_return = return_hook.as_ref().map(|hook| {
        let cb = hook.0.clone();
        Box::new(move || cb()) as Box<dyn Fn() -> std::io::Result<()> + Send>
    });
    GUEST_RESTART_REQUESTED.store(false, Ordering::SeqCst);
    // The app's "Restart OneiOS" button: record the request and ask for a graceful stop. The actual relaunch is the
    // session owner's job once `main` returns EXIT_RESTART with every guard dropped (never an in-process exec).
    let on_restart = Some(Box::new(|| {
        GUEST_RESTART_REQUESTED.store(true, Ordering::SeqCst);
        // SAFETY: sends SIGTERM to our own process; supervisor::wait then stops the children and run_children returns.
        if unsafe { libc::kill(libc::getpid(), libc::SIGTERM) } < 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(())
    }) as Box<dyn Fn() -> std::io::Result<()> + Send>);
    let mut control = match ControlLink::start_with_restart(
        Path::new(&s.root),
        Path::new(host_root),
        device,
        ControlReports {
            display: ControlDisplay {
                width: panel.width,
                height: panel.height,
                scale: config.scale,
                target_hz: panel.hz,
                vrr: display::panel_vrr_active(),
                aod: Some(false),
                ..ControlDisplay::default()
            },
            ..ControlReports::default()
        },
        on_return,
        on_restart,
    ) {
        Ok(link) => Some(link),
        Err(err) => {
            loge!("ikernel: control: cannot start: {}", err);
            None
        }
    };
    // the adapters (bridge.rs): the device readers now, each link when its line comes
    let root_parent = std::path::Path::new(&s.root).parent().map(|p| p.display().to_string()).unwrap_or_default();
    let guest_thermal_level_file = if control.is_some() {
        format!("{}/private/var/oneios/run/thermal.level", s.root.trim_end_matches('/'))
    } else {
        String::new()
    };
    let env_baseband = std::env::var("ONEIOS_IKERNEL_BASEBAND").is_ok_and(|v| v == "1");
    let baseband_enabled = !is_macos && baseband_enabled(config, env_baseband);
    if !is_macos {
        if let Some(reason) = baseband_disabled_reason(config, env_baseband) {
            logi!("ikernel: baseband: disabled ({})", reason);
        }
    }
    let baseband_sim = std::env::var("ONEIOS_BASEBAND_SIM").is_ok_and(|v| v == "1");
    // Recheck the physical phone. A forced profile or saved property dump
    // alone cannot authorize a host-managed bearer.
    let s25_pdn = !is_macos
        && cfg!(target_os = "android")
        && baseband_enabled
        && !baseband_sim
        && !std::env::var("ONEIOS_S25_PDN").is_ok_and(|v| v == "0")
        && pdn_profile(config).is_some_and(|profile| {
            host_read("", "")
                .is_ok_and(|physical| native_pdn_allowed(profile, &physical, baseband_enabled, baseband_sim))
        });
    // iOS's microphone (mic_link.rs): on by default; ONEIOS_IKERNEL_MIC=0 is the rollback (iOS then has no input).
    let mic_dir = if is_macos || std::env::var("ONEIOS_IKERNEL_MIC").is_ok_and(|v| v == "0") {
        String::new()
    } else {
        root_parent.clone()
    };
    let mic_headroom_db = std::env::var("ONEIOS_IKERNEL_MIC_HEADROOM_DB")
        .ok()
        .and_then(|v| v.parse::<f32>().ok())
        .filter(|v| v.is_finite())
        .unwrap_or(super::mic_link::DEFAULT_HEADROOM_DB);
    let touch_panel_height_mm = match super::touch::physical_panel_height_mm(&model) {
        0 => physical_mm.map(|(_, h)| h).unwrap_or(0),
        h => h,
    };
    let paths = Paths {
        bin: format!("{}/bin", config.runtime),
        scratch: s.scratch.clone(),
        root_parent,
        battery_socket: s.battery_socket(),
        torch_socket: if is_macos { String::new() } else { s.torch_socket() },
        torch_mode: TorchMode::select(&model, &std::env::var("ONEIOS_TORCH_BACKEND").unwrap_or_default()),
        s24_ultra: model.starts_with("SM-S928"),
        s25_ultra,
        takeover: config.session_mode == SessionMode::Takeover,
        on_return: return_hook,
        touch_wake: super::touch::WakePolicy::for_host(
            config.touch_wake_gesture && super::touch::wake_gesture_policy_from_env(),
            &model,
        ),
        tablet_orientation: model == "SM-X710",
        haptics: config.haptics,
        haptic_socket: if is_macos { String::new() } else { s.haptic_socket() },
        mic_dir,
        mic_headroom_db,
        camera_socket: if is_macos { String::new() } else { s.camera_socket() },
        bt_socket: s.bt_socket(),
        brightness_socket: s.brightness_socket(),
        gnss_socket: if is_macos { String::new() } else { s.gnss_socket() },
        baseband_socket: if is_macos { String::new() } else { s.baseband_socket() },
        baseband_enabled,
        baseband_sim,
        s25_pdn,
        s26_slot_preferences_root: (s25_pdn
            && config.host.as_ref().is_some_and(|host| host.0.name == "galaxy-s26-ultra"))
        .then(|| s.root.clone()),
        native_cellular_apn: config.native_cellular_apn.clone(),
        codec_socket: s.codec_socket(),
        carplay_enabled: !is_macos && (s.carplay || std::env::var("ONEIOS_IKERNEL_CARPLAY").is_ok_and(|v| v == "1")),
        carplay_socket: if is_macos { String::new() } else { s.carplay_socket() },
        avc_socket: if is_macos { String::new() } else { s.avc_socket() },
        carplay_encoder_sim: config.encoder == crate::config::Encoder::Sim,
        bt_sim: config.bluetooth == crate::config::Bluetooth::Sim,
        bt_disabled: config.bluetooth == crate::config::Bluetooth::Virtual,
        pen_enabled: !is_macos && config.pen == crate::config::Pen::Auto,
        // The X710's portrait guest on its landscape panel: the digitizers already follow the guest, so no turn.
        touch_rotate: if layout.turned() { 0 } else { config.touch_rotate },
        pen_rotate: if layout.turned() { Some(0) } else { config.pen_rotate.degrees() },
        pen_mirror: config.pen_mirror,
        panel_width: panel.width,
        panel_height: panel.height,
        touch_panel_height_mm: if is_macos { 0 } else { touch_panel_height_mm },
        touch_rim_mm: if is_macos { 0 } else { config.touch_rim_mm },
        thermal_level_file: s.thermal_level_file(),
        guest_thermal_level_file,
        thermal_cap_dwell_ms: config.thermal_cap_dwell_ms,
        sensor_hub: if is_macos { None } else { sensor_hub_options(config) },
        require_ssc_light: config.sensors == crate::config::Sensors::Ssc,
        cell_iradio: !is_macos
            && config.session_mode == SessionMode::Takeover
            && config.cell_iradio.unwrap_or_else(|| std::env::var("ONEIOS_CELL_IRADIO").is_ok_and(|v| v == "1")),
        scanout_socket: SCANOUT_SOCKET.to_owned(),
        panel_hz: panel.hz,
        gpu_level: config.gpu_level,
        gpu_anim_hold_ms: config.gpu_anim_hold_ms,
    };
    let touch_wire_mode = match (guest_os, s.input) {
        // iOS: the reader turns the touchscreen itself (`touch_rotate` above, 0 on the turned Tab S9), so not twice.
        (GuestOs::Ios, _) => super::touch::TouchWireMode::Touch { rotate_deg: 0 },
        (GuestOs::MacOs, InputModeSetting::Auto | InputModeSetting::Trackpad) => super::touch::TouchWireMode::Trackpad,
        (GuestOs::MacOs, InputModeSetting::TouchMouse) => {
            super::touch::TouchWireMode::TouchMouse { rotate_deg: plan.touch_rotate }
        }
    };
    super::touch::set_wire_mode(touch_wire_mode);
    // The OneiOS app's Touch rotation saves the angle it picks here (issue #520); not in a macOS session.
    super::touch::set_persist_path(
        (guest_os == GuestOs::Ios).then(|| crate::config::separate_config_path(&config.image, &config.data)).flatten(),
    );
    let bridge = Bridge::new_with_control(cpus.len(), paths, control.as_ref().map(ControlLink::reporter));
    bridge.start_devices();
    let mut hid = is_macos.then(|| super::hid::spawn(bridge.panel.clone())).flatten();
    let usb_mux = if is_macos { None } else { super::usb_mux::start(config) };
    let resolved_gpu = if s.gpu_engine == GpuEngine::NativeMetal {
        let has_bundle = options::nativemetal_bundle_path(Path::new(&s.root), guest_os).is_file();
        options::resolve_gpu_engine(s.gpu_engine, probe_kgsl_chip_id(), &facts.soc_model, &facts.platform, has_bundle)
    } else {
        options::ResolvedGpuEngine { engine: GpuEngine::Reims, chip_id: None, gpu_label: None, fallback_reason: None }
    };
    if let Some(reason) = &resolved_gpu.fallback_reason {
        logi!("ikernel: gpu engine: nativemetal requested but unavailable ({}); falling back to reims", reason);
    } else if resolved_gpu.engine == GpuEngine::NativeMetal {
        logi!(
            "ikernel: gpu engine: nativemetal ({}, chip_id=0x{:08x})",
            resolved_gpu.gpu_label.unwrap_or("Adreno"),
            resolved_gpu.chip_id.unwrap_or(0)
        );
    }
    let code = run_children(
        config,
        &policy,
        &signals,
        ChildrenPlan {
            guest_os,
            display: plan,
            scanout_mode: (width, height),
            gpu_engine: resolved_gpu.engine,
            sapd: sapd.is_some(),
            layout,
        },
        &bridge,
    );
    drop(usb_mux);
    if let Some(h) = hid.as_mut() {
        h.stop();
    }
    bridge.stop();
    super::touch::set_wire_mode(super::touch::TouchWireMode::default());
    super::touch::set_persist_path(None);
    if let Some(link) = control.as_mut() {
        link.stop();
    }
    display::close();
    super::s24_reclaim::stop();
    // Every guard above has dropped; `sapd` (its Session Drop unmounts) drops as this function returns. Only now do we
    // report the restart, so the session owner relaunches a fully torn-down xnuhost (the way back to One UI stays
    // intact). We never exec in place.
    let restart = GUEST_RESTART_REQUESTED.load(Ordering::SeqCst);
    if restart {
        logi!("ikernel: end: guest requested restart; returning EXIT_RESTART after full teardown");
    }
    final_exit_code(code, restart)
}

/// The session's exit code after teardown: a guest restart request maps to [`EXIT_RESTART`] (the session owner
/// relaunches), otherwise the supervisor's own code (a graceful One UI return stays [`EXIT_SETUP`]/off). Pure so the
/// restart contract is unit-tested without a full session.
fn final_exit_code(code: i32, restart_requested: bool) -> i32 {
    if restart_requested {
        EXIT_RESTART
    } else {
        code
    }
}

/// Watches the root-owned OneiOS switch status directory and updates the KMS boot frame until the guest presents its
/// first DMA-BUF. The directory is fixed by the switcher; each read is no-follow and capped at 128 bytes.
fn start_boot_splash_monitor() {
    let Some(dir) = std::env::var_os("ONEIOS_BOOT_STATUS_DIR") else { return };
    let dir = std::path::PathBuf::from(dir);
    let Ok(meta) = std::fs::symlink_metadata(&dir) else { return };
    if !dir.is_absolute() || !meta.is_dir() || meta.file_type().is_symlink() || meta.uid() != 0 {
        return;
    }
    let _ = display::boot_splash_begin(1, 12, 0, "Starting iKernel");
    let _ = std::thread::Builder::new().name("xh-ik-boot-status".into()).spawn(move || {
        let Ok(meta) = std::fs::symlink_metadata(&dir) else { return };
        if !meta.is_dir() || meta.file_type().is_symlink() || meta.uid() != 0 {
            return;
        }
        let Ok(path) = CString::new(dir.as_os_str().as_encoded_bytes()) else { return };
        // SAFETY: path is a NUL-terminated absolute directory path; the fd is owned by this thread.
        let fd = unsafe { libc::inotify_init1(libc::IN_CLOEXEC | libc::IN_NONBLOCK) };
        if fd < 0 {
            return;
        }
        // SAFETY: fd and path remain valid for the duration of this watcher.
        let watch = unsafe {
            libc::inotify_add_watch(fd, path.as_ptr(), libc::IN_MOVED_TO | libc::IN_CLOSE_WRITE | libc::IN_ATTRIB)
        };
        if watch < 0 {
            // SAFETY: closes the inotify fd owned above.
            unsafe { libc::close(fd) };
            return;
        }
        if let Some((step, steps, fraction, status)) = read_boot_progress(&dir) {
            let _ = display::boot_splash_update(step, steps, fraction, &status);
        }
        let mut buf = [0u8; 1024];
        while display::boot_splash_active() {
            let mut pfd = libc::pollfd { fd, events: libc::POLLIN, revents: 0 };
            // Bounded 1 s wait also notices guest takeover if the final progress rename races its first frame.
            // SAFETY: pfd is a valid one-element poll array.
            let ready = unsafe { libc::poll(&mut pfd, 1, 1000) };
            if ready == 0 {
                continue;
            }
            if ready < 0 {
                if std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {
                    continue;
                }
                break;
            }
            // SAFETY: buf is writable and fd is nonblocking; EAGAIN is harmless.
            let n = unsafe { libc::read(fd, buf.as_mut_ptr().cast(), buf.len()) };
            if n <= 0 {
                continue;
            }
            if let Some((step, steps, fraction, status)) = read_boot_progress(&dir) {
                let _ = display::boot_splash_update(step, steps, fraction, &status);
            }
        }
        // SAFETY: closes the inotify fd owned above.
        unsafe { libc::close(fd) };
    });
}

fn read_boot_progress(dir: &Path) -> Option<(u32, u32, u32, String)> {
    use std::io::Read;
    use std::os::unix::fs::OpenOptionsExt;
    let path = dir.join("progress");
    let meta = std::fs::symlink_metadata(&path).ok()?;
    if !meta.is_file() || meta.file_type().is_symlink() || meta.uid() != 0 || meta.len() > 128 {
        return None;
    }
    let file =
        std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC).open(path).ok()?;
    let mut text = String::new();
    file.take(129).read_to_string(&mut text).ok()?;
    let mut fields = text.split_whitespace();
    let step = fields.next()?.parse::<u32>().ok()?;
    let steps = fields.next()?.parse::<u32>().ok()?;
    let fraction = fields.next()?.parse::<f32>().ok()?;
    if fields.next().is_some() || steps == 0 || steps > 99 || step == 0 || step > steps || !fraction.is_finite() {
        return None;
    }
    let overall = ((step.saturating_sub(1) as f32 + fraction.clamp(0.0, 1.0)) / steps as f32) * 1000.0;
    let status_path = dir.join("status");
    let status_meta = std::fs::symlink_metadata(&status_path).ok()?;
    if !status_meta.is_file()
        || status_meta.file_type().is_symlink()
        || status_meta.uid() != 0
        || status_meta.len() > 128
    {
        return None;
    }
    let status_file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
        .open(status_path)
        .ok()?;
    let mut status = String::new();
    status_file.take(129).read_to_string(&mut status).ok()?;
    let status: String = status.chars().filter(|c| c.is_ascii_graphic() || *c == ' ').take(36).collect();
    Some((step, steps, overall as u32, status))
}

fn configure_hw_backends(hw: &onebridges::hw::HwSettings) {
    onebridges::hw::hw_configure(hw);
    use onebridges::hw::{Backend, Bridge};
    let (disp, disp_why) = hw.choose(Bridge::Display, Backend::Unset);
    let (hap, hap_why) = hw.choose(Bridge::Haptics, Backend::Unset);
    let (therm, therm_why) = hw.choose(Bridge::Thermal, Backend::Unset);
    let (bat, bat_why) = hw.choose(Bridge::Battery, Backend::Unset);
    let (bl, bl_why) = hw.choose(Bridge::Backlight, Backend::Unset);
    logi!(
        "ikernel: hw backends: display={} ({}), backlight={} ({}), battery={} ({}), thermal={} ({}), haptics={} ({}), fallback={}",
        disp.name(),
        disp_why,
        bl.name(),
        bl_why,
        bat.name(),
        bat_why,
        therm.name(),
        therm_why,
        hap.name(),
        hap_why,
        if hw.fallback_allowed() { 1 } else { 0 }
    );
}

fn gpu_ready(pid: libc::pid_t, log: &mut childlog::Log, require_metal: bool) -> bool {
    // An older GPU host can listen without initializing a hardware device.
    let marker = if require_metal { "hardware Metal ready" } else { "listening" };
    let ready = format!("gpu-host: {marker} on {}", options::GPU_SOCKET);
    let result = childlog::wait_for(log, GPU_HOST_START_MS, &ready);
    if let Err(e) = &result {
        if e.kind() == std::io::ErrorKind::TimedOut {
            loge!("ikernel: gpu-host (pid {}) readiness timed out after {} ms", pid, GPU_HOST_START_MS);
        } else {
            loge!("ikernel: gpu-host (pid {}) startup: {}", pid, e);
        }
    }
    gpu_running(pid, result.is_err()) && result.is_ok()
}

/// Pipe EOF can precede a waitable exit by a scheduler tick. Give an exiting child a bounded
/// chance to publish its status without hanging on a live process that just closed stderr.
fn gpu_running(pid: libc::pid_t, failed: bool) -> bool {
    if failed {
        // SAFETY: pid is our unreaped child. A kernel without pidfds still gets the nonblocking wait.
        let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, pid, 0u32) } as i32;
        if fd >= 0 {
            let mut p = libc::pollfd { fd, events: libc::POLLIN, revents: 0 };
            // SAFETY: one pollfd and a fresh pidfd owned here.
            unsafe {
                libc::poll(&mut p, 1, 100);
                libc::close(fd);
            }
        }
    }
    let mut status = 0;
    // SAFETY: only this child's status, before the supervisor takes over reaping.
    match unsafe { libc::waitpid(pid, &mut status, libc::WNOHANG) } {
        0 => return true,
        -1 => loge!("ikernel: gpu-host (pid {}) wait: {}", pid, std::io::Error::last_os_error()),
        _ => loge!("ikernel: gpu-host (pid {}) ended during startup ({})", pid, supervisor::status_text(status)),
    }
    false
}

// The digitizer's absolute axes and the iPad's natural orientation are portrait.
// Keep the physical KMS mode independent from the dimensions advertised to UIKit.
#[derive(Clone, Copy)]
struct PanelLayout {
    scanout: Panel,
    guest: Panel,
    x710: bool,
}
impl PanelLayout {
    fn new(model: &str, configured: Panel, physical: Option<(u32, u32)>, gpu: bool) -> Self {
        let x710 = model == "SM-X710";
        if gpu && x710 && physical == Some((2560, 1600)) && configured.width > configured.height {
            let scanout = Panel { width: 2560, height: 1600, ..configured };
            let guest = Panel { width: configured.height, height: configured.width, ..configured };
            Self { scanout, guest, x710 }
        } else {
            Self { scanout: configured, guest: configured, x710 }
        }
    }
    fn turned(self) -> bool {
        self.guest != self.scanout
    }
}

/// Wires `Panel`'s Night Shift / True Tone colour-matrix callback onto the DRM/KMS CRTC `"CTM"` path.
fn wire_panel_color(panel: &super::panel::Panel) {
    wire_panel_color_with(panel, display::set_color_matrix);
}

fn wire_panel_color_with(panel: &super::panel::Panel, apply: impl Fn(Option<[f32; 9]>) + Send + Sync + 'static) {
    panel.set_on_color(Some(Box::new(apply)));
}

struct ChildrenPlan {
    guest_os: GuestOs,
    display: GuestDisplayPlan,
    scanout_mode: (u32, u32),
    gpu_engine: GpuEngine,
    sapd: bool,
    /// The Tab S9's portrait guest on its landscape panel (PanelLayout::turned), or the panel as it is.
    layout: PanelLayout,
}

fn balanced_iphone_layout(profile: &str, resolution: crate::config::DisplayResolution) -> bool {
    use crate::config::DisplayResolution;
    match resolution {
        DisplayResolution::Auto => profile == "galaxy-s25-ultra",
        DisplayResolution::Balanced => true,
        DisplayResolution::Native => false,
    }
}

fn run_children(
    config: &Config,
    policy: &Policy,
    signals: &std::os::fd::OwnedFd,
    children: ChildrenPlan,
    bridge: &Arc<Bridge>,
) -> i32 {
    let ChildrenPlan { guest_os, display: plan, scanout_mode, gpu_engine, sapd, layout } = children;
    let turn = plan.scanout_turn;
    let b = Arc::clone(bridge);
    let on_event: Arc<dyn Fn(Event) + Send + Sync> = Arc::new(move |e| b.on_event(e));
    let s = &config.ikernel;
    let env = env();
    bridge.panel.set_scanout_owner(super::scanout_link::drm_kms_owner());
    bridge.panel.set_turned(layout.turned());
    let profile = config.host.as_ref().map_or("", |h| h.0.name);
    // Only Pixel 6 Pro's dumb buffer expects [0, R, G, B] (raw << 8); Exynos/Adreno/other DRM_FORMAT_XRGB8888
    // panels take standard [B, G, R, 0xff] (applying raw << 8 on Exynos turns white into yellow).
    bridge.panel.set_shifted_panel(profile == "pixel-6-pro");
    wire_panel_color(&bridge.panel);
    // 4. the GPU host first (Reims mode): ikernel connects to it at its first Vulkan call.
    // Under opt-in NativeMetal (`ikernel-gpu-engine=nativemetal`), ikernel drives KGSL directly
    // without spawning `ikernel-gpuhost`.
    bridge.panel.set_scanout_active(false);
    if config.require_metal
        && gpu_engine == GpuEngine::Reims
        && (s.gpu_host().is_none() || !super::scanout_link::drm_listening())
    {
        loge!("ikernel: automatic profile requires hardware Metal and a live DRM scanout link");
        return EXIT_SETUP;
    }
    let mut gpu_pid: Option<libc::pid_t> = None;
    // Full Vulkan hardware (Adreno KGSL and Samsung Xclipse/amdgpu) runs both apps and backboardd on the GPU
    // with the full floor. Only Mali/other non-Adreno non-amdgpu GPUs (e.g. Pixel 6 Pro's Mali-G78) fall back
    // to M2V_SMALL_FLOOR=1 and `--gpu-not backboardd`.
    let gpu_probe = onebridges::hw::treble::probe_gpu("", &Default::default());
    let gpu_full_floor = gpu_runs_window_server(&gpu_probe.accel, profile);
    let standalone = !config.session.is_empty() && Path::new("/system/etc/init/oneios-treble.rc").is_file();
    if gpu_engine == GpuEngine::Reims {
        if let Some(path) = s.gpu_host() {
            let gpu_driver = s.gpu_driver();
            let output_mode = (guest_os == GuestOs::MacOs).then_some(scanout_mode);
            // The X710 turns its portrait guest onto the landscape KMS mode itself (ONEIOS_X710_PORTRAIT): the GPU
            // host draws at the panel's size there, and upstream's panel-rotate turn stays 0 on it.
            let mut argv = gpu_host_argv(
                path,
                layout.scanout,
                turn,
                gpu_driver,
                s.feature_on("frame-hint"),
                output_mode,
                s.gpu_adapt,
            );
            if s.gpu_trace_draws {
                argv.insert(1, "--trace-draws".into());
            }
            let mut gpu_base = env.clone();
            if profile == "xiaomi-mi-a3" && standalone {
                let id = std::fs::read_to_string("/proc/sys/kernel/random/boot_id").unwrap_or_default();
                turnip_render_path(
                    &mut gpu_base,
                    profile,
                    gpu_driver.is_some(),
                    Path::new(&config.session),
                    &id,
                    s.turnip_uncompressed,
                );
            }
            let mut gpu_env = gpu_host_env_for_settings(&gpu_base, &config.runtime, gpu_driver.is_some(), s, &|d| {
                std::path::Path::new(d).is_dir()
            });
            // Reclaim idle graphics resources on pressure as soon as the session
            // enters the same return reserve that iKernel reports to applications.
            set_env_var(&mut gpu_env, "ONEIOS_RETURN_RESERVE_BYTES", &config.ram_session_reserve.to_string());
            if config.require_metal {
                set_env_var(&mut gpu_env, "ONEIOS_REQUIRE_METAL", "1");
            }
            if !config.data.is_empty() {
                gpu_cache_env(&mut gpu_env, &config.data, |home| std::path::Path::new(home).is_dir());
            }
            set_env_var(&mut gpu_env, "ONEIOS_X710_PORTRAIT", if layout.turned() { "1" } else { "0" });
            // Reims can reuse compiled shaders across takeovers from the private data mount.
            if layout.turned() && Path::new(&config.data).is_absolute() {
                let cache = Path::new(&config.data).join("reims-cache");
                set_env_var(&mut gpu_env, "ONEIOS_GPU_CACHE_DIR", &cache.to_string_lossy());
            }
            queue_display_env(&mut gpu_env, s);
            let has_kgsl = Path::new("/dev/kgsl-3d0").exists();
            // A larger virtual aperture only. Keep the legacy layout for other drivers and
            // hardware. The GPU host separately admits extra grants against actual headroom.
            let wide = s.gpu_wide_region && bridge.is_s24_ultra() && gpu_driver.is_some() && has_kgsl;
            set_env_var(&mut gpu_env, "ONEIOS_GPU_WIDE_REGION", if wide { "1" } else { "0" });
            let addfb2_modifiers = display::drm_addfb2_modifiers_supported();
            apply_scanout_ubwc_env(
                &mut gpu_env,
                s,
                bridge.is_s24_ultra(),
                gpu_driver.is_some(),
                has_kgsl,
                addfb2_modifiers,
            );
            if let Some(tu) = gpu_env.iter().find(|v| v.starts_with("TU_DEBUG=")) {
                logi!("ikernel: gpu host: {}", tu);
            }
            // Mali GPUs (e.g. Pixel 6 Pro's G78) sit under the full floor by shaderOutputLayer and 512-thread
            // workgroups alone; the small floor takes them, and the GPU then draws for the apps only.
            // Adreno and Xclipse/amdgpu (e.g. Galaxy S24 Exynos) keep the full floor and GPU backboardd.
            if !gpu_full_floor {
                set_env_var(&mut gpu_env, "M2V_SMALL_FLOOR", "1");
            }
            logi!("ikernel: gpu host: {}", argv.join(" "));
            // Spawn ikernel-gpuhost strictly CFS-only (rtprio=0, unbounded RLIMIT_RTTIME) so heavy shader compilation
            // (e.g. Camera Cinematic/Portrait pipelines) can never enter SCHED_FIFO or be killed by SIGXCPU (signal 24).
            let gpu_policy = policy.cfs_only();
            let warmup_request = gpu_warmup::prepare(&mut gpu_env);
            match supervisor::spawn(&argv, &gpu_env, &gpu_policy) {
                Ok(gpu) => {
                    gpu_pid = Some(gpu.pid);
                    let mut log = childlog::reader(gpu.log);
                    if !gpu_ready(gpu.pid, &mut log, config.require_metal) {
                        supervisor::kill_all();
                        return EXIT_SETUP;
                    }
                    on_event(Event::GpuHost);
                    bridge.panel.set_scanout_active(super::scanout_link::drm_listening());
                    let panel_on_exit = bridge.panel.clone();
                    follow_thread_with_exit(
                        log,
                        "gpu-host",
                        on_event.clone(),
                        Some(Box::new(move || panel_on_exit.set_scanout_active(false))),
                    );
                    if let Some(request) = warmup_request {
                        request.wait();
                    }
                }
                Err(e) => {
                    loge!("ikernel: cannot start gpu-host {}: {}", path, e);
                    supervisor::kill_all();
                    return EXIT_SETUP;
                }
            }
        }
    }
    let balanced_display = balanced_iphone_layout(profile, config.display_resolution);
    let mut argv = options::argv_for_guest_display_with_engine_and_balanced(
        s,
        layout.guest,
        plan.ppi,
        guest_os,
        plan.touch_rotate,
        profile,
        config.scale,
        gpu_engine,
        gpu_full_floor,
        balanced_display,
    );
    if let Some(path) = s.gpu_host().filter(|_| s.native_adreno && layout.x710) {
        let socket = format!("@oneios-native-adreno-{}", std::process::id());
        let host_argv = [path.to_owned(), "--native-adreno-socket".into(), socket.clone()];
        match supervisor::spawn(&host_argv, &env, &policy.cfs_only()) {
            Ok(child) => {
                let mut log = childlog::reader(child.log);
                let banner = format!("gpu-host: native-adreno listening on {socket}");
                if childlog::wait_for(&mut log, 3000, &banner).is_ok() {
                    // The last argv item names the guest entry point.
                    let end = argv.len() - 1;
                    let mut na: Vec<String> = vec![
                        "--native-adreno-app".into(),
                        s.native_adreno_apps.clone(),
                        "--native-adreno-socket".into(),
                        socket,
                    ];
                    if s.native_adreno_compositor {
                        na.push("--native-adreno-compositor".into());
                    }
                    argv.splice(end..end, na);
                    logi!(
                        "ikernel: NativeAdreno is available to {}{}",
                        s.native_adreno_apps,
                        if s.native_adreno_compositor { " and backboardd (compositor)" } else { "" }
                    );
                } else {
                    loge!("ikernel: the optional NativeAdreno listener did not become ready");
                }
                follow_thread_with_exit(log, "native-adreno", on_event.clone(), None);
            }
            Err(e) => loge!("ikernel: cannot start the optional NativeAdreno listener: {}", e),
        };
    }
    logi!("ikernel: {}", argv.join(" "));
    let mut ik_env = ikernel_env(&env, s, bridge.resolv_conf().as_deref(), config.ram_session_reserve);
    if gpu_engine == GpuEngine::Reims {
        swap_pacing_env(&mut ik_env, s);
    } else {
        ik_env.retain(|e| !e.starts_with("IKERNEL_SWAP_PACING="));
    }
    features_env(&mut ik_env, s);
    phone_ui_env(&mut ik_env, profile, s);
    let boot_guard = springboard_startup_guard(profile, guest_os, &config.boot_args);
    set_env_var(&mut ik_env, "ONEIOS_S25_FE_BOOT_GUARD", if boot_guard { "1" } else { "0" });
    set_env_var(&mut ik_env, "ONEIOS_S25_PDN", if bridge.s25_pdn() { "1" } else { "0" });
    set_env_var(&mut ik_env, "ONEIOS_NATIVE_SAPD", if sapd { "1" } else { "0" });
    // AppleAuthStore compat switches reach the ikernel child (proc.rs shim injection, iokit/fairplay.rs) as env:
    // oneios-appleid-compat, oneios-fairplay, and oneios-store-download all default on (off with =0).
    let appleid_compat = !crate::config::boot_arg_is_zero(&config.boot_args, "oneios-appleid-compat");
    let fairplay_on = !crate::config::boot_arg_is_zero(&config.boot_args, "oneios-fairplay");
    let store_download = !crate::config::boot_arg_is_zero(&config.boot_args, "oneios-store-download");
    set_env_var(&mut ik_env, "ONEIOS_IKERNEL_APPLEID_COMPAT", if appleid_compat { "1" } else { "0" });
    set_env_var(&mut ik_env, "ONEIOS_IKERNEL_FAIRPLAY", if fairplay_on { "1" } else { "0" });
    set_env_var(&mut ik_env, "ONEIOS_IKERNEL_STORE_DOWNLOAD", if store_download { "1" } else { "0" });
    // The Data store identity hosted board.rs puts on IODeviceTree:/arm-io/data-store (oneios,volume-uuid
    // and oneios,sha256): native ikernel has no such node in its registry.bin, so pass it by environment for
    // the native FairPlay identity root and AppleKeyStore deviceKey / bag UUID / ref keys.
    if let Ok(Some(set)) = crate::imageset::ImageSet::load(&config.image) {
        let seed = set.role("data-seed").map(|f| crate::imageset::hex(&f.sha256)).unwrap_or_default();
        if !set.data_uuid.is_empty() && !seed.is_empty() {
            set_env_var(&mut ik_env, "ONEIOS_DATASTORE_UUID", &set.data_uuid);
            set_env_var(&mut ik_env, "ONEIOS_DATASTORE_SHA256", &seed);
        }
    }
    set_env_var(&mut ik_env, "IDROID_ENVIRONMENT_SENSORS", &bridge.environmental_mask().to_string());
    if bridge.pen_stylus_active() {
        set_env_var(&mut ik_env, "IDROID_PEN", "1");
    }
    // iOS's tree goes ahead of the GPU host and xnuhost in the OOM killer's order (#551; supervisor.rs).
    let oom_floor = s.feature_on("guest-oom-first").then_some(supervisor::GUEST_OOM_SCORE_ADJ);
    logi!(
        "ikernel: OOM order: iOS's processes oom_score_adj {}, the GPU host and xnuhost as inherited (guest-oom-first {})",
        oom_floor.map_or_else(|| "as inherited".to_owned(), |f| format!("at least {f}")),
        if oom_floor.is_some() { "on" } else { "off" }
    );
    let ik = match supervisor::spawn_ranked(&argv, &ik_env, policy, oom_floor) {
        Ok(c) => c,
        Err(e) => {
            loge!("ikernel: cannot start {}: {}", s.bin, e);
            let n = supervisor::kill_all();
            logi!("ikernel: end: {} process(es) killed", n);
            return EXIT_SETUP;
        }
    };
    logi!("ikernel: started, pid {}", ik.pid);
    follow_thread(ik.log, "ikernel", on_event);
    // 5. the return guard
    if let Some(prio) = policy.guard {
        match realtime::set_this_thread_fifo(prio) {
            Ok(()) => logi!("ikernel: return guard at SCHED_FIFO {}", prio),
            Err(e) => loge!("ikernel: return guard stays CFS (errno {})", e),
        }
    }
    let end = supervisor::wait(signals, ik.pid, gpu_pid, config.return_graceful_ms, &|| bridge.stop());
    // 6. the end
    let end = match end {
        Ok(end) => end,
        Err(e) => {
            loge!("ikernel: the wait failed: {}", e);
            End::Stopped
        }
    };
    match end {
        End::Exited(status) => {
            logi!("ikernel: launchd ended ({})", supervisor::status_text(status));
            super::killer::log_if_killed("launchd", ik.pid, status);
        }
        End::GpuHostExited { pid, status } => {
            // The panel's software frames cannot restore the guest's Metal connections.
            loge!("ikernel: gpu-host (pid {pid}) ended ({}): returning to One UI", supervisor::status_text(status));
            super::killer::log_if_killed("gpu-host", pid, status);
            bridge.stop();
        }
        End::Stopped => {}
    }
    let n = supervisor::kill_all();
    match super::vpn_routes::cleanup() {
        Ok(0) => (),
        Ok(count) => logi!("ikernel: removed {} private VPN routing rules", count),
        Err(e) => loge!("ikernel: private VPN routing cleanup failed: {}", e),
    }
    let code = supervisor::exit_code(end);
    logi!("ikernel: end: {} process(es) killed, exit {}", n, code);
    code
}

/// Returns `true` when linear 4-byte SDR scanout framebuffers should register `ADDFB2` with `width = stride / 4`
/// while keeping the KMS plane's `SRC_W` at the panel's visible width.
///
/// Samsung's Exynos DPU (`exynos-drm` / `exynos-drmdpu`) ignores padded `ADDFB2` pitch on linear buffers and reads
/// `width * 4` bytes per row, shearing e.g. `1080x2340` stride `4352` (`1088 * 4`) into ~17 diagonal bands (#584).
/// Enabled automatically whenever `display::is_exynos_drm()` is true or the host row / environment sets
/// `ONEIOS_SCANOUT_FB_WIDTH_FROM_PITCH=1`; explicit `ONEIOS_SCANOUT_FB_WIDTH_FROM_PITCH=0` disables it as a rollback.
fn fb_width_from_pitch_enabled(
    _is_macos: bool,
    row_env: &[&str],
    env_override: Option<&str>,
    exynos_drm: bool,
) -> bool {
    match env_override {
        Some("0") => false,
        Some("1") => true,
        _ => exynos_drm || row_env.contains(&"ONEIOS_SCANOUT_FB_WIDTH_FROM_PITCH=1"),
    }
}

/// Returns `true` when the host GPU supports the full Metal2Vulkan floor and GPU-composited `backboardd`
/// (`KgslAdreno`, Samsung Xclipse `DrmAmdgpu` / `sgpu`, `DrmMsm`, or a known Xclipse host profile).
/// Mali GPUs such as Pixel 6 Pro's G78 return `false`, keeping `M2V_SMALL_FLOOR=1` and `--gpu-not backboardd`.
fn gpu_runs_window_server(accel: &onebridges::hw::treble::GpuAccel, profile: &str) -> bool {
    use onebridges::hw::treble::GpuAccel;
    match accel {
        GpuAccel::KgslAdreno | GpuAccel::DrmAmdgpu { .. } | GpuAccel::DrmMsm { .. } => true,
        _ => {
            matches!(profile, "galaxy-s24-exynos" | "galaxy-s25-fe" | "galaxy-s26-exynos" | "galaxy-a56" | "galaxy-a55")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn x710_turns_only_the_guest_frame() {
        let p = Panel { width: 2560, height: 1600, hz: 60 };
        let physical = Some((2560, 1600));
        let l = PanelLayout::new("SM-X710", p, physical, true);
        assert!(l.turned());
        assert_eq!(l.scanout, p);
        assert_eq!(l.guest, Panel { width: 1600, height: 2560, hz: 60 });
        let scaled = Panel { width: 2048, height: 1280, ..p };
        let l = PanelLayout::new("SM-X710", scaled, physical, true);
        assert!(l.turned());
        assert_eq!(l.scanout, p);
        assert_eq!(l.guest, Panel { width: 1280, height: 2048, hz: 60 });
        assert!(!PanelLayout::new("SM-S928B", p, physical, true).turned());
        assert!(!PanelLayout::new("SM-X710", p, physical, false).turned());
        assert!(!PanelLayout::new("SM-X710", p, None, true).turned());
    }

    #[test]
    fn restart_request_maps_to_exit_restart_after_teardown() {
        // No restart: the supervisor's own code is returned unchanged (e.g. a graceful One UI return/off).
        assert_eq!(final_exit_code(EXIT_SETUP, false), EXIT_SETUP);
        assert_eq!(final_exit_code(0, false), 0);
        // Restart requested: EXIT_RESTART wins so the session owner relaunches xnuhost.
        assert_eq!(final_exit_code(0, true), EXIT_RESTART);
        assert_eq!(final_exit_code(EXIT_SETUP, true), EXIT_RESTART);
        assert_ne!(EXIT_RESTART, 0);
    }

    #[test]
    fn xpu_recovery_holds_once_per_crashed_boot() {
        let dir = std::env::temp_dir().join(format!("oneios-xpu-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let reason = "console=tty0 androidboot.bootreason=TZ-xpu-uio quiet";
        assert!(!hold_after_xpu_reset("androidboot.bootreason=cold", "a", &dir).unwrap());
        assert!(hold_after_xpu_reset(reason, "a\n", &dir).unwrap());
        assert!(!hold_after_xpu_reset(reason, "a", &dir).unwrap());
        assert!(hold_after_xpu_reset(reason, "b", &dir).unwrap());
        std::fs::remove_file(dir.join("treble-xpu-boot")).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn s25_ultra_uses_its_logical_canvas_without_overriding_native_panels() {
        use crate::config::DisplayResolution::*;
        for profile in ["galaxy-s24-ultra", "galaxy-s25-ultra", "galaxy-s25", "xiaomi-mi-a3", ""] {
            assert_eq!(balanced_iphone_layout(profile, Auto), profile == "galaxy-s25-ultra");
            assert!(!balanced_iphone_layout(profile, Native));
            assert!(balanced_iphone_layout(profile, Balanced));
        }
    }

    #[test]
    fn mi_a3_passes_native_phone_scale_separately_from_panel_ppi() {
        let panel = Panel { width: 720, height: 1560, hz: 60 };
        let mut s = options::Settings::default();
        s.ppi = 283;
        let args = options::argv_for_display(&s, panel, "xiaomi-mi-a3", 2);
        assert!(args.windows(2).any(|p| p == ["--panel", "720x1560@283"]));
        assert!(args.windows(2).any(|p| p == ["--phone-display", "720x1560@2"]));
        assert_eq!(args.last(), Some(&s.program));
        for (profile, scale) in [("galaxy-s24-ultra", 2), ("xiaomi-mi-a3", 3)] {
            assert_eq!(options::argv_for_display(&s, panel, profile, scale), options::argv(&s, panel, true));
        }
    }

    #[test]
    fn sysmem_only_for_mi_a3_staged_turnip_without_override() {
        let mut env = Vec::new();
        let dir = std::env::temp_dir().join(format!("oneios-turnip-{}", std::process::id()));
        let id = "10000000-0000-0000-0000-123456789abc";
        turnip_render_path(&mut env, "galaxy-s24-ultra", true, &dir, id, true);
        turnip_render_path(&mut env, "xiaomi-mi-a3", false, &dir, id, true);
        assert!(env.is_empty());
        std::fs::create_dir_all(dir.join(format!("turnip-sysmem-{id}"))).unwrap();
        turnip_render_path(&mut env, "xiaomi-mi-a3", true, &dir, &format!("{id}\n"), false);
        assert_eq!(env, ["TU_DEBUG=sysmem,noubwc"]);
        env.clear();
        turnip_render_path(&mut env, "xiaomi-mi-a3", true, &dir, id, false);
        assert_eq!(env, ["TU_DEBUG=nocb,sysmem"]);
        let marker = dir.join(format!("turnip-auto-{id}"));
        std::fs::create_dir(&marker).unwrap();
        env.clear();
        turnip_render_path(&mut env, "xiaomi-mi-a3", true, &dir, id, true);
        assert_eq!(env, ["TU_DEBUG=noubwc"]);
        assert!(!marker.exists());
        env.clear();
        turnip_render_path(&mut env, "xiaomi-mi-a3", true, &dir, id, true);
        assert_eq!(env, ["TU_DEBUG=sysmem,noubwc"]);
        std::fs::create_dir(&marker).unwrap();
        std::fs::create_dir(dir.join(format!("turnip-sysmem-{id}"))).unwrap();
        env.clear();
        turnip_render_path(&mut env, "xiaomi-mi-a3", true, &dir, id, false);
        assert_eq!(env, ["TU_DEBUG=sysmem,noubwc"]);
        std::fs::remove_dir(&dir).unwrap();
        let mut explicit = vec!["TU_DEBUG=nocb".to_owned()];
        turnip_render_path(&mut explicit, "xiaomi-mi-a3", true, &dir, id, true);
        assert_eq!(explicit, ["TU_DEBUG=nocb"]);
        let mut s = Settings::default();
        env.clear();
        phone_ui_env(&mut env, "galaxy-s24-ultra", &s);
        assert!(env.is_empty());
        turnip_render_path(&mut env, "xiaomi-mi-a3", true, &dir, id, s.turnip_uncompressed);
        phone_ui_env(&mut env, "xiaomi-mi-a3", &s);
        assert_eq!(env, ["TU_DEBUG=sysmem,noubwc", "ONEIOS_PHONE_NOTCH=1", "ONEIOS_UI_NICE_FLOOR=1"]);
        s.set("ikernel-dynamic-island", "1").unwrap();
        s.set("ikernel-turnip-uncompressed", "0").unwrap();
        phone_ui_env(&mut env, "xiaomi-mi-a3", &s);
        assert!(env.contains(&"ONEIOS_PHONE_NOTCH=0".to_owned()));
        assert!(!s.turnip_uncompressed);
    }

    #[test]
    fn automatic_pdn_requires_opted_in_physical_nx809j() {
        let mut config = Config::default();
        config.host_device = "auto".into();
        config.require_metal = true;
        assert_eq!(pdn_profile(&config), None);
        config.native_cellular = Some(true);
        let profile = pdn_profile(&config).unwrap();
        let mut facts = onebridges::hw::HostFacts {
            model: "NX809J".into(),
            device: "NX809J".into(),
            platform: "canoe".into(),
            soc_model: "SM8850".into(),
            soc_manufacturer: "QTI".into(),
            ..Default::default()
        };
        assert!(native_pdn_allowed(profile, &facts, true, false));
        let named = onebridges::hw::host_match(&facts).unwrap().0.name;
        assert_eq!(named, "redmagic-11-pro-plus");
        assert!(native_pdn_allowed(named, &facts, true, false));
        assert!(!native_pdn_allowed(named, &facts, false, false));
        assert!(!native_pdn_allowed(named, &facts, true, true));
        assert!(!native_pdn_allowed(profile, &facts, false, false));
        assert!(!native_pdn_allowed(profile, &facts, true, true));
        assert!(!native_pdn_allowed("galaxy-s26-ultra", &facts, true, false));
        facts.device = "m3q".into();
        assert!(!native_pdn_allowed(named, &facts, true, false));
        assert!(!native_pdn_allowed(profile, &facts, true, false));
        facts.device = "NX809J".into();
        facts.soc_model = "SM8750".into();
        assert!(!native_pdn_allowed(profile, &facts, true, false));
        config.host_device = "none".into();
        assert_eq!(pdn_profile(&config), None);
        config.host = onebridges::hw::host_find(named).map(crate::config::Host);
        config.session_mode = crate::config::SessionMode::Takeover;
        assert_eq!(pdn_profile(&config), Some(named));
        config.native_cellular = None;
        assert!(baseband_enabled(&config, true));
        assert_eq!(pdn_profile(&config), None);
        config.native_cellular = Some(false);
        assert_eq!(pdn_profile(&config), None);
    }

    #[test]
    fn host_pdn_requires_matched_opted_in_s23_ultra() {
        let mut config = Config::default();
        config.host = onebridges::hw::host_find("galaxy-s23-ultra").map(crate::config::Host);
        config.session_mode = crate::config::SessionMode::Takeover;
        assert_eq!(pdn_profile(&config), None);
        config.native_cellular = Some(false);
        assert_eq!(pdn_profile(&config), None);
        config.native_cellular = Some(true);
        let profile = pdn_profile(&config).unwrap();
        assert_eq!(profile, "galaxy-s23-ultra");
        let good = onebridges::hw::HostFacts {
            model: "SM-S918B".into(),
            device: "dm3q".into(),
            soc_model: "SM8550".into(),
            ..Default::default()
        };
        assert!(native_pdn_allowed(profile, &good, true, false));
        assert!(!native_pdn_allowed(profile, &good, false, false));
        assert!(!native_pdn_allowed(profile, &good, true, true));
        assert!(!native_pdn_allowed("galaxy-s25-ultra", &good, true, false));
        for (model, device, soc) in
            [("SM-S928B", "dm3q", "SM8550"), ("SM-S918B", "e3q", "SM8550"), ("SM-S918B", "dm3q", "SM8650")]
        {
            let facts = onebridges::hw::HostFacts {
                model: model.into(),
                device: device.into(),
                soc_model: soc.into(),
                ..Default::default()
            };
            assert!(!native_pdn_allowed(profile, &facts, true, false));
        }
    }

    #[test]
    fn host_pdn_requires_matched_opted_in_s24_ultra() {
        let mut config = Config::new();
        config.set("engine", "ikernel").unwrap();
        config.set("host-device", "galaxy-s24-ultra").unwrap();
        config.set("ikernel-root", "/nonexistent/oneios-test/ikernel-root").unwrap();
        config.finish_with(&|| false).unwrap();
        assert_eq!(config.session_mode, SessionMode::Takeover);
        assert!(!baseband_enabled(&config, false));
        assert!(baseband_enabled(&config, true));
        assert_eq!(pdn_profile(&config), None);
        config.set("native-cellular", "0").unwrap();
        assert!(!baseband_enabled(&config, true));
        assert_eq!(pdn_profile(&config), None);
        config.set("native-cellular", "1").unwrap();
        let enabled = baseband_enabled(&config, false);
        assert!(enabled);
        let profile = pdn_profile(&config).unwrap();
        assert_eq!(profile, "galaxy-s24-ultra");
        for model in ["SM-S928B", "SM-S928U", "SM-S928U1", "SM-S928W", "SM-S928N", "SM-S9280"] {
            let good = onebridges::hw::HostFacts {
                model: model.into(),
                device: "e3q".into(),
                soc_model: "SM8650".into(),
                ..Default::default()
            };
            assert_eq!(onebridges::hw::host_match(&good).unwrap().0.name, profile);
            assert!(native_pdn_allowed(profile, &good, enabled, false));
            assert!(!native_pdn_allowed(profile, &good, false, false));
            assert!(!native_pdn_allowed(profile, &good, true, true));
            assert!(!native_pdn_allowed("galaxy-s25-ultra", &good, true, false));
        }
        for (model, device, soc) in [
            ("SM-S918B", "e3q", "SM8650"),
            ("SM-S928B", "dm3q", "SM8650"),
            ("SM-S928B", "e3q", "SM8550"),
            ("", "e3q", "SM8650"),
            ("SM-S928B", "", "SM8650"),
            ("SM-S928B", "e3q", ""),
        ] {
            let facts = onebridges::hw::HostFacts {
                model: model.into(),
                device: device.into(),
                soc_model: soc.into(),
                ..Default::default()
            };
            assert!(!native_pdn_allowed(profile, &facts, true, false));
        }
        config.set("wifi", "cell").unwrap();
        assert_eq!(pdn_profile(&config), None);
        config.set("session-mode", "hosted").unwrap();
        assert!(!baseband_enabled(&config, true));
    }

    #[test]
    fn host_pdn_checks_matched_native_s25_and_s26_ultra() {
        let mut facts = onebridges::hw::HostFacts {
            model: "SM-S938B".into(),
            device: "pa3q".into(),
            soc_model: "SM8750".into(),
            ..Default::default()
        };
        assert!(native_pdn_allowed("galaxy-s25-ultra", &facts, true, false));
        assert!(!native_pdn_allowed("galaxy-s25-ultra", &facts, false, false));
        assert!(!native_pdn_allowed("galaxy-s25-ultra", &facts, true, true));
        assert!(!native_pdn_allowed("galaxy-s24-ultra", &facts, true, false));

        facts.model = "SM-S948B".into();
        facts.device = "m3q".into();
        facts.soc_model = "SM8850".into();
        assert!(native_pdn_allowed("galaxy-s26-ultra", &facts, true, false));
        assert!(!native_pdn_allowed("galaxy-s26-ultra", &facts, false, false));
        assert!(!native_pdn_allowed("galaxy-s26-ultra", &facts, true, true));
        assert!(!native_pdn_allowed("galaxy-s24-ultra", &facts, true, false));

        facts.model = "SM-S928B".into();
        facts.device = "e3q".into();
        facts.soc_model = "SM8650".into();
        assert!(!native_pdn_allowed("galaxy-s26-ultra", &facts, true, false));
        facts.model = "SM-S948B".into();
        facts.device = "m1q".into();
        facts.soc_model = "SM8850".into();
        assert!(!native_pdn_allowed("galaxy-s26-ultra", &facts, true, false));
        facts.device = "m3q".into();
        facts.soc_model = "SM8650".into();
        assert!(!native_pdn_allowed("galaxy-s26-ultra", &facts, true, false));
    }

    #[test]
    fn baseband_explicit_disable_wins_over_debug_environment() {
        use crate::config::SessionMode;

        let mut config = Config::default();
        config.session_mode = SessionMode::Takeover;
        assert!(!baseband_enabled(&config, false));
        assert_eq!(
            baseband_disabled_reason(&config, false),
            Some("opt-in in iKernel; set native-cellular=1 and re-run sync-v54")
        );
        assert!(baseband_enabled(&config, true));
        assert_eq!(baseband_disabled_reason(&config, true), None);
        config.native_cellular = Some(false);
        assert!(!baseband_enabled(&config, true));
        assert_eq!(baseband_disabled_reason(&config, true), Some("explicitly disabled by native-cellular=0"));
        config.native_cellular = Some(true);
        assert!(baseband_enabled(&config, false));
        assert_eq!(baseband_disabled_reason(&config, false), None);
        config.session_mode = SessionMode::Hosted;
        assert!(!baseband_enabled(&config, true));
        assert_eq!(baseband_disabled_reason(&config, true), Some("requires session-mode=takeover"));
    }

    #[test]
    fn baseband_disabled_reason_names_s26_cellular_on_s26_ultra() {
        use crate::config::{Host, SessionMode};

        let mut config = Config::default();
        config.session_mode = SessionMode::Takeover;
        config.host = onebridges::hw::host_find("galaxy-s26-ultra").map(Host);
        assert!(!baseband_enabled(&config, false));
        assert_eq!(
            baseband_disabled_reason(&config, false),
            Some("opt-in on Galaxy S26 Ultra; set s26-cellular=1 and re-run sync-v54")
        );
        config.s26_cellular = true;
        assert!(baseband_enabled(&config, false));
        assert_eq!(baseband_disabled_reason(&config, false), None);
        config.native_cellular = Some(false);
        assert!(!baseband_enabled(&config, false));
        assert_eq!(baseband_disabled_reason(&config, false), Some("explicitly disabled by native-cellular=0"));
    }

    #[test]
    fn sensor_options_follow_hosted_switches_and_keep_front_als_enabled() {
        let mut config = Config::default();
        config.sensors = crate::config::Sensors::Auto;
        config.sensors_hz = 25;
        config.sensors_light = Some(1);
        config.boot_args = "oneios-baro=1 oneios-prox=1 oneios-prox=0".into();
        let options = sensor_hub_options(&config).unwrap();
        assert!(options.light && options.motion && options.pressure);
        assert!(!options.proximity);
        assert_eq!(options.hz, 25);
        assert_eq!(options.light_index, Some(1));

        config.sensors = crate::config::Sensors::Off;
        assert!(sensor_hub_options(&config).is_none());
    }

    #[test]
    fn cpu_lists() {
        assert_eq!(parse_cpu_list("0-7\n"), (0..8).collect::<Vec<_>>());
        assert_eq!(parse_cpu_list("0,2-3,5"), [0, 2, 3, 5]);
        assert_eq!(parse_cpu_list("3-1,x,4"), [4]);
        assert!(parse_cpu_list("").is_empty());
        assert_eq!(parse_cpu_list(&(CPU_SET_LIMIT - 1).to_string()), [CPU_SET_LIMIT - 1]);
        assert!(parse_cpu_list(&CPU_SET_LIMIT.to_string()).is_empty());
    }

    #[test]
    fn all_cpus_claimed() {
        let cpus = claim_all_cpus();
        assert!(!cpus.is_empty());
        // SAFETY: reads this thread's affinity into a local set.
        let count = unsafe {
            let mut set: libc::cpu_set_t = std::mem::zeroed();
            assert_eq!(libc::sched_getaffinity(0, std::mem::size_of::<libc::cpu_set_t>(), &mut set), 0);
            libc::CPU_COUNT(&set) as usize
        };
        // A container's cpuset may hold fewer than /sys lists; never more.
        assert!(count <= cpus.len() && count > 0);
    }

    #[test]
    fn automatic_profile_rejects_legacy_listener_without_hardware_confirmation() {
        let policy = Policy { nice_limit: 0, ..Policy::decide(false, None) };
        let argv = ["/bin/sh", "-c", "echo 'gpu-host: listening on @oneios-ikernel-gpu' >&2"].map(String::from);
        let child = supervisor::spawn(&argv, &[], &policy).unwrap();
        assert!(!gpu_ready(child.pid, &mut childlog::reader(child.log), true));
        // SAFETY: only this test's child, which exits unconditionally.
        unsafe {
            libc::waitpid(child.pid, std::ptr::null_mut(), 0);
        }
    }

    #[test]
    fn gpu_exit_before_ready_blocks_guest_launch() {
        let policy = Policy { nice_limit: 0, ..Policy::decide(false, None) };
        let argv = ["/bin/sh", "-c", "echo 'gpu-host: listening on @wrong'; echo 'no graphics device' >&2; exit 1"]
            .map(String::from);
        let child = supervisor::spawn(&argv, &[], &policy).unwrap();
        assert!(!gpu_ready(child.pid, &mut childlog::reader(child.log), false));
        // On kernels without pidfd support the child may still need reaping.
        // SAFETY: only this test's child, which exits unconditionally.
        unsafe {
            libc::waitpid(child.pid, std::ptr::null_mut(), 0);
        }
    }

    /// Issue 396: the Fold5's inner panel scans 2176x1812, and its touchscreen follows the upright phone.
    #[test]
    fn a_sideways_panel_gives_ios_the_upright_size() {
        use crate::config::PanelRotate;
        let size = |(p, turn): (Panel, u32)| (p.width, p.height, p.hz, turn);
        let fold = Panel { width: 2176, height: 1812, hz: 120 };
        let cover = Panel { width: 904, height: 2316, hz: 120 };
        let s24 = Panel { width: 1440, height: 3120, hz: 120 };
        assert_eq!(size(guest_panel(fold, PanelRotate::R270)), (1812, 2176, 120, 270));
        assert_eq!(size(guest_panel(fold, PanelRotate::R90)), (1812, 2176, 120, 90));
        assert_eq!(size(guest_panel(fold, PanelRotate::R0)), (2176, 1812, 120, 0));
        assert_eq!(size(guest_panel(cover, PanelRotate::R270)), (904, 2316, 120, 0));
        for rotate in PanelRotate::ALL {
            assert_eq!(size(guest_panel(s24, *rotate)), (1440, 3120, 120, 0));
        }
        let (panel, turn) = guest_panel(fold, PanelRotate::R270);
        let argv = gpu_host_argv("/rt/bin/ikernel-gpuhost", panel, turn, None, true, None, false).join(" ");
        assert!(argv.contains("--mode 1812x2176 --scanout-turn 270 "), "{argv}");
    }

    #[test]
    fn guest_display_plan_rotates_s24_ultra_for_macos_and_keeps_ios_unchanged() {
        use crate::config::PanelRotate;

        // S24 Ultra portrait 1440x3120 on macOS: landscape 270 deg -> 2560x1182@416, touch-rotate=270.
        let s24_mac = guest_display_plan(1440, 3120, 120, PanelRotate::Auto, GuestOs::MacOs, None, None);
        assert_eq!(
            s24_mac,
            GuestDisplayPlan {
                panel: Panel { width: 2560, height: 1182, hz: 120 },
                ppi: options::DEFAULT_MACOS_PPI,
                scanout_turn: 270,
                touch_rotate: 270,
            }
        );
        let gpu_argv = gpu_host_argv(
            "/rt/bin/ikernel-gpuhost",
            s24_mac.panel,
            s24_mac.scanout_turn,
            None,
            true,
            Some((1440, 3120)),
            false,
        );
        assert!(gpu_argv.join(" ").contains("--mode 2560x1182 --scanout-turn 270 "));

        // Explicit panel-rotate=90 and panel-rotate=0 on macOS portrait panel.
        let rot90 = guest_display_plan(1440, 3120, 120, PanelRotate::R90, GuestOs::MacOs, None, None);
        assert_eq!(
            (rot90.panel.width, rot90.panel.height, rot90.scanout_turn, rot90.touch_rotate),
            (2560, 1182, 90, 90)
        );
        let rot0 = guest_display_plan(1440, 3120, 120, PanelRotate::R0, GuestOs::MacOs, None, None);
        assert_eq!((rot0.panel.width, rot0.panel.height, rot0.scanout_turn, rot0.touch_rotate), (1440, 3120, 0, 0));

        // Explicit ikernel-panel and ikernel-ppi overrides are honored verbatim.
        let custom =
            guest_display_plan(1440, 3120, 120, PanelRotate::Auto, GuestOs::MacOs, Some((1920, 1080)), Some(320));
        assert_eq!(
            custom,
            GuestDisplayPlan {
                panel: Panel { width: 1920, height: 1080, hz: 120 },
                ppi: 320,
                scanout_turn: 270,
                touch_rotate: 270,
            }
        );

        // Native landscape KMS panel does not rotate on macOS.
        let landscape = guest_display_plan(2560, 1600, 60, PanelRotate::Auto, GuestOs::MacOs, None, None);
        assert_eq!(
            landscape,
            GuestDisplayPlan {
                panel: Panel { width: 2560, height: 1600, hz: 60 },
                ppi: options::DEFAULT_MACOS_PPI,
                scanout_turn: 0,
                touch_rotate: 0,
            }
        );

        // S24 Ultra iOS and Fold5 iOS stay completely unchanged.
        let s24_ios = guest_display_plan(1440, 3120, 120, PanelRotate::Auto, GuestOs::Ios, None, None);
        assert_eq!(
            s24_ios,
            GuestDisplayPlan {
                panel: Panel { width: 1440, height: 3120, hz: 120 },
                ppi: options::DEFAULT_PPI,
                scanout_turn: 0,
                touch_rotate: 0,
            }
        );
        let fold_ios = guest_display_plan(2176, 1812, 120, PanelRotate::R270, GuestOs::Ios, None, None);
        assert_eq!(
            fold_ios,
            GuestDisplayPlan {
                panel: Panel { width: 1812, height: 2176, hz: 120 },
                ppi: options::DEFAULT_PPI,
                scanout_turn: 270,
                touch_rotate: 0,
            }
        );
    }

    #[test]
    fn gpu_host_command_line() {
        let panel = Panel { width: 1440, height: 3120, hz: 120 };
        let a = gpu_host_argv("/rt/bin/ikernel-gpuhost", panel, 0, None, true, None, false);
        assert_eq!(
            a.join(" "),
            "/rt/bin/ikernel-gpuhost --scanout @oneios-scanout --mode 1440x3120 @oneios-ikernel-gpu"
        );
        let with_driver = gpu_host_argv("/rt/bin/ikernel-gpuhost", panel, 0, Some("/rt/lib"), true, None, false);
        assert_eq!(
            with_driver.join(" "),
            "/rt/bin/ikernel-gpuhost --scanout @oneios-scanout --mode 1440x3120 --driver /rt/lib @oneios-ikernel-gpu"
        );
        let no_hint = gpu_host_argv("/rt/bin/ikernel-gpuhost", panel, 0, Some("/rt/lib"), false, None, false);
        assert_eq!(
            no_hint.join(" "),
            "/rt/bin/ikernel-gpuhost --scanout @oneios-scanout --mode 1440x3120 --no-frame-hint --driver /rt/lib @oneios-ikernel-gpu"
        );
        let with_adapt = gpu_host_argv("/rt/bin/ikernel-gpuhost", panel, 0, None, true, None, true);
        assert_eq!(
            with_adapt.join(" "),
            "/rt/bin/ikernel-gpuhost --scanout @oneios-scanout --mode 1440x3120 --adapt @oneios-ikernel-gpu"
        );
        // Feature switch wiring: frame-hint is on by default and disabled by -frame-hint.
        let mut s = Settings::default();
        assert!(s.feature_on("frame-hint"));
        s.set("ikernel-features", "-frame-hint").unwrap();
        assert!(!s.feature_on("frame-hint"));
        s.set("ikernel-features", "-frame-hint,frame-hint").unwrap();
        assert!(s.feature_on("frame-hint"));
    }

    #[test]
    fn gpu_host_ld_library_path_prepends_runtime_libs() {
        let base = vec!["PATH=/system/bin".to_owned()];
        let env_plain = gpu_host_env(&base, "/data/runtime", false, &|_| false);
        assert!(env_plain.contains(&"PATH=/system/bin".to_owned()));
        assert!(env_plain.contains(&"LD_LIBRARY_PATH=/data/runtime/lib".to_owned()));
        assert!(!env_plain.iter().any(|e| e.starts_with("TU_DEBUG=")));

        let base_existing =
            vec!["HOME=/data".to_owned(), "LD_LIBRARY_PATH=/vendor/lib64:/data/runtime/lib:/system/lib64".to_owned()];
        let env_with_subdir =
            gpu_host_env(&base_existing, "/data/runtime/", false, &|d| d == "/data/runtime/lib/ikernel-gpu");
        assert!(env_with_subdir.contains(&"HOME=/data".to_owned()));
        assert_eq!(
            env_with_subdir.iter().find(|e| e.starts_with("LD_LIBRARY_PATH=")).map(String::as_str),
            Some("LD_LIBRARY_PATH=/data/runtime/lib:/data/runtime/lib/ikernel-gpu:/vendor/lib64:/system/lib64")
        );
    }

    #[test]
    fn gpu_cache_uses_private_data_when_android_home_is_hidden() {
        for home in ["HOME=/", "HOME=", "HOME=/data/local/tmp"] {
            let mut env = vec![home.to_owned()];
            gpu_cache_env(&mut env, "/data/data", |_| false);
            assert!(env.contains(&"HOME=/data/data".to_owned()));
            assert!(env.contains(&"XDG_CACHE_HOME=/data/data/.cache".to_owned()));
            assert!(env.contains(&"MESA_SHADER_CACHE_DISABLE=false".to_owned()));
            assert!(env.contains(&"MESA_SHADER_CACHE_DIR=/data/data/.cache".to_owned()));
        }
        let mut env = vec!["HOME=/custom".to_owned(), "XDG_CACHE_HOME=/kept".to_owned()];
        gpu_cache_env(&mut env, "/data/data", |_| true);
        assert_eq!(&env[..2], ["HOME=/custom", "XDG_CACHE_HOME=/kept"]);
        assert_eq!(&env[2..], ["MESA_SHADER_CACHE_DISABLE=false", "MESA_SHADER_CACHE_DIR=/data/data/.cache"]);
        gpu_cache_env(&mut env, "/data/data", |_| false);
        assert_eq!(env.len(), 4);
        assert_eq!(env[0], "XDG_CACHE_HOME=/kept");
        assert_eq!(env[3], "HOME=/data/data");
    }

    #[test]
    fn turnip_cache_preserves_explicit_policy_and_requires_private_data() {
        for key in ["MESA_SHADER_CACHE_DIR", "MESA_GLSL_CACHE_DIR"] {
            let mut env = vec!["HOME=/custom".into(), "MESA_SHADER_CACHE_DISABLE=true".into(), format!("{key}=/kept")];
            let before = env.clone();
            gpu_cache_env(&mut env, "/data/data/", |_| true);
            assert_eq!(env, before);
        }
        for path in ["", "/", "relative"] {
            let mut env = Vec::new();
            gpu_cache_env(&mut env, path, |_| false);
            assert!(env.is_empty());
        }
    }

    #[test]
    fn gpu_host_env_sets_hosted_turnip_tu_debug_default_without_overwriting() {
        let base = vec!["PATH=/system/bin".to_owned()];
        let env_turnip = gpu_host_env(&base, "/data/runtime", true, &|_| false);
        assert!(env_turnip.contains(&format!("TU_DEBUG={DEFAULT_TURNIP_TU_DEBUG}")));
        assert!(env_turnip.contains(&"ONEIOS_NATIVE_FP16=1".to_owned()));

        let base_override =
            vec!["PATH=/system/bin".to_owned(), "TU_DEBUG=sysmem,nocb".to_owned(), "ONEIOS_NATIVE_FP16=0".to_owned()];
        let env_override = gpu_host_env(&base_override, "/data/runtime", true, &|_| false);
        let tu_entries: Vec<&str> =
            env_override.iter().filter(|e| e.starts_with("TU_DEBUG=")).map(String::as_str).collect();
        assert_eq!(tu_entries, vec!["TU_DEBUG=sysmem,nocb"]);
        let fp16_entries: Vec<&str> =
            env_override.iter().filter(|e| e.starts_with("ONEIOS_NATIVE_FP16=")).map(String::as_str).collect();
        assert_eq!(fp16_entries, vec!["ONEIOS_NATIVE_FP16=0"]);
    }

    #[test]
    fn only_the_user_switches_a_feature_off() {
        let mut s = Settings::default();
        let mut env = vec!["IKERNEL_FEATURES=stale".to_owned()];
        features_env(&mut env, &s);
        assert!(env.is_empty());
        assert!(s.set("ikernel-features", "Bad Name").is_err());
        s.set("ikernel-features", "-port-limit").unwrap();
        features_env(&mut env, &s);
        assert_eq!(env, ["IKERNEL_FEATURES=-port-limit"]);
        // #551: guest-oom-first is xnuhost's (the OOM order), on by default, never passed to ikernel.
        assert!(s.feature_on("guest-oom-first"));
        s.set("ikernel-features", "-guest-oom-first,-port-limit").unwrap();
        assert!(!s.feature_on("guest-oom-first"));
        features_env(&mut env, &s);
        assert_eq!(env, ["IKERNEL_FEATURES=-port-limit"]);
        s.set("ikernel-features", "-guest-oom-first").unwrap();
        features_env(&mut env, &s);
        assert!(env.is_empty());
    }

    #[test]
    fn the_gpu_host_queues_presents_unless_the_feature_is_off() {
        let mut s = Settings::default();
        let ask = |s: &Settings, env: &[&str]| {
            let mut env: Vec<String> = env.iter().map(|e| (*e).to_owned()).collect();
            queue_display_env(&mut env, s);
            env
        };
        assert_eq!(ask(&s, &[]), ["IKERNEL_QUEUE_DISPLAY=1"]);
        assert_eq!(ask(&s, &["IKERNEL_QUEUE_DISPLAY=0"]), ["IKERNEL_QUEUE_DISPLAY=0"]);
        s.set("ikernel-features", "queued-present,-queued-present,-port-limit").unwrap();
        assert_eq!(ask(&s, &[]), ["IKERNEL_QUEUE_DISPLAY=0"]);
        assert!(!s.feature_on("port-limit") && s.feature_on("export-remap"));
    }

    #[test]
    fn swap_pacing_applies_to_all_gpu_staged_devices_and_honors_overrides() {
        let mut s = Settings::default();
        s.resolve("/rt", "/img", "/data", &|_| true);
        let mut env = Vec::new();
        swap_pacing_env(&mut env, &s);
        assert_eq!(env, ["IKERNEL_SWAP_PACING=1"]);
        env[0] = "IKERNEL_SWAP_PACING=0".into();
        swap_pacing_env(&mut env, &s);
        assert_eq!(env, ["IKERNEL_SWAP_PACING=0"]);
        s.set("ikernel-swap-pacing", "1").unwrap();
        swap_pacing_env(&mut env, &s);
        assert_eq!(env, ["IKERNEL_SWAP_PACING=1"]);
        s.set("ikernel-swap-pacing", "0").unwrap();
        swap_pacing_env(&mut env, &s);
        assert_eq!(env, ["IKERNEL_SWAP_PACING=0"]);

        for key in ["ikernel-gpu-host", "ikernel-gpu-driver"] {
            let mut off = s.clone();
            off.set("ikernel-swap-pacing", "1").unwrap();
            off.set(key, "off").unwrap();
            let mut env = vec!["IKERNEL_SWAP_PACING=1".into()];
            swap_pacing_env(&mut env, &off);
            assert!(env.is_empty());
        }
    }

    #[test]
    fn poster_pacing_is_never_injected_and_preserves_explicit_value() {
        const KEY: &str = "REIMS_VGPU_POSTER_PACING=";
        let base = vec!["PATH=/system/bin".to_owned()];
        for custom_driver in [false, true] {
            let default_env = gpu_host_env(&base, "/data/runtime", custom_driver, &|_| false);
            assert!(!default_env.iter().any(|e| e.starts_with(KEY)));
            for value in ["0", "1", "", "invalid"] {
                let explicit = format!("{KEY}{value}");
                let mut configured = base.clone();
                configured.push(explicit.clone());
                let env = gpu_host_env(&configured, "/data/runtime", custom_driver, &|_| false);
                assert_eq!(env.iter().filter(|e| e.starts_with(KEY)).collect::<Vec<_>>(), vec![&explicit]);
            }
        }
    }

    #[test]
    fn rollback_120fps_env_vars_wire_to_ikernel_and_gpuhost() {
        let base = vec!["PATH=/system/bin".to_owned()];

        // Defaults emit none of the rollback override variables.
        let defaults = Settings::default();
        let ik_default = ikernel_env(&base, &defaults, Some("/tmp/resolv.conf"), 1536 << 20);
        assert!(ik_default.contains(&"ONEIOS_RETURN_RESERVE_BYTES=1610612736".to_owned()));
        assert!(ik_default.contains(&"IDROID_RESOLV_CONF=/tmp/resolv.conf".to_owned()));
        let explicit = vec!["IDROID_RESOLV_CONF=/local/servers".to_owned(), "ONEIOS_RETURN_RESERVE_BYTES=0".to_owned()];
        let env = ikernel_env(&explicit, &defaults, Some("/tmp/resolv.conf"), 2048 << 20);
        assert!(env.contains(&"ONEIOS_RETURN_RESERVE_BYTES=2147483648".to_owned()));
        assert!(!env.contains(&explicit[1]));
        assert!(env.contains(&explicit[0]));
        assert_eq!(env.iter().filter(|v| v.starts_with("IDROID_RESOLV_CONF=")).count(), 1);
        assert!(!ik_default.iter().any(|e| e.starts_with("IKERNEL_VSYNC=")));
        assert!(!ik_default.iter().any(|e| e.starts_with("IKERNEL_SWAP_RELEASE=")));

        let gpu_default = gpu_host_env_for_settings(&base, "/data/runtime", false, &defaults, &|_| false);
        assert!(!gpu_default.iter().any(|e| e.starts_with("IKERNEL_REFRESH_LEGACY=")));
        assert!(!gpu_default.iter().any(|e| e.starts_with("IKERNEL_GPU_DEADLINE_SUBMIT=")));
        assert!(!gpu_default.iter().any(|e| e.starts_with("IKERNEL_SCANOUT_UBWC=")));

        // Disabling each switch sets the exact rollback environment variable on the right child process.
        let mut rolled_back = Settings::default();
        rolled_back.set("ikernel-vsync", "0").unwrap();
        rolled_back.set("ikernel-swap-release", "0").unwrap();
        rolled_back.set("ikernel-refresh-source", "legacy").unwrap();
        rolled_back.set("ikernel-gpu-deadline-submit", "0").unwrap();
        rolled_back.set("ikernel-scanout-ubwc", "0").unwrap();

        let ik_rb = ikernel_env(&base, &rolled_back, None, 0);
        assert!(ik_rb.contains(&"IKERNEL_VSYNC=0".to_owned()));
        assert!(ik_rb.contains(&"IKERNEL_SWAP_RELEASE=0".to_owned()));
        assert!(!ik_rb.iter().any(|e| e.starts_with("IKERNEL_REFRESH_LEGACY=")));
        assert!(!ik_rb.iter().any(|e| e.starts_with("IKERNEL_GPU_DEADLINE_SUBMIT=")));
        assert!(!ik_rb.iter().any(|e| e.starts_with("IKERNEL_SCANOUT_UBWC=")));

        let gpu_rb = gpu_host_env_for_settings(&base, "/data/runtime", false, &rolled_back, &|_| false);
        assert!(gpu_rb.contains(&"IKERNEL_REFRESH_LEGACY=1".to_owned()));
        assert!(gpu_rb.contains(&"IKERNEL_GPU_DEADLINE_SUBMIT=0".to_owned()));
        assert!(gpu_rb.contains(&"IKERNEL_SCANOUT_UBWC=0".to_owned()));
        assert!(!gpu_rb.iter().any(|e| e.starts_with("IKERNEL_VSYNC=")));
        assert!(!gpu_rb.iter().any(|e| e.starts_with("IKERNEL_SWAP_RELEASE=")));
    }

    #[test]
    fn configure_hw_backends_propagates_treble_settings_to_onebridges() {
        struct Restore(onebridges::hw::HwSettings);
        impl Drop for Restore {
            fn drop(&mut self) {
                onebridges::hw::hw_configure(&self.0);
            }
        }
        let _restore = Restore(onebridges::hw::hw_current());
        let mut hw = onebridges::hw::HwSettings::default();
        hw.all = onebridges::hw::Backend::Treble;
        hw.fallback = Some(true);
        configure_hw_backends(&hw);
        let cur = onebridges::hw::hw_current();
        assert_eq!(cur.all, onebridges::hw::Backend::Treble);
        assert!(cur.fallback_allowed());
        assert_eq!(
            cur.backend(onebridges::hw::Bridge::Haptics, onebridges::hw::Backend::Unset),
            onebridges::hw::Backend::Treble
        );
    }

    #[test]
    fn wire_panel_color_handles_idcx_updates_and_disconnect_without_drm() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        use std::sync::mpsc;
        use std::time::Duration;

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let (tx, rx) = mpsc::channel();
        let panel = super::super::panel::Panel::new(1, Box::new(|_, _| {}), Box::new(|_, _| {}));
        wire_panel_color_with(&panel, move |m| {
            display::set_color_matrix(m);
            let _ = tx.send(m);
        });
        panel.connect(addr);
        let (mut server, _) = listener.accept().unwrap();

        let mut opt_in = [0u8; 20];
        server.read_exact(&mut opt_in).unwrap();
        assert_eq!(
            super::super::wire::ClientMsg::decode(&opt_in),
            Ok(Some((super::super::wire::ClientMsg::ColorOptIn(true), 20)))
        );

        let warm = [1.0f32, 0.0, 0.0, 0.0, 0.85, 0.0, 0.0, 0.0, 0.55];
        server.write_all(&super::super::wire::PanelMsg::ColorMatrix { seq: 1 }.encode()).unwrap();
        server.write_all(&super::super::wire::encode_color_matrix(&warm)).unwrap();
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap(), Some(warm));

        // Neutral calibration matrix resets colour matrix to None.
        let cal = [0.998f32, 0.0, 0.0, 0.0, 0.999, 0.0, 0.0, 0.0, 0.997];
        server.write_all(&super::super::wire::PanelMsg::ColorMatrix { seq: 2 }.encode()).unwrap();
        server.write_all(&super::super::wire::encode_color_matrix(&cal)).unwrap();
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap(), None);

        // Re-enable warm matrix then close link -> disconnect resets colour matrix back to None cleanly.
        server.write_all(&super::super::wire::PanelMsg::ColorMatrix { seq: 3 }.encode()).unwrap();
        server.write_all(&super::super::wire::encode_color_matrix(&warm)).unwrap();
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap(), Some(warm));
        drop(server);

        assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap(), None);
        assert_eq!(panel.color_matrix(), None);

        // Direct production wiring also accepts updates cleanly without DRM.
        let (ptx, prx) = mpsc::channel();
        let panel2 = super::super::panel::Panel::new(
            1,
            Box::new(|_, _| {}),
            Box::new(move |on, hz| {
                let _ = ptx.send((on, hz));
            }),
        );
        wire_panel_color(&panel2);
        panel2.connect(addr);
        let (mut server2, _) = listener.accept().unwrap();
        server2.read_exact(&mut opt_in).unwrap();
        server2.write_all(&super::super::wire::PanelMsg::ColorMatrix { seq: 1 }.encode()).unwrap();
        server2.write_all(&super::super::wire::encode_color_matrix(&warm)).unwrap();
        server2.write_all(&super::super::wire::PanelMsg::Power { on: true, refresh_hz: 120 }.encode()).unwrap();
        assert_eq!(prx.recv_timeout(Duration::from_secs(5)).unwrap(), (true, 120));
        assert_eq!(panel2.color_matrix(), Some(warm));
        drop(server2);
    }

    #[test]
    fn non_adreno_scanout_forces_linear_ubwc_zero_while_s24_ultra_keeps_ubwc_one() {
        let s = Settings::default();

        // Non-Adreno host (no /dev/kgsl-3d0): forces IKERNEL_SCANOUT_UBWC=0 so ScanoutWindow requests linear buffers.
        let mut non_adreno_env = Vec::new();
        apply_scanout_ubwc_env(&mut non_adreno_env, &s, false, false, false, true);
        assert_eq!(non_adreno_env, ["IKERNEL_SCANOUT_UBWC=0"]);

        // Non-S24 Adreno host (e.g. Mi A3 SM6125 Adreno 610v1 where /dev/kgsl-3d0 exists): defaults to linear 0.
        let mut non_s24_adreno_env = Vec::new();
        apply_scanout_ubwc_env(&mut non_s24_adreno_env, &s, false, true, true, true);
        assert_eq!(non_s24_adreno_env, ["IKERNEL_SCANOUT_UBWC=0"]);

        // DRM device without DRM_CAP_ADDFB2_MODIFIERS: defaults to linear 0 even on S24 Ultra.
        let mut no_mod_cap_env = Vec::new();
        apply_scanout_ubwc_env(&mut no_mod_cap_env, &s, true, true, true, false);
        assert_eq!(no_mod_cap_env, ["IKERNEL_SCANOUT_UBWC=0"]);

        // Explicit user env override is preserved on every host.
        let mut explicit_env = vec!["IKERNEL_SCANOUT_UBWC=1".to_owned()];
        apply_scanout_ubwc_env(&mut explicit_env, &s, false, false, false, false);
        assert_eq!(explicit_env, ["IKERNEL_SCANOUT_UBWC=1"]);

        // S24 Ultra with KGSL + DRM_CAP_ADDFB2_MODIFIERS + staged Turnip keeps IKERNEL_SCANOUT_UBWC=1.
        let mut s24_env = Vec::new();
        apply_scanout_ubwc_env(&mut s24_env, &s, true, true, true, true);
        assert_eq!(s24_env, ["IKERNEL_SCANOUT_UBWC=1"]);

        // S24 Ultra without custom driver and with modifiers keeps env unset (preserving prior S24 behavior).
        let mut s24_stock_env = Vec::new();
        apply_scanout_ubwc_env(&mut s24_stock_env, &s, true, false, true, true);
        assert!(s24_stock_env.is_empty());
    }

    #[test]
    fn only_the_s25_fe_ios_profile_requests_springboard_startup_recovery() {
        assert!(springboard_startup_guard("galaxy-s25-fe", GuestOs::Ios, ""));
        assert!(!springboard_startup_guard("galaxy-s25-fe", GuestOs::Ios, "oneios-s25-fe-boot-guard=0"));
        assert!(!springboard_startup_guard("galaxy-s25-fe", GuestOs::MacOs, ""));
        for profile in ["", "auto", "galaxy-s24-exynos", "galaxy-s24-ultra", "galaxy-s25-ultra"] {
            assert!(!springboard_startup_guard(profile, GuestOs::Ios, "oneios-s25-fe-boot-guard=1"));
        }
    }

    #[test]
    fn xclipse_and_adreno_keep_backboardd_on_gpu_while_mali_uses_small_floor() {
        use onebridges::hw::treble::GpuAccel;
        assert!(gpu_runs_window_server(&GpuAccel::KgslAdreno, "galaxy-s24-ultra"));
        assert!(gpu_runs_window_server(
            &GpuAccel::DrmAmdgpu { render_node: "/dev/dri/renderD128".into(), driver: "sgpu".into() },
            "galaxy-s24-exynos"
        ));
        assert!(gpu_runs_window_server(&GpuAccel::Software2d, "galaxy-s24-exynos"));
        assert!(gpu_runs_window_server(&GpuAccel::Software2d, "galaxy-s25-fe"));
        assert!(!gpu_runs_window_server(&GpuAccel::MaliProp, "pixel-6-pro"));
        assert!(!gpu_runs_window_server(
            &GpuAccel::DrmMali { render_node: "/dev/dri/renderD128".into(), driver: "panfrost".into() },
            ""
        ));
    }

    #[test]
    fn exynos_drm_enables_fb_width_from_pitch_for_automatic_and_named_hosts() {
        // Automatic Exynos profile (e.g. Galaxy A57 SM-A576B / a57x on exynos-drmdpu, issue #584): no host row env,
        // enabled automatically from the opened Exynos KMS driver.
        assert!(fb_width_from_pitch_enabled(false, &[], None, true));

        // Named Exynos rows with or without the legacy env flag both enable it.
        assert!(fb_width_from_pitch_enabled(false, &["ONEIOS_SCANOUT_FB_WIDTH_FROM_PITCH=1"], None, false));
        assert!(fb_width_from_pitch_enabled(false, &["ONEIOS_SCANOUT_FB_WIDTH_FROM_PITCH=1"], None, true));

        // Explicit rollback env var disables it even on Exynos DPU.
        assert!(!fb_width_from_pitch_enabled(false, &["ONEIOS_SCANOUT_FB_WIDTH_FROM_PITCH=1"], Some("0"), true));

        // Explicit opt-in env var enables it on non-Exynos hosts.
        assert!(fb_width_from_pitch_enabled(false, &[], Some("1"), false));

        // Qualcomm msm_drm (e.g. Galaxy S24 Ultra) and other non-Exynos hosts stay untouched.
        assert!(!fb_width_from_pitch_enabled(false, &[], None, false));

        // macOS uses the same panel-shaped scanout buffers, so it follows the same rule.
        assert!(fb_width_from_pitch_enabled(true, &[], None, true));
        assert!(!fb_width_from_pitch_enabled(true, &[], Some("0"), true));
    }
}
