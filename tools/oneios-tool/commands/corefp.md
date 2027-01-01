# CoreFP reference

[CLI reference](../README.md) · [Image tools](image.md) ·
[Native benchmarks](native.md#native-benchmarks)

Use `oneios-tool corefp` to inspect the Android libraries shipped with Apple Music
and interpret an existing hosted boot log. Keep APKs, libraries, seeds, images and
kernels private under ignored `inputs/` or `out/`. Exclude them from releases.

## CoreFP and the hosted bridge

Apple Music's `lib/arm64-v8a/libCoreFP.so` is an Android ELF audit artifact with bionic
imports and a JNI entry point. iOS does not load it as an IOKit service. Droid-VM
reported that a missing service left fairplayd, lockdownd and dependent apps hung.
The hosted [FairPlayIOKit bridge](../../../kernel/patches/oneios-hosted/fairplay)
provides the service and software identity interface while the stock kext is FORCE_OUT.
Series 0118 builds `liboneiosfairplay.a` through the kernel driver's
`oneios-tool kernel gen fairplay` (`UNIXNU_DEVICE` set). The branch enables the
bridge by default. `oneios-fairplay=0` disables it. `--no-fairplay` omits the image kit.

| `oneios-tool corefp` command | Inputs, output and exit conditions |
|---|---|
| `fetch --out DIR [--package PKG]… [--arch ARCH]` | Optional APKPure mirror, newest matching APK or XAPK per package, default arm64-v8a. Use an empty directory. `@@APKFET file: NAME SHA256 BYTES` then `fetched:`, or `none:` (0, no matching library). Error 1, usage 3. Independently verify third-party inputs before use. |
| `unpack APK DIR` | APK or XAPK to `DIR/lib/arm64-v8a/` plus `corefp.json` recording source, package and CoreFP SHA-256. |
| `deps SO [--check]` | NEEDED, imports, exports and relocations. A missing bootstrap binding fails `--check` (1). |
| `run SO [--stub DIR] [--ndk PATH] [--qemu PATH]` | Runs the trusted object's initialization with static NDK Clang `stub/loader.c` under qemu-aarch64 user mode. Exit 0 means imports bound and `JNI_OnLoad` returned. Input, build or process launch errors return 1. Stub refusal, mapping failure, missing entry or emulator failure can return 3. No kernel boot occurs. |
| `boot LOG` | Scans a text log for selector reports, fairplayd spawn and `error = 3`, lockdownd/accountsd stalls, AMSErrorDomain, itunescloudd, amsengagementd and MobileStore. |

The [selector table](../crates/oneios-corefp/src/selectors.rs) labels the project's
software ABI. Handshake 0–5, keyseed 7 (32 bytes), verify identity 8, scoped identity
21, device identity 22, hardware info 23, device type 26 and adid provisioning 100
supersede the original provisional numbering. The recovered frame shapes do not prove
the operation assignments. Look for `oneios-fairplay: FairPlayIOKit started in software`
and `oneios-fairplay: selector N … from NAME`. Unknown calls can log once per selector
and process with `0xe00002c7`. A successful open or software identity response cannot
establish Apple attestation, licensing, purchase or protected playback.

## Placement and SAPD

For a service update, choose [local SAPD outputs](ios.md#prepare-a-local-sapd-update)
or [prepare app files](ios.md#inspect-or-prepare-a-staged-set).

| `oneios-tool` command | Scope |
|---|---|
| `image fairplay-patch [SET]` | **Edits a built set in place** (default `out/image/24B156`, also `--set SET`). Uses local `--libs DIR` or APK/XAPK, otherwise `inputs/corefp` then `out/corefp`. Writes `overlay/userland/corefp` (`--overlay O`) and optionally `--seed-tree DATA` under `oneios/corefp`. Checks bindings and hashes. `--kernel P` verifies P and `P.hashes` and copies them to `--kernel-out DIR` (default `out/fairplay-kernel/24B156`). Exit 0 verified, 1 input/check failure, 2 usage. |
| `image corefp-place --stage STAGE --out DIR` | Reads staged manifest and supplied base/split APKs (repeat `--apk FILE`) or `--libs DIR`. Writes **only** the empty output directory's overlay and revised manifest. `@@COREFP file: PATH SHA256 BYTES` then `placed:` with file count, manifest hash/size and CoreFP hash. `none:` means no library (0), `error:` fails (1). The [app](../../../docs/corefp.md) installs separately. |
| `sapd native --image IMAGE --root IKERNEL_ROOT --out SCRATCH_DIR [--kit KIT_DIR] [--runtime RUNTIME_DIR]` | Private offline `payload/` and `launchd.plist`. Explicit disable wins. A compatibility-only GPU add-on with anisetted allows overlay, kit or runtime services. Verifies source and matching runtime add-on against `runtime.json`. A verified runtime matching the build can [replace all four libraries and both daemons](../../../docs/sapd.md#native-ikernel) in scratch. Older runtimes can fill gaps without replacing existing files. Exit 0 ready or off, 1 failure, 2 usage. xnuhost mounts only after fresh `sapd-native: ready`. |

`oneios-tool sapd kit-fetch --out DIR [--release TAG]` requires an absent or empty
directory. The default is the latest `sapd-kit-*` release from `akshaynexus/OneiOS`.
It checks `sapd-kit-<VERSION>.tar.zst` against `.sha256` before extracting the
[allowlisted kit](components.md#build-kit) with ruzstd. The phone needs no zstd tool.
Four size- and hash-checked OS X 10.9 assets go to
`sapd-home/Library/Caches/ipatool/sap/apple-assets-v2/`. `sapd-home/fp-engines/`
holds AOSKit_x86_64 and optional AppleAccount_26A434. Missing arm64 AppleAccount
blocks iCloud sign-in. Its absence or an unavailable arm64 FairPlay pair raises a
warning. `@@KIT file: PATH SHA256 BYTES` precedes `@@KIT placed: N files`.
`@@KIT none: WHY` means no release (0, empty), `@@KIT error: WHY` fails (1),
usage exits 3. The result is an input to `image sapd-place --kit DIR`.

## Recorded checks

The [2026-12-03 host tests](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/tools/oneios-tool/commands/corefp.md#L97-L138) used Apple Music 7.1.0-beta,
synthetic ARM64 and log fixtures, and a mock image, seed and kernel. CoreFP bound 31
`@LIBC` imports and applied 190 RELATIVE and 31 JUMP_SLOT relocations. CoreLSKD had
32 imports and 1,527 relocations. Both returned `0x10006` (JNI 1.6). Crate and
kernel checks covered binding and selector parity, board startup, force-loads, gates,
self-test and response layout. These checks did not boot the phone. Verify the
service start, actual calls and absence of the reported stalls on device. The S24
Ultra release default still requires an A/B boot.
