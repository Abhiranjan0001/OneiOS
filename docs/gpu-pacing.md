# Frame pacing and display timing

[Graphics and display](gpu.md) · [Frame handoff](idroid-frame-handoff.md) · [Native swap timing](gpu-measurements.md#s24-ultra-swap-pacing)

At 120 Hz each beat lasts 8.33 ms. Measure guest flushes, renderer fences
and confirmed KMS flips separately. Their 10 s windows start independently.
Compare matching activity and temperature. Never subtract unrelated counts
or percentiles. The [24B156 capture](#s24-ultra-frame-pacing-during-the-24b156-upgrade-2026-12-04)
illustrates how setup, touch, heat and idle change the result.

<a id="25-one-frame-end-to-end-and-the-way-to-120-fps-fix-fps-scheduler-migration-2026-11-23"></a>
## 2.5 Read hosted frame timings

Use `oneios-tool log display`, `log gpu` and `log perf` on saved host logs.
[Frame timing](../runtime/xnuhost/src/frame_path.rs) uses KGSL, virtio-gpu,
display and touch events with one lock and a few stores per event, no idle work.
`frame: 10 s:` reports guest flush count/rate and p50/p95/max in milliseconds.
The interval histogram excludes gaps ≥0.5 s. Keep long gaps in presentation
and reliability analysis.

| Field | Where to look when it dominates |
| --- | --- |
| `flush -> the next frame's first GPU submission` | Core Animation commit, layout, encoding, vsync, Mach replies and CPU scheduling. Check `oneios-top: backboardd` and faults. |
| `first submission -> flush` | GPU work plus guest return to swap. Count `flushes with no GPU work before them` separately. |
| `GPU (submission -> retired, N fences)` | Queued work, GPU execution and KGSL wake. See [clock policy](gpu-host.md#deadline-policy). |
| `retired -> the guest's flush` | Interrupt and guest display-driver wake in `DroidVMVirtioGpuDisplay.cpp`. |
| `the helper's answer` | Time the flush waited for acknowledgement. Early acknowledgement can precede the copy. |
| `touch -> next flush` | Time from the first delivered scan since the previous flush. Further touches before this flush add no samples. |

`frame-slow: guest intervals over 8333 us` counts mostly pre-submit,
mostly submit-to-flush and no in-window submit. The worst interval includes
`start_mono_us` and offsets to first submit and an observed fence. That fence
does not identify a frame. [The example line and host cases](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/gpu-pacing.md#L101-L126)
illustrate stage recovery, pause exclusion and period boundaries.
`slow_flush_attribution_without_claiming_fence_ownership` covers attribution.

### S24 Ultra baseline, November 23

SM-S928W, 03:28, [b99dcfe](https://github.com/akshaynexus/OneiOS/commit/b99dcfe),
kernel `988c2a7b` (0084–0089, 0085 spill active). Active covers page switches
at 30023–30047, still ~100 clock frames/10 s. The previous kernel `81b85dd4`
without 0085 had similar fence means (5.9–13.4 ms active, 1.6 ms still),
15–35 ms active intervals.

| Step of a frame | Line | Still | Active |
|---|---|---|---|
| frame interval of the render server | `gpu: 10 s level: ... frame interval` | 95-99 ms (only the clock) | 13.7-23.4 ms (43-73 fps) |
| GPU time of a frame at the top clock | `gpu: 10 s level: ... GPU time at the top` | 1.4-1.7 ms | 2.3-8.2 ms |
| the render server's fence, submit -> retired | `gpu: 10 s host: backboardd fences` | 1.6 ms (max 2-4 ms) | 7.6-11.9 ms (max 34-90 ms) |
| metal2vulkan's submit call in drm2kgsl | `... submit calls mean` | 49-51 us | 23-48 us |
| the display helper's answer to a frame | `display: 10 s: ... (posted to in the layer: mean` (since 2026-11-23 `(its answer: mean`) | 5.1-5.2 ms | 8.2-9.1 ms (max 30-40 ms) |
| the same, split (an older helper, 2026-11-22 `kbd-debug/display-s3.log`, still screen) | `oneios-display: 10 s: ...` | guest pages read 5.5 ms, buffer wait 4.1 ms, copy 0.2 ms | not logged |
| the render server's own CPU | `oneios-top: backboardd` (30 s) | 28% | 158%, 98,068 vm_faults (4.1 s in vm_fault), 158,612 own unmaps |
| the host | `thermal: 30 s` | 567% of 800 | 711% of 800, SoC 95 C ("heavy" for 85 s) |

The 30 s active window covered 767 frames (167 + 279 + 321). Faults took
4,114 ms total, ~128 faults, 207 own unmaps and 5.4 ms of fault work per
frame across threads. The share on the critical path is unknown.

- `oneios-top` led with `-47` mach_msg2 41,409, `478` bsdthread_ctl 37,218,
  `75` madvise 32,255 and `-18` mach_port_deallocate 20,313. Neither
  mach_vm_map nor munmap ranked in the top six. At 17–18% idle CPU there
  were 7,380 madvise calls, 16,363 faults and 32,782 unmaps per 30 s.
  Nearly every fault was `refilled`, roughly one per two unmaps.
- A possible cause is libmalloc `MADV_FREE_REUSABLE`. Advice was unlogged.
  `deactivate_pages_in_object` with `DEACTIVATE_KILL` clears ref/mod via
  `pmap_clear_refmod_options`. Hosted `task_unmap` once made the next touch
  a 30–40 µs fault. [0101](../kernel/patches/oneios-hosted/0101-unmap-fanout.patch)
  keeps exact clearing but handles eligible faults through `arm_fast_fault`
  (`oneios-fill-fast-fault=1`), keeping mappings on compatible upgrades
  (`oneios-upgrade-flush=0`). Compare `oneios-perf:   0101:` `refmod`,
  `fast fills` and `kept mapped`. Write protection on modified-bit clear
  alone remained open. Track writes exactly or pageout could free a dirty
  internal page as clean without a compressor copy.
- All eight vCPUs competed with display and GPU threads at 95 °C.
  70,200 moves and 24,419 kicks cost ~136 µs each. 0091 and xnuhost's
  direct kick reduce that work. Inspect `perf:   release:`, `kick`,
  `perf:   queue:` and `oneios-perf:   0091:`. Historical Rust arm64
  emulation checks passed. No corresponding phone result in that record.

<a id="25a-one-frames-stages-in-one-line-and-the-helpers-two-threads-fixframe-path-2026-11-24"></a>
### 2.5a Separate snapshot and post timings

[November 24 takeover](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/gpu-pacing.md#L94-L148), kernel `e79886d9`,
`out/session-logs/2026-11-24-mac-gpumem/live.log`, mixed still and movement.
App opens/closes were reported at ≤10 FPS. Over 10 s windows, display
delivered 8–454 frames (1–45 FPS), answer 7–18 ms mean, 25–52 max, fences
5–19 ms for 2–6 ms GPU time. backboardd used 94–120% of a vCPU. vCPUs
were 0% idle, waiting for host CPU 35–44%. Host 691–737% of 800, SoC 95 °C.

The November 23 19:06 `2026-11-23-mac-s1904/return.log` showed 5.5 ms
before read, 6.8 ms reading and 3.6 ms buffer wait. The old serial loop
blocked the next read on `ANativeWindow_lock`, fill and post. The
[helper](../runtime/display/README.md) now answers changed frames at snapshot
and posts the newest picture on another thread. `display-post=serial`
restores serialization.

Check `display: 10 s: ... (its answer: mean X ms` against guest read time,
`oneios-display: 10 s: ... from Y ms after xnuhost sent the frame` (target
<1 ms) and `posted mean Z ms ... after the read's answer`. The split passed
`test_run_answers_before_the_post`, `test_run_ends` and `test_run_serial`
on host. Row caching cut segment walks from four to one per scanline,
up to 24 tiles (60 px at 1440, four tiles on small frames). No S24 Ultra
timing for that change in the record.

Even one read can cover ~18 MB at 1440×3120×4. A direct layer blit would
need a gralloc dma-buf fd over `display.sock` and KGSL access to both it and
the guest udmabuf. Sub-millisecond transfer was a hypothesis. See the
[zero-copy proposal](s24-fps-heat-camera.md#the-zero-copy-panel-pool).

<a id="25b-the-animation-rate-astc-and-the-pools-room-fixs24-fps-heat-camera-2026-11-25"></a>
### 2.5b Animation rates and GPU memory pressure

The [gpumem capture](s24-fps-heat-camera.md) had 1–36 MiB free with 2–3 GiB
in blobs and widespread pageout. The following [ports](ports-2026-11-25-gpu.md)
describe hosted builds. Check the [installed Metal backend](../userland/metal/README.md)
before applying RT or legacy findings. Upstream measurements are specific
to the cited devices.

#### Animation, compression and pools

- [DisplayLinks.inc](../userland/metal/DisplayLinks.inc) raises AnimationKit
  manager links to panel rate. iOS 27 requested 20–120, preferred 30, and
  ran at 24–40 on the former 24–120 Hz range. SpringBoard alone promotes
  unclassified interactive ranges (`min ≥ 20`, `30 ≤ preferred < 120`,
  `min < max`, `preferred ≤ max`) even if capped below 120, plus numeric
  40–119 FPS. Preserve idle, fixed low rates and known non-manager targets.
  `oneios-dl-full=0` opts out. UniXNU-zizhan `42629e5` measured 56.7–58.4 →
  95.3 moving FPS. Its `49dee66` swap-fence capture already matched
  `droidvm_virtgpu_submitted()` at offer.
- `astc=1` normally retains APPLE2 and MTL2,2 in
  `/product graphics-featureset-fallbacks`. MobileGestalt reports
  DeviceSupportsASTC, avoiding ImageIO decode for CoreUI/Core Animation.
  `DVMLinearTextureLayout` marks blocks against foreign layouts. Adreno
  samples ASTC LDR. zizhan measured 46.9 → 88.6 moving FPS. A56 disables
  ASTC. The [ios-garnet snapshot change](../userland/metal/SnapshotFormat.inc)
  keeps SpringBoard JPEG/PNG to avoid blank ATX app cards and seconds of
  CPU per snapshot. Controls are `astc=0` and `oneios-snapshot-astc=1`.
- On legacy `624bab3`, [KeepRoom.inc](../userland/metal/KeepRoom.inc)
  limits Droid-VM 0027 `METAL2VULKAN_KEEP_ROOM_MIB` to 8 by default.
  `oneios-keep-room=0` restores half a 64 MiB block as a contiguous reserve.
  Larger placements still allocate on demand. backboardd `p 13/440M u 264M`
  left 176 MiB wired but unused. Compare `p` vs `u`, `oneios-mem: free`,
  `VM_pageout_scan` and `VM_compressor` in `oneios-perf: kernel_task`.

#### Compile time and startup failures

[CompileDeadline.inc](../userland/metal/CompileDeadline.inc) feeds
`METAL2VULKAN_COMPILE_DEADLINE_S` to [RT 0076](../userland/metal/rt/patches/0076-compile-deadline-from-env.patch)
and [legacy](../userland/metal/m2v-compile-deadline.patch). Default 120 s
for clients including cameracaptured, 20 s for backboardd. An explicit
`boot-args-add=oneios-compile-s=SECONDS` sets all clients (1–600, 0 keeps
20 s). A process environment setting wins.

[SM-S906U1 #485](https://github.com/akshaynexus/OneiOS/issues/485), Adreno 730
at `ffc5e6ed`, hit `Metal failed to build render pipeline`,
`budget exceeded: Time` on lock-screen `spec=PBGRAXmw_A3S1Xhfu`.
backboardd 63 → 411 → 554 → 689 repeatedly took SpringBoard down.
[The S22+ row](../runtime/bridges/hw/host_device.rs) adds 120 s by default
([#551](https://github.com/akshaynexus/OneiOS/issues/551)). User override wins.
Host-tested only in this record. Check `oneios-gpu-text` for
`Compile(Budget(Time))` and `sheng-exit: backboardd` for respawns.

- [Turnip split](../userland/metal/turnip-submit-split.patch) (Droid-VM/UniXNU
  `fb9fb47`) cuts >128 streams before `CP_THREAD_CONTROL`. Splitting inside
  a command buffer let BV and BR run the next chunk without thread control.
  Droid-VM saw `gmu: GPU hang detected` and 1–2 s stalls at 5–10% of server
  starts, then 0/80. Both add-ons share this fix. Check for GPU faults
  or `darwin: N command buffers' streams with no beginning among them`.
- `frontend_camera_edits` (Droid-VM/NativeMetal `3c46b5e`) retains a compute
  function rebuilt with zeroed missing constants until reflection finishes.
  ARC previously released it at retry-block exit, causing SIGSEGV at zero in
  `nmb_compute_pipeline_reflection` during every CCPortrait precompile there.
  Neither startup fix has a switch.
- [Write-only AHB presentation](../runtime/display/README.md) addresses
  18 MB cache clean/invalidate per lock/post. YumikoHayamato `cdb297bbf`
  measured 85% maintenance and 10% copy on S25 Ultra. `display-present=ahb`
  uses three `CPU_WRITE_RARELY` buffers and ASurfaceTransaction on a child
  layer with window fallback. `display-present=window` forces the old path.

<a id="frame-pacing-to-120-hz-opt-in-switches-perf-s24u-120fps-2026-12-03-not-booted"></a>
### 120 Hz controls and acknowledgement limits

[Built-in settings](../runtime/xnuhost/src/config.rs) and
[device profiles](../runtime/bridges/hw/host_device.rs) differ. Explicit
overrides win. S24 Ultra selects `display-ack=send`, `gpu-level=hold`,
`gpu-anim-hold-ms=1200` and `cpu-ui-hold-ms=250` (Boot 15k/15l).

- Generic `display-ack=done` waits for completion. With `send`, the direct
  shared-memory path can answer on enqueue with fewer than three previously
  unconfirmed frames (`DIRECT_SLOTS=4`, `DIRECT_TIMEOUT_MS=100`).
  The DRM path can answer on enqueue only with an empty copy mailbox and
  GPU blit off. Backpressure restores `done`. This overlaps drawing and
  copying. If tearing or stale bands appear, review the outstanding limit.
- Above 60 Hz, `send` adds `sheng-vsync-grid=1` unless overridden. The
  [guest tick](../kernel/patches/oneios-hosted/display/README.md) schedules
  the next absolute 1/Hz beat before notifying clients and skips missed beats
  without bursts. S24 Ultra reports fixed 120 Hz (`sheng-vsync-fixed=1`).
  `sheng-vsync-fixed=0` allows a variable range.
- `gpu-anim-hold-ms` (0–10,000, generic 0, also `ONEIOS_GPU_ANIM_HOLD_MS`)
  extends Top and the 8,333 µs budget on touch or entry to `Class::Front`.
  Without a hold, spawn gaps >35 ms after the 500 ms touch window can relax
  the budget to 16,667 µs and drive Top → Mid → Governor. Expiry restores
  normal policy. `display_off` and `quiesce` clear the window.

[Stock firmware references](s24u-firmware-mining.md) inform comparisons only.
At wqhd120hs `mdp-transfer-time-us` is 7,533, `smomo_setting.xml` has
`vsyncMove=3 ms, early=1 ms, late=6 ms`, and `qsync-mode-min-refresh-rate`
is 105. A 96 hs mode exists. `thermallevel_to_fps.xml` maps levels 1–2,
3–4, 5–7 and 8–10 to 144, 120, 90 and 60 respectively. The fixed-rate
guest still uses OneiOS thermal safeguards.

#### December 3 baseline

[Sessions and original audit](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/gpu-pacing.md#L220-L279) predate current defaults.
Batches 11/12 on 0.1.57 included batch-13 input/KGSL changes. Interactive
interval p50 was 16.8 ms despite 3.1/3.7/8.8 ms GPU retirement,
1.3–3.7 ms helper answer and 0.5–8 ms pre-submit in good segments.
Best scroll reached 94.8 FPS, p95 25.2 ms, max 109.6. A flush waited for
copy, and late ticks reset the cadence.

`2026-12-03-addon24446/xnuhost3.log`, `0.1.58-perf0119`, reported
`ignoring unknown key display-ack` with no grid argument. `9da5d2fd`
only handled Shm `post_locked`. Current DRM uses `drm_post` too.

| Active GPU windows (≥10 frames) | Windows | Frames |
| --- | ---: | ---: |
| ≤10 ms, 97.8% during pre-touch wallpaper | 5/12 (41.7%) | 1,560 |
| >10–18 ms | 2/12 (16.7%) | 532 |
| >18 ms (24–62) | 5/12 (41.7%) | 1,235 |

Across 3,327 frames, window p50/p90 was 12.77/61.81 ms, weighted mean
23.32 ms (42.9 FPS). None of seven post-touch `frame:` windows reached
8.4 ms p50. Opens took 12.6–16.8 ms p50, 83.9–134.2 p95. Idle/poster p50
was 50.3 ms.

- App/poster launches consumed 725–741% of 800 CPU, 22–43% vCPU runqueue
  wait, 551k–933k faults/30 s, `VM_compressor` and `tasks: trim` pressure.
- `up +87 / down +85`, `missed +81`, `over budget +257`,
  `mid 7.6–68.9 ms` indicate repeated level changes. DRM copy held flush
  for 1.6–5.7 ms.
- Thermal `trapping` at 46.0–47.8 °C case and 95–96 °C SoC accompanied
  `step 2 = 0` and clocks at 97–100% of top. No xnuhost CPU cap applied,
  so changing `thermal-cap-dwell-ms` would not address that sample.

### S24 Ultra frame pacing during the 24B156 upgrade (2026-12-04)

`out/session-logs/2026-12-04-airfix/post-upgrade/fps-current.log`,
SM-S928B, `0.0.0-dev` (`1e33e8fa99ff` dirty), KC `f4ad3c260fe0`.
DRM 1440×3120 at 120 Hz, hardware LTPO LFD 10–120 Hz (lines 34–37).
Times use the host log clock. [Detailed window references](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/gpu-pacing.md#L281-L365).

| Window | Guest flushes/s | Flush interval p50/p95 | Flush to next first GPU submit p50/p95 | GPU fence retirement p50/p95 |
|---|---:|---:|---:|---:|
| 70089.853, setup/migration, line 3332 | 119.1 | 8.4/12.6 ms | 6.3/10.5 ms | 2.6/3.1 ms |
| 70492.158, setup with input, line 7590 | 69.6 | 10.5/50.3 ms | 6.3/50.3 ms | 2.1/6.3 ms |
| 70585.017, quiet interval between gestures, line 8832 | 19.0 | 50.3/83.9 ms | 50.3/67.1 ms | 2.1/7.3 ms |
| 70595.087, hot GPU stall, line 8976 | 16.3 | 67.1/117.4 ms | 8.4/67.1 ms | 58.7/117.4 ms |
| 71053.395, touch-heavy, line 14058 | 79.7 | 10.5/29.4 ms | 6.3/25.2 ms | 5.2/10.5 ms |
| 71095.915, touch-heavy, line 14722 | 62.6 | 10.5/41.9 ms | 7.3/33.6 ms | 5.2/12.6 ms |
| 71105.921, touch-heavy, line 14872 | 50.8 | 14.7/50.3 ms | 10.5/50.3 ms | 10.5/16.8 ms |
| 71614.904, idle, line 20331 | 10.1 | 100.7/134.2 ms | 100.7/117.4 ms | 2.6/11.2 ms |

- **Migration.** 111.7–119.1 guest FPS at 69949.693–70390.275 before
  first gesture 70441.577. backboardd 137%, installcoordinationd 77%, lsd
  48%, migration 25%. Host 738% of 800, 0% sampled guest idle, substantial
  runqueue wait, 98–100% top CPU residency. KMS queued 1,190, replaced 13,
  confirmed 1,177 at 8.4/10.5 ms inter-retire p50/p95 with zero buffer waits
  or flips >50 ms. Commit-to-retire p50 16.8 ms means about two beats of
  display latency despite near-120 output.
- **Input.** Three touch-heavy windows had 142/228/331 samples, p95
  41.9/50.3/50.3 ms. Most delay preceded submit, with added GPU cost at
  71105.921 (459 backboardd and 322 other fences). All requested Top,
  no governor misses. These logs cannot separate execution, queue delay
  and actual clock residency. Helper answer p95 was 0.2 ms throughout,
  no adjacent KMS buffer waits or flips >50 ms.
- **Heat.** The 70595.087 retirement spike preceded the 70603.248 affinity
  restriction even with Top requested and no governor misses. During
  `sleeping`, scans continued ~8 ms apart while guest buffers backed up
  and events merged. P-vCPU mask `0x63` → `0xfc` at 70633.399.
- **Idle.** ~10 guest FPS, ~100 completions/report, no replacements, waits
  or late flips. Exclude untouched periods from interaction comparisons.
  A 100.7 ms pre-submit median fits idle LFD cadence. Earlier
  `2026-12-04-owner-new/xnuhost.log` had idle medians of 50.3 ms too.
  Neither identifies timer slip, a cold core or scheduling delay.

#### Compare CPU hold with an authorized fix

The r3 binary matched preboot sums and parsed `cpu-ui-hold-ms=250` and
`frame-gap-probe=1`, but `GIVEN_KEYS` omitted both, leaving zero and no
`frame-gap:` output. The same run confirmed `send`, grid and a 1,500 ms
GPU hold (lines 23, 147, 60). File merge now honours both keys and explicit
CLI precedence. The historical 2D host build passed 268 xnuhost tests,
including merge and counter deltas. Phone validation of that fix was pending.

Only compare on an [already prepared installation](../CLAUDE.md#existing-phone-installations)
with authorization for the fix, configuration changes and both boots.
Keep the runtime, image, engine, starting temperature and interactions
constant. A boot request alone authorizes no install, staging, wipe or
engine change.

1. After migration and Setup settle, return to One UI and record
   `oneios-tool phone conf show`. For the baseline use
   `oneios-tool phone conf set cpu-ui-hold-ms=0`. If using the existing
   `frame-gap-probe=1` diagnostic, keep it identical on both legs.
2. Follow the existing switch workflow. Verify effective `switches:`.
   Capture 30 s untouched, 30 s repeated swipes on the same screen, then
   the same app opens. Save `oneios-tool phone log --save FILE` and
   `oneios-tool phone pull-log DIR` separately for each leg.
3. Return to One UI. Repeat with only `cpu-ui-hold-ms=250` changed.
   Restore prior settings on return, unsetting only previously absent keys.
4. Compare active flushes/s and interval, pre-submit, GPU and touch-to-flush
   p95. Check helper answers, `oneios-display-report=10` vsync `late=`,
   KMS completions/intervals, `perf:` and `thermal:`. Seek 16.8 → 8.4 ms
   median and better tails without faster idle or earlier thermal restriction.

`frame-gap:` differences cumulative vCPU counters over each flush interval,
using one clock for wall, busy and idle. Host runqueue wait is separate.
Residual includes time outside guest turns and idle. Credit spans at end.
Each flush reads schedstat per vCPU, so confirm small differences without
this diagnostic in the fix comparison.

<a id="native-drm-takeover-experimental-vulkan-damage-copy"></a>
### Experimental Vulkan damage copy during DRM takeover

**Opt-in on every profile, including S24 Ultra.**
[The S24 Ultra rule](../runtime/xnuhost/src/config.rs) enables only
`gpu-kgsl-ui-rb=1` for confirmed SM-S928 DRM takeover with input.
`display-drm-gpu-blit=0` remains the default. Explicit values win.
Enabling GPU blit suppresses early DRM acknowledgement even if the worker
falls back to CPU. See [the profile regression](../runtime/xnuhost/src/config/tests.rs).

`display-drm-gpu-blit=1` requests the Android dynamic `bin/oneios-drm-blit`
worker. xnuhost stays static. Require native-size 32-bit atomic DRM and
Qualcomm Vulkan DMA-BUF import of guest and KMS PRIME buffers. Pass each
buffer once per import over a private socket, then slot ids and geometry.
Allocate against exported length, expose only the visible pixel span.
If Vulkan requires more, report source/destination slot, span, available
and required bytes and alignment.

- Wait for transfer before KMS queueing and guest acknowledgement. On
  startup, import or safely completed copy failure use CPU. If writing
  may continue, stop the session. Check `GPU copied` bytes plus presented
  gaps in `display: drm damage:`. Damage percentage includes CPU and GPU.
  Host tests cover geometry and wire format. Device support, FPS and
  thermal gains require separate evidence.
- Oversized 32-bit scanouts (S26 1290×2796 on 1080×2340) update one
  guest-sized shadow, preserving partial updates. Fit synchronously on
  CPU without changing guest size, native mode or refresh. No asynchronous
  copy or Vulkan resizing. `display: DRM CPU fit` identifies the path.
  `display: DRM fit:` counts successful panel writes, visible CPU bytes,
  total fit/copy time and zero GPU bytes independently of guest flushes.
- Keep old front and pending buffers reserved until a matching flip
  event or successful sync-file status proves release. Readability with
  error is insufficient. At 50 ms mark late. After 1 s without completion
  return to Android ([iDroid #149](https://github.com/tiann/iDroid/pull/149)).
  Retry busy modesets. Legacy in-place `DIRTYFB` is for rejected flips
  and modesets. See [damage tracking](idroid-frame-handoff.md#drm-tile-tracking).

## Native IOMobileFramebuffer frame timing

The native 24B156 display bridge reports the swap ID and Mach handoff time through
type 3 frame-info notifications. See [the native runtime notes](native-runtime.md#lock-screen-frame-info-on-24b156)
for the selector contract and lock-screen validation steps. Host-tested only.
