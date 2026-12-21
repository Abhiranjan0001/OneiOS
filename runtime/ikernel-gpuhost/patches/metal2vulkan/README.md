# Metal2Vulkan overlays for iKernel

The GPU builder reads the [iDroid pin](../../../../tools/oneios-tool/crates/oneios-tool/src/build_ikernel.rs)
and applies the upstream manifest, the numbered mail patches here in filename order,
then the [userland patches](../../../../userland/metal/ikernel-patches/metal2vulkan).
Each patch is a separate commit. The gaps preserve existing patch numbers.

## Integer imageblock writes

[0027](0027-key-integer-imageblock-slice-types.patch) lets a compute kernel use the
numeric type in its storage image choice. An integer AIR imageblock slice can omit
signedness. Even a formatless SPIR-V storage image needs a signed or unsigned
sampled type. Without a choice the translator still requests
`StorageTextureFormat`. With one it records `StorageTextureNumericType` as a
variant dependency. Other shader stages keep their existing checks.

The host regression `integer_slice_at_slot_three_takes_the_bound_numeric_type`
reproduces the missing input on a synthetic compute kernel and checks both types
across the translator's supported formatless profiles.

The full translator suite on Linux also reports an existing golden-table
failure. At [iDroid 60710777](https://github.com/tiann/iDroid/commit/60710777dd401b5d7846961d7ba6aebc6b7b0851),
both the baseline and patched builds reported 82 changed cells against
the table at semantics version 2489. The translator is at 2492. The table
requires macOS `metal-as` to regenerate and was left unchanged.

[0028](0028-specialize-compute-slice-bindings.patch) handles that request when
Reims creates a compute pipeline from a function. The runtime builds an unsigned
variant for state queries and unsigned bindings. At dispatch it checks the
texture view's numeric type and existing storage access requirements. Signed
and mixed bindings use the compute cache with a storage choice for every
affected slot. A rebind invalidates the encoder's choice. Missing bindings,
incompatible formats and precompiled functions that cannot be specialized
remain errors. No Vulkan feature is forced on.

The regression for [issue 463, item 2](https://github.com/akshaynexus/OneiOS/issues/463)
uses an authored integer slice at texture slot 3. With Khronos validation enabled,
the same pipeline wrote `-2` to `R32Sint` and `65534` to `R32Uint` on an
RTX 2070 SUPER and RX 6900 XT. Rebinding the signed view reused the cached
variant. Run from the prepared Metal2Vulkan root with LLVM and the Vulkan
validation layer available.

```sh
cargo test --lib -p metal2vulkan integer_slice_at_slot_three
cargo test --lib -p metal2vulkan-runtime integer_slice_types
RUSTFLAGS="--cfg m2v_gpu" cargo test --lib -p metal2vulkan-runtime tests::imageblock:: -- --test-threads=1
```

Phone not booted. After staging the rebuilt iKernel GPU runtime, exercise camera
capture and check for successful output and no pipeline or dispatch refusals for
`H13FastPostDemosaicProc::postDemosaicProcStage_dotFix` in the Reims log.

## Driver selection

[0029](0029-table-mali-subpass-ordering.patch) moves the existing proprietary
Mali subpass ordering check into the driver table. It preserves all driver
versions and the rasterization-order capability gate. The driver table tests
cover the selection. The source check `tests::one_path` now passes without
an exception. Host-tested only.

## Maps rendering, XR10 alpha, and buffer-backed framebuffer fetch

[0030](0030-pull-scaled-vertex-attributes.patch),
[0034](0034-retire-scaled-vertex-refusals.patch), and
[0036](0036-test-scaled-vertex-projection.patch) pull integer vertex attributes
consumed as floats when fixed-function scaled vertex formats are unavailable
(Maps route geometry), retire stale scaled-vertex refusals, and verify
per-profile projections.

[0031](0031-avoid-multisample-tile-reads-on-powervr.patch) routes multisample
colour reads on PowerVR DXT build 6967606 through the attachment feedback path
alongside the driver table from [0029](0029-table-mali-subpass-ordering.patch).

[0032](0032-keep-xr10-surface-alpha-in-views-and-feedback.patch) pairs with
[Reims 0026](../reims-vgpu/0026-fix-xr10-iosurface-alpha-across-texture-lifetimes.patch)
to preserve App Library backdrop XR10 alpha across IOSurface views and
feedback reads.

[0033](0033-preserve-buffer-target-inputs.patch) and
[0035](0035-keep-fetch-on-linear-retry.patch) keep input-attachment capability
on buffer-backed render targets through linear layout retries.

For [#468](https://github.com/akshaynexus/OneiOS/issues/468), the three-target
indexed test exposed a layout mismatch on Vulkan drivers that support both
ordered input attachments and feedback. [Userland 0003](../../../../userland/metal/ikernel-patches/metal2vulkan/0003-OneiOS-dynamic-feedback-loop-pre-move-layout-and-cro.patch)
chooses feedback layouts before the render pass captures them.
[0037](0037-match-pixel-barriers-to-the-subpass.patch) keeps the in-pass
dependency flags and read mask consistent with the drawing subpass, including
sampled reads of array textures. [0038](0038-fetch-two-plane-colours-by-owner.patch)
uses the original RGB8 two-plane texture's descriptor to read its float backing.
The existing 4:4:4 and 4:2:0 test previously stopped at `FetchedAttachment`.

[0039](0039-copy-live-targets-for-bound-buffer-reads.patch) pairs with
userland 0004. An explicit vertex, index or shader buffer read overlapping
a copied colour target can now see its live bytes. The GPU copies from
the attachment's actual layout between renderings. Unbound accesses still
cannot overwrite the attachment. The regression checks the visible clear,
the final store and a disjoint buffer in the same allocation.

[0040](0040-check-attachment-ordering-and-feedback-counts.patch) updates only
the renderer tests. A clear followed by a read of the same pixel requires
an in-pass barrier when the pass starts in the feedback layout or uses an
input attachment. A later layout move still costs one interruption. A read
of another pixel after a barrier requires global ordering even if an earlier
read already ordered its own pixel. The tests check exact counts for inputs,
feedback and shadow copies, including the XR10 alpha descriptor for render-only
feedback. They retain the pixel comparisons.

Run from the prepared Metal2Vulkan root with LLVM and the Khronos validation
layer. Select the intended driver with `VK_DRIVER_FILES` if necessary. The
CPU Vulkan run uses Mesa lavapipe with ordered inputs and feedback.

```sh
RUSTFLAGS="--cfg m2v_cpu_icd" cargo test -p metal2vulkan-runtime --lib -- --test-threads=1 \
  tests::fetch:: tests::render_pass:: tests::texture_barrier:: tests::one_path:: tests::in_place_reads:: tests::pass_counts::
RUSTFLAGS="--cfg m2v_gpu" cargo test -p metal2vulkan-runtime --lib -- --test-threads=1 \
  tests::fetch:: tests::render_pass:: tests::texture_barrier:: tests::one_path:: tests::in_place_reads:: tests::pass_counts::
```

Both host runs passed 57 tests. The ordered-instance case requires raster
order, which lavapipe exercised and both desktop GPUs lacked. The 30
`in_place_reads`, `pass_counts` and `render_pass` tests also passed with
lavapipe's feedback and unified-layout extensions hidden in separate runs
using the upstream `no_feedback_loop_icd` and `no_unified_layouts_icd` examples.

Host-tested only. The device log does not identify the app that submitted
the refused draw. See [GPU validation on the phone](../../../../docs/gpu.md#ikernel-maps-rendering-464-and-468).

## Ordered input barriers on the Galaxy S23 Ultra

For [#469](https://github.com/akshaynexus/OneiOS/issues/469),
[0041](0041-track-ordered-input-writes-by-colour.patch) tracks which colours an
ordinary draw can write using the pipeline's Vulkan write masks. When the
subpass orders input reads, a draw to the foreground can leave repeated
reads of an unchanged backdrop alone. Writes to the foreground stay pending
until a barrier covers them. The first read after a load or restart still
pays its barrier. Unordered reads, cross-pixel sampling and shadow copies keep
their previous ordering. Userland 0003 has one refreshed context line.

Run the test on a Vulkan implementation with rasterization-order colour
attachment access and the Khronos validation layer, for example lavapipe.
Use the prepared Metal2Vulkan tree and LLVM's `llvm-as`.

```sh
RUSTFLAGS="--cfg m2v_cpu_icd" cargo test -p metal2vulkan-runtime --lib -- \
  --test-threads=1 --nocapture tests::in_place_reads:: tests::pass_counts:: tests::render_pass:: tests::visibility::
```

The two-colour regression recorded nine ordered reads with two barriers,
down from eight. Every texel of both targets matched.
[0042](0042-test-visibility-on-ordered-input-and-feedback-paths.patch) checks
visibility queries on both paths. Ordered input had one query split and one
barrier. Sampled feedback with the layout set before rendering had three
splits and four barriers. Both returned exactly 192 and 64 samples.

All 40 tests above passed with feedback disabled and with unified layouts
disabled in separate runs. A broader selection of 142 tests passed on
lavapipe and desktop GPUs. The desktop GPUs exercised fallback paths.
Host-tested only, with no S23 Ultra boot.
