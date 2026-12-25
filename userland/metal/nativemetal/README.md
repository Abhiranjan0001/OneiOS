# NativeMetal (`UniXNU/NativeMetal`, `NativeAdrenoMetalV2`)

Standalone native **Metal -> Adreno 740/750** GPU runtime for hosted XNU (`xnuhost`), replacing
`metal2vulkan-rt` + Mesa Turnip as the default hosted Metal runtime (`--metal-runtime nativemetal`).

## Pipeline

```
iOS process (backboardd / SpringBoard / apps)
  -> NativeAdrenoMetal.bundle (`NativeAdrenoMetalV2.mm`, OneiOS hooks)
  -> `cpp/air-to-nir` (direct AIR 2.9 -> NIR -> Adreno IR3 + atomic v3 disk cache; static Mesa NIR/IR3 libs only)
  -> `rust/metal-plan` + `cpp/pm4-a740` (Adreno 740/750 PM4 indirect buffers, UBWC 4.0)
  -> `rust/backend-xnu-adreno` (`VirtGpuChannel` over `AGXDeviceUserClient` `0x4149` / `DROIDVM_VIRTGPU_*`)
  -> `DroidVMVirtioGpu3D` -> `virtio-gpu` -> `xnuhost` (`drm2kgsl`) -> `/dev/kgsl-3d0`
```

Zero `metal2vulkan`, zero Vulkan/Turnip (`libvulkan_freedreno.dylib`), and zero `libLLVM` are linked into
the bundle.

## Pinned sources (`scripts/setup/get-references.sh`)

- `external/UniXNU-NativeMetal`: `https://github.com/UniXNU/NativeMetal.git` at `24d15979cf470f90b312c2c5db42f41a80638e0b` (BSD-2-Clause-Patent)
- `external/mesa-unixnu`: `https://gitlab.freedesktop.org/mesa/mesa.git` at `85fda3b36405bcaea8bffc64aa4f2651dc90770d` (MIT/Mesa, static NIR & freedreno IR3 compiler archives only)

## Patch series (`userland/metal/nativemetal/patches/`)

Each logical change is kept in its own reviewable patch applied in filename order by
`oneios-tool build guest metal`:

