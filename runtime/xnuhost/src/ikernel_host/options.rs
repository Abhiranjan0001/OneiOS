// SPDX-License-Identifier: MIT
//! The `ikernel-*` settings, the ikernel command line made from them, and the start line that says what iOS gets.
//!
//! The owner's rule for this mode (2026-12-12): iOS gets the whole phone, as OneOS's Android GSI does. No guest RAM
//! block, no `ram=`/`ram-percent=`/`memory.max`, no lock, no prefault, no task trim, no pressure valve; every CPU,
//! no cpuset, no uclamp ceiling, no `clocks-top`; no GPU level caps. [`Resources`] is what the session applies and
//! the `ikernel: cpus=...` line the phone run is checked by.

use std::collections::BTreeSet;

/// The panel link's default port (iDroid's).
pub const DEFAULT_PANEL_PORT: u16 = 27042;
/// The S24 Ultra's panel density (1440 x 3120 on 6.8 inches).
pub const DEFAULT_PPI: u32 = 505;
/// Default macOS desktop density on landscape phones (2x HiDPI on 2560x1182 -> 1280x591 logical desktop).
pub const DEFAULT_MACOS_PPI: u32 = 416;
/// Maximum default macOS desktop width on landscape phones (preserving physical aspect ratio, matching iDroid).
pub const DEFAULT_MACOS_MAX_WIDTH: u32 = 2560;
/// The first program: iOS's / macOS's launchd.
pub const DEFAULT_PROGRAM: &str = "/sbin/launchd";
/// The GPU host's socket (abstract namespace) when one runs.
pub const GPU_SOCKET: &str = "@oneios-ikernel-gpu";

/// The apps the NativeAdreno trial serves when `ikernel-native-adreno-apps` is not given: Calculator, and the Lock
/// Screen and Notification Center wallpaper (MercuryPosterExtension), about 70 ms of GPU a frame on Reims (booted on the
/// Tab S9, pulls-wallpaper 2026-12-23: the compositor's longest fence wait 80 -> 20 ms, pull animations 55-113 fps).
pub const DEFAULT_NATIVE_ADRENO_APPS: &str = "Calculator,MercuryPosterExtension";
/// The most apps one NativeAdreno trial names (the GPU host serves 64 clients at once; `*` names every program).
pub const MAX_NATIVE_ADRENO_APPS: usize = 8;

/// The most `NAME=VALUE` entries `ikernel-native-metal-env` takes (ikernel keeps 16 `--guest-env` strings).
pub const MAX_NATIVE_METAL_ENV: usize = 8;

/// `ikernel-native-metal-env`: empty (none), or a comma-separated list of 1 to [`MAX_NATIVE_METAL_ENV`] distinct
/// `NAME=VALUE` entries for the NativeMetal V2 plug-in's own switches or CoreAnimation's (iDroid's compositor flags,
/// such as `CA_DISABLE_BACKDROP_COMPUTE=1` or `CA_VIBRANT_CLAMP_LIMIT=1`): NAME is `NM_`, `NATIVE_METAL_` or `CA_` and then
/// upper-case letters, digits and `_` (64 at most), VALUE 1 to 32 ASCII letters, digits, `.`, `-` or `_`. Nothing
/// else (no `DYLD_*`, no spaces or `=` in a value) can reach iOS's environment this way.
pub fn valid_native_metal_env(value: &str) -> bool {
    if value.is_empty() {
        return true;
    }
    let entries: Vec<&str> = value.split(',').collect();
    let mut names = BTreeSet::new();
    entries.len() <= MAX_NATIVE_METAL_ENV
        && entries.iter().all(|entry| {
            let Some((name, val)) = entry.split_once('=') else { return false };
            let rest = name
                .strip_prefix("NM_")
                .or_else(|| name.strip_prefix("NATIVE_METAL_"))
                .or_else(|| name.strip_prefix("CA_"));
            rest.is_some_and(|r| {
                !r.is_empty() && r.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
            }) && name.len() <= 64
                && (1..=32).contains(&val.len())
                && val.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-' || b == b'_')
                && names.insert(name)
        })
}

/// A comma-separated list of 1 to [`MAX_NATIVE_ADRENO_APPS`] distinct app names (`/Applications/NAME.app/NAME`),
/// each 1 to 64 ASCII letters, digits, `-` or `_`, or `*` alone: every program (iKernel keeps launchd, xpcproxy and,
/// without `ikernel-native-adreno-compositor`, backboardd out). Never `backboardd` by name: that is the compositor
/// switch's.
pub fn valid_native_adreno_apps(value: &str) -> bool {
    if value == "*" {
        return true;
    }
    let names: Vec<&str> = value.split(',').collect();
    names.len() <= MAX_NATIVE_ADRENO_APPS
        && names.iter().enumerate().all(|(i, name)| {
            (1..=64).contains(&name.len())
                && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
                && *name != "backboardd"
                && !names[..i].contains(name)
        })
}

/// NativeMetal V2 as the compositor writes the iPadOS framebuffer compressed (UBWC) in place, so the panel copy reads
/// about a third less (booted on the Tab S9 2026-12-24, pulls-p13/p14: the copy 0.95 -> 0.66 ms, the compositor's fence
/// wait 2.95 -> 2.22 ms a submit, flings 73/60/87 -> 93/113/89 fps; landscape correct with V2 patch 0050, pulls-p16).
/// On by default with the compositor; `ikernel-native-metal-env=NM_V2_PANEL_UBWC=0` turns it off.
pub const PANEL_UBWC_ON: &str = "NM_V2_PANEL_UBWC=1";

/// The compressed framebuffer's `--guest-env` entry, unless V2 is not the compositor or the env setting names it.
pub fn default_panel_ubwc(s: &Settings) -> Option<&'static str> {
    let named = s.native_metal_env.split(',').any(|e| e.starts_with("NM_V2_PANEL_UBWC="));
    (s.native_adreno && s.native_adreno_compositor && !named).then_some(PANEL_UBWC_ON)
}

/// NativeMetal V2 as the compositor has CoreAnimation keep three framebuffers (V2 patch 0043 sets
/// CA_FORCE_TRIPLE_BUFFERED_LATENCY from it), so backboardd renders the next frame while the GPU and the panel still
/// hold two. Booted on the Tab S9 2026-12-26 (iPadOS 24C69, v0.1.117 runtime), two boots each: the Notification Centre
/// drag 70.3/45.7 -> 81.9/98.9 busy fps, the portrait bench 91.3/62.6 -> 92.4/85.9. On by default with the compositor;
/// `ikernel-native-metal-env=NM_V2_CA_TRIPLE_BUFFER=0` turns it off.
pub const CA_TRIPLE_BUFFER_ON: &str = "NM_V2_CA_TRIPLE_BUFFER=1";

/// The triple-buffering `--guest-env` entry, unless V2 is not the compositor or the env setting names it.
pub fn default_ca_triple_buffer(s: &Settings) -> Option<&'static str> {
    let named = s.native_metal_env.split(',').any(|e| e.starts_with("NM_V2_CA_TRIPLE_BUFFER="));
    (s.native_adreno && s.native_adreno_compositor && !named).then_some(CA_TRIPLE_BUFFER_ON)
}

/// macOS WindowServer / CoreAnimation rendering environment passed via `ikernel --guest-env`
/// (matching iDroid `Gpu.java:740-753`; omits iOS-only `CA_DISABLE_PRECOMPILED_PIPELINES`,
/// `CA_DISABLE_COMPRESSED_CG_IMAGES`, and `CA_VIBRANT_CLAMP_LIMIT`).
pub const MACOS_GUEST_ENV: &[&str] = &[
    "RB_DISABLE_GPU=1",
    "CA_DISABLE_COMPUTE_BLUR=1",
    "CA_DISABLE_BACKDROP_COMPUTE=1",
    "CA_DISABLE_COMPUTE_COPY_BASE_MIP=1",
    "CA_DISABLE_COMPUTE_DOWNSAMPLE_BLUR=1",
];

/// Which Apple guest OS an `ikernel` root contains.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GuestOs {
    #[default]
    Ios,
    MacOs,
}

impl GuestOs {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ios => "ios",
            Self::MacOs => "macos",
        }
    }
}

/// Configured `ikernel-os=auto|ios|macos`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GuestOsSetting {
    #[default]
    Auto,
    Ios,
    MacOs,
}

impl GuestOsSetting {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Ios => "ios",
            Self::MacOs => "macos",
        }
    }
}

/// Configured `ikernel-input=auto|trackpad|touch-mouse` (`auto` -> `trackpad` on macOS, `touch` on iOS).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum InputModeSetting {
    #[default]
    Auto,
    Trackpad,
    TouchMouse,
}

impl InputModeSetting {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Trackpad => "trackpad",
            Self::TouchMouse => "touch-mouse",
        }
    }
}

/// Resolves whether an `ikernel` root boots iOS or macOS.
///
/// Honors explicit `GuestOsSetting::Ios` / `GuestOsSetting::MacOs`. Under `GuestOsSetting::Auto`, inspects
/// `<root>/System/Library/CoreServices/SystemVersion.plist` for `<string>macOS</string>` or
/// `<root>/System/Library/Caches/idroid/identity` for `machine=Mac`, defaulting to [`GuestOs::Ios`] otherwise.
pub fn detect_guest_os(root: &std::path::Path, setting: GuestOsSetting) -> GuestOs {
    match setting {
        GuestOsSetting::Ios => return GuestOs::Ios,
        GuestOsSetting::MacOs => return GuestOs::MacOs,
        GuestOsSetting::Auto => {}
    }
    if let Ok(bytes) = std::fs::read(root.join("System/Library/CoreServices/SystemVersion.plist")) {
        let text = String::from_utf8_lossy(&bytes);
        if text.contains("<string>macOS</string>") {
            return GuestOs::MacOs;
        }
    }
    if let Ok(text) = std::fs::read_to_string(root.join("System/Library/Caches/idroid/identity")) {
        if text.lines().any(|line| line.trim().starts_with("machine=Mac")) {
            return GuestOs::MacOs;
        }
    }
    GuestOs::Ios
}

/// A refused `ikernel-*` setting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyError {
    /// Not a key of ours.
    Unknown,
    /// Ours, with a value it does not take.
    Bad,
}

/// Where `ikernel-gpuhost` obtains the panel refresh cadence (`ikernel-refresh-source=kms|legacy`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RefreshSource {
    #[default]
    Kms,
    Legacy,
}

/// Which Metal GPU engine `ikernel` uses (`ikernel-gpu-engine=reims|nativemetal`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GpuEngine {
    /// Default: Metal2Vulkan + Reims runtime (`reims-graphics.bundle` + `ikernel-gpuhost`).
    #[default]
    Reims,
    /// Opt-in: UniXNU/NativeMetal (`NativeAdrenoMetal.bundle` -> direct KGSL) on Adreno 740/750.
    NativeMetal,
}

impl GpuEngine {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Reims => "reims",
            Self::NativeMetal => "nativemetal",
        }
    }
}

