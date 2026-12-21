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
