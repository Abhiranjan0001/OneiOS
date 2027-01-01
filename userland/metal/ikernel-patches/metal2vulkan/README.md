# Metal2Vulkan rendering overlays for iKernel

<a id="metal2vulkan-overlays-for-ikernel"></a>

The [GPU builder](../../../../tools/oneios-tool/crates/oneios-tool/src/build_ikernel_gpu.rs)
applies these mail patches in filename order after the
[iDroid manifest and runtime overlays](../../../../runtime/ikernel-gpuhost/patches/metal2vulkan-base/README.md).
Each patch contributes to the source stamp and stays a separate commit.

At iDroid 1a7bdada / Metal2Vulkan 2d78d33a, 0002–0003 follow the new barrier
implementation, 0004 tests `OverCopy.layout` and 0005 registers beside newer
modules. 0006 preserves GENERAL through clears until a feedback read.
Upstream replaced 0007. 0008 resets submission history on Vulkan device handle
reuse. Later patches 0009–0013 address XR channel order, unused texture checks,
repeated inputs, ordered subpasses and linear BGRA copies.

The [macOS replay](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/userland/metal/ikernel-patches/metal2vulkan/README.md) passed offline `metal2vulkan-runtime` checks,
all three `texture_barrier` tests and 438 library tests (2 ignored).
Compare [device results](../../../../docs/gpu-measurements.md) separately.