/// Adreno 740 (`0x43050a01`, SM8550) and Adreno 750 (`0x43051401`, SM8650) chip IDs supported by
/// UniXNU/NativeMetal (`NativeAdrenoMetalV2` + `pm4-a740`).
pub const ADRENO740_CHIP_ID: u32 = 0x4305_0A01;
pub const ADRENO750_CHIP_ID: u32 = 0x4305_1401;

/// Normalize a raw KGSL `devinfo.chip_id` to a supported UniXNU/NativeMetal canonical chip ID.
/// Returns `Some((canonical_chip_id, label))` for Adreno 740 (`0x43050a__`) and Adreno 750
/// (`0x430514__`), and `None` for any other GPU (e.g. Adreno 830/840/730/610 or non-Adreno).
pub fn nativemetal_supported_chip(raw_chip_id: u32) -> Option<(u32, &'static str)> {
    match raw_chip_id & 0xFFFF_FF00 {
        0x4305_0A00 => Some((ADRENO740_CHIP_ID, "Adreno 740")),
        0x4305_1400 => Some((ADRENO750_CHIP_ID, "Adreno 750")),
        _ => None,
    }
}

/// Whether a host device's SoC/platform metadata matches a Qualcomm family with Adreno 740/750
/// (`SM8550` / `kalama` or `SM8650` / `pineapple`). Used alongside the live `/dev/kgsl-3d0` probe
/// to give clear diagnostics when `ikernel-gpu-engine=nativemetal` is requested on unsupported models.
pub fn nativemetal_supported_soc(soc: &str, platform: &str) -> bool {
    let soc_ok = soc.eq_ignore_ascii_case("SM8550")
        || soc.eq_ignore_ascii_case("SM8650")
        || soc.eq_ignore_ascii_case("QCS8550")
        || soc.eq_ignore_ascii_case("QCM8550");
    let plat_ok = platform.eq_ignore_ascii_case("kalama") || platform.eq_ignore_ascii_case("pineapple");
    soc_ok || plat_ok
}

/// Guest bundle binary path for `NativeAdrenoMetal.bundle` inside an `ikernel` root.
pub fn nativemetal_bundle_path(root: &std::path::Path, guest_os: GuestOs) -> std::path::PathBuf {
    match guest_os {
        GuestOs::Ios => root.join("System/Library/Extensions/NativeAdrenoMetal.bundle/NativeAdrenoMetal"),
        GuestOs::MacOs => {
            root.join("System/Library/Extensions/NativeAdrenoMetal.bundle/Contents/MacOS/NativeAdrenoMetal")
        }
    }
}

/// Effective GPU engine resolution outcome for `xnuhost --mode ikernel`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedGpuEngine {
    pub engine: GpuEngine,
    pub chip_id: Option<u32>,
    pub gpu_label: Option<&'static str>,
    pub fallback_reason: Option<String>,
}

/// Resolve the effective `ikernel` GPU engine, keeping `Reims` as the default and falling back
/// cleanly from `NativeMetal` to `Reims` whenever the GPU/model is unsupported or the guest
/// `NativeAdrenoMetal.bundle` is missing.
pub fn resolve_gpu_engine(
    requested: GpuEngine,
    kgsl_chip_id: Result<u32, String>,
    soc: &str,
    platform: &str,
    has_bundle: bool,
) -> ResolvedGpuEngine {
    if requested == GpuEngine::Reims {
        return ResolvedGpuEngine { engine: GpuEngine::Reims, chip_id: None, gpu_label: None, fallback_reason: None };
    }
    let (chip_id, label) = match kgsl_chip_id {
        Ok(raw) => match nativemetal_supported_chip(raw) {
            Some(found) => found,
            None => {
                return ResolvedGpuEngine {
                    engine: GpuEngine::Reims,
                    chip_id: Some(raw),
                    gpu_label: None,
                    fallback_reason: Some(format!(
                        "unsupported KGSL chip_id 0x{raw:08x} (UniXNU/NativeMetal supports Adreno 740/750 on SM8550/SM8650 only)"
                    )),
                };
            }
        },
        Err(err) => {
            let soc_hint = if !nativemetal_supported_soc(soc, platform) && (!soc.is_empty() || !platform.is_empty()) {
                format!("; host SoC '{soc}'/platform '{platform}' is not SM8550/SM8650")
            } else {
                String::new()
            };
            return ResolvedGpuEngine {
                engine: GpuEngine::Reims,
                chip_id: None,
                gpu_label: None,
                fallback_reason: Some(format!("KGSL probe failed ({err}){soc_hint}")),
            };
        }
    };
    if !has_bundle {
        return ResolvedGpuEngine {
            engine: GpuEngine::Reims,
            chip_id: Some(chip_id),
            gpu_label: Some(label),
            fallback_reason: Some("UniXNU/NativeMetal bundle is not installed in the iKernel root".to_owned()),
        };
    }
    ResolvedGpuEngine {
        engine: GpuEngine::NativeMetal,
        chip_id: Some(chip_id),
        gpu_label: Some(label),
        fallback_reason: None,
    }
}

/// The `ikernel-*` keys of xnuhost.conf (docs/booter.md "ikernel mode").
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    given: BTreeSet<&'static str>,
    /// ikernel-bin=PATH: the executable ("" = `<runtime>/bin/ikernel`)
    pub bin: String,
    /// ikernel-root=DIR: the firmware root iOS's files are read from ("" = `<parent of image>/ikernel-root`)
    pub root: String,
    /// ikernel-scratch=DIR: POSIX shared memory and the link sockets ("" = `<data>/ikernel-scratch`)
    pub scratch: String,
    /// ikernel-program=PATH: the first program, a guest path
    pub program: String,
    /// ikernel-gpu-host=PATH|off|auto: the GPU host (auto = `<runtime>/bin/ikernel-gpuhost` when it is there)
    pub gpu_host: String,
    /// ikernel-gpu-driver=auto|off|DIR: Vulkan driver directory passed to `ikernel-gpuhost --driver DIR`
    /// (auto = `<runtime>/lib` or `<runtime>/lib/ikernel-gpu` when `libvulkan_freedreno.so` and
    /// `libidroid_vulkan.so` are staged)
    pub gpu_driver: String,
    /// ikernel-gpu-engine=reims|nativemetal (reims): Metal GPU engine for `ikernel` (`reims` = default
    /// metal2vulkan + Reims runtime; `nativemetal` = opt-in UniXNU/NativeMetal on Adreno 740/750)
    pub gpu_engine: GpuEngine,
    /// ikernel-gpu-adapt=0|1 (0): opt-in Vulkan 1.1/1.2 -> 1.3 adapter shim (`ikernel-gpuhost --adapt`) for Treble
    /// vendor ICDs (Mali, PowerVR, older Adreno). Off by default so S24 Ultra behavior is unchanged.
    pub gpu_adapt: bool,
    /// ikernel-panel-port=N: the panel link's TCP port on 127.0.0.1 (the audio link is N + 1)
    pub panel_port: u16,
    /// ikernel-ppi=N: the panel density iOS is told
    pub ppi: u32,
    /// ikernel-realtime=0|1 (1): the realtime band for the threads iOS marks realtime (realtime.rs)
    pub realtime: bool,
    /// ikernel-log=MASK: ikernel's own --log mask ("" none: it logs only its links and its faults)
    pub log: String,
    /// ikernel-log-only=PROG,PROG: ikernel's --only list; the --log detail kinds apply to these programs alone
    pub log_only: String,
    /// ikernel-vsync=1|0 (1): vsync pacing in `ikernel` (`0` sets `IKERNEL_VSYNC=0`)
    pub vsync: bool,
    /// ikernel-swap-release=1|0 (1): swap-release pacing in `ikernel` (`0` sets `IKERNEL_SWAP_RELEASE=0`)
    pub swap_release: bool,
    /// ikernel-ram-lock=1|0 (1): pin iOS memory against swap in `ikernel` on the Tab S9 (`0` sets `IKERNEL_RAM_LOCK=0`)
    pub ram_lock: bool,
    /// ikernel-features=LIST: what ikernel took over from iDroid, `name` on and `-name` off, by commas (docs/booter.md)
    pub features: String,
    /// ikernel-swap-pacing=1|0 (1): limit compositor lead on the S24 Ultra and Tab S9 with the staged GPU driver.
    pub swap_pacing: bool,
    /// ikernel-home-grid=1|0 (1): consumed by V54 guest preparation before takeover.
    pub home_grid: bool,
    /// Preserve native island traits unless the profile selects a conventional notch.
    pub dynamic_island: bool,
    /// Use iDroid's uncompressed system-memory mode on the Mi A3 GSI.
    pub turnip_uncompressed: bool,
    /// ikernel-refresh-source=kms|legacy (kms): refresh cadence source in `ikernel-gpuhost` (`legacy` sets `IKERNEL_REFRESH_LEGACY=1`)
    pub refresh_source: RefreshSource,
    /// ikernel-gpu-deadline-submit=1|0 (1): deadline-paced GPU submission in `ikernel-gpuhost` (`0` sets `IKERNEL_GPU_DEADLINE_SUBMIT=0`)
    pub gpu_deadline_submit: bool,
    /// ikernel-gpu-trace-draws=1 enables per-command-buffer timing and shader names.
    pub gpu_trace_draws: bool,
    /// Allow a wider sparse GPU address window on supported Android devices.
    pub gpu_wide_region: bool,
    /// ikernel-native-adreno=1 enables the NativeAdreno trial on SM-X710 for `native_adreno_apps`.
    pub native_adreno: bool,
    /// ikernel-native-adreno-apps=A,B (Calculator): the apps (`/Applications/A.app/A`, and any other program
    /// named A, such as the wallpaper's `MercuryPosterExtension`) the trial gives NativeAdreno.
    pub native_adreno_apps: String,
    /// ikernel-native-adreno-compositor=1 (0) also gives NativeAdreno to backboardd, the compositor, with the
    /// compositor Metal plug-in (a separate add-on: kernel/BUILD/compositor/gpuaddon). Needs ikernel-native-adreno=1.
    pub native_adreno_compositor: bool,
    /// ikernel-native-metal-env=NAME=VALUE,... (none): the NativeMetal V2 plug-in's switches (`NM_*`,
    /// `NATIVE_METAL_*`), given to iOS's programs as `--guest-env` strings, so a V2 mode is tried by config.
    pub native_metal_env: String,
    /// ikernel-scanout-ubwc=1|0 (1): UBWC scanout in `ikernel-gpuhost` (`0` sets `IKERNEL_SCANOUT_UBWC=0`)
    pub scanout_ubwc: bool,
    /// ikernel-hdr=1 enables negotiated BT.2020 scanout on supported DRM connectors.
    pub hdr: bool,
    /// ikernel-jailbreak=0|1 (0): opt-in Procursus rootless /var/jb support (`ONEIOS_IKERNEL_JAILBREAK`)
    pub jailbreak: bool,
    /// ikernel-tweaks=0|1 (0): opt-in ElleKit tweak injection (`ONEIOS_IKERNEL_TWEAKS`; requires ikernel-jailbreak=1)
    pub tweaks: bool,
    /// ikernel-carplay=0|1 (0): experimental wireless CarPlay bridge (default OFF)
    pub carplay: bool,
    /// ikernel-carplay-display-uuid=UUID: 36-byte display UUID for external-touchscreen HID matching
    pub carplay_display_uuid: String,
    /// ikernel-os=auto|ios|macos (auto): guest OS selection for `ikernel` roots
    pub os: GuestOsSetting,
    /// ikernel-panel=WxH (None): optional guest desktop resolution override (320..=7680 x 240..=4320)
    pub panel: Option<(u32, u32)>,
    /// ikernel-input=auto|trackpad|touch-mouse (auto): touchscreen input mode (`auto` -> trackpad on macOS, touch on iOS)
    pub input: InputModeSetting,
}

