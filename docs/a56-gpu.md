# Galaxy A56 graphics on Xclipse 540

<a id="the-galaxy-a56s-gpu-metal-and-opengl-es-on-the-xclipse-540-ios-165-20f66"></a>

**Experimental hosted XNU, iPhone10,3 20F66 (iOS 16.5).** On SM-A566E,
[issue #98](#7-issue-98-first-real-a56-sm-a566e-boot-failure-and-fixes-2026-11-29)
confirmed host GPU execution and guest connections. Both plug-ins then
failed to open a RadeonSI screen. Later host tests do not establish working
CoreAnimation on this phone. Galaxy A-series [iKernel remains unsupported](agent-workflows.md#issues).

For an existing installation, preserve the engine, image, settings and data.
A boot request does not authorize installation, replacement or a wipe.
Start with [device results](a56.md#device-results), [log interpretation](#read-an-existing-session)
or [rollback](#6-safety-switches-and-what-is-left). For local build work see
[the Radeon guest build](build/guest.md#galaxy-a56-guest-mesa) and
[the test candidate](xclipse-test-candidate.md).

## 1. The design and its references

On Exynos 1580 (`s5e8855`), Metal applications and the OpenGL ES compositor
share Mesa's RadeonSI driver. Metal goes directly to Gallium. The hosted
[Adreno path](gpu-host.md) uses a different renderer.

```text
Metal → OneiOSRadeonMetal → AIR → NIR ─┐
EAGL → OneiOSRadeonGL → Mesa GLES ─────┴→ Gallium → radeonsi (ACO)
    → amdgpu winsys → amdgpu virtio → Darwin vdrm
    → AGXDeviceUserClient (0x4149) → DroidVMVirtioGpu3D
    → /arm-io/virtio-gpu (MMIO, DRM capset 6)
    → xnuhost virtio_gpu → Gpu3d → gpu3d_amdgpu → /dev/dri/renderD128
```

Jesvi's Galaxy S20 ran Metal per process for CoreImage, Photos, Maps and
posters, with exceptions. Its backboardd Metal attempt overflowed the stack
at startup (`0x205aa4a8c`) and was reverted. Its working compositor used
`CA::OGL::GLESContext`. The [GL port](#4a-opengl-es-for-coreanimation-oneiosradeongl)
follows that model. A working Metal client alone cannot establish UI acceleration.

### Sources and attribution

- [Jesvi-iOS a13e406](https://github.com/jesvi-eulah/Jesvi-iOS/commit/a13e406)
  (HakiOS, Exynos 990 Mali-G77) supplied the MIT AIR frontend, Gallium glue,
  Metal device and plist. The [notice](../userland/metal-amd/NOTICE) lists
  changes. No prebuilt files, other GPU drivers or APSL `xnu/` sources came
  from it. [NegroniGL 146e889](../userland/metal-amd/gl/NOTICE) from iOSPlus10
  supplied the MIT GL implementation.
- [Musicalista/OneiOS-A56](https://github.com/Musicalista/OneiOS-A56/commit/e7d56f2)
  at pin `c83b9ca` provided protocol and self-test references. The Rust port
  follows virglrenderer `7e17c8e`, AMD's MIT `amdgpu_renderer.c`,
  `drm_context.c`, `drm_fence.c` and the fork's MIT `gpu3d_xclipse.c`.
  The repository itself stated no license. The renderer uses raw ioctls.
- [Pinned sources](../scripts/setup/get-references.sh) include Droid-VM Mesa
  `cecc0e9` (radeonsi, ACO, amdgpu winsys, virtio and vdrm) and NativeAdreno
  `627836d` (`DroidVMVirtgpuABI.h`), both MIT. Droid-VM UniXNU's MIT
  `turnip-darwin-virtgpu.patch` provided the IOKit model.
- Mesa's wrap pins MIT libdrm 2.4.133 for headers and the guest VA manager.
  The [Mesa stage](../userland/metal-amd/build.sh) verifies the download
  in `out/metal-amd/dl` against SHA-256
  `fc68f9d0ba2ea63c9432a299e14fea09fad7a8a66e8039fcd7802ca59f77b4f5`.
- [Research only](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/a56-gpu.md#L32-L50)
  covered PixOS-Project kernel/userland `f084ce5`/`d5b2079` (MIT),
  hakios-xnu-kernel `62e09f8` (no stated license) and mapple_gpu_mali
  `f893fed` (GPL-3.0). No code was imported from them.

<a id="2-host-the-xclipse-native-context-in-xnuhost-srcgpu3d_amdgpurs"></a>
## 2. Host renderer selection and the amdgpu context

The [A56 row](../runtime/bridges/hw/host_device.rs) defaults to `gpu=auto`,
720×1560 at 2× and 60 Hz, panel fallback 1080×2340 at 120 Hz, `astc=0`,
`return-graceful-ms=4000` and Treble haptics with fallback. The profile marks takeover
untested. v0.1.24 used `gpu=2d`. On the [A55](a55.md#profile-and-image) keep
**`ram-heap=1` even in 2D**. A udmabuf import can panic its kernel.

### Selection order

[Session setup](../runtime/xnuhost/src/session/board.rs) checks configuration,
node, add-on and self-test in that order.

1. `gpu=2d` uses the CPU path without a GPU pool. For `auto` or `3d`,
   `/dev/kgsl-3d0` or no recognized AMD node selects the KGSL path.
   AMD requires `DRM_IOCTL_VERSION` to report `amdgpu` or `sgpu`.
   `gpu-node=PATH` overrides `/dev/dri/renderD128`. The recorded A56 used
   `amdgpu`. `sgpu` remains an unconfirmed alternative on this model.
2. Read `kernel.kc.gpuaddon` first. With no image sidecar, the
   [runtime fallback](../runtime/xnuhost/src/addon.rs) uses
   `kernel/<build>/gpuaddon` if present, otherwise `kernel/gpuaddon`.
   Require NGPUADD2 ≤64 MiB. The runtime variant also requires a nonempty
   valid `.cdhashes` list ≤64 KiB and matching build fields on its target records.
3. Check `addons/OneiOSRadeonMetal.bundle/` for executable `OneiOSRadeonMetal`
   and `oneios-target`. [The reader](../runtime/xnuhost/src/gpu3d_amdgpu/addon.rs)
   checks bounds, inflates up to 256 bytes and requires the recorded size.
   Under `auto` a missing plug-in gives the 2D window and device tree before
   RAM layout. The later check compares the second field against the image
   build. A late failure can leave the 8 MiB pool unused.
4. Require the [two-part self-test](#startup-self-test), renderer open and
   room for `oneios-gpu-amd=1`. Preserve an explicit command-line setting.
   A failed AMD requirement gives `gpu: 2D only:` under `auto` and stops
   `gpu=3d` with `gpu: no 3D:`. [GL has additional gates](#renderer-selection).
   No KGSL per-context policy applies on amdgpu.

### DRM capabilities

The [Rust renderer](../runtime/xnuhost/src/gpu3d_amdgpu.rs) implements
`Gpu3d`. Each `xnu:<process>` context reopens the node for its own DRM file
and GPU VM. Shared handles use kernel implicit synchronization. Import display
surfaces at attach and close every context's handles on unref.

- The 592-byte [DRM capset](../runtime/xnuhost/src/gpu3d_amdgpu/uapi.rs)
  uses context type 2 and Mesa `drm_hw.h` with `ENABLE_DRM_AMDGPU`,
  `amdgpu_buffer_size_alignments` and `amdgpu_gpu_info`. Read `DEV_INFO`,
  then `GB_ADDR_CONFIG` via `AMDGPU_INFO_READ_MMR_REG` at `0x263e`.
  A refused read stops initialization because addrlib needs it. Read
  pre-Vega registers only below family 141.
- Derive `address32_hi` from the high VA range as libdrm does. Use
  `pte_fragment_size` and `gart_page_size` for local/remote alignment.
  `AMDGPU_INFO_MEMORY` refusal falls back to `AMDGPU_INFO_VRAM_GTT` and
  usage queries. Record `ext_rev` and `gfx M.N`.
- With `sgpu` or family 147, device `0x73a0` yields `Samsung Xclipse 540 (73a0)`.
  Other ids yield `Samsung Xclipse` on `sgpu` and `Samsung Xclipse (ID)`
  on family 147. Otherwise use `AMD Radeon (ID)`. The name alone cannot
  identify the phone.
- Enumerate instance 0 `available_rings` once in hardware IP order, matching
  `virtio_ring_mapping`. Ring 0 carries context commands. GFX starts at 1,
  then compute and any SDMA rings. Reject devices with no rings.

### Guest memory and command contract

Zero-extend each request to its command size. Write a bounded response from
a private copy, then publish `seqno`. A failing command ends the stream.
[Header layout tests](../runtime/xnuhost/src/gpu3d_amdgpu/layout.c) compare
sizes, offsets and ioctl numbers with Mesa and system libdrm headers.

- Allocate response shared memory first-fit and page-granular in the 8 MiB
  DRM host pool, leaving the first 2 MiB unused. Zero on allocation, write
  heap data once, answer `MAP_BLOB` with the pool offset and `MAP_CACHE_CACHED` and free on
  unref. Guest BOs do not consume the host heaps. Refreshing would cost
  ~5 ioctls per BO.
- `GEM_NEW` records blob id, size, alignment, heap and flags without allocating.
  Require a unique nonzero 32-bit id, zero padding and nonzero size. Cap pending
  entries at 65,536. The following `RESOURCE_CREATE_BLOB` must supply matching
  id and size with `HOST3D_GUEST`. A nonzero id on `HOST3D` returns `EINVAL`.
- [Split guest pages](../runtime/xnuhost/src/gpu3d.rs) at kernel limits,
  at most 64 MiB and 1,024 runs per udmabuf. Import each via
  `PRIME_FD_TO_HANDLE`. With `ram-heap=1` import RAM dma-buf handles once
  per context and map runs. Even VRAM-preferred requests use shared RAM.
- Keep `has_vm_always_valid=0`. Mesa otherwise sets
  `AMDGPU_GEM_CREATE_VM_ALWAYS_VALID` and omits BOs from residency lists.
  Imported memory cannot rely on that per-VM guarantee.
- `BO_VA_OP` maps, unmaps or replaces each covered chunk at
  `va + chunk offset − range offset`. Undo mapped pieces on a partial failure.
  Pass CLEAR, PRT and sparse (`res_id=0`) through once. `SET_METADATA`
  covers every chunk. `BO_QUERY_INFO` uses the original request and metadata,
  since an import exposes only one GTT chunk. A display GUEST blob without
  `GEM_NEW` reports GTT and its actual size.
- `QUERY_INFO` passes `AMDGPU_INFO_*` up to 1 MiB and returns kernel errno
  in `ret`. `CREATE_CTX` supports DESTROY, `RESERVE_VMID` supports UNRESERVE
  and `SET_PSTATE` supports GET/SET. `CS_QUERY_FENCE_STATUS` converts
  relative waits to absolute `WAIT_CS` deadlines. Fence zero is complete.

### Submission and fences

`CS_SUBMIT` accepts at most 128 chunks. Mesa forwards `BO_HANDLES`, `FENCE`,
`DEPENDENCIES` and eight-word `IB` records. Expand the BO list to every chunk
with its priority, counting shared heap handles once. A user fence (`AMDGPU_CHUNK_ID_FENCE`) names the
chunk containing its offset. Guest syncobj chunks stay on the guest.

Create one syncobj per context ring at first submit. `SYNCOBJ_OUT` receives
each fence. Export a sync_file only for new work since the previous fence.
One [amdgpu-fences thread](../runtime/xnuhost/src/gpu3d_amdgpu/fences.rs)
blocks indefinitely in `poll` on each ring's oldest sync_file and an eventfd
for changes. Empty submissions retire behind earlier fences on their ring.
Ring 0 and idle rings retire immediately. There is no host in-fence, host
BO `resource_map` or `export_opaque_handle`.

### Startup self-test

[The startup check](../runtime/xnuhost/src/gpu3d_amdgpu/selftest.rs)
releases all files, mappings and the non-realtime fence worker on return.

1. **Raw ioctls.** Import a sealed memfd udmabuf or heap dma-buf with PRIME.
   Map via GEM_VA. Create a context and BO list. Submit eight GFX PACKET2
   NOPs (`0x80000000`) and allow 1 s for `WAIT_CS`. The fork recorded these
   instructions on A56 on November 13–14.
2. **Renderer.** Use private 8 MiB RAM with a 4 MiB pool in its upper half.
   Check capset, context, shared memory at `0x200000` and `QUERY_INFO DEV_INFO`
   sequence. Map three pages spaced three pages apart as one BO after
   `GEM_NEW` and `CREATE_CTX`. Submit the last chunk's NOP buffer with
   its BO on the GFX ring. Allow 2 s for the virtio retire callback.

The [gpuctl reference](gpu-kernel.md#4-gpuctl-the-check-on-the-phone)
covers the standalone helper. `gpuctl addon FILE [BUILD]` uses the same
plug-in check. A historical Metal-only bundle returned four files and
`oneios-target "iPhone10,3 20F66"`. It rejected `24A446` and Adreno-only input.

<a id="3-guest-mesa-radeonsi-for-darwin-over-the-virtio-amdgpu-context"></a>
## 3. Guest RadeonSI and Darwin virtio

Use `oneios-tool build guest radeon` after [guest setup](build/guest.md#galaxy-a56-guest-mesa).
For the complete build `--with-radeon` adds this lane to `oneios-tool build all`.
The [builder](../tools/oneios-tool/crates/oneios-tool/src/build_guest.rs)
checks bundle targets and required nonempty outputs. Guest build and phone
placement are separate.

### Mesa build

[Guest patches](../userland/metal-amd/patches/mesa/) 0001–0007 apply before
AIR 5001–5002 and the [GL hook](../userland/metal-amd/gl/patches/mesa/5101-oneios-gl-target.patch).
The initial release configuration for `arm64-apple-ios16.5` uses
`-Dgallium-drivers=radeonsi -Damdgpu-virtio=true -Doneios-radeonsi-screen=true`
and `-Dllvm=disabled -Damd-use-llvm=false` without GL, EGL, GBM or Vulkan.
The GL hook later enables GLES2 and adds softpipe.

- **0001/0002** count the new screen toward `with_gfx_compute`, enabling
  NIR and RadeonSI graphics/compute without a conventional frontend.
  ACO emits `SI_SHADER_BINARY_RAW`, so only LLVM requires libelf. Without
  libelf `ac_rtld.c` refuses ELF input.
- **0001/0006** set `HAVE_TSERVER` for standard addrlib headers instead of
  private `addrExtDef.h`. Skip the CLRX disassembler check using `system()`
  on iOS. The Darwin libdrm build keeps VA management and returns `ENODEV`
  for native amdgpu ioctls.
- **0003/0004** add [Darwin vdrm](../userland/metal-amd/patches/mesa/0003-vdrm-darwin-backend.patch)
  and the winsys sync provider. `HAVE_VDRM_DARWIN` selects this backend.
  Linux retains `vdrm_virtgpu.c` and `vdrm_vpipe.c`.
- **0005/0007** implement the screen and [Xclipse compatibility](#screen-failure-and-corrections).
  The current Darwin build enables [persistent ACO and live AIR stage caches](gpu-native.md#radeon-air-shader-reuse-and-persistent-cache).
  The original no-cache build recompiled per process.

Under `out/metal-amd/ios`, `liboneios_radeonsi.dylib` exports only
`oneios_radeonsi_screen_create(char *why, size_t why_size)` with install name
`@loader_path/liboneios_radeonsi.dylib`. `oneios-amdgpu-probe` shares that
driver. `oneios-radeonsi.build.txt` records SDK, target, stubs, linker,
compiler, pins, patch checksums, sizes and CDHashes.

### Screen creation

Darwin's `oneios_drm_open` uses a `/dev/null` descriptor as a device token,
following the Jesvi design. `drmGetVersion` reports `virtio_gpu`.
`drmGetPrimaryDeviceNameFromFd` names one device for per-process connection
reuse. `drmGetDevice2` reports PCI 0000:00:00.0. Compare descriptors by number
on Darwin. Linux opens the first `virtio_gpu` render node.

[Screen initialization](../userland/metal-amd/patches/mesa/0005-oneios-radeonsi-screen.patch)
merges Gallium and RadeonSI options under a lock, opens the driver and closes
its descriptor. The winsys retains a duplicate. Failure returns NULL with a
reason in `why`. Only Linux captures Mesa stderr. Darwin reports the screen
result and `vdrm_darwin_last_error()` or `radeonsi: screen initialization failed`.

### IOKit wire contract

Match `IOAcceleratorES` or `ONEIOS_VDRM_SERVICE`. Open type `0x4149`.
Find the tunnel selector with `{'NTNL', 0xffffffff}`. Send
`{'NTNL', 0x7200 + op}` and a little-endian fixed-size record followed by
any command or capset bytes. The [wire definitions](../userland/metal-amd/patches/mesa/0003-vdrm-darwin-backend.patch)
follow NativeAdreno `627836d`.

| Operation | Records and constraints |
| --- | --- |
| Connect | `GETPARAM` requires ABI 1 and `CREATE_GUEST_HANDLE=1`. `GET_CAPS` uses capset 6. A different context type silently yields no device. `CONTEXT_INIT` requests 64 rings. `DEFAULT_3D` reflects `vgpu-3d`. |
| Response memory | `CREATE_BLOB HOST3D`, MAPPABLE only, 16 KiB, id 0, no context command. `MAP` once. Read replies at `rsp_mem_offset`. |
| BO allocation | `CREATE_BLOB HOST3D_GUEST` with guest handle, requested flags, size, id and trailing `GEM_NEW`. The kernel submits the command first. Use handle and resource id from the reply without `RESOURCE_INFO`. |
| CPU view | One `MAP` per BO through `GEM_CLOSE`. Avoid `munmap` under a live kernel mapping object. Refuse placed maps. |
| User pages | `CREATE_BLOB_USER` accepts 4 KiB-aligned addresses and sizes with nonzero blob id. The winsys has no IOSurface importer calling it. |
| Submit | `EXECBUFFER` carries flags, ring, size and commands. Require ring <64, nonzero four-byte-aligned length ≤65,536. Request FENCE for waits or output syncobjs. |
| Close | Flush buffered commands before `GEM_CLOSE`. Close shared memory and `IOServiceClose`. Free pages only after submissions finish. |

For a GTT BO use CREATE_GUEST_HANDLE and MAPPABLE. A NO_CPU_ACCESS VRAM BO
needs only CREATE_GUEST_HANDLE. The 65,536-byte command limit applies to
blob commands too. `EXECBUFFER` takes no handle list or input fence fd.
The `CS_SUBMIT` command inside it carries its own BO list.

### Guest synchronization and limits

The Darwin provider supports binary syncobjs. Each is unsignaled, signaled
or bound to an output `(ring, fence)` pair. Wait on other rings before submit,
coalescing by ring (maximum 16 outstanding input rings, then `-E2BIG`).
The host orders same-ring work.

- `WAIT_FENCE` blocks in the kernel. Known retirements need no call.
  A fenced ring-0 command completes before `vdrm_host_sync` checks `seqno`.
  `vdrm_bo_wait` covers every ring because the ABI lacks per-BO tracking.
- Missing handles return `-ENOENT`. Unsubmitted waits return `-EINVAL` unless
  waiting for submission (`WAIT_FOR_SUBMIT`) or availability. Wait for a fence on the condition
  variable. Absolute `os_time_get_nano` deadlines expire with `-ETIME`.
  `WAIT_ANY` may finish late because it blocks on the first pending fence.
- No timeline syncobjs, dma-buf sharing, sync files, descriptor import/export
  or modifiers. The DRM shim's PRIME and syncobj calls return `ENOSYS`.
  Unsupported vdrm imports/exports return `ENOTSUP`. VCN code links without
  a video frontend.

**RADV remains a proposal.** The [original assessment](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/a56-gpu.md#L347-L356)
identified the shared `ac_drm_device_initialize(fd, is_virtio)` path.
`drmGetDevices2` currently enumerates no device. RADV would need a render
node token, `vk_drm_syncobj_get_type_from_provider` on the Darwin provider
with emulated timelines, a Darwin Vulkan runtime and `VK_EXT_metal_surface`
WSI. No build or device evidence.

<a id="4-guest-the-air-metal-layer-and-the-a56s-metal-plug-in"></a>
## 4. Metal applications and AIR

[OneiOSRadeonMetalDevice](../userland/metal-amd/plugin/redwoodmetal.m)
opens `libOneiOSRadeonAir.dylib` beside the bundle executable. Its
[`rwa_*` interface](../userland/metal-amd/air/air_metal.h) hides Mesa
headers. `air_bitcode`, `air_module`, `air_to_nir` and `air_intrinsics`
translate AIR bitcode into NIR. [air_metal.c](../userland/metal-amd/air/air_metal.c)
runs pipelines, resources, draws and dispatches on one `pipe_context`.

- 5001 guards `subdir('air')`. 5002 builds `air-metal` after the drivers
  with `-Doneios-air=true` and `-Doneios-air-screen=radeonsi`. Compile
  `oneios_radeonsi_sources`, `_incs` and `_deps` into the AIR library.
  The separate RadeonSI dylib need not ship beside it. The [port notes](../userland/metal-amd/NOTICE)
  cover Mesa 25.0.7 → 26.3-devel and skipping LLVM 22 `MODULE_CODE_GUIDLIST`.
- `rwa_device_open` opens one `pipe_screen` per device, destroyed through
  `screen->destroy`. Mesa owns all buffers, textures and driver fences.
  Only vdrm opens the GPU client. Metal retains the accelerator port for
  `registryID` and logging. A missing library or screen returns `nil`.
- `rm_offered` reads `OneiOSRadeonMetal.clients` **beside** the bundle.
  An exact process name or `*` grants access. Without this file decline
  backboardd, mediaserverd, PosterBoard, AegirPoster and WeatherPoster.
  `oneios-radeon-backboardd=1` affects only that fallback list.
  [Kernel discovery](#53-the-a56s-accelerator) still applies independently.

### Capability limits

Default `oneios-metal-profile=1` advertises Apple1, Apple2 and Common1,
the minimum for MPS. The renderer name adds `(OneiOS)` to Mesa's string.
Wave width uses the smallest subgroup size, minimum 32 (wave32 on RDNA3).
The device advertises 1,024 total threads, dimensions 1024×1024×64,
256-byte linear/IOSurface row alignment and 16 KiB threadgroup memory
despite 64 KiB hardware capacity.

| Area | Behavior |
| --- | --- |
| Buffers | CPU-visible shared allocations. `newBufferWithBytesNoCopy:` mirrors in both directions. `gpuAddress` is zero. |
| Textures | 42 formats, ten types, views, mipmaps and readback. MSAA textures lack resolve, so `supportsSampleCount:` accepts only 1. Buffer textures require unverified fd export via `resource_get_handle`. |
| IOSurface | Upload on seed change. Copy back after GPU render-target use only. Compute and blit writes lack that path. A 720×1560 BGRA drawable costs ~4.5 MB per direction. |
| Compute | Threadgroup and thread dispatch, threadgroup memory, recorded argument buffers. Reject raw CPU or kernel-written argument encodings. |
| Render | Vertex/fragment pipelines, generated vertex stage if omitted, descriptors, blending, depth/stencil, indexed and non-indexed draws, per-attachment load/store and viewport depth range. |
| Blit | Buffer copy/fill, texture copy and mipmap generation. |

Unsupported features return `nil` or a named refusal. These include heaps,
Metal fences, indirect command buffers, function tables, acceleration structures,
mesh, tessellation, tile shading, stage-in, sparse or shared textures,
`newBufferWithIOSurface:`, resource groups and counters. `rwa_gpu_cache_stats`
returns −1 without Panfrost. `_MTLDevice` events and libraries remain unmeasured.
Apple's GL-on-Metal shaders use GLIR, which this layer cannot execute.

<a id="4a-opengl-es-for-coreanimation-oneiosradeongl"></a>
## 4a. OpenGL ES for CoreAnimation with OneiOSRadeonGL

This is an experimental compositor path based on [NegroniGL](../userland/metal-amd/gl/NOTICE),
Jesvi-iOS and ios-spes. The latter reported ~20 FPS on its own device.
See the [20F66 cache analysis](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/a56-gpu.md#L475-L504)
for the original address and symbol comparisons.

### Renderer selection

1. Verify the same add-on contains `addons/OneiOSRadeonGL.bundle/OneiOSRadeonGL`
   and its matching target. The kernel collection must contain
   `oneios-gpu-amd-gl` (A56 `5966e71ce2aa` onward). Only then can xnuhost
   supply `oneios-gpu-amd-gl=1`. [ios16_gl_driver](../runtime/xnuhost/src/config.rs)
   suppresses the CoreImage GL fallback fixup only with this detected bundle
   and the **first** such boot word set to `1`. A manually supplied `1`
   without a bundle keeps the fixup.
2. On 20F66 `CA::WindowServer::EAGLServer::renderer()` (`0x1882e2548`)
   tries `CAMetalContextCreate` (`0x18837b718`, one default-device lookup)
   then `CA::OGL::new_metal_context` (`0x18847efcc`). Keep Metal hidden
   from backboardd while exposing `IOGLESBundleName=OneiOSRadeonGL`.
3. With no Metal device, `enable_ogl` (`0x1dcf3c1b9`) allows GL. The constructor
   (`0x1883d1c6c–0x1883d1c98`) enables it unless `CA_ENABLE_OGL` parses as
   zero. EAGL tries API 3 then 2, sets parameter `0x260` to zero and requires
   API 3 (`0x1882e272c`) for `CA::OGL::GLESContext` (`0x188400a18`).
   Without that context CoreAnimation uses its CPU renderer.

### Process checks and fallback

[ngl_gate](../userland/metal-amd/gl/gl_core.c) runs once per process during
`gldInitializeLibrary`. A closed gate keeps GLEngine's dispatch table,
refuses `gldChoosePixelFormat` and returns nil EAGL contexts.

1. `ONEIOS_GL=0` closes the gate. `ONEIOS_GL=1` overrides file policy only.
   Otherwise fail closed if `OneiOSRadeonGL.bundle/off` exists or cannot
   be checked. An optional `OneiOSRadeonGL.clients` **inside** the bundle
   accepts `*`, `NAME` and `-NAME`. Deny unlisted processes when present.
2. Open RadeonSI first. If unavailable, allow softpipe except in backboardd,
   where CoreAnimation's own CPU renderer is faster. CoreImage on iOS 16
   needs a working EAGL context. `oneios-gl-softpipe=1` extends fallback
   to backboardd, `0` excludes it everywhere. `ONEIOS_GL_SOFTPIPE` takes
   precedence. `ONEIOS_GL_SOFTPIPE_ONLY` skips the RadeonSI attempt.
3. Keep the triangle and IOSurface preflight in backboardd.
   `ONEIOS_GL_PREFLIGHT` can override the per-process default. A failed
   preflight refuses a context.

### Dispatch ABI for 20F66

`EAGLSharegroup initWithAPI:` calls `eagl_init`, then GLEngine
`gliInitializeLibrary` and libGFXShared `gfxInitializeLibrary`. The latter
loads `/System/Library/Extensions/OneiOSRadeonGL.bundle/OneiOSRadeonGL`
from the accelerator's GL key. [Registration](../userland/metal-amd/gl/plugin/gli_table.c)
derives the shared slide from `EAGLGetVersion`. Leave the table untouched
unless **all five words match**, initialization is in progress and the
existing handle is non-null. Repeated registration of the same handle succeeds.

| Symbol | Unslid address | Expected words |
| --- | --- | --- |
| `EAGLGetVersion` | `0x1d315a878` | `b4000060 52800028` |
| `eagl_init + 0x134` | `0x1d315a578` | `f902d2e0` |
| `eagl_init + 0x200` | `0x1d315a644` | `911682b5 f94002a0` |
| `_gli_plugin` | `0x1e27715a0` | Handle in slot 0 |
| `_eagl_initialized` | `0x1e2771644` | Zero |

- `_eagl_gli_names` at `0x1d315b350` has 18 names at 0x20-byte intervals.
  `_gfx_gld_names` at `0x1dab679f0` matches the [129 GLD names](../userland/metal-amd/gl/plugin/gld-names.txt)
  in order. Registration places the bundle handle in `_gli_plugin[0]` before
  the symbol lookup loop (table offsets 8 through `0x98`).
- `gliCreateContextWithShared` fills two 1,036-slot tables. OpenGLES and
  `getMacroContextPrivate` dispatch via `disp[slot](rctx, ...)` to Mesa.
  [Slot generation](../userland/metal-amd/gl/gen-gli.sh) combines the 409
  HackiOS slots (also matching Jesvi) with Mesa `dispatch.h`.
  [GLD generation](../userland/metal-amd/gl/plugin/gen-gld.sh) emits stubs
  and exports. Both use shell and awk.
- `commonInitWithAPI:properties:` kept its page offset from 20H392
  (`0x1d3f513f0` → `0x1d31593f0`), as did drawable storage, present,
  IOSurface and macro-context methods. `attachImage:toCoreSurface:invertedRender:`
  (`0x1d3159c60`) maps the format, then calls the texture import through
  `gliSetInteger` selectors `0x38e` and `0x399`. The 20F66 CAEAGLLayer
  native window layout still needs confirmation.

### Surface lifetime and shader compatibility

[Surface handling](../userland/metal-amd/gl/surface.c) shares one `ngl_surf`
per IOSurface per process across GL contexts. On RadeonSI, refresh changed
seeds at bind and before draws sampling the surface. After a draw or clear,
[the first flush](../userland/metal-amd/gl/view.c) maps for read, waits for
the GPU and writes back before a swap. This includes `glFlush`, `glFinish`,
APPLE waits and present. Invert rows both ways when requested. Release
unreferenced copies after 600 unused flushes or above 128 entries.
Multi-plane video uses a CPU plane copy. Softpipe maps IOSurfaces in place
unless `ONEIOS_GL_SURFACE=copy`. Layer uploads add to the ~4.5 MB writeback
per frame. Whether this beats CPU composition on A56 remains unknown.

- [Shader rewrites](../userland/metal-amd/gl/shaders.c) preserve separate
  per-unit 2D and rectangle bindings, scaling coordinates with a uniform.
  Set rectangle defaults to `GL_LINEAR` and `GL_CLAMP_TO_EDGE`. The 2D mipmap
  default caused black one-level samples. Support BGRA with `GL_RGBA`
  internal format, emulate missing framebuffer fetch and issue a texture
  barrier for self-sampling. Promote lowp/mediump to highp. Log failed source.
- [Draw preparation](../userland/metal-amd/gl/gl_hand.c) supplies a plain
  program using CA arrays and last matrix for unit-0 textured draws without
  a program (wallpaper and clock). `GL_APPLE_fence` uses flush/finish.
- 63 named slots lack Mesa implementations. Log once and return zero for
  missing ES 1 fixed-point/function calls, debug markers,
  `glFramebufferParameteriAPPLE`, `glResolveMultisampleFramebufferAPPLE` and
  `glCopyTextureLevelsAPPLE`. Jesvi's private CA functions (`ca_context + 0x10`)
  for the Home indicator lookup, vibrant/mask matrices, shadow blur, 8×
  downsampling and variable blur remain absent, as do its census and trace
  switches. Missing or plain effects remain a hypothesis.

<a id="5-guest-kernel-the-accelerator-on-an-amdgpu-host"></a>
## 5. Guest kernel accelerator selection

<a id="51-what-the-a56-release-kernel-did-on-an-amdgpu-capset-read-from-the-code-at-39ad96e"></a>
<a id="52-the-fix-which-accelerator-from-the-capset"></a>
### Choose by capset

At [39ad96e](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/a56-gpu.md#L709-L733)
virtio features alone selected the accelerator. This could publish
NativeAdrenoMetal on AMDGPU. Stock 20F66 opened type 1 and received
`0xe00002c7`, leaving backboardd with a device unable to draw.
The common virtgpu methods already forwarded capsets and submitted
the caller's command before blob creation.

[OneiOSGpu.cpp](../kernel/patches/oneios-hosted/gpu/OneiOSGpu.cpp)
enters state 3 with VIRGL, RESOURCE_BLOB, CONTEXT_INIT and CREATE_GUEST_HANDLE.
Before launchd it reads `GET_CAPSET_INFO` by index then `GET_CAPSET` 6.
The fifth word supplies `oneios_gpu3d_context_type`. MSM produces no capset
log. [OneiOSGpuChoice.h](../kernel/patches/oneios-hosted/gpu/OneiOSGpuChoice.h)
selects at most one accelerator.

| Host state | `oneios-gpu-amd` | Publication |
| --- | --- | --- |
| 3D, type 2 AMDGPU | `1` | Radeon, even with `oneios-gpu-metal=0` |
| No 3D, unread, MSM or another type | `1` | None |
| 3D, known type other than MSM | Absent or `0` | None regardless of Metal override |
| Type 1 MSM or 0 unread | Absent or `0` | Adreno in state 3 by default. `oneios-gpu-metal` or legacy `droidvm-gpu-metal` overrides. |

The 20F66 image's `oneios-gpu-metal=0` prevents the old Adreno publication.
It can stay in place. `vgpu-selftest=1` queries `ACCEL_WORKING` on AMDGPU
or `GET_PARAM(GPU_ID)` on MSM. Other types stop at stage 3. The generic
`oneios-adreno-selftest=1` checks a `0x4149` open and ABI version.
No KGSL hardware attaches on Xclipse.

<a id="53-the-a56s-accelerator"></a>
### Driver, client and process policy

[OneiOSAdreno.cpp](../kernel/patches/oneios-hosted/gpu/OneiOSAdreno.cpp)
uses the existing `AGXAccelerator → IOGPU → IOAcceleratorES` and
`AGXDeviceUserClient → IOGPUDeviceUserClient` class chains. These match
the 24A446 collection and sandbox profiles. Metal looks up `IOAcceleratorES`,
loads the named extension bundle and calls `initWithAcceleratorPort:`
on its named class.

| Key | Radeon value |
| --- | --- |
| `MetalPluginName` | `OneiOSRadeonMetal` |
| `MetalPluginClassName` | `OneiOSRadeonMetalDevice` |
| `OneiOSDrmContext` | `amdgpu` |
| `IOGLESBundleName` | `OneiOSRadeonGL` with GL enabled, otherwise `AppleMetalGLRenderer` |
| `NativeSandboxGrantProcess` | Client grant list |

- Each `0x4149` open creates one DRM context. Progress markers `0x4147xxxx`
  with nonzero low word generate `oneios-gpu-text` without a connection.
  Refuse every other open with `kIOReturnUnsupported` including `0x4147`
  GPU core, `0x4148` display handoff and type 1. Log the first 16 refusals
  per boot. `NativeAdrenoGpu` still publishes to enable the client. Its own
  `0x4147` opens remain not ready.
- Hosted 0033 uses `droidvm-gpu-clients` (default `*`) for the service grant
  and client MACF check. Other names depend on sandbox policy. A refused
  `0x4149` filter or MACF lookup gets the `NativeSandboxGrant` message filter.
  Actual ungranted 20F66 access remains unverified. `oneios-gpu-plugin-clients`
  overrides only the plug-in list.
- [Staged edits](../tools/oneios-tool/crates/oneios-kernel/src/staged/gpu.rs)
  carry capset id in `CTX_CREATE.context_init` bits 0–7. Mask it with
  `0xff`. Ignore the [role and QoS hints](gpu-host.md#queue-ownership-and-hints)
  in bits 8–23 and `SUBMIT_3D` padding on this renderer.
- [0108](../kernel/patches/oneios-hosted/0108-a56-gpu-plugin.patch) adapts
  0039's clients filename to the selected plug-in, logs Radeon plist visibility
  through 0031's union and includes `OneiOSRadeon*` in dyld diagnostics.
  On 20F66 the old union check can stop at stage 3 (mounted) because
  `NativeAdrenoMetal.bundle` and sealed `AGXMetalG18P.bundle` are absent.
  Check the Radeon plist separately.

**Discovery filter.** `oneios-gpu-amd-cpu` uses [`ONEIOS_GPU_AMD_CPU_DEFAULT`](../kernel/patches/oneios-hosted/gpu/OneiOSGpuChoice.h) for backboardd,
SpringBoard, mediaserverd, PosterBoard, CollectionsPoster, WeatherPoster,
SBRendererService and MobileSlideShow. Comma-separated names replace this
list. `X*` matches prefixes, `*` matches all and an empty list matches none.
Long names also match truncated aliases of at least 15 characters.

For listed processes all three `copyProperty` overloads and
`serializeProperties` hide `MetalPluginName`, `MetalPluginClassName`,
`IOGLESMetalBundleName` and `IOGLESDefaultUseMetal` without changing the
registry. Hide `IOGLESBundleName` too unless `oneios-gpu-amd-gl=1`.
With GL enabled, even listed clients can discover OneiOSRadeonGL.
Adreno keeps `AppleMetalGLRenderer`.

<a id="54-tests"></a>
### Kernel test record

[Choice tests](../kernel/patches/oneios-hosted/gpu/tests/test_choice.c)
under ASan/UBSan cover state, capset and switch combinations against old
MSM behavior, process matching, hidden properties and open types. Golden
tests checked `GPU`, `GPU3D` and `ACCELERATOR` edits on synthetic sources.
`the_gpu_edits_fit_the_pinned_sources` required unique anchors on the three
pinned C++ files.

The [November 24 prelinks](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/a56-gpu.md#L846-L862)
used XNU 12377.121.6 for 24A446. Main `b14aa6445129` (192 patches,
`kernel.kc` `f090804d…`) and release branch `f8def7dad866` passed audits.
The latter remained unpublished. The 183-patch release replay accepted 0108.
`0888d97` added 0108 and 0109 over `16bd44f9d737` for `181d8bf2d60a`
(Metal only). The later GL kernel changed this requirement.

## 6. Safety, switches, and what is left

For a boot, use the [existing installation procedure](../CLAUDE.md#existing-phone-installations).
Check current settings before interpreting a fallback. No GPU choice changes
the return path to One UI.

- `gpu=2d` restores the CPU layout. `oneios-gpu-amd=0` suppresses the Radeon
  accelerator without changing the host selection. `oneios-gpu-amd-gl=0`
  keeps CPU composition and the CoreImage fixup while allowing app Metal.
  Prefer the [mutable session configuration](build/phone.md) for an approved
  settings change. Preserve previous values.
- Keep known-good matching bundles, kernel, sidecar, trust data and manifest
  together. For an authorized rollback use the corresponding **Restore**
  operation. A corrupt or mismatched sidecar warrants investigating the
  receipt and hashes before attempting another boot.

<a id="what-an-a56-user-does-2026-11-25-no-computer-no-new-image"></a>
### Placement during an explicitly requested update

[Package assembly](../tools/oneios-tool/crates/oneios-tool/src/build_package.rs)
takes `METAL_AMD_DIR` and can require it with `REQUIRE_METAL_AMD=1`.
Inspect `runtime.json` for `metal_a56` and `lib/guest/` for both bundles,
matching targets, build records and notices. A runtime version alone cannot
identify the installed guest code.

1. **Existing 20F66 set.** The [OneOS integration at 99a7b0e](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/a56-gpu.md#L919-L941)
   used **Get the runtime**, then **Update the kernel → Activate**.
   After kernel activation it checked the staged tool against `runtime.sha256`
   and used `oneios-tool image a56-gpu-place --stage STAGE --out DIR` with
   an empty output directory. [Placement](../tools/oneios-tool/crates/oneios-imagebuild/src/a56gpu.rs)
   reads the set, checks exact device and build against the runtime target,
   packs the bundles and merges CDHashes into trust. The tool writes only
   the output directory.
2. **Check the receipt.** The root script checks the final record below
   against all three files. Require NGPUADD2 ≤64 MiB and manifest entries
   for the new kernel and trust file. It moves in `image/kernel.kc.gpuaddon`,
   `image/overlay/userland/owner-trust.json` and `image/manifest.json`,
   then refreshes `image.sha256` and `image.ids`. The receipt includes
   `a56 gpu: placed:` and `@@RESULT a56-gpu placed`.
3. **Skipped or failed placement.** `@@A56GPU none:` means no applicable
   bundles, including a different target. `@@A56GPU error:` exits 1.
   The [original script](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/a56-gpu.md#L973-L985)
   left the newly activated kernel and previous add-on/trust in place
   on failure or old tools. Check `@@RESULT a56-gpu` for `none` or `skipped`.
   Without a usable plug-in expect 2D. `kernel.prev/` and `gpu.kept` preserved
   the previous state for Restore. Refresh ids for every restored file to
   avoid `kernel.kc changed since it was staged`.

```text
@@A56GPU placed: kernel.kc.gpuaddon SHA BYTES; owner-trust.json SHA; manifest.json SHA
```

For a separately requested **new** image, [image assembly](../tools/oneios-tool/crates/oneios-imagebuild/src/lib.rs)
runs `place_listed` before verification and `write_sidecar` after it.
The sidecar belongs in the stage lists only. Adding it earlier caused
`not in the manifest: kernel.kc.gpuaddon` ([#87](https://github.com/akshaynexus/OneiOS/issues/87)).
`make_image_places_the_sidecar_after_the_verify` checks the order.

<a id="55-the-lines-that-prove-it-on-an-a56"></a>
### Read an existing session

Use `oneios-tool log summary LOG`, `oneios-tool log gpu LOG` and the saved
log itself. For authorized log collection see [phone logs](build/phone.md).
Hosted 0039 truncates `oneios-gpu-text` rows to 63 characters.
Check `com.oneios.radeonmetal` and `com.oneios.radeongl` in the iOS log
for full messages. Per process [Metal](../userland/metal-amd/plugin/m2m.h)
forwards up to 12 error/fatal rows, 10 device rows and the first two
successful pipeline records. [GL](../userland/metal-amd/gl/log.c) forwards
up to 12 errors and the first three informational or warning rows per category
for GATE, SCR, CTX, VIEW and GLI. Identify the first missing stage in the
same process.

1. **Host.** Match `host: galaxy-a56` and the sidecar size. Expect three
   `gpu: self-test: PASS raw:` and three `gpu: self-test: PASS renderer:`
   lines for [the startup steps](#startup-self-test). The self-test renderer
   has a 4 MiB pool, the session 8 MiB. `gpu: 3D on amdgpu` reports the target
   and reads back `oneios-gpu-amd=1` or says
   `the command line's oneios-gpu-amd= is kept`.
2. **GL selection.** `gpu: OpenGL ES: the gpuaddon's OneiOSRadeonGL`
   (three files), `oneios-gpu-amd-gl=1: CoreAnimation composites on it`
   and `ios16: CoreImage's GL fallback fixup left out` describe selection.
   The first frame still needs verification.
3. **Kernel.** Look for `oneios-gpu: DRM capset` with `context type 2 (AMDGPU)`,
   `oneios-gpu-amd: the A56 accelerator: AGXAccelerator`,
   `droidvm-gpu: Metal accelerator stage 5 status 0` and
   `oneios-gpu-addon:` reporting the Radeon plist `visible (0)`.
4. **Client.** Check `oneios-gpu-plugin: NAME[N] code signature of OneiOSRadeonMetal: error 0`
   for Metal. Match `oneios-gpu-open: NAME[N] AGXAccelerator type 0x4149 -> 0x0`,
   `DRM context 16 on capset 6` and `gpu: context N xnu:NAME: amdgpu`.
   `vdrm-darwin: connected:` must report ABI 1, capset 6, type 2 and the
   response offset. Context numbers and selectors can vary.
5. **Screen.** On Xclipse expect `oneios-radeonsi: screen "Samsung Xclipse 540 (73a0)`
   with `radeonsi, phoenix, ACO, DRM 3.49` and `compute 1`. For app Metal
   follow `RM I DEV offered:`, `OneiOSRadeonMetal`, `compiler library from`,
   `screen` and `RM I PSO compute pipeline made:` or `pipeline 1:`.
6. **Compositor.** For backboardd check `MetalPluginName hidden` and
   `OpenGL ES OneiOSRadeonGL seen`. Require `RG I SCR screen` naming the GPU,
   `RG I GATE preflight PASS` for triangle and IOSurface,
   `RG I GATE open for backboardd`, `RG I GLI GLI table installed`,
   `RG I CTX GLES 3 context` and `RG I GLI first frame drawn` with writebacks.
7. **Sustained display.** Compare visible output and `display: 10 s:` with a
   comparable 2D run. `gpu: 10 s host: amdgpu fences` reports counts and
   mean/max µs for retirement, submissions and blob creation, plus udmabufs.
   At frame 600 and multiples of 3,600, `GLI … frames` reports presents/s
   since the first and surface, upload and writeback counts and MB.

### Recognize refusals

| Signature | Interpretation |
| --- | --- |
| `gpu: 2D only:` or `gpu: no 3D:` | Check for missing sidecar, missing plug-in, wrong build or `gpu: self-test: FAIL at STEP: WHY`. `gpu: amdgpu:` logs the first 64 errors, then every thousandth. |
| `gpu: OpenGL ES: the kernel does not read oneios-gpu-amd-gl` | Metal only. CPU composition keeps the CoreImage fixup. |
| `oneios-adreno: no Metal accelerator: the host's DRM context type is 2` | AMD publication was off. `oneios-gpu-amd: no Metal accelerator:` instead gives the incompatible GPU state and context type. |
| `not there: Metal finds no plug-in` or `open type 0x1 refused` | Check mounted bundle and client type against [publication rules](#52-the-fix-which-accelerator-from-the-capset). |
| `RM I DEV declined:` | Check process policy. `RM E DEV` with `no compiler library` or `no GPU screen` declines the device after selection. |
| `RG E GATE closed for backboardd` | EAGL contexts stay nil. `RG E GLI GLI register: OpenGLES is not 20F66's` identifies an ABI mismatch. |
| `RG E SCR no radeonsi:` or `RG E SHDR shader N compile failed` | Check the screen reason and softpipe policy, or the shader log and source. Older builds said `no radeonsi screen`. |

[Host examples](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/a56-gpu.md#L173-L200), [kernel refusals](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/a56-gpu.md#L864-L889),
[Metal rows](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/a56-gpu.md#L433-L447) and [GL rows](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/a56-gpu.md#L666-L694) illustrate expected
signatures. These are reference examples, including unconfirmed renderer names.

When interpreting [guest tool output](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/a56-gpu.md#L288-L335), `oneios-amdgpu-probe`
returns the failure count. `PASS device` and `PASS facts` cover DRM, VA,
rings, shader engines and CUs. Check a 4,096-byte GTT BO's CPU view and VA,
`PASS submit: GFX NOP IB of 8 dwords, host seqno 1`, signaled fence with
expired host sequence and `PASS reset: none`. With `--screen` expect caps,
context and fenced readback of 65,536 bytes of `0x5a0e1a56` and a 64×64
RGBA8 texture of `0xff0e1a56` before `PASS: 0 failed`. `oneios-gl-probe`
reports `triangle PASS; IOSurface PASS (copied)` separately.

<a id="state-at-the-hand-off-of-2026-11-25"></a>
### November 24–25, 2026 host and package results

The [original renderer checks](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/a56-gpu.md#L154-L171) used 21 stand-in tests plus
header comparisons and real `/dev/udmabuf` (1,100 pages split across chunks).
They covered layout, heap reuse, malformed input, rollback, VA and fence
ordering, timeout, failed import, plug-in selection and 2D fallback.

- [Mesa and fake IOKit](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/a56-gpu.md#L299-L312) passed patches 0001–0006 on `cecc0e9`,
  Linux linking and 51/51 Darwin vdrm checks. Selector 5, DRM 3.61.0,
  context 16 and shmem handle 1 with responses at 256 were fixture values.
  Compute on ring 2 waited for GFX on ring 1.
- [AIR on softpipe](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/a56-gpu.md#L388-L400) passed 8/8 with four Jesvi fixtures and
  OneiOS's `tid_store.ll`. `phiconst.ll` kept the phi constant. Sixteen
  threads wrote `tid * 3 + 5` at width 32. `fragpos.ll` returned
  `0.5 0.5 0 1` at (0,0) in RGBA32Float. `argbuf_set.ll` and
  `argbuf_direct.ll` passed 20 checks including five invalid encodings.
  IOSurface and no-screen refusals passed.
- [GL on softpipe](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/a56-gpu.md#L628-L650) passed 22/22 in place, 23/23 copied and
  the no-screen case. It accepted 20F66, refused 20H392 and checked both
  dispatch tables, pixel format `0x225dd`, inversion, seed refresh,
  programless draws, two drawables and all lock releases.
  `ONEIOS_GL_ERRORS=1` reported no errors.

[Darwin builds](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/a56-gpu.md#L216-L227) used xtool SDK 26.5, clang 23, ld64-956.6,
arm64 minimum 16.5, 4 KiB signature pages and 20F66 stubs.
The table records bound imports in component order.

| Artifact | Bytes and imports |
| --- | --- |
| Standalone RadeonSI / AMD tool | 17,368,448 / 17,405,216 bytes, 205 / 206 imports from libSystem, libc++, libz and IOKit |
| [Metal / AIR](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/a56-gpu.md#L449-L455) | Softpipe 171 / 149 imports with Metal 306.6.4 and five files. Integrated 175 / 206, AIR 16,912,464 bytes |
| [GL bundle](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/a56-gpu.md#L612-L626) | Softpipe 14,093,408 bytes, 220 imports, chained fixups without `dyld_stub_binder`. Integrated 20,197,168 bytes, 265 imports. GL tool 50,368 bytes |

GL exported 151 symbols (129 GLD, two others, 18 GLI, `gliTerminateLibrary`
and `oneios_gl_probe`). One eight-file sidecar measured 8,819,328 bytes.
The [separate receipt example](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/a56-gpu.md#L944-L946) showed 8,819,312 bytes.

[Integration through 20f92c2](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/a56-gpu.md#L987-L1014) passed host tests including
package 31/31, a56gpu 5, xnuhost 133 and OneOS 742. Placement, receipt parsing
and `gpuctl addon` passed end to end on the host. The root script ran under
Bash and BusyBox ash. Phone mksh remained untested. v0.1.26 included both
bundles, app 0.5.90 (`99a7b0e`) and kernel `5966e71ce2aa` with SHA-256
`e64762251fb8c00a291b6295a4c13d18ee3ae817590482dc1e996350fc365a18`.

<a id="7-issue-98-first-real-a56-sm-a566e-boot-failure-and-fixes-2026-11-29"></a>
## 7. SM-A566E results and fixes from issue #98

On November 29, 2026, [MRDinar's report](https://github.com/akshaynexus/OneiOS/issues/98)
on v0.1.50 and 20F66 confirmed both startup self-tests on `/dev/dri/renderD128`.
The [recorded values](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/a56-gpu.md#L1020-L1035) distinguish the real Xclipse 540
from the fixtures.

| Field | SM-A566E |
| --- | --- |
| Driver | amdgpu 3.49.0, device `0x73a0`, rev `0x00`, family 147 |
| GPU VA | `0x8000000–0x800000000000`, high `0xffff800000000000–0xfffffffff8000000` |
| `GB_ADDR_CONFIG` | `0x00000142`, four pipes, 256-byte interleave, two packers |
| Hardware rings | Four GFX, three compute, zero SDMA |

Both backboardd (GL) and chronod (Metal) connected to vdrm. Each completed
11 ring-0 `QUERY_INFO` fences before `oneios-radeonsi: radeonsi: no screen`.
Mesa stderr went to `/dev/null`, leaving no `amdgpu:` lines in the iOS log.
The stub `OneiOSRadeon(noGPUscreen)` caused five chronod `SIGABRT` crashes
with `RM E RES a buffer of 36 bytes needs the GPU screen`.

### Screen failure and corrections

[PR #106](https://github.com/akshaynexus/OneiOS/pull/106) addressed multiple
screen initialization failures. [Mesa 0007](../userland/metal-amd/patches/mesa/0007-amdgpu-xclipse540.patch)
accounts for Samsung's Android 15 kernel interfaces.

- Allow DRM 3.49 over virtio. Native amdgpu still requires 3.54.
  On virtio below 3.54 or with Xclipse, tolerate refused ME, MEC and PFP
  firmware queries. Both guest and host have the VRAM/GTT fallback.
  The [A55 report](../profiles/host-galaxy-a55-s5e8845.toml) lists **3.42.0**
  for Xclipse 530 with the same device id. The host passes the version
  through the [capset](../runtime/xnuhost/src/gpu3d_amdgpu.rs). If the guest
  sees 3.42 it falls below this screen check, even after a host self-test
  pass. Verify the actual `vdrm-darwin: connected:` version in the log.
- Map `FAMILY_XCLIPSE=0x93` with GFX 11.x to `CHIP_PHOENIX`. Accept 11.4
  as GFX11 and retain specific 11.5 and 11.7 paths. A missing major (0)
  defaults to GFX11. GFX 10 maps to `CHIP_REMBRANDT`, using GFX10_3 except
  for 10.1 (GFX10). Pass PHX or RMB to addrlib with revision 1 when zero.
- Guard zero `gl2c_cache_size`, `mall_size`, `num_shader_engines` and
  `cu_bitmap` when computing L2, CU and shader engine counts. Use at least
  one engine and array. If no CUs appear, use `cu_ao_mask` or mask the
  active count clamped to 1–32. The GFX11 small-cache attribute ring
  fallback starts at 256 KiB minimum.
  Align to 64 KiB per shader engine and cap at 16 MiB total.
- Decline Metal with `nil` if AIR or the screen fails. Check for absence of
  the chronod abort separately from successful screen creation.

**Darwin no longer redirects stderr.** On December 8, backboardd on an
A55 exited 4 ms after `GATE`. Its sandbox denied `dup2` (syscall 90),
causing `SIGKILL`, `OS_REASON_SANDBOX` 25, code `0xdd`. The
[earlier FILE pointer workaround](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/a56-gpu.md#L1055-L1061) is obsolete.
[The backport from elecbrsh](https://github.com/akshaynexus/OneiOS/commit/67cdfd6e9)
and [A57 candidate notes](xclipse-test-candidate.md) explain the change.
Do not expect private Mesa stderr lines on Darwin.

### Validation limits

The [November 29 host results](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/a56-gpu.md#L1066-L1072) cover renderer
`galaxy_a56_xclipse_540_probe_capset_memory_fallback_and_selftest`, layout,
patches 0001–0007 and 5001–5002, Linux and the 51 vdrm checks.
[Screen tests](../userland/metal-amd/tests/radeonsi_screen_test.c) exercise
the actual winsys, addrlib and ACO over simulated IOKit with GFX 11.0,
zero SDMA/cache and refused queries, plus GFX 11.4 with two shader engines.
The current tests expect `radeonsi: screen initialization failed` in `why`
and `os_log` for DRM 3.40 and family 999.

These results leave the A56 black screen unresolved. Check actual bundle
versions, screen creation, cached GTT coherence, ACO and CoreAnimation
shaders, CAEAGLLayer windows, sandbox access, copy costs, touch and return
separately in device evidence.

The historical 550-byte command line also produced
`wifi: no room in the boot arguments for owner-hide-vmm=wifip2pd` and
`camera: no room in the boot arguments for owner-hide-vmm=cameracaptured`.
This is independent of rendering. The [current loader](../runtime/loader/src/boot.rs)
supports 4,096 bytes with patch 0130's `_oneios_boot_line_length` marker,
otherwise 1,024 bytes or the legacy 608-byte layout.
