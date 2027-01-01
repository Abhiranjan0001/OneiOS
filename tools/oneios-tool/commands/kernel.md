# Kernel build internals

[CLI reference](../README.md) · [Build a hosted kernel](../../../docs/build/kernel.md) · [Prelink](prelink.md)

## Kernel

Use `oneios-tool build kernel --profile 24B156 --out cli` for the integrated
hosted build. The lower-level `oneios-tool kernel` commands operate on
**local source trees, records and binaries**. They do not install, deploy or
boot anything. Keep Apple inputs, restricted kernels and collections private.
The CLI recognizes `duo` (24B91034), but the matching hosted OS profile is
absent from this checkout. See [available profiles](../../../kernel/README.md#build-hosted-xnu).

### Trace a hosted build

1. Check the checkout, source pins and build name. Keep local changes out of
   generated trees and pinned submodules. [Hosted staging](../crates/oneios-kernel/src/hosted_build.rs)
   fetches sources, force-updates ArmCpu, ArmDTPlatform, XnuPrelink,
   SoftwareAES and AppleKeyStoreState submodules and checks out the pinned
   `AKS_COMMIT`. It replaces the selected OS profile. On a patch change it
   reverses recognized patches in reverse order and checks and applies
   each ordered patch separately. Conflicts stop the build.
2. For the internal `hosted-build` step, `--root DIR --name NAME --profile PROFILE --jobs N`
   requires Linux or macOS, a full profile such as `ios-27.2.1-24B156`
   and positive worker count. The outer example supplies `cli-24B156` as
   `NAME`. Empty name omits the suffix. `--tool PATH` selects the executable
   exposed as `KERNEL_OUT/bin/oneios-tool`.
3. The step recreates `out/hosted-device-NAME` from **HEAD**'s `kernel/device`,
   then copies the working tree's `oneios_hosted_defconfig`. It updates the
   profile, archive entries, paths and patch series (`HOSTED_SERIES`
   override). UniXNU builds with `--skip-prelink` under
   `out/kernel-hosted-NAME/unixnu/oneios/PROFILE/oneios_hosted`.
4. Check `logs/kernel.log` and `logs/archive-NN-oneios-tool.log` in that
   work directory. On failure the wrapper prints up to 40 lines matching
   `error:`, `Undefined symbols`, `symbol(s) not found` or `No rule to make`.
   Check the final status. A first-pass undefined symbol can precede the
   archive that supplies it.
5. Preserve any earlier `out/kernel/current-hosted-NAME` results. This
   step removes prior record, series and seal reports and overwrites
   `xnu.macho` before final checks. `--reference` copies the matching
   RELEASE `reference.macho` and sets `XNU_FILESET_REFERENCE=1` for the upstream build.
   Without it, an old reference may remain.
   Verify the final record and matching reference before prelinking.

**Provider defaults differ.** The integrated `build kernel` defaults to
`--crypto original`. The internal `kernel hosted-build` defaults to
`--crypto source`. The latter requires the initial seal report, runs
`hosted-fixup` and seals again before recording the result. Original mode
adds the original-only patch, checks for linked source symbols and requires
a releasable record. Read [release restrictions](../../../kernel/README.md#releases-and-licences)
before using a build. A local source build stays local.

### Individual commands and write boundaries

Run `oneios-tool kernel COMMAND --help` for the complete flag list. Work on
copies when a command edits an input.

| Command | Inputs and effects |
| --- | --- |
| `series-check [--repo DIR]` | Validate series and profiles without source downloads. Lists missing entries by name and exits 1 on failure. |
| `hosted-series BOARD SERIES` | Append the series to the first `patch_series` list in place. `--append-patch FILE` writes a private series with absolute patch paths. Missing list gives `board.toml has no [kernel] patch_series`. |
| `hosted-archives BOARD DEFCONFIG ENTRY...` | Replace the final board entry in place, force-load GPU, AES, keystore, FairPlay, net, HID, audio, codec and baseband in that order and add `CONFIG_XNU_NATIVE_LEGACY_DISPLAY=y`. Reject missing anchors or an existing display setting before writing either file. Writes are sequential. |
| `prepare-xnu-source [TREE]` | Restore missing DriverKit/crypto and TrustCache headers in `.cache/xnu-work` (default current tree). `UNIXNU_DRIVERKIT_TAG` defaults to `xnu-10063.121.3` and `UNIXNU_TRUSTCACHE_TAG` to `xnu-8796.101.5`. Verify Git blob IDs on download and merge SHA-256 metadata into `.cache/sources/xnu-restored-headers.json`. |
| `hosted-fixup KERNEL` | Rewrite executable `mrs xN, MPIDR_EL1` sites to `ldr wN, [x18]` **in place**. |
| `seal-source-crypto KERNEL [--kernel-args ARGS]` | Update a source kernel's POST seal and matching `static_if` sites after text changes. |
| `drivers [--records DIR] [--out DIR] [--check] [--repo DIR]` | Use `drivers/sources.txt` (`mach`, `bsd` or `iokit` plus path) and first-pass records. Default lookup uses newest `startup.o.json` under `out/kernel/unixnu`. `--check` still writes objects under `out/drivers` or `--out`. Full mode also writes `liboneiosdrivers.a` and `objects.json`. |
| `compile-command RECORD SOURCE OBJECT [--repo DIR]` | Print a C or C++ invocation from a JSON compile record. |
| `layout hid`, `layout net` | Read `--kernelcache` and `--prelink-report` to regenerate IOHIDDevice or IOEthernetController/IOEthernetInterface records via `prelink classes`. Defaults target 24B156. **Specify `--out FILE`** to avoid overwriting tracked patch records. |
| `port-legacy-display` | Validate the Droid-VM iPad `legacy-display-24A446.json` fixture against `--kernelcache` and `--classes` (24B156 defaults). Override `--fixture` and use `--out FILE` to protect the tracked `legacy-display-24B156-v54.json`. Accepts but ignores `--xnuprelink`. |

### Toolchain helpers

- `kernel host-cc SETUP_TOOLCHAIN CLT CLANG` writes `xnu-host-cc`,
  `unixnu-host-prefix.h` and `copyfile.h` under CLT. It reads `HOST_CC`,
  `HOST_PREFIX_H` and `COPYFILE_H` as single string literals from the
  pinned source without executing it. Duplicate or nonliteral assignments
  fail. Tests cover raw/Unicode prefixes, escapes, continuations, doubled
  braces, normalized paths and `uname` architecture definitions (x86_64,
  aarch64). `kernel iig-fix PATH` edits a **copy** of Linux `iig` in place
  for xnu-12377.
- `kernel kdk-headers OUTPUT` builds a headers-only xnu-12377 `KDKROOT`.
  Use a dedicated directory. A matching `.kdk-headers` stamp reuses it by
  **filename only**. Otherwise the tool removes the entire output tree
  before extraction. On Linux supply `--dmg FILE` and `7z`. macOS uses
  `hdiutil` on a local DMG or the `--url` redirect (default 25F84,
  HEAD timeout 60 s). The 140 KB SDK payload supplies 28 headers.
  The default derives `Kernel.h` from V2 declarations for the AMFI stand-in.
  `--apple-kernel-h` streams up to 1.1 GB through pbzx/cpio until it finds
  that file. This follows iOSPlus10 and UniXNU contributors'
  BSD-2-Clause-Patent work. Keep extracted headers local.

### Build records

`oneios-tool kernel build-record finish` needs `--host linux` or `--host macos`,
`--work DIR`, `--config NAME`, optional `--repo DIR` and **exactly one**
destination. The completed work tree must contain `kernel/kernel.macho`.

| Destination | Writes |
| --- | --- |
| `--out DIR` | VM kernel, `xnu.macho.build.json` and `series.txt` in `DIR/builds/ID`. Removes any existing `DIR/current` file or symlink and creates a relative symlink to this build. |
| `--kernel FILE` | Record of the final hosted file in `FILE.build.json` with `series.txt` beside it. `hosted: true` and ordered `--post-link hosted-fixup` or `--post-link seal` entries participate in provenance. The step list affects the build ID. |

`linked.XNU_SOURCE_CORECRYPTO14` counts archive globals found among external
kernel symbols. A local `_d` sharing an archive name does not count. A missing
archive counts as restricted, as does any positive count. The historical
source build matched `llvm-nm -g` at 878/1,191 and original mode at zero.
Check `restricted_sources` and `releasable`. `build-record --self-test` uses
synthetic data. Bad arguments return 2, ordinary step failures 1.

### Board archive generators

`oneios-tool kernel gen NAME` runs **between UniXNU's two passes** from the
build tree. It needs first-pass compile records, `UNIXNU_DEVICE` and
`ONEIOS_REPO` (otherwise inferred two levels above the resolved device).
[gen.rs](../crates/oneios-kernel/src/gen.rs) reads the build from
`board.toml`. `drivers_build.rs` reconstructs invocations, `macho_object.rs`
checks symbols and signed vtable entries and `staged/` contains the edits.
A missing or duplicated required anchor can stop staging.

Hosted order is significant. Display links last.

| Name | Output or contract |
| --- | --- |
| `storage` | `liboneioshostedstorage.a` for hosted disks |
| `board` | `liboneiosdrivers.a` and `liboneiosboard.a` including Droid-VM cpufreq |
| `aes` | `liboneiosaes.a` for the collection's IOAESAccelerator, using class records |
| `keystore` | `liboneioskeystore.a` with migration queries 34 and 93 and method arguments for rate-limited logging |
| `fairplay` | `liboneiosfairplay.a` for the hosted FairPlayIOKit bridge |
| `net` | `liboneiosnet.a` for Wi-Fi (`en0`) |
| `hid` | `liboneioshid.a` for touch, buttons and light. Apply pen edits after HID. Transport tests include Contact Identifier. |
| `audio` | `liboneiosaudio.a` for speaker, microphone and Actuator. Includes speaker hardware volume and UniXNU-sheng's `oneios-audio-curve` tables. |
| `codec` | `liboneioscodec.a` for VideoToolbox encode and decode |
| `baseband` | `liboneiosbaseband.a` for cellular transport and IOKit services |
| `gpu` | `liboneiosgpu.a` for virtio-gpu 3D and Metal, with `OneiOSGpuChoice.h` |
| `display` | `libNativeLegacyDisplay.late.a` checked against this build's class record |

`gen gunyah-storage` belongs to the separate [Gunyah](components.md) VM.
It produces `libDroidVMSourceStorage.a` with verified virtio-mmio disks,
shared-region Data and verified root policies for three iOS disks. Select the
public anchor with `ONEIOS_GUNYAH_ANCHOR` or use
`out/gunyah/verified-root/RootAnchor.c` from `build gunyah policies`.
Adapted from Cris's [OneOS](https://github.com/crisazas/OneOS/tree/ios)
work (`732c97e`) under Apache-2.0.

**GPU.** The staged `DroidVMVirtioGpu3D.cpp` hooks report blob creation,
deferred close and release to `OneiOSAdreno.cpp`, plus IOSurface uses and
ends, CPU locks, submissions, physical segments of caller pages and DRM
contexts. `oneios-gpu-read-wait` is a separate test switch. Metal plug-in
names also come from `OneiOSAdreno.cpp`. [A56 accelerator](../../../docs/a56-gpu.md)
edits stage `NativeAdrenoAccelerator.cpp` open types and filter CPU
composition in `copyProperty` and `serializeProperties`.

**Codec.** [The codec archive](../../../kernel/patches/oneios-hosted/codec/README.md)
uses four objects. `ONEIOS_CODEC_RECORDS` and `ONEIOS_CODEC_OUT` select
finished-build records and a separate output for a local archive check.

- `DroidVMVirtioMedia.c` uses the Mach record, `-DDROIDVM_DEVICE_DYNAMIC=1`
  and `OneiOSCodecWait.h` for interrupt-driven events with a guard timeout.
  `oneios-codec-irq=0` restores polling.
- `DroidVMVTHost.cpp` stages hvcC profile/tier/level without SPS emulation
  prevention bytes, tile sessions, 10-bit images, VP9/AV1, `dcap`/`dcan`,
  retained surface mappings and decode counters.
- `DroidVMVTParavirt.cpp` registers `AppleVideoToolboxParavirtualizationDriver`
  with the IOKit record. Its late initializer
  `__GLOBAL__sub_I_DroidVMVTParavirt.cpp` becomes global. `OneiOSCodec.c`
  starts the transport and registration.
- Require the start, transport start, registration, initializer and four
  session calls (availability, message, ioctl and mmap). Neither C++ object
  may retain `__mod_init_func`. The step writes `objects.json` without
  kernelcache subclass records or bindings.

### PC display capture

On Linux, `oneios-tool kernel display-capture --session DIR [--out PREFIX] [--seconds N] [--every S]`
takes the single `display.sock` client slot. **Do not run it alongside
`oneios-display`.** For a phone use [direct GPU capture](session.md).
The PC viewer reads `XHD1` dimensions, stride, format and memfd, then
`XHDF` rectangles over `SOCK_SEQPACKET`. It sends no panel message.
Every five seconds by default it reports changed frames with time, flush count,
last rectangle, sampled colors (every fifth pixel of every seventh row) and
hash. `--out` writes `PREFIX-NNN.png` with clamped sRGB for `rgba16f`.
Zero seconds means until xnuhost exits.

### The goldens

Use the [test reference](tests.md) and
[kernelgen comparison](../tests/kernelgen/compare-golden.sh) on a finished
`WORK` containing `tree/build` and logs. `TREE_WAS` names the original tree
if copied. Status 0 means match, 1 a difference and 2 incorrect usage.

- [Fixtures](../tests/kernelgen/golden) keep 17 generated texts, including
  bindings, `OriginalLegacyFramebufferABI.h`, probes, crumbs, HID/network
  reports and GPU status. External staged sources (including
  `IOBlockStorageDevice.cpp`) use only names, sizes and hashes.
  `stdout.txt` normalizes paths. Generated attribution comments can
  identify an earlier implementation. Audio and net list the staged
  `DroidVMAudio.cpp` and `DroidVMVirtioNet.c` in `objects.json`.
- Synthetic edit pairs, C/C++ commands and build records cover staging
  without Apple files. Pinned GPU, pen and codec checks need their
  corresponding `external/` files. Missing external sources can skip
  those checks. Compiler logs, objects, archives, `objects.json` and
  `build-report.json` vary with paths, tools or inputs and stay out.
- Review changes to bindings, headers, `OneiOSSideKeys.inc`,
  `OneiOSTouchTime.inc`, original calls, edits and pins. `UPDATE=1`
  replaces `golden/build/`, `staged.sha256` and `stdout.txt` while retaining
  `synthetic/`. Explain deliberate updates with their source change.
  Compare regenerated class and display layouts to the tracked records.

### The comparison

These **historical Linux x86_64 checks** establish host output parity.
[Per-generator timings and full kernel hashes](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/tools/oneios-tool/commands/kernel.md#L140-L232)
and [individual helper cases](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/tools/oneios-tool/commands/kernel.md#L234-L349) retain the underlying runs.

| Inputs | Evidence |
| --- | --- |
| 2026-11-13, clang 23.1.4, `ea06d46` | Across 261 files, only the audio/network source references changed. Six compile commands matched, as did 147 patches, 59 board sources and three layout records on `349c4692`. |
| Hosted clean builds with reference | The 24,728,008-byte kernels (`5da980a2`, `effea0af`, `4a5b8868`) took 1,253/1,011/1,032 s under load. `oneios-tool debug kernel-diff A B` attributed all 2,074 changed bytes to build time (20), `LC_UUID` (16) and `N_OSO` object times (2,038). Reference differences totaled 76 bytes. Older `13ed0b70` used different sources. |
| VM build | 482 s with source cache. `xnu-12377.121.6-ios-27.0.1-24A446-0196b7c45972` recorded 94 patches and 17 board sources. Kernel, series, link and record matched. |
| Second hosted comparison | `fb290c4e`/`0608178d`, 24,744,392 bytes, 985/1,168 s. Just 2,037 metadata bytes changed (8/16/2,013) before and after seven fixups, 64 in reference (8/16/40). All 183 archive files including 16 driver objects matched. |
| [Kernel](../tests/kernelpy/compare-golden.sh) and [prelink](../tests/prelinkpy/compare-golden.sh) helper fixtures | 20/20 and 18/18 including `FULL=1` disassembly on LLVM 23.1.4. The latter combined ten cache cases and eight collection cases. Ten real-input helper checks also matched. These counts predate current default paths. |
| Prelink edge cases | Eleven classes matched. Two collections had 666 good and zero bad stubs. A synthetic 660-good/14-bad case listed ten failures. Cycle shows count and first three. Fixture port carried 50/154 functions with six ambiguous. Lead additions tested one block record and two import records. Unnamed data pairs (47 on `ffbe95f7`) cannot resolve import names. |
| Later fixture additions | Codec build matched 17 generated files, 11 staged hashes and ten generator outputs after refresh including a 44,290-byte display source. The previous four missing `golden/build` fixtures are tracked. Audio staging (37,706 bytes, `9feea520` before curve edits) changed separately from a six-versus-seven network slot drift. Volume tests recompute both tables. |
| Toolchain and display | UniXNU `62d0b11` host compiler files, CRLF-aware board/defconfig edits and a stale recorded patch sum matched. A stand-in socket checked hello, two flushes, close, color sampling, half floats and PNG CRC/rows. No PC boot in that check. |

### The Mac

The comparisons above ran on Linux. The corresponding Xcode 27.2 hosted
build, macOS VM record, real KDK, redirect and `hdiutil` paths remained
unchecked in those runs. macOS KDK fixtures reuse recorded expectations.
`save-env.sh` relies on Linux `/proc`. Toolchain dependencies include
`llvm-ar`, `llvm-nm`, `llvm-objcopy`, `llvm-objdump` and `llvm-mc` for
selected diagnostics. Storage can use Homebrew's LLVM and `xcrun` locates
SDK `TargetConditionals.h`. See [host toolchains](../../../kernel/README.md#host-toolchains)
and [remaining upstream dependencies](../todo_rust.md).
