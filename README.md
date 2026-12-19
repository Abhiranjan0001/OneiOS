# OneiOS (S23 / Pixel / Redmi Pad fork)

> [!WARNING]
> **Known limitation: Apple ID sign-in and FairPlay do not work.**
> Only basic App Store browsing while signed out works. Apple ID sign-in and verification, App Store downloads and purchases, and FairPlay-protected content are not supported.
> **Please don't open issues for these known limitations.** Report unrelated bugs separately.

Run **iOS 27** (and, on tablets, **iPadOS**) next to Android on a rooted device. Nothing is flashed: the iOS image lives in a folder and Android's Linux kernel keeps running. Hold **Volume Up + Volume Down** at any time to return to Android.

Upstream: [akshaynexus/OneiOS](https://github.com/akshaynexus/OneiOS) (primary test device: Galaxy S24 Ultra, `SM-S928B`).
This fork: [julfy-0/OneiOS-S23](https://github.com/julfy-0/OneiOS-S23), branch `s23-perf`.

[![Latest Release](https://img.shields.io/github/v/release/akshaynexus/OneiOS?label=Download&style=flat-square&logo=github&color=brightgreen)](https://github.com/akshaynexus/OneiOS/releases/latest)
![iOS](https://img.shields.io/badge/iOS-27.2.1%20%2F%2027.0.1-007AFF?style=flat-square&logo=apple&logoColor=white)
![Runtime](https://img.shields.io/badge/Runtime-Rust%20%2B%20metal2vulkan--rt-DEA584?style=flat-square&logo=rust&logoColor=white)
[![License](https://img.shields.io/badge/License-MIT-blue?style=flat-square)](LICENSE)

**Community:** [Official OneiOS Discord](https://discord.gg/wpWrNSDP7v)

> **Requirements:** an unlocked-for-root device (temporary root is enough, as on S23, S24 Ultra and Pixel), a supported SoC (see [Devices](#devices)), and an iOS image set you build yourself. No Apple files are distributed here.

## Contents

1. [Devices](#devices)
2. [Galaxy S23 (this fork)](#galaxy-s23-this-fork)
3. [Pixel 6 Pro](#pixel-6-pro)
4. [Redmi Pad SE (iPadOS)](#redmi-pad-se-ipados)
5. [Quick start](#quick-start)
6. [How it works](#how-it-works)
7. [What works on the S24 Ultra](#what-works-on-the-s24-ultra)
8. [Known issues](#known-issues)
9. [Repository layout](#repository-layout)
10. [Contributing](#contributing-and-project-rules) · [Credits](#credits) · [License](#license)

---

## Devices

Check the **model number and chipset**, not just the name. A profile means OneiOS recognizes the device, not that every feature works. Reports apply only to the configurations in the linked notes.

**Legend:** ✅ boots to Home Screen · 🟡 boots, partial · 🧪 experimental / fork claim · 📝 profile only, not booted · 🚧 planned, not started

### Samsung Galaxy

| Device | Model / SoC | GPU | iOS | Status | Notes |
|---|---|---|---|---|---|
| **Galaxy S24 Ultra** | `SM-S928B` / SM8650 | Adreno 750 | 27.0.1, 27.2.1, 27.3 (native) | ✅ Primary | [Hardware](docs/hardware.md) · [Tracker](https://hackios.appaiproxy.com/device/s24-ultra) |
| **Galaxy S23** (this fork) | `SM-S911*` / SM8550 | Adreno 740 | 27.2.1 | ✅ Experimental | 120 fps compositing; see [S23 section](#galaxy-s23-this-fork) · [docs/s23.md](docs/s23.md) |
| Galaxy S25 Ultra | `SM-S938B/U` / SM8750 | Adreno 830 | 27.0.1, 27.2.1 | ✅ Community | [docs/s25.md](docs/s25.md) |
| Galaxy S26 (Snapdragon) | `SM-S942U1`, `SC-51G` / SM8850 | Adreno | 27.0.1, 27.2.1 | ✅ Community | Not valid for Exynos · [docs/s26.md](docs/s26.md) |
| Galaxy S25 | `SM-S931B` | Adreno | 27.0.1 | 🧪 | Fork boot reported; main unverified |
| Galaxy S25+ | `SM-S936B` | Adreno | 27.2.1 | 🧪 | Heat and graphics issues reported |
| Galaxy S26 Ultra | `SM-S948B` | Adreno | 27 | 🧪 | First frame with 3D; return to One UI unverified |
| Galaxy A56 | `SM-A566E` / Exynos 1580 | Xclipse | 16.5 | 🧪 | Past Lock Screen with touch · [docs/a56.md](docs/a56.md) |
| Galaxy A55 | `SM-A556E` / Exynos 1480 | Xclipse | 16.5 | 🧪 | Reached SpringBoard on a fork; merged build tries Xclipse 3D (`gpu=auto`), falls back to 2D · [docs/a55.md](docs/a55.md) |
| Galaxy A35 | `SM-A356B` / Exynos 1380 | Mali | 16.5 | 🧪 | Hosted-only 2D, lock screen · [docs/a35.md](docs/a35.md) |
| Galaxy S26 (Exynos) | `m1s` / Exynos 2600 | Xclipse | 27 | 📝 | Defaults to 2D |
| Galaxy S23+ / S23 Ultra | `SM-S916*`, `SM-S918*` / SM8550 | Adreno 740 | 27 | 📝 | `hw-backend-haptics=treble` |
| Galaxy S22+ (Snapdragon) | `SM-S906*` / SM8450 | Adreno 730 | 27 | 📝 | Hosted-only · [docs/s22.md](docs/s22.md) |
| Galaxy Z Flip6 | `SM-F741B` | Adreno | 27 | 📝 | Main screen only · [docs/flip6.md](docs/flip6.md) |
| Galaxy Z Flip5 / Flip7 | `SM-F731*`, `SM-F766*` | Adreno | 27 | 📝 | [docs/foldables.md](docs/foldables.md) |
| Galaxy Z Fold5 / Fold6 / Fold7 | `SM-F946*`, `SM-F956*`, `SM-F966*` | Adreno | 27 | 📝 | Inner panel only · [docs/foldables.md](docs/foldables.md) |

### Other brands and tablets

| Device | Model / SoC | GPU | OS target | Status | Notes |
|---|---|---|---|---|---|
| **Google Pixel 6 Pro** | `raven` / Tensor GS101 | Mali-G78 | iOS 27.2.1 | 🟡 Boots, no GPU | CPU cores, Wi-Fi, Bluetooth, touch and buttons work. Camera does not. Very slow without acceleration · [details](#pixel-6-pro) |
| **Redmi Pad SE** (11") | Snapdragon 680 | Adreno 610 | iPadOS 27 | 🚧 Planned | Only variant with a realistic GPU path · [details](#redmi-pad-se-ipados) |
| **Redmi Pad SE** (8.7") | Helio G85 | Mali-G52 | iPadOS 27 | 🚧 Planned | No Turnip path; 2D only at best · [details](#redmi-pad-se-ipados) |
| Xiaomi Mi A3 | `laurel_sprout` | Adreno 610 | 27.0.1, 27.2.1 | 🧪 | Standalone Treble port; Metal verified on 27.2.1 · [docs/laurel-sprout.md](docs/laurel-sprout.md) |

> **Porting another device?** Start with the [porting guide](docs/porting.md): collect a hardware baseline, add a hosted profile, verify it, then open a PR.

<details>
<summary>Detailed tracker results and port credits (auto-generated)</summary>

<!-- tracker:devices:start -->
<!-- Generated by scripts/tracker/sync-readme.sh from scripts/tracker/devices.tsv and the iOSOnAnd tracker. -->

| | Device | OneiOS support | Tracker status | Best result |
|---|---|---|---|---|
| ![Galaxy S24 Ultra](docs/images/s24-ultra.jpg) | Galaxy S24 Ultra (SM-S928, SM8650) — **this repo** · [docs/hardware.md](docs/hardware.md) · [tracker](https://hackios.appaiproxy.com/device/s24-ultra) | primary | in-progress, iOS 27.3 (updated 2026-12-08) | iOS 27.2.1 (24B156) & 27.0.1 (24A446) to Home Screen at 120 Hz on metal2vulkan-rt: S Pen, haptics, touch, keyboard, Wi-Fi, BT, AirDrop, AirPlay to TV, flashlight, auto-brightness, HEVC working; returns to One UI in place |
| ![Galaxy S25 Ultra](docs/images/s25-ultra.jpg) | Galaxy S25 Ultra (SM-S938, SM8750) — [YumikoHayamato/OneiOS](https://github.com/YumikoHayamato/OneiOS), [denis0001-dev/OneiOS-S25-Ultra](https://github.com/denis0001-dev/OneiOS-S25-Ultra), [xaxaapple/s25ver](https://github.com/xaxaapple/s25ver) · [docs/s25.md](docs/s25.md) · [tracker](https://hackios.appaiproxy.com/device/s25-ultra) | merged | in-progress, iOS 27.2.1 (updated 2026-12-08) | iOS 27.2.1 (24B156) & 27.0.1 (24A446) to Home Screen on SM-S938B & SM-S938U (v0.1.65-v0.1.67, hosted 0130, 0 crashes): apps, Wi-Fi, BT, touch, @3x scaling + Display resolution/Hz switches, in-place return to One UI |
|  | Galaxy S25+ (SM-S936, SM8750) — [Clysmic590/OneIOS-s25plus](https://github.com/Clysmic590/OneIOS-s25plus) · [docs/s25.md](docs/s25.md) · [tracker](https://hackios.appaiproxy.com/device/s25-plus) | merged | unknown, iOS 27 (updated 2026-11-29) | Host profile galaxy-s25-plus (1440x3120@120, SM8750) and S25+ runtime/fence fixes merged in OneiOS main (PR #94, host-tested; fork-claimed boots on Clysmic590/OneIOS-s25plus) |
|  | Galaxy S25 (SM-S931, SM8750) — [NoNameBuilder/OneiOS](https://github.com/NoNameBuilder/OneiOS), [xaxaapple/s25ver](https://github.com/xaxaapple/s25ver) · [docs/s25.md](docs/s25.md) · [tracker](https://hackios.appaiproxy.com/device/s25) | merged | in-progress, iOS 27 (updated 2026-11-22) | Source-level port (NoNameBuilder/OneiOS), no on-device run; panel-fallback=1080x2340@120 by detection |
| ![Galaxy S26 Ultra](docs/images/s26-ultra.jpg) | Galaxy S26 Ultra (SM-S948, SM8850) — [YMGPwcca/OneiOS](https://github.com/YMGPwcca/OneiOS) · [docs/s26.md](docs/s26.md) · [tracker](https://hackios.appaiproxy.com/device/s26-ultra) | merged | in-progress, iOS 27 (updated 2026-11-22) | ~600 s iOS 27 run on device (YMGPwcca/OneiOS, fork claim); return to One UI not verified |
|  | Galaxy S26 (SM-S941/SM-S942/SC-51G, SM8850 or Exynos) — [burugou05-wq/OneiOS](https://github.com/burugou05-wq/OneiOS) · [docs/s26.md](docs/s26.md) · [tracker](https://hackios.appaiproxy.com/device/s26) | merged | unknown, iOS 27.2.1 (updated 2026-12-08) | iOS 27.2.1 (24B156) to Home Screen at locked 120 Hz on SM-S942U1 (m1q SM8850, v0.1.66 / OneOS 0.5.144): 1179x2556 @3x, 2.3-5.1 ms GPU frame times, 0 dropped frames, 43.5 C battery temp (tuned defaults merged in 1507a7f9); SC-51G Home Screen + return |
|  | Galaxy S23 (SM-S911, SM8550) · [docs/s23.md](docs/s23.md) | merged (devices.tsv) | not on the tracker yet | — |
| ![Galaxy A56](docs/images/a56.jpg) | Galaxy A56 (SM-A566E, Exynos 1580) — [Musicalista/OneiOS-A56](https://github.com/Musicalista/OneiOS-A56) · [docs/a56.md](docs/a56.md) · [tracker](https://hackios.appaiproxy.com/device/a56) | merged | in-progress, iOS 16.5 (20F66) (updated 2026-11-29) | iOS 16.5 (20F66) to the lock screen on device (v0.1.24); touch (0103-hid-digitizer-ios16), AIDL BT, and Xclipse amdgpu/OneiOSRadeonMetal plug-ins merged in OneiOS main (host-tested) |
|  | Galaxy A55 (SM-A556, Exynos 1480) · [docs/a55.md](docs/a55.md) | merged (devices.tsv) | not on the tracker yet | — |
<!-- tracker:devices:end -->

</details>

---

## Galaxy S23 (this fork)

This fork tunes OneiOS for the base **Galaxy S23** (`SM-S911*`, `dm1q`, Snapdragon 8 Gen 2, Adreno 740). The S23+ and S23 Ultra are not covered. Root is required.

[Tracker](https://hackios.appaiproxy.com/device/s23) · [S23 port notes and measurements](docs/s23.md) · [Host profile](profiles/host-galaxy-s23-sm8550.toml)

Observed on an `SM-S911U1` with iOS 27.2.1, runtime 0.1.192 (`engine=ikernel`, Alpha), 2026-12-16.

| Area | Status | Notes |
|---|---|---|
| Boot to Home Screen | ✅ Works | |
| GPU compositing | ✅ Works | Stable 120 fps with default icons |
| Touch and side buttons | ✅ Works | |
| Haptics | ✅ Works | |
| Screen rotation | ✅ Works | |
| Audio output | ✅ Works | May lag |
| Wi-Fi | 🟡 Works with bugs | Safari works |
| Return to One UI | ✅ Works | Volume Up + Volume Down, or from a PC |
| Apple account sign-in | ❌ Not working | Wi-Fi works in Safari |

**Known issues:** lag with the dark, tinted, clear and Liquid Glass icon styles; Apple account sign-in fails.

**Performance changes in the `galaxy-s23` host row** ([`runtime/bridges/hw/host_device.rs`](runtime/bridges/hw/host_device.rs)):

- `cpu-pin-core-ctl=0`: Qualcomm `core_ctl` refused the 1:1 vCPU pins (`EINVAL`), leaving vCPUs on the A510 cores. Cluster masks raised hosted XNU from about 1.5 to 14-23 guest fps.
- `oneios-disable-jobs-add`: disables 17 background launchd jobs in the guest.

Settings in `/data/local/tmp/oneios/config/xnuhost.conf` on the phone override the row.

---

## Pixel 6 Pro

**Status: boots iOS 27.2.1, no usable graphics acceleration.** Root is temporary, same flow as S23 and S24 Ultra.

| Area | Status | Notes |
|---|---|---|
| Boot | ✅ Works | |
| CPU cores | ✅ Works | All cores online |
| Wi-Fi | ✅ Works | |
| Bluetooth | ✅ Works | |
| Touch | ✅ Works | |
| Buttons | ✅ Works | |
| GPU | ❌ Not working | Mali-G78, very slow |
| Camera | ❌ Not working | |
| Audio | ❔ Untested | |
| Haptics | ❔ Untested | |

**Why the GPU is slow.** The graphics path (Metal -> Vulkan via `metal2vulkan-rt` and Turnip) targets Qualcomm Adreno. The Pixel 6 Pro uses an Arm Mali-G78 (Tensor GS101), so Turnip does not apply and rendering most likely falls back to software. This is a hypothesis; confirm which Vulkan driver loads from the runtime logs.

**Next steps**

- Attach a log excerpt showing the Vulkan driver the runtime picked.
- Try a hosted-only 2D profile (as used for A35 and S26 Exynos).
- Evaluate PanVK (Mesa) for Valhall as a backend.
- Test audio and haptics.
- Investigate the camera bridge.

Tested with iOS 27.2.1 on: `<commit>`, `<Android version / kernel>`, `<date>`. Details: [docs/pixel-6-pro.md](docs/pixel-6-pro.md).

---

## Redmi Pad SE (iPadOS)

**Status: planned, not started. Nothing has been booted.** The goal is **iPadOS** rather than iOS, on a Xiaomi tablet.

| Variant | SoC | GPU | Outlook |
|---|---|---|---|
| 11" | Snapdragon 680 | Adreno 610 | Best candidate: Turnip has a chance, but the GPU is weak |
| 8.7" | MediaTek Helio G85 | Mali-G52 | No Turnip path; same limitation as the Pixel 6 Pro |

**Plan**

1. Confirm the variant and obtain temporary root (same flow as the other devices).
2. Collect a hardware baseline following [docs/porting.md](docs/porting.md).
3. Start from the standalone Treble port of the [Xiaomi Mi A3](docs/laurel-sprout.md) (also Snapdragon with Adreno 610), not from the Samsung profiles.
4. Add a host profile with an iPad device identifier and a matching IPSW manifest in `profiles/`.
5. Bring up 2D first, then try Turnip / `metal2vulkan-rt` on the 11" variant.
6. Add tablet display handling: resolution and scale, rotation, multi-window.

Expect low performance: Snapdragon 680 and Helio G85 are much slower than the S23 and S24 Ultra. Details: [docs/redmi-pad-se.md](docs/redmi-pad-se.md).

---

## Quick start

### Using a release (on device)

1. Download the **OneOS APK** and the **OneiOS runtime package** from the [latest release](https://github.com/akshaynexus/OneiOS/releases/latest).
2. Install the APK on your rooted device and open the **iOS** page.
3. Let OneOS fetch the pinned Apple IPSW pieces from Apple's CDN and prelink the released `ONEIOS_CRYPTO=original` kernel on the device.
4. Tap **Switch to iOS**. Hold **Volume Up + Volume Down** to return.

Every runtime and kernel knob lives in `/data/local/tmp/oneios/config/xnuhost.conf` or the OneOS **Switches** screen: see [docs/switches.md](docs/switches.md).

### Building from source

Needs a Linux x86_64 host (or macOS with Xcode), Android NDK 28.2, and Rust 1.95+ with the `aarch64-linux-android` and `aarch64-unknown-none` targets. Full guide: [docs/building.md](docs/building.md).

```sh
cargo build --release --manifest-path tools/oneios-tool/Cargo.toml
T=tools/oneios-tool/target/release/oneios-tool

# Fetch once; build kernel, Metal RT / camera / sapd / FairPlay kit,
# helpers, runtime package and verified image.
$T build all --profile 24B156

# Any stage also works alone: fetch / kernel / runtime / guest / helpers / package / image
$T build image --help
```

Long jobs run in tmux via `scripts/bg.sh NAME COMMAND...` (status: `scripts/bg.sh -s NAME`).

### Desktop GUI (optional)

[`tools/oneios-gui`](tools/oneios-gui/README.md) (**OneiOS Studio**) is a desktop companion: it detects connected phones over ADB and Fastboot, offers one-click install, runtime staging and `xnuhost.conf` editing, and streams logs with copy-ready bug reports.

```sh
cargo run --manifest-path tools/oneios-gui/Cargo.toml
```

---

## How it works

iOS userland needs Darwin / XNU syscalls and Mach IPC, so `runtime/xnuhost` (Rust) offers **two engines**, selected with `engine=` in `xnuhost.conf`:

| Engine | Description | Trade-off |
|---|---|---|
| `xnu` (default, stable) | Runs a source-built **XNU 12377** kernel as a userspace Linux process with `virtio-mmio` devices | Slower, most mature hardware coverage |
| `ikernel` (Alpha) | Runs iOS processes natively as Linux processes under `ikernel`, with `ikernel-gpuhost` (Turnip / Vulkan + `reims-vgpu` + `metal2vulkan`) | Much faster, lower thermals, zero-copy KMS scanout; still in development |

Both engines share:

- **Zero flashing:** the iOS image set stays in a directory; the Android kernel and partitions are untouched.
- **Hardware bridges** (`onebridges` + Project Treble): GPU (`/dev/kgsl-3d0`), DRM/KMS 120 Hz, touch and S Pen, audio, Wi-Fi, Bluetooth, camera, GNSS, baseband, brightness/ALS, haptics and HEVC codecs.
- **Safe return:** Volume Up + Volume Down returns in place (with a `SIGKILL` backstop). `xnuhost` never grabs side keys exclusively, never runs realtime threads and never writes `/sys/power`.

[Architecture](docs/architecture.md) · [Native iKernel runtime](docs/native-runtime.md) · [Switches and boot-args](docs/switches.md) · [GPU stack](docs/gpu.md) · [S24 Ultra firmware facts](docs/s24u-firmware-mining.md)

---

## What works on the S24 Ultra

Synced from the live [iOSOnAnd tracker](https://hackios.appaiproxy.com/device/s24-ultra) with `scripts/tracker/sync-readme.sh`.

<!-- tracker:s24-ultra:start -->
<!-- Generated by scripts/tracker/sync-readme.sh from the iOSOnAnd tracker; edit the tracker, not this block. -->

Live status of the Galaxy S24 Ultra on the [iOSOnAnd tracker](https://hackios.appaiproxy.com/device/s24-ultra): **in-progress**, iOS 27.3 (updated 2026-12-08) — 21 works, 5 in progress, 2 not working ([full per-area notes & sources](https://hackios.appaiproxy.com/device/s24-ultra)).

**Best result:** iOS 27.2.1 (24B156) & 27.0.1 (24A446) to Home Screen at 120 Hz on metal2vulkan-rt: S Pen, haptics, touch, keyboard, Wi-Fi, BT, AirDrop, AirPlay to TV, flashlight, auto-brightness, HEVC working; returns to One UI in place

| Status | Details |
|---|---|
| **Works (21)** | Audio output, Auto-brightness, Battery reporting, Bluetooth, Boot to Home Screen, Camera capture, GPU compositing, Haptics, Interrupts / Mach RPC, Kernel memory opts, Keyboard input, Metal acceleration, OpenGL ES acceleration, Passcode, Return to One UI, Sensors (general), SpringBoard stability, Thermals under load, Touch + buttons, Video encode (HEVC), Wi-Fi |
| **In progress (5)** | Cellular modem, Mobile data, Personal Hotspot, Phone calls, SMS |
| **Not working (2)** | Face ID, Wallet |
| **GPU** | Adreno 750, Forwarded to Android's GPU (`virtio-gpu`); 90-120 fps; 0 open GPU issue(s) (4 tracked) |
| **Features** | AirDrop (works), AirPlay (works), Flashlight (works), S Pen (works), Video playback (in progress) |

Updated with `scripts/tracker/sync-readme.sh --write`; the tracker is the source of truth ([docs/fork-backport.md](docs/fork-backport.md) Phase 4).
<!-- tracker:s24-ultra:end -->

On 2026-12-16, the S24 Ultra reached the Home Screen on **iOS 27.3 (24C69)**
with native iKernel and returned to One UI. This was a [full firmware stage](docs/building.md#stage-a-native-273-upgrade)
using a local copy of the previous Data volume. The [Settings update](docs/native-runtime.md#native-iphone-software-update)
still stops at the installed-system check. [Modem health passed](docs/cellular.md#native-preboot-across-ios-27-updates)
with both SIM slots reporting absent.

On 2026-12-04 the S24 Ultra upgraded an existing 27.0.1 Data store to 27.2.1 in 479 seconds. See the [upgrade results](docs/migration-24b156-2026-12-04.md#s24-ultra-upgrade-result) and [app recovery steps](docs/building.md#system-apps-after-an-ios-upgrade).

[Hardware bridge details](docs/hardware.md) · [Release history](docs/releases.md) · [Kernel patch series](kernel/patches/oneios-hosted/README.md)

---

## Known issues

| Area | Current status | Details |
|---|---|---|
| **Camera** | Working for still photos on the S24 Ultra, iOS 27.3. All four rear cameras and the front saved JPEGs. Apple RAW development was verified on wide and ultrawide. | [Phone evidence](docs/port-handoff/rear-hal.md) and [remaining checks](docs/camera-todo.md) |
| **App Store, Apple ID, and FairPlay** | Only basic App Store browsing while signed out works. Apple ID (Apple Account) sign-in and verification do not work yet. FairPlay is not fully working; App Store downloads, purchases, and protected content are not supported. | [docs/userland.md](docs/userland.md) |
| Audio and Safari video | Speaker, volume keys and HEVC encode work; slight crackles and YouTube preroll stalls | [docs/hardware.md](docs/hardware.md) §6 |
| Motion sensors | Auto-brightness and flashlight work; general sensors bridge WIP | [docs/hardware.md](docs/hardware.md) §7 |
| Galaxy A56 GPU (`AMFI`) | iOS 16.5 reaches Lock Screen; `OneiOSRadeonGL` fix tracked in [#98](https://github.com/akshaynexus/OneiOS/issues/98) | [docs/a56.md](docs/a56.md) |
| Mali GPUs (Pixel 6 Pro, Redmi Pad SE 8.7") | No accelerated path; Turnip is Adreno-only | [Pixel 6 Pro](#pixel-6-pro) |
| Out of scope | Face ID, Apple Wallet / Apple Pay, native cellular calls and SMS | — |

Apple ID sign-in and verification, App Store downloads and purchases, and FairPlay failures are known limitations. Please do not open issues for them. If you encounter a separate bug, report it on its own without the known Apple ID, App Store, or FairPlay symptoms.

---

## Repository layout

| Path | Contents |
|---|---|
| [`runtime/`](runtime) | Rust `xnuhost` runner, loader, display helper, hardware bridges, switches catalog, packaging ([runtime/RUST.md](runtime/RUST.md)) |
| [`kernel/`](kernel) | Hosted XNU 12377 build, `oneios-hosted/` patch series, device profiles, `kernel.kc` prelink scripts |
| [`drivers/`](drivers) | iOS-side kernel drivers for the host bridges (CPU, Wi-Fi/AWDL, Bluetooth, haptics, audio, brightness, camera) |
| [`userland/`](userland) | iOS root/Data tweaks, guest helpers, Metal (`metal2vulkan-rt` / Xclipse) and camera plug-ins |
| [`tools/`](tools) | `oneios-tool` CLI, desktop app [`oneios-gui`](tools/oneios-gui/README.md), hardware probes |
| [`profiles/`](profiles) | Pinned IPSW manifests and per-device host profiles (`host-*.toml`) |
| [`scripts/`](scripts) | Apple CDN fetchers, image assembly, release pipeline, `tracker/sync-readme.sh` |
| [`oneos/`](oneos) & [`app/`](app) | ABI contract and submodule for the OneOS companion app (`akshaynexus/OneOS`, branch `oneios`) |
| [`docs/`](docs) | Architecture, build guide, hardware bringup, GPU stack, switches, device ports, fork backport runbook |

---

## Contributing and project rules

- **No Apple files in git or releases.** IPSWs, cryptexes, kernelcaches, kexts, `kernel.kc` and generated images stay in git-ignored `inputs/` and `out/`.
- **Keep S24 Ultra defaults intact.** Device ports live behind host profiles and runtime/kernel switches.
- **No new Python.** Tooling is Rust (`oneios-tool`) or plain POSIX shell.
- **Docs travel with code.** Update the matching doc in the same commit ([CLAUDE.md](CLAUDE.md)).

See [CONTRIBUTING.md](CONTRIBUTING.md) to port a device or submit a PR, and [docs/fork-backport.md](docs/fork-backport.md) for the backport workflow.

---

## Credits

### Upstream projects and foundations

| Project | Authors / Maintainers | Contribution |
|---|---|---|
| [OneOS](https://github.com/fahadalijaved/OneOS) & [OneLineage](https://github.com/WeWaffles/OneLineage) | fahadalijaved, WeWaffles | Container hot-switch model and Android-side app foundation |
| [UniXNU](https://github.com/UniXNU/UniXNU) & [Droid-VM](https://github.com/Droid-VM) | UniXNU & Droid-VM teams (incl. lateautumn233, HuJK) | XNU on non-Apple ARM64, `drm2kgsl`, NativeAdreno/NativeMetal, virtio guest drivers, codec completion IRQs |
| [iOSPlus10](https://github.com/akshaynexus/iOSPlus10) | akshaynexus | XNU and iOS userland bringup on Qualcomm devices, haptics/brightness work, NegroniGL |
| [Jesvi-iOS](https://github.com/jesvi-eulah/Jesvi-iOS) | jesvi-eulah (HakiOS) | Metal on Mesa Gallium for iOS 16.5, ALS properties, camera stream hooks |
| [metal2vulkan](https://github.com/steelbrain/metal2vulkan) & [Mesa / Turnip](https://gitlab.freedesktop.org/mesa/mesa) | steelbrain, Mesa & Turnip contributors | Metal-to-Vulkan runtime and Adreno Vulkan / RadeonSI drivers |
| [MysticGSI](https://github.com/MysticGSI/mysticgsi) | MysticGSI | System image build workflow model |
| [Darling](https://github.com/darlinghq/darling) | Darling contributors | Mach and XNU-on-Linux architectural inspiration |
| [ios-redfin](https://github.com/DenialOfGravity/ios-redfin), [ios-guacamole](https://github.com/coreycusick/ios-guacamole), [ios-garnet](https://github.com/rafsanbasunia/ios-garnet), [UniXNU-zizhan](https://github.com/qiumochen/UniXNU-zizhan), [ios-on-switch-lmao](https://github.com/brunostjohn/ios-on-switch-lmao) | dipa-studio, Corey Cusick, rafsanbasunia, qiumochen, brunostjohn | Qualcomm SEE sensor/ALS bridge, camera & audio references, DisplayLinks/snapshot hooks, AirDrop/AWDL/NECP fixes |

### Device forks and community backports

| Repository | Authors | Ported work |
|---|---|---|
| [YumikoHayamato/OneiOS](https://github.com/YumikoHayamato/OneiOS) | YumikoHayamato | Galaxy S25 Ultra bringup, 3-buffer AHardwareBuffer presenter, instant power key |
| [Clysmic590/OneIOS-s25plus](https://github.com/Clysmic590/OneIOS-s25plus) | Clysmic590 | Galaxy S25+ host profile, runtime and Adreno fence fixes |
| [NoNameBuilder/OneiOS](https://github.com/NoNameBuilder/OneiOS) | NoNameBuilder | Galaxy S25 profile, AAudio MMAP stall recovery, `ISupplicant` v3, display corner radius and thermal fixes |
| [YMGPwcca/OneiOS](https://github.com/YMGPwcca/OneiOS) | Nguyễn Tuấn Nghĩa (YMGPwcca) | Galaxy S26 Ultra bringup, futex/timer fixes, ARM64 `ldp`/`stp` stub speedups |
| [burugou05-wq/OneiOS](https://github.com/burugou05-wq/OneiOS) | burugou05-wq | Galaxy S26 base models (`m1q`, `m1s`), KernelSU `--ro-bind` mount helper |
| [Musicalista/OneiOS-A56](https://github.com/Musicalista/OneiOS-A56) | Musicalista | Galaxy A56 (iOS 16.5) port, AIDL Bluetooth, Xclipse `amdgpu` renderer |
| [orumanayurpanjayat-ux/OneiOS](https://github.com/orumanayurpanjayat-ux/OneiOS) | leusernamealadeen, orumanayurpanjayat-ux | Refresh-rate takeover, Adreno shader fix switch, CI kernel fallback, Bash 3.2 Metal build fixes |
| [julfy-0/OneiOS-S23](https://github.com/julfy-0/OneiOS-S23) | julfy-0 | Galaxy S23 tuning (`s23-perf`), Pixel 6 Pro and Redmi Pad SE ports |

Commit-by-commit attribution: [CREDITS.md](CREDITS.md) · Upstream pins and licenses: [docs/references.md](docs/references.md)

---

## License

OneiOS's own code is licensed under the **MIT License** ([LICENSE](LICENSE)). Third-party and upstream components, including XNU patches under APSL-2.0 in `kernel/` and borrowed drivers/renderers listed in [docs/references.md](docs/references.md) and [kernel/NOTICE.kernel](kernel/NOTICE.kernel), remain under their respective licenses.

*OneiOS is an independent open-source project and is not affiliated with Apple Inc., Samsung Electronics, Google or Xiaomi.*
