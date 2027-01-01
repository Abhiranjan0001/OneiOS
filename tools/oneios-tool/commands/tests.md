# Build, test and inspect CLI behavior

[CLI reference](../README.md)

## Build and tests

1. Use Rust 1.95 or newer (`apk-info-zip` 1.1.1 requires 1.95, `macos-unifiedlogs` 1.88).
   [Build and test the workspace](../README.md#build-and-tests) with synthetic fixtures.
2. For comparisons, run `tools/oneios-tool/tests/compare-all.sh` with the desired part names,
   for example `tools/oneios-tool/tests/compare-all.sh units log sym`. Omit names for all.
   See the [input variables](../tests/compare-all.sh). Keep private inputs in ignored `inputs/` or `out/`.
3. Read the passed, skipped and failed lists. Missing inputs can skip a comparison.
   Exit 0 covers only parts that ran. The phone, app and cycle comparisons use stand-ins.

| Comparison | Fixture or recovery check |
| --- | --- |
| [Host logs](../tests/log/run.sh) | Point `ONEIOS_LOG_DIR` at private logs or set `ONEIOS_LOGS` to a space-separated list. Compare repeated output in `out/rustport-log/`. Use `ONEIOS_DSC_DIR` for symbols. |
| [APFS fallback](../tests/image/apfs-fuse.sh) | `APFS_IMAGES` takes `IMAGE[:VOLUME]` entries. The Linux fixture needs `apfs-fuse` and uses `ONEIOS_APFS_TEST_REFUSE=1` to exercise a refused read. |
| [Interrupted log capture](../tests/cycle/run.sh) | `FAKE_DROP_NEW=1` tests reconnection after rotation. The cycle fixture needs the OneOS checkout, tmux and zstd. |
| [Damaged transfer](../tests/phone/session-cmds.sh) | `FAKE_PUSH_CORRUPT=1` makes the stand-in append a byte. The integrity check must reject the copy. |

### Android binary

The runtime package includes `bin/oneios-tool` and produces `oneios-tool-VERSION-android-arm64`
and its `.sha256`. The [Android app](../../../oneos/interface.md) runs one root
[serve process](serve.md) per flow. For a standalone cross-build from the repository root,
set `ANDROID_NDK` and select `linux-x86_64` or `darwin-x86_64`.

```sh
N="$ANDROID_NDK/toolchains/llvm/prebuilt/linux-x86_64/bin"
rustup target add aarch64-linux-android
CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$N/aarch64-linux-android30-clang" \
CC_aarch64_linux_android="$N/aarch64-linux-android30-clang" AR_aarch64_linux_android="$N/llvm-ar" \
  cargo build --locked --release --target aarch64-linux-android -p oneios-tool --manifest-path tools/oneios-tool/Cargo.toml
"$N/llvm-strip" --strip-all -o oneios-tool-android tools/oneios-tool/target/aarch64-linux-android/release/oneios-tool
```

Android uses the `copy_file_range` syscall directly and bionic's `SCHED_NORMAL`.
Only Linux and Android call `sched_getscheduler` and `sched_setscheduler`.

**Separate device test.** [serve-on-phone.sh](../tests/phone/serve-on-phone.sh) requires root,
One UI running and iOS stopped. It deletes `STAGE/work`, `work.out` and `work.err`.
The optional `prelink` test also removes `STAGE/work-prelink`. Preserve existing files first.
The `fetch URL` variant reads the IPSW directory and BuildManifest over the network.
Compare the last two timings of the one/all/one thread sequence after cache warmup.
Check hashes, copied trees, SIGTERM cleanup and `bye` (`threads=1`, `children=0`).
A host rehearsal uses `S=DIR`, `T=TOOL` and `NOT_ROOT_OK=1` with disposable data.

### Recorded results

| System and date in 2026 | Evidence |
| --- | --- |
| Linux x86_64, Nov 12 and 15 | Rust 1.98.0. First clean build 80 s with two jobs, 51 tests and 138 parity cases. With `serve`, 175 tests passed. Concurrent builds took 10–22 min. |
| macOS arm64, Nov 12 and 16 | Rust 1.99.1. Initial three tools compared. Complete workspace built, 16 common tests passed, phone kernel audited and real SystemOS read with `image apfs-copy`. |
| Android arm64, Nov 15 | Mac cross-build 26 s, 13.9 MB stripped PIE using `/system/bin/linker64`. Linux four-core NDK r28c build took 23 min with two jobs. With `serve`, 14,556,592 bytes, 12–22 min, 270–480 CPU s. Linux binary untested on device. |
| Galaxy S24 Ultra, Nov 15 | Root, One UI active, no guest. `ioslog boots` 3.1 s, `ioslog show --boot last` 4.0 s for 540,553 entries, `image apfs-ls` 0.07 s. This run did not cover prelink, remotezip, APFS copy or package checks. |

[Original test breakdown and measurements](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/tools/oneios-tool/commands/tests.md)

## The command line

Put global options before the group, as in `oneios-tool --jobs 4 --nice 15 image verify SET`.
Use separate [serve options](serve.md) after `serve`.

| Option | Behavior |
| --- | --- |
| `--jobs N` | 1–8 workers for hash lists, verification, APFS copy and parallel prelink work. Also sets range concurrency for `image fetch` and `remotezip get` without `-j`. Standalone defaults use Rayon's CPU count and eight ranges. |
| `--nice N` | 10–19 before spawning threads. Leaves realtime scheduling on Linux and Android. Android and `serve` default to 10. Never raises priority. |
| `--quiet` or `-q` | Suppresses [progress reporting](progress.md). |

[Job controls](../crates/oneios-common/src/job.rs) add cancellation, progress, temporary file
tracking and heat and battery checks for `serve` requests. Standalone checks cost one atomic load.

Invalid global options and most parser errors exit 2, including `ioslog`.
The [dispatcher](../crates/oneios-tool/src/main.rs) has compatibility exceptions.

| Group | Argument handling |
| --- | --- |
| `image` | Classic parser prints usage and exits 1. Extra positional arguments may be ignored. First repeated option wins. |
| `sym` | Exits 1. Accepts negative addresses such as `-0x20` and options after addresses. `kernel` and `macho` parse separately. |
| `log`, `prelink` | Missing or unknown subcommand exits 2, other argument errors 1. Log subcommands can ignore unused common options. |
| `serve` | Invalid command line exits 3. See [protocol completion](serve.md#how-it-ends). |
