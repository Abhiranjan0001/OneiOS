# Reims overlays for Android

[iDroid #4631](https://github.com/tiann/iDroid/pull/4631) pins
[Reims 3b899cbd](https://github.com/steelbrain/reims-vgpu/commit/3b899cbdf39314775630789ea9969b660c89e82a).
The [builder](../../../../tools/oneios-tool/crates/oneios-tool/src/build_ikernel_gpu.rs)
enables Android at Linux configuration sites, then applies 55 [manifest entries](https://github.com/tiann/iDroid/blob/1a7bdada05131e92e64c99215f5cbeb6381c6528/gpu/patches/reims-vgpu/series),
the numbered runtime patches here and three [userland patches](../../../../userland/metal/ikernel-patches/reims-vgpu).
Keep numbering gaps and one commit per patch. See the [December 26 replay](../../../../docs/port-handoff/gpu-patches.md).

Build matching components with `oneios-tool build ikernel gpuhost gpu --gpu-parts sources,lib`.
For automatic profiles [0029](0029-android-require-hardware-metal.patch) filters Vulkan
devices under `ONEIOS_REQUIRE_METAL=1` and confirms creation through
`rvg_android_hardware_gpu_opened`. Existing capability and queue gates still apply.
See the [startup handshake](../../PROTOCOL.md#automatic-profile-startup).

## Runtime behavior

| Patches | Contract |
| --- | --- |
| [0002](0002-ios-withhold-xr10-from-render-server.patch) | Withhold `supportsExtendedXR10Formats` only from backboardd to avoid Turnip two-plane XR10 blends. Weather, posters and other apps retain supported formats. Host-tested only. |
| 0003, 0013 | Use KMS refresh and scope the [transfer tag](../../../../docs/hdr.md) to the actual draw. |
| 0006, 0007, [0024](0024-apply-queue-policy-after-decoder-hints.patch) | Keep guest queue counts and extra command-buffer slots across priorities. After upstream initialization set `rgfx-*` names and CFS priorities for Android control, queue and lane workers so the scheduler distinguishes compositor and compiler. Tagged lanes override decoder hints even on restart. Untagged lanes keep them. |
| 0016–0019, 0021 | Retain Turnip heap reclaim and speculative compile limits alongside upstream memory limits and wake scheduling. |
| [0025](0025-android-turn-the-direct-window.patch) | `rvg_android_set_panel_turn` before device creation swaps window and guest dimensions for 90° or 270° clockwise. Turn texture coordinates in the existing full-viewport pass. No extra copy, pass or CPU work. |
| 0027, 0028 | Check swapchain format suffix, host fallback copy and both blit directions. Isolated Radeon Vulkan tests passed. No boot. |

[0022](0022-ios-preflight-private-xr-srgb-textures.patch) preflights private,
device-placed BGR10_XR_sRGB scratch images before object allocation. For cached
IOSurface storage images, require refusal of both backing and alternate buffer
view before returning nil. The device serializer caches explicit creation refusals
by descriptor. Revisit if dedicated images and heaps stop sharing the conversion gate.

[0023](0023-ios-decode-xr-capture.patch) handles refused single-plane `w30r`
wallpaper captures in SpringBoard. A GPU compute pass uses Metal2Vulkan's
signed sRGB lookup on packed XR codes from the shared surface, producing
private half-float before filtering. The consumer orders it after earlier waits
and writers. Pipeline failure preserves the refusal.

Userland 0003 gates [submission-time presents](https://github.com/tiann/iDroid/pull/3422)
on `IKERNEL_QUEUE_DISPLAY=1`. Since December 19 xnuhost sets this by default
across phones. Explicit environment settings win. `ikernel-features=-queued-present`
disables the default. The Rust host sends `RgfxPresentSurfaceWait` even though
the patch comment calls it unused. Upstream replaces local queuing behind accepted writers.

[0034](0034-android-selective-pipeline-warmup.patch) and 0035 bound journal
recording and validate dependencies during one deadline-limited `hot.list`
replay per request. Use the shared idle condition and library marker sequence.
Count skips and deferrals separately from finished creates. Keyed first-use
waits are optional. See [pipeline warmup](../../../../docs/booter.md#opt-in-ikernel-pipeline-warmup).

### Experimental wallpaper poster admission (Android iKernel)

[0037](0037-android-opt-in-poster-admission.patch) is **off everywhere by default**.
For an authorized S26 Ultra comparison, `REIMS_VGPU_POSTER_PACING=1` in the
supervisor environment enables it. Unset and restart to revert. No image or cache
change. `experimental poster admission enabled` logs once per device regardless
of guest use.

Only tagged poster lanes space command-buffer starts. First job runs immediately,
then at least 33 ms apart, or 100 ms within 250 ms of a tagged compositor start.
This measures compositor work independently of gestures. Workers release the
FIFO lock while waiting and recheck before dequeue. Closing, reset and settle
drain without new waits. An existing wait lasts at most one interval. The service
thread and no-worker fallback never wait. Part budgets and priorities remain.

Wallpaper can look less fluid and a dependent compositor can still stall.
Match runtime, wallpaper, starting temperature and marked gesture. Compare
foreground deadlines and visible motion separately with pacing off/on and
a static control. Verify normal return. Admission counts cannot establish FPS.

### Select changed GPU writeback bytes eight at a time

[Patch 0041](0041-select-changed-bytes-in-one-word.patch): Reims compares eight
bytes together when reconciling copied buffers and writes only the changed bytes
the other side has left untouched.

### Distribute large GPU writebacks across disjoint Android memory ranges

[Patch 0042](0042-join-large-writebacks-on-disjoint-page-ranges.patch): for
contiguous file mappings Android merges runs of at least 256 KiB on the completion
thread and up to three helpers. All ranges finish before the baseline lock is
released. Potentially aliased mappings stay ordered.

### Merge only writable buffer slots on Metal compute dispatch

[Patch 0043](0043-merge-only-writable-compute-slots.patch): compute dispatches use
the shader's writable slots to limit writeback within a shared allocation. Unbound
writes still cover every slot. A host regression with a 4 KiB output reduced
completion comparisons from 270,336 bytes to 4,096 bytes.

### Android memory pressure

[0038](0038-android-reclaim-idle-memory-and-jemalloc.patch) exports the optional
`uint32_t rvg_android_reclaim_unused(void)` from the Android arm64 and x86-64
library. Call it from the GPU host's pressure worker. The return value has two
independent bits.

| Bit | Set when |
| --- | --- |
| 0 (1) | The existing device accepted a new [Metal2Vulkan idle pass](../metal2vulkan/README.md#idle-memory-under-host-pressure). The pass runs asynchronously. |
| 1 (2) | The library's own prefixed jemalloc returned success for `arena.4096.purge` (all arenas). |

The call skips missing, busy or closing devices and leaves pending passes alone.
It drops the device and pool locks before purging jemalloc, even when no pass was
queued. The allocator call can take time. Neither bit measures bytes freed. The
host still purges bionic separately. This cannot enlarge the guest's shared region
or release live allocations.

Rebuild with `oneios-tool build ikernel gpuhost gpu --gpu-parts sources,lib`. In
the prepared Reims tree on Linux x86-64, run
`RVG_COMMITTED_METALLIBS=1 cargo test --locked --lib --no-default-features -p reims-vgpu-c -p reims-vgpu-vulkan pressure_ -- --test-threads=1`
to check the no-device purge and the unopened and busy device paths. An isolated
lavapipe test returned 2 before opening the device, 3 with it open and 2 after
release. The Android arm64 debug library linked with the export and a local
`_rjem_mallctl`. A later SM-S928B boot logged idle trim requests and purges of
both allocators under load.

### Sparse region for single-display iKernel

[0039](0039-android-opt-in-to-a-wide-shared-region.patch) gives the Android GPU
host a 2 GiB shared address range for an arm64 guest with one display when
`ONEIOS_GPU_WIDE_REGION=1` at device creation. Every other value, including unset,
and every other layout uses 1 GiB. Restart with `ONEIOS_GPU_WIDE_REGION=0` to
revert. Check `gpu-host: wire 3, region 2048 MiB` or `region 1024 MiB`.

The extra space lets a contiguous grant cross 1 GiB. Only devices with an actual
BAR 5 classify its range as secondary scanout memory. The memfd stays sparse until
pages are touched or pinned. Live allocations can still exhaust RAM or fragment
the region. Surface RAM, Metal capabilities, the working set and buffer size
limits are unchanged.

Rebuild with `oneios-tool build ikernel gpu --gpu-parts sources,lib`. In the
prepared Reims tree run
`RVG_COMMITTED_METALLIBS=1 cargo test --locked --lib --no-default-features -p reims-vgpu -- wide_region a_buffer_s_bytes_are_named --test-threads=1`.
The fake device grants 573,734,912 bytes across the old boundary and imports a
16 KiB buffer above it. This verifies the host layout. Only a phone run can show
whether Geekbench completes the affected workloads on the driver.

### 0040 keeps the original region cache budget

The guest retains dedicated Shared and Managed slabs up to one sixteenth of the
source capacity. A larger sparse window adds no RAM, so this calculation uses the
original 1 GiB region less the same reserved prefix. Smaller regions and other
slab sources keep their limits. Live allocations can still span the wider window.
Rebuild the guest with `oneios-tool build ikernel gpu --gpu-parts bundle`.

## Superseded patches and replay evidence

| Local change | Replacement at the indicated migration |
| --- | --- |
| [0008](https://github.com/akshaynexus/OneiOS/commit/94dbe309) | Entry 20 tracks runs of copied sync chunks and preserves pending Managed range indices across refused commits. |
| [0009](https://github.com/akshaynexus/OneiOS/commit/28466cb0) | Entry 21 delivers IOSurface shared events on the registered queue and includes listener tests. |
| [0010](https://github.com/akshaynexus/OneiOS/commit/217a6cfc) | Reims samples Main10 within recorded bounds. Local checks require two planes for 505 and exercise full-range BT.709 and malformed inputs. |
| [0020](https://github.com/akshaynexus/OneiOS/commit/e3f99e25) | Upstream 64-bit pool, fault and atomic test allocation ids, surface constructor and staging counters. |
| 0026 | December 21 entry 56 and Metal entry 90 (formerly 0032) supply [XR10 alpha](https://github.com/tiann/iDroid/pull/4099). |

At ab9709aa, 19 new entries required rebasing 0013, 0016 and 0018 plus one
0017 import. Manifest tree `360128a9dc36742aa85f364e3ad8c3daf0426d2a`,
78-patch tree `da97ad8c9d8fab8f788aee65d82845512cf8026b`. At 225b97ce
eight more entries applied unchanged, 87 patches → `9682cce0678d011060a02c8fac348ed2b3dd61dc`.
These are source checks. See [phone evidence](../../../../docs/gpu-measurements.md).
