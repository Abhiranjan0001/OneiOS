# Hosted Metal2Vulkan RT bridge

<a id="the-metal-bridge-on-metal2vulkan-rt-port-in-progress"></a>

RT is an explicit [hosted guest backend](../README.md). The default hosted
Adreno build uses [NativeMetalV2](../nativemetal/README.md). Native iKernel
has a [separate GPU host](../../../docs/gpu-native.md). Check the
[installed plug-in](../../../docs/gpu-kernel.md#add-on-selection-and-trust)
before assigning a failure to RT. Keep the engine, image and user data on
a requested boot. Get owner approval for any capability removal or downgrade.

## Build and check RT

With [guest build dependencies](../../../docs/build/guest.md) and pinned
[references](../../../docs/references.md), choose the operation below from
the repository root. Give `--work` a dedicated directory. The source
action resets and cleans its `src` checkout. Other actions restage if the
pin or patch identity changes. Keep edits in [patches](patches/) or
[bridge](bridge/), outside the disposable tree.

| Task | Command after `oneios-tool build guest` |
| --- | --- |
| Restage RT | `metal-rt source` |
| Build host check binaries | `metal-rt check` |
| Run runtime library, compressed-usage and render-constant tests | `metal-rt test` |
| Build only the iOS archive | `metal-rt ios --out OUT.a` |
| Build the full plug-in and add-on | `metal --metal-rt --build 24B156` |

[Build code](../../../tools/oneios-tool/crates/oneios-tool/src/build_metal.rs)
pins [steelbrain/metal2vulkan d8735b75](https://github.com/steelbrain/metal2vulkan/commit/d8735b75f08b42544c610bf86999dafd00c3c54d).
It replays 73 numbered top-level patches (0001–0039, 0043–0076) individually in
name order and hashes pin plus patch bytes into `.oneios-rt-id`. `patches/mesa` belongs
to [Turnip](../../../docs/gpu-metal.md#hosted-turnip-patch-order).
`JOBS=N` bounds standalone work. A full build splits the job budget
between Turnip and the iOS bridge. Normal guest builds skip tests.

`check` assembles three AIR fixtures with `llvm-as` and builds both
programs in `out/m2v-rt/target/release`. Run them separately against a
trusted Vulkan driver. Only real GPU execution checks pixels. For
`test` the Flocon regression requires both `llvm-as` and `spirv-val`.
`ios` targets `arm64e-apple-ios`, deployment 27.0 with std and panic
unwind. The complete RT plug-in links the archive through the staged
`build/adreno-metal-bridge/ios27` directory, appends [RtSwitches.inc](RtSwitches.inc)
and writes `out/guest-24B156-rt` for that profile.

<a id="milestone-2-no-vulkan-loader-on-ios-done-tested-on-the-laptop"></a>
### Driver requirements

[driver.rs](bridge/src/driver.rs) keeps the driver open for process life.
iOS lacks a Khronos loader. Both upstream constructors require one, even
with `VK_LUNARG_direct_driver_loading`. Patch 0001 passes
`vk_icdGetInstanceProcAddr` or `vkGetInstanceProcAddr` to
`Instance::from_driver` and negotiates ICD interface 7 where available.
Turnip exports both, ANV only the first. Patch 0002 makes `VK_KHR_surface`
and `VK_KHR_swapchain` optional. Turnip built for `platforms=macos` lacks
the Wayland/XCB/Xlib/display WSI paths. The frontend handles scanout.

- Require Vulkan 1.3 and the patched runtime floor. 0022 makes calibrated
  timestamps optional (both time domains must calibrate, else monotonic
  completion spans) along with 8/16-bit storage-buffer access for Adreno
  610/6xx. Shared memory needs host-visible, coherent, cached memory.
  The Darwin driver reads `has_cached_coherent` from drm2kgsl.
- Identify Turnip by `MESA_TURNIP` driver ID or `Turnip` prefix. A830 can
  report `Adreno (TM) 830 (raytracing disabled)`. Name-only checks missed
  in-place imports in zm118–122 (`GK ob 27/59M ... co 27`, `GO host ... u1`).
- Without `VK_EXT_device_generated_commands` the tested Turnip refuses
  Metal indirect command buffers (`IndirectCommandsKind::Extension`).
  WebGPU render bundles may need them. Legacy used a host step.
- 0004 sets Apple submit/complete threads user-interactive, others
  user-initiated. 0006 accepts `METAL2VULKAN_QUEUE_PRIORITY`, retrying at
  default on `NOT_PERMITTED` (ANV, unlike the Turnip shim).
  `oneios-queue-priority=0` selects default. Keep the frontend encode
  thread user-interactive. Fixed `SCHED_RR` 54 hit XNU's 1 s spin fail-safe.
  The old `/private/var/ngpu/debug/encode-priority` override is diagnostic.

## Process memory budgets

[RtSwitches.inc](RtSwitches.inc) applies defaults before the device opens,
preserving explicit environment values. `/private/var/ngpu/debug/block-mib`
takes precedence over a profile block size. The four middle columns are
`METAL2VULKAN_BLOCK_MIB`, `METAL2VULKAN_FREE_RESERVE_MS`,
`METAL2VULKAN_IDLE_MS` and `METAL2VULKAN_IDLE_MAX_MIB`. The last gives Turnip large/small BO budgets.

| Process | Block MiB | Reserve ms | Surplus ms | Cap MiB/class | BO MiB |
| --- | ---: | ---: | ---: | ---: | ---: |
| backboardd | 16 | 0 (warm) | 2,000 | 96 | 48/12 |
| SpringBoard | 8 | 15,000 | 15,000 | 32 | 16/8 |
| iconservicesagent | 2 | 300 | 100 | 4 | 4/2 |
| `WidgetRenderer*` | 4 | 5,000 | 5,000 | 16 | 16/8 |
| `*WebKit.GPU*` | 16 | 5,000 | 3,000 | 48 | 32/8 |
| MobileSafari | 4 | 2,000 | 2,000 | 16 | 16/8 |
| `*Poster*` | 4 | 500 | 200 | 4 | 8/4 |
| Other clients | 4 | 1,000 | 250 | 16 | 16/8 |

`oneios-bb-block-mib` clamps to 1–64. `oneios-bb-reserve-ms` must be
positive. `oneios-bb-idle-ms` clamps positive values to 50–60,000.
`oneios-bb-idle-max-mib` accepts 0–2,048 (0 unlimited).
`oneios-bb-bo-cache-mb` clamps to 4–128 and sets the small budget to
one sixth, clamped to 2–16. Check `OneiOS rt switches:`, [BO trim and report timing](../../../docs/gpu-kernel.md#turnip-and-metal2vulkan-retention)
and [gallery and WebKit evidence](../../../docs/gpu-metal.md#s24-ultra-evidence-december-6).

- 0019 `Footprint` with positive reserve age skips eager `stock`/`ahead`.
  Free the last idle reserve, empty `Places` block and staging region
  after expiry. Allocate staging lazily at min(block, 16 MiB). 0026 ages
  surplus and long allocations separately. 0033 frees the oldest excess
  as soon as its GPU wait retires, before age expiry. This bounds the
  35–37 idle blocks (550–580 MiB) seen in Batch 12. WebKit.GPU's 4–16 MiB
  tiles caused 145–187 dedicated allocations per 10 s at 2.3–3.7 ms each
  with a 4 MiB block.
- `watchIdleMemory` retains its ARC timer (`19713f13`). Every 2 s
  `nmb_device_trim_memory(device, 2000)` uses per-slab `empty_since` and
  trims idle heaps. Zero requests immediate pressure trim. RT has no
  legacy spare image blocks. `oneios-idle-spares` and `oneios-pool-cut`
  only affect `624bab3`.
- [Census](bridge/src/abi/device.rs) returns 16, 17, 21 or 24 words.
  In `GM`, `p` shows private units and total allocation bytes, `u` sums
  shared placed, private takes and texture blocks once, `e` counts idle
  bytes in block units and `d` shows standalone texture bytes with count
  zero. Since 0048, `s` counts converted images and bytes. Words 9–11
  report imports, bytes and shadows, 12–15 the `RP` counters (0008).
  Extensions track textures, distinct surfaces, images, frees, held
  handles and ring release/rebuild/reuse. `CP`, placement sites and
  `m2v_pool_report` return no records on RT.

Device settings can narrow these budgets. For example, the [Mi A3
profile](../../../runtime/xnuhost/src/config.rs) outside 2D requests `nocb,noconform`,
4 MiB blocks, 5 s reserve and a 16 MiB large BO cache for backboardd.

<a id="milestone-3-the-bridge-on-rt-tested-on-the-laptop-in-the-rt-add-on-since-milestone-5"></a>
## Bridge ABI and limits

The original `nm` comparison matched all 184 symbols in NativeMetal
`b0d6a07`'s `NativeMetalBridge.h` and `NativeMetalObjects.h`. New weak
barrier and swizzle exports extend that ABI. See the [port record](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/userland/metal/rt/README.md#L431-L479)
for the exact test environment and the [frontend](../../../docs/gpu-metal.md#turnip-frontend-and-caches)
for caller-side fixes.

- [Device](bridge/src/abi/device.rs) reports Apple1–3 and Common1–2.
  Use Vulkan limits for compute threadgroup memory and large MRT (>4
  color and output attachments). Fixed answers include eight GPU cores,
  vertex amplification 4 and framebuffer storage 512 bits. Compute
  compressed writes, conditional load/store, lossy compression and
  Float16 BCubic are false. Cubic clamps to linear. Advertising it before
  `Gap::CubicSampler` produced 18 refusals and 15 iconservicesagent crashes.
- [Indices](bridge/src/indices.rs) grants Set 1 indices 1–16,383 for
  textures and 1–2,559 for samplers. Allocate constexpr samplers atomically
  per state. Never cache zero on exhaustion. `RetireGate` withholds indices,
  small slots and heap ranges until every previously created command buffer
  retires or is released uncommitted.
- [Memory](bridge/src/abi/memory.rs) gives buffers over 32 KiB a block.
  Smaller allocations use 256 KiB slabs of power-of-two slots, 256 B–32 KiB,
  avoiding one 64 KiB granule per buffer. Automatic heaps place first-fit
  in one block and round texture sizes to alignment. 0051 allows Shared
  heap textures unless `METAL2VULKAN_SHARED_HEAP_TEXTURES=0`.
- No-copy imports round the mapped window outward to 4,096 bytes within
  the original OS pages (4 or 16 KiB). Preserve the exact buffer offset
  and length. Reject null, zero and overflow. Keep pages mapped until the
  deallocator runs at release. [Commands](bridge/src/abi/command.rs)
  track `MemoryKey` by root across views, host address overlap and block
  ranges including heap and depth/stencil resolves. Preserve `SAMPLE`
  alongside `READ` and `WRITE` in `useResource:`.
- [Textures](bridge/src/abi/texture.rs) retain options, rotation,
  framebuffer-only, drawable and purgeable state. Memoryless uses Private
  storage. `METAL2VULKAN_MEMORYLESS_SHARED=1` allows matching descriptors
  on one device to share backing lanes. `MTLBufferLayoutStrideDynamic`
  maps `u64::MAX` to `None`. Pass `depth_plane` for 3D color attachments.
- [Shader ABI](bridge/src/abi/shader.rs) writes eight bytes per argument
  via `ArgumentBufferLayout`, returns JSON reflection and creates pipeline
  states on binary-archive additions. Serialized archives are empty.
  Pipeline IDs are zero. See `nmb_last_error` for sparse heaps, patch draws
  with control-point indices, tessellation scale other than 1, unsupported
  `RowLinearPVRTC` and [format limits](#surface-formats-and-views).

`RtSwitches.inc` sets `CAEnableIOSurfaceCompression=false` before
`CADeviceUseCompression` caches preferences, plus
`CAEnableFramebufferCompression=false` in backboardd. It avoids redundant
writes. Debug options alone missed the once-only preference, especially
with a volatile home such as `/var/empty`. It sets matching
`CA_DISABLE_*` options containing COMPRESS or LOSSY to 1 by environment
and QuartzCore option APIs, preserving explicit zeroes. These include
`CA_DISABLE_LOSSY_TEXTURES`, `CA_DISABLE_COMPRESSED_CG_IMAGES` and
`CA_DISABLE_FRAMEBUFFER_COMPRESSION`. Check `ca_disable=N(names)` and
`iosurface_compression=off`. Defaults still apply when a sandbox denies
boot-argument reads.

### Vulkan pipeline cache checkpoints

The [shutdown-loss report](https://github.com/tiann/iDroid/pull/22)
also applies to an iOS process exiting without device drop. [0037](patches/0037-idle-pipeline-cache-checkpoint.patch)
lets the existing reaper save observed growth below one eighth after
quiet time of at least 5 s, scaled to the whole blob at 2 MiB/s.
Substantial growth follows the usual policy. Unchanged, read-only,
unavailable or unreported caches schedule nothing. Keep directory,
driver header, checksum, corruption fallback, limits and atomic replacement.
0071 allows concurrent reads during non-Windows `vkGetPipelineCacheData`.
This is separate from [translator keys](../../../docs/gpu-metal.md#turnip-frontend-and-caches).

## Large render constants (Flocon wallpapers)

0010 ports OneiOS 0101/0102. Indexed tables over 4 KiB and cast or
constant-GEP pointers use the blob. Flocon's ~192 KiB tables exceeded
the identity render path's 64 KiB shader-private array. [0036](patches/0036-render-large-constants-in-gpu-buffers.patch)
uploads one immutable Vulkan buffer per affected vertex or fragment
stage at pipeline creation, retained until work retires. Check offsets
against padded size. Cap at 1 MiB/stage. Keep compute behavior, private
limit and watchdogs. Tests cover padding, both stages, descriptor-free
SPIR-V and cache round trip. Confirm compilation and drawing across
lock/wake before attributing thermal or FPS changes.

### Shader and reflection cases

| Patch | Contract |
| --- | --- |
| 0007, 0013 | Accept `[[patch(quad, 0)]]`. Lower undef/poison operands in arena, blob and handle pointer phis, preserving null-word thread arenas (ios-on-switch-lmao `33168dc2` on `89fb42079`). |
| 0015 | For `rwppCornerResponseShort` imageblock slices, start with formatless Sint and cache Uint at dispatch. Admit `StorageTextureNumericType` under `IdentityDomains` only for valid kernel texture slots. Initialize test `format_slots=0`. |
| 0018, 0024 | For 4-byte offsets below 8/16-byte alignment, use word-bound render variants (62 index-9 refusals in v0.1.48). Read active variant `draws` in `draw_reaches`, `draw_aliases`, `ends_rendering` and `overs_after`. |
| 0034 | WeatherPoster `custom_mesh_vert`/`particle_quad_vert` omitted AIR size/alignment for `constant metal::rasterization_rate_map_data &`. Reflect read-only buffer, type None, alignment 4, size 0. `particle_quad_frag` cube sample remained unresolved. |
| 0038 | Based on suiyuan (FollowVocal) [iDroid #374](https://github.com/tiann/iDroid/pull/374) `d925488`, preserve compressed sampling with render-target hints. Reject actual compressed attachment use. |
| 0043–0047 | Reuse full compute translation key and recheck misses. Merge absent texture as null handle and constant tables as blob offsets. Copy handle structs memberwise into thread memory. Switch imageblock output slots at use. |
| 0055–0056 | Cap advertised observer-kernel threads without reducing allowed dispatches. Support readback between compute dispatches. |
| 0070, 0074–0076 | Opt-in `ONEIOS_NATIVE_FP16=1` for shaderFloat16 without all float controls. Allow trusted library parsing and caller-held bytes. The bridge's 60 s budget is separate from [`Budget::standard` defaults](../../../docs/gpu-pacing.md#compile-time-and-startup-failures). |

The December 2 pin includes uniform-array sizing, carry for biased offsets
and [upstream #23](https://github.com/steelbrain/metal2vulkan/pull/23)
(`9826aa708b`). Offset-only bindings reuse borrows. `OffsetLayout` updates
vertex offsets and changed push words, `Building::push_draw` sends
word-aligned deltas. 0024 now adds only variant handling and regression
coverage. See [the patch inventory](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/userland/metal/rt/README.md#L256-L296) for focused test names.

## Surface formats and views

Use [`stored` and `attachment_format`](bridge/src/abi/mod.rs) for actual
backings. `nmb_texture_describe` returns the requested format.

| Metal request | Storage and constraints |
| --- | --- |
| `BGR10_XR`, `BGRA10_XR`, `RGB10A8_2P_XR10`, sRGB twins | `RGBA16Float` permits blending, alpha and negatives lost by `RG11B10Float`. See [byte conversion](#apples-extended-range-bytes-rt-0012-2026-11-28). |
| `RGB10A2Unorm_sRGB` | `RGB10A2Unorm` |
| `R10Unorm_X6`, `RG10Unorm_X12` and sRGB twins | `R16Unorm` and `RG16Unorm` |
| `R16Bfloat`, `RG16Bfloat`, `RGBA16Bfloat` | Matching component count in 16-bit float |

- `MTLTextureDescriptor.swizzle` travels through weak `nmb_*_swizzle`
  exports for normal, buffer, surface, linear/no-copy and heap creation.
  RenderBox relies on RGB1, RRRR, RRR1 and RRRG. 0014 fast-paths identity
  (`with_border`, `reads_unswizzled`, Droid-VM/macOS-DroidVM `3d247c4`).
  0021 maps unknown usage plus swizzle to shader read and pixel-format view.
  Avoid `TextureSwizzleWithWrites` by keeping internal storage writes
  identity and applying caller swizzles on sampled views. Unknown-usage
  converted textures keep read access.
- 0016 permits 1D/array render attachments (`RenderPassKind::TextureType`).
  0035 allows array ↔ non-array views within 1D and multisample 2D,
  including multisample-array slice ranges. Non-array views need one
  slice. For 1D zero pitch, use width × texel bytes. For compressed images
  use ceil(height/block height) rows in `getBytes:` and `replaceRegion:`.
- 0017 keys `OverCopy`, `Overs` and `Batch` by conversion flags and XR
  encoding. Re-decode shared parent/view images on change. The ANV
  single-buffer linear/sRGB test read `0x3800`/`0x32d9`.
- [0057](patches/0057-host-imports-in-place.patch) addresses the earlier
  per-submission copy of imported planes (zm113 measured 72 MiB in
  cameracaptured and up to 216 MiB in backboardd). On Turnip, `METAL2VULKAN_HOST_IN_PLACE=1` permits eligible
  linear host textures in place. `2` includes render targets and unknown usage, risking partial
  frames for early readers. Require layout moves preserving imported bytes,
  pitch, alignment and reach. A queried explicit linear modifier can use
  64-byte pitch multiples. Allow missing last-row padding only outside
  render targets. Otherwise keep the counted copy. Two-plane conversion
  still runs.

### Two-plane video

0011 uses Vulkan 1.3 compute for 27 two-plane YCbCr/RGB formats, including
8/10-bit SDR, raw codes and sRGB. `supportsYCBCRFormats` and packed support
are true. PQ, XR YCbCr and 12-bit stay false. Disabling discovery alone
still produced 2,011 `YCBCR84202P` and 538 `RGB84202P` refusals and black
video (backboardd and CollectionsPoster).

- `over::record_side` uses chroma weights 9/3/3/1 (420), 3/1 (422), 1/1
  (444) and fixed-point BT.601/709/2020 full or video range. Support
  individual NV12 planes even with nonzero chroma pitch. Keep `SHADER_WRITE`
  in `stored_desc` for Set 1 binding 1, guard writes with `inner.stores()`
  and update Converted/Srgb/Codes flags on views. A stale storage descriptor
  caused KGSL faults.
- 0048 renders unpacked two-plane targets and encodes back. Match the
  pipeline to the actual image, preventing `AttachmentFormats`, VIS
  `-12782` and green `x420` movies. Default `RGBA16Float`. With
  `METAL2VULKAN_YCBCR_SHARE=1`, 0049 shares one conversion per surface.
  `METAL2VULKAN_YCBCR_NARROW=1` uses RGBA8/RGB10A2 for codes.
  0058 permits RGB10A2 for converted 8-bit with
  `METAL2VULKAN_YCBCR_NARROW_CONVERTED=1`. Unsupported narrow stores
  can fall back to float and refuse mismatching draws.
- 0050 counts surface IDs (else addresses) and frees. 0053–0054 support
  reuse until bytes change, plane-copy counts and a separate fence waiter.
  `METAL2VULKAN_YCBCR_RING` accepts 1–256. 0069 covers packed 10-bit
  code formats 546–548 (`p420`, `pf20`). The S25 Ultra front HLG preview
  showed 1,461 `RGB104202PPACKED` refusals in zm184.

## Apple's extended-range bytes (rt 0012, 2026-11-28)

[0012](patches/0012-xr-extended-range-textures.patch) uses
`Buffer::new_xr_texture` for textures over linear, buffer or surface
memory. For `b3a8` pass plane 1 as `XrPlanes`. An optimal `RGBA16Float`
image with a storage index preserves negative values. GPU compute
(`xr_convert.comp` → `xr_spv.rs`) decodes before reads and encodes
after writes at segment end or before another command reaches the
buffer. `over::record` and both command copy-back sites invalidate
the bound compute pipeline and push constants afterward.

| Form | Apple bytes and conversion |
| --- | --- |
| `BGR10_XR` | Little-endian word. Bits 0–9 blue, 10–19 green, 20–29 red. Ignore top bits on read, write ones. Alpha 1. |
| `BGRA10_XR` | Four little-endian 16-bit BGRA fields. Code in bits 6–15, low bits zero on write. Clamp alpha code to 384–894 for 0–1. |
| `RGB10A8_2P_XR10` | Plane 0 BGR10 words, plane 1 alpha bytes divided by 255. |
| `_sRGB` twins | Apply sRGB transfer to magnitude, preserve sign and invert on write. |

Color is `(c − 384) / 510`. Codes 384 and 894 give 0 and 1. Endpoints
are −0.752941 and 1.252941 (1.25098 corresponds to 1022). Write NaN
as zero, clamp values to `[−384/510, 639/510]` then use
`roundEven(v × 510) + 384`. All 1,024 color codes round-tripped through
half, including sRGB. Views inherit `xr_over` and update `encoding.srgb`.

`xr_replace`/`xr_get` convert CPU bytes for packed BGR/BGRA (4/8 bytes
per texel), or access the underlying buffer directly. Two-plane CPU
access refuses. The [original validation](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/userland/metal/rt/README.md#L535-L577) identified a
remaining blit risk, copying float backing bytes for XR ↔ buffer. No
caller was seen. ANV decoded `(1, 0, −0.752941, 1)`, wrote 384/894/639
and round-tripped BGRA bytes. Device evidence still needs poster XR
support, no `extended-range texture over a buffer` or `RGB10A8_2P_XR10 ... not made`
refusals and clean lock screen and transitions.

## Render-pass ordering

### DontCare stores and split passes (2026-11-28)

`Target::info` fixes store operations at `vkCmdBeginRendering`.
`interrupt` can later split for ordering, feedback moves, shadow copies,
visibility results or texture-over-buffer copies. Resumed passes `LOAD`.
Discarded tiles then lose earlier color, depth/stencil or MSAA contents.
The original v0.1.40 SpringBoard, Settings and Safari garbage band was
consistent with this. Other XR faults persisted with discards disabled.

Keep `STORE` by default. 0005 maps DontCare and MultisampleResolve to
`DONT_CARE` only for Turnip with `METAL2VULKAN_DONT_CARE_STORES=1`
(`oneios-dont-care=1`, experimental). Resolve view and mode stay unchanged.
Droid-VM measured 37 vs 9 ms for 64 blended full-screen 4× draws. Safe
discard would require deferring begin until segment end is known.
Compare `switches:` and `RP enc ... inst ... split ... barrier`. Kernel
submit splits occur at command-buffer boundaries, independent of these
rendering splits. See the [original analysis](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/userland/metal/rt/README.md#L376-L409).

### Feedback and attachment lifetime

1. **Select the right barrier.** The old frontend swallowed five selectors.
   `nmb_encoder_memory_barrier` now handles compute, buffer/texture scopes
   and resource lists. Render-target-only scopes (`(s & ~4) == 0`) and
   `textureBarrier` prefer weak `nmb_encoder_texture_barrier`, falling
   back to the full barrier. Empty scope does nothing. 0020 clears
   shadowed attachments and marks feedback owed without splitting for
   unrelated buffer writes.
2. **Order same-pixel reads locally.** 0023 enables
   `VK_EXT_attachment_feedback_loop_dynamic_state` per draw with
   `vkCmdSetAttachmentFeedbackLoopEnableEXT`. Omit the static feedback
   flag. Aspect zero keeps GMEM available. With
   `VK_KHR_dynamic_rendering_local_read`, use in-pass `BY_REGION` for
   `[[color(n)]]` or `own_pixel` only when
   `found.reads && self.owed && !self.wrote && !found.cross_pixel_reads`.
   0025 routes `clear_owed` through the same plan. Keep `ends_rendering`
   consistent.
3. **Move before use.** With both features, looped target-only images
   use `ATTACHMENT_FEEDBACK_LOOP_OPTIMAL_EXT` as home. Pre-transition
   unique single-subresource color attachments from
   `SHADER_READ_ONLY_OPTIMAL` or `GENERAL` at begin, restore at end.
   Defer `overs_after(pass_overs, false)` until after `vkCmdEndRendering`.
   0039 reuses an adjacent full home barrier for eligible private images.
4. **Split for cross-pixel feedback.** 0028 sets `cross_pixel_owed` after
   every draw. Only full ordering, feedback moves or execution-count
   splits clear it. A local barrier cannot. Use `self.ordered()?` for
   owed blur/refraction reads, even with no explicit barrier or layout
   move. `Declarations::attachment_read` covers `useResource:`, `useHeap:`,
   unbound and indirect draws. Enable COLOR feedback and pay owed splits
   without changing `held`, `UnslottedAttachmentReads` or `TARGET_WALKS == 0`.
5. **Protect open attachments.** 0029 `Overs::before_skipping` and
   `Building::overs_owed_skipping` exclude active attachment and resolve
   images in `uses`/`backs` before mutating `buffer_stale`, `image_stale`,
   `ahead` or `backed`. Otherwise an unbound draw can restore stale
   IOSurface bytes, leave the wrong layout or record an unexecuted
   copy-back after reopening. Writing a copied shared texture clears
   `image_stale`. Never mark both copies stale.
6. **Order overlapping primitives.** 0030 enables optional
   `VK_EXT_rasterization_order_attachment_access` outside `shader_enables`
   so the shader profile stays stable. Use the rasterization-order blend
   flag only for color attachments with nonempty `draws.fetched`.
   RenderBox `uber_fragment`, `uber_resolve_fragment`, `spill_fragment`
   and QuartzCore `fc_framebuffer_fetch` read earlier primitives in one
   draw. 0032 avoids `alpha_in_red` for Set 1 A8 fetches already swizzled
   `(0,0,0,R)`, moving semantics 2309 → 2310.

### Turnip and geometry faults

- A750 [dynamic feedback](../turnip-dynamic-feedback-gmem.patch)
  updates LRZ and disables GMEM even if unchanged pipeline, buffers and
  offsets leave only dynamic state dirty. Require an empty dirty bitset
  before early exit. Carry feedback across render-pass begin
  ([UniXNU #332](https://github.com/UniXNU/UniXNU/pull/332)).
  `tu_CmdEndRendering2EXT` must propagate `pending_flush_bits` before
  reset. Invalidate UCHE, clean BLIT and wait for idle on dynamic
  feedback or input reads after 2D clears. Missing steps produced a
  static band near y=1,536–1,560 and idle clock corruption.
- A750 uses GMEM primitive state for SYSMEM too. The [clear patch](../turnip-a750-sysmem-clear-coherency.patch)
  records `TU_ACCESS_BLIT_WRITE_GMEM`, resets `blit_cache_cleaned` and
  tracks `sysmem_blit_dirty` only through actual blits/clears until clean
  or pass reset. The [primitive override](../turnip-a750-sysmem-prim-mode.patch)
  emits `FLUSH_PER_OVERLAP` (0x3) only for dynamic feedback/input reads on
  pipelines without raster ordering. Leave non-feedback at `NO_FLUSH`.
- RenderBox `path_interior_vertex` emits origin triangles. Front/back
  ±1 contributions in RG16Float must cancel. A nil Metal stencil encoded
  as all zeros meant Never. `stencil()` now defaults it to Always and
  preserves explicit Never with nonzero masks. This addressed filled
  clock holes, wedges, radial spokes and broken Safari geometry.
- On SM-S938B [#109](https://github.com/akshaynexus/OneiOS/issues/109),
  gen8 `SP_UPDATE_CNTL` (0xab1f) no longer has bindless fields. Use
  [CS/GFX invalidation](../turnip-a8xx-bindless-invalidate.patch) at
  0xa9c0/0xab08 in descriptor bind, init and r3d, retaining two dwords.
  [A830 gen1](../turnip-a830-double-pvtmem.patch) uses wave128 addressing.
  Double per-SP size only for per-wave memory to prevent spill overlap,
  block noise and missing glyphs. Backport `2c07baaf` (Mesa `791d6d0f`)
  excludes gen2 and A750. The 43-patch replay was host-only.

### Submission and completion

- 0031 calls `scheduled()` and `addScheduledHandler:` for successful GPU
  work only after `vkQueueSubmit2` succeeds, including non-presenting and
  grouped empty buffers. Off the completion thread, `wait_until_scheduled`
  calls `send()` to flush held work.
- 0009 waits on `vkWaitSemaphores` in 100 ms slices only in flight.
  This lets `vk_device_check_status` surface KGSL reset as `DeviceLost`
  (11) to `endRenderServerAfterGpuLoss()`. Idle waits remain on a
  condition variable. 0072 fixes listener-less event spinning and
  wakes sleeping workers only.
- 0052 groups long allocations by size class. 0059–0061 reduce unnecessary
  pool wakes, allow host counter timing and batch held releases. 0073
  tightens surplus retention under memory pressure. [Device options](bridge/src/abi/device.rs)
  describe the process gates. `METAL2VULKAN_QUEUE_YIELD_MS` (0062) allows
  one submission in flight for lowered or long-running queues, 0 for
  lowered alone, up to 1,000 ms, unset off.
- 0063–0065 bound submissions by GPU progress across queues. Host waits
  skip queue limits only. The device bound deadlocked cameracaptured.
  [0068](patches/0068-fast-lane.patch) follows 0066–0067 counters and
  defaults off. `METAL2VULKAN_FAST_LANE=1` requests the last family queue
  with `TU_DARWIN_FAST_QUEUE=1`. Allow single-part whole buffers from
  queues known under 1 ms (4 ms summed), without events, fences, heap
  blocks, placed resources, presents or Managed copies. Exclude queues
  already in flight on the first lane and cross-lane read/write hazards
  by image or byte range. Send ineligible work immediately on lane one.
  zm162/164 measured ~300 preview submissions of 0.25 ms per 10 s
  waiting 300–550 ms behind each photograph.

<a id="milestone-1-the-inventory-of-our-stack-on-624bab3"></a>
## Read the evidence

[The November 23 port decision](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/userland/metal/rt/README.md#L1-L22) moved legacy patches onto RT
0.2, keeping vendor policy in the consumer. At `6462199fa`, 41 of 56
candidate patches touched deleted files. Only NativeMetal 0009 applied
from the active 51. The [legacy build history](../../../docs/gpu-metal.md#legacy-translation-and-mobile-rendering)
explains the constraints. Use these original inventories to check individual decisions.

- <a id="nativemetal-bridge-patches"></a>[NativeMetal bridge patches](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/userland/metal/rt/README.md#L159-L185)
- <a id="droid-vm-unixnu-patches-62d0b11"></a>[Droid-VM UniXNU patches at `62d0b11`](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/userland/metal/rt/README.md#L186-L213)
- <a id="oneioss-own"></a>[OneiOS patches](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/userland/metal/rt/README.md#L214-L223)
- <a id="the-other-efforts-fixes-fixm2v-update-on-624bab3-not-committed-when-this-was-written"></a>[Contemporaneous 624bab3 fixes](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/userland/metal/rt/README.md#L224-L236)

### Port decisions

- RT absorbed optional caches, bit reversal, Core Image libraries,
  specialized links, memory and residency work. The bridge owns waits,
  skipped draws, placement, imports, archives and reflection. Droid-VM
  `fb9fb47` submission boundaries, NativeMetal `3c46b5e` compute lifetime
  and Turnip idle trimming apply to both Turnip backends.
- The review left optional aggregate constants, folded globals, extended
  blends, rotated plane rows, linked constants, shadow scratch/copy-back,
  indexed words and cube tie handling evidence-dependent. Do not assume
  old full-barrier, hold-back, spare, stage-ring or site switches work.
  Later 0057 covers only eligible in-place imports.

<a id="milestones-4-to-6"></a>
### Host checks and limitations

Use [`m2v-rt-check`](bridge/src/bin/m2v-rt-check.rs) with a driver path
first. Keep local Apple files under ignored `out/`. `abi_smoke DRIVER [CACHE]`
checks the C headers, device answers, memory, deallocation, draw, dispatch,
heaps, texture transfers, views, argument encoders, events, fences and blits.

| Option after driver | Check |
| --- | --- |
| No option or `--floor-only` | Default also dispatches 1,000 outputs. Floor alone checks capabilities. |
| `--selftest [--qc FILE]` | Bridge compute, render and drawing to imported pages, optional QuartzCore library. |
| `--census FILE... [--census-threads WxHxD]` | [Compile kernels and matching vertex/fragment pairs](bridge/src/census.rs). |
| `--pair LIB VERTEX FRAGMENT [FORMAT...] [--raw]` | Reconstruct attributes on buffer 30. Accept names with or without `MTLPixelFormat` or numbers, default all (301 in original run). Try plain, premultiplied over, alpha and color masks. Compare bridge storage with raw RT. Print full refusals. |

**Execution.** Intel Iris Xe ANV via ICD entry returned 1,000/1,000
on November 23 (188 RT tests, two ignored). The next day's 35-check ABI
run passed. `selftest 0x0` took 142 ms, bad counts zero. The early
69/75 device answers reached 79/79 then 81/81. The arm64e archive built
in 96 s, 34 MB (nightly-2026-11-03). [November 29 tests](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/gpu-metal.md#L166-L170)
covered 225 RT, four bridge, 56 ABI, 50 pool, 85 barrier/view and 24+3
frontend checks. Later snapshots reached 238 RT, nine bridge, 63 compiler
identity and 57 ABI checks. These are separate runs. See [individual results](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/userland/metal/rt/README.md#L256-L296).

<a id="the-adreno-750-against-rts-floor-turnip-over-mesas-noop-drm-shim"></a>
### A750 compilation on the noop DRM shim

The [A750 noop shim](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/userland/metal/rt/README.md#L81-L135) used x86-64
Turnip `cecc0e9`, msm KMD and `FD_CHIP_ID=0x43051401`. It passed the
original 131,072-image/24,000-sampler update-after-bind floor. It
reported float16, formatless reads, buffer int64 atomics, subgroup
uniform control flow, texel offsets, attachment reads and feedback.
No shared int64 atomics, float64 or maximal reconvergence. The shim
executes nothing, so 999/1,000 wrong outputs were expected. It cannot
validate Darwin memory types or device timing.

<a id="the-census-of-the-guests-own-libraries-turnip-a750-noop-shim"></a>
#### Guest library compilation results

The census covered 26 `24A446` metallibs from QuartzCore, CoreImage,
RenderBox, IconRendering, VectorKit and CoreUI. The table lists selected results.

| Library | Kernel result | x86 time |
| --- | --- | ---: |
| QuartzCore default (249 functions) | 38/41, 13 tile functions skipped | 164 ms |
| CoreImage default / ci_ubershader | 60/60 and 90/90 | 71 / 212 ms |
| VectorKit default | 3/3 | 2 ms |

The first census took 0.45 s. A later single-thread pass took
0.11/0.05/0.14 s for the first three libraries. No phone cold cost
follows from that. Three `variable_blur_*_compute` failures cited
`IdentityDomains` / `TextureLevels`. 0003 zeroes unattached color reads
and admits `color_inputs_attached`, fixing `path_blit_vert_lp[fh]` pairs
(QuartzCore 13 → 15/21). Six `VertexAttribute { attribute: 0 }` failures
lack a census vertex descriptor. `Container(BadMagic)` on `*_bin` and
`archive.metallib` means binary archives. Skipping those and `tile_*`
removed 35 misleading priming messages.

## Issue #81: backboardd's blur over a wide-colour attachment (2026-11-27)

[SM-S928B, OneOS 0.5.97](https://github.com/akshaynexus/OneiOS/issues/81)
with v0.1.36 RT aborted backboardd three times, then
`critical process crashes: backboardd` and kernel panic. Reproduce the
truncated `Metal failed to build render pipeline` report from a local
QuartzCore library.

```sh
out/m2v-rt/target/release/m2v-rt-check DRIVER --pair LIB \
  downsample_blur_vert_lph alpha_threshold_lph \
  BGR10_XR BGR10_XR_sRGB BGRA10_XR BGRA10_XR_sRGB RGB10A2Unorm_sRGB \
  R10Unorm_X6 R10Unorm_X6_sRGB RG10Unorm_X12 RG10Unorm_X12_sRGB BGRA8Unorm
```

The [original run](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/userland/metal/rt/README.md#L482-L533) made 40/44. XR over blends failed
`unsupported: Format; needs NotImplemented at metadata of entry alpha_threshold_lph, color attachment 0`.
After storage mapping the ten-format set made 40/40 vs 29/40 raw.
`padded-fetch-*` names `pfx_fetch_read, argument 1`, a separate untested
fetch path. v0.1.37 carried legacy. Later v0.1.40–44 transitions showed
that retaining values alone missed Apple bytes from posters. The v0.1.45
capability workaround was superseded by 0012. The RT device again answers
`supportsExtendedXR10Formats`. The original frontend withheld it from
8-bit backboardd. Preserve working capabilities.

## Issue #86: the same abort on v0.1.38, from the image's old plug-in (2026-11-28)

On [#86](https://github.com/akshaynexus/OneiOS/issues/86), `24A446`
v0.1.38 (`686ac41`) still ran v0.1.36. `boot addon: -1 files (-1 none)`,
unchanged 1,202 MiB seed xid 15 and Data xid 300 → 420 identified the
stale plug-in. Check [sidecar selection and trust](../../../docs/gpu-kernel.md#add-on-selection-and-trust).
Never replace the seed to update a plug-in.

[SM-S928B takeover, November 28](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/userland/metal/rt/README.md#L580-L650), iOS 27.2.1 `24B156`,
separated three more failures.

- **v0.1.42.** Runtime sidecar 9,517,872 bytes, two trusted CDHashes,
  five files written. Three aborts still led to shutdown at +66.8 s.
  `spec=Pb3a8BsovXmw_TaltA3Xhf_Isrc` identified the overlooked
  `RGB10A8_2P_XR10` blend (`b3a8`). The 301-format host sweep had
  isolated only this pair of XR formats. Both now map to float.
- **v0.1.43.** Swaps 1–129 stayed black, backboardd fences 1 then 0.
  `Row bytes (5888) not 512 aligned` and 5,760-byte rows needed 16-byte
  alignment for uncompressed color. Reject compressed, depth and stencil.
  `METAL2VULKAN_SURFACE_ROW_ALIGN=64` optionally uses Turnip pitch scaling.
  `a texture no shader reaches takes no index` occurred 932,353 times
  (554k iconservicesagent, 347k SpringBoard, 30k CollectionsPoster,
  MapKit and MercuryPoster). Exclude target-only depth/stencil indices.
  No-copy also needed rounding for 52,224 and 210,944 bytes.
- **v0.1.44-test, DRM.** `guest ready: first frame with content`,
  up to 101.3 FPS, 8.4 ms p50, zero alignment/fmt-260/no-copy errors and
  no backboardd crashes. At +297.7 s `kgsl_note_reset: queue 1: the GPU was reset with this context guilty`
  and `GPU_COMMAND failed: Resource deadlock would occur` froze completion,
  motivating 0009. The sampler loop and 1,013 Safari video refusals
  required separate fixes. Forced sysmem was later reverted.

### S24 Ultra feedback and memory comparisons

[December 2–3, 24B156](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/userland/metal/rt/README.md#L285-L339) measured the initial implementations.
Retain workload and batch when comparing. Guard refinements and the
Batch 13 build had separate validation.

| Change | Device result |
| --- | --- |
| Before 0020, v0.1.49 | `RP enc +27941 inst +69671 split +41730 barrier +22229`. 698 blobs/2,088 MiB, 1,572 guest own, 25 free. iconservicesagent hit 24.6 MB against 15 (`GM p 2/80M u 18M e 2/32M`). Intel 0019 smoke later measured 80 → 12 MiB at 4 MiB/300 ms. |
| 0023–0024 | Barrier splits 28,437 → 0 backboardd, 361 → 0 iconservicesagent. Mean GPU 16.0–16.6 → 4.3–6.3 ms, 83.5% under 8 ms. Other splits still 1,564/1,966 and 588/1,187. |
| 0025 | No splits over 10,773 backboardd and 65 SpringBoard encoders. Home p50 2.9–3.1 ms, p95 3.7–4.2 ms, swipes 3.48 ms at Top. |
| 0026, Batch 5 | Surplus age covered 32–40 MiB glass targets and 8–16 MiB widgets. Swipe creations per 10 s fell from 149–211 to 11 (571 µs mean). Mesa `cd38201d` restored 64-byte descriptor alignment, resetting `alloc_high=false`. `oneios-icons: 230 icons removed, now generation 2` redrew cleanly (CDHash `88ce5bf7`). |
| Batch 7 | Cross-pixel splits removed stippling from clock digits. `RP enc +13423 inst +14976 split +1553 barrier +1553`. `tuc 0M` exposed a 28 MiB Set 1 allocation. |
| 0027, Batch 8 | Texture/level/sampler/variant counts 65,536/65,536/4,000/4,000 → 16,384/4,096/2,560/1,024. Semantics 2308 → 2309. BO ~24.4–28 → 5.4 MiB. Three kills in 30 s → 258 s stable, `drawn 7, zero 0, flat 0`. Clock clean on tap, still corrupt idle. |
| 0028–0030 | Batch 9b worsened updates. Initial 0029 in 10b reduced mean GPU 7.66 → 3.30 ms (2.79 ms Top), 2/890 over budget. Batch 11 exercised 0030. |
| 0031–0032, Batch 12 | Before, 71–106 early `RESOURCE_FLUSH`/10 s captured the prior frame. Retire→flush 5.2–8.4 → 0.3 ms. No GPU-less flushes idle or at 10 FPS. |

**Rejected paths and remaining limits.** Batch 5's discarded
`Dim::SubpassData` experiment (then numbered 0027) combined input
attachments and push descriptors. On `cecc0e9` at 1440×3120, forced
overlap-and-overwrite plus invalidate, BLIT clean and idle serialized draws.
`evdev-swipe` GPU 3,484 → 12,455–14,741 µs, submit→retire 7,307 →
18,832–19,946 µs, 624/658 over budget. Reusing that A6xx flush in
Batch 12 also regressed 3.3 → 11.4 ms (+203 over budget).

The 42-patch Batch 13 rebuild produced a 16,738,224-byte Turnip dylib.
The revised overlap and clear logic, single-subresource check, unconditional
cross-pixel tracking, active-image preservation and 0033 cap had only
host/build evidence there. The 0034–0035 entries name tests pending in
that snapshot. See [later pacing policy](../../../docs/gpu-pacing.md)
for the idle 98 FPS case (240% backboardd CPU, 95 °C). Require device
comparisons of frames, touch and thermal behavior for S24 default changes.
