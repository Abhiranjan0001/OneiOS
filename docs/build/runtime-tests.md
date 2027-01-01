# Runtime linkage and platform tests

[Runtime build](runtime.md) · [Host prerequisites](host.md) · [Optional emulation](qemu.md)

## Shared objects: the link rule and the NEEDED check

An unresolved shared-library symbol can pass a normal link and fail only when
Android loads it. In [1f7dd1f](https://github.com/akshaynexus/OneiOS/commit/1f7dd1f),
`liboneios-display.so` called `ANativeWindow_getBuffersDataSpace` and
`ANativeWindow_setBuffersDataSpace` without linking `libnativewindow`. The phone
stayed on the splash screen. [The fix](https://github.com/akshaynexus/OneiOS/commit/f7bb1c3)
added `-lnativewindow`.

1. Link every runtime `cdylib` with `-C link-arg=-Wl,-z,defs`. The
   [display builder](../../tools/oneios-tool/crates/oneios-tool/src/build_runtime.rs)
   and iKernel Vulkan shim enforce this. Executables already reject unresolved
   strong symbols at link time.
2. With the NDK installed, check a completed stage and exercise the failure cases.

   ```sh
   runtime/package/elf-check.sh --api 30 out/stage-24B156
   runtime/package/elf-check-test.sh
   ```

3. [The checker](../../runtime/package/elf-check.sh) uses `llvm-readelf` and
   `llvm-nm` on dynamic ARM64 ELF files. Each `DT_NEEDED` entry must match
   an API 30 stub or a shipped library by SONAME or `.so` filename. Each strong
   undefined symbol, including its version, must resolve through that file's
   direct dependencies. Unresolved weak references are allowed.
4. Exit 1 identifies missing libraries or symbols and possible providers.
   Exit 2 indicates an invocation or NDK problem. Check the whole stage before
   diagnosing a missing sibling from a single file. Correct the link or package,
   rebuild and recheck. A pass cannot prove vendor `dlopen` availability.

[Regression fixtures](../../runtime/package/elf-check-test.sh) cover the display
failure with and without `-z defs`, missing providers, versions, executables and
a complete stage. Keep the link guard even for prebuilt inputs.

## The host tests from a Mac

The Linux suite needs namespaces, binderfs and udmabuf. On an Apple Silicon Mac,
install [the Android build dependencies](host.md) and start Apple's container
service. Use this flow from the checkout.

```sh
brew install container
container system start --enable-kernel-install
oneios-tool build runtime --test
```

- [The wrapper](../../runtime/host-tests.sh) runs the return-chord fixture as
  the Mac user, then builds the Android xnuhost and synthetic test image under
  `out/host-tests/`. It runs the Linux suite in ARM64 Ubuntu 24.04, then checks
  linkage and packages with the Mac NDK. Check both summaries.
- It verifies Linux 6.18.56 (`4633bbda…efbf89`), adds `ANDROID_BINDER_IPC=y`,
  `ANDROID_BINDERFS=y`, `ANDROID_BINDER_DEVICES=""` and `UDMABUF=y` to the default
  config and builds `out/host-tests/vmlinux-6.18.56-oneios`. The original container
  kernel lacks these facilities and modules. Only the test container uses the
  replacement. `runtime/host-tests.sh --kernel` builds that kernel alone.
- The checkout mounts at the same path. `--cap-drop ALL --cap-add SETFCAP` lets
  [binder tests](../../runtime/bridges/hal/binderfs.rs) map UID 0 inside a user
  namespace. Allocate `hwbinder` via `binder-control` and allow deferred release
  of a previous context manager. `STRICT=1` rejects visible binderfs and
  udmabuf skips. Cargo can capture library skip lines.
- Defaults are `IMAGE=oneios-hosttests:4`, `MEMORY=8G` and host CPU count.
  Set `IMAGE`, `MEMORY`, `JOBS` or `KERNEL` to override. Cargo outputs use
  `runtime/target/host-tests` locally and `runtime/target/host-tests-linux`
  inside the container.

[Historical C-runtime results](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/build/runtime-tests.md#the-host-tests-from-a-mac)
measured a 25 MB kernel and about 15 minutes for its first build on an M4.
ARM64 host tests needed host-only CPU guards, checked `freopen` results under
FORTIFY and portable archive metadata. Staged digests remained identical.
These results predate the Rust workspace.

<a id="the-test-kernels-boots-runtimexnuhostcheck-arm64sh"></a>
## Synthetic ARM64 boots

**Run only on explicit request.** On Linux, with the Android NDK and Rust targets,
`runtime/xnuhost/check-arm64.sh smoke check` runs natively on ARM64 and uses
`qemu-aarch64` elsewhere. A missing emulator can produce a skip with exit 0.
Require the expected markers. The [harness](../../runtime/xnuhost/check-arm64.sh)
uses the static Android binary and the bare-metal test kernel. `XNUHOST`,
`IMAGE` and `WORK` select another binary, image and scratch area. Use a fresh
scratch directory. The [test driver](../../runtime/xnuhost/testkernel/check-arm64.sh)
replaces its test data between runs.

| Mode | Check |
| --- | --- |
| `smoke` | Traps, UART, interrupts, timer resume, task creation, syscall, mapping fault and breakpoint without a guest image. Require `machine-smoke: passed`. |
| `check` (default) | Require `all five boots passed`. Cases are listed below. |
| `bench` | Trap costs with `perf:`. Use `BENCH_SCALE` and `BENCH_SET` to vary loops and settings. |
| `parallel` | One task, one thread per vCPU. Compare 1, 2, 4 and 8 with `PAR_CPUS`, `PAR_SCALE` and `PAR_SET`. |
| `rpc` | Synchronous Mach round trips. `RPC_MODES="0 1 2"` compares trapped GIC, host calls and the single-vCPU floor without IPI. `RPC_SCALE` scales 4,000 trips. `RPC_SET` supplies settings. |
| `ab` | Set `XNUHOST_B`. Alternate bench and RPC on fixed cores for `AB_ROUNDS` (four by default). Check means and B's delta in `WORK/ab`. |
| `all` | Smoke, check, bench, parallel and RPC. Excludes `ab`. |

The five cases verify normal startup (`TESTKERNEL: all passed`, three vCPUs,
256 MiB), automatic RAM (4 GiB host, 3.5 GiB available, 64 tasks, 1,024 or
1,280 MiB held, logged fallback if `mlock` fails), nine restarts ending in
status 3, SIGUSR1 with a fatal-signal record and status 138, then idle mapping
trim and instruction/data refaults. Require `tasks: trim: the first` and the
guest pass after trim. Sparse aliases of a page exercise the page-table cutoff.

Under QEMU, `QEMU_RESERVED_VA=0x10000000000` reserves 1 TiB of addresses for
smoke and test-kernel checks. `QEMU_GUEST_BASE=0x100000000000` keeps guest zero
above the Linux minimum mapping address for test-kernel runs. Explicit overrides
win. In this harness `QEMU` can name the binary. In the enclosing host suite
`QEMU=1` enables the boot part.

Use `PIN` with `taskset` to control load. On an i9-12900H, single samples moved
10–30% with core choice and load, versus about 3% alternating on the same fast
cores. A [six-round comparison](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/build/runtime-tests.md#the-test-kernels-boots-runtimexnuhostcheck-arm64sh)
after [8c56fa5](https://github.com/akshaynexus/OneiOS/commit/8c56fa5) measured
9.95 µs for a null syscall with C versus 6.48 µs with Rust. These are host timings.
Earlier [Linux measurements](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/build/runtime-tests.md#L81-L109)
found 19.8 µs for a C null syscall and 16.6 µs for `task_unmap`. Before histogram
scaling by counter frequency, all percentiles on a 1 GHz counter saturated at
4,095 ns. For audio regressions, check whether host scheduling missed the 4 ms
tolerance. Nine timing checks were skipped under load in the 11,101-check run.
