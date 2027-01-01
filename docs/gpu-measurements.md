# Device graphics tests and regressions

[Graphics and display](gpu.md) · [Device coverage](../README.md#devices) · [Existing installations](../CLAUDE.md#existing-phone-installations)

Compare the same device, guest, driver, workload, cache state and temperatures.
**KMS FPS counts display commits**. Check guest presentation, completed animations
and visible content separately. A layout round trip alone can include a reversed
animation. These dated runs do not establish sustained 120 FPS, blur correctness
or the benefit of a single change.

## Native Android GPU port, 26 December 2026

The [December 26 replay](port-handoff/gpu-patches.md#gpu-compatibility-at-the-december-26-idroid-update)
paired Reims 3b899cbd and Metal2Vulkan 2d78d33a at the
[iDroid 1a7bdada lock](https://github.com/tiann/iDroid/blob/1a7bdada05131e92e64c99215f5cbeb6381c6528/gpu/sources.lock).
The [Vulkan shim](https://github.com/tiann/iDroid/pull/1550) links the adapter.
The replay applied iDroid's Gralloc and autotune fixes before **11 local Mesa patches**.
This branch applies **13** after [#633](https://github.com/akshaynexus/OneiOS/pull/633)
added [Turnip 0012–0013](port-handoff/gpu-patches.md#mesa-and-turnip-overlays) without changing pins.

[Verify the wire against the prepared headers](port-handoff/gpu-patches.md#replay-and-verify).
The 120-byte callback table allows a scanout notification. OneiOS retains
[DMA-BUF and KMS fences](../runtime/ikernel-gpuhost/PROTOCOL.md#reims-and-guest-connections).
Keep host, library, compiler, driver, shim and signed guest together for updates
and rollback. Hosted XNU uses [separate bridges](gpu-paths.md#hosted-xnu-graphics).

The [earlier S24 Ultra validation](port-handoff/gpu-patches.md#s24-ultra-validation)
used `c5efe1f5` on December 15. Accepting 48-byte buffer creates in the batch
table fixed the camera shader prewarm assertion. Two Control Center cycles and
3,099 presents succeeded. The camera texture refusal remained.

<a id="s24-ultra-measurements-before-the-patch-series-was-separated"></a>
## S24 Ultra transitions on December 15

The [motion-i to motion-o record](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/gpu-measurements.md#L47-L154)
covers the [GPU update](https://github.com/akshaynexus/OneiOS/commit/e3f99e25501cfbf48997af294ecdea26645857ac)
before patch separation. Compare 600 ms gesture windows. Rapid gestures were
850 ms apart, spaced Control Center pairs 2,000 ms apart. Apps alternate Clock
and Settings. Each FPS pair reads launch/Home or open/close. Temperatures are
case/SoC in °C, sampled at different times. A dash means no comparable result.

| Motion | App FPS | Spaced FPS | Rapid Control Center FPS | °C |
| --- | ---: | ---: | ---: | ---: |
| i, before update | 63.06/81.39 | — | 60.00/57.08 | 38.9/96.2 |
| j, updated | — | — | 56.11/25.28 | 39.6/95.4 |
| k, 24B156, first three app pairs | 32.22/13.33 | 58.33/59.17 | 80.83/46.67 | 40.2/95.7 |
| k, two later app pairs | 45.00/82.50 | — | — | — |
| l, installed 0.1.88 driver | 67.08/88.33 | 82.50/47.50 | 64.17/42.92 | 30.4/81.0 |
| m, rebuilt driver | 67.08/88.75 | 79.17/55.00 | 68.33/48.33 | 36.1/93.8 |
| n, small passes | 70.00/90.00 | 65.83/53.33 | 52.92/25.83 | — |
| o, barrier experiment | 63.75/89.17 | 68.33/53.33 | 57.08/22.50 | 37.3/88.8 |

- **i** measured six app pairs. SpringBoard reversed all five observed openings
  including one at 1,100 ms. Thermal protection stopped the rapid run after four pairs.
- **j** committed the first flip with both fences, as did k and l. Two spaced
  opens reached `presented` in 1.59/1.50 s. All six rapid opens reversed.
  BackBoard used 946 GPU ms/s, with up to 114 coalesced swaps per report.
  Clock's first launch gap was 289 ms. A later 545 ms SwapEnd gap coincided
  with only 28 GPU ms in 1.3 s. The warm app run hit the thermal stop.
- **k** ordered same-pixel feedback by region after each draw and kept global
  ordering across pixels. Metal 0016 cut estimated group time from 16 to 4 ms
  without splitting a command buffer. Launch/Home gaps reached 344.896/515.210 ms.
  Guest logs confirmed four round trips and the last Settings launch only.
  Both spaced pairs completed. Both rapid opens reversed before a thermal stop.
  Case reached 41.0 °C later. The untagged build passed 320 Metal, 249 supervisor,
  218 phone-tool and 10 GPU build tests.

### Native Turnip shader cache

With `ANDROID_SERIAL` selecting the authorized phone, `oneios-tool phone ikernel status`
reports [Mesa and Reims caches](booter-native.md#native-transition-measurements).
File size measures persistence only. Motion-l grew Turnip from absent to
5,325 KiB and the Reims blob from 3,301,534 to 3,723,862 bytes. Motion-m at
[5af86cb1](https://github.com/akshaynexus/OneiOS/commit/5af86cb168bba558d92092a32f4f5e7e459336e1)
with the cache change matched 40 staged hashes. The driver change created a
separate blob, preventing a same-driver warm-cache comparison.

In each run l–o all four app pairs and both spaced pairs completed. All four
rapid openings reversed. In m and o all rapid dismissals completed, in n one
was interrupted.

| Motion | Monotonic s | Coalesced in report | Maximum present ms | Maximum SwapEnd gap ms |
| --- | ---: | ---: | ---: | ---: |
| l | 424125.723 | 52 | 91.703 | 12.027 |
| m | 424645.794 | 77 | 99.658 | — |
| o | 426176.452 | — | 131.515 | 15.260 |

Motion-l launch/Home gaps peaked at 85.655/54.422 ms. Case held at 30.4 °C
while SoC rose from 38.3 to 81.0 °C. In m BackBoard used 892.4 GPU ms/s
and the worst rapid close gap was 132.309 ms.

Across eight rapid windows BackBoard used 4,399.1 GPU ms with 304 coalesced
swaps in m, 5,122.7 ms/485 in n and 5,057 ms/486 in o. Both experiments
were removed. One UI returned enforcing SELinux with original hashes.

- **n** reused m's driver with `TU_AUTOTUNE_FLAGS=tune_small`, warmer case and
  persistent caches.
- **o** kept m's guest and Turnip, changing host library and compiler. It skipped
  a local barrier when the sampled region including helper pixels missed prior
  draws. Metal passed 321 tests with two ignored.

## S24 Ultra swap pacing

### Bounded waits on SM-S928B, 24B156

[Motion-p](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/gpu-measurements.md#L249-L276)
added [bounded SwapBegin waits](native-validation.md#media-and-swap-pacing)
to m's driver, Reims and guest with local cache changes at `5af86cb1`. All
40 staged hashes matched. Supervisor, iKernel and loader passed 650, 372 and
6 host checks. The first flip had both fences.

Each rapid run used four pairs per workload. Both p runs completed all app
round trips and dismissals. Every rapid opening was interrupted. Both spaced
pairs completed at 102.50/103.33 FPS. No rapid swap coalesced or timed out
at SwapBegin, compared with 154 app and 304 Control Center coalescences in m.

| Motion | App FPS | Rapid Control Center FPS | App gaps >20 ms | Launch max ms |
| --- | ---: | ---: | ---: | ---: |
| p | 92.08/105.00 | 110.42/102.50 | 17 | 80.393 |
| p repeat | 100.42/115.00 | 109.17/103.33 | 8 | 33.702 |
| q | 89.58/112.92 | 110.42/103.75 | — | — |
| q repeat | 102.08/112.92 | 111.25/102.92 | — | — |

App gap counts include both directions. In p the longest rapid Control Center
present/KMS gap measured 12.790/17.467 ms then 12.191/17.581 ms. Neither run
had a gap over 20 ms. Rapid samples reached 39.5/85.3 °C. One UI returned
enforcing SELinux with original hashes.

### Reims display submission on the S24 Ultra

[Motion-q](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/gpu-measurements.md#L298-L317)
added [submission-time presents](../runtime/ikernel-gpuhost/patches/reims-vgpu/README.md)
to [swap pacing](https://github.com/akshaynexus/OneiOS/commit/a9f8cc6d31b418be5ce81f09f2f05ef902507b0a).
The Android window could read once Vulkan accepted the exact writer on the
shared queue. Queue/sequence records expired on completion or reset.
CPU/video sources, pending fills and missing notifications still waited for
completion. Guest completion and surface retirement stayed unchanged.

Both sets of app pairs and the spaced Control Center pairs completed. Rapid
gestures interrupted openings and two dismissals. The worst launch gap was
123.467 ms across runs. Rapid samples reached 39.3/87.2 °C. The owner preferred
q, though measured gains over p varied. One UI and original files returned.
All 40 rebuilt hashes matched and 41 serial Reims presentation tests passed.

### S24 Ultra release check on 15 December 2026

[0.1.92](https://github.com/akshaynexus/OneiOS/releases/tag/v0.1.92) ran via
OneOS on SM-S928B, 24B156. Guest evidence showed only the initial Home layout
but two Control Center appearances, completed openings, closings and dismissals.
Count visibility separately from animation. The [earlier fast run](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/gpu-measurements.md#L278-L296)
had nine app and six Control Center layout cycles with only two corroborated
Control Center animations.

At two-second spacing opening/closing averaged 100.00/95.00 KMS FPS with
an 83.334 ms longest interval. Two gesture windows measured 33.3/93.9–94.6 °C.
Full capture peaks of 35.7/95.4 °C triggered heavy thermal protection.
One UI returned in place after 75 s with SELinux enforcing.

### Setup Assistant on SM-S928B, 24C69, December 16

[Selector 5](../runtime/ikernel/src/iokit.rs) decodes SwapEnd by record size.
The 1,760-byte layout puts the swap ID at `0x98`. At 2,096 bytes, ID, layer list
and event port tables move forward 64 bytes. The first five wait and signal
values stay put. Host tests cover both layouts. The new decoder found a valid
iPhone18,2 surface instead of zero. First frame was at 498517.168. The shared
cache kept its compositor.

SpringBoard logged `[CursiveHello] setup adopted to display SB-main`. These
[ten-second flip counts](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/gpu-measurements.md#L167-L204)
start 20 s after first frame and measure only the animated greeting.

| Change | 20–30 s | 30–40 s | 40–50 s | 50–60 s |
| --- | ---: | ---: | ---: | ---: |
| Initial | 8 | 7 | 10 | 46 |
| Extend waits with two unfenced frames | 93 | 70 | 85 | 81 |
| Cached preflight and longer wait after slow presents | 187 | 182 | 194 | 207 |
| Capture decoder and shader change | 167 | 156 | 176 | 168 |

- Initially one present took 1.525 s. All 27 waits timed out, the GPU ran
  59.86 s/min and no flips dropped. At 499227.850 after extending waits,
  13/25 timed out and 13 swaps coalesced. Private-only format checks left
  978 invalid-resource failures in the first minute.
- [Reims 0022](../runtime/ikernel-gpuhost/patches/reims-vgpu/0022-ios-preflight-private-xr-srgb-textures.patch)
  ended those errors. Of 2,395 swaps, 2,376 reached GPU presentation with
  zero failures. Lag persisted. SpringBoard used ~95% of GPU time and retried
  a 480×1040 `w30r` wallpaper capture with Core Video `-6684`.
- [Reims 0023](../runtime/ikernel-gpuhost/patches/reims-vgpu/0023-ios-decode-xr-capture.patch)
  and the [historical shader change](port-handoff/gpu-patches.md#xr-filter-arithmetic)
  reached Glass Cursive without BGRA creation errors. KMS p95 fell from
  116.6 to 91.3 ms while median rose from 49.9 to 58.3 ms. Case temperatures
  differed (42.1–43.6 vs 45.8–47.1 °C).

At 502094.370 a 903 ms present coincided with 15/17 timeouts and 13 coalesced
swaps. The completion thread used 68% of a core over 6 s in
`vk_common_WaitSemaphores` → `__vk_sync_wait_many` → `vk_sync_timeline_wait`
→ timed condition wait. [Mesa 0011](port-handoff/gpu-patches.md#mesa-and-turnip-overlays)
allows blocking between readiness checks. The producer gained bounded recovery.

### Lock Screen, Home and Settings after setup

With both changes first frame appeared at 503061.873. The Lock Screen committed
1,200 flips in each of two 10 s windows, none skipped, dropped or busy.
The busiest GPU host thread used 8% of a core over 6 s. At 503931.607 Home
measured 38.2 °C case and BackBoard ~49 GPU ms/s. The earlier 47.7 °C sample
was during the greeting. Scenes and initial temperatures differ.

Each [Settings run](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/gpu-measurements.md#L216-L247)
covers three launches and returns. The first used 1,450 ms spacing and
600 ms windows. The last two used [iDroid a4b53295](https://github.com/tiann/iDroid/commit/a4b532956f19be170cee739098eeb21a9b85e693)
with [restored queue priorities](https://github.com/akshaynexus/OneiOS/commit/7b56d29dbcf96421fd9d626ff00a44402dea8f9b).

| Build | Launch/Home KMS FPS | Long gap ms | Case °C |
| --- | ---: | --- | --- |
| First after setup | 92.78/73.33 | 158.55 return | — |
| Corrected icon spacing | 94.44/80.56 | 87.13 return | 40.3–41.1 |
| Repeat | 97.22/88.89 | 45.27 return | 40.3–41.1 |
| Restored priorities | 62.78/57.22 | 387.46 launch | 37.0–39.2 |
| Repeat | 96.67/82.78 | 148.23 return | 37.0–39.2 |

- First run had six launch and 13 return intervals above 20 ms. All three
  activations, two returns and the last foreground exit appeared in the trace.
  The Home grid moved inward without changing Dock width.
- Corrected Home showed 204 px icons, 342 px center spacing, left margin
  165 → 105 px and unchanged Dock. SpringBoard logged `pitch 100.67 -> 114.00`
  pt. The [RunningBoard fix](native-runtime.md#timer-and-message-costs)
  removed memory-limit conversion errors. Guest logs confirmed the first
  four of six round trips. Only display commits cover the last two.
- Restored priorities retained 114 pt spacing. Guest logs confirmed six
  activations and five returns. A screenshot confirmed final Home. Both runs jittered.

## Upright display on a sideways panel (Galaxy Z Fold5 inner screen, issue 396)

The experimental [Fold5 profile](../runtime/bridges/hw/host_device.rs)
sets `panel-rotate=270`. iOS sees upright 1812×2176 while KMS keeps
2176×1812. Portrait modes including the cover remain unturned.
`panel-rotate=auto|0|90|270` in `xnuhost.conf` or `--set` selects device
policy or a clockwise angle. [xnuhost](../runtime/xnuhost/src/ikernel_host/run.rs)
passes `--scanout-turn 270`. [Reims 0025](../runtime/ikernel-gpuhost/patches/reims-vgpu/0025-android-turn-the-direct-window.patch)
turns texture coordinates in the existing draw. Size, command-line and corner
tests passed. Profile takeover remains off. Fold5 phone A/B comparing `frame:`,
`touch:` and `thermal:` is pending.

## iKernel Maps rendering (#464 and #468)

**Host-tested only.** SM-S948B v0.1.110 delivered Maps work with zero rejected
placements. The first minute across apps recorded 26,097 in-pass barriers and
41,039 in-place reads. `Draw-FetchedAttachment` for `primitive_gradient_fragment`
fell outside the Maps windows. The Colosseum glitch remains unattributed.

- [Scaled vertices and PowerVR multisample reads](https://github.com/tiann/iDroid/commit/479a4068)
  and [XR10 feedback](https://github.com/tiann/iDroid/commit/484c6744) moved into
  the [December 21 manifest](../runtime/ikernel-gpuhost/patches/metal2vulkan-base/README.md#idroid-2ec513e1-update-december-21).
  Keep PowerVR separate from Mali 0029. See [cache epochs and replacements](../runtime/ikernel-gpuhost/patches/metal2vulkan-base/README.md)
  before replaying an older overlay.
- [Buffer and attachment tests](../runtime/ikernel-gpuhost/patches/metal2vulkan/README.md#maps-rendering-xr10-alpha-and-buffer-backed-framebuffer-fetch)
  force pitch refusal after a successful format query. Two indexed draws
  check pitched bytes after the clear and first draw with two render-only
  neighbors. Required in-place aliases stay strict. A stale overlapping vertex
  read rendered black instead of white. An unrelated range in the same
  allocation must not interrupt rendering.
- With both ordered inputs and feedback, choosing layout too late captured
  `GENERAL` while descriptors and barriers used feedback. Keep aliasable
  and unified clears in `GENERAL` until feedback needs a transition. Check
  two-plane fetch through the original descriptor. RGBA16Float backing lacks
  its own index. Both the 35 focused and overlapping 57 tests passed on
  hardware Vulkan and lavapipe without validation errors.
  [Original overlay and test record](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/gpu-measurements.md#L343-L400)
  includes YCbCr capture and mirroring.

During an authorized check on 24C69, compare identical Colosseum 3D pans and
rotations. Inspect geometry, shading and XR10 translucency after surface reuse.
Correlate Maps `gpu-host: delivery`, failed `GPU presents`, `Draw-FetchedAttachment`,
frame intervals, hint sizes and `thermal:`.

### Frame hint and placement checks

Both [ADPF sessions](gpu-native.md#frame-hints-and-cold-launches) target ¾ of
the panel period with at most 31 threads each. Only the guest report grows
with measured app main-thread CPU, excluding compositor and SpringBoard.
The worker rotates candidates with one open schedstat descriptor. Recheck host
membership and backfill vacancies before updates. On guest refusal recheck names
and membership. [Retry a changed selection at full size](https://github.com/tiann/iDroid/pull/4143)
before shrinking. Retain matching sessions and close empty ones. In a host
test an app exited during creation. All nine survivors joined despite a stated
limit of five. Check `gpu-host: the frame hint:` sizes and refusals while
switching apps and closure of both sessions on return.

At startup [CPU discovery](https://github.com/tiann/iDroid/commit/74917edc8738b4752c5c040e499995782de09186)
unions live thread masks through online coverage, then intersects with online
CPUs. With no online list, scan all tasks. With no readable masks, use process
status then online CPUs. A pinned leader cannot hide wider siblings.
[Queue creation](https://github.com/tiann/iDroid/commit/f8bb52b4) refreshes
[placement](../runtime/ikernel-gpuhost/src/host/affinity.rs) at most every 500 ms.
A changed set invalidates placements. No task scan runs on present.
Host tests needed one affinity read unrestricted and 64/64 restricted.

## Red and blue swapped on in-place XR reads (Galaxy S26 Ultra)

In v0.1.112 [upstream 6ebf7be](https://github.com/steelbrain/metal2vulkan/commit/6ebf7be88fca9adfddb23dc0d1239b1c6bf84a6c)
exchanged channels on single-plane XR input attachment and tile reads.
`BGRA10_XR` already used `InPlaceSwizzle::SwapRb`. The double exchange
affected that path. [Original 0009](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/gpu-measurements.md#L433-L448)
kept the extra input exchange for `BGR10_XR` and its sRGB variant and raised
`SEMANTICS_VERSION`. Upstream removed `SwapRb`. [Current 0009](../userland/metal/ikernel-patches/metal2vulkan/0009-exchange-bgra10-xr-in-place-reads-once.patch)
retains `an_in_place_xr_colour_exchanges_red_and_blue_once`, expecting two
shuffles across the fetch blend instead of three. Host-tested only. Compare
affected S26 Ultra scenes, then HDR photos, Weather and Lock Screen wallpaper
on S24 Ultra and S25.

## In-place colour reads and texture tests on Turnip

The [S22 Ultra profile](../runtime/bridges/hw/host_device.rs) enables three
otherwise opt-in translator changes in the GPU host environment.

| Rendering patch | Setting | Scope |
| --- | --- | --- |
| [0010](../userland/metal/ikernel-patches/metal2vulkan/0010-skip-texture-tests-no-binding-needs.patch) | `METAL2VULKAN_PLAIN_TEXTURES=1` | Skip XR and pixel-coordinate tests only when no binding needs them. |
| [0011](../userland/metal/ikernel-patches/metal2vulkan/0011-read-a-colour-input-once.patch) | `METAL2VULKAN_FETCH_ONCE=1` | Reuse a color read only for uses it dominates. |
| [0012](../userland/metal/ikernel-patches/metal2vulkan/0012-order-every-pipeline-of-an-ordered-subpass.patch) | `METAL2VULKAN_RASTER_ORDER=all` | Order every pipeline of an ordered subpass. Only the first in-place read per rendering needs a barrier. |

On SM-S908U1 (Adreno 730, 1440×3088) an off/on/on/off comparison on December 20
reduced mean heavy-job GPU time 6% in Today View, 7% on launches and 8% on swipes.
The current translator base remains unmeasured.

[0013](../userland/metal/ikernel-patches/metal2vulkan/0013-copy-linear-bgra-attachments-on-turnip.patch)
always copies mutable, input-capable BGRA8 targets through an optimal image
on Adreno 730 Turnip. In-place linear screenshots exchanged red and blue
outside glass. The driver cause remains uncertain. Other Turnip devices keep
linear images.

## GPU role and utilization

[IOGPU device client trap 13](../runtime/ikernel/src/gpu.rs) answers background
role queries. `RgfxAccelerator` reports KGSL busy percentage through
`PerformanceStatistics`. Single and aggregate reads share a 200 ms sample
to avoid resetting the interval twice.

## IOSurface release

With allocator headroom the [host](../runtime/ikernel-gpuhost/src/host.rs)
can return up to eight in-place blocks of ≤4 MiB asynchronously. Submit frees
in order and reclaim only device-confirmed releases. Pressure or a missing
worker forces synchronous release.

Keep the last-released surface off the free list while busy. Allocation and
release [query up to 16 ranges together](../runtime/ikernel-gpuhost/PROTOCOL.md#optional-surface-retirement)
so the guest can resume the deallocator that owes the host a release. Pin
the mapping through the registration reply. If the reply is lost, drain
the original client before reuse.
Mixed batches and claim rotation passed host tests. Device timing is unknown.

### Active screen and always-on display

A successful active direct present supplies an ADPF hint even without a copy
notice. Only explicit copies count toward swap-to-picture statistics. Refused,
blank and AOD presents supply no hint. On SM-S918U1 a sparse clock frame at
8333.499 triggered an interactive roster at 8333.503. AOD now supplies zero
hint period, preserving timestamps, fences and scanout. The next active frame
restores the ordinary budget. Host-tested only. Verify minute ticks no longer
restart `the frame hint` sessions or KGSL boosts.

## Galaxy S23 Ultra notification shade (#469)

[SM-S918U1 v0.1.110 at 120 Hz](https://github.com/akshaynexus/OneiOS/issues/469)
had no drops or buffer release waits in either one-second window. No gesture
markers identify the shade. The minute ending 7772.358 s included 73,222
in-place reads and 37,739 in-pass barriers across apps.

| Time s | Frames sent | BackBoard GPU ms | Completions |
| ---: | ---: | ---: | ---: |
| 7763.908 | 34 | 733.1 | 40 |
| 7804.943 | 41 | 871.5 | 47 |

`unordered-fetch-within-draw` also covers sampled fallback. Ordered input
still benefits from Turnip rasterization order. [Write-mask and visibility tests](../runtime/ikernel-gpuhost/patches/metal2vulkan/README.md#ordered-input-barriers-on-the-galaxy-s23-ultra)
cut barriers from eight to two across nine pixel-exact reads. The change has
host evidence only. With matching `libreims_vgpu.so` compare shade pulls
at similar temperatures. Inspect the backdrop and compare `reims-vgpu: passes`,
BackBoard `gpu-host: delivery`, `the scanout:` intervals and `thermal:`.

## Direct scanout on exynos-drm (Galaxy S24 Exynos, 24B156)

On December 20 the [SM-S921B display fixes](s24-exynos.md#display) produced
a clean 120 Hz picture on Xclipse 940. After `incompatible scanout buffer format or geometry`,
the CPU-readable linear retry gave 64-pixel-aligned rows. Register a 1,088-pixel
framebuffer for 4,352-byte stride, crop to 1,080 and clear previous CRTC/plane
state before modeset. Verify later combinations separately.
