# Hosted GPU tests and guest kernel

[Graphics and display](gpu.md) · [Hosted renderer](gpu-host.md) · [Metal builds](gpu-metal.md) · [Xclipse](a56-gpu.md)

Use this guide for hosted XNU. A transport pass establishes neither hardware
execution nor a working guest Metal device. Check [device coverage](../README.md#devices)
separately from [original gaps](#6-original-bring-up-gaps).

<a id="3-tests-on-the-pc"></a>
## 3. Host tests for renderer and transport

From the repository root, `cargo test --manifest-path runtime/Cargo.toml -p xnuhost -p drm2kgsl-sys`
runs the renderer and transport suites. The [host checks](../runtime/host-tests.sh)
also cover them. Inspect skips. Missing `external/virglrenderer` means
`skipped (no drm2kgsl in this build)`. Without `/dev/udmabuf` the real
memory tests skip, but policy tests can run. No guest boot is needed.

- [virtio-gpu](../runtime/xnuhost/src/virtio_gpu/tests.rs) `three_d` records
  capsets, contexts, all three blob kinds and invalid segments, `MAP_BLOB`
  pool offsets, exact `SUBMIT_3D` bytes, held chains, ordered per-ring
  retirement, destruction, scanout, reset and lanes alongside `two_d`.
  Each of 4,000 randomized requests including unknown commands gets one
  reply or error (`XNUHOST_TEST_SEED=N`). `blob_entries_of_the_guest_driver`
  accepts 20,480, 18,316 and 65,532 entries, rejects 65,533.
- [udmabuf](../runtime/xnuhost/src/gpu3d.rs) checks three sealed memfd
  segments in order, write-through and unsealed refusal. At eight pages
  and three runs, 20 contiguous pages split 8+8+4, seven scattered pages
  3+3+1. Tests include joined segments, exact fit and one-page overflow.
  At phone limits, 72 MiB splits 64+8, 1,100 runs 1,024+76, 20,480 runs
  20×1,024. The PC's 2,147,483,647 MiB limit did not exercise kernel
  refusal at 65 MiB. A stand-in checks [ENOMEM resizing](gpu-host.md).
- [Renderer scenarios](../runtime/xnuhost/src/gpu3d_kgsl/tests.rs) run
  isolated children with real udmabufs and [mock KGSL](../runtime/xnuhost/src/gpu3d_kgsl/tests/kgsl.rs)
  via `glue/oneios_sys.c`. `layout_matches_msm_kgsl_h` checks ABI sizes and
  offsets through `oneios_kgsl_layout.c`. [Policy tests](../runtime/xnuhost/src/gpu3d_kgsl/policy/tests.rs)
  include `the_renderers_header_agrees` for both C functions.
  [Loader tests](../runtime/loader/tests/loader.rs) check `drm-host-pool`.

| Renderer case | Expected behavior |
| --- | --- |
| `whole_range`, `with_room` | 256 GiB VBO leaves no import address. 192 GiB permits a 16 KiB import, 72 MiB and 1,100-page two-chunk binds at correct offsets in one call. Clamp to BO size, reject insufficient coverage without leaks. Reimport both chunks at the second context's `GEM_SET_IOVA`. Only VBO survives teardown. |
| `a830` | Base S25 simulation `0x44050000`, id 6850, 12 MiB GMEM, 192 GiB VA. Choose 128 GiB. Use `WAITTIMESTAMP_CTXTID`, or `TIMESTAMP_EVENT(FENCE)` with `NCTX_NO_WAITTS`. |
| `coherence`, `classes`, `shown_surfaces` | Check import flags, priority and promotion when the render server reads a shared surface. |
| `zero_ids`, `refused_blob_then_context_end` | Reject reserved resource, context, blob and queue ids. Preserve later buffers, submits and context recreation after refusal. |

`leaks` uses 30 cycles by default (`CYCLES=N`) and a second round to compare
heap growth (+128 bytes on November 23). Require fd and live KGSL counts
to recover after upload, import, IOVA change, detach, unref, display sharing,
destruction with attachments, failed `get_blob` and reset. It exercises
72 MiB, 16 KiB and 1,100-page blobs. [0003](../runtime/xnuhost/drm2kgsl/patches/0003-free-objects-of-a-failed-get-blob.patch)
fixed lost objects after out-of-range `GEM_NEW` or size mismatch (+2 fds
and 2 objects chunked, +1 each single) and a parked dma-buf left at exit.

[Original C results](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/gpu-kernel.md#L11-L73) include 144 ASan/UBSan seeds, 36 memory
and 956 leak checks with LeakSanitizer. The November 23
[Rust port c61e7a5](https://github.com/akshaynexus/OneiOS/commit/c61e7a5)
passed 34 tests with and without drm2kgsl. Historical arm64 emulation
covered 2D only. Real KGSL, fence execution and Metal require device evidence.

<a id="4-gpuctl-the-check-on-the-phone"></a>
## 4. Interpret `gpuctl` device checks

For an authorized driver fix check with One UI running and a matching
installed runtime, the app's **Hardware checks → GPU** runs
[`gpuctl`](../runtime/xnuhost/tools/gpuctl.rs) without arguments.
`oneios-tool build runtime STAGE` produces static `STAGE/bin/gpuctl`.
Each run releases its objects and memory at process exit. For saved output
use `oneios-tool checks classify gpu --exit N` with stdin.

**Galaxy A55 safety.** Keep `ram-heap=1`. The full check selects heap
buffers for this profile. Explicit `amdgpu` requires `--heap` on the A55.
A [udmabuf import can panic sgpu](a55.md#why-the-a55-uses-heap-buffers).

```text
gpuctl [nodes|routes|probe|submit|large] [-v]
gpuctl amdgpu [NODE] [--heap] [-v]
gpuctl addon FILE [BUILD]
```

Without `/dev/kgsl-3d0` a whole run tries the [AMDGPU self-test](a56-gpu.md)
using the host row's RAM route or reports unavailable 3D. With no known
row, the full check prefers `/dev/dma_heap/system` when available.
Explicit `amdgpu` defaults to a sealed memfd udmabuf. `--heap` selects
`/dev/dma_heap/system`.
`addon` reads the file alone and checks for Radeon Metal and optionally
its build. On KGSL a whole run covers these stages.

1. `nodes` opens KGSL, udmabuf and system heap and prints both kernel
   limits and xnuhost's split limits.
2. `routes` tests raw ioctls in child processes before renderer threads
   start. Each 1 MiB route reports `PASS` or `FAIL <step>: <error> (<errno>)`
   for import/allocation, bind to a 4 GiB VBO and CPU map/write/read.
   Compare udmabuf, system and `qcom,system` heaps and `GPUOBJ_ALLOC`.
   Check a 64 KiB udmabuf beside each descending VBO size until one fits.
3. `probe` opens the renderer and prints the guest capset. Expect A750
   `0x43051400`, `GPU addresses 0x4000000000 + 192 GiB` on SM-S928B.
4. `submit` creates a context, response buffer and queue, verifies
   `GET_PARAM`, binds 16 KiB, runs 32 `CP_NOP`s and waits for a fence
   without a new GPU fault.
5. `large` pins ~100 MiB. At normal limits, run commands in the first
   256 bytes and last 64 KiB of a 96 MiB buffer (64+32) and the final
   page of 1,100 scattered pages (~4.4 MiB, 1,024+76). Wrong offsets can
   fetch the zero page and fault. Check printed counts and addresses.

`routes` also maps out-of-order memfd halves via a second open, closes
it and tries `KGSL_USER_MEM_TYPE_ADDR` with and without `USE_CPU_MAP`
and `IOCOHERENT`. `PASS GPU address = CPU address` would allow direct SVM
import. [Mi A3](laurel-sprout.md), LineageOS 24, Linux 4.14.357 on November 30,
returned EINVAL at all eight addresses even after correcting the second
view. A **separate allocation** test (`USE_CPU_MAP` + `CP_MEM_WRITE`)
can give `routes: PASS via KGSL SVM` and allow [synchronized copies](gpu-host.md#24e-linux-414419-kgsl-svm-fallback-renderer-2026-11-30).

Read the last `ok` or `FAILED at: <step>: <reason>`. Only standalone
`nodes` and `routes` make those stages decisive. A whole run can continue
past `routes: FAIL`. `-v` includes renderer details.

| Failure | Check |
| --- | --- |
| Node open | Shell permissions, SELinux domain and actual node availability |
| `udmabuf over the RAM memfd` | Seal, `list_limit` and `size_limit_mb` |
| `KGSL refused the probe` | VBO support and the separate SVM result |
| `the buffer's pages` with ENOMEM | Address room in `routes`. See 4.1. |
| Other `the buffer's pages` error | `gpu: udmabuf over ...` or raw bind result |
| Small VBO `FAIL GPUOBJ_IMPORT` for udmabuf only | Heap pass indicates exporter incompatibility. See 4.2. |
| `large` fails after `submit` | Later imports and offsets |
| `the fence retiring` | Command execution and KGSL timestamp wait |

<a id="41-the-first-run-on-the-phone-and-its-cause"></a>
### 4.1 Why the first S24 Ultra import ran out of memory

SM-S928B, November 11, kernel `6.1.162-android14-11`, runtime 0.1.3,
KernelSU app check. [Full output](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/gpu-kernel.md#L140-L153) showed all three nodes
open, 1,024 runs/64 MiB, gpu id 6770, one priority, 8 MiB response pool,
context 1 offset `0x200000`, cache mode 1, responses at byte 16 and
8 GiB per context under the old split.

```text
gpu: drm2kgsl on /dev/kgsl-3d0: chip 0x43051400 (gpu id 6770), GPU addresses 0x4000000000 + 256 GiB, 1 priorities; pool 8 MiB
ERROR drm2kgsl: kgsl_import_dmabuf:818: GPUOBJ_IMPORT failed: Out of memory
FAILED at: the buffer's pages (udmabuf -> KGSL import -> bind): Out of memory
```

[Samsung graphics-kernel 3e11ddc](https://github.com/samsung-sm8650/android_kernel_samsung_sm8650-modules/tree/3e11ddcb2b63ce5af65e229e4f340ba6221bddee/qcom/opensource/graphics-kernel),
`487d9a6` and Qualcomm gfx-kernel.lnx.15.0/16.0 support the following
diagnosis. The mock reproduced it.

1. `kgsl_iommu.h` defines `KGSL_IOMMU_VA_BASE64` and `KGSL_IOMMU_VA_END64`
   as `0x4000000000` and `0x8000000000`
   (256 GiB). `gpumem_max_va_size` permits a VBO spanning it. 1 TiB failed,
   256 GiB fit.
2. `kgsl_ioctl_gpuobj_import` → `kgsl_setup_dma_buf` attaches and maps
   (`dma_map_sgtable`). `verify_secure_access` returns 0 for a non-Qualcomm
   mem-buf exporter after `kgsl kgsl-3d0: Skipped access check`, the only
   dmesg line.
3. `kgsl_mem_entry_attach_and_map` → `kgsl_mem_entry_attach_to_process` →
   `kgsl_mmu_get_gpuaddr` needs a separate address even for VBO children.
   `_get_unmapped_area` silently returns `-ENOMEM` without a gap.
   Heap and `GPUOBJ_ALLOC` face the same limit. Other possible causes
   include `_kgsl_iommu_map` failure or a missing guard page.

In `routes` look for `VBO of 256 GiB at 0x4000000000: granted; a udmabuf import beside it FAIL: Out of memory (12)`
then `VBO of 192 GiB ...: PASS`. Success with 4 GiB isolates address pressure.
Requiring 32 GiB headroom selects 192 GiB here, leaving 64 GiB for objects
(aligned to 1 MiB at ≥1 MiB). The earlier 32×6 GiB split has since changed.
Droid-VM's different result remains unexplained. A guard page could force
it down one step.

<a id="42-the-routes-considered"></a>
### 4.2 Guest-memory import options

- **Selected.** Chunk guest pages (`MSM_BO_GUEST_ALLOC`) within existing
  limits. [Headroom and splitting](gpu-host.md) avoid a CPU copy or system
  configuration change. SVM provides a separate fallback.
- **Host blobs.** If a small VBO accepts heap but refuses udmabuf, a
  `BLOB_MEM_HOST3D`/`MAP_BLOB` redesign could place host allocations in
  the physical RAM window. Only the response pool does that today.
  Turnip and the guest driver allocate guest RAM. This drm2kgsl returns
  ENOTSUP otherwise. `kgsl_alloc_thp_bo` and `kgsl_alloc_arena_bo` are unused.
- **Rejected.** A whole-RAM udmabuf exceeds 64 MiB and pins every page.
  [Samsung 809f7ed](https://github.com/samsung-sm8650/android_kernel_samsung_sm8650/blob/809f7edaad95be2f60ce09f577fe5104d8940214/drivers/dma-buf/udmabuf.c)
  defines 0644 module parameters, subject to SELinux. Raising limits would
  let every `/dev/udmabuf` user (observed `crw-rw-rw-`) pin more unevictable
  shmem and require restoration even after SIGKILL. A full 256 MiB page
  list would require 65,536 entries. Leave system limits unchanged.

## 5. Guest kernel (`kernel/patches/oneios-hosted`)

[0005](../kernel/patches/oneios-hosted/0005-gpu-3d.patch) calls the weak
`oneios_gpu3d_start` at `oneios_board_late_start` under `XNU_HOSTED`.
`oneios-tool build kernel` uses the [board generator](../tools/oneios-tool/crates/oneios-kernel/src/build_oneios_gpu.rs)
(`oneios-tool kernel gen gpu`) to force-load `liboneiosgpu.a` into the
hosted kernel. No separate kext. [OneiOSGpu.cpp](../kernel/patches/oneios-hosted/gpu/OneiOSGpu.cpp)
uses Droid-VM's `DroidVMVirtioGpu.cpp` and the [staged 3D driver](../tools/oneios-tool/crates/oneios-kernel/src/staged/gpu.rs)
(contexts, blobs, fences, priorities and lifetime accounting).

`DROIDVM_VIRTIO_GPU_DYNAMIC=1` wires ~9 MB of queues and command buffers
at startup. Keeping them in BSS pushed kernel `__DATA` from 1.6 to 10.4 MB
and broke stock prelink layout. The original sealed `gpu` build defined
`_oneios_gpu3d_start`, `_droidvm_virtgpu_call` and `DroidVMVirtioGpu::start`.

| State or argument | Meaning |
| --- | --- |
| `vgpu-3d=0` | Skip driver startup. `vgpu-3d=1` also sets the plug-in's `GETPARAM(DEFAULT_3D)` (driver query default 0). |
| `oneios_gpu3d_state` 1 / 2 / 3 | No device / display only / 3D. Require VIRGL, RESOURCE_BLOB, CONTEXT_INIT and CREATE_GUEST_HANDLE. |
| `vgpu-selftest=1` | `oneios-gpu: selftest stage 8` covers capset, context, response-pool map and `GET_PARAM(GPU_ID)` on MSM or `ACCEL_WORKING` on AMDGPU. |
| `oneios-adreno-selftest=1` | After publish, match `IOAcceleratorES` and open type `0x4149` in-kernel. Inspect both `oneios-adreno: selftest:` lines for `GETPARAM(ABI_VERSION)`. |

<a id="51-metals-kernel-side-nativeadreno-native-adreno-2026-11-11"></a>
### 5.1 Publish and open the NativeAdreno accelerator

`ONEIOS_GPU_ADRENO=0` omits NativeAdreno linkage while retaining a compile
check by default (`ONEIOS_GPU_ADRENO_CHECK`).
`build/oneios-gpu/adreno/status.json` distinguishes compiled and linked.

| Archive objects | Role |
| --- | --- |
| `NativeAdrenoPublish`, `NativeAdrenoUserClient`, `NativeAdrenoSubmit`, `NativeAdrenoMemory`, `NativeAdrenoCpu`, `AdrenoPM4.kit` | Pinned NativeAdreno and AdrenoPM4 via Droid-VM up to the accelerator step, including Publish and Memory edits. Publish `NativeAdrenoGpu`, implement `AGXDeviceUserClient`, execbuf and memory. |
| `DroidVMGpu` | Stage `UniXNU-droidvm/package/DroidVMGpu.cpp`, exclude hardware attachment, publish and register the accelerator. |
| `NativeAdrenoAccelerator.late` | Stage `NativeAdrenoAccelerator.cpp` with NativeMetal `OriginalAcceleratorABI.h` and Radeon open/discovery filters (inactive for Adreno). Move static initialization out of `__mod_init_func` until after IOGPUFamily loads. |
| `IOAcceleratorES-bindings` and `-originals` | Generate protected constructor and base destructor stubs (`bti c; b <name>.original`) and absolute metaclass symbol from the [24A446 v54 record](../kernel/patches/oneios-hosted/gpu/IOAcceleratorES-24A446-v54.json). |
| [OneiOSAdreno](../kernel/patches/oneios-hosted/gpu/OneiOSAdreno.cpp) | Choose by DRM context, check bound parent and slide superclass. Provide self-test, reports and weak sheng display/log hooks. |

#### Class binding and startup

The original iPhone18,2 collection omitted AGXG18P, leaving both AGX class
names free. `oneios-tool prelink classes` found `IOAcceleratorES` in
`com.apple.iokit.IOGPUFamily`, a KC root. Bind only the verified shape,
136 bytes, 168 slots with 0, 1 and 7 owned (as on iPad, otherwise IOService).

| 24A446 symbol | Link address | Constraint |
| --- | --- | --- |
| Metaclass | `0xfffffe000b976c78` | Verify the live parent at link address plus slide. |
| Constructor | `0xfffffe000a04bc50` | 0x78 before complete destructor. Pass caller metaclass to IOService, install vtable. |
| Base destructor | `0xfffffe000a04bcc0` | 8 before complete destructor. Branch to `IOService::~IOService`. |

XnuPrelink retargets both stubs (`native_original_branches` in
`kernel.kc.prelink.json`). Slide the superclass before `OSMetaClass::postModLoad`
as for AES and display. `OSMetaClassAdoptSuperclass` supplies sandbox-visible
chains `AGXAccelerator → IOGPU → IOAcceleratorES` and
`AGXDeviceUserClient → IOGPUDeviceUserClient`. Other board hooks include
`NativeSandboxGrantProcess` and `native_pmap_user_mappings`.

On the bsd_init thread, `oneios_gpu3d_start` → `oneios_adreno_start` →
`sheng_gpu_power_probe` publishes NativeAdreno, loads IOGPUFamily and registers
AGXAccelerator on the platform expert. Keep that ordering. A separate
registration thread held the class lock until `postModLoad` needed the
kext lock while IOMobileGraphicsFamily loading held the opposite lock.
The first combined boot hung at stage 2. AES, keystore and display have
similar registration windows but no recorded reproductions.

#### Accelerator and client selection

[OneiOSGpuChoice.h](../kernel/patches/oneios-hosted/gpu/OneiOSGpuChoice.h)
selects once from DRM capset 6. See [Xclipse accelerator details](a56-gpu.md#5-guest-kernel-the-accelerator-on-an-amdgpu-host).

- **Adreno.** For MSM (1) or unread context (0), publish at state 3 unless
  `oneios-gpu-metal=0|1` overrides, then fall back to `droidvm-gpu-metal`
  if the first key is absent. Names are `NativeAdrenoMetal`,
  `NativeAdrenoMetalDevice` and `AppleMetalGLRenderer`. A known non-MSM
  capset or `oneios-gpu-amd=1` excludes Adreno regardless of override.
- **2D.** Default host arguments include `droidvm-gpu-metal=1`.
  `two_d_metal_off` adds `oneios-gpu-metal=0` on explicit or fallback 2D
  unless already specified. Look for
  `gpu: 2D: oneios-gpu-metal=0: no Metal accelerator; CoreAnimation composites on the CPU`.
  [Mi A3](laurel-sprout.md) booted this path. On `20F66`, stock Metal
  type 1 failed `0xe00002c7` on Adreno. The separate iOS 27 display family
  initially refused that build's swap record (0072).
- **Radeon.** `oneios-gpu-amd=1` requires 3D and AMDGPU type 2. Otherwise
  publish nothing. `oneios-gpu-metal=0` does not suppress Radeon.
  `OneiOSRadeonMetal`, `OneiOSRadeonMetalDevice` and `OneiOSDrmContext=amdgpu`
  serve `0x4149` and plug-in markers. `oneios-gpu-amd-cpu` defaults to
  `backboardd,SpringBoard,mediaserverd,PosterBoard,CollectionsPoster,WeatherPoster,SBRendererService,MobileSlideShow`
  following Jesvi-iOS. Empty selects none, `X*` a prefix, `*` all.
  Hide `MetalPluginName`, `MetalPluginClassName`, `IOGLESBundleName`,
  `IOGLESMetalBundleName` and `IOGLESDefaultUseMetal`. First 32 processes
  log `oneios-gpu-amd: NAME[PID] kept off the Metal plug-in: KEY hidden`.
  With the GL bundle, xnuhost adds `oneios-gpu-amd-gl=1`, exposing
  `IOGLESBundleName=OneiOSRadeonGL` even to filtered processes.
- **Grants.** backboardd always qualifies. `droidvm-gpu-clients` supports
  names, `X*`, `*X*`, `@apps` and `*` (kernel default since November 12,
  surviving replaced image boot args). Empty leaves only backboardd.
  Previously `WidgetRenderer_Default,*Poster*,iconservicesagent,SBRendererService`
  left apps, SpringBoard, keyboard and WebKit on CPU. 0039 writes
  `NativeAdrenoMetal.clients` beside the bundle each boot.
  `oneios-gpu-plugin-clients` changes discovery alone. 0033 makes grants
  decisive for listed processes, leaving others to sandbox profiles.
  Without that fix iconservicesagent saw `0xe00002e2` and icons disappeared.
- **Read waits.** `oneios-gpu-read-wait=1` enables `awaitWriters` on server
  reads of surfaces with earlier foreign GPU writes (100 ms limit).
  Default off. Check `oneios-gpu-read-wait: on` or `off` on the first
  server ticket and `oneios-gpu-sync` under [surface ownership](#surface-ownership).

#### Add-on selection and trust

Metal loads `/System/Library/Extensions/<MetalPluginName>.bundle`.
After Data seed extraction and before launchd, `native_gpu_addon_prepare`
mounts a read-only bindfs union over sealed Extensions (0031,
`sheng-gpu-addon=0` disables). Before this, the opt-in mount looked
only under ngpu and November 11 backboardd never opened AGX.

1. [The board](../runtime/xnuhost/src/session/board.rs) prefers the image's
   `kernel.kc.gpuaddon` with its image trust. If absent, [runtime selection](../runtime/xnuhost/src/addon.rs)
   tries `kernel/<build>/gpuaddon` when present, otherwise `kernel/gpuaddon`.
   A present but invalid build-specific file fails that fallback.
2. Require `NGPUADD2`, matching total at offset 16, length 24 bytes to
   64 MiB, and a valid nonempty `.cdhashes` (≤64 KiB). Check every
   `addons/*.bundle/oneios-target` against the image build. For accepted
   runtime files add CDHashes to this boot's trust caches, from the kernel
   sidecar or image set, without rewriting `overlay/userland/owner-trust.json`.
   A missing source logs `gpuaddon: no trust-cache source is available`.
3. `native_ram_block_gpu_addon` supplies the files for Data each boot.
   Use `/private/var/ngpu/addons` only with `addons/` content (0090).
   A camera-only add-on keeps `/private/var/oneios/addons/Extensions`.
   [Phone image creation](image-format.md#the-metal-plug-in-of-an-image-made-on-the-phone)
   can seed matching bundles from `lib/guest/` and include their CDHashes.

[Packaging](../tools/oneios-tool/crates/oneios-tool/src/build_package.rs)
supports `METAL_DIR`, `CAMERA_DIR` and `METAL_BOOT_ADDON=1` with per-build
sidecars (historically ~9.5 MB each, default `24B156` and separate `24A446`).
On SM-S928B [#86](https://github.com/akshaynexus/OneiOS/issues/86), v0.1.38
still ran a v0.1.36 seed plug-in, aborting backboardd three times on
`BGR10_XR` blur ([#81](https://github.com/akshaynexus/OneiOS/issues/81)).
v0.1.39 had fallback code before packages supplied the files. Check actual
selection, positive Metal counts and SpringBoard 9/9. Original validation
covered `addon::tests` and package tests on host.

To assemble a **new local** combined file, `oneios-tool ios addon OUT --metal BUNDLE --camera CAMERA_DIR`
writes `OUT` and `OUT.cdhashes` including `camera/MediaCapture/H9ISP.mediacapture`.
[Merge the existing sidecar](../tools/oneios-tool/commands/ios.md#boot-add-ons) with
`--merge FILE` to keep unrelated GL, compatibility and `oneios/` payloads.
With `--replace`, supply each affected `addons/NAME.bundle/` in full. The builder
drops all old members, including names absent from the replacement. Updating the
camera this way also replaces the entire `camera/` tree. [Phone staging and rollback](phone-staging-flow.md)
require separate authorization. `phone addon FILE` replaces the entire
sidecar. Back up both add-on and owner trust first. Removal alone cannot
restore trust. Never replace `data.seed` to update a plug-in.

#### Read load failures in order

With a matching runtime sidecar, check trust and file counts first.

```text
gpuaddon: ... N bytes, 2 CDHashes trusted, plug-ins for iPhone18,2 24B156 ...
oneios-camera-addon: boot addon: N files (-1 none), C of the capture plug-in (camera/), M of the Metal plug-in (addons/)
```

With a Data seed and no sidecar, a successful load looks like this.

```text
oneios-gpu-addon: boot addon: -1 files (-1 none), 0 written, 0 unchanged, 0 failed, last error 0
oneios-gpu-addon: /private/var/oneios/addons/Extensions over /System/Library/Extensions: stage 5, status 0 (...)
oneios-gpu-plugin: backboardd[53] code signature of NativeAdrenoMetal: error 0
oneios-gpu-plugin: backboardd[53] library validation of NativeAdrenoMetal: error 0
oneios-gpu-open: backboardd[53] AGXAccelerator type 0x4149 -> 0x0, AGXDeviceUserClient
```

- `runtime add-on left out` means target mismatch. `-1 files (-1 none)`
  means no boot sidecar. Otherwise check written, unchanged and failed
  counts. Mount stages are 1 source, 2 mounting, 3 mounted, 4 sealed
  `AGXMetalG18P.bundle` visible, 5 plug-in `Info.plist` visible.
- No `oneios-gpu-plugin` can mean no attempt or an unnamed vnode.
  Check code signature (trust cache), then library validation (AMFI).
  `oneios-gpu-list` reports `written (0)` or `unchanged (-1)`.
  `oneios-gpu-askers` counts the first twelve `MetalPluginName` readers.
  Missing `oneios-gpu-clients` after a request suggests filtering,
  refused open or device failure. Check
  `oneios-gpu-text: iconservicesagent[95] no-device device: Vulkan(VkResultCode(-3))`.
- `oneios-gpu-open` covers up to 400 AGX opens. Unsupported `0x4147xxxx`
  markers carry progress. Suffixes `6800` entered, `6801` Turnip found,
  `6802` device created, `6803` handed to discovery, `68f1` no Turnip,
  `68f2` no device. 0039 assembles text starts `7fff`/`7ffe` and characters
  `70cc` in separate rows. Telemetry ≥`8000` stays out of open logs.
- [0119](../kernel/patches/oneios-hosted/0119-gpu-open-answer-as.patch)
  answers only `0x41476e20..0x41476e23` as `0x4149` on the same service,
  logging `oneios-gpu-open-answer: ... answered as 0x4149` once per type.
  A nil shader-graph connection caused `DG::GenerateFunctionDigraph`
  translation faults on every life, then a SpringBoard loop
  (`2026-12-03-sbcrash`). `oneios-gpu-open-answer=0` restores refusal.
  See [open type audit](../kernel/patches/oneios-hosted/gpu/tests/test_open_answer.c).

**If both validations pass and backboardd still restarts, check build identity.**
[December 4 S24 Ultra](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/gpu-kernel.md#L405-L417) paired `24B156` kernel/plug-in
with `24A446` `os.img`, `systemos.img` and `app.img`. Every mixed run showed
`EXC_BAD_ACCESS` at the shared-cache end,
`sheng-exc: backboardd[64] exception type=0x1 code=0x2 subcode=0x1fe91ebdc`,
`far page 0x0` then `Too many corpses being created`. Matching runs continued.
Use one profile throughout (e.g. `oneios-tool build all --profile 24B156`).
A boot request never authorizes replacement images, install, wipe or engine change.

#### Camera pipeline failures

At `44d9c49`, frontend `b0d6a07` failures preceded recurring cameracaptured
SIGSEGV by ~2 s. [Staged camera edits](../tools/oneios-tool/crates/oneios-ios/src/metal.rs)
apply to CMCapture and CMImaging clients.

- `UndefinedValue { ty: "MTLResourceOptions", raw: 6291968 }` before
  `Failed to allocate metal heap` (FigMetalAllocator.m:878) means
  `0x600200`. `nbKnownOptions` keeps bits 0–9 and private 24, removing
  unknown 21/22 from heap and buffer creation, no-copy, textures and
  heap size queries. Look once per new set for `bits 0x600000 ... made without them`.
  The Apple meaning remains unknown.
- `missing NBLibrary newFunctionWithName:constantValues:pipelineLibrary:error:`
  and `function is nil` (FigMetalContext.m:565) came from the 24A446
  compute path. Resolve this and `completionHandler:` through
  `newFunctionWithName:constantValues:error:`, ignoring the pipeline library.
- [Compute reflection lifetime](gpu-pacing.md#compile-time-and-startup-failures)
  (Droid-VM/NativeMetal `3c46b5e`, MIT) retains the rebuilt function through
  `Function::clone`. Check ReportCrash before attributing a local restart.

[Build record](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/gpu-kernel.md#L369-L381) covers ten initial stage edits and the eleventh
reflection change. flex 2.6.10 set `_POSIX_C_SOURCE 1`, hiding Darwin
`Dl_info`/`dladdr` (`ir3_lexer.c`, `disk_cache.h:86`). `031edda` added
`-D_DARWIN_C_SOURCE` to Mesa C, C++ and Objective-C flags. Apply tracing
after cloning in fresh `METAL_WORK`. November 24 `c62f974` built the bundle
in 7 min, hashes `acba1d3c…` and `1078358a…`, then the capture plug-in.
The staging edits had unit coverage in `oneios-ios`.

#### Read a GPU report

[OneiOSAdreno.cpp](../kernel/patches/oneios-hosted/gpu/OneiOSAdreno.cpp)
reports changed counters every `oneios-gpu-report` seconds (default 10,
0 disables reports and diagnostic hooks). `oneios-iouc` alone misses work.
It limits first calls to 600 lines and all Turnip operations use one selector.
IOLog truncates at 256 bytes, so read adjacent rows together.

```text
oneios-gpu-report: 10 s: submits +612 (fenced +600); frames +598 mean 3100 us max ever 41000 us; <1/<2/<4/<8/<16/<32 ms +0/+12/+400/+150/+30/+6 longer +0; fence timeouts +0; refusals +0 (op 0 0x0)
oneios-gpu-memory: blobs +14 closed +9 (deferred +2, waiting 3); live 210: own 150 (64 MiB), wired 60 (32 MiB); contexts +0 clients 3
oneios-gpu-clients: backboardd 40+20 MiB, iconservicesagent 16+0 MiB
oneios-gpu-sizes: backboardd <1 120, <2 30, <4 12, <8 4, <16 2, <32 6, <64 0, 64+ 3 MiB blobs
oneios-gpu-kinds: backboardd own task 900 (700 MiB), kernel 2 (1), mappable 650; wired IOSurface 80 (140 MiB), malloc 3 (2), other 1 (1); made +182 gone +17
oneios-gpu-ages: backboardd <16K 600, <64K 300, <256K 200, <1M 92; age <10 s 120, <1 min 300, <10 min 500, older 72; held closed 3 (1 MiB, oldest 2 s)
```

- **Frames** count backboardd fenced submissions, one or more per Metal
  frame. Mean and buckets measure submission to completion. Swaps without
  those submissions suggest CPU composition. Contexts and blobs alone show
  device creation. Compare with [panel timing](gpu-pacing.md).
- **Timeouts** exclude unsignalled zero-time waits. Turnip polls
  `dw_wait_fence_raw(dev, fence, 0)` during retirement and `vkGetFenceStatus`,
  so `0x0` ↔ `0xe00002d6` (`kIOReturnTimeout`) can be normal. A real wait
  sleeps on interrupts in 100 ms slices. Count only expiry.
- **CPU** rows show the eight busiest tasks over measured elapsed time,
  as percentages of one processor. `oneios-cpu` combines user and system,
  `oneios-cpu-sys` isolates `TASK_POWER_INFO.total_system` including faults,
  IOKit swaps, copies and half-float conversion. Since 0075 `all` uses
  processor busy time where available. Check `oneios-perf: kernel_task: ... most:`
  for non-idle work. Older nominal intervals exaggerated stalls to 1,440%
  on eight vCPUs. Compare SpringBoard commits with compositor-only animation.
- **Memory** reports own + wired MiB by client. Own buffer objects (BOs)
  use client task pages or kernel map fallback. `USE_MAPPABLE` often marks
  staging, descriptors and command streams. `CREATE_BLOB_USER` wires the
  caller's mapping. VM tags distinguish IOSurfaces from malloc-backed
  no-copy buffers and other memory. Multiple imports count the same pages
  repeatedly. A reused client slot names its current process.

#### Locate retained GPU memory

Compare the same UI before and after an idle interval. In the November 11
lock-screen run, 40–58 FPS for ten minutes fell to zero at rest after
SpringBoard (pid 30) aborted on `processIdentity`. backboardd rose from
20 → 383 → 431 → 460 → 543 → 925 MiB in 16 minutes, the last two steps
after restarts. The old totals could not distinguish dead windows from BOs.

| Symptom | Where to look |
| --- | --- |
| `made` exceeds `gone` across repeated screens | Check client retention. A burst that drains in the next quiet 10 s is normal. November 12 logged +182 vs +17 in 10 s. |
| Small, aging mappable `own task` | Command streams, descriptors or BO cache. Unmappable multi-MiB objects suggest textures. `64+` often counts pool blocks, though 0013 starts at 4 MiB and doubles. |
| Growing `wired IOSurface` | Core Animation or the importing process retains windows. Track `gHeldImports` through the next import, command completion or `watchImportPressure`. |
| `held closed` for minutes | Check a lost fence. `reapPending` retires deferred closes on the next method or fence wait after prior work. Connection close releases all. |
| More host than guest blobs | Allow a few 2D surfaces. Compare `gpu: 10 s: host blobs N (M MiB), made +A unref'd +B` against guest live counts. `RESOURCE_UNREF` detaches contexts, unbinds and frees KGSL objects and closes udmabuf chunks. |

`oneios-gpu-kinds` and `oneios-gpu-ages` track 24,576 blobs before
`table full: some blobs not counted`. Ages start at creation, held age at
close. `/private/var/ngpu/debug/client-mem` historically wrote `m2v-mem.txt`
to guest process temp space, outside normal session collection.

Every GPU blob ties up guest RAM. In the [November 23 record](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/gpu-kernel.md#L472-L490)
`oneios-mem` showed 3,195/5,302 MiB wired, `oneios-gpu-memory` 2,044 + 629 MiB
(backboardd 917 + 300, WebKit GPU 475 + 267, widget renderer 179, MapKit 115).
XNU's 250 ms notification spacing put GPU clients 40–75 s into a pressure
round that could end early. [0097](../kernel/patches/oneios-hosted/0097-wired-owners-pressure-order.patch)
prioritizes the largest unnotified footprint ≥`oneios-pressure-big` MiB
(default 512, 0 restores XNU order). Check `oneios-wired` every 60 s and
`oneios-pressure` at rises.

#### Turnip and metal2vulkan retention

These counters apply to [Turnip bundles](../userland/metal/README.md).
The [RT bridge](../userland/metal/rt/README.md) has its own reaper and
[per-process budgets](../userland/metal/rt/RtSwitches.inc). The following
pool policies describe legacy `624bab3`.

| Holder | Limit and retirement |
| --- | --- |
| `memory.rs` | Keep up to two empty blocks per pool. Trim empty blocks every 2 s and on pressure, never a live placement. Dedicated image spares age out at 10 s. |
| `recycle.rs` | Park up to 32 images/128 MiB and 64 buffers/64 MiB with placements for 1 s. [Idle trim](../userland/metal/m2v-idle-memory.patch) also expires them and dedicated spares every 2 s. `oneios-idle-spares=0` sets `METAL2VULKAN_IDLE_SPARES=0` for demand-only aging. |
| `spares.rs` | Cap spare command and descriptor lists at 256 each. Trim after 20 s except newest eight, keep two on pressure. [Pool cut](../userland/metal/m2v-spare-command-pools.patch) also releases pools holding more than peak use plus eight buffers at first return past the 10 s window. `METAL2VULKAN_POOL_USE_WINDOW_S` accepts 1–3600 or 0 via `oneios-pool-cut=0`. |
| `tu_knl_darwin.cc` | Retire after fences. Evict oldest first past small (≤1 MiB) and large budgets, all on pressure. Legacy small/large limits were 16/96 MiB for backboardd and 8/16 elsewhere (`TU_DARWIN_BO_CACHE_SMALL_MB`, `TU_DARWIN_BO_CACHE_MB`). |

[CommandPoolRow.inc](../userland/metal/CommandPoolRow.inc) calls
[Turnip idle trim](../userland/metal/turnip-idle-bo-cache.patch) every 30 s
for BOs idle 30 s (10 s for both in processes containing `Poster`, covering
6–9 concurrent gallery previews). `oneios-bo-cache-idle=0` suppresses it.
The reporting interval remains one minute.

```text
oneios-gpu-text: backboardd[64] CP 9/120 cut +2/80 idle +1/12 tuc 11M
oneios-gpu-text: backboardd[64] GM p 7/448M u 210M e 2/128M d 11/400M s 3/150M bo -78M tuc 78M
oneios-gpu-text: backboardd[64] RP enc +36000 inst +36100 split +100 barrier +0
```

- `CP` gives live pools/buffers and releases by cut and idle since the
  last row. It requires a change of ≥32 buffers or a release. RT returns
  zero census words, so read `GM`.
- `GM` uses `m2v_memory_census`. On legacy, `p` occupied pools, `e` empty,
  `d` dedicated and `s` spare give count/MiB. Compare `u` placed MiB with
  `p` for slack. [RT repurposes `s` for converted images](../userland/metal/rt/README.md#process-memory-budgets).
  `bo` shows MiB trimmed and `tuc` cached. A change of
  ≥8 MiB or trim ≥1 MiB triggers a row. Over 63 characters, the tail
  starts on a separate `GM s` row.
- `RP` every five active minutes counts ended render encoders, pass
  instances, splits and the subset caused by program barriers.

**Why these limits exist.** [November 23 sessions](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/gpu-kernel.md#L514-L603)
`s1824`, `s1904` and `s2023` had 2,149–3,391 mappable sub-MiB BOs
(1,432 under 16 KiB, 1,077 in the next bin, mostly 1–10 minutes old,
`held closed 0`). App opens added 200–630 per 10 s (`made +632 gone +13`).
Only pressure removed 500–660 (`made +4 gone +664`). Turnip resets retain
the final BO of each of seven streams (8 KiB tile-store/sub, others
16–64 KiB). Spare pools retained the largest frame's secondary buffers.
The pressure response implicated pools without proving individual BO names.
Steady frames should reuse pools and counts return to low hundreds at idle.

This explained counts. Most of backboardd's 0.8–1.8 GiB was 5–21 large
texture blocks. In `mac-int`, backboardd had seven ≥64 MiB, eleven 32–64
and `tuc 78M`. WebKit had five and two. Own totals reached 2,358–2,662 MiB.
Poster extensions logged `no-device device: OutOfMemory(Device)`. Do not
infer safe legacy block sizes from RT. A 16 MiB override hung 3/5 iPadOS
guest app cycles.

**Historical verification.** Legacy plus 51 bridge patches passed 12
spares tests and 1,148 library tests, with four existing failures. Intel
Iris Xe ANV passed 1,397 device tests, with 15 failures vs 13 before,
ten shared. All eight differing timing cases passed singly with the patch.
The 4096² idle test covered both expiry boundaries and census. The
[build and failure list](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/gpu-kernel.md#L582-L603) records CDHashes, the 12,327,696-byte
combined add-on (`fa8e8c3a…`) and limits. Host tests missed Darwin and the
bundle was unbooted. In existing logs look for falling `s`, `tuc` and
own MiB, rising `gone` without pressure, and stable mean frame times.

#### Surface ownership

In the November 12 capture, white widgets coexisted with four AGX opens,
successful library validation and `WidgetRenderer_ 28+3 MiB`. On `24A446`,
`com.apple.chrono.WidgetRenderer-Default` hosts archived SwiftUI scenes.
RenderBox can draw via CAMetalLayer and present on completion or leave
drawing to Core Animation. backboardd composites the result.

`newTextureWithDescriptor:iosurface:plane:` imports a no-copy buffer via
`CREATE_BLOB_USER`. Each process gets its own blob, host resource, udmabuf
and KGSL import over the same physical memfd pages. Import neither clears
nor copies the contents. Follow the [sample records](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/gpu-kernel.md#L604-L660) in order.

| Log record | Interpretation |
| --- | --- |
| `oneios-gpu-surfaces` | Per client since last interval, keyed by IOSurface ID. `submits +0` means no GPU work. `writes +0` with submissions suggests private textures or Core Animation. Low `done` or only `closed` points to incomplete work. |
| `oneios-gpu-pixels` | Sample 16 words on each of eight guest pages via `phystokv`. `zero` suggests missing writes or copyback, `white` every byte ≥0xf0, `flat` one other value, `drawn` variation. `changed` compares sample hashes. Cap 1,536 imports, then `table full: some imports not read`. |
| `oneios-gpu-pixels` for backboardd | `pages of another process's surfaces` counts shared first physical pages and names the most common peer. Zero suggests a missed import or different pages. |
| `oneios-gpu-surfaces` after writes | Of distinct surfaces whose last write ended, compare `since read by another`, `by none` and `read while written`. The latter suggests queue ordering. Check the reader's `others'`, `while written` and `with no GPU writer` (possibly CPU backing). |
| `oneios-gpu-sync` and `oneios-gpu-locks` | One ticket per command buffer naming surfaces. Check `ended`, `closed` and `not kept` (4,096 uses), CPU locks, read-only, no-wait, mean and max. `gave up` means 500 ms (`droidvm_surface_wait_ms`) for locks, 100 ms for reader waits. First eight CPU lockers are named. Check forgotten surfaces. |
| xnuhost `gpu: KGSL imports` | Any `coherence dropped by KGSL` count needs [import review](gpu-host.md#24-drm2kgslpatches0007-import-coherence-read-backpatch-widgets-2026-11-13). |

Drawn pages shared and read after a write point toward composition.
Concurrent reads can precede lower-priority widget work. The historical
plug-in never requested `SurfaceAwaitWriters`. Compare available logs with
the kernel's [read-wait setting](#accelerator-and-client-selection).

Use an existing log archive with the matching boot.

```sh
oneios-tool ioslog show ARCHIVE --boot last --proc WidgetRenderer_Default --type error,fault
oneios-tool ioslog show ARCHIVE --boot last --subsystem com.apple.chrono
oneios-tool ioslog keyboard ARCHIVE --boot last
oneios-tool ioslog checks ARCHIVE --boot last
```

- **Widgets.** Filter with `--grep` for `RenderBox hosting configured` or
  `RenderBox hosting disabled`. `Unsupported ... 444` or `_RB4` with zero
  pages suggests unsupported two-plane 4:4:4. Droid-VM reported stray
  Weather rows on iPad until RenderBox saw `MTLGPUFamilyApple2` by caller
  path. `placeholder`, `Archive was nil` or `Content load failed` points to
  chronod, timeline or extension content. Check `oneios-iouc` (0029)
  for changed lookup/create results. These were hypotheses. The November
  13 host build covered the archive, separate wait hook and ten golden
  tests, without full kernel link, prelink or device validation.
- **Keyboard.** Use `--since`/`--until` from two minutes before the Wi-Fi
  keyboard through return. Compare kbd/Spotlight ANE, Espresso, E5RT,
  model, embedding and timeout errors with InputUI, SpringBoard focus,
  Preferences join, `com.apple.TextInput`, backboardd and kernel jetsam.
  Match `oneios-ubt` (`oneios-tool sym --slide HEX ADDR`), `oneios-iouc`
  and `oneios-sysfail` to GPU, host, display, CPU, memory, thermal and
  touch lines. [Original filters and bounded 0061 sample](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/gpu-kernel.md#L664-L743)
  used 150 reports at 10 s intervals from 300 s. Use existing evidence
  to fix the cause. Never boot solely for diagnostics.

#### User-client ABI

1. Match `IOAcceleratorES` (`AGXAccelerator`). Metal reads `MetalPluginName`,
   loads the bundle and instantiates `MetalPluginClassName`.
2. `IOServiceOpen(service, mach_task_self(), 0x4149, &connection)` creates
   one `AGXDeviceUserClient` per DRM context. Refuse unattached KGSL
   type `0x4147`. Adreno `0x4148` uses the display presenter. Progress
   markers normally return `kIOReturnUnsupported`, subject to [0119](#read-load-failures-in-order).
3. `IOConnectCallStructMethod` accepts any selector. Prefix the op record
   with two uint32 values, `'NTNL'` (`0x4e544e4c`) and `0x7200 + op`. See
   `DroidVMVirtgpuABI.h` (`GETPARAM` 0 through `CREATE_BLOB_USER` 9) and
   the two further methods in `DroidVMVirtioGpu3D.cpp`. Require exact reply
   size. Input over 4,096 bytes arrives by descriptor with the same header,
   maximum 65,536 + 64 bytes.
4. `MAP` returns a caller address for guest pages or a context response.
   `EXECBUFFER` with `DROIDVM_VIRTGPU_EXEC_FENCE` returns a fence number
   for `WAIT_FENCE`. Close or process death destroys context and mappings.

[0024](../kernel/patches/oneios-hosted/0024-gpu-pool.patch) lets hosted
`task_map` and `kernel_map` map the [8 MiB response pool](gpu-host.md#guest-memory-and-response-pool)
with `IOMemoryDescriptor::withPhysicalAddress`. `hosted_pa_in_gpu_pool`
allows at most 64 MiB from window end to boot framebuffer (0020 covers
the latter). `copyin`/`copyout` still fail off `phystokv`.

For the historical backboardd plug-in, markers `6800`, `6801`, `6A..`
(framebuffer format), `681x` (cache), `6802` and `6803` precede a `0x4148`
scanout open ~3 s later (`6700`–`6702`). That open implies device creation.

<a id="52-ios-165-without-a-metal-device-coreimages-opengl-es-fallback-fixa56-ios16-faults-2026-11-24"></a>
### 5.2 CoreImage on iOS 16.5 without Metal

On [Galaxy A56 issue 73](https://github.com/akshaynexus/OneiOS/issues/73),
v0.1.24 with `20F66` and 2D crashed SpringBoard nine times after enabling
Bold Text. Look for status `0xb`, `trap kind 2 signal 11 far 0x0 esr 0x82000005 access 4`,
`pc 0x0 lr 0x1c261c58c`, `x0 0x0 x1 0xb71`. With slide `0x2db08000` the
return is `CI::GLContext::init()+0xcc`, also found on iOSPlus10 `20H392`.

CoreUI `+[CUIShapeEffectStack sharedCIContext]` reaches
`-[CIContext initWithOptions:]` (`0x19497ef1c`). Without Metal, the only
cache caller of `+[CIContext internalGLContextWithOptions:]` (`0x1949bd62c`)
takes GL even with `kCIContextUseSoftwareRenderer`. `CIGLIsUsable` always
answers true. Without EAGLContext, `wrapGetMacroContext` leaves the
712-byte dispatch table zero, so `glDisable(GL_DEPTH_TEST)` calls NULL.
See the [slide calculation and call chain](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/gpu-kernel.md#L797-L823).

[Host fixup](../runtime/xnuhost/src/config.rs) for `20F66` alone returns
nil from that GL fallback (`mov x0, #0` then `ret`). Metal still wins.
This preserves the user's preference and needs only the runtime.
CoreUI may leave styled glyphs blank (inferred). `ios16-fixup=0` disables it.

```text
dyld_shared_cache_arm64.07,a162c,e30302aa88512490,000080d2c0035fd6
ios16: 1 text fixup(s) added: ...
text fixups: 3 for /chosen text-fixups
text-fixup: dyld_shared_cache_arm64.07+0xa162c (8 bytes) applied
```

With [Radeon GL](a56-gpu.md#4a-opengl-es-for-coreanimation-oneiosradeongl),
xnuhost omits this fix only for selected AMDGPU with the bundle, a capable
kernel and `oneios-gpu-amd-gl=1` as first matching argument. Check
`ios16: CoreImage's GL fallback fixup left out: oneios-gpu-amd-gl=1, OneiOSRadeonGL answers its EAGLContext`.
A hand-written flag alone, `=0` or an older kernel keeps the fix.
Check for actual drawing and absence of repeated `crashed: SpringBoard`.
[Regression tests](../runtime/xnuhost/src/config/tests.rs) cover both gates.

## 6. Original bring-up gaps

The [November host boot and backlog](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/gpu-kernel.md#L774-L795) describe the first
eight-vCPU run through 0022 plus 0024, before the full rebuild with 0023.
It reached `hello, launchd` in seven minutes. State 2, features
`0x100000000` meant no renderer. Stage 5, registered 1, chains 5, type
`0x4149` and `GETPARAM(ABI_VERSION)` status 0 value 1 proved in-kernel
registration. They left the static unslid `AGXAccelerator::superClass`
unread and did not exercise destructor, sandbox, plug-in, mappings or 3D.

[Prelink](../kernel/prelink/README.md) paired seven former panic stubs
by code and import order. IOGPUFamily used `thread_set_allocation_name`,
`IOMemoryMap::wireRange` and `IOSharedDataQueue::withEntries`. IOSurface
used `IOMemoryDescriptor::ktraceEmitPhysicalSegments` and
`IOMultiMemoryDescriptor::withDescriptors`. IOMobileGraphicsFamily shared
`wireRange` and used `IOFilterInterruptEventSource::filterInterruptEventSource`
and `PEGetModelName`. No boot had exercised these callers then.

Later [host imports](gpu-host.md), [Metal loads](gpu-metal.md) and
[display work](../runtime/display/README.md) supersede the original
unrun list. The first direct row copies proved neither zero-copy scanout,
EDID nor cursor support. Keep [the original constraints](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/gpu-kernel.md#L847-L873)
separate from current device coverage.