const KEYS: &[&str] = &[
    "ikernel-bin",
    "ikernel-root",
    "ikernel-scratch",
    "ikernel-program",
    "ikernel-gpu-host",
    "ikernel-gpu-driver",
    "ikernel-gpu-engine",
    "ikernel-gpu-adapt",
    "ikernel-panel-port",
    "ikernel-ppi",
    "ikernel-realtime",
    "ikernel-log",
    "ikernel-log-only",
    "ikernel-vsync",
    "ikernel-swap-release",
    "ikernel-ram-lock",
    "ikernel-features",
    "ikernel-swap-pacing",
    "ikernel-home-grid",
    "ikernel-dynamic-island",
    "ikernel-turnip-uncompressed",
    "ikernel-refresh-source",
    "ikernel-gpu-deadline-submit",
    "ikernel-gpu-trace-draws",
    "ikernel-gpu-wide-region",
    "ikernel-native-adreno",
    "ikernel-native-adreno-apps",
    "ikernel-native-adreno-compositor",
    "ikernel-native-metal-env",
    "ikernel-scanout-ubwc",
    "ikernel-hdr",
    "ikernel-jailbreak",
    "ikernel-tweaks",
    "ikernel-carplay",
    "ikernel-carplay-display-uuid",
    "ikernel-os",
    "ikernel-panel",
    "ikernel-input",
];

impl Default for Settings {
    fn default() -> Self {
        Settings {
            given: BTreeSet::new(),
            bin: String::new(),
            root: String::new(),
            scratch: String::new(),
            program: DEFAULT_PROGRAM.to_owned(),
            gpu_host: "auto".to_owned(),
            gpu_driver: "auto".to_owned(),
            gpu_engine: GpuEngine::Reims,
            gpu_adapt: false,
            panel_port: DEFAULT_PANEL_PORT,
            ppi: DEFAULT_PPI,
            realtime: true,
            log: String::new(),
            log_only: String::new(),
            vsync: true,
            swap_release: true,
            ram_lock: true,
            features: String::new(),
            swap_pacing: true,
            home_grid: true,
            dynamic_island: true,
            turnip_uncompressed: true,
            refresh_source: RefreshSource::Kms,
            gpu_deadline_submit: true,
            gpu_trace_draws: false,
            gpu_wide_region: true,
            native_adreno: false,
            native_adreno_apps: DEFAULT_NATIVE_ADRENO_APPS.to_owned(),
            native_adreno_compositor: false,
            native_metal_env: String::new(),
            scanout_ubwc: true,
            hdr: false,
            jailbreak: false,
            tweaks: false,
            carplay: false,
            carplay_display_uuid: String::new(),
            os: GuestOsSetting::Auto,
            panel: None,
            input: InputModeSetting::Auto,
        }
    }
}

fn parse_panel_size(value: &str) -> Result<Option<(u32, u32)>, KeyError> {
    if value == "auto" {
        return Ok(None);
    }
    let Some((w, h)) = value.split_once('x') else { return Err(KeyError::Bad) };
    let (Ok(w), Ok(h)) = (w.parse::<u32>(), h.parse::<u32>()) else { return Err(KeyError::Bad) };
    if (320..=7680).contains(&w) && (240..=4320).contains(&h) {
        Ok(Some((w, h)))
    } else {
        Err(KeyError::Bad)
    }
}

fn parse_bool(value: &str) -> Result<bool, KeyError> {
    match value {
        "1" | "yes" | "true" => Ok(true),
        "0" | "no" | "false" => Ok(false),
        _ => Err(KeyError::Bad),
    }
}

fn path(value: &str) -> Result<String, KeyError> {
    if value.len() >= 512 || value.contains('\n') {
        Err(KeyError::Bad)
    } else {
        Ok(value.to_owned())
    }
}

/// Default `ikernel-root`: `<parent of image>/ikernel-root` (e.g. `/data/ikernel-root` for `/data/image`), keeping
/// writable guest state and `volume.sock` outside the read-only manifest-sealed `image/` mount.
fn default_root(image: &str) -> String {
    let trimmed = image.trim_end_matches('/');
    match std::path::Path::new(trimmed).parent().and_then(|p| p.to_str()) {
        Some(parent) if !parent.is_empty() => format!("{}/ikernel-root", parent.trim_end_matches('/')),
        _ => format!("{trimmed}/ikernel-root"),
    }
}

