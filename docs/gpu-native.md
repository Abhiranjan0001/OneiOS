# Native GPU host and scanout

[Graphics paths](gpu-paths.md) · [Scanout protocol](../runtime/ikernel-gpuhost/PROTOCOL.md) · [Device measurements](gpu-measurements.md)

For a running iKernel session, match the GPU service, guest connection and
[committed flip](gpu.md#automatic-profile-graphics) before investigating stalls.
For a requested update use [stopped-root replacement](build/v54.md#update-a-stopped-native-v54-root).
Keep the original binaries, libraries and hashes for rollback. A [boot request](build/phone.md#boot-an-installed-system)
grants no permission to update them. Check the manager’s planned writes first.

## Native iKernel GPU startup and completions

Reims uses the matching library, signed bundle and driver with loader shim and
hooks. The host can use vendor Vulkan where Turnip cannot run. An early S25 Ultra
capture stopped between scanout handshake and service announcement without a
startup error. The packaged Turnip source includes A830 `0x44050001`.
Confirm actual driver selection, listening, connection and continuing flips.
A dead configured host aborts setup. [Refusal backoff](port-handoff/gpu-host-reconnect.md)
spaces new attempts while existing connections stay open.

The [interrupt consumer](../runtime/ikernel-gpuhost/src/host.rs) reuses scratch,
counts every interrupt, wakes the service thread once per wait and signals each
reply waiter individually. It skips empty broadcasts. Presents use stack storage
and avoid waking copy waiters twice after early acknowledgement. Guest release
word `0x1` needs neither of two port lookups. The `still in flight after 50 ms`
warning measures time awaiting a posted Reims reply, excluding acquisition of
the present mutex. Delivery bounds include gaps between command-buffer parts.

| S24 Ultra capture | Evidence and limit |
| --- | --- |
| Boot 23 | 26,512 sampled completions. Counters alone cannot settle visible flashing. |
| Boot 24, second capture | 24,213 successful presents, eight still in flight after 50 ms, zero release waits. BackBoard had 26,159 sampled completions. At 313517.254 delivery p95 upper bound reached 26 ms with ten frames in 1.01 s. Individual causes unknown. |

Host and Android checks cover delivery, writers, download failure and concurrent
release. The fake device joins its interrupt thread before unmapping rings.
For unverified GPU host changes compare `gpu-host: delivery`, warnings,
`ikernel: scanout:` and `thermal:` during app switches, lock and wake.
Check for stale content on screen.

### Native screen recording shared events

BackBoard registers an IOSurface listener on recording start. [Reims](https://github.com/tiann/iDroid/pull/1326)
checks Metal's queue getter or the object-typed ivar on a recognized IOSurface
listener and uses its supplied queue, otherwise the default dispatch queue.
Upstream tests cover immediate and deferred delivery for both classes. Check
repeated start/stop, saved playback and BackBoard survival on a phone.

### Native IOSurface write and present ordering

- Track the latest outstanding writer fence per queue. Retire only that queue's
  writes through the completed sequence and wake waiting CPU locks. Preserve
  successful in-place writes completed before publication. On failed download
  keep the surface dirty and fail the lock. Pin the last-released block through
  writer waits and offset-based downloads. Late replies leave newer frames shown.
  See [Switch reference](https://github.com/brunostjohn/ios-on-switch-lmao/commit/1953396)
  and [guest ownership](port-handoff/wallpaper-guest.md).
- With [panorama exports](https://github.com/tiann/iDroid/commit/27741987) under
  a single write lock, each Mach handoff advances the host generation of a clean
  in-place surface. Writable unlock changes the public seed. Keep pending writes,
  downloads and releases ordered. Pin mapping and backing across concurrent
  release. Linux tests covered repeat exports, invalid and busy requests, races
  and the pinned wire. `metalsurf --publish` remains unbooted.
- A [bulk-only surface](../runtime/ikernel/PORTING.md#iosurface-attachment-publication)
  can return an empty dictionary before the first keyed write. Cross-process keyed
  lookups survive concurrent release. Create and lookup preserve
  `IOSurfacePlaneExtendedPixelsOn{Left,Right,Top,Bottom}` for planar and non-planar
  data. [Plane records](../runtime/ikernel/src/iosurface.rs) store right, bottom,
  left, top at `+0x88..+0x94`. This preserves 8-pixel HEIC tile borders for
  videocodecd and ImageIO ([iDroid #2732](https://github.com/tiann/iDroid/pull/2732),
  [#2838](https://github.com/tiann/iDroid/pull/2838)). IOSurface and IOKit host tests passed.
- When the host is **not showing** the front, a two-buffer compositor may need it
  back before the replacement fence can fire. Within 100 ms of a present attempt,
  a valid replacement layout allows early front retirement before superseded
  evented waits. Keep fence order and notify a missed reader. Normal scanout,
  blank barriers and unfenced swaps are unchanged.

### Native shader reflection and compute cache

Equal stage specializations share ordered reflection. Evicted AIR graphs drop
outside the cache lock. One lookup classifies compute lowerings, refusals and
partition markers, retaining the request digest across misses. [Switch reference](https://github.com/brunostjohn/ios-on-switch-lmao/commit/f3ff871).
Host-tested. Compile time and pacing need a device comparison.

[Transfer ranges](https://github.com/tiann/iDroid/pull/1194) group padded rows
and image gaps into 4 KiB runs separately for reads and writes. Unbounded uses
or over 64 disjoint runs on either side synchronize the full buffer.
[Threadgroup limits](https://github.com/tiann/iDroid/pull/1132) apply the device's
limit to guest-sized workgroups. Runtime-sized direct dispatches can run on
lower-limit GPUs such as Mali. Metal limits still apply.

### Native 10-bit HEVC surfaces

iKernel distinguishes plane backing starts (including explicit zero) from visible
offsets. Reject short and overlapping allocations for both plane sizes and visible
rows. Non-planar locks preserve visible offset. Scanout requires zero offset.

[Main10](https://github.com/tiann/iDroid/pull/1310) format 505 requires two planes
of `x420` (video range) or `xf20` (full), 16-bit luma plus interleaved 16-bit
chroma. Reims uses BT.601, BT.709 or BT.2020 from IOSurface, defaulting to BT.601.
Subtract positive green chroma terms to avoid Adreno 830 vendor signed multiply
errors. Missing second-plane texture support still refuses import. MediaCodec
continues to output NV12. Check reference colors and lock/wake during Main10 playback.

### Native HDR presentation

SDR is the default. [HDR qualification and rollback](hdr.md) require a tagged
final surface, negotiated AB30 and a verified panel transition. Main10 alone is insufficient.

### Native ikernel KGSL idle boost

The [KGSL watchdog](../runtime/xnuhost/src/ikernel_host/kgsl_boost.rs) saves the
Android floor and restores it at idle, display-off and exit. It checks thermal
state before scanning UI threads. Peak clocks remain available subject to
thermal limits. Preserve [battery return and CPU safeguards](../CLAUDE.md#protect-the-return-to-one-ui).

| Signal | Hold policy |
| --- | --- |
| Touch or panel wake | Boost immediately. Accept gaps ≤250 ms within 500 ms of input. Coalesce redundant wake writes during continuous motion. |
| Unattended animation | Accept gaps ≤25 ms. Slower scenes need ≥10% busy. After 2 s of fast flips, require ≥20% to extend and ≥70% to re-enter. Missing busy data grants no extension. |
| Isolated late flip | Remember the last fast flip for 250 ms. Slow ticks cannot extend that window. GPU-only renewal and steady re-entry release CPU minima. Refresh active thread lists at most every 5 s at a stable tier. |
| Delivered power-down on a lit screen | Allow two configured holds, bounded at 2,500 ms unless the ordinary hold is longer. A 1,200 ms hold covers 2,400 ms from key-down. Check heat each ordinary interval. AOD wake gets one hold. Off cancels both. No extension on release, repeat or failed send. |

[Report #467](https://github.com/akshaynexus/OneiOS/issues/467) found 29–40 ms gaps
about every 4 s in a 120 Hz stream restarting the 2 s burst and 1,200 ms hold.
Host tests replay these gaps and touch during GPU-only holds. Phone verification
remains open. See [power validation](port-handoff/ikernel-power.md#validation).

With the panel on, a fresh `gpu-host: compute demand` record can briefly raise
GPU and matching application CPU floors between display flips. Only the GPU
child's records are accepted. Thermal limits, screen-off handling and the One UI
return guard take precedence. The host counts nonoverlapping, recently completed
work by app: a first notification needs 100 ms of GPU work in a second, renewals
within two seconds need 50 ms, and a completion older than 500 ms cannot extend
the boost, so long split buffers can underreport demand. The
`gpu-host: memory totals` line keeps numeric import and copy counters from Reims
reports longer than a normal log line.

### Native AOD input and wake latency

Raw touch and pen reach iOS in AOD without starting CPU/GPU holds. Side key,
double tap, accepted wake and real animation still qualify. An On transition
extends an active key hold without a second wake write. [Boot 38](port-handoff/boot38-pacing.md)
had 27 releases in 127 s and just two clock updates. Compare
[panel policy](hardware-power.md#s24-ultra-panel-policy-boot-35) with actual cadence.

In [#470](https://github.com/akshaynexus/OneiOS/issues/470) (SM-S918U1, 24C69,
0.1.110), 226–239 threads took 55–61 ms to scan. Key-down at 8685.407 woke
AOD, KGSL went Warm → Full at .408, scan ended at .468 and the panel reported
120 Hz at .734. Next window showed 20 frames/1.02 s, no drops or waits.
MercuryPosterEx used 517.5 ms over 15 completions. The scan end does not
identify first boost or explain all missed frames.

The worker verifies cached display processes and ancestry, applies existing
tiers as it discovers threads, then walks remaining tasks once. Posters keep
their lower tier. `ui uclamp: burst` separates `first-display-us` (first verified
write or `none`) from `scan-us`. The 0.1.111 thermal limits, holds and idle
restoration remain. Host-tested and Android linted. For a matched side-key wake
compare both timings with `input: power key`, `panel power`, scanout, SwapBegin
timeouts, delivery and heat. Confirm idle release and recovery.

### Frame hints and cold launches

[Frame hints](../runtime/ikernel-gpuhost/src/frame_hint.rs) default on in native
takeover ([iDroid #3081](https://github.com/tiann/iDroid/pull/3081),
[#3623](https://github.com/tiann/iDroid/pull/3623)). An off-path worker uses
Android `performance_hint` or vendor `IPower/default` via `onehal::power` when
system_server stops. Rank active vGPU workers ahead of sleeping queues.
Limit each host and guest hint session to **31 thread IDs**. A vendor HAL’s
128-byte field holds a count and 31 IDs. Exceeding this limit caused a kernel
panic. Keep the guard in `onehal::power` too. The report queue holds 32 entries.
Keep the latest SpringBoard main thread beside the compositor, guard against
unexpected realtime promotion, and close on SIGHUP (return) or SIGTERM.
[Placement scans](https://github.com/tiann/iDroid/commit/2578e0cbf5ba4a7b3e6709dd72a511e160aec3bf)
reuse successful placements and run at most twice per second during queue creation.

After a suspended start, `FRAME_THREAD` kind 2 identifies a cold foreground launch.
Verify the peer main thread and request ADPF headroom at most once per 100 ms.
The 100 ms guest minimum ends on its first measured frame. [HomeCores](../runtime/ikernel/src/home_cores.rs)
can place that main thread on faster cores in its cpuset for 1.5 s. Explicit
affinity wins. Clones and forked children keep the original mask.
`ikernel-features=-frame-hint` suppresses the message and sets `--no-frame-hint`.
`-home-cores` disables placement. Host-tested, cold launch latency unmeasured.
Check `gpu-host: the frame hint:` during Safari video, transitions and wallpaper saves.

Only Mali/PanVK (`IDROID_VULKAN_DRIVER_NAME=libvulkan_panfrost.so`) on
`--display RELAY` unlocks DisplayOut during acquire polling with a 500 ms
monotonic deadline. `replace_reader` waits for active polls ([#3591](https://github.com/tiann/iDroid/pull/3591)).
DRM `--scanout` passes acquire fences directly to KMS.

### Native display queue ordering after Boot 35

[Metal scheduler 0013](../runtime/ikernel-gpuhost/patches/metal2vulkan/0013-prioritize-ready-display-and-stage-fence-updaters.patch)
compares newly ready work with queues regaining room. Higher effective priority
wins, held commands break ties. A fence waiter submits the producer first,
following earlier holds if it has no staged group. This avoids repeatedly
flushing an empty group. Check event identity and signal value before locking
for priority inheritance. Surface holds and reply timing stay unchanged.

Host checks passed 71 GPU host and 19 scheduler/fence/event tests (lavapipe,
no validation layer). No boot for this change. For a requested library update,
`oneios-tool build ikernel gpu --gpu-parts lib` produces `gpu/lib/libreims_vgpu.so`.
Compare both Boot 35 drags and locks at matched temperatures, including visual
checks for stale wallpaper and transitions.

### Native Turnip compiler memory

[Galaxy reports](port-handoff/s26-compile.md) show low headroom during pipeline
creation. The optional Android worker can return unused bionic pages during and
after compilation, disarms at idle and retries on a later compile if refused.
Required workers keep their error handling. There is no fixed compiler cap.

- Before speculative finishes, including the first, share a 100 ms pressure
  sample. Low headroom defers variants to first use (`render-finishes-deferred`),
  potentially increasing first-use latency. [Large cold compiles](port-handoff/turnip-scratch.md)
  coordinate first draws and speculative work. Ordinary shaders, warm hits,
  compute and submission remain parallel. One compile can still exhaust memory.
- [Turnip](port-handoff/turnip-loop-expansion.md) avoids optional expansion of
  expensive indexed loops, reduces scratch and preserves buffer ownership on
  allocation/cache failure. For Flocon compare scanout, private RSS, allocation
  failures, lock/wake and return with the extension enabled.
- [Dynamic read-only render tables](port-handoff/turnip-scratch.md#shared-render-tables)
  totaling over 16 KiB through 1 MiB can share a GPU buffer per vertex or fragment
  stage, uploaded once per pipeline. Small tables, writable locals and compute
  stay unchanged. Host-tested only.

### Native scanout fence ownership after Boot 35

The first-flip test waits for the readiness callback after the fake display
records the flip and joins the worker before checking duplicates. On S24 Ultra
at 319894.204 the first flip logged `acquire_fence=yes`, `out_fence=yes` and
`release_fence=prev(sde_output_fence)`. The 10 s ending 319924.390 had 1,105
flips without skips, drops or busy retries.

Keep the original KMS output fence on the displayed frame to save a duplicate
and close per fenced flip. `EBUSY` stops polling a signaled fd but retains it
for `RELEASED`. A forgotten active buffer keeps its descriptor until retirement.
See [SDE PP_DONE and standard DRM release rules](../runtime/ikernel-gpuhost/PROTOCOL.md#xnuhost-to-gpu-host).
Control data and the one received fd use stack storage.

In `runtime/`, `cargo test --locked -p xnuhost --lib ikernel_host::scanout_link`
passed 15 tests including fd identity, delayed retirement, malformed packets,
busy retries, video and wake. Library rerun passed 617 (3 ignored), Android
arm64 check passed. Not booted for this optimization. Compare first flip,
release waits, visuals and thermal state. Per-flip savings cannot explain
long-gap AOD CPU spikes.

### Radeon AIR shader reuse and persistent cache

This is the separate [hosted Xclipse add-on](a56-gpu.md). Within a Gallium
context, identical lowered NIR shares live vertex and fragment stages but keeps
blending and other pipeline state separate. Last owner deletes the stage.
The radeonsi ACO disk cache id includes Mesa pin, patches and toolchain.
`MESA_SHADER_CACHE_DIR` wins, then Metal's per-process container, Darwin cache
directory, then a process directory under HOME. `MESA_SHADER_CACHE_DISABLE=true`
disables persistence and `RWA_DISABLE_STAGE_CACHE=1` disables sharing. Both
optimizations default on without changing Qualcomm.

Adapted from [obviouslyvoid](https://github.com/obviouslyvoid/obviouslydarwin/commit/f182d8bb9fb4026449cd43e4843bb80ba2e73d8d).
The [fork's S25 FE](https://github.com/obviouslyvoid/obviouslydarwin/commit/8ed74243d)
took 194 s cold and 142 s warm to first frame. OneiOS has host evidence only
for fragment survival after one pipeline is destroyed. Compare cache location,
first buffer and first frame at matched temperatures before claiming a gain.

### Native guest graphics backports

[The second iDroid pass](port-handoff/idroid-next.md) tracks event sockets
during connection and borrowing for [fork cleanup](https://github.com/tiann/iDroid/pull/2056)
and reuses [thread-local replies](https://github.com/tiann/iDroid/pull/1758) with
per-call limits. Display connection and renderer pin stay separate.

Without an offline Metal compiler, `oneios-tool build ikernel guest` with
xtool embeds pinned shader source in `metaltri`, `metalsurf`, `metalblur`,
`metalfetch`, `metalroute` and `metalxr`. Tests call
`newLibraryWithSource:options:error:`. [Build options](build/ikernel.md)
accept `IOS_METALLIB`. `metalrecord` checks both padded CoreVideo planes
after a Metal store. These tests were host-built only. The S24 Ultra boot
used the installed renderer.

### Wallpaper and snapshot surfaces

[Known lossless formats](https://github.com/tiann/iDroid/pull/1050) become linear
at creation, including `&20h` → `2C0h` (RG16Float). Unknown compressed formats
return `kIOReturnUnsupported`. On S24 Ultra 24B156 Boot 38, SpringBoard's
1440×3120 `&8f0` requests failed the four-format check. Now `&8f0` and `&8v0`
become `420f` and `420v`. Discard tile strides and size estimates, validate
chroma geometry and align both NV12 planes without per-frame conversion.
Host tests covered odd and observed sizes, both ranges, 64/256-byte alignment
and invalid geometry. Android build passed. Boot 48 committed 1440×3120 with
[256-byte CoreVideo defaults](port-handoff/idroid-60c27551.md). Cadence remains separate.

Boot 38 had BackBoard, SpringBoard, PosterBoard and MercuryPosterExtension
queues. A separate vImage ARGB8888 channel-writer fault killed Mercury during
preview. [Snapshot writers](port-handoff/g4.md#concurrent-snapshot-writers) and
[Reims ownership](port-handoff/metal-wallpaper.md) need matching `ikernel` and
`libreims_vgpu.so`. Host tests cover a second pending fault after restoration
and cross-format views through image moves. Verify extension survival, color,
lock and wake separately.

For Astronomy's AegirPoster only, translate BGR10_XR_sRGB (555) to BGR10_XR
(554) in descriptors, views and attachments. Calliope keeps packed XR and GPU
rendering but linear transfer can change color. After 1 s off or in AOD,
wallpaper extensions may wait 100 ms after publishing and returning the GPU
connection. Screen-on wakes them. Exclude backboardd, PosterBoard, event
handlers and completion reads. This differs from [experimental poster admission](../runtime/ikernel-gpuhost/patches/reims-vgpu/README.md#experimental-wallpaper-poster-admission-android-ikernel).

## S24 Ultra evidence

These [recorded sessions](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/gpu-native.md) used different workloads and starting temperatures.
The following values describe those builds. No aggregate speedup follows.

### Boot 24 compiler CPU on the S24 Ultra

| Boot | Observed | Change or outstanding question |
| --- | --- | --- |
| 24 | 1440×3120, 120 Hz. Host 359.7% CPU/4 s, three graphics workers 99–100% each. Stacks 26 s apart in `nir_compare_deref_paths`, Turnip `e46552755b80d9c0170f85490f58d43c04cd042c`. Trapping at 46.2 °C case. | Mesa 0005 forgets old copy facts after alias checks at 128 per linear bucket. Keep unproven operations. CPU compiler time is separate from GPU use. |
| 25 | First change only. 1,197/1,201/1,199 flips per 10 s, SoC 95 °C. Three workers each over 90 CPU seconds in `nir_opt_dead_write_vars`, `b7dcf0d3a15bfe1f4a5ec3d7c819081af766988a`. | 0005 also drops dead-store tracking after 128 candidates per store, retaining forgotten stores in NIR. |
| 26 | Both bounds. Vulkan frames then signal 9 at 315017.098 after jetsam shed processes with 569888 kB available. BackBoard pipeline abort 4.36 s later. Restart failed all 2,720 presents. | Sender unknown. Framebuffer publications alone do not prove acceleration. 0006 widens the cost product and uses normal heuristics above 64 hinted trips or 2,048 estimated instructions. |
| 27 (24B156, Dec 14) | First direct Vulkan frame. After 124 s, 11,868 successes, zero failures or IDFB. 960 moves/8 s at 119.9 Hz, separate windows 77 and 120 frames. At 120 s, SoC 76.4 °C, case 40.1 °C. | Host survived past the earlier failure. No forced-loss recovery test. Camera dotFix still lacked a storage format. |

The Android driver built and overlay checks passed. Compare
`oneios-tool phone ikernel diag --stacks`, `phone procs`, scanout and thermal
logs during matched interaction. For authorized rollback with iOS stopped,
`oneios-tool phone ikernel update --runtime-file lib/libvulkan_freedreno.so=PATH`
restores the saved driver. Use `lib/libreims_vgpu.so=PATH` for the library.

### Lock and boost measurements

- Boots 21 and 31 kept renewing at quiet 20 Hz (200 flips/10 s, ~25 ms
  backboardd GPU time/s) and unattended 120 Hz (1 GHz at 14% busy).
- Boot 33 idled at 231 MHz and reached 1 GHz on touch. A 6 s bench delivered
  720 moves/6016 ms, 719 frames/6.06 s across six windows (112–121 FPS).
  No drops or waits. Lit power key at 318480.949 skipped boost, hold expired
  318482.499, dim began 318482.982, surface 2 exceeded 50 ms at 318483.029.
  Delivery bound 56 ms over two completions. This identifies a coverage gap only.
- Boot 34 still had a late present at 319578.119 with [key boost](https://github.com/akshaynexus/OneiOS/commit/27c2f8cf).
  Two locked drags failed to sustain motion. Unlocked 30 s averaged 114.54 FPS
  over 28 windows (minimum 100.99). Both boots sent brightness targets 1 ms
  apart, now [coalesced within 8 ms](https://github.com/akshaynexus/OneiOS/commit/ad836718).
- Boot 35 repeated `oneios-tool phone ikernel bench --unlock --seconds 30`.
  First 105.18 FPS (27 windows, low 77.23), repeat 97.62 (28, low 87.00).
  Neither dropped or waited. First lock had no warning. Repeat reached heavy
  pressure at 96.9 °C SoC with six late presents at 320029.334–320030.088.
  Successive windows sent 16/32 frames. MercuryPosterEx completed 30 buffers
  in the first. BackBoard used 504.8 ms over 37 completions, delivery ≤5 ms.
  Neither change eliminated stalls. Individual Vulkan submissions remain unidentified.

### Native GPU host release fences

Boot 16 logged `release_fence=prev(sde_output_fence)`, 59 releases/1.02 s
and zero waits. Inline received fences remove a heap allocation/free. Holding
the state lock through send saves two atomic reference updates. In
`runtime/ikernel-gpuhost`, `cargo test --locked` passed 74 including rejection
and closure of surplus descriptors.

On December 15 (24B156), 0.1.88 and the same package with rebuilt `ikernel`
and `ikernel-gpuhost` reached `guest ready: first frame`. Ten-second 120 Hz
drags averaged 119.83/119.90 FPS across eight complete windows each without
drops or waits. The second started later and hotter (42.4 vs 32.9 °C).
No lock/wake test. Before it, 1,196 flips/10 s coincided with ~23 ms/s
backboardd GPU time. A separate 5 s startup sample measured SpringBoard
108.5% CPU and GPU host 100.9% (one core = 100%). Content change was unknown.

### Native frame changes on the S24 Ultra, 2026-12-15

[Native diagnostics](build/diagnostics.md#native-display-and-service-diagnostics)
can sample linear AB24/XB24 separately from timing. Four workers compare up to
24 consecutive shown sequence pairs after release fences and dma-buf read access.
Count visible RGB by strips, excluding alpha, X and padding. Log the second
sequence and differing pixels. Busy sampling skips arrivals, fence timeout ends
the sample. The 1% threshold measures area only. Normal display does no comparison.

On rebuilt 0.1.88 at 1440×3120, all 24 pre-input pairs changed (peak 20,759).
Early drags peaked at 1,763 and 1,757, another lacked a usable fence.
During `bench --unlock --seconds 10 --hz 120`, 16/24 changed ≥1% (peak
1,723,198). Afterward seven matched and 17 changed ≤661. Layer unknown.
A separate unsampled drag averaged 75.81 FPS over eight windows, low 43.56,
no drops/waits. BackBoard GPU time rose 19.7 → 755.8 ms/s at 40.9 °C case.
Host tests passed 368 iKernel and 78 GPU host checks.

### Native motion timing on the S24 Ultra (2026-12-15)

Direct slots retire inline, AImageReader by callback. Wake blocked senders only.
KMS timestamps count successful commits, zero means unshown. Histograms span
report boundaries and reset on reconnect. Copy guest counters under lock, log
outside it, skip extra timestamps without tracing. Keep eligible SwapEnd gaps
across windows. Idle gaps may be intentional. Separate maxima need not describe
the same frame.

At 1440×3120, 120 Hz on 24B156, A–F used 12 s unlock, 12 s drag, then 15 s
drag. Compare complete windows of the final drag. G3 and G4 below add compression.

| Build | KMS FPS | Intervals | >12.5 ms | >20 ms | Max ms | Guest max ms | Case °C |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | --- |
| A | 116.14 | 1521 | 19 | 13 | 54.676 | — | 39.0–39.1 |
| B | 116.45 | 1527 | 19 | 10 | 51.930 | — | 43.1–43.4 |
| C | 116.68 | 1531 | 14 | 9 | 54.673 | — | 41.2–42.1 |
| D | 116.74 | 1527 | 17 | 10 | 46.900 | 49.786 | 39.8–41.0 |
| E | 116.36 | 1520 | 17 | 11 | 53.050 | 60.264 | 38.5–40.2 |
| F | 116.89 | 1526 | 15 | 10 | 46.338 | 50.901 | 34.2–35.9 |
| G3, 15 s | 116.77 | 1535 | 10 | 9 | 55.477 | 57.294 | 33.9–35.0 |
| G4, 20 s | 104.41 | 1894 | 237 | 47 | 31.413 | 41.931 | 34.2–34.3 |

- A rebuilt native binaries with original library. B added 0014, preserving
  DONT_CARE only for fully overwritten single-color Reims windows. Keep scratch,
  partial, letterboxed, explicitly cleared and blanked loads. Lavapipe present
  tests passed without validation.
- C added swap changes and ordinary app priority for WidgetRenderer. Stalls
  persisted. D restored priority and added [clock and child notifications](native-runtime.md).
  No unshown frames, drops or waits. Unlock max 139.664 ms. At 30 s, host CPU
  442%, SoC 94.6 °C. Host tests passed 371 iKernel (5 ignored) and 79 GPU host.
- E added VM/IPC changes. F kept all four hashes, changing only Ultra Island.
  Settled 5 s samples E → F showed SpringBoard 175.9 → 1.9% and session
  276.5 → 152.3%. Later F measured SpringBoard 1.0%, backboardd 58.3%, GPU host
  45.7% and ~120 commits/s without touch. SoC at 90 s was 95.0/81.1 °C.
  F at 120/150 s was 45.1/65.2 °C.
- F4 was a separate 20 s drag ending 97% GPU busy, 87.71 FPS/1,588 intervals,
  471 over 12.5 ms, 122 over 20 ms. Several backboardd windows exceeded
  800 GPU ms/s. No reported drops or waits.

### Direct scanout compression and swap timing (SM-S928B, 24B156)

F allowed compression but allocated linear slots. G requested Qualcomm UBWC
for GPU-only custom-driver RGBA8 slots and woke the swap worker only on
empty → nonempty. `ikernel-scanout-ubwc=0` restores linear for comparison.
The 1440×3120 window reported stride 5888 and six buffers.
`KMS ATOMIC_TEST_ONLY accepted modifier 0x0500000000000001 on split planes L=93+R=144`
preceded a fenced flip. Visual fidelity was unassessed.

G3/G4 coalesced 6/208 swaps with queue peaks 5.485/15.681 ms, present peaks
12.486/37.156 ms and no unshown frames. G4 beat F4 with both changes and
different load (769 vs 803 GPU ms/s over 18 backboardd reports). SoC at
90/120/150 s was 86.0/44.0/81.8 °C. This does not prove sustained cool operation.
Host tests passed iKernel 375, GPU host 79, supervisor 247 and phone CLI 55.
Watchdog wake suppression and injection reporting with `--step` then passed
248 supervisor and 57 CLI tests. Local records under `out/session-logs/` include
`motion-d3.log`, `motion-summaries-1215/`, motion-e3, f3/f4/f-settled and g1–g4.

### Drag distance and short transitions

On [735e4095](https://github.com/akshaynexus/OneiOS/commit/735e4095726fa2f78d0e2e5e2521354e5c5170a4)
with updated wake logic, motion-h2/h3 each delivered 1,800 moves in 15 s
at 120 Hz without missed host slots. Step 18 gave 117.74 FPS and seven gaps
over 20 ms, guest peaks 43–49 ms in five windows. Step 54 gave 104.48 FPS,
33 such gaps and 111 coalesced swaps. Last ten backboardd reports averaged
497/732 GPU ms/s. Case 34.0 → 35.6 → 37.4 °C. Content, direction and GPU
pressure varied together.

[Short transition tests](build/diagnostics.md#native-display-and-service-diagnostics)
score each open and close against touch and compact KMS times on one monotonic
clock. Close fences and log the first buffer outside the scanout mutex.
