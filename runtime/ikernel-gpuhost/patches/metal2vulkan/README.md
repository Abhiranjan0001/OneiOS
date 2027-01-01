# Metal2Vulkan overlays for iKernel

[Source order and retired patches](../metal2vulkan-base/README.md) · [Rendering patches](../../../../userland/metal/ikernel-patches/metal2vulkan/README.md) · [Device results](../../../../docs/gpu-measurements.md)

Run the checks below in the prepared Metal2Vulkan tree with LLVM (`llvm-as`)
and the Khronos validation layer. Select the ICD with `VK_DRIVER_FILES` when
needed. `m2v_cpu_icd` uses Mesa lavapipe. Keep GPU tests serial.

## Integer imageblock writes

For [#463, item 2](https://github.com/akshaynexus/OneiOS/issues/463), integer
AIR slices can omit signedness. Even formatless SPIR-V storage images need a
sampled type.

- [0027](0027-key-integer-imageblock-slice-types.patch) requests `StorageTextureFormat`
  when unknown. With a choice, compute variants depend on `StorageTextureNumericType`.
  Other stages keep existing checks.
- [0028](0028-specialize-compute-slice-bindings.patch) uses an unsigned default for
  state queries and unsigned bindings on Reims function pipelines. Dispatch checks
  view type and storage access. Signed or mixed inputs specialize every affected
  slot through the compute cache. Rebind invalidates the choice. Missing bindings,
  incompatible formats and unspecializable precompiled functions still fail.
  No Vulkan feature is forced.

```sh
cargo test --lib -p metal2vulkan integer_slice_at_slot_three
cargo test --lib -p metal2vulkan-runtime integer_slice_types
RUSTFLAGS="--cfg m2v_gpu" cargo test --lib -p metal2vulkan-runtime tests::imageblock:: -- --test-threads=1
```

`integer_slice_at_slot_three_takes_the_bound_numeric_type` checks both types across
formatless profiles. With validation on RTX 2070 SUPER and RX 6900 XT one pipeline
wrote −2 to R32Sint and 65534 to R32Uint at slot 3. Rebinding reused the signed
variant. The S25 Ultra camera path remains unverified. Check output and Reims
refusals for `H13FastPostDemosaicProc::postDemosaicProcStage_dotFix`.

The serial Linux translator suite passed at [2ec513e1](https://github.com/tiann/iDroid/commit/2ec513e1).
At [60710777](https://github.com/tiann/iDroid/commit/60710777dd401b5d7846961d7ba6aebc6b7b0851)
both baseline and candidate differed in 82 cells from the 2489 table (translator
2492). Regeneration needs macOS `metal-as`. The table stayed unchanged.

## Driver selection

[0029](0029-table-mali-subpass-ordering.patch) moves proprietary Mali ordering
into the driver table with the same versions and rasterization-order gate.
Driver tests and `tests::one_path` passed without exceptions. At iDroid 1a7bdada
0000-1 uses Qualcomm's `InputAttachmentReads` row.

## Maps rendering, XR10 alpha, and buffer-backed framebuffer fetch

The [December 21 manifest](https://github.com/tiann/iDroid/blob/409148180bd899feae6a7394d98bbe96addc552f/gpu/patches/metal2vulkan/series)
absorbed scaled vertices, PowerVR and XR alpha fixes. For [#468](https://github.com/akshaynexus/OneiOS/issues/468),
the three-target indexed test exposed a layout mismatch with ordered inputs and
feedback. The device log did not identify the submitting app.

| Overlay | Invariant |
| --- | --- |
| [0033](0033-preserve-buffer-target-inputs.patch), [0035](0035-keep-fetch-on-linear-retry.patch) | Buffer-backed targets retain input attachment usage through linear retries. |
| [0037](0037-match-pixel-barriers-to-the-subpass.patch), rendering 0003 | Select layouts before render-pass capture. Historical entry 73 matches dependency flags and read masks, including sampled arrays. Repeat the indexed draw. |
| [0038](0038-fetch-two-plane-colours-by-owner.patch) | Read float backing with the original RGB8 descriptor. Both 4:4:4 and 4:2:0 previously stopped at `FetchedAttachment`. |
| [0039](0039-copy-live-targets-for-bound-buffer-reads.patch), rendering 0004 | For overlapping explicit vertex, index or shader reads, copy live bytes from the actual attachment layout between renderings. Prevent unbound overwrites. Check visible clear, final store and a disjoint buffer in the same allocation. |
| [0040](0040-check-attachment-ordering-and-feedback-counts.patch) | Check pixel values and exact input, feedback and shadow counts including render-only XR10 alpha. Same-pixel read after clear needs an in-pass barrier for initial feedback or input. A later layout move interrupts once. Another pixel needs global ordering even after ordering the first. |

```sh
RUSTFLAGS="--cfg m2v_cpu_icd" cargo test -p metal2vulkan-runtime --lib -- --test-threads=1 \
  tests::fetch:: tests::render_pass:: tests::texture_barrier:: tests::one_path:: tests::in_place_reads:: tests::pass_counts::
RUSTFLAGS="--cfg m2v_gpu" cargo test -p metal2vulkan-runtime --lib -- --test-threads=1 \
  tests::fetch:: tests::render_pass:: tests::texture_barrier:: tests::one_path:: tests::in_place_reads:: tests::pass_counts::
```

Both runs passed 57 tests. Only lavapipe had raster order for ordered instances.
Its 30 `in_place_reads`, `pass_counts` and `render_pass` tests also passed separately
under `no_feedback_loop_icd` and `no_unified_layouts_icd`.
See [Maps device evidence](../../../../docs/gpu-measurements.md#ikernel-maps-rendering-464-and-468).

## Ordered input barriers on the Galaxy S23 Ultra

For [#469](https://github.com/akshaynexus/OneiOS/issues/469), upstream `unflagged`
and `reads_any` replace 0041. Vulkan write masks let ordered draws reread an
unchanged backdrop. Foreground writes stay pending until covered. First reads
after load or restart, unordered reads, cross-pixel sampling and shadows retain
their barriers. Rendering 0003 no longer needs the old boolean mask.

Use an ICD with rasterization-order color attachment access.

```sh
RUSTFLAGS="--cfg m2v_cpu_icd" cargo test -p metal2vulkan-runtime --lib -- \
  --test-threads=1 --nocapture tests::in_place_reads:: tests::pass_counts:: tests::render_pass:: tests::visibility::
```

Nine ordered reads needed two barriers (formerly eight). Both targets matched
every texel. [0042](0042-test-visibility-on-ordered-input-and-feedback-paths.patch)
expects 192 and 64 samples on both paths. Ordered input splits once with one
barrier. Initial sampled feedback splits three times with four barriers. A first-draw
layout change replaces one barrier.

Before December 21, 40 tests passed separately without feedback or unified layouts,
and 142 on lavapipe and desktop GPUs (desktop fallback). The [subsequent replay](../../../../docs/port-handoff/gpu-patches.md#verification)
passed 91 per run with eight userland patches then present. No S23 Ultra boot.

## Idle memory under host pressure

[0043](0043-request-an-idle-pass-without-waiting.patch) adds
`Device::request_idle_reclaim()` for [Reims 0038](../reims-vgpu/README.md#android-memory-pressure).
It tries the pool lock once and returns true only after queuing a new request
on the existing block-maker thread. A closed device, stopped or busy pool,
or pending request returns false. The pressure caller never waits for GPU work.

The request uses the same idle pass as `Pool::free_idle_now`. The worker
rechecks ownership and completion before freeing an allocation and keeps the
usual reserves. Synchronous allocation retries still wait for their own pass.
From the prepared Metal2Vulkan tree, run
`cargo test -p metal2vulkan-runtime --lib pressure_requests_skip_busy_pending_and_stopped_pools`.

### Release excess retired Vulkan allocations during continuous Android activity

[Patch 0044](0044-android-age-excess-idle-allocations.patch)

Android can release idle Vulkan allocations after three seconds when
a memory class holds over 64 MiB of spare capacity beyond its reserve.
Allocations still in use or awaiting retirement remain protected.

## Pinned source compatibility

The complete runtime series applied to 2d78d33a on macOS, including separate
scheduler, test-label, two-plane ownership and visibility patches. Verify Android
compilation and phone behavior separately.