1. `0001-xnuhost-virtgpu-transport.patch`: adds `rust/backend-xnu-adreno/src/virtgpu.rs` (`VirtGpuChannel`
   implementing `XnuAdrenoTransport` over `DROIDVM_VIRTGPU_OPEN_TYPE` `0x4149` + `MSM_CCMD_*`, mirroring
   Turnip's `tu_knl_darwin_virtgpu` contract) and falls back cleanly in `IoKitAdrenoTransport::open` when
   bare-metal `0x4147` is unavailable (`ONEIOS_NM_VIRTGPU=1|0` overrides auto-detection). Includes end-to-end
   host unit tests over `MockVirtGpuOps` for Adreno 750 (`0x43051401`).
2. `0002-ios27-compat-publish-and-clients.patch`: adapts `NativeAdrenoMetalV2.mm` for the iOS 27 SDK
   (`MTLBarrierScopeRenderTargets`, `MTLResourceStorageModeManaged`, `textureBarrier`), supports flat iOS
   bundle paths (`.../NativeAdrenoMetal.bundle/NativeAdrenoMetal`) in `nm_check_publish_marker()`, and
   honors OneiOS hosted 0039's sibling `NativeAdrenoMetal.clients` allowlist.
3. `0003-pm4-empty-dispatch-noop.patch`: in `cpp/pm4-a740`'s emitter, a compute dispatch of no threadgroups
   does nothing, as Metal defines it, instead of failing the whole command buffer with
   `NM_EMIT_ERR_INVALID_ARGUMENT`; each remaining dispatch refusal names its check in the error detail's `tag=`
   (`dispatch:no-compute-pipeline`, `dispatch:threadgroup-size`, ...). Emitter test in `pm4_a740_test.cpp`.
4. `0004-pm4-threadgroup-size.patch`: likewise a threadgroup with no threads in a dimension does nothing; a
   local size over A740's limit (1024 x 1024 x 64) is still refused, its tag carrying the size
   (`dispatch:threadgroup-size:LXxLYxLZ`). Emitter test extended.
5. `0005-v2-drop-bad-threadgroup-dispatch.patch`: V2 drops a dispatch whose threadgroup is empty or over A740's
   local size (1024 x 1024 x 64, 1024 threads) instead of failing its whole command buffer, and logs the first
   eight (`dispatch dropped: threadgroup (...) fn=... grid=...`).
6. `0006-pm4-dump-refused-dispatch.patch`: a refused dispatch's tag carries its whole command record and the
   previous opcode; the emitter's detail buffer grows to 640 bytes.
7. `0007-v2-probe-threadgroup-corruption.patch`: probes for where a dispatch's threadgroup size becomes an address:
   V2 checks its bundle right before the FFI (`dispatch bundle changed: ...`, dispatch dropped), and the plan marks a
   record built from an already bad size (bit 63 of `inline_args[4]`).
8. `0008-v2-two-plane-rgb-iosurface-textures.patch`: IOSurface textures in Apple's two-plane RGB formats (540
   `RGB8_420_2P`, 541 `RGB8_422_2P`, 542 `RGB8_444_2P`) are converted once, at import, on the CPU in parallel
   row bands into an RGBA8Unorm texture: CoreAnimation's `_RB0`/`_RB2`/`_RB4` surfaces as G and R/B planes,
   CoreVideo Y'CbCr fourccs with BT.709 and the fourcc's range, instead of being refused. The first eight conversions are logged with
   the range of the stored codes and how many sampled pixels are grey read either as G + R/B planes or as Y'CbCr
   (`two-plane RGB texture converted: ... grey_as_rgb=N grey_as_ycc=N`).
