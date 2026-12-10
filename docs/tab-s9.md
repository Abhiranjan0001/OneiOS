# Galaxy Tab S9 Wi-Fi (SM-X710) — iPadOS 27 experimental port

> **Experimental / host-tested source port only.** Nothing in this profile has been compiled or booted on an `SM-X710` yet.

This target pairs the **Samsung Galaxy Tab S9 Wi-Fi** (`SM-X710`, codename `gts9wifi`, `SM8550` / `kalama`) with **iPadOS 27** (`iPad17,3` / `j820ap`, builds `24A446` 27.0.1 and `24B156` 27.2.1) instead of iOS.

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
  - `profiles/ipados-27.0.1-iPad17,3.toml` (`24A446`)
  - `profiles/ipados-27.2.1-iPad17,3.toml` (`24B156`)
  - `userland/config/device-ipad17,3.toml`
  - `kernel/unixnu/profiles/os/ipados-27.0.1-24A446/` and `kernel/unixnu/profiles/os/ipados-27.2.1-24B156/`

## Remaining steps to boot on device

1. On a Linux x86_64 or macOS build host with Rust, NDK, and `xnu-linux-toolchain`:
   - Run host tests (`cargo test` in `tools/oneios-tool`, `runtime/bridges/hw`, `runtime/loader`, and `runtime/xnuhost`, plus `sh scripts/port/test-verify-host.sh`).
   - Fetch the iPadOS IPSW (`oneios-tool build fetch profiles/ipados-27.0.1-iPad17,3.toml` or `27.2.1`).
   - Extract `kernelcache.release.ipad17` (`oneios-tool image im4p`) and generate/verify the `j820` kernelcache pins (`kernelcache_sha256` and `early_security_init` for `24B156`, plus `kernel/prelink/*-24A446-j820.json` / `kernel/prelink/pairs-*.json` / `stubs-*.json` / `classes-*.json`; `24A446` `kernelcache_sha256` and `early_security_init` are already pinned from `UniXNU`).
   - Build the hosted kernel (`oneios-tool build kernel --profile ipados-27.0.1-24A446 --no-prelink` to compile `xnu.macho`, then remove `--no-prelink` once `j820` prelink pins are staged), `xnuhost` runtime, and image set (`oneios-tool build image`), then run `sh scripts/port/verify-host.sh` on the Tab S9 and test a `session-mode=hosted` boot (`gpu=2d` first, then `gpu=auto`).
2. Verify on hardware (`[U]`):
   - SurfaceFlinger `1600x2560` vs DRM `2560x1600` orientation alignment and touch/S Pen (`sec_e-pen`) coordinate mapping in landscape and portrait.
   - KGSL-SVM stability with `ram-gpu-reserve=1024M`, `ram-session-reserve=1536M`, and RCU/softdog headroom.
   - Audio, Wi-Fi, Bluetooth, backlight (`456` max), and clean in-place return to One UI.
