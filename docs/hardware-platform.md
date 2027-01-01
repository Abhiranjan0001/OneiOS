# Device profiles and shared bridges

[Hardware diagnostics](hardware.md) · [Device coverage](../README.md#devices) · [Porting](porting.md)

Use `oneios-tool devices --json` for named profiles. For a phone report,
compare `oneios-tool phone status` and `oneios-tool phone conf show`
with the `host:` and `hw:` lines from the same session. A profile identifies
defaults. Check the exact model, engine, build and symptom before citing
a [phone result](../CONTRIBUTING.md#report-a-device-test).

## 0. Driver and bridge inventory

Hosted XNU pairs [guest drivers](../drivers/README.md) with
[Android bridges](../runtime/bridges/README.md). [Native iKernel](native-runtime.md)
uses per-process interfaces and host services. Compare the appropriate ends.

| Function | Hosted transport | Hardware or service |
|---|---|---|
| [CPU](#1-cpu), [GPU](#2-gpu) | cpufreq MMIO, virtio-gpu | Linux scheduler, KGSL or amdgpu |
| [Wi-Fi](hardware-wifi.md), [AirDrop](hardware-airdrop.md) | virtio-net, `en0` and `awdl0` | AF_PACKET, nl80211, supplicant and Wonder |
| [Bluetooth](hardware-bluetooth.md) | H4 over the bridge | HIDL or AIDL controller |
| [Audio](hardware-audio.md), [haptics](hardware-haptics.md) | virtio-snd, Actuator and bridge | AAudio, evdev or IVibrator |
| [Touch, pen and sensors](hardware-input.md) | virtio-input, HID, backlight service | evdev, sysfs, SSC |
| [Battery and thermal](hardware-power.md) | IOPMPowerSource and OneiOSThermal | Power supplies, thermal zones and HALs |
| [Camera](hardware-camera.md), [video](hardware-video.md) | Control channel, frame rings and virtio-media | Camera3, Camera2 NDK and MediaCodec |
| [Cellular](cellular.md) | Baseband channel | Modem interfaces vary by engine and profile |

The [control channel](../drivers/bridge/oneios_bridge_proto.h) carries
small messages over `/arm-io/bridge`. Optional [KeyMint wrapping](keystore-tee.md)
uses a pre-provisioned alias and clears returned slots. See
[AppleKeyStore selectors](../kernel/patches/oneios-hosted/keystore/README.md)
for the software compatibility and file protection limits.

### Host-tested interfaces

- [Native USB mux](usb.md) adds a FunctionFS bulk interface alongside adb
  during opt-in iKernel takeover. Verify enumeration, Trust, pairing and
  rollback on the phone.
- [Mac pointer reports](../runtime/ikernel/PORTING.md#mac-panel-motion)
  use the native panel socket. IOHIDSystem stores 16.16 Trackpad pointer
  and scroll values in the session's shared input queue across processes.
  External mice retain their own properties.
- [Display release callbacks](../kernel/patches/oneios-hosted/display/OneiOSRelbufInfo.h)
  on 24B156 require `oneios-display-relbuf=1`. Keep the default off pending
  S24 Ultra A/B boots. Patch 0128 guards arm64e `IOUserClient` hooks.
  `SupportRelbufInfoCb` uses notification 7, selector 72 and a lock-free
  five-word reply (swap ID and two low/high time pairs) via
  `sendAsyncResult64WithOptions` with `kIOUserNotifyOptionCanDrop` on retirement.

### S24 Ultra baseline

[SM-S928B, 12 November 2026](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/hardware-platform.md#L70-L121),
Linux-built `kernel.kc` 9476a867, USB, full battery. The 0.1.7-dev lock
screen was idle for about six minutes. The 0.1.6 Home Screen followed
four sessions in 40 minutes. The hotter start and CPU limits confound
direct runtime comparisons.

| Measurement | One UI idle | Lock screen | Home Screen | One UI one minute after session 3 |
|---|---:|---:|---:|---:|
| CPU / GPU / DDR / XO, °C | 29.3 / 26.8 / 27.7 / – | 60.6 / 50.6 / 53.2 / 43.5 | 51.7 / 45.5 / 47.7 / 41.0 | 64.5 / 54.5 / 56.7 / 44.8 |
| Battery, °C | 23.6 | 36.8 | 35.7 | 34.9 |
| GPU, MHz | 231 | 1000 at 0% busy | 231, ceiling 500 | 231 |
| Frames per 10 s, mean render time | – | 0–9, 8–24 ms | 0–20, 22–69 ms | – |
| Swaps, median / longest gap | – | 124, 0.76 / 60 s | 174, 0.17 / 77 s | – |
| Touch events / HID reports / contacts | – | 6165 / 1463 / 39 | 2751 / 757 / 7 | – |

The previous day's 0.1.6 run reached 224–544 frames per 10 s with the
same kernel, Data store and seed. Cause unresolved. CPU load rose from
6.6 at 2265.6/3148.8/2956.8/3340.8 MHz to 8.0 with ceilings of
1689.6/2035.2/1920/2035.2 MHz. Both runs dropped zero touch events, yet
the volume-key return chord failed in sessions 3–5. Always verify the
[return path](../CLAUDE.md#protect-the-return-to-one-ui) separately.

## 1. CPU

On the SM8650, [stock DT lines 419–660](https://github.com/samsung-sm8650/android_kernel_samsung_sm8650-devicetrees/blob/2f6a9734e556f2f7680b0094bec4ad4671157f8b/qcom/pineapple-v2.dts#L419-L660)
identify `qcom,kryo` cores. The runtime's EPSS frequency tables and Linux
capacities differ from DT capacity units. All eight reported `paca` and `pacg`.

| CPU | Core | DT capacity | Cluster / frequency domain | Linux capacity | Observed max kHz |
|---|---|---:|---|---:|---:|
| 0–1 | Cortex-A520 | 1024 | 0 / 0 | 369 | 2265600 |
| 2–4 | Cortex-A720 | 1792 | 1 / 3 | 897 | 3148800 |
| 5–6 | Cortex-A720 | 1792 | 2 / 1 | 842 | 2956800 |
| 7 | Cortex-X4 | 1894 | 3 / 2 | 1024 | 3398400 |

### Host placement

[Topology](../runtime/bridges/cpu/topology.rs) reads `cpu_capacity`, clock
limits, available and boost frequencies, `related_cpus`, MIDR and caches.
Rank by capacity or top frequency if unavailable. Lowest rank is E when
ranks differ, except Oryon (implementer `0x51`, part below `0x800`).
Older Kryo 260 parts `0x800/801` still distinguish Gold and Silver.

1. `CpuPlan::make_with` puts E first. Use all E when fully provisioned,
   otherwise about one per four vCPUs, at least one if available, before
   oversubscribing P. A single vCPU is P. Mixed-speed all-P hosts may
   lend the slowest cores as E while keeping one P. Identical cores stay P.
2. [Session setup](../runtime/xnuhost/src/session/bridges.rs) assigns the
   actual core's table and caches. Fast-first puts the prime core on the
   first P vCPU. `sched_setaffinity` applies pinning or class masks to both
   vCPU and iOS threads. The set-bit scan follows YMGPwcca/OneiOS `5b764230`.
   If `core_ctl` can isolate idle cores, cluster masks avoid forced CPU 0
   placement unless the profile explicitly pins through isolation.
3. A cpufreq write requests `uclamp.min = capacity × kHz / max_kHz`,
   bounded by 1024. The lowest entry releases the request. Linux controls
   actual clocks. Lower both clamps atomically under a thermal ceiling,
   accounting for 64-unit rounding. Seven of eight vCPUs rejected a
   max-only reduction to 448 in Boot 11. Check `bridgectl cpu` for host
   placement and permission to apply clamps.

### Hosted scheduler

[The guest](../drivers/cpu/README.md) uses AMP and Edge. Without CLPC,
the old E→P `no_spill` left both E cores saturated while P stayed 85–99%
idle. In the [hosted patch series](../kernel/patches/oneios-hosted/series)
0089 runs scheduler completion after the last CPU registers. Then 0085
permits migration and steal with scheduling latency weights 0 µs for
fixed through default, 64 for utility and 1000 for background. Check
`oneios-smp:` then `oneios-edge:`. `oneios-edge-spill=0` restores old
behavior, `1` excludes background and `2` includes it.

Patch 0115 changes preferred and boosted P classes by bit number.
`0x188` covers realtime, UI and above-UI. `0x3c8` adds default and
user-initiated work. S24 Ultra, S23 and Mi A3 use the latter. Explicit
`boot-args-add=oneios-cpufreq-classes=...` wins. Mi A3 LaunchServices
seeding ran over 2.3 h on A53s (capacity 572) while A73s (1024) were
34–77% idle. Confirm `oneios-cpufreq:` and `perf: qos:` on the target.

## 2. GPU

Check the [installed graphics path](gpu-paths.md), [host renderer](gpu-host.md)
and [stock DVFS limits](s24u-firmware-mining.md) independently.
The [first S24 Ultra run](gpu-kernel.md) identified Adreno 750 v2, KGSL
`0x43051400`, GPU ID 6770, 3072 KiB GMEM, msm protocol 1.12, one priority
and VBO support. The 1 GHz device exposed `/dev/kgsl-3d0`, `/dev/udmabuf`
and system and Qualcomm system, display, camera, secure, sp-hlos and qseecom heaps.

- Split udmabufs above 64 MiB or 1024 adjacent-page runs (`size_limit_mb`
  and `list_limit`). These limits apply to each object.
- A VBO covering [the full 256 GiB aperture](https://github.com/samsung-sm8650/android_kernel_samsung_sm8650-modules/tree/3e11ddcb2b63ce5af65e229e4f340ba6221bddee/qcom/opensource/graphics-kernel)
  (`0x4000000000`–`0x8000000000`) left a 16 KiB import failing with ENOMEM.
  `Skipped access check` did not show a permission denial. Preserve address
  headroom and compare `gpuctl routes` results for udmabuf, system,
  qcom,system and GPUOBJ_ALLOC before blaming the exporter.

## 7e. Samsung, Treble and automatic backends

[Backend selection](../runtime/bridges/hw/hw_backend.rs) applies per bridge.
`hw-backend-<bridge>` overrides `hw-backend`. Both accept `samsung`,
`treble` or `auto`. The built-in default is Samsung with fallback off.
[Automatic resolution](../runtime/bridges/hw/treble.rs) uses Treble for
non-Galaxy rows, rows selecting Treble and unknown non-Samsung Android
phones. Samsung model prefixes `SM-`, `SC-`, `SCG`, Samsung SoC manufacturer
or absent Android properties otherwise select Samsung.

Unknown non-Samsung Android hosts default to Treble with fallback.
Unlisted Samsung phones default to Treble haptics and fallback when
unconfigured. A bridge missing its Treble interface may use the supported
fallback with `hw-backend-fallback=1`. Check `hw: <bridge>: backend` and
the reason for each fallback. [Treble discovery](treble.md) distinguishes
declared interfaces from working services.

| Bridge keys | Samsung | Treble or shared implementation |
|---|---|---|
| `backlight` | Panel range, sec touch and pen ICs | [Named nodes](../runtime/bridges/brightness/README.md), no vendor IC writes |
| `battery`, `thermal` | Power supplies, zones, `lrp` | [Health](../runtime/bridges/battery/README.md) and [thermal](../runtime/bridges/thermal/README.md) HALs, file fallbacks |
| `haptics` | evdev FF | [Vibrator HAL](hardware-haptics.md) |
| `touch`, `keys` | evdev capabilities | Same. Never grab side keys. |
| `wifi`, `bluetooth` | `wlan0`, Bluetooth HAL | Discover station name. Both support AIDL and HIDL. |
| `audio`, `encoder` | AAudio and MediaCodec | Same |
| `camera` | `internal/0` preferred | [Provider discovery](../runtime/bridges/camera/README.md) |
| `display` | DRM card0 or SHM | Connected internal DRM panel or SurfaceControl |

<a id="7h-the-host-device-host-device-2026-11-21"></a>

## 7h. The host device

[The compiled table](../runtime/bridges/hw/host_device.rs) supplies runtime
defaults. `profiles/host-*.toml` records port evidence. The
[device manifest](../devices.json) matches `oneios-tool devices --json`
and packaged `lib/devices.json`. [A test](../tools/oneios-tool/crates/oneios-phone/src/devices.rs)
checks the committed copy. Before staging, OneOS can read the
[published manifest](https://raw.githubusercontent.com/akshaynexus/OneiOS/main/devices.json).
Its contents can differ from a local build.

1. `host-device=auto` reads `ro.product.model`, `ro.product.device`,
   `ro.board.platform`, `ro.soc.model` and `ro.soc.manufacturer` once.
   `host-device=none` skips detection. A named row forces that profile but
   still reads facts for the log. Unknown names fail at startup.
2. Check protected combinations first. A35, S22+/Ultra, S24 Exynos and
   S25 FE require matching model, device and SoC. S22 and RedMagic 11 Pro+
   require the board too, RedMagic also QTI. For example, `SM-S731*` needs
   `r13s` and `s5e9945` so an A56 reporting that model cannot inherit S25 FE
   defaults. Other rows prefer a model prefix with matching hardware, then
   a prefix alone, then a matching codename.
3. Only incomplete identities fall back to SoC, `/sys/devices/soc0/machine`,
   platform and `/proc/device-tree/compatible`. `soc_id` is diagnostic.
   A complete unmatched model and codename (nonempty, neither `unknown`)
   yields `automatic (untested)`. The profile may reuse safe sensor, panel
   and RAM settings. A connected internal mode (240–8192 each axis)
   supplies fallback dimensions. Use Treble display on non-card0 or
   drm-amdgpu. Require [live iKernel hardware Metal](gpu.md#automatic-profile-graphics).
   Keep the 55 °C [battery return and latched cap](hardware-power.md).
4. [Config merging](../runtime/xnuhost/src/config.rs) respects explicit
   options over profile defaults and built-ins. Check `not taken` in
   `host:`, including grouped frame dimensions and scale. Profile variables
   never overwrite a supplied environment value. `xnuhost --host-info`
   reports `takeover=yes` or `untested`. Automatic profiles stay out of the
   manifest. Neither a match nor a community boot establishes support.

For offline replay, `host-props=FILE` accepts `[key]: [value]` or
`key=value`. `host-root=DIR` supplies sysfs and proc fixtures. The tools
read `ONEIOS_HOST_DEVICE`, `ONEIOS_HOST_PROPS`, `ONEIOS_HOST_ROOT`,
`ONEIOS_HW_BACKEND`, `ONEIOS_HW_BACKEND_<BRIDGE>` and `ONEIOS_HW_FALLBACK`.
From `runtime/` run `cargo test --locked -p onebridges host_device` and
`cargo test --locked -p xnuhost --lib host_device` for matching and merging.

### S24 Ultra

`SM-S928*` covers global `SM-S928B`, US `SM-S928U` and `SM-S928U1`, Canadian
`SM-S928W`, Korean `SM-S928N` and Chinese `SM-S9280`. A profile match alone
does not validate a variant.
The B supplied the reference measurements. [OneOS issue 128 evidence](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/hardware-platform.md#L431-L445)
shows Canadian XAC firmware `S928WVLU6EZIF` reporting US vendor model
`SM-S928U` and bootloader `S928USQU6EZIF`. Detection uses the product model.
Confirm panel, keys, pen, zones and HALs on each variant. Japanese SC-52E
and SCG26 need a matching codename with a complete identity.

The row keeps `gpu-level=hold`, 1200 ms animation hold and 250 ms UI hold
in takeover, 20 Hz sensors, 2048 MiB return reserve, `thermal-cap-uclamp-max=640`
and 30 s dwell. DRM takeover on confirmed SM-S928 adds `gpu-kgsl-ui-rb=1`.
A matching switch can honor `takeover-display=drm` with a DRM card and
no display override. Older switches can retain SHM. The default parallel
CPU copy avoids delayed flush acknowledgments from experimental
`display-drm-gpu-blit=1`.

- Boot 11 with `ONEIOS_CPU_FAST_FIRST=1` and `ONEIOS_CPU_PIN_CORE_CTL=1`
  reduced first frame 79 → 44 s and host IRQ CPU 47–64% → 12–25%.
  Scroll reached 45–49 fps with
  10.5 ms median and touch reads averaged 48–86 µs. Wi-Fi ring drops
  fell from four to zero.
- [Boot 15k/15l](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/hardware-platform.md#L417-L420) settled at 114–168% CPU, case 30.2 °C,
  SoC 37–57 °C and zero thermal bounces. Issue #133's earlier settings
  reached 740% CPU, 50.5 °C and 26 bounces. With fault-around disabled,
  Boot 15k had 5.1 million TLB fills per 30 s. The row now requests eight.

## Galaxy S25 (SM-S931B, SM8750)

See [S25 variants](s25.md). The base `pa1q` uses a 1080×2340 panel
(`PA1_S6E3FAE_AMB616FL03`), 34 dp
(102 px) corners, built-in keys and HAL SKIN with file fallback
(NoNameBuilder `120df342`, `23b9b85f`, `9bed1282`). These settings cannot
establish a fix for delayed GPU startup or hard resets in #149.
The Plus (`pa2q`) has 1440×3120 and Treble vibrator with evdev fallback.

The Ultra (`pa3q`) uses 1179×2556 at 3× and 60 Hz on a 1440×3120 panel.
Leave its 12750 backlight range uncapped until its manual top is measured.
YumikoHayamato and DriftCore647 supplied [phone evidence](s25-ultra-performance-backport.md).
`ONEIOS_CPU_ALL_P=1` keeps eight Oryon P vCPUs. With slower cores lent
as E, maximum wake waits reached 140–630 ms and 20,000–28,000 spill
preemptions per 30 s were missed. In CPU order the first P carried
31–38% UI work against 10–17% on the 4.47 GHz primes. See also
[AV1 header handling](hardware-video.md#galaxy-s25-ultra-av1-playback).

### Other profile constraints

- [S26](s26.md), `m1q` (burugou05-wq `e85405f1`). The 1179×2556 canvas
  at 3×, artwork 2556 and 39-point corners prevent clipping at 120 Hz on
  the 1080×2340 panel. Use deadline pacing, 400/100 ms holds, clamp 320
  and 60 s dwell. Do not apply these to Exynos `m1s` (2D fallback).
- S26 Ultra `m3q` (YMGPwcca). One UI ceilings, 60 Hz, 5 mm rim on a
  157 mm panel, manual brightness limit 2300 of 12750, audio probe prefill
  and processed YUV. `EVIOCSFF` returned EINVAL, so haptics use Treble.
- [S23](s23.md), `dm1q`. The SM-S911B hosted port retains 1536 MiB reserve
  for 8 GB RAM. `cpu-pin-core-ctl=0` overrides the profile environment.
- Galaxy A-series iKernel is unsupported. For hosted [A35](a35.md),
  [A55](a55.md) and [A56](a56.md), 720×1560 at 2× preserves 360×780
  points with 56% fewer pixels. Keep the 4 s logd return window.
  A35 uses 2D. [Radeon](a56-gpu.md) requires matching plug-in and self-test.
  A55 `ram-heap=1` avoids a kernel panic importing udmabuf into sgpu.
- [Mi A3](laurel-sprout.md), `laurel_sprout` (iOSPlus10 `b2ffcac`).
  ARMv8.0 lacks PAC, LSE and RCpc. Linux 4.14 lacks udmabuf and KGSL VBO.
  Keep 1024 MiB for SVM graphics and 512 MiB for return. Treble standalone
  reached the 24B156 lock screen with Adreno 610.

## 8. Sources

| What | Repository and commit |
|---|---|
| Stock device trees (decompiled): CPUs, haptics, audio, Wi-Fi, Bluetooth, camera slots | [samsung-sm8650/android_kernel_samsung_sm8650-devicetrees@2f6a973](https://github.com/samsung-sm8650/android_kernel_samsung_sm8650-devicetrees/tree/2f6a9734e556f2f7680b0094bec4ad4671157f8b) (`samsung/e3q_eur_openx_w00_r09.dts`, `qcom/pineapple-v2.dts`) |
| Samsung's kernel source: CS40L26 and sec_vib_inputff drivers, `e3q_defconfig`, `drivers/optics/stk6d2x*.c` (the light sensor) | [samsung-sm8650/android_kernel_samsung_sm8650@809f7ed](https://github.com/samsung-sm8650/android_kernel_samsung_sm8650/tree/809f7edaad95be2f60ce09f577fe5104d8940214) |
| Common device tree: HAL binaries (Bluetooth HIDL 1.1, vibrator service, camera provider, sensor modules) | [samsung-sm8650/android_device_samsung_sm8650-common@48c66f6](https://github.com/samsung-sm8650/android_device_samsung_sm8650-common/tree/48c66f6543b31784fce4e7d23ea855897f18ce6e) |
| e3q device tree: Wi-Fi and Bluetooth firmware names | [samsung-sm8650/android_device_samsung_e3q@fb2ba30](https://github.com/samsung-sm8650/android_device_samsung_e3q/tree/fb2ba3010d59c0f38ddf81aef7fd9c78e2172860) |
| Other trees seen, not used: Samsung OSS builds with KernelSU, the Gunyah kernel | `YuzakiKokuban/android_kernel_samsung_sm8650` (7c7f8dd), `Andy312432/android_kernel_samsung_sm8650_gunyah` (bacbd93) |
| iOS-side ports | iOSPlus10 (local, read-only): `patches/laurel/xnu/2700-laurel-pmi632-haptics.patch`, `2600-laurel-bluetooth-wcn3990.patch`, `docs/laurel_sprout/{haptics,bluetooth,camera,audio}.md` |
| Historical guest pin | UniXNU-droidvm `f9121cd`. Check [current pins](references.md). |
| Cross-port research and licenses | [Hardware survey](ports-2026-11-25-hw.md), covering ios-redfin, ios-guacamole, UniXNU-sheng, UniXNU-droidvm and Jesvi-iOS. |
| SM-S928B | [Board notes](agents.md) and [original profile evidence](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/hardware-platform.md#L413-L450). |
