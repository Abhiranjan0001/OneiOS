# Graphics and display

Check the [installed engine](architecture.md#engine-selection), [device](../README.md#devices)
and [graphics bundle](gpu-paths.md) first. For a requested boot, keep the installation,
engine and settings intact. Follow the [phone workflow](building.md#6-on-the-phone).

## Automatic profile graphics

Automatic profiles require iKernel and hardware Metal. `ONEIOS_GPU_UNSUPPORTED`
identifies a [confirmed incompatibility](gpu-paths.md#automatic-profile-graphics).
Track Mali reports in [#549](https://github.com/akshaynexus/OneiOS/issues/549).
Investigate missing helpers and timeouts separately.

For Reims, check the same session in order.

| Log | Evidence |
| --- | --- |
| `reims-vgpu: hardware Metal via Vulkan on` | Hardware Vulkan device selected |
| `gpu-host: hardware Metal ready on @oneios-ikernel-gpu` | GPU service ready |
| `ikernel: scanout: first flip committed` | KMS accepted a frame |

Verify visible content, input and return separately. For a requested capture use
`oneios-tool phone screenshot --out PATH`. The [SDR snapshot](../runtime/ikernel-gpuhost/PROTOCOL.md#one-shot-screen-snapshot)
precedes panel calibration.

## Hosted XNU graphics

Trace the [installed Metal bundle](gpu-paths.md#hosted-xnu-graphics), [guest driver](gpu-kernel.md)
and [host renderer](gpu-host.md). Older Turnip measurements apply to those bundles.

## Choose a reference

| Task | Guide |
| --- | --- |
| Trace native queues, power and scanout | [iKernel GPU host](gpu-native.md), [wire protocol](../runtime/ikernel-gpuhost/PROTOCOL.md), [HDR](hdr.md) |
| Check a hosted path | [Metal build](../userland/metal/README.md), [Xclipse](a56-gpu.md), [display helper](../runtime/display/README.md) |
| Check a Gunyah guest | [Guest plug-in](gpu-paths.md#gunyah-guest-plug-in), [VM setup](gunyah.md) |
| Compare refresh, submissions and flips | [Frame pacing](gpu-pacing.md), [handoff](idroid-frame-handoff.md), [device measurements](gpu-measurements.md) |
| Investigate older results | [Metal integration](gpu-metal.md), [November port review](ports-2026-11-25-gpu.md) |

## Compare performance

Match phone, engine, build, workload, sampling interval and temperatures.
Keep stalls and drops. Compare guest submissions, compositor activity and panel
flips. Follow the [S24 Ultra release check](../CLAUDE.md#verification) for default changes.

## Section directory

Older section links point to the corresponding chapter below.

### Graphics engines and device requirements

- <a id="gunyah-guest-plug-in"></a>[Gunyah guest plug-in](gpu-paths.md#gunyah-guest-plug-in)

### Hosted XNU rendering and memory

- <a id="1-the-path"></a>[1. The path](gpu-host.md#1-the-path)
- <a id="2-host-side-runtimexnuhost"></a>[2. Host side](gpu-host.md#2-host-side-runtimexnuhost)

### Frame pacing and display timing

- <a id="s24-ultra-frame-pacing-during-the-24b156-upgrade-2026-12-04"></a>[S24 Ultra frame pacing during the 24B156 upgrade](gpu-pacing.md#s24-ultra-frame-pacing-during-the-24b156-upgrade-2026-12-04)

### Hosted GPU tests and guest kernel

- <a id="3-tests-on-the-pc"></a>[3. Tests on the PC](gpu-kernel.md#3-tests-on-the-pc)
- <a id="4-gpuctl-the-check-on-the-phone"></a>[4. gpuctl device check](gpu-kernel.md#4-gpuctl-the-check-on-the-phone)
- <a id="5-guest-kernel-kernelpatchesoneios-hosted"></a>[5. Guest kernel](gpu-kernel.md#5-guest-kernel-kernelpatchesoneios-hosted)
- <a id="6-not-done"></a>[6. Original bring-up gaps](gpu-kernel.md#6-original-bring-up-gaps)

### Metal plug-in build and integration history

- <a id="7-the-metal-plug-in-userlandmetal"></a>[7. The Metal plug-in](gpu-metal.md#7-the-metal-plug-in-userlandmetal)

### Native GPU host and scanout

- <a id="native-ikernel-kgsl-idle-boost"></a>[Native iKernel KGSL idle boost](gpu-native.md#native-ikernel-kgsl-idle-boost)
- <a id="native-aod-input-and-wake-latency"></a>[Native AOD input and wake latency](gpu-native.md#native-aod-input-and-wake-latency)
- <a id="radeon-air-shader-reuse-and-persistent-cache"></a>[Radeon AIR shader reuse and persistent cache](gpu-native.md#radeon-air-shader-reuse-and-persistent-cache)
- <a id="native-guest-graphics-backports"></a>[Native guest graphics backports](gpu-native.md#native-guest-graphics-backports)

### Device graphics tests and regressions

- <a id="native-android-gpu-port-15-december-2026"></a>[Native Android GPU port, 15 December 2026](port-handoff/gpu-patches.md#s24-ultra-validation)
- <a id="native-android-gpu-port-26-december-2026"></a>[Native Android GPU port, 26 December 2026](gpu-measurements.md#native-android-gpu-port-26-december-2026)
- <a id="s24-ultra-swap-pacing"></a>[S24 Ultra swap pacing](gpu-measurements.md#s24-ultra-swap-pacing)
- <a id="s24-ultra-release-check-on-15-december-2026"></a>[S24 Ultra release check on 15 December 2026](gpu-measurements.md#s24-ultra-release-check-on-15-december-2026)
- <a id="upright-display-on-a-sideways-panel-galaxy-z-fold5-inner-screen-issue-396"></a>[Upright display on a sideways panel](gpu-measurements.md#upright-display-on-a-sideways-panel-galaxy-z-fold5-inner-screen-issue-396)
- <a id="ikernel-maps-rendering-464-and-468"></a>[iKernel Maps rendering](gpu-measurements.md#ikernel-maps-rendering-464-and-468)
