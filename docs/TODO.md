# OneiOS engineering follow-up

Check [current issues](https://github.com/akshaynexus/OneiOS/issues),
[device status](../README.md#devices) and the affected release before
using an older report. Match the model, ROM, engine, iOS build, app and
runtime. Start with saved logs. Report host checks and device evidence
separately. Keep private logs, media and identifiers out of public reports.

[Device reports](#device-reports) · [Camera](#camera) · [AirPlay](#airplay) ·
[Hardware bridges](#bridges-follow-project-treble--gsi-standards-where-a-hal-is-reachable) ·
[Builds and updates](#builds-and-updates)

## S24 Ultra playback and performance (PR #708)

[PR #708](https://github.com/akshaynexus/OneiOS/pull/708) tracks the SM-S928B on iKernel, iOS 27.3 `24C69`.

- [x] Confirm [native Radio and Library failures](guest-services.md#apple-music-subscription-lookup-on-the-s24-ultra)
  separately from local speaker playback.
- [x] Recover Video Filter and finish a Geekbench 7.1.0 Metal run with eight nonzero workloads. The score rose from 149 to 325.
- [ ] Rerun all 11 workloads after the [GPU memory and writeback changes](gpu-paths.md#shared-region-pressure-and-writeback).
  Check Photo Filter, Feature Matching and Path Tracer for zero throughput and recheck Fluid Simulation.
- [ ] Measure single-core and multi-core performance after the
  [worker changes](../runtime/ikernel/PORTING.md#dispatch-worker-reuse) under comparable thermal conditions.
- [ ] Verify authorized Radio and Library playback with nonzero speaker output.

## Device reports

These are regression checks from [December 2026 reports](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/TODO.md#after-01100-open-work-2026-12-19).
A later fix or a boot on another model does not establish recovery on
the reporting device.

### Galaxy S23

- **iKernel startup, [#414](https://github.com/akshaynexus/OneiOS/issues/414).**
  One S23 on kernel 5.15 booted 0.1.93, 0.1.94 and 0.1.96, then stalled
  twice on 0.1.97. An S24 Ultra on kernel 6.1 booted 0.1.97. On the S23,
  BackBoard started but opened neither HID nor display. Compare
  `panel link on` with
  [the one-restart path and stacks](native-supervision.md#backboard-that-never-opens-its-input-devices).
  [The initial recovery](https://github.com/akshaynexus/OneiOS/commit/3a580453)
  restored a finite stack limit. [Post-HID recovery](https://github.com/akshaynexus/OneiOS/commit/fcc8c7ae5)
  also handles zero swaps on 24B156. The original cause remains unproven.
  The historical comparison range is `v0.1.96..v0.1.97`, including
  [the iDroid update](https://github.com/akshaynexus/OneiOS/commit/5c44959a).
- **Hosted heat limits, [julfy-0's #402](https://github.com/akshaynexus/OneiOS/pull/402).**
  Compare `thermal:` and `frame:` at equivalent loads. The base
  [`galaxy-s23` row](../runtime/bridges/hw/host_device.rs) changed
  `thermal-cap-uclamp-max` from 448 to 640 and `thermal-cap-dwell-ms`
  from 120,000 to 30,000 ms. Separate these from the [affinity change](s23.md#base-s23-results)
  and Android takeover battery cap.

### Galaxy S24 Ultra

[Report #415](https://github.com/akshaynexus/OneiOS/issues/415) covers
several independent faults. Check each route separately.

- **AirDrop.** On 0.1.97 at 5220 MHz, 3 RX versus 1,586 TX in 60 s fits
  a possible 50 ms retune delay in a 65.536 ms slot. [Native scheduling](airdrop.md#listening-on-the-station-channel)
  now sends all 16 slots. Later [buffer fixes](https://github.com/akshaynexus/OneiOS/commit/b2aebb085)
  addressed `E2BIG`. Require increasing `rx act` beside a peer, one file
  each way and Wi-Fi throughput with the share sheet open. After native
  validation, assess full-sequence scheduling for [hosted XNU](../kernel/patches/oneios-hosted/net/OneiOSAwdl.cpp),
  which still sends `OW_AWDL_CHANNEL` per change.
- **Share sheet.** The watchdog ended Photos twice on 0.1.97. The
  log lacked a stack. Use the [watchdog's main-thread stack](native-supervision.md#an-app-that-ioss-watchdog-ends)
  on a recurrence. A radio fix alone cannot explain the hang.
- **Microphone.** Voice Memos stopped immediately and Siri heard nothing
  on 0.1.99 after [volume and service changes](https://github.com/akshaynexus/OneiOS/commit/2bcd9dc1).
  [iDroid #609](https://github.com/tiann/iDroid/pull/609) recorded without
  that volume control. Check the signed driver and FIFO opens, guest
  demand, host start time, PCM peak and audible playback in that order.
  Follow [recording and privacy checks](hardware-audio-capture.md#check-a-recording)
  with consent. Test Siri separately. [24C69 spatial capture](hardware-audio-capture.md#ikernel-voice-memos-stops-immediately-on-24c69)
  has its own failure mode.
- **S Pen.** The 0.1.97 log recorded pen removal 0.2 s after selecting
  Volume Up and no sent key in the next 10 s. Distinguish `BTN_STYLUS`
  while hovering from a remote Bluetooth press outside digitizer range.
  [The reader](../runtime/xnuhost/src/ikernel_host/pen_link.rs) handles
  ordered edges. Check Settings and Action Button hold/release on HID
  `0x0B/0x2D` against the [S26 Ultra result](s26.md#s-pen-side-button-from-ios-2026-12-17).
  Retaining the chosen mapping across sessions remains open. It starts
  at `none` today.

### Galaxy S26 Ultra

[Report #417](https://github.com/akshaynexus/OneiOS/issues/417) showed
20–28 ms frames on 0.1.99. At a nominal 100%, `max_gpuclk` read
160 MHz. [PR #419](https://github.com/akshaynexus/OneiOS/pull/419)
corrected 32-bit shell overflow by dividing before multiplying in
[`soc_gpu_write`](../runtime/scripts/oneios_switch.sh). Compare both saved
GPU limits and `S26_SOC_GPU: 100% of top` against 1,300,000,000 Hz on
that phone, then check for frames under 16 ms. Opening Camera coincided with 334
background processes killed under memory pressure. Check memory and
frame lifetimes before attributing these kills to the clock issue.

### Galaxy Z Fold5

[Report #416](https://github.com/akshaynexus/OneiOS/issues/416) used
0.1.98. Check [the later Fold5 fixes](https://github.com/akshaynexus/OneiOS/pull/447)
against the same symptoms on `SM-F946`.

| Symptom | Evidence needed |
| --- | --- |
| Audio | After MMAP start failure, verify [mixer fallback](hardware-audio.md#when-aaudio-stalls) and audible output. For recording, the log had `mic: on` but no `iOS started recording` demand marker. Check [FIFO access](hardware-audio-capture.md#native-microphone). |
| Torch | Verify `torch link: connected (backend camera-helper`, visible light, switch-off and [return](../runtime/bridges/camera/README.md#flashlight-and-safe-return). |
| Rear camera | Both starts timed out after 8,000 ms. Front opened without RAW16. Rear defaults to YUV. Check `hal: configured cam 0`, preview and a saved photo. A [blocked sensor-manager lookup](../runtime/bridges/camera/README.md#provider-lifecycle-and-buffers) can also stall the provider. RAW16 causality remains uncertain. |
| Heat and stutter | Identify what restores `cpufreq_max_limit` to `1843200` and correlate it with actual clocks and temperature. |
| AirDrop | The log found no Wonder radio. [Verify radio support](hardware-airdrop.md) before investigating transfers. |

## Camera

S24 Ultra saved JPEGs on four rear routes and the front camera.
[Camera verification](camera-todo.md) distinguishes that result from
RAW16 development. Confirm a saved, correctly processed photo per lens,
near/far focus, exposure, zoom during capture, bursts, movie cadence and
genuine higher-resolution detail. Repeat on other supported hardware.

## AirPlay

On S24 Ultra 24C69, Safari played YouTube Music on a TV. Mirroring
recovered from a frozen or corrupt picture but remained slow. Direct
video playback was reported once. [Verify each route](airplay-todo.md)
with synchronized audio, seek, reconnect, rotation, frame drops and
track changes past the former 100 s timeout.

<a id="bridges-follow-project-treble--gsi-standards-where-a-hal-is-reachable"></a>
## Hardware bridges and session costs

- For each [new port](porting.md), check whether a vendor HAL remains
  reachable without system_server. Prefer a stable HAL where it works.
  Document why haptics, backlight, touch or networking need a direct
  device on a given profile. [Backend selection](hardware-platform.md#7e-samsung-treble-and-automatic-backends)
  varies by bridge. KGSL and DRM are kernel interfaces.
- The S24 Ultra can read front ambient light through
  [Qualcomm SSC over QRTR](../runtime/bridges/sensors/virtio_motion.rs).
  [Rear evdev](../runtime/bridges/brightness/README.md#the-light-sensor)
  is a fallback. Compare actual light, lux, True Tone and CoreBrightness.
  A zero rear reading alone does not establish a missing sensors HAL.
  Evaluate AIDL on devices without usable sensor-hub access.
- [Property waits, service stops and DRM](plan-ios-first-session.md)
  are implemented. Use the three process captures to quantify savings
  and identify blocked HALs on each ROM. Preserve the stock kernel,
  security protections, independent key readers and in-place return.
- [S24 Ultra load measurements](hardware-power.md#diagnose-sustained-load)
  showed 94–96 °C junctions below the 108 °C passive trip, a case near
  47–50 °C and cap changes every 60–90 s. Compare `oneios-tool log thermal LOG`
  reports for `ONEIOS_THERMAL_SOC_TRIPS=1` with two or three
  `ONEIOS_THERMAL_SOC_SAMPLES` and for `thermal-cap-dwell-ms` separately.
  Evaluate guest or PerfPowerServices dwell only if the host comparison
  supports it. Require [S24 Ultra device A/B evidence](../CLAUDE.md#verification)
  before changing release defaults. At 55 °C battery temperature or above
  every takeover must request return and retain a 60% or stricter CPU
  ceiling until return.

## Builds and updates

A [normal boot](build/phone.md#boot-an-installed-system) preserves the
installed engine, image and Data. Building, deploying, updating one
component, replacing a system and deleting a copy require separate scope.

- **Manager.** [OneOS `3e64523b`](https://github.com/akshaynexus/OneOS/commit/3e64523b)
  passed 854 host JVM tests (516 model, 335 root, 3 app). Check the
  [installed revision](../oneos/interface.md) for issue progress,
  comments, three-step upload, crash fallback, redaction and the
  `ikernel-features` checklist. Never submit a report without authorization.
  Verify new 27.3 installs and [27.2.1 storage management](../oneos/protocol.md#native-iphone-storage)
  independently. Deleting the old copy is destructive.
- **Gunyah.** On eligible hardware, verify progress, retry to ready,
  `data.img` preservation and native 24B156 and 24C69 boots separately.
  [Guest preparation](gunyah.md#on-phone-setup-with-the-guest-kit)
  can hard-link installed Format 1 volumes. It still needs the
  kernelcache, device tree and BuildManifest from the IPSW. An unpacked
  iKernel root cannot supply these volumes. Locked Samsung SM8650 remains
  blocked.
- **Phone image creation.** [The packaged tool](../tools/oneios-tool/crates/oneios-tool/src/build_package.rs)
  supports [`oneios-tool serve`](../tools/oneios-tool/commands/serve.md)
  and [`make-image`](../oneos/protocol.md#image-creation) including
  root tweaks and prelink. Measure peak memory, elapsed time, network
  recovery and cancellation during range fetch, APFS copy and prelink.
  Keep thermal stops, nice 10–19 and resumable inputs. The
  [original Android binary](https://github.com/akshaynexus/OneiOS/commit/cd42491)
  was 14.7 MB stripped. The historical macOS prelink took 4 s.
- **Phone source builds.** Local prelink consumes a matching built
  `xnu.macho`. Building XNU itself on Android remains a separate goal.
  Assess Clang, LLD, MIG and incremental builds with ccache on all
  available cores at nice 19. Keep thermal stops and avoid realtime
  scheduling. Earlier full builds took 800 s on four Linux
  CPUs and 186 s on macOS. No phone timing follows from those results.
  For Metal and camera, first verify Clang and `ld64.lld` output on a
  build host. Use local `.tbd` export stubs and authorized headers.
  Check that the resulting plug-ins load.
  See [kernel builds](build/kernel.md), [guest toolchains](build/guest.md)
  and [original targets](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/TODO.md#make-the-ios-image-on-the-phone-and-user-docs-to-build-and-change-it-for-their-own-phones).
  Never distribute Apple SDKs, images or derived files.

## iDroid sync (PR #422)

[PR #422](https://github.com/akshaynexus/OneiOS/pull/422) covered
[147 upstream commits](port-handoff/idroid-225b97ce.md) through `60710777`.
Use the [later audit](port-handoff/idroid-1a7bdada.md) for the newer pin
and the [original checklist](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/TODO.md#done) for individual commit mappings.

The [historical exclusions](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/TODO.md#left-out-with-the-reason)
reflect OneiOS's [VideoToolbox AVC/HEVC bridge](../runtime/ikernel/src/codec.rs),
[Ultra Island](../userland/ultra-island/README.md) on the S24/S25/S26 Ultra
and [CoreGPS](../userland/ikernel-gpsd/) implementations.
The macOS-only changes were outside the iOS scope. Firmware preparation
now includes [Mac networking](../tools/oneios-tool/crates/oneios-fwprep/src/macnet.rs).
