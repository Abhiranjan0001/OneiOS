# Metal2Vulkan overlays for iKernel

These mail patches apply in filename order after the pinned iDroid series
and the iKernel runtime overlays. The builder keeps each patch as a separate
commit. The GPU source stamp includes the patch contents.

For iDroid 1a7bdada and Metal2Vulkan 2d78d33a, 0002 and 0003 were rebased onto
the current barrier implementation, 0004 uses the renamed `OverCopy.layout`
field in its test, and 0005 registers its test module alongside the newer
modules. The remaining overlays apply unchanged.

The combined source passed `cargo check --offline -p metal2vulkan-runtime`
and `cargo test --offline -p metal2vulkan-runtime --lib texture_barrier`
on macOS, with all three barrier tests passing. These are host checks.
The full runtime library test run passed 438 tests and ignored 2. See
[GPU documentation](../../../../docs/gpu.md) for phone validation status.
