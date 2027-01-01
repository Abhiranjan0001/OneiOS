# Hosted XNU rendering and memory

[Engine selection](gpu-paths.md) · [Guest driver and tests](gpu-kernel.md) · [Frame timing](gpu-pacing.md)

For a failed import, identify the renderer in `gpu:`, the guest entry count
and the failing ioctl. VBO address exhaustion, fragmented udmabuf metadata
and a rejected guest request can all surface as allocation failures.

## Original hosted renderer, November 2026

Droid-VM's drm2kgsl serves the DRM native context over `/dev/kgsl-3d0`.
The November 11 runtime 0.1.3 opened a context but hit [first-import ENOMEM](gpu-kernel.md#41-the-first-run-on-the-phone-and-its-cause).
Host tests covered IOKit matching and open only. The [Rust port](../runtime/RUST.md)
replaced the C host on November 23. That phone run logged SpringBoard and poster
contexts. The original Turnip plug-in and current NativeMetal build use distinct
compilers but share the hosted transport.

## 1. The path

1. Metal clients load `NativeAdrenoMetal.bundle`. Check [the installed backend](../userland/metal/README.md).
2. `AGXAccelerator` opens `AGXDeviceUserClient` type `0x4149`.
   `DROIDVM_VIRTGPU_*` calls reach `droidvm_virtgpu_call` in
   `DroidVMVirtioGpu3D.cpp` and the `DroidVMVirtioGpu.cpp` control queue (0005).
3. Hosted XNU sends virtio-mmio requests via `/arm-io/virtio-gpu`.
   xnuhost calls the renderer in-process and submits to KGSL. For non-KGSL
   render nodes see the [Xclipse path](a56-gpu.md).

## 2. Host side (`runtime/xnuhost`)

| Implementation | Responsibility |
| --- | --- |
| [virtio_gpu.rs](../runtime/xnuhost/src/virtio_gpu.rs) | 2D first frame. A renderer adds VIRGL, RESOURCE_BLOB, CONTEXT_INIT, CREATE_GUEST_HANDLE and DRM capset 6. Supports context creation, destruction and resource attach/detach, blob creation, map (`MAP_INFO_POOL` plus offset), unmap, `SUBMIT_3D` and `SET_SCANOUT_BLOB`. |
| [gpu3d.rs](../runtime/xnuhost/src/gpu3d.rs) | `Gpu3d` trait, recording tests and guest RAM segments → `UDMABUF_CREATE_LIST`. |
| [gpu3d_kgsl.rs](../runtime/xnuhost/src/gpu3d_kgsl.rs) | Resource chunks, statistics, completion and policy around drm2kgsl in place of virglrenderer.c and crosvm's rutabaga. |
| [gpu3d_kgsl_svm.rs](../runtime/xnuhost/src/gpu3d_kgsl_svm.rs) | Rust `USE_CPU_MAP` fallback with `uapi.rs` and `fences.rs` for older KGSL. |
| [gpu3d_amdgpu.rs](../runtime/xnuhost/src/gpu3d_amdgpu.rs) | Xclipse raw ioctls, self-test and renderer selection. |
| [gpuctl.rs](../runtime/xnuhost/tools/gpuctl.rs) | [Standalone renderer checks](gpu-kernel.md#4-gpuctl-the-check-on-the-phone). |

[drm2kgsl-sys](../runtime/xnuhost/drm2kgsl/build.rs) statically links 15 pinned
`external/virglrenderer` sources for DRM context, renderer, fences, tables
and Mesa utilities. Exclude `virglrenderer.c` and its GL, epoxy, EGL and
libdrm dependencies. Apply [numbered patches](../runtime/xnuhost/drm2kgsl/patches)
in filename order to copies in Cargo `OUT_DIR`. Each `+++ b/` names one
file (`drm2kgsl_renderer.c`, `drm_context.c` or `drm_fence.c`).
Compile with `-imacros config.h`. Keep the upstream checkout pinned.

- The Rust front locks renderer tables together. `oneios_drm2kgsl.h` declares
  extensions. `oneios_gpu_policy.h` supplies class names and priorities checked
  against Rust by `the_renderers_header_agrees`.
- `glue/oneios_glue.c` calls function pointers by id and forwards three
  variadic/liblog or `os_misc.c` interfaces to xnuhost. Host-only `oneios_sys.c`
  routes opens/ioctls to test doubles, replacing linker wraps. `oneios_kgsl_layout.c`
  checks `msm_kgsl.h` sizes and offsets against `tests/kgsl.rs` via
  `layout_matches_msm_kgsl_h`. `host_c11.h` adapts Mesa threads to glibc.
- Without sources, Cargo warns and `drm2kgsl_sys::AVAILABLE` is false.
  `oneios-tool build runtime` refuses this stage unless `XNUHOST_2D_ONLY=1`.
  `this build has no drm2kgsl` identifies the missing renderer. On KGSL hosts
  the runtime can still attempt SVM. Check the final renderer line.

### Guest memory and response pool

`mem.rs` seals the RAM memfd with `F_SEAL_SHRINK` for udmabuf. On the normal
KGSL path `MSM_BO_GUEST_ALLOC` means `HOST3D_GUEST` plus `CREATE_GUEST_HANDLE`.
Validate guest RAM, whole 4 KiB pages and coverage of the requested size.
KGSL imports and binds those pages directly at guest-selected GPU addresses.

There is no separate 1.0–1.3 GiB `gpu-pool=`. In session `c2d281a` backboardd's
936 MiB of own-task blobs were inside 6,254 MiB of guest RAM. `gem_new` rejects
other backing (`this host allocates no BO backing`). A Droid-VM-style
`--pre-alloc drm-guest-mb` would require guest buddy allocation, different
`taskPages`/`guestPages` and IOSurface handling, and changes to 0024's 64 MiB
window where pool pages fail `copyin`. Keep RAM fixed, prefaulted and locked
with `ram-giveback=0` and [return headroom](../CLAUDE.md#protect-the-return-to-one-ui).
Page arrays, scatterlists and IOMMU tables cost roughly 1% extra (estimate).
Compare KGSL process counters in `memory:` with `blobs made N, mean X us`.

The [board pool](../runtime/xnuhost/src/session/board.rs) reserves 8 MiB (`GPU_POOL_BYTES`)
between the kernel window and boot framebuffer unless `gpu=2d` or an early
2D selection skips it. Expose base
and size in `drm-host-pool`. drm2kgsl skips the first 2 MiB and allocates
16 KiB response buffers per context. When `encoder` is enabled, a separate 48 MiB
media pool follows. Both pools must fit the 64 MiB mapping bound.

<a id="21-the-drm2kgsl-patch-drm2kgslpatches0001-vbo-headroom-and-chunked-guest-blobspatch"></a>
### 2.1 VBO headroom and chunked guest imports

[Patch 0001](../runtime/xnuhost/drm2kgsl/patches/0001-vbo-headroom-and-chunked-guest-blobs.patch)

**Address space.** Try 1 TiB then 256, 192, 128, 64, 16 and 4 GiB. Accept
a VBO only if another `DRM2KGSL_VBO_HEADROOM_GB` reservation fits beside it
(default 32, zero disables check). Probe with `KGSL_MEMFLAGS_VBO_NO_MAP_ZERO`,
release both, then allocate the VBO. On SM8650, 256 GiB can consume the
entire `0x4000000000..0x8000000000` range, leaving no address for imports.

**Splitting.** Read `size_limit_mb` and `list_limit` from
`/sys/module/udmabuf/parameters`. Default and cap each at 64 MiB and 1,024
adjacent runs. Expect `guest pages in udmabufs of up to 64 MiB and 1024 runs`.
Coalesce adjacent segments in order. Split even within a run to respect size.
18 MiB of scattered 16 KiB pages already needs 1,152 runs. An 80 MiB
single-page list has 20,480 entries and needs 20 chunks.

- One chunk takes one udmabuf and one KGSL object. Park multi-part lists with
  `drm2kgsl_renderer_set_guest_blob_chunks` for `get_blob`. Bind consecutively
  with one `BIND_RANGES`. `GEM_UPLOAD` maps one view, `GEM_SET_IOVA` rebinds
  the whole object. Unbind, free and close per chunk.
- virgl stores the first fd. Rust retains the list by resource id through
  unref. `CTX_ATTACH_RESOURCE` calls `drm2kgsl_renderer_attach_chunks` for
  every additional importing context. Budget one fd per chunk in xnuhost
  plus one per chunk per importing context.
- [YumikoHayamato 51124a6](https://github.com/YumikoHayamato/OneiOS/commit/51124a6)
  handles `page allocation failure: order:5`. Pre-6.10 kernels can require
  contiguous page arrays (8 bytes/page, 128 KiB per 64 MiB). S25 Ultra 6.6
  refused `gpuctl large` despite free RAM. On ENOMEM halve the size limit
  to a 4 MiB minimum, resplit and retain the limit for this process, including
  S24 Ultra 6.1. Look for `the kernel refused a 64 MiB udmabuf` and
  `udmabufs of at most 32 MiB from now on`. Host refusal above 16 MiB split
  72 into 16+16+16+16+8 MiB. EINVAL propagates unchanged.
- [Clysmic590 ac99845f](https://github.com/Clysmic590/OneIOS-s25plus/commit/ac99845f)
  and [11064837](https://github.com/Clysmic590/OneIOS-s25plus/commit/11064837)
  retain `/dev/udmabuf` in `OnceLock<OwnedFd>`, size lists to
  `entries.len().min(max_runs)`, move single fds directly into `resource_dmabuf`
  or `set_guest_blob_chunks`, and require `rsp_size <= SHMEM_BYTES - rsp_at`
  in gpuctl. Host-tested only at the November 29 port.

<a id="22-drm2kgslpatches0002-power-constraint-at-the-start-of-a-burstpatch"></a>
### 2.2 GPU power at the start of a burst

[Patch 0002](../runtime/xnuhost/drm2kgsl/patches/0002-power-constraint-at-the-start-of-a-burst.patch)

The following two rules describe drm2kgsl **before** xnuhost supplies a level,
including standalone gpuctl. For session policy see [deadline and class policy](#deadline-policy).

Upstream constrained compositor queues requesting `DRM2KGSL_SUBMITQUEUE_DEADLINE`
(`0x80000000`) at 60 submissions/s.
At a nonzero `DRM2KGSL_PWR_CONSTRAINT_MIN_RATE`, also constrain the first
`DRM2KGSL_PWR_CONSTRAINT_BURST` submissions (default 2) after ≥100 ms idle.
Only rate history drives the half-rate hysteresis, so bursts cannot keep
45 FPS constrained. `BURST=0` restores rate-only behavior, `MIN_RATE=0`
constrains every eligible submission.

November 11 S24 Ultra sparse updates took 22–31 ms at idle, 8–10 ms with
every submission constrained. A still lock screen redrawing 40–50 FPS then
held peak clocks at 68 °C SoC.

<a id="22a-drm2kgslpatches0005-clock-held-between-framespatch-2026-11-12"></a>
### 2.2a Clock holds between frames

[Patch 0005](../runtime/xnuhost/drm2kgsl/patches/0005-clock-held-between-frames.patch) · 2026-11-12

0005 defaults `MIN_RATE` to zero. A dedicated KGSL context and fd with kernel
timestamps submit four `CP_NOP`s every 40 ms through `DRM2KGSL_PWR_HOLD_MS`
(default 150, zero disables). This renews the constraint before KGSL's ~80 ms
idle timeout, respecting `thermal_pwrlevel`. 0006 allows other clients to
extend within `DRM2KGSL_PWR_FOLLOW_MS` of the render server (1,000, zero disables).

On November 12, swipes at 231 MHz and ~15% busy took 5–18 ms. Sustained
animation had taken ~2 ms. The hold gave 2.9–4.0 ms render-server frames,
but Settings took 25 ms with only three starts/10 s, motivating 0006.
Check `drm2kgsl: clock hold:` or `clock hold: off (reason)`, `gpuclk` and
`clock held +N times, keep-alives +M` (~25/s held). The original host tests
did not drive a deadline queue.

<a id="deadline-policy"></a>
<a id="22b-the-level-by-deadline-and-each-contexts-priority-by-its-owner-fix-gpu-perf-2026-11-15"></a>
### 2.2b Deadline policy and queue priority

[Patch 0008](../runtime/xnuhost/drm2kgsl/patches/0008-deadline-level-and-class-priority.patch) · 2026-11-15

Check [config](../runtime/xnuhost/src/config.rs) and the [actual host row](../runtime/bridges/hw/host_device.rs).
The built-in `gpu-level=deadline` differs from the S24 Ultra profile's
`gpu-level=hold`, `gpu-anim-hold-ms=1200` and `cpu-ui-hold-ms=250`.
Explicit options win. The [policy](../runtime/xnuhost/src/gpu3d_kgsl/policy.rs)
and patches 0008, 0011 and 0015 govern hosted contexts only.

#### Queue ownership and hints

[Staged GPU code](../tools/oneios-tool/crates/oneios-kernel/src/staged/gpu.rs)
calls [oneios_gpu_hint](../kernel/patches/oneios-hosted/gpu/OneiOSAdreno.cpp)
on the submitting thread. `CTX_CREATE.context_init` bits 8–23 carry the first
two bytes. The three `SUBMIT_3D` padding bytes reach `Gpu3d::hint`.

| Byte | Value |
| --- | --- |
| 0 | `0x80` valid, `0x40` DarwinBG, low nibble effective `TASK_POLICY_ROLE`. Older guests send zero. |
| 1 | Thread QoS |
| 2 | Deadline remaining in 250 µs units, 0 absent, 255 ≥63.75 ms |

Weak `oneios_clpc_thread_role(thread_t)` and `oneios_clpc_frame_deadline(thread_t)`
return −1 and 0 until overridden by hosted CLPC thread-group and work-interval
signals (task role and absolute Mach time). Fall back to effective task policy.

1. Classify `xnu:backboardd` as render server. Front list defaults to
   SpringBoard. Background list defaults to photoanalysisd, mediaanalysisd,
   assetsd, searchd, analyticsd and suggestd. `ONEIOS_GPU_FRONT` and
   `ONEIOS_GPU_BACKGROUND` replace these comma-separated lists.
2. Otherwise DarwinBG takes precedence. Foreground, control, graphics server
   and user-init are front. Background, throttle, non-UI and DarwinBG roles
   are background. Remaining maintenance, background and utility QoS are
   background. Re-evaluate each fenced submit.
3. Cache first guest pages (8,192 entries, eight probes), checking resource
   liveness. If the server imports the same first page from another process,
   mark its owner shown and promote background to default permanently for
   that context. Two contexts of the same process do not qualify.

`DRAWCTXT_CREATE` fixes priorities. `gpu-priority=1` normally gives all classes
8 (third ring). `gpu-kgsl-ui-rb=1` gives render/front 4 (second ring), including
confirmed SM-S928 DRM takeover with input. Never use Android's 0–3. Strict
ring priority starved the former background 12. Same-ring contexts take turns.
If a priority is refused retry without it and report once. `gpu-priority=0`
uses guest priorities and disables background minimum requests.

#### Frame budget and clock choice

- Count render-server `GEM_SUBMIT` and non-background submits within 1 s of
  render work. `hold` requests Top on every counted frame. `governor` leaves
  frame choice to KGSL. Deadline mode measures from submit or previous ring
  retirement, whichever is later, to KGSL timestamp retirement. Only renderer
  frames build easy-frame streaks. Heavy client work can block or reverse a drop.
- Use explicit deadline (minimum 1 ms) or guest period (24–240 Hz when
  configured, 8,333 µs at 120 Hz). Fit is 80%. Average render intervals
  from 500 µs to under 100 ms. At >35 ms without a touch or animation hold,
  allow the slower budget capped at the larger of 16,667 µs and guest period.
  Snap back on a fast sample. ≥100 ms starts a cold burst, ≥500 ms resets
  backoff. Shorter inter-swipe pauses retain half the backoff.
- Predict cold cost from idle measurements or Top cost × highest/lowest
  `gpu_available_frequencies` ratio (4× fallback). Remember cold Governor
  misses separately until eight fitting boosted cold renders. Unknown or
  too-slow starts use Mid when suitable, otherwise Top.
- With writable `min_pwrlevel`, Mid targets ~63% (629/1,000 MHz). Touch holds
  it for 500 ms. Two over-fit frames or one hard miss escalate. Top needs
  eight fitting frames before stepping down, Mid initially 16. Learn ratios
  in sixteenths. Bound Mid near 1.6× hardware ratio, at most 3×. After misses,
  decay toward hardware after 32 fast Top frames at four-frame intervals.
- Without Mid, estimate Governor at 2× Top until measured, bounded by hardware.
  Miss backoff can grow to 32 then 64 frames. [#100](https://github.com/akshaynexus/OneiOS/issues/100)
  addressed a 37 ms spike pinning Top. Even after misses, decay `gov_x16`
  toward `DOWN_GUESS_X16` every eight fast frames after 256. Clear stale
  over-fit `gov_us` on descent so Governor can be measured again.
- `gpu-down=bottom` selects the historical two-tier ratio. At 80–1,000 MHz
  (12.5×) only <0.53 ms at Top fit 120 Hz. November 23 logged
  `frames 548, at the top 548`, no up/down, 2.3 ms Top vs 1.8 ms Governor.
  A nonzero `gpu-anim-hold-ms` (0–10,000) holds Top through touch and
  foreground launch gaps.
- Mid and Top can request KGSL L3 level 1 (`KGSL_PROP_L3_PWR_CONSTRAINT`,
  0x22), abandoned on unsupported kernels. Patch 0015 defaults to vCPU
  minima 384/640, replacing 1024. `DRM2KGSL_VCPU_UCLAMP_MIN` and
  `DRM2KGSL_VCPU_UCLAMP_FILE` override. `drm2kgsl_vcpu_uclamp` hands values
  to xnuhost because `crosvm_vcpu*` missed `xnu-cpuN` (`0 of 0 threads`).
  At release target UI, above-UI, realtime, user-initiated or guest-requested
  top work and its vCPU. `uclamp-rule=all` restores the older scope.

**Background minimum.** After 500 ms quiet with no touch hold, eligible
background queues may request `KGSL_CONSTRAINT_PWR_MIN` at next submission.
Change constraints only on transitions. This affects the whole GPU. Suppress
it for pending non-background fences, readers of those surfaces or an oldest
fence ≥50 ms. In deadline mode other work within 200 ms can cancel the
minimum once with Top. Background work never starts or extends the hold.
`gpu-off-level=1` drops active tiers while off. The first wake frame cancels
the minimum. Quiesce on teardown or helper disconnect.

#### Interpret the host log

| Signature | Interpretation |
| --- | --- |
| `gpu: level:`, `drm2kgsl: queue`, `gpu: context` | Check clocks, owner class, reason, role, QoS and priority. Normally two contexts/process plus changes. Repeated recreation suggests repeated Metal device creation. |
| `gpu: 10 s level:` | Frames by tier, transitions, Governor misses, over-budget at any level, GPU and interval times, measured/guessed Governor ratio and suppressed or cancelled minima. |
| `gpu: 10 s fences over 100 ms` | Only slow windows. Per-process count, longest retirement, class and oldest outstanding wait. Metal `WAIT_SLICE` retries every 100 ms. `oneios-gpu-report` counts expired slices, possibly several per fence. |

virgl WARNING facts map to `xnuhost I`. Only `drm_err` maps to `xnuhost E`.
Before November 22 all 28 E lines in one run were ordinary warnings.
On run s9, 43–82 ms frame intervals versus 1.4–5.6 ms GPU time implicated
`CA::OGL::MetalContext::flush` → `dispatch_group_wait` on a default-class
submit thread sharing two saturated E vCPUs. Hosted 0085 permits P cores.
Compare `perf: cpuN:` before blaming KGSL.

#### Widget starvation and model evidence

On [8644ae9](https://github.com/akshaynexus/OneiOS/commit/8644ae9) v0.1.9
(`ram=10G pen=auto`), `WidgetRenderer_Default` context 24, queue 9 logged
priority 12 despite role 1 and QoS 6. The old name list also demoted
`*Widget*`, `*Poster*`, `iconservices*` and `*Thumbnail*`. Its six surfaces
queued behind other work. In 10 s, 84 backboardd fences averaged 6,654 µs
(max 49,783), 85 others averaged 181,112 µs, `fence timeouts +5`, no fault,
reset or crash. Per-cause shares are unknown. White widget snapshots separately
required HEVC for chronod.

Check `the render server reads its surfaces: default now, not background`
or default class, priority 8 for default widgets, other-fence mean <10,000 µs,
`fence timeouts +0` and no widget slow-fence line.

[Original policy tests](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/gpu-host.md#22b-the-level-by-deadline-and-each-contexts-priority-by-its-owner-fix-gpu-perf-2026-11-15)
modeled 10 s, 4× slow clock and 150 ms hold. Values are simulated Top residency.

| Stream (10 s) | hold | deadline | frames over budget, both |
|---|---|---|---|
| still lock screen redrawing, 45 frames/s of 0.4 ms | 100 % | 3.1 % | 0 |
| clock tick, 1 frame/s of 0.3 ms | 15 % | 1.5 % | 0 |
| typing, a key every 150 ms: 3 frames of 1 ms at 120 Hz | 100 % | 1.7 % | 0 |
| scrolling, 120 frames/s of 3 ms | 100 % | 100 % | 0 |
| a light animation, 60 frames/s of 0.8 ms | 100 % | 2.7 % | 0 |

The starvation model used 50 µs ticks, preemptive strict rings, five jobs
per turn within a ring, 80 ms minimum expiry and 4×/2× slowdown at minimum/
Governor. Each second a utility non-UI widget drew six surfaces, then three
server frames 2 ms later. photoanalysisd ran continuous 8 ms jobs.
The third case ended the old minimum with SpringBoard too.

| Case | WidgetRenderer fences: mean / max, #42 → now | over 50 ms | over 100 ms | photoanalysisd max | time at the lowest |
|---|---|---|---|---|---|
| small widgets (1 ms a surface) | 34.6 / 83.5 ms → 8.7 / 19.4 ms | 10 → 0 | 0 → 0 | 51.0 → 32.0 ms | 45.9 % → 44.2 % |
| heavy widgets (5 ms a surface) | 88.1 / 154.2 ms → 19.5 / 38.9 ms | 50 → 0 | 22 → 0 | 105.5 → 32.0 ms | 43.2 % → 42.1 % |
| heavy, SpringBoard draws a frame too | 26.5 / 44.9 ms → 22.2 / 41.9 ms | 0 → 0 | 0 → 0 | 36.1 → 34.0 ms | 41.9 % → 41.8 % |

Historical host checks passed 166 policy, 13 `classes` and 17 `shown_surfaces`
checks, 14,032 xnuhost (03591b6), 37 image, display and arm64 checks.
`three_d` covered hint delivery. Mock memfds covered policy, real udmabuf
in a Mac container covered imports. Local leak checks skipped without it.
The separate `fixgpu` kernel (`xnu.macho` 55ea1a18, KC 49f718cb) paired 2,711
with zero audit failures and 666 good stubs. A 4 GiB historical emulation
boot reached stage 5, both self-tests, launchd +282 s and SpringBoard/backboardd
+364 s, ten minutes without panic. No KGSL coverage. The widget fix changed
no guest code and remained unbooted at that check.

<a id="23-drm2kgslpatches0004-gpu-address-room-by-processpatch"></a>
### 2.3 GPU address space per process

[Patch 0004](../runtime/xnuhost/drm2kgsl/patches/0004-gpu-address-room-by-process.patch)

One xnuhost process means one KGSL page table. Each context needs its own
VBO interval. The November 12 phone logged `contexts +2` each for backboardd,
WidgetRenderer_Default and iconservicesagent. Upstream's 32 equal 6 GiB
slices allowed only 16 such clients. Allocate first fit in 1 GiB units.

| Context | Setting | Default |
| --- | --- | --- |
| Renderer, maps all clients' surfaces | `DRM2KGSL_VA_RENDER_NAMES` (comma-separated), `DRM2KGSL_VA_RENDER_GB` | `xnu:backboardd`, 12 GiB. Idle iPadOS used 1.8 of 2 GB. |
| Other | `DRM2KGSL_VA_CLIENT_GB` | 2 GiB, Turnip's minimum and its entire context budget |

192 GiB fits two renderer contexts plus 84 others (42 clients). Debug logs show
`context xnu:NAME: GPU addresses [base, +N GB); N contexts hold M of 192 GiB`.
On `no room for 2 GiB of GPU addresses ... not made`, `CTX_CREATE` returns
`ERR_OUT_OF_MEMORY`. Context init fails, the plug-in reports no device and
that process uses the CPU. Original drm2kgsl and leak tests passed on host.

<a id="24-drm2kgslpatches0007-import-coherence-read-backpatch-widgets-2026-11-13"></a>
### 2.4 Import coherence and missing widget data

[Patch 0007](../runtime/xnuhost/drm2kgsl/patches/0007-import-coherence-read-back.patch) · 2026-11-13

Guest buffers use `KGSL_MEMFLAGS_IOCOHERENT` unless `DRM2KGSL_NONCOHERENT`
overrides it. iOS 27 omits guest cache maintenance (`kSurfaceFlush` in
`NativeBridgeMetalFrontend.mm`). If `kgsl_memdesc_init` drops the bit, Adreno
can miss CPU writes. A later writeback of CPU zeros can erase GPU output.

`GPUOBJ_INFO` samples the first 256 imports then every 64th. Look for
`guest import: KGSL kept IO coherence: asked flags 0x8c000000, now 0x... (cache mode 3)`
or `DROPPED IO coherence`. Each outcome logs once. The 10 s report includes
the following on first use and when noncoherent counts change.

```text
gpu: KGSL imports N, read back C: IO-coherent K, coherence dropped by KGSL D, not coherent as asked P, not readable U
```

`D > 0` calls for cache maintenance at handoff or correcting import policy.
Early attaches requested flags 0 (`P`). [0012](../runtime/xnuhost/drm2kgsl/patches/0012-kgsl-stability-coherence-and-teardown.patch)
now uses `kgsl_guest_memflags(true, size)` on single and chunked external
guest/display buffers too. The `coherence` host test models kept and dropped
flags and both attaches. The original Linux build lacked udmabuf access.
The Mac container ran it. No device result in that test record.

**Teardown under 0012.** Drop stale pending fds and chunks on replacement,
failed `get_blob` or destruction. Clear cached low-priority queue slots before
draw-context id reuse. Destroy KGSL draw contexts before unbinding the VBO
to drain in-flight work and prevent SMMU faults. A successful child-0 slice
unbind skips redundant object unbinds. Otherwise batch a BO's chunks in one
`BIND_RANGES` and fall back to individual unbinds if allocation fails.

<a id="24a-drm2kgslpatches0009-id-0-is-no-keypatch-2026-11-23"></a>
### 2.4a Reserved resource and context IDs

[Patch 0009](../runtime/xnuhost/drm2kgsl/patches/0009-id-0-is-no-key.patch) · 2026-11-23

On November 23 the wallpaper gallery triggered two `command 10c response 1205`
(blob refused), two `command 102 response 1203` (unref of unknown resource),
then `hash_table.c:311: hash_table_search: Assertion "!key_pointer_is_reserved(ht, key)" failed`.
See the [13:51 and 18:24 records](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/gpu-host.md#L437-L511)
(`2026-11-23/boot-jobs` and `2026-11-23-mac-s1824` under `out/session-logs/`,
both `xnuhost-final.log`).

Mesa reserves NULL. virtio already rejects resource and context 0, and
virgl's `util_hash_table_get` returns a miss. But clearing a refused BO's
address reached `kgsl_ccmd_gem_set_iova` → `kgsl_object_from_res_id` →
`drm_context_get_object_from_res_id(0)`. 0009 rejects zero before searches
for `GEM_SET_IOVA`, upload, submit BOs, attach, export, `get_blob` resources,
blob ids (also >32 bits), submit queues and `SUBMITQUEUE_CLOSE`.
`zero_ids` reproduced the abort and then passed. Expected errors include
`Could not lookup obj: res_id=0 (ignored, not escalated)`, `No obj: res_id=0`,
`unknown submitqueue: 0` and `-EINVAL`.

<a id="24b-drm2kgslpatches0010-object-without-res-idpatch-and-the-guests-blob-sizes-2026-11-23"></a>
### 2.4b Refused blobs and guest entry limits

[Patch 0010](../runtime/xnuhost/drm2kgsl/patches/0010-object-without-res-id.patch) · 2026-11-23

Runtime 0.1.18 with 0009 still aborted at 84283.8 s. Unity2025Poster contexts
83 and 87 had 20 refusals, including 75,022,336 bytes in 18,316 entries.

```text
virtio-gpu: blob 9814 of context 83 refused (1 so far): mem 3 flags 0x9, 83886080 bytes, 20480 entries: size or entry count (at most 16384; guest memory needs entries)
```

- **Limits.** `MaxBlobEntries` in `DroidVMVirtioGpu3D.cpp` uses
  `(1 MiB - 56) / 16 = 65532`, almost 256 MiB in single wired 4 KiB pages
  (`droidvm_virtgpu_contiguous=0`). `MAX_BLOB_ENTRIES` now matches.
  `gpu-blob-entries=16384` restores the old cap. `MAX_BACKING` (2D) and
  `DIRECT_SEGS` stay at 16,384. Larger valid lists take the copy path.
- **Lifetime.** `GEM_NEW` creates the blob-table BO before `CREATE_BLOB`
  assigns a resource id. On refusal `ctx_destroy` → `virgl_context_remove` →
  `kgsl_renderer_destroy` → `drm_context_deinit` → `free_blob` →
  `drm_context_free_object` → `drm_context_remove_object` searched for 0.
  0010 skips that removal in `drm_context.c`. Resource 0 returns NULL and
  is never available. Blob 0 or >32 bits returns NULL. Cleanup frees the BO.
  Only the VBO remains in the test.

The first 32 refusals, then one per 1,024, identify unsupported memory,
zero size, invalid entry count, truncated list, unaligned/empty 4 KiB runs,
`entry I at A, L bytes, is not guest RAM` or insufficient coverage.
Check `gpu: 10 s: host blobs N (M MiB), made +A unref'd +B, refused 0`
(cumulative refusals), no assertion and no `10c response 1205` for 80 MiB.
`102 response 1203` still means an unref of an unknown id.

Host regressions cover refusal, unref, address clear, submit, destruction
and concurrent/new contexts (`refused_blob_then_context_end`), 20,480,
18,316 and 65,532 accepted vs 65,533 refused (`blob_entries_of_the_guest_driver`)
and invalid RAM plus 20 × 1,024 pages (`three_d`, `udmabufs_here`).
The original record lacks a post-fix phone boot. Keep individual diffs against
the pinned source. `build.rs` stops on drift with `patch -F0`.

#### Queue ordering and retirement

With 3D, a worker serves control queue 0 outside the vCPU trap. A successful
`FLAG_FENCE | FLAG_RING_IDX` command writes its reply immediately but holds its
chain until that timeline retires. The device ring returns immediately.
Context destruction returns held commands. Reset destroys contexts and blobs
on the worker and discards old-generation chains.

- **Fast lane.** Serve `CTX_CREATE`, `xnu:backboardd` and contextless
  commands (flush and 2D). Other contexts run FIFO on the slow worker.
  `fast_waiting` prevents the slow worker repeatedly winning the core mutex.
  An independent frame waits behind at most one in-progress blob (1–30 ms
  each, 64–102 per 10 s opening Settings). KGSL can preflight
  `HOST3D_GUEST` and prepare udmabufs before acquiring the core.
- **Dependencies.** If attach or unref needs a missing resource, yield and
  retry after its creation or the prior FIFO cutoff. Only the queue worker
  enqueues, so read the cutoff under lock only on a miss
  ([YMGPwcca 8be9ec18](https://github.com/YMGPwcca/OneiOS/commit/8be9ec18)).
  Wake the slow worker for work or its turn, the fast worker for that specific
  dependency, both on shutdown ([iDroid #110](https://github.com/tiann/iDroid/pull/110)).
  Retirement order stays unchanged.
- **Evidence.** In `three_d` the third chain (descriptor 2) can finish before
  or after the first slow blob but must beat the second. Eight loaded-host
  runs passed. The older assertion failed 2/3 by disallowing the first
  in-progress blob. The test cannot force mutex unfairness.

#### Display and frame attribution

[The guest framebuffer](../kernel/patches/oneios-hosted/display/README.md)
uses a 2D resource without a renderer. With 3D, `SET_SCANOUT_BLOB` selects
the surface. `RESOURCE_FLUSH` hands segments to the [direct helper](../runtime/display/README.md)
for one copy into the layer, or xnuhost copies into the memfd or DRM buffer.
See [damage and release fences](idroid-frame-handoff.md). Synchronous copies
block subsequent fast-lane work.

A standalone M4 comparison for 1440×3120 (~1,100 segments of 16 KiB)
fell from 4.2–10.6 to 2.0–3.3 ms by walking segments once instead of searching
anew per row. Matching BGRA/BGRX → BGRX and half-float layouts skip conversion
and split-pixel carry (8be9ec18). Full-width `x == 0`, equal-stride copies
span rows per segment except final padding
([Clysmic590 e5b1ccdc](https://github.com/Clysmic590/OneIOS-s25plus/commit/e5b1ccdc),
`full_width_contiguous_rows_into`). [YMGPwcca 45e51953](https://github.com/YMGPwcca/OneiOS/commit/45e51953)
reuses monotonic timestamps (`flush_note_reuses_timestamps_and_logs_display_damage`).
These comparisons and checks were host-only.

```text
display: 10 s: flushes N, copy mean X us max Y us (Z MiB)
display-damage: mono_ms=M window_ms=W blob_full=F blob_partial=P blob_invalid_or_empty=I
gpu: 10 s host: backboardd fences N, submit->retired mean X us max Y us; submit calls mean X us max Y us; other fences N, mean X us; blobs made N, mean X us max Y us (udmabufs X us of it); clock held +N times, keep-alives +M
```

On November 12 `oneios-display-report` `done=` took 128–211 ms from validation
to transfer, including GPU, flush and queue waits. Blob creation took 0.8 ms
each, up to 45 ms in bursts. `blobs made` includes udmabuf, import and bind
per Turnip BO (one icon client held 1,335 below 1 MiB). `submit calls` isolates
drm2kgsl submit. `submit->retired` includes GPU work and KGSL wake. Guest
submission-to-fence (9–11 ms at 7% KGSL busy) adds virtio and guest wake.

#### Renderer selection and descriptors

Check the [device profile](gpu-paths.md) and explicit `gpu=` or `--gpu`
override. `auto` tries the appropriate 3D path and logs `gpu: 2D only: ...`
on fallback. `3d` requires a renderer. `2d` skips 3D. KGSL normally requires
`/dev/kgsl-3d0`, `/dev/udmabuf` and `/dev/dma_heap/system` plus VBO support.
For older devices see section 2.4e. Renderer variables include
`DRM2KGSL_PRIORITIES` and `CROSVM_DRM2KGSL_DIAG=1`.

Each Metal client adds KGSL and heap fds to chunk descriptors. To avoid
crosvm's GFXBench exhaustion, raise soft `RLIMIT_NOFILE` to hard at startup
(`gpu: open files: soft limit N -> M`). Fence threads run at ordinary priority.
SIGKILL drops the process's contexts, VBO and dma-bufs.

<a id="24c-drm2kgslpatches0013-sync-file-fences-without-the-export-tablepatch-2026-11-29"></a>
### 2.4c Sync-file retirement without a global export table

[Patch 0013](../runtime/xnuhost/drm2kgsl/patches/0013-sync-file-fences-without-the-export-table.patch) · 2026-11-29

[Clysmic590's S25+](https://github.com/Clysmic590/OneIOS-s25plus/commit/b3468b72)
(SM8750, 0.1.31) and [0.1.36](https://github.com/Clysmic590/OneIOS-s25plus/commit/a7ce15d9)
supplied `disable-fence-export.patch`. Only `TIMESTAMP_EVENT(FENCE)`
(`NCTX_NO_WAITTS=1`) used the export table. 0007 defaults to
`WAITTIMESTAMP_CTXTID` on A750 and A830 after an A830 userspace fault.

`virgl_fence_set_fd: failed err=-16` meant distinct contexts reused one
guest id. The unused table also polled up to 64 sync files (~70 µs/syscall)
and duplicated an fd per fence. 0013 drops registration, `virgl_fence.c` and
the [former table init](s25.md). Per-timeline `fence_retire` remains.
`drm_fence_create` takes `FD_CLOEXEC` descriptors directly. Otherwise it
duplicates with close-on-exec and closes the original.

`sys::tests::fence_timelines` (`glue/oneios_fence_check.c`) checked independent
signals for equal ids and both fd paths. All 22 renderer scenarios including
`a830` passed then. No SM8750 sync-file boot verifying absence of that error
was recorded with the port.

<a id="24d-drm2kgslpatches0014-release-vcpu-boost-when-idlepatch--fence_retired-step-down-2026-11-29"></a>
### 2.4d Release the vCPU boost on idle

[Patch 0014](../runtime/xnuhost/drm2kgsl/patches/0014-release-vcpu-boost-when-idle.patch) · 2026-11-29

A final frame could leave the 150 ms `PWR_MAX` renewal active and historical
`GPU_VCPU_BOOST=1024` pinned until the next submit. In `fence_retired`,
`frame_done` now feeds `take_step_down_action`. Apply the level outside `ST`
so a Top → Governor transition reaches drm2kgsl immediately.

0014 sets `g_vcpu_idle` (lock `g_hold.lock` before `g_vcpu_lock`) and releases
uclamp on level 0 or hold-thread expiry even with keepalive disabled or
`DRM2KGSL_PWR_HOLD_MS=0`. `oneios_hold_extend` resumes it on a new burst.
0015 supplies today's tiers. `take_step_down_consumes_top_to_governor_transition`
and `idle_releases_vcpu_boost` passed with all 25 host scenarios at the time.
No corresponding phone result was recorded.

<a id="24e-linux-414419-kgsl-svm-fallback-renderer-2026-11-30"></a>
### 2.4e KGSL SVM fallback on Linux 4.14 and 4.19

[`kgsl_open`](../runtime/xnuhost/src/gpu3d.rs) returns immediately on drm2kgsl
success (normal S24/S25/S26 Ultra path). On failure or missing build support,
it tries [Rust SVM](../runtime/xnuhost/src/gpu3d_kgsl_svm.rs) only if
`/dev/kgsl-3d0` exists. Older Treble kernels can lack udmabuf, system heap
and `KGSL_MEMFLAGS_VBO`. Look for `gpu: drm2kgsl unavailable (…); using KGSL SVM (USE_CPU_MAP) 3D renderer`
or both errors separated by `; kgsl-svm fallback:`.

Each BO gets `IOCTL_KGSL_GPUMEM_ALLOC_ID(KGSL_MEMFLAGS_USE_CPU_MAP)` and a
fixed `mmap` at the guest-selected address (`gpuaddr == cpuaddr`). Synchronize
guest RAM around submission and retire virtio fences via KGSL draw-context
timestamps. [gpuctl](gpu-kernel.md#4-gpuctl-the-check-on-the-phone) accepts a raw
`USE_CPU_MAP` + `CP_MEM_WRITE` pass in `routes`. `probe`, `submit` and `large`
use the same opener. `large` fits 96 MiB and 1,100 pages at +16/+128 MiB
on 256 MiB slices, +256/+512 MiB for ≥1 GiB VBO slices.

#### Address and memory safeguards

- **Reuse.** If a new BO takes an active address, flush the context, write
  back and unmap the old BO. `va-reuse N: context C: res R unmapped` records
  this. `va-diag` names holders on the first 100 failures. On `EEXIST` or
  `ENOMEM` from `kgsl_iommu_set_svm_region` ([Fold5 SM8550 #389](https://github.com/akshaynexus/OneiOS/issues/389)),
  retry after flushing that context, then all contexts, then after 1, 2, 4
  and 8 ms. From the second retry look for `mapped after T more tries (E)`.
  Other errors propagate immediately.
- **Headroom.** These buffers consume host RAM alongside locked guest RAM.
  Check `MemAvailable` at allocation, refreshing after 32 MiB or 1 s. Refuse
  with `ENOMEM` below a projected 128 MiB free. See [Treble memory limits](treble.md)
  for `ram-gpu-reserve` and OOM policy.
- **Unbacked range.** After `GEM_NEW` the guest can reference an address
  even if `create_blob` or `GEM_SET_IOVA` failed or it lies outside the slice.
  Track it in `Context::unbacked`. Reject `GEM_SUBMIT` before KGSL, increment
  the async error and `MSM_PARAM_FAULTS`, report device loss and retire the
  fence immediately. Clear on `GEM_SET_IOVA 0`, detach, unref or remapping.
- **Unproven retirement.** [`wait_retired`](../runtime/xnuhost/src/gpu3d_kgsl_svm/fences.rs)
  retries `ETIMEDOUT` up to 12 attempts of 5 s. On exhaustion or other
  errors such as `EDEADLK`, skip download and quarantine the submit's buffers
  and context's retired mappings for the session. This includes parked work
  flushed on `ctx_destroy`, `SUBMITQUEUE_CLOSE` or VA reuse.

```text
gpu: kgsl-svm: context N (name): blob R at 0x.. + K KiB has no GPU memory (E); its submits are refused until the guest drops it
gpu: kgsl-svm: context N (name): submit K refused: ...
gpu: kgsl-svm: host MemAvailable X MiB: a K KiB GPU buffer refused ...
gpu: kgsl-svm: context N: timestamp T of draw context D not retired ...; B buffers (M MiB) stay mapped
kgsl M MiB held; unbacked BOs U, submits refused R, not retired W (Q MiB kept mapped), buffers refused for host memory F
```

Submit refusals log first and every 100th. Check the last line in the
10 s report. A low-memory refusal should spare the host a reset.

#### Guest-page ownership and synchronization

Darwin Turnip lists only IB1 BOs in `GEM_SUBMIT`. The renderer must also scan
unlisted mappable/shared BOs. Four workers handle synchronization. `sync-diag`
reports lock wait, busy and CPU time. `scan-diag` breaks down work by context.

1. `BoLife` holds an `RwLock<bool>` read guard through each write-back.
   Unref, detach, a moved/dropped mapping or context destruction takes the
   write lock before acknowledging release. Skip ended BOs even if a submit
   captured their old page lists. Check `write-backs skipped for dropped BOs N (K KiB)`.
2. Keep one 64-bit `page_hash` per whole 4 KiB page (zero means unknown).
   Upload compares guest RAM with the saved fingerprint. Download compares
   SVM with it, preserving concurrent CPU changes on pages the GPU left
   unchanged. Unknown pages after mapping or `GEM_UPLOAD` and partial pages
   can require byte comparisons. Whole-page copies can hash in one pass.
3. Check `scan X KiB (unchanged Y KiB)`. The scan remains necessary without
   guest dirty information. The earlier lost-update bug could explain some
   Metal artifacts. That attribution remains unconfirmed.

#### Fault containment

`kgsl-svm-faults` reads this process's `/dev/kmsg` records. By default, refuse
subsequent submits for contexts in flight and the faulting slice's owner.
Pending fences retire. Only chip `0x43050a00` (Adreno 740, [#195](https://github.com/akshaynexus/OneiOS/pull/195))
logs `contexts kept alive` and continues submissions. Its guard ceiling is
`0x80_0000_0000` (512 GiB, exclusive). Other chips stop at the exclusive
SVM limit. Both enforce the same lower bound and overlap checks.

Reserve zero-filled guards for `KNOWN_FAULT_VAS`. Yield to BOs
(`guard [..] given to a BO at 0x..`) and restore uncovered addresses before
`GPU_COMMAND` (`mapped again for 0x..`). For new faults the watcher tries
1 MiB, 64 KiB or one page in free space, up to 16 guards.

```text
gpu: kgsl-svm: guards at GPU addresses read with no BO there: [0x715000000, +1024 KiB), [0x77a500000, +1024 KiB)
```

#### Device evidence and limits

[Mi A3 records, December 1](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/gpu-host.md#L677-L817) cover `laurel_sprout`, SM6125
Adreno 610v1, Linux 4.14.357, standalone Treble slot `_b` without LineageOS,
iOS 27.2.1 `24B156`. **The fault source remains open.** Host tests of later
safeguards do not establish recovery on this phone.

- **Initial boot.** The log showed
  `gpu: kgsl-svm on /dev/kgsl-3d0: chip 0x6010000 (gpu id 610), SVM 0x700000000 + 4.00 GiB (16 x 256 MiB slices)`,
  `droidvm-gpu: Metal accelerator stage 5 status 0` and `drawn 1`.
  `backboardd[65]` (82+9 MiB) and `cameracaptured[63]` (53+4 MiB) loaded
  NativeAdrenoMetal and `libvulkan_freedreno.dylib` via AGXDeviceUserClient,
  zero refusals or fence timeouts.
- **Translation faults.** `GPU PAGE FAULT: addr = 71505A900 ... (read translation fault) FAULTING BLOCK: UCHE: SP`
  in backboardd slice 1 (~28 MiB past the 5 MiB BO
  `[0x712EE3000,0x7133E3000)`). 15 ms later `0x77A5A6000` in empty slice 7,
  nothing mapped from `0x741C26000`. `sys.boot.reason=reboot,tz-xpu-uio`
  followed 12 s later.
- **Pressure.** `kernel_panic,oom` at 243 s (shmem 3.98 GB, page tables
  359 MB, all processes `oom_score_adj -1000`). Another boot reached
  `MemAvailable 182 MiB` with KGSL `page_alloc` 426 MB by 216 s.
- **Stale write-back.** `mia3fix-boot3`, xnuhost `48ff85a4`, four minutes
  past lock. `made +67 unref'd +47`, `download 55533 KiB`, then
  `far 0xff000008`, `x0 0xf000000ff000000`, `x8 0xff000000ff000000`.
  After 4 ms `Invalid ticket lock 0x2236d8f850 <0xff000000 0xff000000 0xff000000 0xff000000>`
  showed opaque-black ARGB in freed guest pages. Check for skipped writes
  as Home releases BOs and no such panic.
- **Recurrence.** Five UCHE/SP reads at the same addresses over 673.39–682 s
  with only slices 0–4 live, all safety counters zero and no SVM errors.
  The reset followed ~400 s later in another session without a kernel warning.
  `ramoops-r4` at 234 s had one `0x77A5A6000` fault (nearest mapping
  `[0x744CE6000,0x744CE8000)`) and reset 46 s later. Reproducible Turnip
  allocation may explain address stability. Shader/descriptor reads, use of
  returned zeros and a possible crash-dumper interaction remain unexplained.
  Observed `ft_pagefault_policy=0x0`, `ft_policy=0xC2`,
  `snapshot/snapshot_crashdumper=1`. Keep these unchanged. Look for Home
  without `GPU PAGE FAULT` or `tz-xpu-uio`.

**Galaxy S23.** On SM-S911B, `24B156` with PR #195 runtime and v0.1.71
kernel/Metal reached UI briefly after faults without cutoff, GPU reset or
backboardd respring. Screen cycling, slice exhaustion and longer runs remain
untested. On SM-S911U1 `24B156`, `va-reuse` fired twice in ~380 s with no
`has no GPU memory` or backboardd exit. No ≥15 min result.

[Simulated KGSL tests](../runtime/xnuhost/src/gpu3d_kgsl_svm.rs) cover
unbacked BOs, failed IOVA, retries, reuse, unretired quarantine, mid-submit
unref, lock exclusion, fingerprints, unchanged/CPU-written pages, chip
policy, both exclusive limits and yielding/restoring guards.
[Fence tests](../runtime/xnuhost/src/gpu3d_kgsl_svm/fences.rs) cover wait
retries and `on_done(false)`. [Original test names and results](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/gpu-host.md#L698-L826).
