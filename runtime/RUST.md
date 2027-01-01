# Rust runtime

<a id="the-runtime-in-rust"></a>

[`xnuhost`](xnuhost/Cargo.toml) starts in [main.rs](xnuhost/src/main.rs) and calls
[`session::main`](xnuhost/src/session.rs). It hosts XNU or supervises
[native iKernel](../docs/native-runtime.md). Select the [engine](../docs/architecture.md#engine-selection)
before choosing a build or interpreting logs.

## Building and testing

Check the [host prerequisites](../docs/build/host.md) and [Android targets](../docs/build/runtime.md).
From the repository root, choose the command for the change.

| Task | Command |
| --- | --- |
| Build Android runtime files into a local stage | `oneios-tool build runtime out/stage` |
| Build only the display helper | `oneios-tool build runtime display out/display` |
| Run the host suite | `runtime/host-tests.sh` |
| Check one bridge | `(cd runtime && cargo test --locked -p onebridges thermal)` |
| Verify formatting and lints | `(cd runtime && cargo fmt --all --check && cargo clippy --workspace --all-targets --locked -- -D warnings)` |

The suite skips booting under [QEMU](../docs/build/qemu.md) by default. Boot there
only on explicit request. Record skips for missing hardware, binderfs, privileges,
`/dev/udmabuf`, Android NDK or FFmpeg. Binder tests can create a private binderfs
in a user namespace. See [linkage and platform tests](../docs/build/runtime-tests.md).

[The Rust builder](../tools/oneios-tool/crates/oneios-tool/src/build_runtime.rs)
separates static Android targets (`target/android-static`, `crt-static`) from
dynamic ones (`target/android`). Display-only builds honor `CARGO_TARGET_DIR` and
use a separate `-static` directory. The full stage requires the pinned
virglrenderer source unless a 2D-only stage was explicitly requested. A direct
Cargo build without that checkout can still compile with `drm2kgsl_sys::AVAILABLE`
false. Check the warning before interpreting a renderer result.

## The crates

[Cargo.toml](Cargo.toml) lists the 16 workspace members. Start with the owning
manifest for binaries and features. The [original crate map](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/runtime/RUST.md#L23-L44) records
the port-era modules and tools.

| Crate | Responsibility |
| --- | --- |
| [xh-core](core/src/lib.rs) | Logging, IRQ and guest RAM hooks, AArch64 decoding, MMIO and virtio transport, pixels, evdev, file descriptors, parsing, threads, I/O and inflate |
| [xnuhost-abi](abi/) | `no_std` host calls, task stub layout, trap and service pages and free-page reports |
| [xnuloader](loader/) | Mach-O, device tree, boot arguments, machine layout and fixtures. `xnuloader-inspect` reads kernel, ADT and board data. `mkkernel` wraps a test ELF. |
| [xnuhost](xnuhost/src/lib.rs) | Sessions, vCPUs, traps, tasks, memory, block, display, GPU, input, native supervision, `gpuctl` and `oneios-drm-blit` |
| [drm2kgsl-sys](xnuhost/drm2kgsl/) | Safe Rust interface to Droid-VM's patched C renderer |
| [oneios-display](display/README.md) | SurfaceControl, `xhd` protocol, frame measurements, launcher, `displayctl`, JNI and Java |
| [onehal](bridges/hal/) | AIDL/HIDL binder and power hint sessions. GPU host can use it separately. |
| [onebridges](bridges/Cargo.toml) | Hardware profiles, protocols, networking, Wi-Fi, Bluetooth, haptics, audio, brightness, battery, sensors and thermal controls |
| [onecell](bridges/cell/) and [onecell-parse](bridges/cell/parse/) | Cellular bridge, data parsing and `cellctl` |
| [onecamera](bridges/camera/) and [oneencoder](bridges/encoder/) | Camera2, provider HAL and MediaCodec, shared rings and sockets, guest devices and dynamic helpers |
| [oneios-switches](switches/) | Shared settings catalog and validation for xnuhost, CLI and OneOS. Keep [switches](../docs/switches.md) in sync. |
| [oneios-package-tools](package/) | Standalone package checks, including `test_a56_gpu` |
| [oneios-gunyah](gunyah/) | Optional Gunyah/crosvm VM runner for session ABI 1 |
| [oneios-native-bridge](native/bridge/) | Earlier `ONRT` v1 protocol. See [historical models](../docs/native-validation.md). |

The [task stub](xnuhost/stub/) and [test kernel](xnuhost/testkernel/) have separate
`aarch64-unknown-none` workspaces and linker scripts. The [host build script](xnuhost/build.rs)
checks that the position-independent stub begins at zero, has no relocations,
data or panic dependency, and fits `XS_TEXT_MAX` (64 KiB). The test kernel
exercises the hosted ABI. [iKernel](ikernel/Cargo.toml) and
[its GPU host](ikernel-gpuhost/Cargo.toml) have separate GPL-3.0-or-later
workspaces. See [licensing and ownership](../docs/native-implementation.md).

## What stays C, and why

| Interface | Source of truth and checks |
| --- | --- |
| Host calls and free reports | [ABI header tests](abi/tests/headers.rs) compare constants, sizes and offsets with [guest headers](xnuhost/include/xnuhost/), including copies from 0058 and 0066. [Pixel tests](core/src/pixels.rs) check `pixels.h`. |
| Guest drivers | [Protocol checks](bridges/proto/cheader.rs), Wi-Fi, brightness and [camera tests](bridges/camera/tests/headers.rs) read guest headers under [drivers](../drivers/). Audio and encoder wire formats have Rust round-trip tests. |
| Camera2 and MediaCodec | Camera and [encoder](bridges/encoder/tests/headers.rs) compare NDK numbers and layouts with a small compiled C program. This check needs NDK Clang and an ARM64 runner. |
| Renderer | [build.rs](xnuhost/drm2kgsl/build.rs) compiles pinned virglrenderer with ordered patches. [C glue](xnuhost/drm2kgsl/glue/) handles renderer locking, `va_list`, fences, test syscall dispatch and KGSL layout. [Rust policy](xnuhost/src/gpu3d_kgsl/policy.rs) checks [C priorities](xnuhost/drm2kgsl/oneios_gpu_policy.h). |
| AMD GPU | Host-only [layout.c](xnuhost/src/gpu3d_amdgpu/layout.c) checks Rust UAPI against Mesa and libdrm headers. `the_layout_is_the_headers` skips without them. |
| Native wireless | [awdl_core.c](xnuhost/src/ikernel_host/awdl_core.c) adapts the shared AWDL and Apple80211 cores. Retain its BSD-2-Clause-Patent notice. |

## Conventions

- Treat log text, configuration defaults, paths, wire formats, timing and exit
  codes as interfaces. Update consumers and [documentation](../CLAUDE.md) together.
- Limit `unsafe` to syscalls, mapped memory, context switching and FFI. Explain
  each block with `// SAFETY:` and expose a safe interface.
- Prefer typed states, `Result`, slices, `OwnedFd`, atomics and scoped locks.
  Provide idempotent shutdown where process exit can skip `Drop`. Keep recovery
  independent of destructors. Respect [session and scheduling limits](../oneos/interface.md).
- Reuse shared primitives in `xh-core`. Explain new dependencies in the manifest.
  Document the constraints behind a workaround and add a regression test.

## Adding to the runtime

1. Declare modules in the owning crate and put tests beside the code or under
   `tests/`. Register executables with `[[bin]]`. For guest headers, test the Rust
   mirror against the actual C definition.
2. Register phone artifacts in the Rust runtime builder with their linkage and
   staging paths. Shared objects use `cargo rustc --crate-type cdylib` and
   `-C link-arg=-Wl,-z,defs` at build time. Keep `cdylib` out of package manifests.
3. Check [the link rule](package/elf-check-test.sh) and [staged ELF dependencies](package/elf-check.sh).
   Document changed commands in [building](../docs/building.md) and behavior in
   [the booter](../docs/booter.md), [hardware](../docs/hardware.md) or [GPU](../docs/gpu.md).

## Port validation in November 2026

The Rust executable replaced C on November 23. Earlier `main.c` references are
historical. On S24 Ultra, `58a378e2` from `00c174d` reached the Home Screen.
First content took 50.1 s versus 51.9 s for C on the same kernel and image.
Touch, graphics, Wi-Fi, audio and haptics worked. Return to One UI took 67 s
after clean exit. Camera imagery and pen remained unverified. Workspace tests,
formatting and Clippy passed at the time. See [the comparison](../docs/booter-measurements.md).