9. `0009-pm4-br-only-rb-regs.patch`: the IB1 static init writes `RB_RBP_CNTL`, `RB_DBG_ECO_CNTL` and
   `RB_UNKNOWN_8E09` inside `CP_COND_REG_EXEC(THREAD_MODE, BR)`, as Turnip's `tu6_init_static_regs` does, instead of
   on both CP threads (KGSL `CP: AHB bus error`s at 0x8e04 and 0x8e07 on the Tab S9's Adreno 740).
10. `0010-two-plane-rgb-refresh.patch`: a two-plane RGB texture converted at import (patch 0008) is converted again,
   at the next command buffer commit, whenever its IOSurface's seed has moved, instead of keeping its first contents.
11. `0011-pm4-fb-fetch-raster-order.patch`: every draw that reads the framebuffer (`[[color(n)]]`) runs with
   `GRAS_SC_CNTL.single_prim_mode = FLUSH_PER_OVERLAP`, as Metal's raster-ordered framebuffer fetch needs; before,
   only raster-order-feedback passes and UBWC targets had it.
12. `0012-pm4-a740-clear-sync-full-barrier.patch`: on A740 a SYSMEM A2D clear is followed by the full barrier
   instead of the slim CCU-colour-only sync, which left glass text over garbage rectangles (a pass that clears its
   attachment and reads it back saw old contents). Found by booting with `NATIVE_METAL_DISABLE_FAST_CLEAR_SYNC=1`,
   which alone cleared it; a wait and a UCHE invalidate added to the slim sync did not. A750 keeps the slim sync.
13. `0013-v2-two-plane-xr10-fp16.patch`: private 2D textures in Apple's two-plane extended-range format 550
   (`RGB10A8_2P_XR10`) and its sRGB twin 551 are held as RGBA16Float in every process, through the FP16 path
   BGRA10_XR already had for the compositor (`nm_v2_xr10::usesFP16`), from the device and from a heap, and are sized
   so in a heap. RenderBox makes its targets in this format; without it V2 returned nil, RenderBox's heap was 0 bytes
   and icons and widgets drew nothing (black widgets with `ikernel-native-adreno-apps=*`). Compile-time checks in
   `NativeMetalXR10.h`.
14. `0014-v2-two-plane-xr10-memoryless.patch`: memoryless 2D 550/551 render targets take the same FP16 path
   (`nm_v2_xr10::fp16Texture`); with its heap made by 0013, RenderBox asked for those next and got nil.
15. `0015-v2-two-plane-rgb-write-back.patch`: a render pass into the RGBA8 copy of a CoreAnimation two-plane RGB
   4:4:4 surface (`_RB4`, converted at import by 0008) writes it back into the surface's planes when its command
   buffer completes (G to the first, then Cb and Cr: patch 0016), in parallel bands; the writer keeps the new seed, so
   a reader elsewhere converts it again (0010). The widget renderer draws widgets into such surfaces for backboardd;
   without this they stayed empty and the widgets black. 4:2:0 and 4:2:2 `_RB` surfaces are not written back.
16. `0016-v2-two-plane-rgb-red-is-cr.patch`: two-plane RGB texels read as Metal reads them, red Cr (the chroma
   pair's second code), green Y, blue Cb (its first), as Reims models them (`bind/ycbcr_convert.rs`); 0008 read red
   from the first code, so a surface another driver wrote (the widget renderer on Reims, with the compositor alone on
   V2) showed red and blue swapped. The write-back (0015) uses the same order.
17. `0017-v2-two-plane-rgb-codes-everywhere.patch`: two-plane RGB formats (540-542) read as codes over every surface,
   CoreVideo `420v` / `422f` as well as CoreAnimation `_RB`, with no YCbCr matrix, and with Metal's chroma filter
   (4:2:0 weighs the four nearest chroma texels 9/3/3/1, 4:2:2 its row's two 3/1), as Reims measured it; 0008 put
   CoreVideo surfaces through BT.709 and took the nearest chroma texel. One parallel-band routine serves the import and
   the re-conversion.
18. `0018-v2-two-plane-rgb-render-targets.patch`: pipelines with a 540-542 colour attachment take RGBA8 (the copy they
   draw into) instead of being refused (cameracaptured, `unsupported color[0] mtlFmt=540`), and the write-back after a
   pass covers 4:2:0 and 4:2:2 surfaces of every kind (each chroma texel the rounded average of the texels it covers).
   The 10-bit formats (543-545) are not imported yet.
19. `0019-v2-two-plane-rgb-10-bit.patch`: the 10-bit twins (543-545) over `x420`-style surfaces (codes in the high
   bits of 16-bit words): imported into an RGB10A2 copy with the same codes and filter, drawn into through pipelines
   that take RGB10A2 (cameracaptured, `mtlFmt=543`), and written back as 10-bit codes.
20. `0020-air-shuffle-and-fill-imageblock-types.patch`: the AIR compiler lowers `simd_shuffle_and_fill_down/up`
   (two shuffles and a select, with the optional modulo) and imageblock slice copies of any 1-4 component 16- or
   32-bit float or integer type; each imageblock refusal names its reason. For cameracaptured's
   `DownScaleFiltered2x`, `warpFrameWithBlendingWeight`, `LTM`, `ggFusion`, `postDemosaicProcStage_dotFix`.
21. `0021-air-packed-imageblock-simdgroup-builtins.patch`: imageblock copies of packed 8-bit members (a block of one
   byte per channel read as halfs, `rg8unorm<half2>`: loaded as codes / 255; inferred from the sizes, signed packed
   members would read as unorm), and `get_simdgroup_index_in_threadgroup`, `get_thread_index_in_simdgroup`,
   `get_threads_per_simdgroup` called as functions.
22. `0022-air-integer-min3-max3.patch`: `air.min3` / `air.max3` on signed and unsigned integers
   (cameracaptured's `directionalLowpass_YCbCr`, `air.min3.u.i16`).
23. `0023-v2-hardware-cubic-filter.patch`: samplers with Apple's cubic filter use the A740's hardware cubic filter
   (`A6XX_TEX_CUBIC`, as Turnip does for `VK_EXT_filter_cubic`) instead of nearest (iconservicesagent).
24. `0024-air-required-constants-in-use.patch`: a required function constant must be supplied only when the function
   uses it (its global or a static-init copy is an operand outside the constructors, or in a constant expression),
. `0025-v2-rotated-iosurface-textures.patch`: Metal's texture rotation over a display surface. When the screen turns,
   backboardd makes its render target from a descriptor the surface's size swapped with the private `rotation` set;
   V2 hands it a landscape shadow texture and ends each command buffer that draws into it with one A2D copy into the
. `0026-air-odd-width-vectors.patch`: an LLVM vector of 5..7 or 9..15 lanes, which NIR has no width for, is held
   as 8 or 16 lanes in registers; loads, stores and lane-changing casts of one are refused (CMImaging's
. `0027-air-imageblock-2d-array-and-element-type.patch`: imageblock slice copies to 2D array textures (the slice
   before the lod, Metal's `write(slice, coord, array, lod)`), and the element type read from the name's last part:
   for ushort-coordinate copies (`2d.i16.v4f16`) the first part is the coordinates' `i16`.
28. `0028-air-block-read-texture.patch`: `air.block_read_texture_2d` (NRF's `red_face_fix`) as a block of
   `air.read_texture_2d` reads at `coord + offset + (i, j)`, stored row by row into its destination array.
29. `0029-v2-rotated-shadow-iosurface.patch`: the landscape shadow of patch 0025 is a linear texture over a landscape
   IOSurface, the same kind as the portrait target, not a private texture V2 may compress (the dock's glass glitched
   in landscape: its backdrop is a partial copy out of the target, which V2 refuses for UBWC).
30. `0030-air-fc-used-by-reachable.patch`: a required function constant must be supplied only if a function the entry
   point reaches reads it (the camera's `chromaSuppression_CCUV` was refused for a constant only its sibling shaders read).
31. `0031-air-fc-name-256.patch`: function constant names are 256 bytes (they were cut at 63, and NRF supplies its
   66-character namespaced names by name; the real cause of the `chromaSuppression_CCUV` refusal). Air cache format 13.
32. `0032-ir3-trees-within-budget.patch`: runtime-indexed local arrays become if-else trees only while the shader stays
   within the spill-matrix budget; otherwise they stay register-indexed (the camera's `huemap`, 3940 blocks, was refused).
33. `0033-air-unsigned-saturating.patch`: `llvm.usub.sat` and `llvm.uadd.sat` (the camera's `imbMapReduction`).
34. `0034-tex-layout-diag-log.patch`: `NATIVE_METAL_LOG_TEX_LAYOUT` lines go through the diag log, so with
   `NATIVE_METAL_DIAG_LOG` set they reach a file a daemon such as backboardd can write (its stderr goes nowhere).
35. `0035-tex-layout-unified-log.patch`: with `NATIVE_METAL_LOG_TEX_LAYOUT=1`, textures 1024 px or more on a side
   also go to the unified log (`nm-tex-lay`, each distinct shape once, up to 512 shapes a process), read back by
   `oneios-tool phone pull-log`.
36. `0036-dispatch-log.patch`: `NATIVE_METAL_LOG_DISPATCH=1` logs each distinct compute dispatch (kernel, grid,
   threadgroup, non-uniform size) once a process to the unified log (`nm-dispatch`, up to 512).
37. `0037-rot-phys-reads.patch`: a compute read of a landscape shadow takes the panel surface under it (portrait, as
   a turned texture reads on Apple GPUs), copied up to date first; off with `NM_V2_ROT_PHYS_READS=0`. Booted on the
   Tab S9 (land-physreads): the landscape clock widget's glass matches Reims (mean diff 0.1, was 25.8).
38. `0038-rot-phys-fragment.patch`: a draw sampling a landscape shadow it does not draw into reads the panel surface,
   as a compute read does (0037); the shadow is copied to the panel before such a pass. Off with 0037's switch. Booted on the
   Tab S9 (land-physfrag): the widgets' corners match Reims (mean diff 0.3-0.5, were 10-19).
39. `0039-cpuprof-commit-waits.patch`: the CPU profiler (touch `/tmp/nm_cpuprof_trigger_<pid>`, dump in
   `/tmp/nm_cpuprof_dump_<pid>.txt`) also times, per frame, the split segments commit waits on and its device-idle waits
   and the fence waits at the end of commit (`COMMIT_WAIT` line), and the time in each phase of commit (`COMMIT_PHASE`).
   Costs nothing unless triggered.
40. `0040-display-no-capture-sync.patch`: the window server's capture sync (wait for the GPU in commit after a write into a
   linear IOSurface) is skipped for a surface iKernel tagged `OneiOSDisplayFramebuffer`: iKernel's swap thread waits for
   this process's last submission writing it before the host copies it to the panel (runtime/ikernel `iokit.rs`
   `swap_end`/`present`, `native_adreno.rs` `last_write`). `NM_V2_DISPLAY_CAPTURE_SYNC=1` keeps the wait. Needs the
   iKernel of the same commit; with an older iKernel no surface is tagged and nothing changes.
41. `0041-a740-linear-fb-gmem-adapt.patch`: the emitter's timed GMEM promotion for heavy LINEAR framebuffer-fetch passes
   (a pass signature timed at 1.6 ms or more in sysmem runs in GMEM for the next 120 submits) also runs on Adreno 740,
   without the A750 rule that the pass have a framebuffer-fetch barrier: on A740 sysmem fetching draws run with the
   single-primitive flush, and CoreAnimation's 1600x2560 glass passes took 1.0-4.6 ms there against 0.8-1.9 ms in
   6-tile GMEM. `NATIVE_METAL_DISABLE_A740_LINEAR_FB_GMEM=1` turns it off.
42. `0042-a740-linear-fb-adapt-per-pass.patch`: on A740 the promotion's pass signature also holds the candidate's order
   in the batch. CoreAnimation draws most framebuffer-fetch passes of a frame with the same blend shader, so with 0041
   alone one heavy pass (4.6 ms in sysmem) moved the frame's light ones (0.03-0.36 ms in sysmem, 0.8-1.0 ms in 6-tile
   GMEM) to GMEM too.
43. `0043-ca-triple-buffer-env.patch`: backboardd's CoreAnimation triple buffering (`CA_FORCE_TRIPLE_BUFFERED_LATENCY`,
   upstream's `ca-triple-buffer=1` boot argument) also from `NM_V2_CA_TRIPLE_BUFFER=1`: iKernel answers `kern.bootargs`
   with an empty string, so it could never be turned on there. Opt-in: booted on the Tab S9 (r0050) the option was set
   (`CA_FORCE_TRIPLE_BUFFERED_LATENCY set (option 203)`) but CA kept two framebuffers (IOSurfaces 6 and 7), and drags
   ran 70-85 fps with it against 74-79 without (live A/B through `/tmp/nm_disable_triple_buf`).
44. `0044-a740-linear-heavy-gmem-adapt.patch`: the same timed GMEM promotion for heavy linear passes that do not read
   the framebuffer (one linear load+store color attachment, 2M pixels or more, 2-12 tiles, 2-32 draws, no scissor or
   indirect draw), which the early A740 sysmem rule sent to sysmem untimed: CoreAnimation's first pass of a frame
   layers 6-8 full-screen draws and took 2.1-2.3 ms there. Same switch as 0041.
45. `0045-pm4-a740-promoted-linear-pass-stays-gmem.patch`: 0044's promotion takes effect. The A740 high-tile
   demotions after tile planning moved every promoted pass back to sysmem, so 0044 only ever timed the pass; a
   promoted pass is now exempt from them. Adds the host test of the A740 timed promotion (with and without
   framebuffer fetch: probed in sysmem, the same signature from batch to batch, GMEM once promoted, sysmem once
   cooled down).
46. `0046-pm4-a740-profile-why-no-hw-vsc.patch`: the pass profile says why a GMEM pass runs without hardware
   binning: `novsc=N` on its line (1 no VSC buffer, 2 one tile, 3 no IB2, 4 framebuffer fetch, 5 draw count or
   indirect draws, 6 pipe plan, 7 high-tile demotion, 8 framebuffer-fetch demotion, 9 mid-pass barrier, 10 framebuffer
   fetch in GMEM, 11 the binning IB failed, 12 later). A lasting diagnostic; it changes no rendering.
47. `0047-pm4-a740-opt-in-fb-fetch-vsc.patch`: `NATIVE_METAL_A740_FB_VSC=1` (with `NATIVE_METAL_DISABLE_HW_VSC=0`)
   lets an A740 framebuffer-fetch GMEM pass use hardware binning, as the A750's do. 0046's profile showed
   backboardd's only multi-tile GMEM pass on the Tab S9 refused for that reason (`novsc=4`). Opt-in while measured.
48. `0048-nativemetal-v2-compress-ipados-framebuffer-in-place.patch`: with `NM_V2_PANEL_UBWC=1` and iKernel's
   `hw.unixnu_dpu_ubwc_scanout` 2, backboardd's 1600x2560 BGRA framebuffer is drawn compressed (UBWC 4) in place
   when its surface has room for the flags (iKernel sizes it so), as WindowServer's swapchain is; no DPU slot is
   confirmed, as the GPU host's panel copy, not the display, reads it. Opt-in while measured.
49. `0049-pm4-a740-turned-copy-into-compressed-framebuffer.patch`: with `NM_V2_PANEL_UBWC=1`, the A2D-turned copy
   that brings landscape frames out of the shadow (0025) may write a UBWC 4 target; 0048's compressed framebuffer
   otherwise froze the panel on the last portrait frame in landscape (pulls-p12-ubwc).
50. `0050-metal-plan-turned-copy-into-compressed-framebuffer.patch`: 0049 was not enough: V2's planner refused the
   turned copy into a UBWC target before the emitter saw it (iOS log, pulls-p15-ubwc-land: `BlitCopyTexture rotate=3
   ... dst=(lay=1 1600x2560)`), and compared a UBWC target's size unturned. Both take the turn, under the same switch.
51. `0051-rot-copy-before-sampling-pass.patch`: the landscape shadow is copied to the panel only before a pass with a
   draw that samples it (placed just before that pass), not before every pass that does not draw into it: CoreAnimation
   begins about a dozen such passes a frame in landscape, and those full-screen turned copies took 9-10 ms of the GPU's
   14-15 per frame. The old behaviour is `NM_V2_ROT_SYNC_EAGER=1`.
52. `0052-rot-copy-dirty-measure.patch`: each turned copy of a landscape shadow measures the box drawn into it since the
   last copy (the draws' attachment clipped by viewport and scissor; a cleared pass counts whole), and every 240 copies
   the mean share of the screen is logged (`rotated shadow: N copies, ...`). The copies stay whole.
53. `0053-rot-direct-turned-passes.patch`: with `NM_V2_ROT_DIRECT=1` (off by default) a render pass into a landscape
   shadow draws turned straight into the portrait surface: the pipeline is remade once with the vertex position turned
   a quarter and the fragment position turned back (`NM_AIR_FLAG_ROT_TURN_A` / `_B`), viewport and scissor are turned,
   depth and stencil get portrait twins, and the shadow is refreshed from the surface only before a blit reads it.
   `NM_V2_ROT_DIRECT_SWAP=1` swaps the turns.
54. `0054-rot-direct-render-area.patch`: a turned landscape pass takes its render area (`renderTargetWidth/Height`)
   turned too; left landscape, the pass covered only 1600x1600 and the rest of the screen was never drawn.
55. `0055-rot-direct-turn-b.patch`: the A2D turn 3 maps to `TURN_B` (booted: `TURN_A` drew landscape upside down).
56. `0056-rot-direct-default.patch`: landscape passes are drawn turned into the panel surface by default (0053-0055,
   booted on the Tab S9); `NM_V2_ROT_DIRECT=0` turns it off.
57. `0057-tex-pool-size-classes.patch`: in the compositor, pool-eligible textures are allocated rounded up to a size
   class an eighth of the next power of two apart (at most a quarter more, under the 32 MiB single-texture cap), and
   a pooled texture of the request's class serves it, Private UBWC ones with no CPU view included (their flag init
   and colour clear run on the GPU timeline); a single-slice UBWC texture in a larger BO is colour-cleared like an
   exact-size one (`metal-plan` `ubwc_flag_init_target`). backboardd asked for a render target a little taller on
   nearly every frame of a sheet animation, so a freed one never fit. `NM_V2_TEX_POOL_CLASSES=0` turns it off.
58. `0058-tex-pool-compositor-cap.patch`: on iOS with size classes on, the compositor's texture pool holds 256 MiB and
   128 textures (was 128 MiB and 64, sized for 16 GiB tablets; backboardd keeps two to four of each 20-32 MiB class
   in flight during a sheet animation). `NM_V2_LOG_BO_POOL=1` also logs texture pool misses to iOS's log
   (`nmv2-texpool miss#N bytes= class= layout= fmt= WxH cpu= idle=count/cap idle_bytes=bytes/cap largest_idle=`).
59. `0059-tex-pool-grow-take.patch`: in the compositor a texture takes the smallest idle pooled texture up to twice its
   size (under the 32 MiB single-texture cap), Private UBWC ones too but never a whole multiple of the layout. The
   0058 miss log (p58) showed backboardd's misses were RGBA16Float UBWC render targets growing every frame while a
   sheet opens, with the pool a third full. Off with `NM_V2_TEX_POOL_CLASSES=0`.
60. `0060-tex-pool-cap-class.patch`: in the compositor, Private UBWC render targets with no CPU view of 8 MiB and up
   get a BO of the pool's single-texture cap (32 MiB) and take any idle one up to it (a request that divides the
   cap exactly keeps its class). p59's misses were these: an 8-16 MiB request found only 32 MiB idle textures, or a
   growing sheet outgrew every idle one. Off with `NM_V2_TEX_POOL_CLASSES=0`.

Runtime-independent OneiOS iOS 27 hooks (`BacklightMode.inc`, `DisplayWide.inc`, `ScreenRecord.inc`,
`DisplayLinks.inc`, `SnapshotFormat.inc`) are compiled alongside the upstream frontend via
`userland/metal/nativemetal/OneiOSHooks.mm` using target addresses from `userland/metal/hooks/<target>.json`.

## Build and fallback commands

```sh
# Fetch pinned sources
scripts/setup/get-references.sh UniXNU-NativeMetal mesa-unixnu

# Run UniXNU/NativeMetal Rust workspace + VirtGpuChannel unit tests on the host
oneios-tool build guest nativemetal test

# Build default UniXNU/NativeMetal bundle + NGPUADD2 boot addon for iOS 27.2.1 (24B156)
oneios-tool build guest metal --build 24B156

# Explicit fallback to metal2vulkan-rt + Turnip
oneios-tool build guest metal --build 24B156 --metal-rt
oneios-tool build all --profile 24B156 --metal-rt
oneios-tool release VERSION --skip-tests --metal-rt
```

## Rollback and device validation

- Pass `--metal-rt` (or `--metal-runtime rt`) to `build guest`, `build all`, or `release` to revert to
  `metal2vulkan-rt` + Turnip at any time.
- **Validation status:** host-tested (Rust workspace + `VirtGpuChannel` A750 tests + `oneios-tool` suite)
  and cross-compiled/signed/macho-checked for `arm64e-apple-ios27.0` (`24B156`); **not yet phone-booted**
  on an S24 Ultra. Per the S24 Ultra default-flip rule, run an A/B phone boot comparing `frame:`, `touch:`,
  and `thermal:` lines before publishing a tagged release with this default.