impl Settings {
    /// One `ikernel-*` KEY=VALUE.
    pub fn set(&mut self, key: &str, value: &str) -> Result<(), KeyError> {
        let Some(&known) = KEYS.iter().find(|k| **k == key) else { return Err(KeyError::Unknown) };
        match key {
            "ikernel-bin" => self.bin = path(value)?,
            "ikernel-root" => self.root = path(value)?,
            "ikernel-scratch" => self.scratch = path(value)?,
            "ikernel-program" => {
                if !value.starts_with('/') {
                    return Err(KeyError::Bad);
                }
                self.program = path(value)?;
            }
            "ikernel-gpu-host" => self.gpu_host = path(value)?,
            "ikernel-gpu-driver" => {
                if value.is_empty() {
                    return Err(KeyError::Bad);
                }
                self.gpu_driver = path(value)?;
            }
            "ikernel-gpu-engine" => {
                self.gpu_engine = match value {
                    "reims" => GpuEngine::Reims,
                    "nativemetal" => GpuEngine::NativeMetal,
                    _ => return Err(KeyError::Bad),
                };
            }
            "ikernel-gpu-adapt" => self.gpu_adapt = parse_bool(value)?,
            "ikernel-panel-port" => {
                // the audio link takes the next port
                self.panel_port = value.parse().ok().filter(|p| (1024..65535).contains(p)).ok_or(KeyError::Bad)?;
            }
            "ikernel-ppi" => self.ppi = value.parse().ok().filter(|p| (120..=1000).contains(p)).ok_or(KeyError::Bad)?,
            "ikernel-realtime" => self.realtime = parse_bool(value)?,
            "ikernel-log" => {
                if !value.bytes().all(|b| b.is_ascii_alphanumeric() || b == b',') || value.len() > 128 {
                    return Err(KeyError::Bad);
                }
                self.log = value.to_owned();
            }
            "ikernel-log-only" => {
                if !value.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b',') || value.len() > 128 {
                    return Err(KeyError::Bad);
                }
                self.log_only = value.to_owned();
            }
            "ikernel-vsync" => self.vsync = parse_bool(value)?,
            "ikernel-swap-release" => self.swap_release = parse_bool(value)?,
            "ikernel-ram-lock" => self.ram_lock = parse_bool(value)?,
            "ikernel-features" => {
                if !value.is_empty() && !value.split(',').all(|w| oneios_switches::IKERNEL_FEATURES.contains(&w.trim()))
                {
                    return Err(KeyError::Bad);
                }
                self.features = value.to_owned();
            }
            "ikernel-swap-pacing" => self.swap_pacing = parse_bool(value)?,
            "ikernel-home-grid" => self.home_grid = parse_bool(value)?,
            "ikernel-dynamic-island" => self.dynamic_island = parse_bool(value)?,
            "ikernel-turnip-uncompressed" => self.turnip_uncompressed = parse_bool(value)?,
            "ikernel-refresh-source" => {
                self.refresh_source = match value {
                    "kms" => RefreshSource::Kms,
                    "legacy" => RefreshSource::Legacy,
                    _ => return Err(KeyError::Bad),
                }
            }
            "ikernel-gpu-deadline-submit" => self.gpu_deadline_submit = parse_bool(value)?,
            "ikernel-gpu-trace-draws" => self.gpu_trace_draws = parse_bool(value)?,
            "ikernel-gpu-wide-region" => self.gpu_wide_region = parse_bool(value)?,
            "ikernel-native-adreno" => self.native_adreno = parse_bool(value)?,
            "ikernel-native-adreno-compositor" => self.native_adreno_compositor = parse_bool(value)?,
            "ikernel-native-adreno-apps" => {
                if !valid_native_adreno_apps(value) {
                    return Err(KeyError::Bad);
                }
                self.native_adreno_apps = value.to_owned();
            }
            "ikernel-native-metal-env" => {
                if !valid_native_metal_env(value) {
                    return Err(KeyError::Bad);
                }
                self.native_metal_env = value.to_owned();
            }
            "ikernel-hdr" => self.hdr = parse_bool(value)?,
            "ikernel-scanout-ubwc" => self.scanout_ubwc = parse_bool(value)?,
            "ikernel-jailbreak" => self.jailbreak = parse_bool(value)?,
            "ikernel-tweaks" => self.tweaks = parse_bool(value)?,
            "ikernel-carplay" => self.carplay = parse_bool(value)?,
            "ikernel-carplay-display-uuid" => {
                if value.len() > 36 || value.contains('\n') {
                    return Err(KeyError::Bad);
                }
                self.carplay_display_uuid = value.to_owned();
            }
            "ikernel-os" => {
                self.os = match value {
                    "auto" => GuestOsSetting::Auto,
                    "ios" => GuestOsSetting::Ios,
                    "macos" => GuestOsSetting::MacOs,
                    _ => return Err(KeyError::Bad),
                };
            }
            "ikernel-panel" => self.panel = parse_panel_size(value)?,
            "ikernel-input" => {
                self.input = match value {
                    "auto" => InputModeSetting::Auto,
                    "trackpad" => InputModeSetting::Trackpad,
                    "touch-mouse" => InputModeSetting::TouchMouse,
                    _ => return Err(KeyError::Bad),
                };
            }
            _ => return Err(KeyError::Unknown),
        }
        self.given.insert(known);
        Ok(())
    }

    pub fn was_set(&self, key: &str) -> bool {
        self.given.contains(key)
    }

    /// Takes each key `lower` gave that this one did not (the image set and the session config under the command
    /// line).
    pub fn merge_under(&mut self, lower: &Settings) {
        for &key in &lower.given {
            if self.given.contains(key) {
                continue;
            }
            match key {
                "ikernel-bin" => self.bin.clone_from(&lower.bin),
                "ikernel-root" => self.root.clone_from(&lower.root),
                "ikernel-scratch" => self.scratch.clone_from(&lower.scratch),
                "ikernel-program" => self.program.clone_from(&lower.program),
                "ikernel-gpu-host" => self.gpu_host.clone_from(&lower.gpu_host),
                "ikernel-gpu-driver" => self.gpu_driver.clone_from(&lower.gpu_driver),
                "ikernel-gpu-engine" => self.gpu_engine = lower.gpu_engine,
                "ikernel-gpu-adapt" => self.gpu_adapt = lower.gpu_adapt,
                "ikernel-panel-port" => self.panel_port = lower.panel_port,
                "ikernel-ppi" => self.ppi = lower.ppi,
                "ikernel-realtime" => self.realtime = lower.realtime,
                "ikernel-log" => self.log.clone_from(&lower.log),
                "ikernel-log-only" => self.log_only.clone_from(&lower.log_only),
                "ikernel-vsync" => self.vsync = lower.vsync,
                "ikernel-swap-release" => self.swap_release = lower.swap_release,
                "ikernel-ram-lock" => self.ram_lock = lower.ram_lock,
                "ikernel-features" => self.features.clone_from(&lower.features),
                "ikernel-swap-pacing" => self.swap_pacing = lower.swap_pacing,
                "ikernel-home-grid" => self.home_grid = lower.home_grid,
                "ikernel-dynamic-island" => self.dynamic_island = lower.dynamic_island,
                "ikernel-turnip-uncompressed" => self.turnip_uncompressed = lower.turnip_uncompressed,
                "ikernel-refresh-source" => self.refresh_source = lower.refresh_source,
                "ikernel-gpu-deadline-submit" => self.gpu_deadline_submit = lower.gpu_deadline_submit,
                "ikernel-gpu-trace-draws" => self.gpu_trace_draws = lower.gpu_trace_draws,
                "ikernel-gpu-wide-region" => self.gpu_wide_region = lower.gpu_wide_region,
                "ikernel-native-adreno" => self.native_adreno = lower.native_adreno,
                "ikernel-native-adreno-apps" => self.native_adreno_apps.clone_from(&lower.native_adreno_apps),
                "ikernel-native-adreno-compositor" => self.native_adreno_compositor = lower.native_adreno_compositor,
                "ikernel-native-metal-env" => self.native_metal_env.clone_from(&lower.native_metal_env),
                "ikernel-hdr" => self.hdr = lower.hdr,
                "ikernel-scanout-ubwc" => self.scanout_ubwc = lower.scanout_ubwc,
                "ikernel-jailbreak" => self.jailbreak = lower.jailbreak,
                "ikernel-tweaks" => self.tweaks = lower.tweaks,
                "ikernel-carplay" => self.carplay = lower.carplay,
                "ikernel-carplay-display-uuid" => self.carplay_display_uuid.clone_from(&lower.carplay_display_uuid),
                "ikernel-os" => self.os = lower.os,
                "ikernel-panel" => self.panel = lower.panel,
                "ikernel-input" => self.input = lower.input,
                _ => continue,
            }
            self.given.insert(key);
        }
    }

    /// Fills the paths left empty from the runtime, image and data folders. `exists` says whether a file is there
    /// (the GPU host's and GPU driver's `auto`).
    pub fn resolve(&mut self, runtime: &str, image: &str, data: &str, exists: &dyn Fn(&str) -> bool) {
        let rt = runtime.trim_end_matches('/');
        // The app stores the paths used by One UI's preflight. The switch then binds
        // the stage over /data, hiding those names (#648). Translate before guest
        // detection and socket setup, only in the switch's session layout.
        if rt == "/data/runtime" && image == "/data/image" && data == "/data/data" {
            for path in [&mut self.root, &mut self.scratch] {
                if let Some(relative) = path.strip_prefix("/data/local/tmp/oneios/") {
                    if !relative.is_empty() && !relative.split('/').any(|part| part == "..") {
                        *path = format!("/data/{relative}");
                    }
                }
            }
        }
        if self.bin.is_empty() {
            self.bin = format!("{rt}/bin/ikernel");
        }
        if self.root.is_empty() {
            self.root = default_root(image);
        }
        if self.scratch.is_empty() {
            self.scratch = if data.is_empty() {
                "/data/local/tmp/oneios-ikernel".to_owned()
            } else {
                format!("{data}/ikernel-scratch")
            };
        }
        if self.gpu_host == "auto" {
            let p = format!("{rt}/bin/ikernel-gpuhost");
            self.gpu_host = if exists(&p) { p } else { "off".to_owned() };
        }
        if self.gpu_driver == "auto" {
            // Only enable staged Mesa Turnip (`libvulkan_freedreno.so`) on Qualcomm Adreno KGSL hosts
            // (`/dev/kgsl-3d0` present). Non-Adreno Treble devices (Mali, Xclipse, PowerVR, MediaTek)
            // stay on `"off"` so `ikernel-gpuhost` uses the system vendor Vulkan ICD without `--driver`
            // or `TU_DEBUG=nocb`.
            let has_kgsl = exists("/dev/kgsl-3d0");
            let has_shim = has_kgsl
                && (self
                    .gpu_host()
                    .and_then(|p| std::path::Path::new(p).parent())
                    .map(|p| format!("{}/libidroid_vulkan.so", p.display()))
                    .is_some_and(|p| exists(&p))
                    || exists(&format!("{rt}/bin/libidroid_vulkan.so"))
                    || exists(&format!("{rt}/lib/libidroid_vulkan.so"))
                    || exists(&format!("{rt}/lib/ikernel-gpu/libidroid_vulkan.so")));
            if has_shim {
                let candidates = [format!("{rt}/lib"), format!("{rt}/lib/ikernel-gpu")];
                self.gpu_driver = candidates
                    .into_iter()
                    .find(|dir| exists(&format!("{dir}/libvulkan_freedreno.so")))
                    .unwrap_or_else(|| "off".to_owned());
            } else {
                self.gpu_driver = "off".to_owned();
            }
        }
    }

    /// Computes the panel density (PPI) reported to iOS via `--panel WxH@PPI`:
    /// - explicit `ikernel-ppi=` always wins;
    /// - Galaxy S24/S25/S26 Ultra or native `1440x3120` panels keep `DEFAULT_PPI` (505);
    /// - other panels derive PPI from DRM connector physical dimensions `physical_mm` (diagonal, clamped
    ///   to `120..=1000`), falling back to a resolution-based default when `physical_mm` is unavailable.
    pub fn effective_ppi(&self, panel: Panel, physical_mm: Option<(u32, u32)>, s24_or_ultra: bool) -> u32 {
        if self.was_set("ikernel-ppi") {
            return self.ppi;
        }
        if s24_or_ultra || (panel.width, panel.height) == (1440, 3120) {
            return DEFAULT_PPI;
        }
        if panel.width == 0 || panel.height == 0 {
            return DEFAULT_PPI;
        }
        if let Some((mm_w, mm_h)) = physical_mm.filter(|&(w, h)| w > 0 && h > 0) {
            let diag_px = f64::from(panel.width).hypot(f64::from(panel.height));
            let diag_in = f64::from(mm_w).hypot(f64::from(mm_h)) / 25.4;
            if diag_in > 0.0 {
                return (diag_px / diag_in).round().clamp(120.0, 1000.0) as u32;
            }
        }
        let short = panel.width.min(panel.height);
        if short <= 750 {
            326
        } else if short <= 1120 {
            400
        } else if short <= 1320 {
            460
        } else {
            DEFAULT_PPI
        }
    }

    /// Whether `ikernel-features` leaves a feature on: the last word on it counts, and no word is on.
    pub fn feature_on(&self, name: &str) -> bool {
        let mut words = self.features.rsplit(',').map(str::trim);
        words.find(|w| w.strip_prefix('-').unwrap_or(w) == name).is_none_or(|w| w == name)
    }

    pub fn gpu_host(&self) -> Option<&str> {
        (self.gpu_host != "off" && !self.gpu_host.is_empty() && self.gpu_host != "auto")
            .then_some(self.gpu_host.as_str())
    }

    pub fn gpu_driver(&self) -> Option<&str> {
        (self.gpu_driver != "off" && !self.gpu_driver.is_empty() && self.gpu_driver != "auto")
            .then_some(self.gpu_driver.as_str())
    }

    pub fn battery_socket(&self) -> String {
        format!("{}/battery.sock", self.scratch)
    }

    pub fn torch_socket(&self) -> String {
        format!("{}/torch.sock", self.scratch)
    }

    /// Host-served H4 Bluetooth HCI socket (`<scratch>/bt.sock`).
    pub fn bt_socket(&self) -> String {
        format!("{}/bt.sock", self.scratch)
    }

    /// Host-served brightness & ALS socket (`<scratch>/brightness.sock`).
    pub fn brightness_socket(&self) -> String {
        format!("{}/brightness.sock", self.scratch)
    }

    /// Host-served GNSS/GPS HAL socket (`<scratch>/gnss.sock`).
    pub fn gnss_socket(&self) -> String {
        format!("{}/gnss.sock", self.scratch)
    }

    /// Host-served Cellular Baseband QMUX/QRTR socket (`<scratch>/baseband.sock`).
    pub fn baseband_socket(&self) -> String {
        format!("{}/baseband.sock", self.scratch)
    }

    /// Host-served VideoToolbox paravirtualization codec socket (`<scratch>/codec.sock`).
    pub fn codec_socket(&self) -> String {
        format!("{}/codec.sock", self.scratch)
    }

    /// Host-served experimental CarPlay session/LAN relay socket (`<scratch>/carplay.sock`).
    pub fn carplay_socket(&self) -> String {
        format!("{}/carplay.sock", self.scratch)
    }

    /// Host-served experimental CarPlay hardware AVC encoder socket (`<scratch>/avc.sock`).
    pub fn avc_socket(&self) -> String {
        format!("{}/avc.sock", self.scratch)
    }

    /// Host-updated thermal pressure level file (`<scratch>/thermal.level`).
    pub fn thermal_level_file(&self) -> String {
        format!("{}/thermal.level", self.scratch)
    }

    /// Where ikernel serves the volume link: `volume.sock` beside the root.
    pub fn volume_socket(&self) -> String {
        let parent = std::path::Path::new(&self.root).parent().map_or_else(|| ".".into(), |p| p.display().to_string());
        format!("{parent}/volume.sock")
    }

    /// Where xnuhost serves the haptic waveform link (`/dev/idroid-haptic`): `haptic.sock` beside the root.
    pub fn haptic_socket(&self) -> String {
        let parent = std::path::Path::new(&self.root).parent().map_or_else(|| ".".into(), |p| p.display().to_string());
        format!("{parent}/haptic.sock")
    }

    /// Where xnuhost serves the camera stream link (`/dev/idroid-camera*-stream`): `camera.sock` beside the root.
    pub fn camera_socket(&self) -> String {
        let parent = std::path::Path::new(&self.root).parent().map_or_else(|| ".".into(), |p| p.display().to_string());
        format!("{parent}/camera.sock")
    }
}

/// The panel as xnuhost drives it: what ikernel tells iOS.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Panel {
    pub width: u32,
    pub height: u32,
    pub hz: u32,
}

