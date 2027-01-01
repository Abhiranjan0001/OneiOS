# CLI integration and diagnostics

[Build guide](../building.md) · [Commands by task](../../tools/oneios-tool/README.md) · [Phone checks](phone.md)

## 10. Rust tools (`oneios-tool`)

[Build the CLI](../building.md#build-from-one-cli) on Linux x86_64 or macOS arm64.
Use Rust 1.95 or newer and the lockfile, including the pinned macos-unifiedlogs
dependency. Use UTF-8 paths. The CLI drops invalid environment names and replaces
invalid bytes in values with U+FFFD for itself and child processes only.

### Rust tool integration

| Task | Entry point and verification |
| --- | --- |
| [Image](image.md) | `oneios-tool build fetch`, `build image` and `image verify` cover profile checks, `SHA256SUMS`, volumes, seed, manifest and archive. Check the pinned decoded kernelcache hash regardless of the IM4P decoder. |
| [Kernel](kernel.md) | `build kernel` prepares ordered patches, board and defconfig. `kernel gen NAME` builds the archives from `board.toml`. GPU generation stages `DroidVMVirtioGpu3D.cpp` (blob and surface trail) and `NativeAdrenoAccelerator.cpp` ([A56 open types and composition](../a56-gpu.md)). `kernel build-record` captures VM provenance. |
| [Prelink](../../kernel/prelink/README.md) | Pair the actual build and require the audit and stub checks. [Golden tests](../../tools/oneios-tool/tests/prelink/compare-golden.sh) protect output parity. |
| [Runtime package](../../oneos/staging.md) | `build package` invokes `package check`, `manifest` and `archive`. Reject Apple content. Verify signed plug-in paths, records, hashes and notices. Keep the A56 `OneiOSRadeonMetal.bundle` name in sidecars. |
| [Android manager](app.md#install-the-oneios-android-manager) | `oneios-tool app install --release v0.1.121` illustrates tagged APK selection and SHA-256 verification. Installation changes the phone. Manager lookup tests use fake ADB and GitHub CLI. |
| [Gunyah](../gunyah.md) | `oneios-tool build gunyah host --no-docker` or `oneios-tool build all --profile 24C69 --with-gunyah-guest-kit --no-docker` selects the native module compiler, retaining requested host files. Without `pahole` it skips module BTF. Builds without modules need no Docker daemon. |
| [GSI](../treble.md) | `oneios-tool build gsi image` uses `mke2fs`, `fakeroot` and `e2fsdroid` on Linux. Verify root ownership, Android metadata and base SELinux labels, especially if optional tools are absent. Image creation ends on the host. |

`ONEIOS_FETCH_RANGE_MIB` caps each range for `fetch`, `download` and `zip-get` at
8–256 MiB (default 256, out-of-range values ignored, from Clysmic590/OneIOS-s25plus).
Compressed local tar extraction streams the archive, drains padding and checks the
decompressor exit without creating an expanded sibling.

`image seed-pack` writes members at independent offsets. Preserve the trusted
`data.seed` digest. Use `ONEIOS_IMAGE_TIMING=1` for phase timing and
`ONEIOS_SEED_SINK=map` (useful on tmpfs), `write` or `plain` (no `copy_file_range`,
also used on macOS) for comparisons.

### Check the CLI offline

With dependencies cached, run from the checkout.

```sh
cargo build --locked --offline --manifest-path tools/oneios-tool/Cargo.toml -p oneios-tool
cargo test --locked --offline --manifest-path tools/oneios-tool/Cargo.toml \
  -p oneios-phone -p oneios-ioslog -p oneios-fwprep --lib
cargo test --locked --offline --manifest-path tools/oneios-tool/Cargo.toml \
  -p oneios-tool --bin oneios-tool -- build_ikernel build_all::tests
```

- For [pairing](../port-handoff/kb-fixtures.md) and benchmark fixtures in
  `tools/oneios-tool/` run `cargo test --locked -p oneios-phone --lib -- --test-threads=8 benchmark:: kb::tests`.
  Voice Memos, Siri and `mic-suite` support `--analyze DIR` for saved evidence.
  Live tests can capture logs and screenshots. Packaging needs real XnuPrelink
  references including the 26C5035r fixture.
- `build_ikernel` tests compare the index's submodule pin with `IDROID_COMMIT`,
  exclude working edits from cached archives and check GPU manifests. See the
  [upstream comparison](https://github.com/tiann/iDroid/compare/b39c8ec7...1a7bdada)
  and [compatibility audit](../port-handoff/idroid-1a7bdada.md).
- `cargo test --locked -p oneios-tool metal_ikernel_patches_carry_cc_widget_and_clock_fixes`
  checks the 12 userland Metal2Vulkan patches by name, order and marker. Apply the
  [pinned series](../references.md#native-runtime-reference-pin), then
  [Android](../../runtime/ikernel-gpuhost/patches/metal2vulkan) and
  [userland](../../userland/metal/ikernel-patches/metal2vulkan) patches individually.
  Resolve conflicts in the affected patch and omit changes already upstream.
- For a clean source check, point `IDROID_GPU_SRC` at a fresh absolute path under `out/`.
  `oneios-tool build ikernel gpu --gpu-parts lib,driver` builds the Reims library,
  compiler and [patched Turnip](../port-handoff/turnip-loop-expansion.md). A prebuilt
  `TURNIP` skips that compilation. Check [Reims pressure](../port-handoff/s26-compile.md)
  and [GPU sources](../port-handoff/gpu-patches.md). Use `lib` alone for library and
  compiler changes. Both use the prepared lockfile, NDK binutils and 16 KiB jemalloc pages.
  iOS and macOS bundles include `RgfxMpsCaller.cpp`.
- `oneios-tool build guest metal-rt test` exercises the large shader-constant regression
  using the [pinned checkout and nightly](guest.md), opaque-pointer `llvm-as` and Vulkan
  1.3 `spirv-val`. Missing tools fail the test. No iOS SDK or device is required.
- `kernel/tests/host.sh` and `drivers/tests/host.sh` cover series, archive and driver
  integration. Hosted checks include [keystore selectors 34 and 93](../migration-24b156-2026-12-04.md)
  and the optional IPC deadline matcher.

### Guest preparation

Use `oneios-tool build ikernel guest --guest-parts PART` for [targeted builds](ikernel.md).
A successful cross-build establishes linkage. Run the corresponding signed guest
program only during separately authorized [device validation](diagnostics.md).

| Part | Selection |
| --- | --- |
| `oneios-app` | UIKit companion with NetworkExtension. [Saved Wi-Fi selection](../userland.md#import-a-saved-wi-fi-network) also requires matching host and session scripts. |
| `status-bar`, `boot-guard` | Default iOS/release parts. [2× notch](../userland.md#split-status-bar) uses `guest/usr/libexec/idroid-status-bar.dylib`. The [S25 FE startup guard](../native-runtime.md#s25-fe-springboard-startup) is arm64e. |
| `oneinstaller` | Opt-in app. [Installation](session.md#oneinstaller-and-ssh-on-the-running-guest) also links `/var/jb/bin/oneinstaller`. |
| `tests` | Includes `metalrecord`, `necpclaim`, `abi-necpclaim`, `abi-sendcontrol`, `abi-sockopt` and `abi-exec_pipe` with Darwin 27 declarations absent from SDK 26.5. |

[`oneios-tool build ikernel fwprep`](../port-handoff/fwprep.md) builds host and Android
preparers. Use a stopped **copy** with backed-up cache, disabled plist and prune stamp.
The reader checks DeviceTree padding, IPSW sections, APFS extents and slide mappings.

- `oneios-tool fwprep job -root DIR` migrates supported launchd caches from the stock
  backup. Check [the current stamp](../../tools/oneios-tool/crates/oneios-fwprep/src/launchd.rs)
  (iPhone v35). [Screen recording](../userland.md#screen-recording),
  [media jobs](../port-handoff/fwprep.md#screen-service-repair) and
  [old boot directories](../port-handoff/fwprep.md#retired-boot-directories)
  share this preparation. For a phone, review [the broader sync effects](v54.md#refresh-guest-policy-and-helpers).
- `oneios-tool fwprep registry -root DIR` repairs the retained DeviceTree's registry.
  Changed registries invalidate stale MobileGestalt data. Current roots retain their
  regenerated caches. See [Mac UUIDs](../port-handoff/fwprep.md#mac-volume-identifiers),
  [desktop preferences](../port-handoff/fwprep.md#mac-desktop-preferences)
  and [Shortcuts listeners](../port-handoff/fwprep.md#mac-shortcuts).
- Review the [GB locale](../port-handoff/fwprep.md#gb-locale-on-the-iphone-14-profile)
  and [Wi-Fi service removal](../port-handoff/fwprep.md#wi-fi-service-removal)
  procedures before changing a copy. Offline `fwprep camera ROOT PROVIDER CAPABILITIES.json`
  uses the saved profile. Add `-microphone` only with an appropriate audio driver.
  For [live profiles](v54.md#updating-native-v54-camera-support) use the narrow camera update.
- Fresh V54 host transfers account for optional regular `.key` sidecars per volume.
  Keep firmware, keys, scratch and backups private. Use [storage reporting](phone.md#native-ios-storage)
  and [icon recovery](../userland.md#persistent-icon-recovery) independently of a build.


### Inspect settings and staged components

1. Use `oneios-tool devices --json` to check profile names. [SCG13](../s22.md)
   and [NX809J](../redmagic.md) need a compatible app, runtime and switch scripts.
   Confirm `engine=ikernel metal=required` in host info for these profiles.
   A catalog entry or image choice does not establish a successful boot.
2. Check a local session config against the installed runtime's `lib/switches.json`.
   `oneios-tool conf show FILE --runtime DIR --json` lists parsed settings, unknowns,
   errors and warnings. A missing file is empty. `conf lint` checks without writing.
   [Catalog and write rules](../../tools/oneios-tool/commands/configuration.md)
   cover boot arguments, including settings without app toggles such as
   `decoder-av1-seq` (off globally, on for S25 Ultra).
3. Repair only invalid assignments with an explicit value. For example, if the
   user wants cellular enabled and the existing line lacks a value, run
   `oneios-tool conf fix FILE native-cellular=1 --runtime DIR`. Use `0` for off.
   Resolve all errors together. Unknown, repeated, valid or ambiguous targets need
   review. Exit status 1 means refused, 2 means bad syntax. Recheck mode, owner
   and SELinux label. Ownership and labels are best effort. Undo with
   `oneios-tool conf restore FILE`, which swaps in `FILE.bak`.
4. `oneios-tool image patches --stage DIR` reports 16 rows. Look for
   `sheng-gpu-addon=0` or `--disable-sapd` in `conf`. Check signed Mach-O platform
   and minimum OS with `oneios-tool image tweaks cdhash FILE`, including legacy
   iPhoneOS version commands. For optional packages see [jailbreak checks](../jailbreak.md).

For [SAPD](../sapd.md#the-build), `oneios-tool build guest sapd --component host,ios`
builds both binaries without downloading storefront assets. `--unicorn-tarball FILE`
selects a verified Unicorn 2.1.4 archive. `--unicorn-src DIR` defaults to `out/unicorn-src`,
with iOS under `unicorn-2.1.4` and macOS under `macos/unicorn-2.1.4`.

Check [native service selection](../sapd.md#native-ikernel) offline using private
scratch space outside the image and guest root. Omit `--kit KIT_DIR` if absent.

```sh
oneios-tool sapd native --image IMAGE --root IKERNEL_ROOT --out SCRATCH_DIR --runtime RUNTIME_DIR --kit KIT_DIR
```

Inspect `payload/` and `launchd.plist`. The command does not download, mount or launch.
A GPU-only add-on with `addons/oneios-anisetted` permits fallback to an enabled overlay,
kit or runtime. Explicit disable takes precedence. The matching runtime supplies
`payload/lib/liboneios-appleid.dylib` when present, otherwise the verified source copy
remains. Check [the listener](diagnostics.md#native-display-and-service-diagnostics)
separately. [Refreshing installed add-ons](session.md) changes the phone.

### Read saved iOS logs

Use a private [native log pull](../port-handoff/native-pull-log.md) retained with
`--keep` (`DIR/native`), a `.logarchive`, or a hosted Data image such as `data.img`.
Start with the same boot in both logs.

```sh
oneios-tool ioslog boots data.img
oneios-tool ioslog show data.img --boot last --proc backboardd
oneios-tool ioslog health data.img --detail
oneios-tool log summary xnuhost.log
oneios-tool log timeline xnuhost.log
```

- An interrupted APFS write can leave block 0 stale and the latest checkpoint
  incomplete. Compare stderr's selected and skipped XIDs with
  `oneios-tool image apfs-checkpoints data.img`. Use `--checkpoint XID` or
  `--block0` for comparison. [APFS checks](../../tools/oneios-tool/commands/image.md)
  cover compressed files and partition extraction.
- With `ioslog show`, `--dyld-cache MAIN` fills missing `uuidtext/dsc` strings in memory
  from the matching local `dyld_shared_cache_arm64e` and siblings. Existing tables win.
  Short persona names are handled on a private copy. Use guest time for analysis.
  `--library-times` is for decoder parity and runs 52× too slowly on a 19.2 MHz counter.
- [Health reports](../../tools/oneios-tool/commands/ioslog.md) count matching lines.
  Compare hangs (total, longest, over 1 s), watchdog and jetsam kills, XPC timeouts,
  crashes, stuck idle demotions and encode failures. Missing VirtualAudio initialization
  can explain lost sound, volume and haptics. Check the failed precondition, webcam
  subport and refused calls. Compare HID discovery and light ramps with CoreMotion
  faults. Add new kinds in [`KINDS`](../../tools/oneios-tool/crates/oneios-ioslog/src/health.rs).
- For account errors, run `oneios-tool ioslog appleid ioslog.txt xnuhost.log --detail`
  on complete logs. Check grouped causes before blaming the keychain. Throttle counts
  span requests. In [Music](../userland.md#apple-music-subscription-lookup-on-the-s24-ultra)
  distinguish Home and app-wide 403s from profile and library failures. Compare
  `itunescloudd` subscriber and Cloud Library flags.

### Interpret the host log

Read [the session summary](../../tools/oneios-tool/commands/log.md) from versions
through shutdown. Use `--since +120` for elapsed seconds, `--since 4900` for log
seconds, `--last 60` for the final minute, or `--all` to compare boots.

| Symptom | Evidence |
| --- | --- |
| Loading kernel | Process start, first `iKernel lock wait` in the window, then first frame. A manual stop can end a stalled session cleanly. |
| Blank display | `vulkan_frame` in `log summary --json` or `log-summary` records a direct Vulkan queue marker. Neither a GPU self-test nor a device profile proves presentation. |
| Exit 4 or memory pressure | Check GPU child status and first allocation failure even after a pipeline error. Check host pressure without a matching recovery and native processes shed as jetsam. |
| Watchdog or breakpoint | Separate process deaths, launchd exit and session status. A breakpoint alone is insufficient. In [#469](https://github.com/akshaynexus/OneiOS/issues/469) Settings and launchd failed over 17 minutes apart. |

Use [`sym find` and `sym callers`](../../tools/oneios-tool/commands/symbols.md) with
the matching dyld cache and slide. For hosted panics, specify the exact pair with
`oneios-tool sym kernel --kc FILE --kernel MACHO xnuhost.log`. Verify the printed
hashes and prelink record. Autodetection chooses the newest collection.
Keep the original debug-map objects or pass `--dsym` for file and line information.

### Share diagnostics safely

Run `oneios-tool log redact xnuhost.log ioslog.txt --out redacted --check` on
private copies. Stable tokens allow cross-referencing. Inspect the output and
`redaction-manifest.txt` manually before sharing. Directory mode can copy other
formats unchanged. Remove remaining personal data, credentials and Apple files.

For the app, review the [bundle and telemetry contract](../../tools/oneios-tool/commands/log.md).
A selected archive excludes current settings and iOS logs. Omit `include` for
defaults or supply a nonempty list. `include_metrics: false` keeps diagnostics
separate from opt-in performance sharing. Confirm the session fingerprint and
obtain consent before uploading anything. Never infer missing versions or settings.

Tracker challenges limit source logs and the unpacked redacted ZIP to 256 MiB each,
compressed ZIP to 100,000,000 bytes and metrics JSON to 64 KiB. A private
`--max-bytes` limit refuses oversized output without truncation. Omit it or use
zero for an uncapped private export.

### Android app requests

The [app protocol](../../oneos/protocol.md) describes `serve` request ordering,
cancellation, cleanup, thermal limits and progress. For an offline checksum check, use a copy
containing `image/` and its sibling `image.sha256`. Replace both paths with absolute
paths without `..`.

```sh
oneios-tool serve --stage /path/to/stage \
  --request '{"id":"1","cmd":"sums","dir":"/path/to/stage/image"}'
```

Require exit 0, an `ok` event and the expected file count. The default checks only
listed paths. Add `"strict":true` to reject unlisted files. Keep the original stage
intact and resolve missing files or mismatches before staging.

[Linux host measurements](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/build/tools.md#android-app-requests)
on four CPUs showed a 486 MB APFS copy to tmpfs falling from 1.39 s to 0.59 s
and eight 150 MB hashes from 5.39 s to 1.53 s (one versus four threads).
Rust prelink took 11.65 s versus 13.71 s for its predecessor, with identical
`kernel.kc` (`ffbe95f7…`) and 24 files. Disk and single-file hashing limit scaling.

[`oneios-tool mcp`](../../tools/oneios-tool/commands/mcp.md) controls a phone over
stdio. Typing uses a private pipe. Commands have 120 s for execution and collection,
1 MiB each for stdout and stderr, and process-group termination on timeout.
Run `cargo test --locked -p oneios-mcp` in `tools/oneios-tool` for synthetic tests.

### Preview release notes

[Preview the main and kit bodies](release.md#public-release-notes) before publishing.
Preview runs locally and leaves releases unchanged.

### Job progress

Preserve the thread environment and [progress settings](../../tools/oneios-tool/commands/progress.md).
For local non-loopback listeners, the reporter checks `T3CODE_HOST`, `T3CODE_PORT` and
the progress URL before sending the session token. The URL alone cannot authorize a host.
