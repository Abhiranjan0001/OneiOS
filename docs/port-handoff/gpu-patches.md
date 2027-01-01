# Native GPU patch inventory

The [Rust builder](../../tools/oneios-tool/crates/oneios-tool/src/build_ikernel_gpu.rs)
uses the [1a7bdada source lock](https://github.com/tiann/iDroid/blob/1a7bdada05131e92e64c99215f5cbeb6381c6528/gpu/sources.lock). Keep host, compiler, library, recorder,
Vulkan shim and guest headers on the same checkout. Build and deployment
are separate. Keep the previous matching set for rollback.

## Replay and verify

With [native build prerequisites](../build/ikernel.md), prepare disposable
sibling repositories under `out/ikernel-cache/gpu/src`. The builder can
reset these copies. Keep work and local patches elsewhere.

```sh
oneios-tool build ikernel gpu --gpu-parts sources
REIMS_VGPU_SRC="$PWD/out/ikernel-cache/gpu/src/reims-vgpu" \
  cargo test --locked --manifest-path runtime/ikernel-gpuhost/Cargo.toml --test wire -- --ignored
cargo test --locked --manifest-path tools/oneios-tool/Cargo.toml -p oneios-tool turnip_overlays
```

1. Preserve the sibling name `metal2vulkan` for Cargo overrides. Reims
   Android preparation extends Linux configuration before `refs/idroid/base`.
2. Apply the upstream [series](https://github.com/tiann/iDroid/pull/2130)
   in manifest order, then numbered [runtime](../../runtime/ikernel-gpuhost/patches)
   and [userland](../../userland/metal/ikernel-patches) mail patches in
   filename order. Never sort upstream entries or combine patches. Retire
   superseded overlays individually and document replacements in the
   [Reims mapping](../../runtime/ikernel-gpuhost/patches/reims-vgpu/README.md) and [Metal2Vulkan mapping](../../runtime/ikernel-gpuhost/patches/metal2vulkan-base/README.md).
3. Each patch must produce a commit. Verify `git rev-list --count refs/idroid/base..HEAD`
   in each patched checkout. A mismatch can indicate a silently skipped
   three-way application. Fix the individual patch or manifest and replay.
4. For independent verification, set `IDROID_GPU_SRC` to a fresh directory,
   repeat source preparation and compare `git rev-parse 'HEAD^{tree}'` per
   repository. Set `REIMS_VGPU_SRC` accordingly. Reuse requires a clean
   tree, matching applied HEAD and a stamp covering the pin, preparation
   and all series.

## Snapdragon S22 Ultra integration

| Source | Manifest | Runtime | Userland | Total |
| --- | ---: | ---: | ---: | ---: |
| [Reims 3b899cbd](https://github.com/steelbrain/reims-vgpu/commit/3b899cbdf39314775630789ea9969b660c89e82a) | 55 | 28 | 3 | 86 |
| [Metal2Vulkan 2d78d33a](https://github.com/steelbrain/metal2vulkan/commit/2d78d33a4aeacb7a25ba39c3d42dea265a008d6a) | 92 | 34 | 12 | 138 |
| [Mesa fe24cbae](https://gitlab.freedesktop.org/mesa/mesa/-/commit/fe24cbaefe403aad62f8f4705612a68cbf68cc9a) | 2 | 13 | 0 | 15 |
| [libadrenotools](https://github.com/bylaws/libadrenotools/commit/8fae8ce254dfc1344527e05301e43f37dea2df80) | 0 | 0 | 0 | 0 |

[#633](https://github.com/akshaynexus/OneiOS/pull/633) kept the December 26 pins. It adapted rendering 0010–0013 separately
for texture decode, heap pipelines, raster ordering and the driver table.
0004 uses the current `OverCopy.layout` fixture. Metal2Vulkan reached
`b4f4a269e14a895b4d05ad88d1a657938a9ba3e0` and Mesa with Turnip 0012–0013
reached `4c075deda0533a112553d1b7b62f1774613a007d`. Linux built Android
Reims and Turnip. Texture, color-input, copy and driver tests passed.
These builds did not establish a phone boot.

## GPU compatibility at the December 26 iDroid update

Two Linux replays after the [Reims and Metal2Vulkan rebase](https://github.com/tiann/iDroid/commit/4c043594) produced
these trees **before** the S22 Ultra additions. Reims includes Android
preparation. Counts below are manifest + runtime + userland.

| Source | iDroid + runtime + userland | After manifest | After local patches |
| --- | --- | --- | --- |
| [Reims 3b899cbd](https://github.com/steelbrain/reims-vgpu/commit/3b899cbdf39314775630789ea9969b660c89e82a) | 55 + 28 + 3 | `96fc0d42ab49ac13ede4462e140056cbfbc02d3b` | `03b3a67efdb57f771353b12060b0bf53378758cc` |
| [Metal2Vulkan 2d78d33a](https://github.com/steelbrain/metal2vulkan/commit/2d78d33a4aeacb7a25ba39c3d42dea265a008d6a) | 92 + 34 + 8 | `496ed930ffbb046ab09e11b72f86a3b8c6606813` | `5e8aee7d9a5aba68dd7856e42114e368fc9061ae` |
| [Mesa fe24cbae](https://gitlab.freedesktop.org/mesa/mesa/-/commit/fe24cbaefe403aad62f8f4705612a68cbf68cc9a) | 2 + 11 + 0 | `292df56e7017de2ffe70d610b6e437866d386b0f` | `b4dfe6e3684d71e3d604b9f07cc27a5652f7b5b6` |

Unpatched libadrenotools produced `be9ea825da63c65c0ff1e412df1ee6cb155a17c6`.
PanVK uses the separate OneiOS Mali profile. Linux passed Android Reims
checking, 143 GPU host tests and the wire header comparison.

## GPU compatibility at the December 21 iDroid update

The [iDroid 40914818 lock](https://github.com/tiann/iDroid/blob/409148180bd899feae6a7394d98bbe96addc552f/gpu/sources.lock) includes the [December 21 rebase](https://github.com/tiann/iDroid/pull/4215).
Upstream covered [Maps](https://github.com/tiann/iDroid/pull/4083) and [XR10](https://github.com/tiann/iDroid/pull/4099). [ReplayKit](https://github.com/tiann/iDroid/pull/4075) and [AirPlay](https://github.com/tiann/iDroid/pull/4136)
used Metal entries 86 and 92 for both explicit YCbCr planes and 32-bit
conversion where bounds permit. Retain two-plane and Main10 adaptations.
At this pin [OneiOS #472](https://github.com/akshaynexus/OneiOS/pull/472) supplied [S23 Ultra](../../runtime/ikernel-gpuhost/patches/metal2vulkan/README.md#ordered-input-barriers-on-the-galaxy-s23-ultra)
0041–0042 separately. Check the [migration table](../../runtime/ikernel-gpuhost/patches/metal2vulkan-base/README.md) before reusing them.

### Verification

| Component | Upstream base | iDroid | Runtime | Userland | Patches |
| --- | --- | ---: | ---: | ---: | ---: |
| [Reims](https://github.com/steelbrain/reims-vgpu/commit/e343e4c18365b9e0fcd17b6f6b4bdc8f9fa9fbf1) | `e343e4c1` | 56 | 24 | 3 | 83 |
| [Metal2Vulkan](https://github.com/steelbrain/metal2vulkan/commit/e57bd01c3643bb89bf70814d7563ec0b1d899fa2) | `e57bd01c` | 92 | 37 | 8 | 137 |
| [Mesa Turnip](https://gitlab.freedesktop.org/mesa/mesa/-/commit/fe24cbaefe403aad62f8f4705612a68cbf68cc9a) | `fe24cbae` | 1 | 11 | 0 | 12 |

| Component | End of manifest | After local patches |
| --- | --- | --- |
| Reims | `8876856c6500fc1d6ade6fbb5545b1ecb28a7572` | `595d57de933f2a153cc1439156a72b587e880a89` |
| Metal2Vulkan | `6d9b25bdfaeaeef5693a9042a3c4e133778fbfca` | `11b81db9d9898b09823f70d64e41f78333b31811` |
| Mesa | `91a6dd8d579d2aac3cb0e64817798cbaca0dbe6d` | `10c68ecfb9c3014b0b11a5c22198a697e0f74b7c` |

Wire comparison passed. Run translator tests serially (`--test-threads=1`)
because parallel tests interfered with the relocation counter. The run
passed 2,792 translator and 395 runtime tests (18 and two ignored).
The [build](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/gpu-patches.md#verification) produced `metalroute`, `metalrecord`,
`metalxr` and a signed 79-object wire-v3 bundle. All 91 Vulkan tests for
fetch, pass counts and two-plane rendering passed on lavapipe and the
Radeon RX 6900 XT / GeForce RTX 2070 SUPER run.

## GPU compatibility at the December 20 iDroid update

The [60710777 lock](https://github.com/tiann/iDroid/blob/60710777dd401b5d7846961d7ba6aebc6b7b0851/gpu/sources.lock)
and [port notes](idroid-225b97ce.md) cover a [cache of permanent pipeline failures](https://github.com/tiann/iDroid/pull/3663),
[fewer cold-boot pipeline cache rewrites](https://github.com/tiann/iDroid/pull/3005), [cached clean chunks for slow Shared reads](https://github.com/tiann/iDroid/pull/3006)
and [single-sample 2D render attachments in the Metal test model](https://github.com/tiann/iDroid/pull/3903).
PanVK alone avoids AFBC color images after 16×16 tile noise on Mali icons ([#3818](https://github.com/tiann/iDroid/pull/3818)).
Six Metal overlays changed. 0005 aligns `MTLTextureUsageUnknown` swizzle
checks in `texel_view`, `unstored` and `metal_usage`. The swizzled render
target test passed on `7135d4ca` and the bundle included `clock_icon_ticks.o`.

## GPU compatibility at the December 18 iDroid update

The [iDroid ab9709aa source lock](https://github.com/tiann/iDroid/blob/ab9709aa20dbaf95ee869b212f636d0078855cc0/gpu/sources.lock) added unpatched PanVK. Three Reims
patches were rebased and userland 0003 gated [iDroid #3422](https://github.com/tiann/iDroid/pull/3422) presents on
`IKERNEL_QUEUE_DISPLAY=1`. Thirteen Metal patches changed and upstream
replaced runtime 0025. All 207 Reims and Metal patches applied (trees
`da97ad8c` and `89244936`). Mesa stayed unchanged and was not replayed.
Host builds, 85 runtime tests and Android Reims checking passed without
linking Android or booting. See the [port notes](idroid-ab9709aa.md).

## GPU compatibility at the December 16 iDroid update

The [iDroid c554e1d0 source lock](https://github.com/tiann/iDroid/blob/c554e1d05e7e70794c91dd455c6fee82175e46c1/gpu/sources.lock) used the same bases as December 18
and 20. Compare the series counts at each revision.

| Source | Dec 16 replay | Dec 18 | Dec 20 |
| --- | --- | --- | --- |
| [Reims](https://github.com/steelbrain/reims-vgpu/commit/35ae0d81e4ed4563c852cbee201f7913cca32817) `35ae0d81` | 35 + 21 + 3 | 54 + 21 + 3 | 64 + 22 + 3 |
| [Metal2Vulkan](https://github.com/steelbrain/metal2vulkan/commit/13d88d6e636b3b8052906604d8ec29a11eb212ec) `13d88d6e` | 47 + 26 + 5 | 98 + 26 + 5 | 114 + 26 + 5 |
| Mesa `fe24cbae` | 1 + 11 + 0 | 1 + 11 + 0 | 1 + 11 + 0 |

[Two 149-patch replays](https://github.com/akshaynexus/OneiOS/commit/263510c3792b452d2b9520f2282359663b745f3e)
matched the archive at `ddf60149`, `944af2d2` and `10c68ecf` respectively.
[Later 0026](https://github.com/akshaynexus/OneiOS/commit/e7ddb8848aef5c8bba9959dbc1a244c691af7de8)
raised the Metal count from 78 to 79. Driver tests covered 65 IDs across
seven versions. Linux cross-built library, compiler, signed bundle and
108 guest tests. The [December 16 S24 Ultra run](../gpu.md#s24-ultra-swap-pacing) used `a4b53295`.

- Reims prepared 286 Android sites. 0008, 0009 and 0020 moved upstream.
  Keep 0010's Main10 check, KMS, queues and Turnip adaptations.
- All 47 Metal entries replaced 23 local substitutions. Use the workaround
  table, cache shader-dump settings and handle device loss for timeline
  and sync-file waits.
- The [Vulkan shim](https://github.com/tiann/iDroid/pull/1550) links `vulkan_adapt.c` with `vulkan_shim.c`.
  Mesa combines upstream Gralloc modifiers with local mapper and memory work.
- The Rust [host](../../runtime/ikernel-gpuhost/src/host.rs) uses [peer disconnect notifications](https://github.com/tiann/iDroid/pull/1829) with timed
  fallback. [Heap texture queries](https://github.com/tiann/iDroid/pull/2124) prefer direct C with control-ring
  fallback. Unlike the upstream [context-close fix](https://github.com/tiann/iDroid/pull/1989), OneiOS closes
  context before releasing final blocks and quarantines refused blocks.

### XR filter arithmetic

[Reims patch 0022](../../runtime/ikernel-gpuhost/patches/reims-vgpu/0022-ios-preflight-private-xr-srgb-textures.patch) preflights BGR10_XR_sRGB textures including private
shared-surface backing (56 patches, tree `d4da5f00`). [Reims 0023](../../runtime/ikernel-gpuhost/patches/reims-vgpu/0023-ios-decode-xr-capture.patch)
decodes refused wallpaper capture on the GPU. Tree `f17c52c1` produced
a signed arm64e bundle with 171 passing order and lifetime checks.

Historical Metal 0025 skipped inactive XR math on fixed texture slots with
constexpr fragment samplers, keeping samples outside the branch to preserve
derivatives. Tree `1257ef51` used cache semantics 2479. Ninety host tests
passed, three Mac compiler tests skipped. [OneiOS Metal2Vulkan 0026](../../runtime/ikernel-gpuhost/patches/metal2vulkan/0026-lower-undefined-arena-pointer-phi-inputs.patch)
maps undefined or poison threadgroup arena pointer phi operands to offset
zero for `PhotosPosterProvider` MPS `cnnConvArray`. Defined null remains
private-arena only.

### S24 Ultra validation

On December 15, 2026 an SM-S928B ran iPhone18,2 24B156, installed 0.1.92,
with the `c5efe1f5` GPU migration and unchanged image and settings.
[Build and test records](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/gpu-patches.md#xr-filter-arithmetic) show matching
replays on all four trees including `--src` checkout (Reims `e53d5850`,
Metal `188e6df2`, Mesa `ce317f95`). The xtool build passed 15 dynamic ELF
checks. A V54 fixture needed `RUST_TEST_THREADS=1` after `Text file busy`.
Lavapipe passed three Main10 and five Metal cases without the optional
validation layer. Wait-failure injection timed out before observing the
GPU wait. Three scanout Clippy warnings remained.

1. Replacing 12 GPU files, then adding the [previously tested Rust kernel and xnuhost](idroid-next.md),
   produced two visible boots. Both hit camera shader prewarming assertions.
   The first Control Center open interval was 208.846 ms, the second
   interrupted. Enforcing One UI returned in 73 s both times.
2. The [Reims serializer](https://github.com/steelbrain/reims-vgpu/blob/35ae0d81e4ed4563c852cbee201f7913cca32817/guest/bundle/src/RgfxSerializer.cpp) batches buffer creates. Rejecting command 516
   blocked the next compute post, causing `MPSMatrixCholeskyPivot` and
   `create did not fit the ring` in cameracaptured. The [batch gate](../../runtime/ikernel-gpuhost/src/rgfx.rs)
   accepts the 48-byte record with normal context checks. Mixed
   create/destroy and all 239 wire IDs passed after reproducing the failure.
3. Rebuilding `oneios-tool build ikernel gpuhost --out out/gpu-c5` and
   updating only `bin/ikernel-gpuhost` (`7729d13cf7d5`) fixed prewarming.
   Kernel `17d00666fb0d`, xnuhost `401b4a733b76` and Reims `57aff2b404b6`
   stayed fixed.

| Corrected boot | Evidence |
|---|---|
| Display | Six direct gralloc buffers, 1440×3120, modifier `0x0500000000000001`, Turnip and 120000 mHz KMS. First content 12.93 s. All 3,099 presents succeeded. |
| Camera | One launch and same-client GPU completions without SIGTRAP. Earlier `postDemosaicProcStage_dotFix` slot 3 refusal remained. Preview, capture and recording unverified. |
| Interaction | Guest confirmed both Control Center cycles. Longest first-open interval 88.328 ms. All 600 moves in 5 s. Three windows delivered 359 frames in 3.02 s (118.87 FPS), no drops or release waits, 43.340 ms maximum KMS gap. |
| Health | Three HangTracer records for one 0.54 s launch stall. No watchdog kill, jetsam or crash. Peak 97.0 °C SoC and 43.9 °C case with thermal protection active. |
| Return | Enforcing One UI in 77 s. After USB loss, paired wireless ADB confirmed the same device and staged hashes. Restoring 14 originals and reapplying the installed V54 kit matched all phone sums and 31 backup files, `session none returned` and `ready 1`. |

Temperature, gesture cadence and cache state varied. For an authorized
comparison on an already running session, wait for first content and two
fresh thermal samples with headroom. Use a private output directory `D`
and matching dyld cache `CACHE`. The [original run](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/gpu-patches.md#s24-ultra-validation)
records switch and rollback details.

```sh
oneios-tool phone ikernel transitions control-center --cycles 2 --period-ms 2200 --unlock --save "$D/cc.log"
oneios-tool phone ikernel bench --seconds 5 --save "$D/touch-full.log"
oneios-tool phone pull-log "$D/ios" --native --keep --dyld-cache "$CACHE"
oneios-tool phone ikernel transition-evidence "$D/ios/ioslog.txt"
oneios-tool phone log --save "$D/boot-end.log" --grep 'guest ready:|thermal: sample-ms|ikernel: framebuffer:|panic:|fatal:|kernel lock'
```

## Original source pins

At [3bf37771](https://github.com/tiann/iDroid/blob/3bf37771725bf09e4e95c1e4a2e5e5575ac6e889/gpu/sources.lock) iDroid carried 20 Reims and 38 Metal patches. Mesa and
libadrenotools had no upstream patches. The [original inventory](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/gpu-patches.md#original-source-pins)
retains exact filenames, changed paths and per-patch Git counts.
The numbers below apply only to this snapshot.

| Upstream | Source URL | Commit |
| --- | --- | --- |
| reims-vgpu | https://github.com/steelbrain/reims-vgpu | `abc5591f05303feed659d4236edfdef15c03aec7` |
| metal2vulkan | https://github.com/steelbrain/metal2vulkan | `ea3ae5c095719234b213ec521b67e16b5dffc6d5` |
| libadrenotools | https://github.com/bylaws/libadrenotools | `8fae8ce254dfc1344527e05301e43f37dea2df80` |
| mesa | https://gitlab.freedesktop.org/mesa/mesa.git | `fe24cbaefe403aad62f8f4705612a68cbf68cc9a` |

## reims-vgpu

| Patches | Purpose in order |
|---|---|
| 0001–0004 | Resolve sibling Metal checkout, supply missing Bionic/libc APIs, map small host pages and use Android ANativeWindow. |
| 0005–0008 | Skip reached command-buffer waits, find the compile helper by library name, expose an A15 profile and adopt GPU texture layout. |
| 0009–0012 | Rotate landscape backdrops (iDroid #976), identify display images for early release, use committed metallibs without Xcode Metal and forbid shader writes to YCbCr planes. |
| 0013–0016 | Log device refusal, replace a drawing window, map two-plane `YCBCR8_420_2P` (500) and declare escaped noncoherent imports for Coherence. |
| 0017–0020 | Reserve one pool worker from any process's compiles, defer compute creation to dispatch, sync bound/index/texture bytes separately and announce copy writes before texture import. |

Local [Reims 0016–0019](s26-compile.md) added Adreno 840 background heap
reclaim, deferred overlapping speculative renders under pressure, extended
reclaim to Android Turnip with thread retry, then checked single speculative
finishes and reclaimed during compilation.

## metal2vulkan

| Patches | Purpose in order |
|---|---|
| 0001–0004 | Record skipped Qualcomm fills as updates, isolate driver pipeline faults, diagnose rejected pipelines with `M2V_DUMP_SPIRV` and clear unloaded colors. |
| 0005–0008 | Enable ordered attachment reads, barrier on first load-to-read, isolate single-sample loads with multiple color attachments and use primary alpha for BGR10_XR without dual source. |
| 0009–0012 | Clear extended range to Metal zero, fetch RGB10A8_2P_XR10 alpha by input attachment, persist 25% cache growth and permit untimed devices without clock calibration. |
| 0013–0016 | Split unordered fetch draws per triangle, extend primary-alpha blending to multiple colors, limit two-subpass inputs to Qualcomm and barrier only the first ordered read. |
| 0017–0020 | Remove five requirements for Mali-G715 and Mali-G2 Ultra NX, sample mixed-use YCbCr, provide `M2V_SMALL_FLOOR` and lower uncovered two-plane and BGR10_XR blends in fragments. |
| 0021–0024 | Store BGRA8 through RGBA8 views, add unblendable single-sample R32Float via ordered reads, drop `shaderOutputViewportIndex` for PowerVR C-Series and compile pass-refused packed R10/RG10 pipelines. |
| 0025–0028 | Hold YCBCR8_420_2P as R8/RG8, use Vulkan memory model for volatile images where available, reject compressed attachments and guard unowned descriptors without native nulls. |
| 0029–0032 | Import noncoherent Mali host pointers through Coherence, refresh Shared textures on announced writes, fetch through `VK_EXT_shader_tile_image` and mark helper reads undefined. |
| 0033–0036 | Blend two-plane XR10 masks without ordered reads, drop `logicOp` and `dualSrcBlend` requirements and render RGB8_444_2P then RGB8_420_2P via floating-point backing. |
| 0037–0038 | Use two subpasses for single-color proprietary Qualcomm inputs (#890). Convert narrow unsigned values in wider containers to float via signed conversion for Adreno 750 u8/u16 comparisons (#957). |

## Mesa and Turnip overlays

[Local patches](../../runtime/ikernel-gpuhost/patches/mesa) 0001–0004 adapt
[hosted Adreno 750 fixes](https://github.com/akshaynexus/OneiOS/commit/0cc96d48)
for Control Center and Liquid Glass to `fe24cbae`. Their hosted counterparts
under `userland/metal/` use the same basename without the number.

| Patch | Contract |
|---|---|
| 0001 | `FLUSH_PER_OVERLAP` for dynamic feedback and input attachments without raster order |
| 0002 | Re-dirty feedback at pass start, keep split passes in sysmem, invalidate UCHE and clean blit cache before dynamic reads, disable GMEM for feedback loops and preserve end-rendering flushes. |
| 0003 | Flush CCU before sysmem `BLIT_EVENT_CLEAR`. End cleared or blitted passes with `FD_CCU_CLEAN_BLIT_CACHE`. |
| 0004 | KGSL hunks avoid BGRA8 double swaps and swapped clears, use exact texels for unpadded linear surfaces and keep memoryless attachments in GMEM. |
| 0005–0010 | Bound NIR alias scans and hinted loops, support IMapper5, limit [IR3 indirect expansion](turnip-loop-expansion.md), grow [scratch](turnip-scratch.md) safely and release partial cache probes. |
| [Turnip 0011](../../runtime/ikernel-gpuhost/patches/mesa/0011-turnip-block-emulated-timeline-wait-any.patch) | Block at most 1 ms on the first emulated timeline between full-set checks. Return immediately on expired unsubmitted probes. Keep native multi-wait. Tree `10c68ecf` passed 18 deadline, wake, pending work, native and loss checks. |
| [Turnip 0012](../../runtime/ikernel-gpuhost/patches/mesa/0012-turnip-count-written-colour-targets.patch) | Count through the last written target. Two extra iOS targets cost fill even with empty write masks. Applies across Turnip. Heavy GPU job mean fell 7–10% on SM-S908U1 Adreno 730. |
| [Turnip 0013](../../runtime/ikernel-gpuhost/patches/mesa/0013-turnip-read-raw-tables-through-the-texture-unit.patch) | Route reorderable raw fragment reads through buffer descriptors to cache small argument tables. Mean fell a further 6–7%, about 11% on lock screen. Default on Adreno 730 only. `TU_RAW_WINDOWS=1` or `=0` overrides on A7xx. |

## Build products

Use the [GPU build guide](../../tools/oneios-tool/commands/ikernel.md) and
the Rust builder. The [original iDroid flags and watch procedure](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/gpu-patches.md#how-idroid-applies-and-builds-them)
describe the old upstream scripts.

| `--gpu-parts` | Result |
|---|---|
| `lib` | Android API 33 AArch64 `libreims_vgpu.so` and `reims-vgpu-compile` with committed metallibs and LLVM archiver |
| `host`, `record` | C++17 reference GPU host links Reims, Media NDK, native window, Android and static C++ with runpath `$ORIGIN/../lib:$ORIGIN`. C11 recorder uses Reims and `$ORIGIN/../lib`. Build the Rust host separately with `oneios-tool build ikernel gpuhost`. |
| `bundle` | Signed arm64e iOS bundle (default `IOS_MIN=27.0`), C++17 and ARC, dynamic lookup with Metal, Foundation, IOKit, IOSurface and IOGPU stub. Check the wire-version marker. |
| `bundle-mac` | Universal arm64e/arm64 bundle via Xcode or Linux and a full Mac SDK |
| `driver` | API 29 libadrenotools hooks, Vulkan shim and Android API 33 KGSL Turnip via Meson and Ninja. A prebuilt `TURNIP` requires nonempty `TURNIP_NOTICES` with version, copyright and licenses. Keep `LICENSES.txt` with the artifacts. |