/// ikernel's command line (the C reference's options, which the Rust port keeps): no RAM size, no CPU set, no GPU
/// level; the guest's processes take what they use.
pub fn argv(s: &Settings, panel: Panel, adreno: bool) -> Vec<String> {
    argv_for_guest_display_with_engine(s, panel, s.ppi, GuestOs::Ios, 0, "", 3, GpuEngine::Reims, adreno)
}

pub fn argv_for_display(s: &Settings, panel: Panel, profile: &str, scale: u32) -> Vec<String> {
    argv_for_guest_display_with_engine(s, panel, s.ppi, GuestOs::Ios, 0, profile, scale, GpuEngine::Reims, true)
}

/// Guest-OS-aware `ikernel` command line: preserves the exact iOS invocation for [`GuestOs::Ios`], and for
/// [`GuestOs::MacOs`] passes `--panel WxH@PPI`, `--touch-rotate DEG` (when non-zero), macOS `--guest-env` rendering
/// flags, and omits iOS-only sockets (`torch`, `gnss`, `baseband`, `carplay`, `avc`) and jailbreak switches.
pub fn argv_for_guest(s: &Settings, panel: Panel, ppi: u32, guest_os: GuestOs, touch_rotate: u32) -> Vec<String> {
    argv_for_guest_display_with_engine(s, panel, ppi, guest_os, touch_rotate, "", 3, GpuEngine::Reims, true)
}

pub fn argv_for_guest_display(
    s: &Settings,
    panel: Panel,
    ppi: u32,
    guest_os: GuestOs,
    touch_rotate: u32,
    profile: &str,
    scale: u32,
) -> Vec<String> {
    argv_for_guest_display_with_engine(s, panel, ppi, guest_os, touch_rotate, profile, scale, GpuEngine::Reims, true)
}

/// Guest-OS- and GPU-engine-aware `ikernel` command line:
/// - [`GpuEngine::Reims`]: passes `--gpu @oneios-ikernel-gpu` when a GPU host is active (default).
/// - [`GpuEngine::NativeMetal`]: passes `--gpu-engine nativemetal` (direct KGSL `NativeAdrenoMetalV2`, no Reims host).
pub fn argv_for_guest_with_engine(
    s: &Settings,
    panel: Panel,
    ppi: u32,
    guest_os: GuestOs,
    touch_rotate: u32,
    gpu_engine: GpuEngine,
    adreno: bool,
) -> Vec<String> {
    argv_for_guest_display_with_engine(s, panel, ppi, guest_os, touch_rotate, "", 3, gpu_engine, adreno)
}

/// `full_gpu` false (Mali / non-Adreno non-Xclipse): backboardd stays off the GPU host (`--gpu-not backboardd`).
#[allow(clippy::too_many_arguments)]
pub fn argv_for_guest_display_with_engine(
    s: &Settings,
    panel: Panel,
    ppi: u32,
    guest_os: GuestOs,
    touch_rotate: u32,
    profile: &str,
    scale: u32,
    gpu_engine: GpuEngine,
    full_gpu: bool,
) -> Vec<String> {
    argv_for_guest_display_with_engine_and_balanced(
        s,
        panel,
        ppi,
        guest_os,
        touch_rotate,
        profile,
        scale,
        gpu_engine,
        full_gpu,
        false,
    )
}

/// Like [`argv_for_guest_display_with_engine`], with the balanced layout requested by the S25 Ultra
/// profile or an explicit display-resolution setting. The physical panel geometry stays independent.
#[allow(clippy::too_many_arguments)]
pub fn argv_for_guest_display_with_engine_and_balanced(
    s: &Settings,
    panel: Panel,
    ppi: u32,
    guest_os: GuestOs,
    touch_rotate: u32,
    profile: &str,
    scale: u32,
    gpu_engine: GpuEngine,
    full_gpu: bool,
    balanced_display: bool,
) -> Vec<String> {
    let mut a = vec![
        s.bin.clone(),
        "--root".into(),
        s.root.clone(),
        "--scratch".into(),
        s.scratch.clone(),
        "--panel-port".into(),
        s.panel_port.to_string(),
        "--panel".into(),
        format!("{}x{}@{}", panel.width, panel.height, ppi),
        "--refresh".into(),
        panel.hz.to_string(),
        "--battery-socket".into(),
        s.battery_socket(),
    ];
    match guest_os {
        GuestOs::Ios => {
            a.extend([
                "--torch-socket".into(),
                s.torch_socket(),
                "--bt-socket".into(),
                s.bt_socket(),
                "--brightness-socket".into(),
                s.brightness_socket(),
                "--gnss-socket".into(),
                s.gnss_socket(),
                "--baseband-socket".into(),
                s.baseband_socket(),
                "--codec-socket".into(),
                s.codec_socket(),
            ]);
            if s.carplay {
                a.push("--carplay-socket".into());
                a.push(s.carplay_socket());
                a.push("--avc-socket".into());
                a.push(s.avc_socket());
            }
            if s.jailbreak {
                a.push("--jailbreak".into());
                if s.tweaks {
                    a.push("--tweaks".into());
                }
            }
        }
        GuestOs::MacOs => {
            a.extend([
                "--bt-socket".into(),
                s.bt_socket(),
                "--brightness-socket".into(),
                s.brightness_socket(),
                "--codec-socket".into(),
                s.codec_socket(),
            ]);
            if touch_rotate != 0 {
                a.push("--touch-rotate".into());
                a.push(touch_rotate.to_string());
            }
            for &kv in MACOS_GUEST_ENV {
                a.push("--guest-env".into());
                a.push(kv.into());
            }
        }
    }
    match gpu_engine {
        GpuEngine::NativeMetal => {
            a.push("--gpu-engine".into());
            a.push("nativemetal".into());
            a.push("--guest-env".into());
            a.push("NATIVE_ADRENO_METAL_FORCE_PUBLISH=1".into());
        }
        GpuEngine::Reims => {
            if s.gpu_host().is_some() {
                a.push("--gpu".into());
                a.push(GPU_SOCKET.into());
                // Mali / non-full-floor GPU: the GPU draws for the apps alone, the window server composites on the CPU.
                if !full_gpu {
                    a.push("--gpu-not".into());
                    a.push("backboardd".into());
                }
            }
        }
    }
    if !s.log.is_empty() {
        a.push("--log".into());
        a.push(s.log.clone());
    }
    if !s.native_metal_env.is_empty() {
        for entry in s.native_metal_env.split(',') {
            a.push("--guest-env".into());
            a.push(entry.to_owned());
        }
    }
    for kv in [default_panel_ubwc(s), default_ca_triple_buffer(s)].into_iter().flatten() {
        a.push("--guest-env".into());
        a.push(kv.into());
    }
    if !s.log_only.is_empty() {
        a.push("--only".into());
        a.push(s.log_only.clone());
    }
    // --panel sets physical pixels and PPI only. Pass --phone-display only when a scaled layout is required:
    // - Xiaomi Mi A3's native 2x iDroid layout (720x1560@2), or
    // - S25 Ultra auto or an explicit display-resolution=balanced override.
    // Native panels such as Galaxy S24 Ultra (1440x3120@3, 480x1040 pt) must NOT be overridden to 1179x2556@3.
    if guest_os == GuestOs::Ios {
        if profile == "xiaomi-mi-a3" && (panel.width, panel.height, scale) == (720, 1560, 2) {
            a.push("--phone-display".into());
            a.push(format!("{}x{}@{scale}", panel.width, panel.height));
        } else if balanced_display {
            a.push("--phone-display".into());
            a.push(if scale == 2 { "1179x2556@2" } else { "1179x2556@3" }.into());
        }
    }
    a.push(s.program.clone());
    a
}

/// What iOS gets in this mode, resolved from the config: the line `ikernel: cpus=8 ram=all gpu=uncapped ...` and the
/// facts the session acts on. Nothing here can cap: the fields say there is no cap.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Resources {
    /// Online CPUs, all of them iOS's (no cpuset, no affinity, no uclamp.max).
    pub cpus: usize,
    /// No guest RAM block: iOS's processes allocate like any Linux process.
    pub ram_block: Option<u64>,
    /// No memory.max of ours on the ikernel processes.
    pub memory_max: Option<u64>,
    /// No lock, no prefault, no task trim, no pressure valve.
    pub ram_lock: bool,
    /// No GPU level caps (gpu-down, budgets, devfreq limits) of ours.
    pub gpu_capped: bool,
    /// No `clocks-top` / CPU frequency ceilings of ours.
    pub cpu_freq_capped: bool,
    /// The OneOS return path's reserve, which the switch keeps (MiB; ram-session-reserve).
    pub return_reserve_mib: u64,
    pub realtime: bool,
}

impl Resources {
    pub fn of(s: &Settings, cpus: usize, return_reserve_bytes: u64) -> Resources {
        Resources {
            cpus,
            ram_block: None,
            memory_max: None,
            ram_lock: false,
            gpu_capped: false,
            cpu_freq_capped: false,
            return_reserve_mib: return_reserve_bytes >> 20,
            realtime: s.realtime,
        }
    }

