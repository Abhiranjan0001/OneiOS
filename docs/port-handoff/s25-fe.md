# Galaxy S25 FE port assessment

**Experimental.** On SM-S731B, Android 17, iOS 27.3 and 0.1.120,
[#621](https://github.com/akshaynexus/OneiOS/issues/621) reached the logo. BackBoard began swaps, KMS committed a first flip,
95 GPU presentations succeeded and the bridge forwarded touch. No later
presentation progress appeared before return at 154 s. The log lacked
a guest panic, jetsam, GPU presentation failure or SpringBoard main-thread
stack. It cannot identify the blocker. The [24C69 startup guard](../native-supervision.md#s25-fe-springboard-startup)
has host coverage. A usable Lock Screen, first touch response and clean
in-place return remain unverified on this model.

## Current profile

- [host_device.rs](../../runtime/bridges/hw/host_device.rs) and [host.rs](../../tools/oneios-tool/crates/oneios-phone/src/host.rs) require the `SM-S731` prefix, `r13s`
  and `ro.soc.model=s5e9945` together, case-insensitively. Regional suffixes
  are valid. `erd9945`, machine, device tree or model alone cannot select it.
  Reject the A56 identity mismatch (`a56x/s5e8855`), S24/S24+ (`e1s/e2s`),
  S24 FE (`r12s`) and Flip7 FE (`b7r`). Use `host-device=auto` for validation.
  A forced name skips detection. `none` disables it. See [A35 profile
  tests](https://github.com/akshaynexus/OneiOS/pull/261) for comparable matching constraints.
- [devices.rs](../../tools/oneios-tool/crates/oneios-phone/src/devices.rs) and [devices.json](../../devices.json) offer iPhone18,2 24C69 and 24B156
  with `tested=false` and `takeover=false`. The [switch](../../runtime/scripts/oneios_switch.sh)
  warns on `takeover=untested`. It rejects older `takeover=no` runtimes,
  missing host info and missing CPU policy. iKernel requires DRM takeover.
  [Native tooling](../../tools/oneios-tool/crates/oneios-phone/src/ikernel.rs)
  defaults to SM-S928. Profile detection alone grants no device authorization.
- Like S24 Exynos, the FE uses 1080×2340 at 120 Hz fallback, Treble display
  and haptics with fallback, fast cores first, linear pitch scanout and
  proactive reclaim. Hosted XNU defaults to `gpu=2d`.
  [Explicit settings](../../runtime/xnuhost/src/config.rs) override row values.
  The [hardware record](../../profiles/host-galaxy-s25-fe-s5e9945.toml)
  does not select the engine or impose the [fork's smaller guest frame](https://github.com/obviouslyvoid/obviouslydarwin/blob/6896b02bf687320dbd981ef5fc13b61ba219cc25/docs/devices/s25-fe.md#L27-L57)
  of 720×1560 at 2×, 60 Hz.

## Evidence and its limits

Samsung lists the [SM-S731B and 1080 × 2340 display](https://www.samsung.com/uk/smartphones/galaxy-s/galaxy-s25-fe-jetblack-256gb-sm-s731bzkgeub/), [8 GB, 60/120 Hz
and Exynos 2400](https://news.samsung.com/in/meet-samsung-galaxy-s25-fe-the-gateway-to-the-galaxy-ai-and-flagship-essentials).
[Samsung Semiconductor](https://semiconductor.samsung.com/processor/mobile-processor/exynos-2400/) identifies ten cores and RDNA 3 Xclipse 940.
The [earlier OneOS profile](https://github.com/akshaynexus/OneOS/blob/143078659e9ca030425e0884398423b881d4badd/app-android/core/model/src/main/kotlin/com/fahadali/oneos/core/model/Profiles.kt#L1297-L1304)
and [a fork's SM-S731B capture](https://github.com/obviouslyvoid/obviouslydarwin/blob/6896b02bf687320dbd981ef5fc13b61ba219cc25/docs/devices/s25-fe.md#L7-L25) agree on the codename and SoC. Firmware
`S731BXXU9CZIF` showed kernel `6.1.162-android14-11`, PAC, 4 A520 +
5 A720 + 1 X4, `card1-DSI-1` modes 120hs/60hs/60phs, `panel` backlight
max 9180, `sec_touchscreen` and Vulkan 1.3.304 ANGLE.

[The fork inventory](../forks.md) distinguishes [i72882055-beep's unbooted row](https://github.com/i72882055-beep/OneiOS/commit/d18be2a604deb58c7916a94f7c1e4de6a6b168fa)
from the [deprecated fork](https://github.com/obviouslyvoid/obviouslydarwin/blob/6896b02bf687320dbd981ef5fc13b61ba219cc25/README.md). Its [2D session](https://github.com/obviouslyvoid/obviouslydarwin/blob/6896b02bf687320dbd981ef5fc13b61ba219cc25/docs/devices/s25-fe.md#L59-L76)
on [v0.1.74, based on OneiOS 0.1.72](https://github.com/obviouslyvoid/obviouslydarwin/blob/6896b02bf687320dbd981ef5fc13b61ba219cc25/docs/releases.md#L45-L47) reached Lock Screen and returned
in place. Stable Home remained open. The [original assessment](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/s25-fe.md)
predates the current profile.

## Integration gaps

| Area | Checks still needed |
| --- | --- |
| Host tools | Compare `oneios-tool devices --json` with root and [packaged](../../tools/oneios-tool/crates/oneios-tool/src/build_package.rs) manifests. [verify-host.sh](../../scripts/port/verify-host.sh) still rejects the FE (exit 2). Add [stand-in tests](../../scripts/port/test-verify-host.sh) before relying on it. 2D can lack a render node. Test missing fields, overrides, wrong images and unsupported 3D in [test_hw_backend.rs](../../runtime/bridges/hw/test_hw_backend.rs), [config tests](../../runtime/xnuhost/src/config/tests.rs) and [session/board.rs](../../runtime/xnuhost/src/session/board.rs). |
| OneOS | At `14307865`, [OneiosSystem](https://github.com/akshaynexus/OneOS/blob/143078659e9ca030425e0884398423b881d4badd/app-android/core/model/src/main/kotlin/com/fahadali/oneos/core/model/Oneios.kt#L215-L264) could offer a row by model and SoC and [OneiosImageChoice.choicesOf](https://github.com/akshaynexus/OneOS/blob/143078659e9ca030425e0884398423b881d4badd/app-android/core/model/src/main/kotlin/com/fahadali/oneos/core/model/OneiosTool.kt#L526-L544) selected images independently. Recheck current online, cached and staged rows, strict FE identity, engine prompts, warnings and [OneiosJob.kt](https://github.com/akshaynexus/OneOS/blob/143078659e9ca030425e0884398423b881d4badd/app-android/app/src/full/kotlin/com/fahadali/oneos/session/OneiosJob.kt#L991-L1011) before Android stops. Keep app changes and pin update separately reviewable. |
| Hosted display | The [fork's display measurements](https://github.com/obviouslyvoid/obviouslydarwin/blob/6896b02bf687320dbd981ef5fc13b61ba219cc25/docs/devices/s25-fe.md#L78-L94) tied five-second waits to SurfaceFlinger seeking `CustomFrequencyManagerService` after system_server stopped. If reproduced, evaluate the [fork's CFMS implementation](https://github.com/obviouslyvoid/obviouslydarwin/blob/6896b02bf687320dbd981ef5fc13b61ba219cc25/runtime/display/src/cfms.rs) as an FE-only, session-scoped, no-boost stand-in. Leave existing services intact. Test registration failure and helper exit before One UI restores its service. |
| Hardware | Validate evdev, AAudio, Wi-Fi, battery, brightness and haptics independently with [Treble](../treble.md) where needed. Qualcomm modem and sensor assumptions, [SM8750](../s25.md) KGSL and clock policy, [S26 Exynos](../../profiles/host-galaxy-s26-exynos-s5e9965.toml) settings and [A55](../a55.md)/[A56](../a56-gpu.md) heaps and guest plug-ins are device-specific. |

## Graphics boundaries

**Hosted Metal.** The [fork's driver report](https://github.com/obviouslyvoid/obviouslydarwin/blob/6896b02bf687320dbd981ef5fc13b61ba219cc25/docs/devices/s25-fe.md#L96-L116) identifies amdgpu 3.42,
family 147, ID `0x73a0`, revision `0x02600200`. [gpu3d_amdgpu.rs](../../runtime/xnuhost/src/gpu3d_amdgpu.rs)
labels the shared ID as 540. Require revision-aware fixtures.
**Avoid unqualified `gpuctl amdgpu` and udmabuf imports.** The fork
reported a freeze. Review [selftest.rs](../../runtime/xnuhost/src/gpu3d_amdgpu/selftest.rs), ownership, coherence and fence
retirement first. Its [userptr and split RAM changes](https://github.com/obviouslyvoid/obviouslydarwin/commit/90ab26c9193539793fb30b01b528af4271182802) are fork-specific.

[build_guest.rs](../../tools/oneios-tool/crates/oneios-tool/src/build_guest.rs) and [build_all.rs](../../tools/oneios-tool/crates/oneios-tool/src/build_all.rs)’s `--with-radeon` target
iPhone10,3 20F66. The FE needs an arm64e 24B156 add-on, packaging and
[loader checks](../../runtime/xnuhost/src/gpu3d_amdgpu/addon.rs), plus
Mesa/AIR work beyond [the 540 patch](../../userland/metal-amd/patches/mesa/0007-amdgpu-xclipse540.patch) and [shader cache PR #287](https://github.com/akshaynexus/OneiOS/pull/287).
The [fork's Metal run](https://github.com/obviouslyvoid/obviouslydarwin/commit/660ebd80020464db0b52f60c25c5db889cfd01cc) reached Settings with touch before GPU resets
and reboot. The [subsequent fix](https://github.com/obviouslyvoid/obviouslydarwin/commit/d0945e8bc55460d895dd73ab7dede70f3ad46ab7) still needed verification. Require
compositor submissions, retired fences, correct frames and repeated
clean returns without faults or timeouts.

**Native iKernel.** Without KGSL, [gpuhost](../../runtime/ikernel-gpuhost/src/main.rs) can try vendor Vulkan.
Check extensions, gralloc/DMA-BUF import, modifiers and fences.
[Samsung KMS](../../runtime/xnuhost/src/display.rs) defaults to card0. [Treble discovery](../../runtime/bridges/hw/treble.rs) can find card1.
Confirm panel ownership, sustained scanout and restoration.

## Validation

1. Run [focused host checks](../porting.md#4-test-and-submit-evidence),
   `cargo test --locked --manifest-path runtime/Cargo.toml -p oneios-display`,
   OneOS `:core:model:test` and the fast [runtime](../../runtime/host-tests.sh) and [kernel](../../kernel/tests/host.sh) suites.
2. With authorization, backups and recovery available, collect a
   [private baseline](../porting.md#1-record-the-exact-device-and-collect-a-baseline).
   [hw.rs](../../tools/oneios-tool/crates/oneios-phone/src/hw.rs) reads card0 and omits `ro.soc.model`. Both it and [cpu.rs](../../tools/oneios-tool/crates/oneios-phone/src/cpu.rs)
   read CPU registers 0–7. Use bounded named reads for card1, CPU8–9
   and the SoC. [Topology](../../runtime/bridges/cpu/topology.rs) supports 16 host slots and eight guest vCPUs.
   Verify all ten host cores remain available.
3. [Boot only the selected installation](../build/phone.md#boot-an-installed-system).
   Check `device=galaxy-s25-fe takeover=untested`, actual settings,
   thermal sources and return reserve. For hosted XNU verify executable
   shared memfd and seccomp with `xnuhost --selftest`, `ram=auto`,
   `ram-giveback=0`, prefault and `mlock`. Expect launchd, BackBoard,
   SpringBoard, `gpu: 2D:`, `guest ready:` and sustained display posts.
   Hosted session mode keeps SurfaceFlinger and nonexclusive touch even
   when the switch invokes `--mode takeover`.
4. Verify Lock Screen, Home, keyboard, edge touch, rotation, wake and
   buttons. Compare `frame:`, `input: touch:`, `thermal:` and memory.
   Test `oneios-tool phone return` and the three-second volume chord
   separately. Keep side keys shared. Require [`One UI restored in place`](../../runtime/scripts/oneios_return.sh),
   `inplace`, unchanged boot ID and responsive Android with display,
   brightness, USB, root and services restored. Redact logs before sharing.
