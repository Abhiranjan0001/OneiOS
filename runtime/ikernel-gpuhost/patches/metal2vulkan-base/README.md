# Metal2Vulkan patch mapping

The [native GPU builder](../../../../tools/oneios-tool/crates/oneios-tool/src/build_ikernel_gpu.rs)
applies all 92 [iDroid 1a7bdada manifest entries](https://github.com/tiann/iDroid/blob/1a7bdada05131e92e64c99215f5cbeb6381c6528/gpu/patches/metal2vulkan/series)
to [Metal2Vulkan 2d78d33a](https://github.com/steelbrain/metal2vulkan/commit/2d78d33a4aeacb7a25ba39c3d42dea265a008d6a),
then the [runtime](../metal2vulkan/README.md) and [rendering](../../../../userland/metal/ikernel-patches/metal2vulkan/README.md)
series in filename order, one commit per patch. This directory records replacements.
See the [replay trees](../../../../docs/port-handoff/gpu-patches.md) for the exact set at each check.

## iDroid 1a7bdada update (December 26)

[Upstream rebase](https://github.com/tiann/iDroid/commit/4c043594) · Numbers below identify local patches.

| Patch | Resolution |
| --- | --- |
| Runtime 0000-1, 0029 | Use driver rows for Qualcomm attachment reads and Mali ordering. |
| Runtime 0002, 0004 | Retired identity swizzles and callers. `Building::order_to` and `Unordered::barriers` handle ordering and empty barriers. |
| Runtime 0018 | Adapt render constants to the linker. Shader semantics 2532 → 2533, artifact format 648 → 649. |
| Runtime 0041 | Upstream tracks per-color writes in `in_place.reads_any(self.unflagged)`. Keep 0042's ordering tests. |
| Rendering 0007, 0009 | Upstream covers two-plane alpha, spare fetch elements and feedback fallback. Retire 0007. Keep 0009's XR test for the single `color_texel` exchange after `InPlaceSwizzle::SwapRb` removal. |

## iDroid 2ec513e1 update (December 21)

In the [December 21 rebase](https://github.com/tiann/iDroid/commit/41840062),
manifest entries 88–90 replaced runtime 0030–0032 and 0036 (Maps scaled vertices
and test, PowerVR DXT 6967606 multisample reads, XR10 feedback). Reims 56
replaced 0026 for the alpha plane. Runtime 0034's epoch 2493 expired.
0018 used 2510/642, above iDroid b39c8ec7's 2509.

| Local series at this pin | Retained behavior |
| --- | --- |
| Runtime 0000-1…3, 0029 | Qualcomm, ARM, PanVK and Mali rows beside PowerVR. Cache shader dump setting per device. |
| 0004, 0015, 0033, 0035 | YCbCr alias ordering, two-plane fetch, input targets and linear retries. |
| 0005, 0006, 0008, 0009 | Post-submit scheduling, empty groups, device loss, timestamp wrapping and priority. |
| 0012, 0017, 0019, 0021, 0026, 0028 | Reflection ownership, cold compiles, pipeline bindings and tests, pointer phi inputs and typed storage images. |
| 0037, 0040–0042 | Entry 73 sets subpass barrier flags. Retain repeated indexed draws, write masks and query splits for initial or first-draw feedback. |
| Rendering 0001–0005 | Dynamic blend flag, texture barriers, feedback setup, active pass protection and view rules. |
| 0006–0008 | Keep aliasable and unified images in GENERAL until feedback (72–73). Count direct and indirect reads separately, test both XR10 paths and reset history on device handle reuse. |

## Replaced Android patches at the original migration

The [iDroid 4bab8721](https://github.com/tiann/iDroid/tree/4bab87218827e9e350e56895a2470362c061c0e1/gpu/patches/metal2vulkan)
adaptation for [a8ff2532](https://github.com/steelbrain/metal2vulkan/commit/a8ff253277bad736023ab2a0365fe148d4fb28c9)
used path exclusions and 23 replacements. These one-based manifest entries
have the same filenames after dropping numeric prefixes. Positions apply only to that migration.

| Old file numbers | New positions | Area |
| --- | --- | --- |
| 0001 | 1 | Android driver faults |
| 0006, 0007, 0009 | 5, 6, 8 | Own inputs, XR blends and alpha planes |
| 0011, 0014 | 10, 13 | Fetch ordering and first reads |
| 0015, 0017, 0018, 0019, 0020 | 14, 16, 17, 18, 19 | Device features, blending and formats |
| 0022, 0023, 0024, 0025 | 20, 21, 22, 23 | Texture descriptors, imports, coherence and optional blends |
| 0027, 0030 | 25, 28 | Single-colour subpasses and storage access |
| 0031, 0032, 0033, 0034 | 29, 30, 31, 32 | Timestamps, memoryless targets, array rebinding and render area |
| 0037, 0040 | 34, 36 | Adreno subpass deferral and tile-image blends |

## Retained OneiOS behavior at the original migration

- Runtime 0000-1/2 moved 21, 31, 34 and 47 to driver rows. Only proprietary
  Qualcomm needs two-subpass and array rebinding. Proprietary ARM and
  [PanVK](https://github.com/tiann/iDroid/pull/2483) have separate non-coherent
  import fallbacks on Android AArch64 with active coherence.
- 0000-3 snapshots `M2V_DUMP_SPIRV` at device creation for 2 and 27.
  Diagnostics, descriptions and dumps share it until the next device.
- 0006 checks in-flight device loss every 100 ms including 39's sync-file wait.
  Timeouts check the timeline without consuming the fence. Idle queues block.
- 0017 retains the Turnip cold compile gate and pipeline descriptions.
  0018 preserves texture-row symbols and distinct render constant cache versions
  (upstream reached 2478 before local changes).
- Rendering 0001 keeps the ordered-input test and dynamic fetch. 0003 tracks
  cross-pixel barriers with 38's split-fetch state.

## iDroid 225b97ce update (December 20)

Manifest 98 → 114, all 145 patches → `c7048bb640fcabca3f34a6ae9140c3f862d37d89`.
Runtime 0000-1/2 use `driverInfo`. Verified Mali `v1.r49p1-03bet0` retains only
`NonCoherentHostImports`. Tests expect that row alongside
[upstream PanVK](https://github.com/tiann/iDroid/pull/3818). 0000-3 changed context,
0018 used 2492/638. Rendering 0001 follows Mali ordering for every pipeline
in the subpass. 0005's `view_type_check` retains the upstream single-slice
1D array view.

## iDroid ab9709aa update (December 18)

Manifest 47 → 98, tree `979e71830a4a2a0dbde3b228b7f18751665f3289`.
All 129 patches → `89244936f8553e519bf6a01c3403b858cc84c2e2`.
[Original mapping](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/runtime/ikernel-gpuhost/patches/metal2vulkan-base/README.md#idroid-ab9709aa-update-december-18) records context-only changes.

- Upstream branched around inactive XR decode, replacing runtime 0025.
  0000-1/2 kept `NonCoherentHostImports` beside new Mali rows.
- 0004 followed render-pass barriers. 0005 deferred submitted and scheduled
  handlers together when an empty buffer joined an open group. 0008 retained
  the calibration floor and rejected pre-submit GPU calibration.
- 0009, 0015, 0019 and 0021 followed imports, bindings and labels. 0018 used 2490/637.
- Upstream ordered feedback. Rendering 0001 kept the dynamic blend flag,
  0003 moved layout before `begin()` inspected attachments without `Recording`
  deferral, and 0005 rejected swizzled shader writes while allowing render targets.
