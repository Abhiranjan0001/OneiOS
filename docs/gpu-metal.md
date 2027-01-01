# Metal plug-in build and integration history

[Graphics and display](gpu.md) · [Device coverage](../README.md#devices) · [Guest kernel](gpu-kernel.md) · [RT bridge](../userland/metal/rt/README.md)

## 7. The Metal plug-in (`userland/metal`)

For hosted XNU, [build the guest bundle](../userland/metal/README.md)
with `oneios-tool build guest metal --build 24B156`. The default is now
[NativeAdrenoMetalV2](../userland/metal/nativemetal/README.md). This
chapter covers shared hooks and the **Turnip alternatives**, including
older release evidence. Check [which backend is installed](gpu-paths.md)
before interpreting logs. Preserve the existing engine, image and data
when asked to boot. A downgrade requires owner approval.

### Build and load the bundle

[Guest selection](../tools/oneios-tool/crates/oneios-tool/src/build_guest.rs)
uses `out/guest-<build>` by default, with `-rt` or `-legacy` for the
corresponding fallback. `NativeAdrenoMetal.bundle` contains `Info.plist`,
`NativeAdrenoMetal` and `oneios-target`. Only Turnip builds add
`libvulkan_freedreno.dylib`, opened by path. The original bundle named
`org.blu-sharky.NativeAdrenoMetal`, principal `NativeAdrenoMetalDevice`,
minimum iOS 27.0.

1. Match the [guest toolchain](build/guest.md), target cache and
   [hook file](#quartzcore-hook-identity). Preserve pinned upstream series
   and apply each patch separately. Both stage functions refuse unknown
   shared-cache addresses.
2. [Turnip staging](../tools/oneios-tool/crates/oneios-tool/src/build_metal.rs)
   copies the Droid-VM tree to `out/metal-rt/root` or `out/metal/root`.
   Meson builds `freedreno` with Darwin KMD for `arm64e-apple-ios27.0`.
   The bridge links `libadreno_metal_bridge.a` through `RustPacBoundary.c`
   callback trampolines. The `624bab3` frontend may fail to link if it
   needs RT's barrier or swizzle ABI.
3. The [shim directory](../userland/metal/shim/) routes clang through
   `ios-clang`/`ios-ld`, signing through `oneios-tool ios codesign` and
   strip/nm through the linker toolchain. Other SDK questions go to Xcode
   on macOS. Keep `SDKROOT` unset for host build scripts. Staging adjusts
   build compiler, Ninja jobs, Rust timeout and compiler-supported
   `-Wno-error=unused-but-set-global` (clang 23, absent on Apple clang 21).
   See the [flex 2.6.10 fix](gpu-kernel.md#camera-pipeline-failures).
4. Source and patch stamps guard staged Mesa and metal2vulkan. Changes to
   recorded SDK, compiler, archiver, strip or Turnip script inputs recreate
   the Meson build directory. A copied Ninja tree pointing at another
   `.cache/mesa-work` can silently omit patches, as with fast queue on
   December 12. The builder checks the Meson source too.
5. Check `NativeAdrenoMetal.check.txt`, `.build.json` (pins, SDK, cache,
   sizes, CDHashes) and `.runtime`. `oneios-tool ios macho-check` uses guest
   stubs when available, SDK stubs otherwise. Verify [trust and selection](gpu-kernel.md#add-on-selection-and-trust)
   separately. A matching source tree alone cannot establish trust.

The original staged plug-in omitted the Mac simulation's `TurnipReplay.h`
and `build/prime-list.txt`, so no prefix replay or shader priming.
`adrenoprobed` stayed in `build/adreno-metal-plugin27/`. The
[November 11–12 build comparison](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/gpu-metal.md#L412-L433) records sizes and CDHashes.
Linux SDK 26.5/clang 23/ld64-956.6 and Xcode 27.2/clang 21/ld-27106.1
produced different binaries using the same `24A446` stubs. Signing the
same dylib both ways produced identical bytes. The Mac build (Rust 1.98,
4,723 stubs, warm crates) took 6 min 12 s. Of 5,892 Turnip imports, 259
bound to guest stubs and 5,633 weak entries to self. No guest load was
tested then. [0031 and later evidence](gpu-kernel.md#read-load-failures-in-order)
cover the mount, dyld and AMFI.

### Hosted Turnip patch order

Use [`MESA_PATCHES`](../tools/oneios-tool/crates/oneios-ios/src/metal.rs),
after `scripts/data/adreno-compiler-inputs.json`. The hosted list now has
20 local entries in [userland/metal](../userland/metal/) and
[rt/patches/mesa](../userland/metal/rt/patches/mesa/) (searched first).
The [earlier snapshot](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/gpu-metal.md#L178-L205) at `cecc0e9` had 30 Droid-VM patches
and 13 local. [iKernel uses another series](gpu-measurements.md#native-android-gpu-port-26-december-2026).

| Entries | Purpose |
| --- | --- |
| 1–3 | Turnip init trace, [idle BO cache](gpu-kernel.md#turnip-and-metal2vulkan-retention), splits only at command-buffer boundaries (Droid-VM `fb9fb47`). |
| 4–7 | A8xx clears unused `SP_xS_BASE` (Mesa `78fd465c`), disables FS texture prefetch, invalidates graphics/compute bindless state. A830 gen1 doubles per-wave private allocation per SP (Mesa `791d6d0f`, QCTDD10982019). |
| 8–11 | GMEM mutable swap, unpadded attachments, no `BLIT_EVENT_STORE_AND_CLEAR` on nonmutable swapped linear views. Lazy mappability, `map`/`idl`/`act` names and GPU read-only flags. Reset `alloc_high=false` and align descriptors to 64 bytes (Mesa `cd38201d`). Preserve dynamic feedback checks on A750. |
| 12–13 | A750 flushes CCU before `tu7_emit_subpass_clear` and cleans BLIT at `tu6_sysmem_render_end` when `sysmem_blit_dirty`. Override `TU_DRAW_STATE_PRIM_MODE_GMEM` with `FLUSH_PER_OVERLAP` for non-raster-order dynamic feedback/input draws. |
| 14–17 | Refresh and report live client VA (emiliauh/OneiOS `fa97c5b76`). Split BOs over 128 MiB (260 MiB FigMetalAllocator heap). Report VA versus RAM cap, size and holdings on refusal. |
| 18–20 | Reject impossible barrier wave counts without process exit. Avoid inflating dual-wave branch depth on workgroup-uniform paths (`MPPGainMapMax`, 1,024 threads, depth 37). `TU_DARWIN_FAST_QUEUE=1` with ≥2 priorities can expose a second graphics queue and fence ring. |

### Legacy translation and mobile rendering

The legacy `624bab3` bridge used NativeMetal `b0d6a07`, AdrenoPM4,
NativeMetal patches 0001–0024 except 0020 and Droid-VM 0011–0038.
Rust 1.98 built std from `rust-src` for `arm64e-apple-ios` with fat LTO,
without an upstream lockfile. Local trace, pool, idle, shader and deadline
changes follow. Staging renames [0101, 0102 and 0110](../userland/metal/patches/metal2vulkan/)
to 90101, 90102 and 90110. The last gates the first two through
[ShaderFix.inc](../userland/metal/ShaderFix.inc), enabled by default since
November 25. `oneios-m2v-shader-fix=0` disables them. The series excludes
0103 (does not apply) and the historical 0104 (needed rebasing). Fixes from
hakios-arm64e-dada and orumanayurpanjayat-ux/OneiOS `d157b43` read indexed
tables over 4 KiB from a shared constant blob and lower cast and GEP pointers
into it. MercuryPoster otherwise needed 192 KiB per fiber. The device
fingerprint includes this switch, so changing it forces retranslation.

Upstream replaced the runtime (`28b6b0b9d`, `5d725aeec`). At `6462199fa`,
9,217 commits later, only NativeMetal 0009 of 51 patches applied. Of 120
touched files, 68 were gone. The 3,735-line bridge lost 47 runtime types.
The [RT port](../userland/metal/rt/README.md) implements the missing loader,
heap, archive, reflection, IOSurface and ABI behavior. The
[upstream audit](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/gpu-metal.md#L23-L55) records 2,981 old-runtime commits and every
candidate and conflict. These decisions affect memory.

- Adapt `89483d65c` to the 2 s idle trim (eight conflicting files) and
  keep local pool cuts. `ac9e2adf6` and successors conflicted with
  Droid-VM 0022 and needed `6ee9db2b6` (12 files).
- Leave out the free thread (`b8ed1b818`, five conflicts), desktop advance
  allocation, extra heap-budget reserves and unmeasured 68 MiB blocks.
  Legacy commits retain resources through completion and defer frees in
  `freed_memory.rs`. See [pool evidence](gpu-kernel.md#turnip-and-metal2vulkan-retention).
- RT-only preprocess pools need `VK_EXT_device_generated_commands`,
  absent on this Turnip. Validation replay, the 128 MiB single-cache
  policy and private arena above 16 KiB do not map to the legacy per-family
  `LIVE` caches and per-pipeline private BOs.

On this tile renderer, each split stores and reloads attachments.

- Legacy `load_op` maps Load/Clear/DontCare directly. Droid-VM 0021/0024
  maps DontCare and MultisampleResolve stores to `DONT_CARE`. [RT 0005](../userland/metal/rt/README.md#dontcare-stores-and-split-passes-2026-11-28)
  defaults off because later `LOAD` can lose prior draws.
- Memoryless images prefer `TRANSIENT_ATTACHMENT` and `LAZILY_ALLOCATED`
  (`has_lazy_bos`, `TU_DARWIN_LAZY_BOS`). Sysmem creates backing on demand.
  Droid-VM 0029 shares stand-ins across split passes.
- Legacy maps one encoder to one pass unless ordering requires barriers,
  tile dispatch, feedback, attached reads or shape changes. It does not
  merge adjacent encoders. Inspect `RP`. `tu_flush_for_stage` groups CP,
  BV and BR, waiting for idle unless source precedes destination. Narrower
  masks may save little between passes. Leave 0025 full barriers off.
- `TU_DEBUG=nocb` avoids BV/BR deadlocks (`int-261p`, `int-262`, `int-265`).
  Legacy `sheng-fb-bgra=1` also forced sysmem. RT lets Turnip choose.
  Forced `sysmem,nocb` left stale A750 layers. `oneios-sysmem=1` is an
  override, subordinate to `sheng-tu-debug=` or `/private/var/ngpu/tu_debug`.
  Avoid forcing `gmem`, `forcebin`, `nolrz`, `noubwc` or disabling BO/shader
  caches. The upstream build filters host `TU_`, `FD_MESA_`, `IR3_`, `NIR_`
  and `MESA_SHADER_` variables.

### QuartzCore hook identity

The [target records](../userland/metal/hooks/) carry the addresses,
option numbers, verified instruction words and derivation. The upstream
`iPad17,3` and `iPhone18,2` `24A446` caches share code addresses, but
iPhone `__DATA_DIRTY` and the query CFString are 0x4000 higher. Unchanged
iPad constants would write 16 KiB before the intended values. `24B156`
also moves the code. Never borrow hooks between builds.

| iPhone18,2 cache | UUID | Options / FP16 & EDR offsets | Headroom indices |
| --- | --- | --- | --- |
| [24A446](../userland/metal/hooks/iPhone18,2-24A446.json) | `77BC8C63-93DA-3E9B-BB9C-0BE2AF0C0E17` | 293 / +128, +156 | 21, 81 |
| [24B156](../userland/metal/hooks/iPhone18,2-24B156.json) | `78B55CFF-20F4-3A39-81AF-B6530B7E9789` | 300 / +129, +159 | 21, 81 |
| [24C69](../userland/metal/hooks/iPhone18,2-24C69.json) | `5ECB9505-32B9-32AF-BB5B-EEE0FF200944` | 300 / +129, +159 | 21, 83 |

For a local SystemOS cache, the [symbol audit](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/gpu-metal.md#L344-L411) used
`oneios-tool image apfs-copy`, `oneios-tool sym find` (`--no-index` for
data) and `oneios-tool sym dis`. Compare `_CARenderServerStart`,
`framebuffer_pixel_format` (`tbnz w8, #0`, `0x37000608`), `edr_headroom`,
`CADeviceIsVirtualized` flag, token and CFString, and `init_debug`
option and value tables. The BGRA branch applies only with `sheng-fb-bgra=1`.
Staging rejects unknown arm64e addresses, rewrites option offsets and
emits `ONEIOS_CA_RENDER_SERVER_START`, `ONEIOS_CA_DEBUG_OPTIONS`,
`ONEIOS_CA_OPTION_*` and `ONEIOS_CA_SCALER_*`. RenderBox, WebGPU and ANGLE
use caller paths via `dladdr`. The older `quartzCoreCallers` offsets only
read inside QuartzCore. The November 25 `24B156` cross-check passed on
host without a guest run.

[NativeMetalV2 hooks](../userland/metal/nativemetal/OneiOSHooks.mm)
and Turnip share BLControl, [display links and snapshot formats](gpu-pacing.md#animation-compression-and-pools),
screen recording and [DisplayWide.inc](../userland/metal/DisplayWide.inc).
`oneios-display-wide=1` requests `RGhA` via `CA_FORCE_FP16_FRAMEBUFFER=1`
and the option byte. Check `OneiOS display: half-float framebuffer asked`.

### Opt-in screen recording

Without AppleM2Scaler, replayd's clone can fail `IOMFBDisplay::copy_surface`
with `failed to copy main layer`, zero frames and `-5833`. With
`oneios-screenrec=1` (default off), [ScreenRecord.inc](../userland/metal/ScreenRecord.inc)
intercepts `IOSurfaceAcceleratorCreate`, `GetRunLoopSource` and
`TransformSurface` in backboardd. Other entries cannot pass the substitute
to Apple code. The QuartzCore service gate opens only for `cloneMaster`.

- Skip on non-arm64e, real service, missing scaler token/value or mismatch
  in any of three `adrp` + load/store pairs. `(token & 3) == 2` already
  marks libdispatch completion.
- Convert BGRA/RGhA to BGRA, 420v, 420f, x420 or xf20 across four CPU
  bands (one below 64 rows). Use BT.709, 2×2 box filtering on exact halves
  and nearest otherwise. Honor source and destination events and async
  run-loop completion.
- Check `OneiOS screenrec: CPU scaler installed` or `not installed`,
  `scaler path on (1 clone display)`, `first copy` and `cannot copy`.
  Every 600 copies compare waits, locks, copy, failures and recording rate.
  See [pixel tests](../userland/metal/tests/screenrec-core-test.cc).

### Turnip frontend and caches

[Frontend edits](../tools/oneios-tool/crates/oneios-ios/src/metal.rs)
forward texture swizzles, compute/render barriers and target-only barriers
to [RT](../userland/metal/rt/README.md). They calculate compressed row
lengths (4× ASTC 204 icon overread), preserve the idle timer under ARC and
resume Swift `__waitUntilCompletedAsync:` handlers. Check
`iosurfaceReadOnlyTextureAlignmentBytes` (16), `globalTraceObjectID`,
`returnType`, `arguments`, `isCompressed` and `tQuietProblems` for camera
failures. Non-arm64e accepts a non-null `_MTLDevice` regardless of class
size (NoNameBuilder `6f875ea6`, 528 on `20F66` vs 536 on iPadOS 17.7.11).

backboardd counts two-plane YCbCr and its own GPU-written surfaces in use
only from commit to completion. Other processes' windows retain lifetime
counts. `ONEIOS_SURFACE_USE` overrides `oneios-surface-use=written`.
`ycbcr` restores the earlier rule, `all` uses commands for all imports,
`life` keeps lifetime counts. Check `native-metal: surface use (written)`.
In `zm35` the earlier rule prevented HDR pool reuse. backboardd grew from
553+136 to 1,977+880 MiB in 30 s, then jetsam.

Keep these cache layers distinct.

- Translator records use `v1/<build>/`. A Turnip-only diff changes
  `pipelineCacheUUID` (`-Dtu-build-id` from revision and diff). Idle BO
  and submit-split patches each forced one NIR→ir3 recompile per pipeline
  on first use. Phone latency was unmeasured. `PrimeShaders.h` prefers
  `OneiOSTurnipBuild.h` (restored from `build/mesa-tu-ios27/oneios-tu-build-id.txt`)
  over per-link `LC_UUID` and skips 64-bit Mach-O archives and `tile_*`.
  [RT Vulkan checkpoints](../userland/metal/rt/README.md#vulkan-pipeline-cache-checkpoints)
  persist driver data independently.
- Clients prefer `$HOME/Library/Caches/<folder>/m2v` before `confstr`
  fallback for empty, unwritable or boot-cleared temp directories
  (`/private/var/mobile/tmp/`, `/var/tmp/`, `/tmp/`). Writable container
  temp directories stay intact. Check `oneios-gpu-text: ... cache Library/Caches/<folder>/m2v`.
  `oneios-client-cache=temp` opts out.
- At 60 s after backboardd's first render pipeline and after prewarm,
  `native-metal: shader cache` reports found, missing, written and both
  build IDs from `nmb_device_work_stats`, `nmb_runtime_build()` and Turnip.

[PrewarmSwitches.inc](../userland/metal/PrewarmSwitches.inc) defaults both
features off. `oneios-prewarm-max=N` sets `ONEIOS_PREWARM_MAX` to limit kept and queued states to 1–16,383
(default 1,024).

| backboardd option | Operation and evidence |
| --- | --- |
| `oneios-prewarm=1` | Journal full descriptors to `<cache>/prewarm2.log`, compact over 1 MiB. Use `NBFunction.sourceName` and `SOURCE@SPECIALIZED` for `newFunctionWithDescriptor:` (e.g. `VfxU10Xh`). Replay after 20 s at utility QoS with 4 ms spacing and yield to live requests. `native-metal: prewarm:` reports made/refused/kept and time. |
| `oneios-prewarm-archive=1` | Serve `MTLPipelineOptionFailOnBinaryArchiveMiss` from kept states or refuse and compile a copy with `binaryArchives=nil` on serial utility queue `oneios.prewarm.archive`. Remove successful keys to avoid double counting. Check `native-metal: archive asks` for hits, background builds and failures. |

Recording and prewarm came from YumikoHayamato/OneiOS `5da0d970`,
`64cf85c3`, `6b8d8b4d`, `d80d0198`, `72dc37cb` and `3d3e37f2`.
[November 29 verification](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/gpu-metal.md#L215-L269) covered Linux host and RT
cross-builds for `24A446` and `24B156`, without a phone boot.

### S24 Ultra evidence, December 6

These runs motivated fixes. The record lacks the planned boot12 and
boot14 comparisons. Keep [device validation](../CLAUDE.md#verification)
separate from host tests.

**Wallpaper gallery, [boot11](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/gpu-metal.md#L270-L296).** PosterBoard, MercuryPoster,
WeatherPoster and AegirPoster generated 207–573 short submits per 10 s
beside 10–15 ms backboardd frames. `top_us` fell to 648–845 µs against
9.65–9.96 ms, causing 4–9 descents per interval. Bridged pauses drove
`interval_us` to 229 ms. [Frame policy](../runtime/xnuhost/src/gpu3d_kgsl/policy.rs)
excludes non-render work from lowering estimates or earning easy frames.
Heavy work still resets progress and misses can escalate. Ignore render
gaps ≥`idle_us` for cadence.

Six to nine posters raised host blobs 1,314 → 2,583 MiB, wired IOKit
1,834 MiB, free 124 MiB. With 208 jetsam kills, `kernel_task` at 176% and
208k PosterBoard faults, AegirPoster hit `0x8BADF00D` (10 s scene-create).
See [poster budgets](../userland/metal/rt/README.md#process-memory-budgets)
and RT 0034–0035 for rate-map reflection and texture views. The
`particle_quad_frag` refusal at `air.sample_texture_cube.v4f16` remained open.

**Safari and YouTube Music, [boot13](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/gpu-metal.md#L297-L343).** WebKit.GPU logged
1,863 `syscall-mig 254` and 46 `syscall-mach 27` denials, MapKit 17 more.
`mach_msg2_trap` hit 24,452/30 s and log services 17–18% CPU at 1 FPS.
[Frontend tracing](../userland/metal/trace-metal-surfaces.patch) gates
`threadCpuUs`, `threadIdLow` and `traceNote` on `SHENG_DIAG` and backboardd,
saving 4–6 calls per command buffer. Skip `NBCost::now` without a journal.
`ONEIOS_SURFACE_TRACE` and Vulkan init `ONEIOS_VK_INIT` remain off.

- `up +10..11 down +10..11`, Governor misses +7..8 and over-budget +7..12
  tracked stale `gov_x16` (18/16 below Mid's 25/16 at 629 MHz). Mid sent
  5–6 ms frames to 80 MHz. The estimate now floors at `DOWN_GUESS_X16`
  within hardware limits and misses lift stale values. After 1 s idle,
  `interval_us=9239` still graded 13.9 ms draws at 8.33 ms. Genuine quiet
  ≥500 ms now relaxes cadence to at least `idle_us` outside touch/animation
  holds. Fast frames or holds restore 120 Hz. During 100–500 ms stalls
  Top persists with active miss backoff (`down_need > down_frames`).
- `GM p 14/302M u 226M e 1/16M tuc 16M`, nineteen 16–32 MiB blobs and
  `made +68..89 gone +68..97` (100–126 creates, mean 5.7–5.9 ms)
  motivated the WebKit.GPU cache increase. Only 16 MiB was idle.
- `ONEIOS CODEC` registered H264, HEVC, VP9 and AV1. WebKit.GPU opened
  `decs`/`dcap` without errors. Playback detached the 20 s `vp09` preview
  before decode and used Opus audio. WebContent's 38,794 faults (822 fills)
  were consistent with JS churn and decompression at 2,859 MiB wired,
  1,961 compressed and 95 free with `task-trim=1`.
