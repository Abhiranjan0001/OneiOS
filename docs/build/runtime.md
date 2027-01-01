# Build and test the Android runtime

[Build guide](../building.md) · [Rust workspace](../../runtime/RUST.md) · [ELF and macOS checks](runtime-tests.md)

## 4. The runtime (xnuhost, helpers, phone tools)

Use a raw runtime build for local binary and linkage checks. A full package
also includes the phone CLI, catalogs and selected [guest files](../release-package.md).
Neither installs anything on the phone.

1. Install the [Android toolchain](host.md#prepare-the-android-runtime-toolchain)
   on Linux x86_64 or Apple Silicon macOS. Use `NDK` for a nonstandard location
   so both build and test scripts find API 30 Clang and LLVM tools.
2. Check `external/virglrenderer/src/drm/drm2kgsl/drm2kgsl_renderer.c`.
   If missing, fetch the pin with `scripts/setup/get-references.sh virglrenderer`.
   For a different checkout, set `VIRGL`. Check that symlink targets exist after
   a reboot. A lost checkout once left an S25 Ultra rendering on the CPU
   ([upstream fix](https://github.com/YumikoHayamato/OneiOS/commit/b7efdea)).
3. Use a fresh output directory. From the repository root, run

   ```sh
   oneios-tool build runtime out/stage-24B156
   runtime/package/elf-check.sh out/stage-24B156
   ```

4. Verify the exit status, `bin/xnuhost`, helpers and display assets. The builder
   runs the [ELF check](runtime-tests.md#shared-objects-the-link-rule-and-the-needed-check)
   automatically. The second command repeats it on the finished directory.
   Fix missing inputs before rebuilding. Keep the previous package until validation.

### Choose the output

| Command | What it writes |
| --- | --- |
| `oneios-tool build runtime display out/display` | Unstripped `bin/oneios-display`, `displayctl`, `liboneios-display.so` and `lib/oneios-display.dex`. See [display checks](../../runtime/display/README.md). |
| `oneios-tool build runtime gunyah out/gunyah` | Dynamic `bin/oneios-gunyah`. A full runtime includes it when the crate exists. `--with-gunyah` requires it. Build the [host files](../gunyah.md#the-build-in-order) separately. |
| `oneios-tool build runtime --with-ikernel out/stage-native` | Runtime plus [iKernel components](ikernel.md). |
| `oneios-tool build package 0.0.0-dev` | Development archive and matching Android CLI with separate checksums in `out/release/`. See [package options](../../tools/oneios-tool/commands/package.md) and [release gates](release.md). |

[The runtime builder](../../tools/oneios-tool/crates/oneios-tool/src/build_runtime.rs)
splits workers between `runtime/target/android-static` (xnuhost, its embedded task
stub, command tools and display executables) and `runtime/target/android` (audio,
camera, codec, DRM blit, Gunyah and the display library). With at least three
workers it reserves one for `javac` and `d8`. Full builds strip the binaries
and copy `oneios-net.sh`. Gunyah needs dynamic `libdl` for vendor audio.

The renderer build applies patches in order to a copy under Cargo's `OUT_DIR`.
A standalone crate build can warn and set `drm2kgsl_sys::AVAILABLE` false.
The full builder refuses missing sources unless `XNUHOST_2D_ONLY=1` explicitly
permits a 2D test stage. Never ship a fallback as a graphics fix.

Packaging can reuse a verified same-checkout `ONEIOS_HOSTED_RUNTIME_STAGE` and
`IKERNEL_DIR`. `ONEIOS_TOOL_ANDROID` supplies a prebuilt phone CLI. The
[packager](../../tools/oneios-tool/crates/oneios-tool/src/build_package.rs)
checks the stripped PIE for `/system/bin/linker64` and rejects symbol tables
and debug sections. [CI](../../.github/scripts/check-phone-tool.sh) checks that
`bin/oneios-tool` (0755) matches the standalone copy. The experimental
[KeyMint helper](../keystore-tee.md) has separate prerequisites.

### Run the host suite

`oneios-tool build runtime --test` runs [the host suite](../../runtime/host-tests.sh).
Check each result and the final exit status. A failed part returns 1.
Report skips explicitly. For example, missing binderfs or `/dev/udmabuf` can
limit coverage. Save the job output. The suite removes each temporary part log.

| Area | Checks |
| --- | --- |
| Runtime | Locked workspace tests, host formatting and Clippy. With an NDK, Android Clippy, ELF and [package checks](../../runtime/package/test.sh) including reproducibility and rejection cases. |
| Session safety | Return chord and failsafes, CPU cap and battery return, PDN handoff and rollback, networking, simulated device preflight and Gunyah selection. |
| Graphics and media | Display policy, KGSL fixtures when available and stand-in streams with FFmpeg. Optional `METAL_AMD=1` covers [Mesa, AIR and GLES](../a56-gpu.md). |
| Boot | Synthetic native registry test below. [Emulated boots](qemu.md) require an explicit request and `QEMU=1` in this suite. |

For focused Linux checks use `runtime/tests/host.sh unit` or `runtime/tests/host.sh lint`.
The CI wrapper's `all` and `arm64` modes can start emulation directly.
For one crate, run these examples from `runtime/` with a separate
`CARGO_TARGET_DIR` for concurrent Cargo work.

```sh
cargo test --locked -p xh-core
cargo test --locked -p onebridges thermal
```

### Native iKernel host tests

On Linux, run the first command for IOKit startup from a synthetic registry in
a timed child. No firmware or emulator is needed. The second runs the full
suite with eight workers for [AWDL and baseband isolation](../port-handoff/awdl-test-isolation.md).
The third limits just the [fileport checks](../port-handoff/fileport-limits.md)
to 1,024 file descriptors. None verifies a phone's first frame.

```sh
bash runtime/ikernel/test-host.sh --bin ikernel iokit::tests::boot_smoke_loads_native_registry -- --exact --test-threads=1
bash runtime/ikernel/test-host.sh -- --test-threads=8
prlimit --nofile=1024:1024 -- cargo test --locked --manifest-path runtime/ikernel/Cargo.toml fileport -- --test-threads=8
```
