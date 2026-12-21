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
