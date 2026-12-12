# Galaxy Tab S9 Wi-Fi (SM-X710) — iPadOS 27 experimental port

> **Experimental.** CI has compiled the hosted iPadOS kernel, Android runtime, and OneOS APK. The branch's 2026-12-12
> bring-up notes record an early boot to the Lock Screen on an SM-X710. This is not yet a stable port: current runtime
> packages composite on the CPU, while a stable Home Screen, peripheral support, and return to One UI remain unverified.

This target pairs the **Samsung Galaxy Tab S9 Wi-Fi** (`SM-X710`, codename `gts9wifi`, `SM8550` / `kalama`) with **iPadOS 27.0.1** (`iPad17,3` / `j820ap`, build `24A446`) instead of iOS. A 27.2.1 (`24B156`) profile exists as unfinished groundwork, but it is not currently buildable end-to-end or offered by the app/CI.

## Host hardware facts (`[F]`, from live SM-X710 root dump, 2026-12-11)

- **Model / Codename / SoC:** `SM-X710` / `gts9wifi` / `SM8550` (`ro.board.platform=kalama`, `soc0.machine=KALAMA`, `soc_id=519`, `dt=qcom,kalama-mtp,qcom,kalama,qcom,mtp`).
- **Firmware / Kernel:** Android 17 (`X710XXU6FZK2`), `Linux 5.15.197-android13-8-34491669-abX710XXU6FZK2`.
- **CPU:** 3x Cortex-A510 (`0x411fd461`, cap 266) + 2x Cortex-A715 (`0x411fd4d0`, cap 811) + 2x Cortex-A710 (`0x412fd470`, cap 811) + 1x Cortex-X3 (`0x411fd4e0`, cap 1024), all Arm `0x41` with hardware ARMv9 PAC/LSE/RCpc.
- **Memory:** `MemTotal: 7386724 kB` (~7.04 GiB usable of 8 GB).
- **GPU & Buffer nodes:** `/dev/kgsl-3d0`, `/dev/dri/card0`, `/dev/dri/renderD128`, `/dev/dma_heap/system`, and `/dev/gunyah` are present; **`/dev/udmabuf` is absent** and `/dev/kvm` is absent. Because `/dev/udmabuf` is missing, `gpu=auto` uses KGSL-SVM (`ram-gpu-reserve=1024M`) or falls back to 2D.
- **Display & Backlight:** DRM `card0-DSI-1` (`GTS9_ANA38407_AMSA10FA01`) exposes `2560x1600` at `120/60/30` Hz, while SurfaceFlinger (`wm size`) reports `1600x2560` (density `340`, override `300`). Backlight node `/sys/class/backlight/panel0-backlight/max_brightness` is `456`.
- **Input:** `sec_e-pen` (`event8`), `sec_touchscreen` (`event9`), `sec_touchpad` (`event10`), and key devices `gpio-keys` (`event0`), `pmic_pwrkey` (`event2`), `pmic_resin` (`event3`).
- **Kernel watchdog flags in `/proc/cmdline`:** `kernel.panic_on_rcu_stall=1` and `softdog.soft_panic=1` are active (`watchdog.stop_on_reboot=0`), matching the S22+ safety constraint: keep `session-mode=hosted`, `takeover: false`, and do not aggressively pin/starve little cores until tested on hardware.

## iPadOS guest target (`iPad17,3` / `j820ap`)

- **Guest identity:** `iPad17,3` (`J820` / `J820AP`, `chip_id=0x8142`, `board_id=0x0C`), `artwork-device-idiom="pad"`, no Dynamic Island (`island-notch-location` omitted), `@2x` UI scale (`1280x800` points at `2560x1600`, or `800x1280` points if portrait).
- **Profiles:**
  - `profiles/ipados-27.0.1-iPad17,3.toml` (`24A446`, the supported target)
  - `profiles/ipados-27.2.1-iPad17,3.toml` (`24B156`, incomplete: its J820 security pins, class/prelink records, runtime kb key, and app choice are not finished)
  - `userland/config/device-ipad17,3.toml`
  - `kernel/unixnu/profiles/os/ipados-27.0.1-24A446/` and `kernel/unixnu/profiles/os/ipados-27.2.1-24B156/`
- **J820 kernel support:** the `24A446` class layouts, reviewed prelink pairs, stubs, and hosted-driver fixtures are committed under `kernel/prelink/` and `kernel/patches/oneios-hosted/`. The CI workflow verifies a complete `kernel.kc` prelink; [run 48881408087](https://github.com/Abhiranjan0001/OneiOS/actions/runs/48881408087) built the kernel, runtime, and APK successfully.

## Current Tab S9 defaults and known limits

- `panel-fallback=2560x1600@120`, `scale=2`, `display-present=window`, and `display-format=rgba16f`. The display helper rotates the landscape guest onto Android's portrait layer space; `touch-rotate=270` and `pen-rotate=270` apply the inverse input mapping.
- `ram-fit-terms=old` and `ram-gpu-reserve=1024M`, with session headroom selected from the locked/unlocked fit terms. These replace the earlier fit that locked 4096 MiB and was OOM-killed at the Lock Screen.
- The Tab S9 remains hosted-only. Side keys are never grabbed, and the volume chord remains the way back to One UI.
- **No iPadOS Metal bundle is packaged yet.** The runtime CI log explicitly reports `no METAL_DIR: no Metal plug-in`, so the current guest composites on the CPU even though the kernel and host GPU transport are present.
- The early Lock Screen result is not evidence of a stable Home Screen, working touch/S Pen after the latest rotation changes, working audio/Wi-Fi/Bluetooth, or a clean return. Those tests still have to run with the newest package.

## Build and remaining hardware validation

1. On a Linux x86_64 or macOS build host with Rust, NDK, and `xnu-linux-toolchain`:
   - Run host tests (`cargo test` in `tools/oneios-tool`, `runtime/bridges/hw`, `runtime/loader`, and `runtime/xnuhost`, plus `sh scripts/port/test-verify-host.sh`).
   - Fetch the small iPadOS kernel inputs with `oneios-tool build fetch --only kernelcache,devicetree,buildmanifest profiles/ipados-27.0.1-iPad17,3.toml`.
   - Build the fully prelinked hosted kernel with `oneios-tool build kernel --profile ipados-27.0.1-24A446 --out tab-s9`, then build the runtime and iPadOS image set. The `tab-s9-ipados` GitHub Actions workflow performs these checks and produces the runtime/APK artifacts without distributing Apple firmware.
2. Install the newest artifacts on the rooted SM-X710 and retest the current fixes:
   - Reach the Lock Screen and Home Screen without the earlier zram/OOM failure.
   - Verify `2560x1600` landscape output, `window` presentation, half-float frames, and touch/S Pen coordinates in both orientations.
   - Hold Volume Up + Volume Down and confirm an in-place return to One UI, including after a forced xnuhost stop.
3. Verify KGSL-SVM stability with `ram-gpu-reserve=1024M` and the automatic session reserve, then test audio, Wi-Fi, Bluetooth, backlight (`456` maximum), sensors, and clean restoration of every Android service.
4. Build and package an `iPad17,3 24A446` Metal bundle before claiming accelerated composition. Do not reuse an `iPhone18,2` bundle: its `oneios-target` and shared-cache addresses are different.
