# Galaxy S24 Ultra frame rate, heat and camera

This investigation explains a **hosted XNU** regression on SM-S928B, iOS
27.0.1 (24A446). The November 2026 measurements predate later fixes.
Use [performance validation](s24-ultra-performance-validation.md) for current
comparisons, [GPU pacing](gpu-pacing.md) for presentation data and the
[camera bridge](../runtime/bridges/camera/README.md) for newer results.
In particular, native iKernel saved JPEGs from five routes on SM-S928B
with 24C69. That session used a different capture path.

## Which path is active

Read `versions:`, `switches:` and the display and GPU startup lines before
interpreting a trace. A matching switch and runtime can select DRM during
takeover. The Android SHM helper and native iKernel scanout have different
buffer lifetimes. The [guest build](../tools/oneios-tool/crates/oneios-tool/src/build_guest.rs)
now defaults to UniXNU/NativeMetal. The original 624bab3 translator,
metal2vulkan-rt and their Turnip patches have separate controls.

1. Compare `frame:`, `display:` and confirmed KMS completions over the same
   active interval. Above 60 Hz the hosted runtime adds `sheng-vsync-fixed=1`
   unless overridden. Check the [guest kernel](../kernel/patches/oneios-hosted/display/README.md)
   actually reports `refresh range 120..120 Hz (fixed)` for a 120 Hz session.
   A runtime update cannot add parsing to an older kernel.
2. Use `oneios-tool log gpu` and `oneios-tool log summary` on the saved
   [session logs](../tools/oneios-tool/README.md). Compare `GM` pool usage,
   `oneios-gpu-clients`, `oneios-wired`, `oneios-mem: free`, `oneios-perf`,
   `oneios-kill` and `thermal:` together. Identify the first failure before
   attributing heat to GPU clocks or an app restart to jetsam.
3. For camera trouble, correlate the guest capture log with `camera#0 q0`
   in `virtio: 60 s`. Confirm the graph starts, delivers a first frame and
   supplies a picture to `PrimaryScaler`. Enumeration only establishes that
   the device opened.

Keep the guest's RAM fixed and locked with headroom for return. Preserve
thermal safeguards and stop on heat. For matched trials change only a
documented setting in `config/xnuhost.conf`, preserve other boot arguments
and reinstate the previous value afterward. A normal boot uses the installed
image, Data and selected engine.

## Measured regression on 24A446

The 2026-11-24 capture `out/session-logs/2026-11-24-mac-gpumem/live.log`
used kernel `e79886d9`, runtime 0.1.21-dev `74c56ef`, takeover and 5,376 MiB
of guest RAM. The reported rates were 40–58 fps on the idle Lock Screen,
20–32 during launch or Control Center and about 10 while opening or closing
apps. The display helper saw 2–454 frames per 10 s, with 5–18.5 ms mean
and 25–52 ms maximum reply times. A full 1440×3120 at 3× read cost 18 MB.

### Memory pressure and CPU load

