# Release package reference

[Release assets](releases.md#what-a-release-is) · [Manifest](#runtimejson) ·
[Exclusions](#what-is-never-in-a-release) · [SAPD](#the-sapd-kit) ·
[ELF checks](#what-a-release-must-be-able-to-load) · [Build](#building-a-package-on-a-mac) ·
[Upgrades](#how-the-oneos-fork-consumes-it)

## What a release is

A runtime archive contains OneiOS code and build records. It can update independently
of the Android manager and the owner's private image. For the full release, follow
the [publication checklist](releases.md#cutting-a-release). Building a package alone
does not publish it or install anything.

The [Rust assembler](../tools/oneios-tool/crates/oneios-tool/src/build_package.rs)
writes a zstd level 19 archive with `runtime.json` first, regular files and no
enclosing directory. It uses ustar headers, owner 0:0 and `SOURCE_DATE_EPOCH`
(the current commit time by default). Checksums use `<64 hex>  <filename>`.

For the [Android importer](../oneos/staging.md#shared-archive-rules), keep the runtime
within 512 MiB compressed and 2 GiB expanded. The maximum zstd window is 128 MiB.
Paths must be relative, at most 200 characters and free of `..`. Each segment matches
`[A-Za-z0-9_][A-Za-z0-9._+-]*`. Exclude links, special files and file/directory collisions.

### Android runtime and catalogs

| Location | Contents and checks |
| --- | --- |
| `bin/xnuhost` and helpers | ARM64 Android booter and bridges. The development placeholder exits 2 and cannot pass CI release verification. |
| `bin/oneios-tool` | Stripped API 30 Android CLI. The manager runs one `serve` process per flow. [CI verifies the standalone copy](release-pipeline.md#oneios-tool-for-the-phone). |
| `bin/*ctl` | [Hardware checks](../oneos/staging.md#hardware-check-interface) run as root beside One UI. |
| `scripts/` | Executable `oneios_switch.sh` and `oneios_return.sh`. The root script installs the pair atomically into the stage. |
| `lib/profiles/` | [IPSW metadata and host records](../profiles), with commas changed to hyphens in filenames. Profiles contain member names, sizes and hashes. |
| `lib/switches.json` | Version 1 [switch catalog](switches.md) with rules, defaults, off values, UI text and phone state. Read the installed catalog with `oneios-tool switches --json --runtime DIR`. |
| `lib/devices.json` | Models, SoCs, platforms, takeover, test status, notes and image choices from `oneios-tool devices --json`. [Repository copy](../devices.json) supports checks before staging. |
| `lib/checks.json` | Hardware check definitions from `oneios-tool checks --json`. `oneios-tool checks classify ID --exit N --kv` reads output on stdin. Use `--timeout S` or `--missing NAME` for those outcomes. |
| `lib/kb/<build>/` | Format 2 pairing files generated from [prelink records](../tools/oneios-tool/crates/oneios-phone/src/kb.rs). The APK must omit `assets/kb*`. |

OneOS runs `bin/gpuctl`, `bin/bridgectl`, `bin/wifictl`, `bin/brightctl`,
`bin/batteryctl`, `bin/thermalctl`, `bin/sensorctl`, `bin/displayctl`, `bin/camctl`
and `bin/encctl` from the staged runtime. Classify the output against its catalog.

The switch catalog dates to 2026-11-25. Device metadata followed on December 3.
The December 7 update added checks and moved roughly 42,000 lines of pairing data
out of the APK. Each `kb.json` names a device, build and kernelcache SHA-256. The
packager verifies listed hashes for `profile.toml`, `reviewed.json`, `pairs.json`,
`stubs.json`, `lead.json`, `user.json` and `match/fixtures/`.

### Hosted XNU and GPU plug-ins

Each hosted slot has a [source-built kernel](release-pipeline.md#the-kernel-in-a-release),
its `xnu.macho.build.json`, and matching guest components. Use `KERNEL_DIR`,
`METAL_DIR` and `CAMERA_DIR` for a supplied default slot. `KERNEL_MORE_DIRS` and
`METAL_MORE_DIRS` take space-separated directories for other builds.
The [local release](release-local.md#select-guest-builds) supplies these automatically.

- Under `lib/guest/`, the Adreno slot contains `NativeAdrenoMetal.bundle`,
  `NativeAdrenoMetal.build.json` and `camera/H9ISP.mediacapture`. The camera requires
  its matching Metal bundle. Image creation selects the bundle by `oneios-target`.
- `METAL_BOOT_ADDON=1` packages `kernel/gpuaddon` and `gpuaddon.cdhashes` for each
  slot. This NGPUADD2 archive includes the graphics and capture plug-ins, five
  compatibility libraries (with the Music Radio observer) and two daemons. The [image's own sidecar](../runtime/xnuhost/src/addon.rs)
  takes precedence. Otherwise the matching runtime sidecar supplies updated files
  and trust hashes for that boot. Mismatches leave the image's plug-in in place.
  [Check each CDHash against the archived bytes](#check-a-runtime-stage).
- [A56](a56-gpu.md) adds `OneiOSRadeonMetal.bundle` and `OneiOSRadeonGL.bundle`
  with separate records via `METAL_AMD_DIR`. For `iPhone10,3 20F66`, image creation
  or kernel update places the Radeon bundles in `kernel.kc.gpuaddon` and records
  their CDHashes in `owner-trust.json`. This is a hosted path.

[Early packages](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/release-package.md?plain=1#L187-L190) measured about 36 MB unpacked for Adreno
(2026-11-24), 37 MB for Radeon (November 25) and 9.7 MB for the boot add-on
(November 28). [#86](https://github.com/akshaynexus/OneiOS/issues/86) explains
why a v0.1.36 image could still use its old plug-in after a v0.1.38 runtime update.

### Native iKernel, OneMacOS and Gunyah

Both CI and local releases include iKernel. For a standalone package, use
`oneios-tool build package --with-ikernel VERSION`. The [validator](../tools/oneios-tool/crates/oneios-tool/src/build_ikernel.rs)
requires **both GPU backends** and the **V54 guest kit**. It checks the Reims GPU
stack and the UniXNU/NativeMetal bundle, including its binary, plist, target and
build record. The record must name `sources.UniXNU-NativeMetal`. A legacy
`metal2vulkan` record fails. Check the [additional release requirements](../scripts/release/ikernel-members.txt)
before publishing a developer package.

| Location | Requirements |
| --- | --- |
| `bin/ikernel`, `bin/ikernel-gpuhost` | Executable Android ports of tiann/iDroid. Verify both hashes before takeover. |
| `bin/`, `lib/`, `lib/guest/reims-graphics.bundle/` | Reims host library and shader compiler, Vulkan shim, four hooks, Turnip and signed guest graphics with `wire-version-3`. Non-Adreno hosts use vendor Vulkan. |
| `lib/guest/ikernel/24B156/` | Native V54 guest files. The release includes audio, camera, DNS, GPS, Ultra layout, VPN, boot guard, status bar, camera zoom, installer and the signed OneiOS app. |
| `lib/guest-mac/` | Mac Reims graphics, audio and DNS are required for runtime publication. CI also builds and verifies `idroid-mac-input`. See [#644](https://github.com/akshaynexus/OneiOS/issues/644). |
| `bin/oneios-gunyah` and `lib/gunyah/` | With `--with-gunyah`, include the executable, crosvm, EDK2 and GKI 6.1, 6.6 and 6.12 modules. |

The V54 base set has the audio driver and plist, `ISP.mediacapture`,
`idroid-dns` and `ikernel-gpsd`. Release checks also require `idroid-installd`
and the other members above. The companion uses identifier `org.oneios.ControlCenter`,
a matching plist and 120- and 180-pixel PNG icons. The packaged guest app uses `-2x` and `-3x`
in icon filenames. The installer restores `@2x` and `@3x`.

The [Gunyah runner](../tools/oneios-tool/crates/oneios-tool/src/build_runtime.rs)
links Android libc and libdl dynamically for vendor audio. The standalone assembler
copies the KernelSU hugepage module when present. CI requires it. [EFI loaders
and guest seeds](gunyah.md#on-phone-setup-with-the-guest-kit) are separate options.
A seed requires the loader manifest and a Linux host build.

Experimental local `build all` options include `--with-ikernel-passcode` and
`--with-ikernel-face-id`. A Face ID package needs all three files together,
`liboneios-faceid.dylib`, `oneios-faceunlockd` and `liboneios-passcode.dylib`.

### Notices and source attribution

Retain `LICENSE`, `NOTICE`, the [kernel APSL notice](../kernel/NOTICE.kernel),
`LICENSE.ikernel` and `lib/LICENSES.ikernel-gpu.txt` where applicable.
The [notice builder](../tools/oneios-tool/crates/oneios-tool/src/build_package.rs)
takes license texts, source URLs and pins from the relevant checkouts and records.

- The runtime credits the shared AWDL core to brunostjohn/ios-on-switch-lmao and
  OneiOS (BSD-2-Clause-Patent). Native ports and iDroid guest components carry
  GPL-3.0-or-later. The Apps tab credits Elijah ([#632](https://github.com/akshaynexus/OneiOS/pull/632))
  and TrollStore. The experimental Face ID components credit ios-hyper.
- `lib/guest/NOTICE` identifies UniXNU/NativeMetal (BSD-2-Clause-Patent) and Mesa
  compiler sources. Fallback builds include metal2vulkan (GPL-2.0-or-later or
  LGPL-3.0-or-later), Mesa Turnip, NativeMetal, NativeAdreno and AdrenoPM4 (MIT),
  Droid-VM-UniXNU and NativeMobileDisplay (BSD-2-Clause-Patent).
- Radeon records credit Mesa radeonsi, Jesvi-iOS, iOSPlus10's NegroniGL and
  libdrm 2.4.133. Keep the [pinned references](references.md), applicable Mesa
  license texts and [GPU patch provenance](port-handoff/gpu-patches.md) together.

## runtime.json

Read the manifest before choosing components. The [manifest writer](../tools/oneios-tool/crates/oneios-package/src/pack.rs)
emits format 1, name `oneios-runtime`, architecture `arm64`, `session_abi: 1`,
`image_formats: [1]` and entry point `bin/xnuhost`.

| Field | Meaning |
| --- | --- |
| `version`, `git` | Version must equal the archive version. `git.commit` records HEAD. `git.dirty` checks tracked changes in `runtime/` and `kernel/` only. |
| `min_oneos_fork`, `placeholder` | Minimum compatible app and whether this is a test booter. |
| `files` | Every payload except `runtime.json`, with relative path, byte size, SHA-256 and mode `0755` or `0644`. Limit the manifest to 4 MiB and 1–4,096 unique files. |
| `kernel`, `kernels` | Default kernel or null, then all kernels, default first. Each entry names path, build ID, SHA-256, XNU, profile and record. Array entries add `build`. |
| `kbs` | Map from build to pairing directory, build, device and decoded kernelcache SHA-256. Omitted when empty. |
| `metal`, `camera` | Default plug-ins or null. Metal identifies bundle, record, target and CDHashes. Camera identifies path and CDHash. |
| `metals`, `cameras` | All plug-ins, default first. Each camera takes its target from the adjacent Metal bundle. |
| `metal_a56` | Radeon target, Metal and GL bundles and records, plus CDHashes, or null. |
| `gunyah_runner` | `bin/oneios-gunyah` when present and executable. Omitted otherwise. |

The default **archive slot** follows the first [kernel pin](../kernel/release-kernel.txt).
The Android manager can offer a different default **image**. Do not assume an older
24A446-first layout or substitute a guest build across targets.

| iOS build | Kernel directory | Guest directory | Pairing build |
| --- | --- | --- | --- |
| 27.2.1 `24B156`, default slot since v0.1.73 | `kernel/` | `lib/guest/` | `24B156` |
| 27.0.1 `24A446` | `kernel/24A446/` | `lib/guest/24A446/` | `24A446` |
| 27.3 `24C69` | `kernel/24C69/` | `lib/guest/24C69/` | `24C69` |
| 16.5 `20F66`, hosted A56 | `kernel/24A446/` | Radeon bundles under `lib/guest/` | `24A446` |

For a local override, set **both** `ONEIOS_RELEASE_KERNEL_24B156` and
`ONEIOS_RELEASE_KERNEL_24A446` to distinct directories. Each needs the source-built
`xnu.macho` and `xnu.macho.build.json`. [`kernel_inputs`](../tools/oneios-tool/crates/oneios-tool/src/release/runtime.rs)
then bypasses the three pins and returns exactly **24B156 first and 24A446 second**.
It neither infers nor downloads a third 24C69 kernel directory. The guest plug-in
list is independent. The add-on verifier requires both base builds and checks a
24C69 kernel when present. [CI publication](release-pipeline.md#runtime-assembly)
requires all three.

## What is never in a release

Keep the owner's [image set](image-format.md), IPSWs, kexts, kernelcaches, trust
caches, cryptexes, disk images, launchd caches, personal data and standalone SAPD
out of the runtime. Apple and OEM files stay out of **all** assets. CI also
[checks tracked files](../.github/scripts/check-tracked-files.sh) for firmware,
Mach-O, Python and files over 5 MiB.

### Check a runtime stage

Run these read-only checks on an unpacked release from the repository root.
The first refuses disallowed package contents with exit 3. The second requires
the [release add-ons](release-pipeline.md#runtime-assembly).

```sh
oneios-tool package check STAGE
oneios-tool ios check-release-addons STAGE --source .
```

The [add-on verifier](../tools/oneios-tool/crates/oneios-ios/src/addon.rs) checks
each kernel record for one matching SHA-256 per hosted patch `0118`, `0124` and
`0136`–`0139` in this checkout. For each of the [six required companions](#the-sapd-kit)
under `addons/`, it reads the actual signed archive member and requires exactly
one matching entry in `gpuaddon.cdhashes`. A stale or duplicated entry fails.
The release tests cover missing members, stale patches, bad lists and signed files
that differ from the verified kit. These checks establish package consistency only.

The [package scanner](../tools/oneios-tool/crates/oneios-package/src/pack.rs) checks
names and content, including IMG4, IM4P, AEA, disk images and dyld caches. Gunyah
Linux modules (`.ko`) are allowed. A kernel collection (`MH_FILESET`, including
`kernel.kc`) always fails. Mach-O exceptions have separate checks.

- **XNU** must be an arm64 `MH_EXECUTE`. Its adjacent record needs builder
  `oneios-kernel`, a build ID and matching SHA-256. Both `prelinked` and
  `kernelcache_kexts_added` must be false. Leave `apple_binary_inputs` and
  `restricted_sources` empty.
- **Hosted plug-ins** must be thin arm64 iOS libraries or bundles signed ad hoc
  outside `com.apple.*`. Bundle targets and CDHashes must match their records.
- **Native guest files** have specific paths, Mach-O types and signing identifiers.
  The arm64e GPS bridge uses `com.apple.gpsd` with marker `com.apple.gpsd.ikernel`.
  DNS requires `dev.idroid.dns.udp.oneios.v1` and the installer requires
  `kern.oneios_jailbreak`. Mac components have a separate allowlist.

The [package tests](../runtime/package/test.sh) exercise refusal cases. The Rust
port retained 91 cases on 2026-11-13. Real Metal and capture plug-ins passed on
[`c62f974`](https://github.com/akshaynexus/OneiOS/commit/c62f974) on November 24.
[Original fixtures and outcomes](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/release-package.md?plain=1#L192-L229) distinguish these host checks from boots.

### Check an APK

Omit `-Poneos.packSets=true`. The app downloads package sets separately.
The [APK audit](../.github/scripts/check-apk.sh) checks every decompressed entry
and resolves `assets/oneos/files/<sha256>` through the app's lists. It rejects
package-set hashes except `OneOSGuest.apk`, firmware, OTA and image names, Odin
and OPPO payloads, system archives, Mach-O, IMG4, AEA, dyld caches and Android
sparse images. It checks ext4, EROFS, APFS and DMG content from 1 MiB and rejects
entries over 64 MiB.

Two archive exceptions require matching hashes. The script pins `oneos_devpics.tar`
to 66 PNG/WebP device pictures. [Built-in setup](releases.md#built-in-setup) uses
the external manifest for `assets/oneios/jb.tgz`. Review changed contents before
updating any pin.

On 2026-11-15, [run 43705081715](https://github.com/akshaynexus/OneiOS/actions/runs/43705081715)
rejected a Java class and the 45,548,812-byte `guest_manager.apk`. Distinguishing
Java versions 45 and later from fat Mach-O and raising the 32 MiB limit fixed both.
[Run 43710905603](https://github.com/akshaynexus/OneiOS/actions/runs/43710905603)
passed OneOS 0.5.14 (143), with 3,310 entries and 373 listed set files.
[Linux fixtures and audit details](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/release-package.md?plain=1#L231-L261) include the archive hash.

## The SAPD kit

Update `bin/oneios-tool`, `bin/xnuhost` and `bin/ikernel` together for
[native sessions](sapd.md#native-ikernel). The runtime uses the kit placed in
the owner's image. Keep the generated scratch directory and Apple assets private.

`oneios-tool build kit VERSION` stages and checks the files, writes
`out/kit/VERSION/sapd-kit-<VERSION>.tar.zst` at zstd level 19 and its `.sha256`,
then verifies the archive with the phone reader. Override the destination with
`--out` and the work directory with `--work`. The shared `build all` lane runs
unless you pass `--no-kit` or `--no-sapd`.

| Members | Purpose |
| --- | --- |
| `sapd-ios`, `oneios-init` | Signed storefront service and arm64e service manager |
| `oneios-anisetted`, `oneios-fairplayd` | Required Anisette/ADI and FairPlay services |
| `lib/libhakios-{mescal,store}.dylib` | Two inject libraries |
| `lib/liboneios-{fairplay,appleid,activation,location,musicbridge}.dylib` | Five compatibility libraries |
| `NOTICE`, optional `oneios-oslog` | Attribution and optional live log reader |

[Local releases](release-local.md) compare **both services and all five compatibility
libraries** byte for byte with each runtime add-on, even in `--build-only` mode.
Publication puts the kit on the separate `sapd-kit-<VERSION>` prerelease after the
main release. A kit failure fails the command. `--no-kit` omits the kit and its
link. CI publishes no kit.

### Fetch on the owner's device

Use `oneios-tool sapd kit-fetch --out DIR` with an absent or empty directory.
Add `--release TAG` to pin the release. By default the tool selects the newest
kit, checks the archive digest before extraction and obtains private assets
separately. It checks the sizes and SHA-256 of `CoreFP`, `CommerceKit`,
`CommerceCore` and `CoreFP.icxs` from Apple's OS X 10.9 update against the
[asset pins](../tools/sapd/src/assets.rs). They go under
`DIR/sapd-home/Library/Caches/ipatool/sap/apple-assets-v2/`.

Each `@@KIT file: PATH SHA256 BYTES` precedes `@@KIT placed: N files`. Review
warnings for AOSKit, AppleAccount and FairPlay. Placement alone cannot establish
account sign-in. `@@KIT none: WHY` means no published kit and no files (exit 0).
`@@KIT error: WHY` signals failure (1). Invalid arguments exit 3.

### Kit attribution

Retain the [builder's full notice](../tools/oneios-tool/crates/oneios-tool/src/build_kit.rs).

- `tools/sapd` (MIT / GPL-3.0-or-later) ports ipatool 2.7.0 and statically links
  Unicorn 2.1.4 (GPL-2.0), the reason for separate distribution. UniXNU/AppleAuthStore
  `ceacc01` supplies Absinthe/NAC and `fpdec` (MPL-2.0).
- Anisette (MIT) links apple-auth 0.1.6 (MIT), `redwood_fp_enroll`
  (GPL-3.0-or-later) and MbedTLS 3.6.2 (Apache-2.0 or GPL-2.0-or-later).
  `oneios-fairplayd` follows tiann/iauth `dc9228b` and WindySha/iOSStore.
- tiann/iauth `88c16e9` supplies device identity, the IPSW locator and iOS 27
  hooks. These and the FairPlay service are GPL-3.0-or-later. The FairPlay
  companion and OneiOS helpers are MIT.
- The compatibility shims credit brunostjohn/ios-on-switch-lmao `9f681c3358`
  (BSD-2-Clause-Patent) and AppleAuthStore `ceacc01` and `6721554` (MIT).
  oosexgang/hakios-xnu-kernel supplies the inject sources (MIT and APSL-2.0).

## What a release must be able to load

`oneios-tool build runtime STAGE` and the package assembler both run the
[ELF check](../runtime/package/elf-check.sh). For each dynamic arm64 ELF, each
`NEEDED` library must ship in the package or have an API 30 NDK stub. Each strong
undefined symbol must resolve through that file's own dependencies, including
the requested symbol version. Weak symbols and the Turnip ICD loaded through
libadrenotools are excluded. Host tests also check the full interpreter path
`/system/bin/linker64` for `oneios-drm-blit`.

An ELF failure (exit 1) stops packaging with exit 3. The check is static.
On 2026-11-14, [#15](https://github.com/akshaynexus/OneiOS/pull/15)
([`1f7dd1f`](https://github.com/akshaynexus/OneiOS/commit/1f7dd1f), untagged)
linked `liboneios-display.so` without `libnativewindow.so`. Android failed to
resolve `ANativeWindow_getBuffersDataSpace` and stayed on the OneOS splash.
[The fixture](../runtime/package/elf-fault.rs) reproduces the refusal.

## Versions

- Pass `N.N.N` or `N.N.N-suffix` to the builder. Only the Git tag takes a `v` prefix.
  Increment the minor version for changes to the session ABI, image format or
  kernel-to-booter interface. Otherwise increment the patch version.
- Raise [`min_oneos_fork`](../runtime/package/min-oneos-fork) (currently `0.4.74`)
  alongside any incompatible session ABI or package layout. The app checks the ABI
  and supported image formats. Its updater compares [APK version codes](release-pipeline.md#android-app).
- The kernel build ID is `xnu-<version>-<profile>-<12 hex>`. The suffix identifies
  the ordered series and build inputs. Keep the matching build record.

## Building a package on a Mac

Use the same commands on Linux x86_64. On macOS the default NDK is
`$HOME/Library/Android/sdk/ndk/28.2.13676358`. To override the path, set
`ANDROID_NDK_ROOT` to that revision. The builders use the host toolchain
(`darwin-x86_64` on Mac) and the NDK's `llvm-ar` for Android dependencies.

Run [host tests](releases.md#cutting-a-release) separately. For a development
package, supply the desired inputs first. The standalone assembler looks for
`out/kernel/current` by default and does not fetch release pins.

```sh
oneios-tool build package 0.0.0-dev
```

The complete build (`all VERSION` or `VERSION`) shares available CPUs between the
runtime and phone tool. Under `out/release/`, check the archive, standalone tool,
checksums and `oneios-runtime-<version>-arm64.runtime.json` manifest copy.

To stage one component, replace `STAGE` with a staging directory. For the runtime,
put `--with-gunyah` or `--with-ikernel` before `STAGE`. The standalone command
`oneios-tool build runtime --with-ikernel STAGE` adds native files to the hosted
runtime and requires the [GPU stacks and guest kit](#native-ikernel-onemacos-and-gunyah).

```sh
oneios-tool build package runtime STAGE
oneios-tool build package phone-tool VERSION STAGE
oneios-tool build package catalogs STAGE
```

[Reproducibility checks](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/release-package.md?plain=1#L406-L424) matched GNU tar 1.35 on 2026-11-12.
The original 19 cases passed on Mac and on Linux after the Rust port. Linux
passed 39/39 later assembler tests including repeated bytes. The Mac phone binaries
kept their hashes across the port. The record has no Mac rerun of the larger
suite, cross-host binary comparison or device test.

## How the OneOS fork consumes it

1. Choose the latest runtime release, pin a tag or select **I have the file**
   for a local archive. Starting with OneOS 0.5.271, the combined update prompt
   offers the APK first. Automatic runtime updates wait for installation or **Later**.
2. OneOS checks the download digest, then validates every file's size, hash and
   mode against [the manifest](../oneos/staging.md#runtime-package). An extra or
   missing file invalidates the entire archive.
3. OneOS stages `/data/local/tmp/oneios/runtime/`. A switch starts the selected
   engine. Check **Hardware options** before switching.

Since v0.1.85 the first native switch can prepare a missing default iPhone18,2
24B156 root from the installed image. [OneOS 0.5.180](https://github.com/akshaynexus/OneOS/pull/25)
and the [matching runtime](https://github.com/akshaynexus/OneiOS/pull/305) added
**Repair iKernel**. Review **What root said** in One UI before confirming.
The original in-place cache repair had host coverage only.

### Upgrade a native installation to iOS 27.3

For a stopped V54 iPhone18,2 installation on 24B156, pair the
[updated manager](https://github.com/akshaynexus/OneOS/commit/fa6445dedcf42c6bf8b10ec2383d5a38671fd00c)
with a [runtime supporting the upgrade](https://github.com/akshaynexus/OneiOS/commit/3aa7129739339a24d4611edde700b9c2984c041f).
OneOS checks for a newer runtime if necessary. Budget about 11.9 GB of downloads,
36 GiB free and space for an independent copy of guest data.

Choose **Update to iOS 27.3**. The [installer](build/v54.md#install-and-select-on-the-phone)
downloads the pinned firmware from Apple. [Migration checks](https://github.com/akshaynexus/OneiOS/commit/159b3239cee96e29e12d5f04474aaed3aa4ac128)
verify the signed companion and both Data copies and record the system and disk
exchange for recovery. A mismatch blocks selection. The [app protocol](../oneos/protocol.md#native-ios-273-update)
requires fresh status before offering a switch to 24C69. First boot may need setup.

The old native installation and hosted image remain. **The native copies diverge
after migration. Removing iOS deletes both and their data.** For the initial
host checks and later rollback safeguards, see [v0.1.93](release-history.md#v0193)
and [v0.1.94](release-history.md#v0194).
