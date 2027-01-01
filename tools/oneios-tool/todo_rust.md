# Rust CLI migration record

Use the [command reference](README.md) for current operations and the
[comparison index](commands/migration.md) to find evidence for a particular tool.
This record explains the 2026 port, the limits of those tests and what still needs
verification. [The original notes](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/tools/oneios-tool/todo_rust.md) retain the chronology, old file names,
individual runs and exact historical output.

## Summary

OneiOS uses `oneios-tool` for the build, image, kernel, package and phone workflows.
The repository retired its Python implementations and comparison tools in November.
[Section 7](#7-upstream-build-dependencies) lists the external dependencies that
remain. Old implementation selectors and retired scripts in diagnostic messages
do not provide a fallback.

- Compare parsed values and archive members for routine format changes.
  Check exact bytes when hashes, signatures or an ABI depend on them. Identify
  the writer revision before comparing seed, kernel build or manifest hashes.
- Treat a host build, stand-in test, real-input comparison and phone session
  as separate results. Follow the references below for later device evidence.
  An unverified case here describes the limits of a particular comparison.
- Keep firmware, caches, generated images and logs private under ignored
  `inputs/` or `out/`. Worktree-local outputs disappear with that worktree.

## Build and unit tests

Follow [Build and tests](README.md#build-and-tests) and
[interpret the comparison results](commands/tests.md#build-and-tests).
The [image crate](crates/oneios-image/Cargo.toml) enables `sha2/asm` and
needs a C compiler. Use separate `CARGO_TARGET_DIR` directories for independent
concurrent builds to avoid contending for Cargo's lock. Check the actual
output path before running a comparison.

The [first Linux run](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/tools/oneios-tool/todo_rust.md#L56-L73) used Rust 1.98.0 and passed 51 tests
(common 3, image 29 + 1 file test, iOS logs 4, host logs 7, symbols 7).
The initial Mac run used 1.94.1 before the iOS decoder landed. See
[later host, Android and S24 Ultra measurements](commands/tests.md#recorded-results).
These versions describe old builds. Use the current Rust minimum in the test guide.

## 0. Library choices

[The dependency guide](commands/configuration.md#the-rule-for-libraries) records
the maintained libraries and custom formats. The [original design review](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/tools/oneios-tool/todo_rust.md#L74-L139)
compared `akshaynexus/iOSPlus10`'s `op10tool` (1,347 lines for six tools)
with the first Rust port (9,567 lines, three tools and six crates). Matching
message and serializer bytes accounted for much of the extra code.
The [format changes](#11-format-compatibility) removed most of that work.

- The project keeps its APFS reader for sealed, multi-volume images and to
  read owners without mounting as root. In the Nov 12 source review,
  `Dil4rd/dpp`'s MIT `apfs` 0.4.1 handled metadata and decmpfs but read only
  the first volume and lacked hashed index nodes. SecurityRonin's
  `apfs-core` 0.3.0 had stub parsers. The review did not build these libraries.
- [sgan81/apfs-fuse](https://github.com/sgan81/apfs-fuse) (GPL-2.0) runs
  as a separate read-only reference on Linux. It lacks seal checks. The
  original review also identified FreeBSD fusefs and macOS macFUSE
  dependencies and no official Windows build. A mounted Data volume
  remains a valid decoder input.
- The project-specific code includes a single read for whole-file and
  parallel chunk hashes, the memory-mapped symbol index and the parser for
  damaged xnuhost records. Reassess low-level xattrs, timestamps and FIFO
  handling if library implementations can preserve link and owner behavior.
  A replacement dyld reader must handle local symbols in `.symbols`.
  Shared code such as APFS serves multiple subcommands.

## 1. Symbols

Use [the cache and index example](commands/symbols.md#sym) with the cache for
the **same build**. Retain the index and its `latest` pointer together or let
the first lookup rebuild them. For callers the Rust API exposes
`open_index`, `Index::find_slide` and `Index::name`.

On the Mac, the initial 24A446 index (`77bc8c6393da3e9bbb9c0be2af0c0e17`)
took 25–36 s in five runs and 62 s under load. `meta.bin`, `syms.bin`,
`names.bin` and `calls.bin` used about 0.6, 173, 700 and 195 MiB. Each
4-byte word gets one call bit. [The original timings](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/tools/oneios-tool/todo_rust.md#L140-L194)
compare six traces with and without a slide, out-of-cache addresses and
short traces. For 3,479 addresses the older reader took 1.87 s with a slide
and 52.9 s without. Rust took 0.100 and 0.167 s. Linux FUSE results ranged
from 4–649 s previously to 0.002–0.85 s for most Rust cases. See
[cold and warm timings and kernel coverage](commands/symbols.md#the-comparison).

A short trace can tie. The lowest candidate for the six-frame `locationd`
crash in `combo1` and `prev` was `0xdefc000` (PhotosUICore), but the known
slide was `0x135f4000`. Both tools warned `NOT reliable`. The nearest
`__TEXT` name has no symbol-end check, so a wrong slide can look plausible
with a large offset. The original comparison did not cover other caches,
a real Linux session log or names for stripped kext frames. Pairing records
are a possible source for those names.

## 2. Host logs

[Log views](commands/log.md#detailed-views) split joined records, repair
truncated prefixes and discard a cut final address. Stack runs compare
addresses only. On equal slide scores [the parser](crates/oneios-log/src/stacks.rs)
can pick the sole candidate placing the first writable mapping in the
2 MiB region starting at the most frequent `triggered unnest of range`
address. This inference agreed with three known slides.

The [four Mac logs](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/tools/oneios-tool/todo_rust.md#L196-L252) each contained one boot. Commands
took 4–9 ms, or 0.14–0.23 s for `stacks` on `diag` and `c2`. Slides
`0xedb4000` and `0x124d8000`, all 1,238 distinct `c2` frame lines and ten
table rows matched independent checks. Linux fixtures exercised only
thread samples and a crash. Multi-boot input used synthetic text.

- Treat swap-ring counts as lower bounds. The first line naming backboardd
  or SpringBoard cannot establish a spawn time or lock screen. Crash loops
  can lack individual launchd job transitions.
- `stacks`, `timeline` and `diff` still return text. The original request
  for separate GPU sizes/open/text/plug-in, HID, Wi-Fi, Bluetooth, audio,
  backlight, keystore and I/O-busy tables exceeded the original reports.
  Current pen and memory views cover selected HID and GPU records.
  Use raw lines alongside `diff` and `timeline` for missing fields.

## 3. Image tools

[Image validation](commands/image.md#historical-validation) and
[archive input tests](commands/package.md#the-comparison) cover the Linux
results. The early [Mac comparison](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/tools/oneios-tool/todo_rust.md#L253-L354) matched all 35
selected cases, including negative inputs. It skipped the whole-volume
owner walk. Both complete builds exited 0 with 22 filenames and 34 output
lines, but the byte comparison stopped partway through.

| Loaded Mac, seconds | Earlier tool / Rust, one run | Earlier tool / Rust, best of three |
| --- | --- | --- |
| Hash 10.4 GB OS | 9.10 / 5.80 | 12.96 / 6.92 |
| Hash 6.2 GB SystemOS | 6.46 / 2.80 | 7.94 / 3.64 |
| Owners under `private/var` | 3.95 / 0.04 | 6.17 / 0.08 |
| Copy that tree | 10.13 / 3.16 | 10.35 / 8.20 |
| Pack seed | 1.41–1.54 / 0.56–0.98 | 2.72 / 1.95 |
| Manifest | 14.49 / 5.98 | 21.48 / 7.83 |
| Verify | 16.55 / 5.96 | 25.44 / 8.81 |
| Complete build without archive | 40.1 / 22.1 | — |
| Copy, pack, manifest and verify only | — | 59.99 / 26.78 |

The Linux whole-volume owner walk fell from 385 s to 2.7 s. The missing
`kernel.kc` case illustrates an intentional difference. Rust reports one
`imagetool:` line and exits 1 instead of printing a traceback. TOML and JSON
errors use the Rust parser's text. Inputs require UTF-8 names. Later Linux
[build comparisons](commands/image.md#build-results) cover the hook and kernel
omitted in the first round.

A whole-file digest still requires an ordered read. A possible speedup
is hashing during copy. [Seed measurements](commands/image.md#seed-packing)
showed disk contention behind the anomalous 14.9 versus 12.0 s run.
Repeat the warm and mapped-writer comparisons on macOS. The IM4P pin
came from a different host, leaving a same-host `lzfse` comparison open.

## 4. Prelink

See the [individual steps](commands/prelink.md#individual-steps) and
[matcher identity](commands/prelink.md#matcher-identity-and-execution-order).
All twelve steps moved into Rust. For a change of XnuPrelink pin, review
`matcher.rs`, `emit.rs` and `layout.rs` against the new source. The port
at `9b950f2` omitted the unused `align_orders`, `validate_calls`,
`validate_diversity` and `diversity_data` methods. The matcher cache key
now uses the Rust matcher version and fixtures. Insertion order, set order
and seeded sampling can still change a chosen pair.

[The original dependency map](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/tools/oneios-tool/todo_rust.md#L355-L410) retains the legacy
per-file indentation and newline conventions. On a real kernelcache,
`roots` fell from 1.1 to 0.05 s and `hosted` from 5.3 to 1.7 s.
The Linux chain took 19 s versus 194 s under load. Separate earlier Mac
figures were 70 s cold and 19 s warm (match 20, emit 8, align 4, audit 3).
[Linux kernel comparisons](commands/prelink.md#historical-validation)
did not include Mac-built collection `eae11352…`.

On four Linux CPUs, CPU seconds per step were 3.9 for match, 2.0 for emit,
1.2 and 0.9 for the two align passes, 1.2 for audit, 0.9 for record,
0.7 for hosted and 0.4–0.5 each for classes, structors and vtables.
Parallelizing the kext scans gave little benefit. Sharing parsed kernel
and kernelcache data between steps and reducing repeated matcher work
remain candidates. Recheck map order, pair counts, stubs and the final
collection after any such change.

## 5. iOS logs

[Checkpoint recovery](commands/ioslog.md#why-a-checkpoint-fails) addresses
`short read at 1152903912689233920`. Block 0 referenced a reused object-map
block. The regression reproduced on a PC Data store with 94 checkpoints
(block 0 transaction 14). The validated reader chose transaction 198.
[Recovery results](commands/ioslog.md#recovery-evidence-and-limits) distinguish
that PC store from the affected phone copy, later S24 Ultra reads and
[Boot 40's native traces](../../docs/build/diagnostics.md#native-phone-validation).

### Parallel decoding

The [pinned Mandiant decoder](crates/oneios-ioslog/Cargo.toml) loads strings
by UUID and formats messages lazily. Filter cheap fields before `message()`.
The comparison needs the same iterator revision and
[timebase settings](commands/ioslog.md#clock-and-interval-accuracy).
The `--jobs` setting cannot split this decoder safely.

1. `visit_provider` and `visit_logarchive_tracev3_files` visit files in
   order. `tracev3::visit_tracev3` needs `&OversizeCache`. Its private
   `tracev3::oversize` module triggered compiler error `E0603` in the port.
2. An oversized message can use data from an earlier or later file, keyed
   by boot, index and process IDs. The first matching payload in visit
   order wins. Partitioning files between providers can change results.
   `elsa::FrozenMap` behind `Cell` and `RefCell` and `Rc` evidence also
   prevent shared concurrent use.
3. A future implementation needs an upstream public ordered oversize cache
   and separate string catalogs per worker, or thread-safe shared storage.
   Share time records and write results in file order with a `2 × jobs`
   window. An extra writer alone has little benefit with the existing
   1 MiB buffer. The [serial comparison](commands/ioslog.md#the-comparison)
   decoded 4,754,401 entries from a macOS 27 archive in 20 s.

### What remains unverified

- The [Nov 13 checks](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/tools/oneios-tool/todo_rust.md#L411-L481) left the original phone copy,
  real three-volume or torn-checkpoint cases, snapshots, the full OS file
  walk and real decmpfs kinds 4 and 8 outside the byte comparisons. Later
  [resource-map tests](commands/image.md#check-compressed-files) exercised
  uploaded and stock images separately.
- The Mac `ios3.logarchive` vs `ios3-log.csv` check needs the pinned iterator.
  Recheck the archive comparison after fixture generation changes. Mandiant's
  archives contain private logs and take about 2.4 GB unpacked. `ioslog save`
  still omits the `Info.plist` expected by Apple's archive viewer.
- Verify watchdog extension, XPC service and jetsam pattern coverage on
  real phone logs. The original device run covered `boots` and `show`.
  The [clock correction](commands/ioslog.md#clock-and-interval-accuracy)
  cannot always place records before the first timesync reference.
  Check upstream behavior before retiring `Clock` or `--library-times`,
  or switching from the pinned Git revision to a published version.
- `cycle collect` without `--pull-data` reads existing `data.img` or
  `ioslog.txt`. It cannot infer guest health from a missing source.
  For logs without a full copy use [`phone pull-log`](commands/phone.md#export-one-boot).

## 6. Phone, app and cycle

[Phone](commands/phone.md#evidence-and-limitations),
[app and cycle](commands/cycle.md#test-coverage) and
[session controls](commands/session.md) record different scopes.
The fork lookup, status checks, staging and log collection share
[one host fixture](tests/phone/lib.sh).

### Reproduce a stand-in failure

1. Read [the comparison harness](tests/phone/modes.sh). It takes `phone`,
   `app` and `cycle`, defaulting to all three. Select a fresh `MODES_RUN`
   directory or use the unique default under `out/rustport-modes/`.
   Each suite gets its own `WORK`. On macOS, put Homebrew GNU coreutils
   and GNU sed first on `PATH` for `stat -c`, `date +%N`, `sed -i`,
   `timeout` and `sha256sum`. Perl provides `setsid` where missing.
2. [Fake adb](tests/phone/fake-adb.sh) rewrites phone paths under a private
   directory, simulates `su` refusal and records original root commands in
   `FAKE_ROOT_LOG`. Check that a new command cannot walk device trees.
   [The root fixture](tests/phone/fake-root.sh) delegates status, begin,
   receive and finish to the fork under `ONEIOS_TEST_ROOT`. It simulates
   switch and return, including a growing `xnuhost.log` and `return.outcome`.
3. Check both `FAKE_PROC=host` (readable Linux `/proc/self/cmdline`) and
   `FAKE_PROC=stand-in` (macOS default, also exercised on Linux). The latter
   maps `/proc` to `.fake/proc` using `sed -E`. Each `fake-xnuhost` owns
   a `PID/cmdline` while live. The fixture removes stale entries. Add the
   needed entries for new readers and compare the actual session script
   with the recorded one.
4. Check the per-suite output and require no surviving fake sessions.
   `end_case` and exit traps terminate process groups and background jobs.
   A Perl watcher converts Ctrl-C during a command to SIGTERM (143) because
   a handled SIGINT can return 0 and leave Bash running. The cycle tests
   unset `TMUX` and isolate the server with a short `TMUX_TMPDIR` to fit
   the 108-byte Unix socket path limit.

### Recorded failures and coverage

The [stand-in record](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/tools/oneios-tool/commands/phone.md#L344-L426)
keeps the successive suite counts, prerequisites and exclusions.

- Linux Nov 12 staging and sums matched on two 64-check runs. Missing
  procfs reproduced all 12 Mac phone failures and 31 of 34 cycle failures.
  Stale sessions hid refusal checks and log growth likely affected two
  comparisons. A main-checkout symbol index contaminated the no-index
  case, so its fixture now uses a separate repository.
- On Nov 13 two Linux runs passed 76 phone, 65 app and 95 cycle checks in
  **each** mode plus cleanup after interruption. Two concurrent Nov 15
  cycle runs against fork 0.4.86 and PR #3's 0.5.14 merge passed 103 checks
  in each mode without affecting another tmux server. Read the fork's
  current version when checking `summary.md`.
- On Mac Bash 3.2 a `case` arm inside command substitution prematurely
  closed the substitution. Parenthesizing `(bin/*)` restored file lists
  and resolved `manifest.json has no "files" list`. The Nov 23 suite went
  from 168 passes with failures to 265 passes, skipping hardware backends.
- Linux coverage at different revisions included 94 session, 24 Wi-Fi
  (P2P and Wonder), 30 fork-dependent USB (`--usb-watch`), 34 hardware backend (12 haptics),
  12 local service, 38 process-list and 14 QRTR cases. The QRTR fixtures
  cover staged and temporary sensor tools, cleanup and a closed socket.
  The counts overlap across revisions.
- A failed `collect` once appeared below a successful cycle result. The
  summary now uses the step table and returns 1 on failed collection.
  Split runs read the saved log for markers when no watch ran. Eight
  regression checks cover the two Nov 13 failures.

### Device and filesystem gaps

[The initial test matrix](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/tools/oneios-tool/todo_rust.md#L483-L548) calls for separate evidence
of the following behavior. Back up affected files first and use the
[installed-system checks](../../docs/build/phone.md#boot-an-installed-system)
for an authorized session.

- Verify the actual root shell, launch response and adb continuity across
  the framework stop. A detached switch can release adb before
  `@@OK switch`. Check a new `epoch` in `switch.log`. PID and control
  state can briefly disagree. The filters, reconnect behavior, real
  build timestamps and lock coordination need full-cycle coverage.
  `--analyze` runs at the end. It cannot name stacks as they arrive.
- Independently compare a real APK's v2/v3 certificate with
  `apksigner verify --print-certs`. Check local and release installs,
  the submodule build and all three staged script hashes against app pins. A fake Gradle or release download cannot
  establish those results.
- On the S24 Ultra check the touch node at 1, brightness 1–12,750 and the
  saved One UI value. After a display repair verify the old helper exited,
  the new mount namespace is correct, `layer up` and `first frame posted`
  correspond to a visible frame, touch wakes and return restores brightness.
  Replaced helper files also need correct runtime hashes and readiness.
- [Sparse transfer evidence](commands/transfer.md#transfer-evidence) covers
  Linux tmpfs and btrfs. The earlier Mac 64 GiB copy took about six minutes.
  Mac APFS `SEEK_DATA` and `F_PUNCHHOLE`, Linux ext4 and f2fs allocation,
  wireless chunk verification and source interruption need separate checks.
  Compare punched and unpunched extents, block counts and cost per 1,000
  punches. `ONEIOS_SPARSE_PUNCH=0` disables the optimization. The host
  filesystem determines allocation. Leave room for a dense file.

## 7. Upstream build dependencies

[Tracked-file checks](../../.github/scripts/check-tracked-files.sh) reject
Python sources, bytecode and executable Python shebangs in OneiOS.
[The IIG fixture](tests/kernelpy/fixtures/iig.in) is non-executable data.
The [retirement table](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/tools/oneios-tool/todo_rust.md#L556-L623) lists earlier callers, test
fixtures and replacement dates. Use [Rust build entry points](../../docs/building.md).
Selected upstream components still need Python on the build host.

| Component | External work used by the Rust build |
| --- | --- |
| [Hosted kernel](crates/oneios-kernel/src/hosted_build.rs) | Pinned UniXNU driver, [board](../../kernel/device/board.toml) corecrypto and libpthread kernel steps, Linux toolchain IIG. [Source preparation](crates/oneios-kernel/src/source_prepare.rs) and [post-link sealing](crates/oneios-kernel/src/source_crypto.rs) have Rust implementations. |
| [Storage](crates/oneios-kernel/src/build_oneios_hosted_storage.rs) and [GPU](crates/oneios-kernel/src/build_oneios_gpu.rs) | UniXNU storage headers and a staged portion of UniXNU-droidvm's GPU build up to its accelerator step. |
| [Guest Metal](crates/oneios-tool/src/build_metal.rs) | Staged Droid-VM-UniXNU Turnip, Adreno plug-in and bridge tools, Mesa's Meson build, Mako and PyYAML. |
| [Gunyah](commands/components.md#build-gunyah) | [Droid-VM device tree](crates/oneios-tool/src/build_gunyah/adt.rs), [virglrenderer format table](crates/oneios-tool/src/build_gunyah/crosvm.rs) and [EDK II firmware](crates/oneios-tool/src/build_gunyah/firmware.rs). |

Tests retained intentionally malformed archives and independent comparison
inputs. [Guest helper tests](../../userland/tests/host.sh) covered 11 cases
and 89 checks. Dropbear source edits became a [separate patch](../../userland/helpers/dropbear-oneios.patch)
that reproduced the earlier tree with zero fuzz. The original comparison
did not rebuild the `oneios-hosttests:3` container or rerun the November
host helper, package, guest toolchain and JSON suites on macOS.
The earlier Xcode signing comparison applied to the predecessor.
[Guest signing](commands/ios.md#ios-toolchain) still requires `codesign_allocate`.

## 8. Kernel records and generators

[Archive generation](commands/kernel.md#board-archive-generators) uses
[`drivers/sources.txt`](../../drivers/sources.txt) for additional drivers.
Some generated text, reviewed records, patches and comments still identify
retired tools. Changing these inputs can change a build ID. Keep provenance
and refresh expectations only alongside a justified source change.

The original port was `a5b2d95`. [Generator revisions](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/tools/oneios-tool/todo_rust.md#L624-L654)
identify board, storage, AES, keystore, audio, GPU, display, network, HID,
build record and layout changes separately. A `build/` ignore rule originally
excluded 17 generated files and broke four tests. All 17 matched when
restored. [Golden checks](commands/kernel.md#the-goldens) compare staged
files independently of object timestamps. Historical style warnings in
the display, HID and network generators predate later edits.

The [Mac checks](commands/kernel.md#the-mac) remain distinct from Linux
evidence. Compare the generated sources and bindings on Xcode 27.2,
the hosted and VM records, real KDK headers and the redirect and disk
attachment paths. A synthetic package covers only the reader.

## 9. Service jobs and performance

[The Android protocol](commands/serve.md) defines the root process, queue,
limits and terminal events. Kotlin integration and packaging belong to the
app. The service avoids subprocesses. Keep work needing adb, Git, FUSE or
external compilers in the host commands.

- In long operations use [`job::check` and `job::count`](crates/oneios-common/src/job.rs)
  to handle cancellation, heat and progress. For new temporary outputs,
  register `NAME.part` with `job::temp` and rename last. Distinguish
  resumable parts, committed files and list updates from guarded paths.
- [The download review](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/tools/oneios-tool/commands/serve.md#L314-L331)
  found `http-downloader` 0.3 and `fast-down` 7 supported ranges and resume,
  `trauma` 3 resumed one stream and LGPL `downloader` 0.2 supported neither.
  All four added reqwest/Tokio. Scoped ureq workers kept the existing TLS
  stack, resolver, pause and retry events and durable transfer state. The
  review did not compare Android performance.
- On a Linux CPU without SHA instructions, one `sha2` stream processed
  ~235 MB/s against ~430 MB/s for GNU `sha256sum`. `sums` parallelizes files.
  `verify` can also parallelize chunks. The 10.4 GB OS file needs its own
  arm64 measurement with SHA-2 acceleration.
- [Historical host results](commands/serve.md#historical-validation)
  reflect competing builds and nice 10. Compare one worker against all
  available workers after warmup on the same storage. Check thermal
  readings, pauses, cancellation time and `bye` cleanup. A network stall,
  DNS lookup or uninterrupted matcher pass can delay a stop.
  [The device test](commands/tests.md#android-binary) clears scratch paths.
  Its stop latency, service heat limits and full prelink still need
  separate device evidence.
- [The image builder](crates/oneios-imagebuild/src/lib.rs) now calls
  `profile_text`, `record_plain_input`, `seed_pack_line`, `manifest_line`
  and `oneios_tweaks::run_hook` directly. Three synthetic service tests
  and a 51.6 s Linux run with encrypted local members tested portions
  of the flow. [The Nov 21 matrix](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/tools/oneios-tool/todo_rust.md#L656-L730) left a complete
  remote build from only profile and runtime, and a phone run measuring
  time and heat for 16.5 GB of writes, unverified.

## 10. Image tweaks

[Hook API 1](commands/package.md#hook-api-1) describes the same Rust
implementation used by image builds and `serve`. [The Nov 21 comparisons](commands/package.md#the-comparison)
checked 33 cases and retained the 38-case [root-tweak suite](crates/oneios-tweaks/tests/roottweak.rs).
The `plist` crate handles binary lists with shared containers. The tests
ran without root. They leave [`lchown`](crates/oneios-tweaks/src/tree.rs)
on a phone, a complete service hook reading `os.img` and macOS execution
outside their coverage.

## 11. Format compatibility

On Nov 21 the project stopped reproducing legacy serialization solely for
byte comparisons. [Before and after results](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/tools/oneios-tool/todo_rust.md#L755-L782) and the
[image format](../../docs/image-format.md) explain the resulting changes.
Recompute affected records together. Preserve the old set and Data store
before testing a different seed. A new seed can reinitialize Data.

| Writer | Compatibility boundary |
| --- | --- |
| [JSON](crates/oneios-common/src/json.rs) | The ordered value type remains. ASCII indented manifests, reports and boot contract matched on 24A446. Compact JSON drops spaces in metadata, owner lists, tweaks and seed output. Non-ASCII text uses UTF-8, floats can use `1e20`, NaN becomes `null`. Compact bytes changed the golden kernel build ID suffix from `2943666e6a69` to `0702162a660f`. Keep `serde_json/preserve_order` off workspace-wide for decoder stability. |
| [Tar](commands/image.md#seed-compatibility) | `tar::Builder` changed seed and package bytes while preserving members. Parallel seed contents still use precomputed offsets. The 24A446 seed changed from `27ec4e10…` to `5406d527…`. |
| [Property lists](crates/oneios-tweaks/src/plist.rs) | The tweaks' `P` tree preserves values. `.GlobalPreferences.plist`, `com.apple.springboard.plist` and `com.apple.migration.plist` changed bytes. `tweaks.manifest.json` records new hashes. |
| [Prelink XML](crates/oneios-prelink/src/prelink_xml.rs) | `OSUnserializeXML` accepts `&lt;`, `&gt;` and `&amp;` only. Literal quotes and apostrophes keep the 24A446 collection loadable and `kernel.kc` at `276aadac…` for the compared inputs. |

Keep [selection order](crates/oneios-prelink/src/pyset.rs) for first-match
and holdout behavior. Changing it requires a separate audit and boot.
`pyrepr.rs` and `py.rs` retain diagnostic wording, log JSON tables use
one row per line and [test archives](crates/oneios-testkit/src/mktar.rs)
can contain refused names such as `../x`.

Linux host tests and full verification covered sets produced on either
side of the change with the v0.1.12 kernel and the older Nov 11 set.
The [PC boot](commands/image.md#seed-compatibility) exercised the new
seed. That comparison did not include a phone boot.