Free memory fell from 3,928 MiB to 23–36 MiB after 97 s and reached 1 MiB.
Between 2,173 and 3,105 of 5,129 MiB were wired. GPU memory, pageout and
repeated unmaps rose together. The [original log references](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/s24-fps-heat-camera.md#L169-L201)
identify each sample.

| Counter | Recorded value |
|---|---|
| GPU blobs, owned + imported | 1,476 + 304 to 1,859 + 624 MiB. Host counted 2,773 blobs totaling 2,542 MiB. KGSL imported 2.88 GB |
| Client attribution (MiB) | backboardd 1,080 + 395, WebKit GPU 376 + 300, WidgetRenderer 204 + 31, each poster 73 + 52 |
| backboardd final census | 755 MiB owned, 13 pools holding 440 MiB with 264 MiB placed, eight dedicated allocations totaling 246 MiB and 976 blobs below 1 MiB |
| Compressor and pageout | 253 MiB held 899 MiB. Two compressor workers used 3.747 and 3.527 CPU s in 30 s. Pageout reached 14.7–18.1 s per 30 s |
| Guest faults per 30 s | 661,738–1,091,450, mostly refills, consuming 26–38 CPU s |
| Host memory | 1,942 MiB available of 11,084. A 2 s idle threshold produced 797 trims/min, 796 under pressure, with 14.020 s in unmaps. Table refills cost about 3 µs |
| Host CPU | 680–724% of 800%, including 300–409% for `xnuhost`. Policies were 85–95% busy and at top clocks 95–100% of the time |
| vCPUs | Early idle 60–74%, then zero with 28–44% waiting for a host CPU. WALT `hispeed_load=90` and `boost=0` |
| Heat | SoC 93.8–95.7 °C, heavy at 96.5 °C. iOS reached trapping at 46.2 °C case, below the 50 °C CPU step |

The render server left 176 MiB (40%) unused in its pools. Dedicated blocks
averaged about 30 MiB. Their use as screen-sized targets was a hypothesis.
The smaller-reserve change retained 64 MiB blocks because a previous
16 MiB block experiment hung an iPadOS render server.

### Unmaps, scheduling and process churn

Per 30 s the guest recorded 11.1–12.4 million unmaps versus 0.84–0.97 million
maps. In one window 42,548 shared-region flushes accounted for 11.86 million
unmaps, about 280 tasks each. Hosted patch 0101 narrows that fan-out.
The captured kernel lacked 0098 (job policy), 0100 (kill attribution) and
0101. The runtime also lacked timer coalescing.

- At 51,404–89,505 traps/s one sample queued 11,647,376 task unmaps.
  `madvise` took 174 µs on average over 59,688 calls (10.4 s per 30 s).
  backboardd alone made 13,532 calls at 244 µs.
- Runnable-to-IPI averaged 33 ms. Of 128,266 affinity changes in 30 s,
  41,146 crossed efficiency and performance clusters.
- Poster processes restarted every 7–22 s and used 38–206% CPU each.
  MercuryPosterExtension logged `OutOfMemory(Device)` near the start.
  The trace recorded 29 jetsam kills, 27 idle exits, without identifying
  what ended the posters.
- `osanalyticshelper` used 31–85% and exceeded 15 MB. Four ReportCrashService
  instances followed two traps. backboardd used 85–139%, `kernel_task`
  50–112%, cameracaptured 143–158% and Camera 89–132%.

The [CPU analysis](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/s24-fps-heat-camera.md#L323-L354) proposed retaining some shared mappings
on reference clears and using write protection for modified-bit clears.
Compare actual unmap costs and pageout against the recorded baseline before
evaluating such changes. Native or VM scheduler results cannot predict
hosted fault costs.

### Why the preview stayed black

The initial camera list generated two queue operations. None followed while
Camera was open at +280–400 s. Multiple user-client opens only enumerated
devices. No guest log was captured for this run, so the first missing step
was a stream request. The cause remained uncertain.

The heap workaround succeeded, but cameracaptured logged at least five
`Compile(Budget(Time))` failures with a 20 s deadline. Function constants
included `kMotionThreshold`, `kDirection_float` and `kIIRUpdateCoefficient`.
Noise reduction, stabilization and queue time were possible contributors.
An earlier guest log on November 23 had four nil-function assertions,
19 `InvalidFile` archive refusals and a failed PTRenderPipeline prewarm
for Portrait and depth effects. It did not identify the preview failure.

The [symbol tools](../tools/oneios-tool/commands/symbols.md) confirmed
`VideoOutputConfigurations`, `VideoOutputsEnabled`, `VideoOutputHandlers`,
`PixelBufferHandler`, `BufferPool`, `PrimaryScaler`, `SecondaryScaler` and
`StillImage` in 24A446 CMCaptureCore. Additional outputs include intermediate
taps, pyramid scales, raw stills and point clouds. If the first frame is
missing, distinguish configuration, handler, pool and metadata errors from
clock alignment or replaced stream registrations. See the [capture analysis](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/s24-fps-heat-camera.md#L231-L267)
and [hardware port comparison](ports-2026-11-25-hw.md).

## The fixes on this branch

These changes were built or host-tested on November 25. The original
[package record](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/s24-fps-heat-camera.md#L116-L148) identifies 0.1.28-dev `8ded46c` and the earlier
integration build `d3b802f`. It records no phone boot of those packages.
The [host results](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/s24-fps-heat-camera.md#L53-L69) include 397/398 workspace checks with one audio
underrun at load 21, then 404/404 and two isolated audio passes. Kernel
checks passed 13/13 in round one. Camera reader and format checks passed
26 and 101, symbol checks 9, and round-two iOS checks 22.

### Animation and textures

- [DisplayLinks.inc](../userland/metal/DisplayLinks.inc) raises in-process
  animation links requesting 20–120 Hz with 30 preferred. Check
  `OneiOS display links: hooked`, the matched class and real presentations.
  `oneios-dl-full=0` leaves requests alone. `sheng-vsync-fixed=0` enables a
  variable interval, with `sheng-vsync-min=24` restoring the older floor.
  The 60–120 Hz range caused 100+ ms holds in the 0.1.44/0.1.46 comparison.
- [ASTC support](../runtime/loader/src/machine.rs) retains APPLE2 and MTL2,2
  so Core Animation can upload compressed images. `astc=0` removes them.
  Check icons, wallpapers and switcher cards for layout errors.
- [SnapshotFormat.inc](../userland/metal/SnapshotFormat.inc) selects JPEG
  or PNG for SpringBoard snapshots to avoid CPU ATX encoding, blank cards
  and the 10 s scene watchdog. `oneios-snapshot-astc=1` restores Apple's
  choice. The 24A446 selector is a class method.

### Renderer and camera

- With legacy 624bab3, [pool headroom](../userland/metal/KeepRoom.inc)
  fell from 32 to 8 MiB (`oneios-keep-room=0` restores half a block).
  The [compile budget](../userland/metal/CompileDeadline.inc) grew from
  20 to 120 s outside backboardd. `oneios-compile-s=0` restores the original
  deadline. An explicit 1–600 s applies to backboardd too.
- [Turnip submission splitting](../userland/metal/turnip-submit-split.patch)
  follows command boundaries. Cutting every 128 buffers could lose thread
  control between binning and rendering. Droid-VM/UniXNU `fb9fb47` reported
  hangs at 5–10% of backboardd starts and 1–2 s stalls. Check KGSL faults and
  missing stream beginnings. A changed build ID recompiles pipelines once.
- The [frontend edit](../tools/oneios-tool/crates/oneios-ios/src/metal.rs)
  from Droid-VM/NativeMetal `3c46b5e` keeps zero-filled constant functions
  alive through `nmb_compute_pipeline_reflection` to avoid a null crash.
  [Camera notifications](../userland/camera/OneiOSCaptureDevice.c) bracket
  Start and Stop. `oneios-camera-notify=0` disables them.
- [RT](../userland/metal/rt/README.md) has separate cache limits and gaps
  including indirect commands on Turnip without device-generated commands.
  The [GMEM patch](../userland/metal/turnip-gmem-mutable-swap.patch) corrects
  mutable channel swaps and linear attachment edges. RT autotunes GMEM
  versus system memory. Forcing `oneios-sysmem=1` produced stale layers on
  Adreno 750. Keep that override confined to comparisons.

## The zero-copy panel pool

The [SHM helper](../runtime/display/src/xhd/present.rs) copies changed pixels
on the CPU. The original full read took 5.5–6.8 ms. With `display-present=ahb`,
three write-only AHardwareBuffers feed a child surface via ASurfaceTransaction.
The helper waits for releases and falls back to the window. Compare
`display-present=window` for CPU and copy time and `display-post=apart`
against `serial` for p95 intervals. [YumikoHayamato's S25 fork](../CREDITS.md#yumikohayamatooneios)
(`cdb297bbf`) attributed 85% of helper time to cache maintenance and measured
60 to 114 fps as CPU fell from 49.5% to 17.1% of one core.

The [proposed SHM extensions](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/s24-fps-heat-camera.md#L71-L114) would export GPU-writable DMA-BUFs
over `display.sock`, import them into KGSL and return a slot and sync fence.
Direct scanout would additionally need the guest to render into pool-backed
IOSurfaces and hold each until retirement. The proposed sub-ms blit was
an estimate. AHB posting alone still copies.

Separately, hosted DRM takeover can use `display-drm-gpu-blit=1` with atomic
KMS, PRIME export and Vulkan DMA-BUF import. Dirty regions move from linear
guest scanout to the existing dumb buffer. The GPU must finish before reuse
or display. Unsupported geometry, non-atomic paths and watchdog retirement
retain CPU copies. Even CPU fallback delays the guest ACK. Restore `0` for
normal early ACK behavior. Require nonzero `GPU copied` in `display: drm damage`.
This path preserves mode, format and split-plane geometry.

## Upstream measurements and attribution

[qiumochen/UniXNU-zizhan](https://github.com/qiumochen/UniXNU-zizhan) used
iPadOS 18.7.10 (22H374), its own GPU driver and DPU scanout. Its synthetic
moving rates are separate from S24 presentation measurements.

| Change | Fork result |
|---|---|
| Display-link round g298, `42629e5` from hakios `7caa457` | 56.7–58.4 to 95.3 fps, release p50 33.2 to 8.3 ms. Hakios reported 78 to 115 fps. Advertising 60 Hz reduced 44.6 to 40.3 despite 0.3–2.5 ms GPU frames |
| ASTC and block layouts | 46.9 to 88.6 moving fps |
| Swap fence `49dee66` | Avoided following a moving fence for up to 42 ms. OneiOS already sampled work at swap |
| 128 MiB pool with one copy and six direct slots | Open zoom 53.2 to 58.6–59.8 fps. Early ACK raised frames over 25 ms from 7% to 31% |
| BO pool `e1bb22d` | A full 768 MiB pool cost 40–77 ms per fallback. 1,024 MiB avoided fallbacks |
| Panel timing | 60.5 to 120.2 Hz. A surface refresh vote cannot demonstrate phase lock |

The [fork record](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/s24-fps-heat-camera.md#L269-L321) also covers the WebKit 256 MiB window,
boot-argument caching and the distinct Poco F6 claim from
`slayedkaito/xnu-kernel-peridot-amiaxf`. The UniXNU ports use
BSD-2-Clause-Patent. The display-link file, HakiOS-derived
[ios-garnet](https://github.com/rafsanbasunia/ios-garnet) snapshot hook and
[Jesvi-iOS](https://github.com/jesvi-eulah/Jesvi-iOS) notification code carry
MIT notices. Respect ios-garnet's separate APSL 2.0 XNU, Linux and third-party
terms. See [file-level credits](references.md) and [GPU research](ports-2026-11-25-gpu.md).
