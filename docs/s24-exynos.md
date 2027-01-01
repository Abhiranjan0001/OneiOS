# Galaxy S24 Exynos (SM-S921B)

[Contributor results](https://github.com/akshaynexus/OneiOS/pull/437) cover iKernel takeover on **one SM-S921B** with
iOS 27.2.1 (`24B156`) and 27.3 (`24C69`), runtimes 0.1.100–0.1.114.
Lock and Home Screens at 120 Hz, touch, apps, camera and in-place return worked
in sessions up to 30 minutes. The current combined build remains unverified.
Hosted XNU defaults to 2D. Its helper listed seven cameras with Android's
system server stopped, but the GPU host rejected `H13FastPostDemosaicProc`
(`postDemosaicProcStage_dotFix`, status 1).

The [profile](../profiles/host-galaxy-s24-exynos-s5e9945.toml) requires all of
`SM-S921B`, `e1s` and `s5e9945` (Exynos 2400, `erd9945`). Verify the actual
match with `oneios-tool phone status`. A spoofed model can expose an app card.
The S24+ (`SM-S926B`, `e2s`, 1440×3120), S24 FE (`SM-S721`, `r12s`) and [S25 FE](port-handoff/s25-fe.md)
(`r13s`) are separate devices. The original log lacks full firmware and kernel versions.

## Display

The [runtime row](../runtime/bridges/hw/host_device.rs) uses Treble display and
haptics with fallback, `panel-fallback=1080x2340@120` and fast cores first.
There is no Qualcomm `core_ctl`. Xclipse 940 occupies card0 (`sgpu`,
`renderD128`, amdgpu 3.42.0, device `0x73a0`, family 147). The DSC command-mode
panel is on card1, DSI-1, plane 59, CRTC 184. Opening card0 failed DRM ownership.

| Observed failure | Correction |
| --- | --- |
| One queued frame, zero commits in 316 s. Samsung gralloc returned incompatible format `0x1`. | [Retry allocation](../runtime/ikernel-gpuhost/src/scanout_window.rs) once as CPU-readable linear, stride 4352, modifier 0. |
| 60 commits/s but black until a power cycle of the display. Stopping `vendor.hwcomposer-3` left planes live. | [Reset the CRTC and its planes](../runtime/xnuhost/src/display.rs) before iKernel modesets on Exynos. |
| About 17 diagonal bands. A 10,186,752-byte buffer was clean at 4352 bytes/row. Pitch 4320 also sheared and 4384 was too large. | [Register width from stride](../runtime/xnuhost/src/ikernel_host/run.rs) on linear four-byte Exynos frames. The DPP reads width × 4 regardless of pitch. |
| White rendered yellow, or GPU presents failed and software GL aborted at `ogl-context.cpp:1309`. | [#577](https://github.com/akshaynexus/OneiOS/pull/577) keeps full Metal2Vulkan and GPU `backboardd` on Xclipse, with standard XRGB8888 conversion. Only Pixel 6 Pro shifts pixels. Host-tested. |

For [#584](https://github.com/akshaynexus/OneiOS/issues/584), `ADDFB2` width is 1088 (4352 / 4). Keep `SRC_W` and
`CRTC_W` at 1080. Cropping eight padding pixels avoids scaling and error
524 on non-scaling planes ([#589](https://github.com/akshaynexus/OneiOS/issues/589), [#590](https://github.com/akshaynexus/OneiOS/issues/590)).
`ONEIOS_SCANOUT_FB_WIDTH_FROM_PITCH=0` rolls back the automatic Exynos rule.

## Memory

The 8 GB phone reported 7,397,292 kB MemTotal, 8 GiB lzo-rle zram and Android
swappiness 100. The cgroup v2 root exposes `memory.reclaim`, the session
subtree lacks the memory controller.

With `ONEIOS_PROACTIVE_RECLAIM=1`, [native reclaim](../runtime/xnuhost/src/ikernel_host/s24_reclaim.rs)
sets swappiness to 200 for the session. Below 18% available it requests 128 MiB
every 1.5 s, doubling below 14%. It stops at 22% and skips requests with
≤1 GiB swap free. xnuhost restores its entry value and the return script
restores Android's. Hosted XNU RAM stays fixed and locked.

| [December 20 comparison](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/s24-exynos.md#L63-L85) | Memory pressure | CPU, frame rate and case |
| --- | --- | --- |
| Swappiness 0 | 5.3 GB to under 1 GB in 3 min, 2.4 GB anonymous iOS memory, GPU host 263→888 MB. 371 jetsam kills in 5 min and two mass kills of about 100 each. Zram 97% free. | 90–97% CPU, 1–10 fps, stalls up to 22 s, 47 °C |
| Reclaim enabled | 20–33% available, 2.5 GB compressed into 660 MB. 25 widget kills in 30 min without the relaunch storm. | 15–45% CPU, case 38–46 °C |

## Performance measurements

At 120 Hz on `24B156`, runtime 0.1.104, startup still stalled.

| Scale | Frame rate | Longest early stalls | Host CPU / case |
| --- | --- | --- | --- |
| 3× | 119.9 fps in minutes 2–4 (29 ms max), 20–70 launching apps | 10–12 s in first 90 s | 15–29% / 33–38 °C |
| 2× | 45–78 fps in use, screen off after minute 18 | 13 s in first 2 min | 13–56% / 34–46 °C |

On December 21, `24C69`, runtime 0.1.111, five passes each on battery with
20 s idle before and after yielded these 10 s scanout windows.

| Workload | Flips | Full windows |
| --- | --- | --- |
| Idle before / after | 12 / 11–14 | Little redraw |
| [Home swipes](../bench/home.seq) | 555, 890, 965, 561 | 89–97 fps |
| [App launches](../bench/appspam.seq) | 605, 1019, 1077, 1090 | 102–109 fps |

Most misses were `EBUSY` while the panel processed the previous frame. No
guest crash or jetsam occurred. Available memory stayed ≥26%. Peak case/SoC
was 44.4/62.7 °C with heavy pressure and background backoff, then 43 °C and
light after a minute. Charging peaked at 63.4 °C SoC and 42 °C battery.
Keep the [55 °C battery safeguard](../CLAUDE.md#protect-the-return-to-one-ui).

## Camera

1. **Provider abort.** Samsung's `libIRTA.so` AWB task failed `CreateGyro` on
   the first rear request. The NDK sensor bridge saw no gyroscope. Reconnect
   after `DEAD_OBJECT` returned zero cameras until provider restart.
2. **Sensor lifetime.** Only hosts with `/vendor/lib64/libIRTA.so` get a
   [stand-in gyro](../runtime/bridges/camera/backend_hal/aidl_sensor.rs).
   List and default lookups return identical sensor data. A VINTF event queue
   accepts enable/disable and sends zero rad/s up to 200 Hz. A separate
   xnuhost-lifetime service prevents `DestroyGyro` using a freed mutex when
   helpers recycle. The phone requested 100 Hz and both cameras configured.
3. **Preview stall.** Metadata arrived but all returned `bufferId` values
   were zero. By frame 8 the buffer pool was exhausted and the provider
   repeated its empty queue warning every 33 ms. [Match by frame and stream](../runtime/bridges/camera/backend_hal/ffi.rs)
   for unknown IDs (preview 0, still 1).

On December 23, 0.1.114 showed front and rear 1920×1080 at 30 fps after
0.5 s (5 s allowance), autofocus and sharp Photos saves at 4080×3060 rear
and 4000×3000 front without helper recycling. Three RAW16 photos rendered
with `CIRAWFilter`, but indoor front captures at ISO 2918, 30 ms were noisy.
[Processed YUV is the default](../runtime/xnuhost/src/ikernel_host/camera_link.rs).
`ONEIOS_CAMERA_RAW=1` requests RAW16. On December 28, 0.1.124 with the YUV
change alone delivered both sizes as NV12 (`format=1`) with acceptable
front quality at the same exposure. The four-minute session returned in
place with exit 0. See the [original camera results](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/s24-exynos.md#L121-L158).