    pub fn line(&self) -> String {
        format!(
            "ikernel: cpus={} ram=all gpu=uncapped cpufreq=uncapped memory.max=none lock=off return-reserve={}MiB realtime={}",
            self.cpus,
            self.return_reserve_mib,
            if self.realtime { "on" } else { "off" }
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_adreno_apps_are_checked_and_merged() {
        let mut s = Settings::default();
        assert_eq!(
            s.native_adreno_apps, "Calculator,MercuryPosterExtension",
            "the trial keeps Calculator and the wallpaper unless told otherwise"
        );
        for bad in ["", ",", "Calculator,", "A b", "../x", "backboardd", "Notes,Notes", "a,b,c,d,e,f,g,h,i"] {
            assert_eq!(s.set("ikernel-native-adreno-apps", bad), Err(KeyError::Bad), "{bad:?}");
        }
        assert_eq!(s, Settings::default(), "a refused value changes nothing");
        let most = (0..MAX_NATIVE_ADRENO_APPS).map(|i| format!("A{i}")).collect::<Vec<_>>().join(",");
        assert!(valid_native_adreno_apps(&most));
        assert!(valid_native_adreno_apps("*"), "every app");
        for bad in ["*,Calculator", "Calculator,*", "**"] {
            assert!(!valid_native_adreno_apps(bad), "{bad:?}");
        }
        let mut lower = Settings::default();
        lower.set("ikernel-native-adreno-apps", "Calculator,MobileNotes").unwrap();
        s.merge_under(&lower);
        assert_eq!(s.native_adreno_apps, "Calculator,MobileNotes");
        assert!(!s.native_adreno_compositor, "backboardd stays on Reims unless asked");
        lower.set("ikernel-native-adreno-compositor", "1").unwrap();
        s.merge_under(&lower);
        assert!(s.native_adreno_compositor);
    }

    #[test]
    fn the_v2_compositor_gets_the_compressed_framebuffer_unless_turned_off() {
        let panel = Panel { width: 1600, height: 2560, hz: 120 };
        let on = |s: &Settings| argv(s, panel, true).windows(2).any(|w| w == ["--guest-env", PANEL_UBWC_ON]);
        let mut s = Settings { program: DEFAULT_PROGRAM.to_owned(), ..Default::default() };
        assert!(!on(&s), "not without NativeAdreno");
        s.set("ikernel-native-adreno", "1").unwrap();
        assert!(!on(&s), "apps alone: backboardd is not on V2");
        s.set("ikernel-native-adreno-compositor", "1").unwrap();
        assert!(on(&s), "on by default with the V2 compositor");
        assert_eq!(argv(&s, panel, true).last().map(String::as_str), Some(DEFAULT_PROGRAM), "the program stays last");
        s.set("ikernel-native-metal-env", "NM_V2_PANEL_UBWC=0").unwrap();
        assert!(!on(&s), "the off switch");
        assert!(argv(&s, panel, true).windows(2).any(|w| w == ["--guest-env", "NM_V2_PANEL_UBWC=0"]));
        s.set("ikernel-native-metal-env", "CA_VIBRANT_CLAMP_LIMIT=1").unwrap();
        assert!(on(&s), "other entries keep it on");
    }

    #[test]
    fn the_v2_compositor_gets_triple_buffering_unless_turned_off() {
        let panel = Panel { width: 1600, height: 2560, hz: 120 };
        let on = |s: &Settings| argv(s, panel, true).windows(2).any(|w| w == ["--guest-env", CA_TRIPLE_BUFFER_ON]);
        let mut s = Settings { program: DEFAULT_PROGRAM.to_owned(), ..Default::default() };
        assert!(!on(&s), "not without NativeAdreno");
        s.set("ikernel-native-adreno", "1").unwrap();
        assert!(!on(&s), "apps alone: backboardd is not on V2");
        s.set("ikernel-native-adreno-compositor", "1").unwrap();
        assert!(on(&s), "on by default with the V2 compositor");
        assert!(argv(&s, panel, true).windows(2).any(|w| w == ["--guest-env", PANEL_UBWC_ON]), "beside the UBWC one");
        assert_eq!(argv(&s, panel, true).last().map(String::as_str), Some(DEFAULT_PROGRAM), "the program stays last");
        s.set("ikernel-native-metal-env", "NM_V2_CA_TRIPLE_BUFFER=0").unwrap();
        assert!(!on(&s), "the off switch");
        assert!(argv(&s, panel, true).windows(2).any(|w| w == ["--guest-env", "NM_V2_CA_TRIPLE_BUFFER=0"]));
        assert!(argv(&s, panel, true).windows(2).any(|w| w == ["--guest-env", PANEL_UBWC_ON]), "UBWC stays on");
        s.set("ikernel-native-metal-env", "NM_V2_PANEL_UBWC=0").unwrap();
        assert!(on(&s), "turning UBWC off keeps triple buffering");
    }

    #[test]
    fn native_metal_env_is_checked_and_given_as_guest_env() {
        let mut s = Settings::default();
        for bad in [
            "DYLD_INSERT_LIBRARIES=/x",
            "NM_=1",
            "CA_=1",
            "RB_DISABLE_GPU=1",
            "nm_x=1",
            "NM_X",
            "NM_X=",
            "NM_X=a b",
            "NM_X=a=b",
            "NM_X=1,NM_X=0",
            "NM_X=1,",
            "NM_A=1,NM_B=1,NM_C=1,NM_D=1,NM_E=1,NM_F=1,NM_G=1,NM_H=1,NM_I=1",
        ] {
            assert_eq!(s.set("ikernel-native-metal-env", bad), Err(KeyError::Bad), "{bad:?}");
        }
        assert_eq!(s, Settings::default(), "a refused value changes nothing");
        s.set("ikernel-native-metal-env", "NATIVE_METAL_PREFER_SYSMEM_1X=1,NM_V2_GL_ASYNC_COMMIT=0").unwrap();
        s.program = DEFAULT_PROGRAM.to_owned();
        let panel = Panel { width: 1600, height: 2560, hz: 120 };
        let a = argv(&s, panel, true);
        let at = a.iter().position(|x| x == "--guest-env").expect("the entries are given");
        assert_eq!(
            &a[at..at + 4],
            ["--guest-env", "NATIVE_METAL_PREFER_SYSMEM_1X=1", "--guest-env", "NM_V2_GL_ASYNC_COMMIT=0"]
        );
        assert_eq!(a.last().map(String::as_str), Some(DEFAULT_PROGRAM), "the program stays last");
        let mut upper = Settings::default();
        upper.merge_under(&s);
        assert_eq!(upper.native_metal_env, s.native_metal_env);
        s.set("ikernel-native-metal-env", "CA_DISABLE_BACKDROP_COMPUTE=1,CA_VIBRANT_CLAMP_LIMIT=1").unwrap();
        assert!(
            argv(&s, panel, true).windows(2).any(|w| w == ["--guest-env", "CA_VIBRANT_CLAMP_LIMIT=1"]),
            "CoreAnimation switches pass"
        );
        s.set("ikernel-native-metal-env", "").unwrap();
        assert!(!argv(&s, panel, true).iter().any(|x| x == "--guest-env"), "empty gives none");
    }

    #[test]
    fn keys_values_and_merge() {
        let mut s = Settings::default();
        assert_eq!(s.set("ikernel-nope", "1"), Err(KeyError::Unknown));
        assert_eq!(s.set("ikernel-panel-port", "80"), Err(KeyError::Bad));
        assert_eq!(s.set("ikernel-panel-port", "65535"), Err(KeyError::Bad));
        assert_eq!(s.set("ikernel-program", "sbin/launchd"), Err(KeyError::Bad));
        assert_eq!(s.set("ikernel-realtime", "maybe"), Err(KeyError::Bad));
        assert_eq!(s.set("ikernel-log", "trap;rm"), Err(KeyError::Bad));
        assert_eq!(s.set("ikernel-gpu-driver", ""), Err(KeyError::Bad));
        assert_eq!(s, Settings::default(), "a refused value changes nothing");
        s.set("ikernel-panel-port", "28000").unwrap();
        s.set("ikernel-realtime", "0").unwrap();
        s.set("ikernel-gpu-driver", "off").unwrap();
        let mut lower = Settings::default();
        lower.set("ikernel-panel-port", "29000").unwrap();
        lower.set("ikernel-root", "/x/root").unwrap();
        lower.set("ikernel-gpu-driver", "/lower/driver").unwrap();
        s.merge_under(&lower);
        assert_eq!(s.panel_port, 28000, "the higher layer wins");
        assert_eq!(s.root, "/x/root", "the lower layer fills what the higher did not give");
        assert!(!s.realtime);
        assert_eq!(s.gpu_driver, "off", "the higher layer's gpu-driver override wins");
    }

    #[test]
    fn gpu_driver_auto_detection_and_overrides() {
        // Default <runtime>/lib/libvulkan_freedreno.so + <runtime>/bin/libidroid_vulkan.so on KGSL Adreno host.
        let mut s = Settings::default();
        s.resolve("/rt", "/img", "/data", &|p| {
            matches!(
                p,
                "/dev/kgsl-3d0"
                    | "/rt/bin/ikernel-gpuhost"
                    | "/rt/bin/libidroid_vulkan.so"
                    | "/rt/lib/libvulkan_freedreno.so"
            )
        });
        assert_eq!(s.gpu_driver(), Some("/rt/lib"));

        // Non-Adreno Treble host (no /dev/kgsl-3d0): stays "off" even when Turnip + shim are staged.
        let mut non_adreno = Settings::default();
        non_adreno.resolve("/rt", "/img", "/data", &|p| {
            matches!(p, "/rt/bin/ikernel-gpuhost" | "/rt/bin/libidroid_vulkan.so" | "/rt/lib/libvulkan_freedreno.so")
        });
        assert_eq!(non_adreno.gpu_driver(), None);

        // Alternate <runtime>/lib/ikernel-gpu/libvulkan_freedreno.so + <runtime>/lib/libidroid_vulkan.so on KGSL.
        let mut alt = Settings::default();
        alt.resolve("/rt/", "/img", "/data", &|p| {
            matches!(
                p,
                "/dev/kgsl-3d0"
                    | "/rt/bin/ikernel-gpuhost"
                    | "/rt/lib/libidroid_vulkan.so"
                    | "/rt/lib/ikernel-gpu/libvulkan_freedreno.so"
            )
        });
        assert_eq!(alt.gpu_driver(), Some("/rt/lib/ikernel-gpu"));

        let mut nested = Settings::default();
        nested.resolve("/rt", "/img", "/data", &|p| {
            matches!(
                p,
                "/dev/kgsl-3d0"
                    | "/rt/bin/ikernel-gpuhost"
                    | "/rt/lib/ikernel-gpu/libidroid_vulkan.so"
                    | "/rt/lib/ikernel-gpu/libvulkan_freedreno.so"
            )
        });
        assert_eq!(nested.gpu_driver(), Some("/rt/lib/ikernel-gpu"));

        // Missing shim disables auto driver even when Turnip and KGSL are present.
        let mut no_shim = Settings::default();
        no_shim.resolve("/rt", "/img", "/data", &|p| {
            matches!(p, "/dev/kgsl-3d0" | "/rt/bin/ikernel-gpuhost" | "/rt/lib/libvulkan_freedreno.so")
        });
        assert_eq!(no_shim.gpu_driver(), None);

        // Missing Turnip disables auto driver even when shim and KGSL are present.
        let mut no_turnip = Settings::default();
        no_turnip.resolve("/rt", "/img", "/data", &|p| {
            matches!(p, "/dev/kgsl-3d0" | "/rt/bin/ikernel-gpuhost" | "/rt/bin/libidroid_vulkan.so")
        });
        assert_eq!(no_turnip.gpu_driver(), None);

        // Explicit off override suppresses auto-detection even when both libraries and KGSL exist.
        let mut off = Settings::default();
        off.set("ikernel-gpu-driver", "off").unwrap();
        off.resolve("/rt", "/img", "/data", &|_| true);
        assert_eq!(off.gpu_driver(), None);

        // Explicit directory override is preserved verbatim even without KGSL.
        let mut custom = Settings::default();
        custom.set("ikernel-gpu-driver", "/vendor/turnip").unwrap();
        custom.resolve("/rt", "/img", "/data", &|_| false);
        assert_eq!(custom.gpu_driver(), Some("/vendor/turnip"));
    }

    #[test]
    fn without_adreno_the_window_server_stays_on_the_cpu() {
        let mut s = Settings::default();
        s.resolve("/rt", "/data/image", "/data", &|p| p == "/rt/bin/ikernel-gpuhost");
        let panel = || Panel { width: 1440, height: 3120, hz: 120 };
        let with = argv(&s, panel(), true).join(" ");
        let without = argv(&s, panel(), false).join(" ");
        assert!(!with.contains("--gpu-not"));
        assert!(without.contains("--gpu @oneios-ikernel-gpu --gpu-not backboardd"));
    }

    #[test]
    fn effective_ppi_preserves_ultra_and_scales_treble_panels() {
        let s = Settings::default();
        // S24/Ultra or 1440x3120 always keeps DEFAULT_PPI (505).
        assert_eq!(s.effective_ppi(Panel { width: 1440, height: 3120, hz: 120 }, Some((70, 150)), true), DEFAULT_PPI);
        assert_eq!(s.effective_ppi(Panel { width: 1440, height: 3120, hz: 120 }, Some((70, 150)), false), DEFAULT_PPI);
        assert_eq!(s.effective_ppi(Panel { width: 1080, height: 2400, hz: 120 }, Some((68, 152)), true), DEFAULT_PPI);

        // Explicit ikernel-ppi override always wins.
        let mut explicit = Settings::default();
        explicit.set("ikernel-ppi", "420").unwrap();
        assert_eq!(explicit.effective_ppi(Panel { width: 1440, height: 3120, hz: 120 }, Some((72, 157)), true), 420);

        // Physical mm computes diagonal PPI clamped to 120..=1000.
        assert_eq!(s.effective_ppi(Panel { width: 1080, height: 2424, hz: 120 }, Some((66, 148)), false), 416);
        assert_eq!(s.effective_ppi(Panel { width: 1080, height: 2400, hz: 120 }, Some((1, 1)), false), 1000);
        assert_eq!(s.effective_ppi(Panel { width: 720, height: 1560, hz: 60 }, Some((500, 1000)), false), 120);

        // Missing or zero physical mm falls back by resolution tier.
        assert_eq!(s.effective_ppi(Panel { width: 720, height: 1560, hz: 60 }, None, false), 326);
        assert_eq!(s.effective_ppi(Panel { width: 1080, height: 2400, hz: 120 }, None, false), 400);
        assert_eq!(s.effective_ppi(Panel { width: 1220, height: 2712, hz: 120 }, Some((0, 0)), false), 460);
        assert_eq!(s.effective_ppi(Panel { width: 1440, height: 3200, hz: 120 }, None, false), DEFAULT_PPI);
    }

    #[test]
    fn macos_switch_uses_the_preflight_root_and_scratch_inside_the_bind_mount() {
        let mut app = Settings::default();
        app.set("ikernel-root", "/data/local/tmp/oneios/ikernel-macos-root").unwrap();
        app.set("ikernel-scratch", "/data/local/tmp/oneios/ikernel-macos-scratch").unwrap();
        let mut session = app.clone();
        session.resolve("/data/runtime", "/data/image", "/data/data", &|_| false);
        let args = argv_for_guest(&session, Panel { width: 2560, height: 1182, hz: 60 }, 416, GuestOs::MacOs, 270);
        assert!(args.windows(2).any(|w| w == ["--root", "/data/ikernel-macos-root"]));
        assert!(args.windows(2).any(|w| w == ["--scratch", "/data/ikernel-macos-scratch"]));
        assert!(args.iter().any(|arg| arg == "/data/ikernel-macos-scratch/battery.sock"));
        assert!(!args.iter().any(|arg| arg.contains("/data/local/tmp/oneios/")));

        app.resolve("/data/local/tmp/oneios/runtime", "/data/local/tmp/oneios/image", "/data/data", &|_| false);
        assert_eq!(app.root, "/data/local/tmp/oneios/ikernel-macos-root");
        assert_eq!(app.scratch, "/data/local/tmp/oneios/ikernel-macos-scratch");
        for root in ["/data/ikernel-macos-root", "/data/local/tmp/oneios-other/root", "/data/local/tmp/oneios/../root"]
        {
            session.set("ikernel-root", root).unwrap();
            session.resolve("/data/runtime", "/data/image", "/data/data", &|_| false);
            assert_eq!(session.root, root);
        }
    }

    #[test]
    fn resolve_and_command_line() {
        let mut s = Settings::default();
        s.resolve("/rt", "/data/image", "/data", &|p| p == "/rt/bin/ikernel-gpuhost");
        assert_eq!(s.bin, "/rt/bin/ikernel");
        assert_eq!(s.root, "/data/ikernel-root");
        assert_eq!(s.scratch, "/data/ikernel-scratch");
        assert_eq!(s.gpu_host(), Some("/rt/bin/ikernel-gpuhost"));
        assert_eq!(s.volume_socket(), "/data/volume.sock");
        let a = argv(&s, Panel { width: 1440, height: 3120, hz: 120 }, true);
        let line = a.join(" ");
        assert_eq!(
            line,
            "/rt/bin/ikernel --root /data/ikernel-root --scratch /data/ikernel-scratch --panel-port 27042 \
             --panel 1440x3120@505 --refresh 120 --battery-socket /data/ikernel-scratch/battery.sock \
             --torch-socket /data/ikernel-scratch/torch.sock --bt-socket /data/ikernel-scratch/bt.sock \
             --brightness-socket /data/ikernel-scratch/brightness.sock --gnss-socket /data/ikernel-scratch/gnss.sock \
             --baseband-socket /data/ikernel-scratch/baseband.sock \
             --codec-socket /data/ikernel-scratch/codec.sock \
             --gpu @oneios-ikernel-gpu /sbin/launchd"
        );
        // S24 Ultra default keeps native 1440x3120@3 without forcing --phone-display 1179x2556@3 (issue #563).
        assert!(!a.iter().any(|arg| arg == "--phone-display"));
        // Explicit display-resolution=balanced opts into 1179x2556@3.
        let balanced = argv_for_guest_display_with_engine_and_balanced(
            &s,
            Panel { width: 1440, height: 3120, hz: 120 },
            505,
            GuestOs::Ios,
            0,
            "galaxy-s24-ultra",
            3,
            GpuEngine::Reims,
            true,
            true,
        );
        assert!(balanced.windows(2).any(|w| w == ["--phone-display", "1179x2556@3"]));
        assert_eq!(balanced.iter().filter(|arg| arg.as_str() == "--phone-display").count(), 1);
        let scaled = argv_for_guest_display_with_engine_and_balanced(
            &s,
            Panel { width: 1440, height: 3120, hz: 60 },
            505,
            GuestOs::Ios,
            0,
            "galaxy-s25-ultra",
            2,
            GpuEngine::Reims,
            true,
            true,
        );
        assert!(scaled.windows(2).any(|w| w == ["--phone-display", "1179x2556@2"]));
        // Mi A3 emits --phone-display exactly once (720x1560@2), never duplicated.
        let mi_a3 = argv_for_display(&s, Panel { width: 720, height: 1560, hz: 60 }, "xiaomi-mi-a3", 2);
        assert_eq!(mi_a3.iter().filter(|arg| arg.as_str() == "--phone-display").count(), 1);
        assert!(mi_a3.windows(2).any(|w| w == ["--phone-display", "720x1560@2"]));
        for cap in ["--ram", "--cpus", "--memory", "--gpu-level", "mlock", "taskset"] {
            assert!(!line.contains(cap), "no cap of ours on the command line: {cap}");
        }
        // Trailing slash on `image` still resolves to `<parent>/ikernel-root`.
        assert_eq!(default_root("/data/image/"), "/data/ikernel-root");
        assert_eq!(default_root("image"), "image/ikernel-root");
        let mut off = Settings::default();
        off.resolve("/rt", "/data/image", "", &|_| false);
        assert_eq!(off.gpu_host(), None);
        assert!(!argv(&off, Panel { width: 1, height: 1, hz: 60 }, true).iter().any(|a| a == "--gpu"));
    }

    #[test]
    fn resources_never_cap() {
        let r = Resources::of(&Settings::default(), 8, 512 << 20);
        assert_eq!(r.cpus, 8);
        assert_eq!(
            (r.ram_block, r.memory_max, r.ram_lock, r.gpu_capped, r.cpu_freq_capped),
            (None, None, false, false, false)
        );
        assert_eq!(
            r.line(),
            "ikernel: cpus=8 ram=all gpu=uncapped cpufreq=uncapped memory.max=none lock=off return-reserve=512MiB realtime=on"
        );
    }

    #[test]
    fn gpu_engine_defaults_to_reims_and_gates_nativemetal_on_supported_adreno() {
        // Default is always Reims.
        let mut s = Settings::default();
        assert_eq!(s.gpu_engine, GpuEngine::Reims);
        assert_eq!(s.set("ikernel-gpu-engine", "invalid"), Err(KeyError::Bad));
        assert_eq!(s.gpu_engine, GpuEngine::Reims);
        s.set("ikernel-gpu-engine", "nativemetal").unwrap();
        assert_eq!(s.gpu_engine, GpuEngine::NativeMetal);

        // Merge precedence: higher layer wins over lower layer.
        let mut lower = Settings::default();
        lower.set("ikernel-gpu-engine", "reims").unwrap();
        s.merge_under(&lower);
        assert_eq!(s.gpu_engine, GpuEngine::NativeMetal);

        // Reims requested -> stays Reims without probing.
        let reims = resolve_gpu_engine(GpuEngine::Reims, Err("no kgsl".into()), "SM8650", "pineapple", false);
        assert_eq!(reims.engine, GpuEngine::Reims);
        assert!(reims.fallback_reason.is_none());

        // Adreno 740 (SM8550) and Adreno 750 (SM8650) with bundle -> NativeMetal.
        let a740 = resolve_gpu_engine(GpuEngine::NativeMetal, Ok(0x4305_0A00), "SM8550", "kalama", true);
        assert_eq!(a740.engine, GpuEngine::NativeMetal);
        assert_eq!(a740.chip_id, Some(ADRENO740_CHIP_ID));
        assert_eq!(a740.gpu_label, Some("Adreno 740"));
        assert!(a740.fallback_reason.is_none());

        let a750 = resolve_gpu_engine(GpuEngine::NativeMetal, Ok(0x4305_1401), "SM8650", "pineapple", true);
        assert_eq!(a750.engine, GpuEngine::NativeMetal);
        assert_eq!(a750.chip_id, Some(ADRENO750_CHIP_ID));
        assert_eq!(a750.gpu_label, Some("Adreno 750"));
        assert!(a750.fallback_reason.is_none());

        // Supported GPU but missing bundle -> falls back to Reims with clear reason.
        let no_bundle = resolve_gpu_engine(GpuEngine::NativeMetal, Ok(0x4305_1401), "SM8650", "pineapple", false);
        assert_eq!(no_bundle.engine, GpuEngine::Reims);
        assert!(no_bundle.fallback_reason.as_deref().is_some_and(|r| r.contains("not installed")));

        // Unsupported GPU (Adreno 830 / SM8750, Adreno 840 / SM8850, Adreno 730) -> falls back to Reims.
        for bad_chip in [0x4405_0001u32, 0x4405_0A01, 0x0703_0001, 0x0601_0000] {
            let res = resolve_gpu_engine(GpuEngine::NativeMetal, Ok(bad_chip), "SM8750", "sun", true);
            assert_eq!(res.engine, GpuEngine::Reims, "chip 0x{bad_chip:08x} must fall back");
            assert!(res.fallback_reason.as_deref().is_some_and(|r| r.contains("unsupported KGSL chip_id")));
        }

        // Missing /dev/kgsl-3d0 (e.g. Exynos Xclipse) -> falls back to Reims with SoC hint.
        let exynos = resolve_gpu_engine(
            GpuEngine::NativeMetal,
            Err("open /dev/kgsl-3d0: ENOENT".into()),
            "s5e9945",
            "erd9945",
            true,
        );
        assert_eq!(exynos.engine, GpuEngine::Reims);
        assert!(exynos.fallback_reason.as_deref().is_some_and(|r| r.contains("not SM8550/SM8650")));

        // argv_for_guest_with_engine switches cleanly between --gpu and --gpu-engine nativemetal.
        s.resolve("/rt", "/data/image", "/data", &|p| p == "/rt/bin/ikernel-gpuhost");
        let nm_argv = argv_for_guest_with_engine(
            &s,
            Panel { width: 1440, height: 3120, hz: 120 },
            505,
            GuestOs::Ios,
            0,
            GpuEngine::NativeMetal,
            true,
        );
        assert!(!nm_argv.iter().any(|a| a == "--gpu"));
        assert!(nm_argv.windows(2).any(|w| w == ["--gpu-engine", "nativemetal"]));
        assert!(nm_argv.windows(2).any(|w| w == ["--guest-env", "NATIVE_ADRENO_METAL_FORCE_PUBLISH=1"]));
    }

    #[test]
    fn rollback_120fps_switches_validation_and_merge() {
        let mut s = Settings::default();
        assert!(s.vsync);
        assert!(s.swap_release);
        assert!(s.ram_lock);
        assert!(s.swap_pacing);
        assert!(s.home_grid);
        assert_eq!(s.refresh_source, RefreshSource::Kms);
        assert!(s.gpu_deadline_submit);
        assert!(s.gpu_wide_region);
        assert_eq!(s.set("ikernel-gpu-wide-region", "2"), Err(KeyError::Bad));
        assert!(s.scanout_ubwc);
        assert!(!s.hdr);
        assert!(!s.gpu_adapt);
        assert_eq!(s.set("ikernel-hdr", "auto"), Err(KeyError::Bad));
        assert_eq!(s.set("ikernel-gpu-adapt", "maybe"), Err(KeyError::Bad));

        // Invalid values are rejected without mutating defaults.
        assert_eq!(s.set("ikernel-vsync", "2"), Err(KeyError::Bad));
        assert_eq!(s.set("ikernel-swap-release", "maybe"), Err(KeyError::Bad));
        assert_eq!(s.set("ikernel-ram-lock", "maybe"), Err(KeyError::Bad));
        assert_eq!(s.set("ikernel-swap-pacing", "2"), Err(KeyError::Bad));
        assert_eq!(s.set("ikernel-home-grid", "2"), Err(KeyError::Bad));
        assert_eq!(s.set("ikernel-refresh-source", "vrr"), Err(KeyError::Bad));
        assert_eq!(s.set("ikernel-gpu-deadline-submit", ""), Err(KeyError::Bad));
        assert_eq!(s.set("ikernel-scanout-ubwc", "auto"), Err(KeyError::Bad));
        assert_eq!(s, Settings::default());

        // Higher layer sets explicit overrides; lower layer fills the rest.
        s.set("ikernel-hdr", "0").unwrap();
        s.set("ikernel-vsync", "0").unwrap();
        s.set("ikernel-refresh-source", "legacy").unwrap();
        s.set("ikernel-scanout-ubwc", "1").unwrap();

        let mut lower = Settings::default();
        lower.set("ikernel-vsync", "1").unwrap();
        lower.set("ikernel-swap-release", "0").unwrap();
        lower.set("ikernel-swap-pacing", "0").unwrap();
        lower.set("ikernel-home-grid", "0").unwrap();
        lower.set("ikernel-refresh-source", "kms").unwrap();
        lower.set("ikernel-gpu-deadline-submit", "0").unwrap();
        lower.set("ikernel-gpu-wide-region", "0").unwrap();
        lower.set("ikernel-hdr", "1").unwrap();
        lower.set("ikernel-scanout-ubwc", "0").unwrap();

        s.merge_under(&lower);
        assert!(!s.vsync, "higher layer vsync=0 wins");
        assert!(!s.swap_release, "lower layer swap-release=0 fills unset higher key");
        assert!(!s.swap_pacing && s.was_set("ikernel-swap-pacing"));
        assert!(!s.home_grid && s.was_set("ikernel-home-grid"));
        assert_eq!(s.refresh_source, RefreshSource::Legacy, "higher layer refresh-source=legacy wins");
        assert!(!s.gpu_deadline_submit, "lower layer gpu-deadline-submit=0 fills unset higher key");
        assert!(!s.gpu_wide_region);
        assert!(!s.hdr);
        assert!(s.scanout_ubwc, "higher layer explicit scanout-ubwc=1 beats lower layer 0");

        let mut adapt_hi = Settings::default();
        let mut adapt_lo = Settings::default();
        adapt_lo.set("ikernel-gpu-adapt", "1").unwrap();
        assert!(adapt_lo.gpu_adapt);
        adapt_hi.merge_under(&adapt_lo);
        assert!(adapt_hi.gpu_adapt);
        let mut adapt_override = Settings::default();
        adapt_override.set("ikernel-gpu-adapt", "0").unwrap();
        adapt_override.merge_under(&adapt_lo);
        assert!(!adapt_override.gpu_adapt);
    }

    #[test]
    fn macos_settings_validation_merge_and_detection() {
        let mut s = Settings::default();
        assert_eq!(s.os, GuestOsSetting::Auto);
        assert_eq!(s.panel, None);
        assert_eq!(s.input, InputModeSetting::Auto);

        assert_eq!(s.set("ikernel-os", "linux"), Err(KeyError::Bad));
        assert_eq!(s.set("ikernel-panel", "319x240"), Err(KeyError::Bad));
        assert_eq!(s.set("ikernel-panel", "7681x240"), Err(KeyError::Bad));
        assert_eq!(s.set("ikernel-panel", "320x239"), Err(KeyError::Bad));
        assert_eq!(s.set("ikernel-panel", "320x4321"), Err(KeyError::Bad));
        assert_eq!(s.set("ikernel-panel", "2560"), Err(KeyError::Bad));
        assert_eq!(s.set("ikernel-input", "stylus"), Err(KeyError::Bad));
        assert_eq!(s, Settings::default());

        s.set("ikernel-os", "macos").unwrap();
        s.set("ikernel-panel", "2560x1182").unwrap();
        s.set("ikernel-input", "touch-mouse").unwrap();
        assert_eq!(s.os, GuestOsSetting::MacOs);
        assert_eq!(s.panel, Some((2560, 1182)));
        assert_eq!(s.input, InputModeSetting::TouchMouse);

        let mut lower = Settings::default();
        lower.set("ikernel-os", "ios").unwrap();
        lower.set("ikernel-panel", "1920x1080").unwrap();
        lower.set("ikernel-input", "trackpad").unwrap();
        s.merge_under(&lower);
        assert_eq!(s.os, GuestOsSetting::MacOs);
        assert_eq!(s.panel, Some((2560, 1182)));
        assert_eq!(s.input, InputModeSetting::TouchMouse);

        let mut empty = Settings::default();
        empty.merge_under(&lower);
        assert_eq!(empty.os, GuestOsSetting::Ios);
        assert_eq!(empty.panel, Some((1920, 1080)));
        assert_eq!(empty.input, InputModeSetting::Trackpad);

        // detect_guest_os: SystemVersion.plist, identity fallback, and explicit overrides.
        let base = std::env::temp_dir().join(format!("xnuhost-guest-os-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let ios_root = base.join("ios");
        let mac_plist = base.join("mac-plist");
        let mac_ident = base.join("mac-ident");
        std::fs::create_dir_all(ios_root.join("System/Library/CoreServices")).unwrap();
        std::fs::write(
            ios_root.join("System/Library/CoreServices/SystemVersion.plist"),
            "<plist><dict><key>ProductName</key><string>iPhone OS</string></dict></plist>",
        )
        .unwrap();
        std::fs::create_dir_all(mac_plist.join("System/Library/CoreServices")).unwrap();
        std::fs::write(
            mac_plist.join("System/Library/CoreServices/SystemVersion.plist"),
            "<plist><dict><key>ProductName</key><string>macOS</string></dict></plist>",
        )
        .unwrap();
        std::fs::create_dir_all(mac_ident.join("System/Library/Caches/idroid")).unwrap();
        std::fs::write(mac_ident.join("System/Library/Caches/idroid/identity"), "machine=MacBookAir10,1\n").unwrap();

        assert_eq!(detect_guest_os(&ios_root, GuestOsSetting::Auto), GuestOs::Ios);
        assert_eq!(detect_guest_os(&ios_root, GuestOsSetting::MacOs), GuestOs::MacOs);
        assert_eq!(detect_guest_os(&mac_plist, GuestOsSetting::Auto), GuestOs::MacOs);
        assert_eq!(detect_guest_os(&mac_plist, GuestOsSetting::Ios), GuestOs::Ios);
        assert_eq!(detect_guest_os(&mac_ident, GuestOsSetting::Auto), GuestOs::MacOs);
        assert_eq!(detect_guest_os(&base.join("missing"), GuestOsSetting::Auto), GuestOs::Ios);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn macos_argv_sets_guest_env_touch_rotate_and_omits_ios_only_flags() {
        let mut s = Settings::default();
        s.set("ikernel-carplay", "1").unwrap();
        s.set("ikernel-jailbreak", "1").unwrap();
        s.set("ikernel-tweaks", "1").unwrap();
        s.resolve("/rt", "/data/image", "/data", &|p| p == "/rt/bin/ikernel-gpuhost");

        let a =
            argv_for_guest(&s, Panel { width: 2560, height: 1182, hz: 120 }, DEFAULT_MACOS_PPI, GuestOs::MacOs, 270);
        let line = a.join(" ");
        assert!(line.contains("--panel 2560x1182@416"), "{line}");
        assert!(line.contains("--touch-rotate 270"), "{line}");
        for kv in MACOS_GUEST_ENV {
            assert!(line.contains(&format!("--guest-env {kv}")), "missing {kv} in {line}");
        }
        for forbidden in [
            "CA_DISABLE_PRECOMPILED_PIPELINES",
            "CA_DISABLE_COMPRESSED_CG_IMAGES",
            "CA_VIBRANT_CLAMP_LIMIT",
            "--torch-socket",
            "--gnss-socket",
            "--baseband-socket",
            "--carplay-socket",
            "--avc-socket",
            "--jailbreak",
            "--tweaks",
        ] {
            assert!(!line.contains(forbidden), "unexpected iOS-only arg {forbidden} in {line}");
        }
        assert!(line.contains("--battery-socket /data/ikernel-scratch/battery.sock"), "{line}");
        assert!(line.contains("--bt-socket /data/ikernel-scratch/bt.sock"), "{line}");
        assert!(line.contains("--brightness-socket /data/ikernel-scratch/brightness.sock"), "{line}");
        assert!(line.contains("--codec-socket /data/ikernel-scratch/codec.sock"), "{line}");
        assert!(line.contains("--gpu @oneios-ikernel-gpu /sbin/launchd"), "{line}");
    }
}
