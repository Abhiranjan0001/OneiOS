# Native build targets

[oneios-tool](../../tools/oneios-tool/crates/oneios-tool/src/build_ikernel.rs)
builds local artifacts under `out/ikernel`. See [prerequisites and options](../build/ikernel.md)
for toolchains, cache locations and target selection.

| After `oneios-tool build ikernel` | Result |
| --- | --- |
| No target | Rust `bin/ikernel` and `bin/ikernel-gpuhost` |
| `all` | Both binaries plus `ref`, `fwprep`, `guest` and `gpu`. The jailbreak target requires explicit selection. |
| `ref` | Pinned C++ `bin/ikernel-ref` via NDK CMake and Ninja. Changing `--src` invalidates stale CMake state. |
| `fwprep` | Rust [firmware tools](fwprep.md) in `bin/` and `host/`. `--fwprep-ref` selects the Go comparison build. |
| `guest` | [Signed helpers](guest.md), guest programs and ABI tests. Limit work with `--guest-parts`. |
| `gpu` | [Locked sources and patches](gpu-patches.md). Select library, compiler, driver, bundle, reference host or recorder via `--gpu-parts`. |

For a package, `--with-ikernel` or `WITH_IKERNEL=1` includes the native payload.
`IKERNEL_DIR` can supply existing artifacts. Keep it separate from the output.
Check executable validation, `LICENSE.ikernel`, `NOTICE` and the manifest.
[Packaging tests](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/tooling.md) cover layout independently of deployment.
The ignored [`turnip_patch_stack_at_pin`](../../tools/oneios-tool/crates/oneios-tool/src/build_metal.rs)
fixture needs `ONEIOS_TEST_UNIXNU` and `ONEIOS_TEST_MESA` pointing to
the pinned public checkouts.
