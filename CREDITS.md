# Credits for ported work

See [upstream projects](README.md#credits) and [source pins and licenses](docs/references.md).
OneiOS forks retain the [project terms](LICENSE) and third-party notices.
Each port commit names its source. This record distinguishes adapted code,
independent implementations and references used only for research.

The November 2026 ports had no local phone boot at import time.
The November 27 survey of burugou05-wq, NoNameBuilder and YMGPwcca
included host tests. For later device evidence see [hardware](docs/hardware.md).

## orumanayurpanjayat-ux/OneiOS

**leusernamealadeen** and **orumanayurpanjayat-ux** contributed the following changes.

| Source commit | Contribution | OneiOS integration |
| --- | --- | --- |
| `84cb2ef` “Force Refresh-Rate” (leusernamealadeen) | Request the native mode and refresh ranges on every takeover. One UI's Standard motion setting can cap apps at 60 Hz even at native resolution. | `OneiOSDisplay.pick`, `isNative` and `takeoverLine` check the active mode ID and size. See [mode tests](runtime/display/tests/TestModes.java) and [display](runtime/display/README.md). |
| `d157b43` “Shader-Fixes” (leusernamealadeen) | Apply Adreno shader fixes 0101 and 0102 to each legacy build. | [0110-shader-fix-switch.patch](userland/metal/patches/metal2vulkan/0110-shader-fix-switch.patch) and [ShaderFix.inc](userland/metal/ShaderFix.inc) enable them by default. `oneios-m2v-shader-fix=0` disables them. See [legacy translation](docs/gpu-metal.md#legacy-translation-and-mobile-rendering) and [switches](docs/switches.md). |
| `79cf4fb`, `d5018d0` (leusernamealadeen) | Let forks download the pinned kernel from akshaynexus/OneiOS. | The original workflow tried the fork's tag first. [The release workflow](.github/workflows/release.yml) now uses [checksummed upstream assets](.github/scripts/stage-release-runtime.sh). See [releases](docs/releases.md). |
| `076c1a3`, `56e1430` (leusernamealadeen, orumanayurpanjayat-ux) | Temporary Metal CI job and `METAL_LICENSES_DIR` in `runtime/package.sh`. | Neither change was ported. The fork removed the job and the variable was unused here at the time. The [Rust packager](tools/oneios-tool/crates/oneios-tool/src/build_package.rs) now accepts it. |
| `be130197`, `23d30821`, `29600c17`, `10849627`, `8bcb43df`, `ded595d0`, `2d3dc620`, `62a87e78` (leusernamealadeen) | Hosted kernel header fix, independently fixed in MRDinar/OneiOS-A56x `12032ee9`. Bash 3.2 empty arrays, SDK stub fallback, `.gpuaddon.cdhashes`, boot add-on fallback and `sheng-vsync-fixed=1`. | Originally `kernel/build-hosted.sh`, `userland/metal/build.sh`, `metal.rs`, `metal-plugin.yml`, `addon.rs`, `imageset.rs`, `session/board.rs`, `runtime/package.sh` and `staged/display.rs`. See [current builders](docs/building.md). |

## burugou05-wq/OneiOS

**burugou05-wq** contributed `e85405f1`, “feat(s26): support Galaxy S26 base models, KernelSU --ro-bind, and README”.

- [S26 profiles](docs/s26.md) distinguish Qualcomm `galaxy-s26` (SM8850
  `m1q`, SC-51G) from `galaxy-s26-exynos` (`m1s`, `s5e9965`) despite shared
  model numbers. See [host detection](runtime/bridges/hw/host_device.rs),
  [phone checks](tools/oneios-tool/crates/oneios-phone/src/host.rs),
  `profiles/host-galaxy-s26-*.toml`, the SC-51G Oryon CPU test and
  [verify-host.sh](scripts/port/verify-host.sh).
- [xnuhost --ro-bind](runtime/xnuhost/src/session.rs) remounts via
  `mount(2)` for KernelSU BusyBox 1.36.

## NoNameBuilder/OneiOS

**NoNameBuilder** contributed the S25 changes below.

| Source commit | Contribution | OneiOS integration |
| --- | --- | --- |
| `08c64e13`, `3c4f5976` | Reopen stalled MMAP playback or probes on the mixer. | [AAudio helper](runtime/bridges/audio/aaudio_helper.rs), `test_audio_helper.rs`, `runtime/xnuhost/src/session/bridges.rs` |
| `5abb28ff`, `0d0ba1f4`, `2c7ca0ef` | Read `ISupplicant.getInterfaceVersion` (S25 v3), start and restore `IWifi/default` when initially off, add `wifi=cell` over tap and delete rules by selector. | [Wi-Fi](runtime/bridges/wifi/) (`wifi/chip.rs`), [network](runtime/bridges/net/) (`oneios-net.sh`, `test-oneios-net.sh`), `runtime/xnuhost/src/config.rs` and `runtime/host-tests.sh` |
| `120df342`, `2a021be7`, `23b9b85f`, `9bed1282`, `9da51441`, `23cb7469`, `d1406034` | `/product display-corner-radius`, panel-derived `artwork-device-subtype` (2340 on 1080×2340), `galaxy-s25` built-in side keys, Treble SKIN, `case_from` and optional `thermal-cap=0`. The case cap defaults to 1. Keep the [battery safeguard](docs/hardware-power.md). | `runtime/loader/src/machine.rs`, `runtime/bridges/thermal/session.rs`, `runtime/bridges/hw/host_device.rs`, `runtime/xnuhost/src/config.rs` and `tools/oneios-tool/crates/oneios-phone/src/host.rs` |
| `3f0443fc`, `bc753278`, `7fd9bd72`, `47d370ad`, `6c945aa5` | `roottweak` chose `pen=auto` outside 20F66. `kb.rs` reads both XnuPrelink fixture directories. The `virtio_gpu` lanes test posts all chains before a single kick. Metal gained Bash 3.2 and SDK stub fixes. | `tools/oneios-tool/crates/oneios-tweaks/`, `oneios-phone/src/kb.rs`, `runtime/xnuhost/src/virtio_gpu/tests.rs` and the original `userland/metal/build.sh` |

## YMGPwcca/OneiOS

**Nguyễn Tuấn Nghĩa (YMGPwcca)** contributed these changes, adapted to the Rust runtime.

| Source commit | Contribution | OneiOS integration |
| --- | --- | --- |
| `9e5a9933` "fix(xnuhost): publish deferred map ACK on the actual futex word" | Publish `XS_HOST_OPS_ACK` on `XsTrapPage.to_host` and pass observed `event` to `FUTEX_WAIT`, fixing a lost-wakeup race that could stall a vCPU up to 200 ms while holding the task lock | `runtime/abi/src/stub.rs`, `runtime/xnuhost/stub/src/main.rs`, `runtime/xnuhost/src/task.rs` |
| `bb950679` "perf(xnuhost): skip acknowledged empty service flushes" | Return early in `order_as()` when `first == 0 && ops.is_empty()` instead of waking the service thread for a 0-op flush | `runtime/xnuhost/src/task.rs` |
| `257f7ee7` "perf(xnuhost): avoid redundant host timer disarms" | Skip redundant `timer_settime(0)` when `timer_host_at == 0` (host timer already disarmed) | `runtime/xnuhost/src/cpu.rs` |
| `7a239ff7`, `e6457490`, `5b764230` (PRs #101 & #103) | Scalar ARM64 `ldp`/`stp` trap register copy + guard-page tests, prompt `XS_HOST_OPS_ACK` refresh, symmetric `self ⊆ op` map dedup, deferred `tp->tid` Acquire load, `u32` `epoch`, `cpu.rs` same-thread `SIG_TIMER` exclusion, bit-scan `set_affinity`, and contiguous multi-row `rows_into` GPU flush | `runtime/abi/src/stub.rs`, `runtime/xnuhost/stub/src/main.rs`, `runtime/xnuhost/src/{task,cpu,virtio_gpu}.rs`, `runtime/bridges/cpu/topology.rs` |
| `5d5ed36b`, `a00b7af7`, `9d0aa6ed`, `3b2406bf`, `81617086`, `43676bb5`, `964c36af` (PR #102) | Clean-checkout Linux UniXNU bootstrap order & input validation, opt-in `0080` sparse protect runs (`oneios-protect-runs=0` + 20k-case C test), `0101` defensive hardening, and opt-in gate-first `oneios-errno-summary=0` (`0034`) & `oneios-cpu-diag=0` (`0114`) | `kernel/build-hosted.sh`, `kernel/linux/unixnu-layout.sh`, `kernel/patches/oneios-hosted/{0034,0080,0101,0114}-*.patch`, `kernel/tests/{host.sh,protect-ranges.c}` |

## Other ports (not forks of this repository)

| Source | Contribution | License | OneiOS integration |
| --- | --- | --- | --- |
| [brunostjohn/ios-on-switch-lmao](https://github.com/brunostjohn/ios-on-switch-lmao) through `e3f17fb2a9` (PR #99) | NECP `SIGNING_IDENTIFIER` retry outside `APP_ID`, `OW_AWDL_TX_DONE = 24`, 1600 B jumbo `0x88b5` frames (1484 MTU in the import record), LE coexistence, `0x0c03` reset and lifecycle/self-echo fixes. | The [import record](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/CREDITS.md#L60) said MIT. The [driver](drivers/net/awdl/LICENSE), patch 0113 and coexistence header carry BSD-2-Clause-Patent. [Test vectors](drivers/net/awdl/test/apple_frames.h) retain MIT, Copyright (c) 2026 T4T5. | [0113](kernel/patches/oneios-hosted/0113-necp-signing-identifier-retry.patch), `drivers/net/`, [oneios_bt_coex.h](drivers/bluetooth/oneios_bt_coex.h), `runtime/bridges/wifi/{awdl,wonder}.rs`. See [current MTUs](docs/hardware-airdrop.md#hosted-xnu-transport). |
| [UniXNU/UniXNU-sheng](https://github.com/UniXNU/UniXNU-sheng) `c8f92b2` | `hal/ShengAudioPlugIn.c` lines 204–210 (`kMinDb`, `toDb`). The Xiaomi Pad 6S Pro on iPadOS 27.0.1 24A446 used −36 × (1 − s)² dB to improve low speaker volume. | BSD-2-Clause-Patent | [fix-audio-curve](tools/oneios-tool/crates/oneios-kernel/src/staged/audio.rs) in the staged `DroidVMAudio.cpp` (BSD-2-Clause-Patent). [Speaker curve](docs/hardware-audio-capture.md#speaker-volume) defaults to `oneios-audio-curve=1`. |

## Droid-VM/UniXNU-droidvm (upstream, not a fork)

**lateautumn233** and **HuJK** contributed two BSD-2-Clause-Patent changes
newer than the `f9121cd` pin.

| Source commit | Contribution | OneiOS integration |
| --- | --- | --- |
| `96e8c1f` “virtio-media: completion interrupts instead of polling” (lateautumn233) | In `DroidVMVirtioMedia.c` a level SPI wakes the event worker and command waiters. Copy events under lock and deliver them unlocked. | [Codec edit 7](tools/oneios-tool/crates/oneios-kernel/src/staged/codec_transport.rs) adds a guard timeout. Keep `NO_INTERRUPT` on commandq because xnuhost replies during notify (`Device::quiet_queues`). `oneios-codec-irq=0` restores 1 ms polling. |
| `2cd4c8e` “either ADT name for the window's interrupt, and polling where there is none” (HuJK) | Read `droidvm,intid` or `gic-spi` and poll if the interrupt is absent or cannot attach. | [OneiOSCodecWait.h](kernel/patches/oneios-hosted/codec/OneiOSCodecWait.h) also accepts `interrupts`. See `oneios_media_polled_why`. |

## YumikoHayamato/OneiOS

**YumikoHayamato** signed commits as “Stiven” on the Galaxy S25 Ultra
fork's `s25-ultra-sm8750` branch.

| Source commit | Contribution | OneiOS integration |
| --- | --- | --- |
| `cdb297bbf` “native path, step 6” | `ONEIOS_DISPLAY_PRESENT=ahb` used three write-only `AHardwareBuffer`s (`CPU_WRITE_RARELY`), two in flight, damage since each buffer's last use and release fences. Whole-window cache maintenance previously took 85% of helper time. S25 went from 60 fps at 49.5% of a core to 114 fps at 17.1%. | Rust [Layer](runtime/display/src/xhd/present.rs) creates the `ASurfaceTransaction` child from the window, replacing the Java step and retaining window fallback. See `src/jni.rs`, `test_present_*` and the `options` message (`display-present=ahb` by default). The VM's copy-loop floor `ONEIOS_DISPLAY_UCLAMP_MIN`, frame-time line, `displayctl pool` and PL030 patch were excluded. |
| `b4619f8b` "buttons: the power key reaches iOS at once (LockKeyDelay 0)" | Publishes `LockKeyDelay = 0` in the buttons event service's `HIDEventServiceProperties` so backboardd's `IOHIDKeyboardFilter` does not hold power key-down for 150 ms (`oneios-hid-lock-key-delay=N` overrides) | `kernel/patches/oneios-hosted/hid/OneiOSHidInput.cpp`, `kernel/patches/oneios-hosted/hid/README.md` |
| `6b1b1976`, `0432e7df` (PRs #101 and #102) | Opt-in `ONEIOS_HAPTIC_MIN_INTENSITY` / `haptic-min-intensity` floor (default `0`, off) and lasting 10 s `oneios-disk:` telemetry line from the storage/GPU report thread | `runtime/bridges/haptics/haptic.rs`, `runtime/xnuhost/src/{config.rs,session/bridges.rs}`, `kernel/patches/oneios-hosted/{storage,gpu}/` |

## Other ports' code taken file by file

### Apple ID sign-in and App Store hooks

The December 2026 imports below had host coverage only.

| Source | Authors and license | Contribution | OneiOS integration |
|---|---|---|---|
| [DenialOfGravity/ios-redfin](https://github.com/DenialOfGravity/ios-redfin) `main` `phone/store/sapd/libmescal.m` | dipa-studio (Copyright (c) 2026), MIT | Local sapd SSV FairPlay SAP signing, iTunes 12.6.5 User-Agent for pd.itunes, entitlements and buyProduct, `,32`→`,29` storefront normalization on ACAccount and `*.itunes.apple.com` response headers, APSR reverse-push disable. | [OneiOSAppleID.mm](tools/sapd/compat/OneiOSAppleID.mm) (BSD-2-Clause-Patent with the MIT credit) enables these by default for the store role. |
| ios-redfin `libmescal.m` | dipa-studio, MIT | STDRDL/STDQ `volumeStoreDownloadProduct`, 5002 retry, one-tap STDQ auto-download, HTTP Range + zlib `MinimumOSVersion` check, bounded exponential and binary `softwareVersionExternalIdentifiers` search. | The original opt-in (`ONEIOS_STORE_DOWNLOAD=1`) now defaults on. `ONEIOS_STORE_DOWNLOAD=0` disables it. See the C decisions in `OneiOSCompatLogic.h` and `tools/sapd/compat/tests/test_compat_logic.c`. |

### Native Apple ID and FairPlay with AppleAuthStore and iauth

Keep each source's SPDX headers and license boundaries.

| Source | Authors and license | Contribution | OneiOS integration |
|---|---|---|---|
| [UniXNU/AppleAuthStore](https://github.com/UniXNU/AppleAuthStore) `ceacc01` (`anisetted/`, `compat/`, `sapd/`, `kernel-pager/`, `patches/xnu/`, `scripts/`, `tests/`) | UniXNU contributors; repo-level MPL-2.0, with per-file MIT headers on `anisetted/{unixnu_anisetted.mm,anisetted_http.h}`, `sapd/unixnu_sapd.mm`, `compat/*`, `kernel-pager/*`, and `tests/*` (original SPDX headers preserved verbatim) | Loopback Anisette/ADI/Store-AMD daemon (`oneios-anisetted`, `:6969`), offline FairPlay `cryptid=1` decryptor (`fpdec.c`/`.h`, MPL-2.0). | `userland/anisette/` and `tools/oneios-tool/crates/oneios-tool/src/build_anisette.rs` |
| AppleAuthStore `ceacc01`, SAP | UniXNU contributors, MPL-2.0 and MIT by file | Portable Absinthe/NAC engine (`absinthe_nac.c`/`.h`, MPL-2.0), Android arm64-v8a Unicorn ELF64 CoreFP/storeapi SAP engine (`android_sap_arm64.{h,cpp}`, MIT), Android CoreFP APK fetch, extraction and verification. | `tools/sapd/corefp/absinthe_nac.{c,h}`, `tools/sapd/corefp/android_sap_arm64.{h,cpp}`, `tools/sapd/corefp/tests/`, `tools/sapd/src/android_sap.rs`, Rust `tools/oneios-tool/crates/oneios-tool/src/build_sapd_android.rs` |
| AppleAuthStore `ceacc01`, compatibility | UniXNU contributors, MIT compatibility files | AuthKit Anisette-v3 relay, loopback HTTP client without `poll()`, `disabled.plist` parser, FairPlay dead-XPC and tri-state IOKit guards. | `tools/sapd/compat/{compat_policy.h,fp_dead_xpc.h,oneios_anisette_http.h,OneiOSAppleID.mm,tests/}` and `tools/sapd/fairplay_serve.c` |
| AppleAuthStore `ceacc01`, hosted XNU | UniXNU contributors, MIT pager files | `0136` AMFI syscall-90 allowlist and exec injection, `0137` `CS_OPS_ENTITLEMENTS_BLOB`/`CS_OPS_TEAMID`, `0138` `FairPlayPager.c`/`FairPlayPagerCore.h`, `0139` `vm_apple_protect` `KERN_MEMORY_ERROR`. | `kernel/patches/oneios-hosted/{0136..0139}-*.patch` and `kernel/patches/oneios-hosted/fairplay-pager/` |
| [apple-auth/apple-auth](https://github.com/apple-auth/apple-auth) `v0.1.6` (`e8d4002`) & MbedTLS `3.6.2` | apple-auth contributors (MIT); Mbed TLS contributors (Apache-2.0 OR GPL-2.0-or-later) | Build-time pinned ADI / GrandSlam Anisette / Store-AMD static library (`libapple_auth_adi.a`) and crypto library (`libmbedcrypto.a`) linked into `oneios-anisetted` (fetched at build time into git-ignored `out/`, never committed) | `tools/oneios-tool/crates/oneios-tool/src/build_anisette.rs`, `userland/anisette/AppleAuthStore/anisetted/apple-auth-store-v1-md.patch`, `scripts/setup/get-references.sh` |
| [tiann/iauth](https://github.com/tiann/iauth) `88c16e9be61b92914ad474b30f35a6ed5fa58670` | tiann, GPL-3.0-or-later (original SPDX preserved verbatim; not relicensed) | iOS 27 clean sign-in/sign-out hooks (BAA attestation exemption, `cdpd` repair-loop guard, APNs 180 s stall kill, Find-My removal-veto override, fast legacy sign-out, `mobileactivationd` local-activation state) in a separate GPL-3.0 translation unit calling thin bridges from `OneiOSAppleID.mm`; `Arm64NacEngine` + `NacExtraShims` (Unicorn ARM64 NAC against macOS 27.0.1 `AppleAccount`, synthetic Mac identity, bitmask `0x03`), per-device NAC identity derivation, and IPSW locator | `tools/sapd/compat/OneiOSSignInCompat.mm` and `tools/sapd/compat/OneiOSStoreMachine.mm` (GPL-3.0-or-later), `tools/sapd/corefp/nac_arm64.{h,cpp}` (GPL-3.0-or-later), `tools/sapd/src/{ipsw.rs,nac.rs}` |
| [tiann/iauth](https://github.com/tiann/iauth) `dc9228b5911317964c0e497ba459767aba7d352a` / `9e2a1e3` (FairPlay daemon and install hooks) | tiann, GPL-3.0-or-later (separate translation units, original SPDX kept) | `src/idroid_fairplayd.mm` (loopback `:6968` offline FairPlay IPA decrypt daemon: `IPATFPA1` `.fpauth` and 16-byte credential import, SINF injection, Range asset server, verified Mach-O SHA-256 registry) and `src/auth_compat.mm`'s offline install hooks (`AppInstallDownloadTask`/`AppInstallInstallTask` asset redirect, `installd` `MICodeSigningVerifier` fallback) | `userland/fairplay/oneios_fairplayd.mm` (GPL-3.0-or-later), `tools/sapd/compat/OneiOSFairPlayCompat.{h,mm}` (GPL-3.0-or-later) calling thin BSD bridges in `OneiOSAppleID.mm` |
| [UniXNU/AppleAuthStore](https://github.com/UniXNU/AppleAuthStore) `6721554`/`5f35c8e` (FairPlay pager/ENXIO, 2026-12-29) | UniXNU contributors, per-file MIT pager headers. The local `fpdec.c` and `fpdec.h` retain MPL-2.0. | `fpdec` `RW_FPDEC_BACKEND_AUTO` pager path aligned to `/dev/oneios_fp`, trailing pager fixes | `userland/anisette/fpdec.{c,h}`, `kernel/patches/oneios-hosted/fairplay-pager/` |
| [WindySha/iOSStore](https://github.com/WindySha/iOSStore) `9883225cbacb7af257477d009eaa2ef1dda2abba` (FairPlay engine submodule) | WindySha / ipatool-rs contributors, MIT (per-file SPDX kept) | The FairPlay engine (`app/src/main/cpp/fairplay/*.cpp`, `fairplay/current/*`, and the `core/` subset it needs: `plist`, `zip`, `crypto_*`, `der`, `json`, ...) and the public FairPlay test vectors | `userland/fairplay/iOSStore` submodule (gitlink `9883225`), built by `oneios-tool build guest fairplayd` (`build_fairplayd.rs`) and linked into `oneios-fairplayd` |
| [WindySha/iOSStore](https://github.com/WindySha/iOSStore) `9883225cbacb7af257477d009eaa2ef1dda2abba` | WindySha / ipatool-rs contributors, MIT | Split dyld shared cache v5 slide decoding + `__LINKEDIT` standalone Mach-O export (`dyld_export.cpp`, `sap_system_os.cpp`) and arm64e Mach-O loader / PAC stripping / prelinked trampolines / `SapShims` subset (`machimage`, `arm64_compat`, `sap_prelinked`, `sap_shims`) | `tools/oneios-tool/crates/oneios-sapd/src/nac_fetch.rs` (MIT-credited port), `tools/sapd/corefp/nac_arm64.cpp` |
| PR [#547](https://github.com/akshaynexus/OneiOS/pull/547) | mistersliva (OneiOS contributor) | Native iKernel `cryptid != 0` Mach-O refusal (`ENOEXEC`), native service-dylib injection, software `FairPlayIOKit` user-client bridge, and Restart request path (re-engineered to use `EXIT_RESTART` after full teardown and zero per-spawn `stat()` calls) | `runtime/ikernel/src/{loader.rs,proc.rs,appleid.rs,iokit/fairplay.rs}`, `runtime/xnuhost/src/ikernel_host/{control_link.rs,run.rs}`, `runtime/switches/src/lib.rs`, `tools/oneios-tool/crates/oneios-sapd/src/{kit.rs,native.rs}` |
| GIT-LINCC/nx789j-hakios-ios26 (`redwood_fp_enroll`, `auto_enroll`) and hyperion-cs/appleseum `9122070` | GIT-LINCC contributors, GPL-3.0-or-later; hyperion-cs contributors, Apache-2.0 (protocol tables); via UniXNU/AppleAuthStore PR #12 (`39ff0b8`, `Allenwdk/AppleAuthStore`) | Zero-VM FairPlay machine authorization: Store type-2 `kbsync`, keybag unwrap to `SC Info.sidb`, 16-byte `.cred` credentials, enrollment gate, and `apple-auth-store-v1-md.patch` | `userland/anisette/AppleAuthStore` submodule (gitlink `39ff0b8`, `anisetted/redwood_fp_enroll.*` and `anisetted/apple-auth-store-v1-md.patch`), `oneios-anisetted` `/v1/fairplay/{auto_enroll,enroll_status}`, `OneiOSFairPlayCompat.mm` trigger, `userland/anisette/tests/test_fp_enroll.cpp` |
| [brunostjohn/ios-on-switch-lmao](https://github.com/brunostjohn/ios-on-switch-lmao) `ba7e0fb06` (read-only reference, 2026-12-29) | BSD-2-Clause-Patent per file under `drivers/SwitchAppleID/*`; GPL-2.0-only elsewhere; `drivers/SwitchFairPlay/modern` vendors londek/ipadecrypt (MIT) | Reference for the on-device Store AMD/ADI and SAP relays (no Mac/Configurator); no code copied (OneiOS uses in-process `apple-auth` and its own compat shims) | none |
| [UniXNU/AppleKeyStoreState](https://github.com/UniXNU/AppleKeyStoreState) `25b0619fcd700be9e3d0289c7a6b7404a6f69df5` | UniXNU contributors, BSD-2-Clause-Patent | `NativeKeyStoreEvents.cpp` and its six headers (`NativeKeyStoreCrypto.h`, `NativeKeyStoreKeybag.h`, `NativeKeyStoreKeybagFile.h`, `NativeKeyStorePasscodePolicy.h`, `NativeKeyStoreRefKey.h`, `NativeKeyStoreIdentityFile.h`): native selector 31 configuration DER, selector 43 software ref keys, upstream keybag support ([disabled in hosted XNU](kernel/patches/oneios-hosted/keystore/README.md#selector-contract)) | Staged by `kernel/pins.sh` `AKS_COMMIT`, `kernel/lib/stage.sh`, `hosted_build.rs`, compiled by `oneios-kernel`'s `build_oneios_keystore.rs`; adapter and hooks in `kernel/patches/oneios-hosted/keystore/OneiOSKeyStore.cpp` |

### Sensors and auto-brightness

The November 2026 port built and passed host tests.

| Source | Authors and license | Contribution | OneiOS integration |
|---|---|---|---|
| [DenialOfGravity/ios-redfin](https://github.com/DenialOfGravity/ios-redfin) 23019ab4 `phone/sensors/` (`sns.c`, `pb.c`, `sensor.c`, `test_sensd.c`), `phone/wifi/qmi.c` | dipa-studio (Copyright (c) 2026), MIT | the Qualcomm SEE client's message build and parse, the lookup/attribute/stream sequence and data types, the independently encoded test vectors | `runtime/bridges/sensors/` (Rust; the QRTR transport is Linux's own) |
| ios-redfin 23019ab4 `xnu/patches/1298-redfin-auto-brightness-true-tone.patch`, `0971-redfin-sensor-hid-services.patch` | dipa-studio, MIT | the last light reading re-posted within 15 ms of a wake (CoreBrightness's 250 ms first-sample timeout); the SPU usage pairs and the illuminance field | `drivers/brightness/OneiOSALSDevice.cpp`, `kernel/patches/oneios-hosted/hid/OneiOSALSEvents.cpp` |
| [Droid-VM/UniXNU-droidvm](https://github.com/Droid-VM/UniXNU-droidvm) f9121cd `package/DroidVMMotionHid.inc`, `DroidVMSensorProcessor.cpp`, `DroidVMMotion.c` | Droid-VM, BSD-2-Clause-Patent | the motion sensors as an iPad's SPU HID devices and their command channel, proven on iPadOS 27 24A446 | staged into the HID archive (`kernel/patches/oneios-hosted/hid`, `oneios-tool kernel gen hid`) |
| [UniXNU/ShengHidInput](https://github.com/UniXNU/ShengHidInput) 24f1f3f `NativeHidInput.cpp` | UniXNU, BSD-2-Clause-Patent | the event driver's vtable copy (dispatch wrapped, every slot's discriminator checked) | `kernel/patches/oneios-hosted/hid/OneiOSALSEvents.cpp` |
| [jesvi-eulah/Jesvi-iOS](https://github.com/jesvi-eulah/Jesvi-iOS) a13e406 `userland/src/inject_sensors.c` | Jesvi-iOS (HakiOS), MIT (`userland/`) | what CoreBrightness checks on an ALS service: Built-In, VendorID 0x5ac, `ALSCurveInfo`, the illuminance field 0xC000B | `drivers/brightness/OneiOSALSDevice.cpp` |

### Experimental native cellular

The rooted S25 Ultra's native-cellular transport and Messages migration work were adapted from [ASoftware's asoft-hosted](https://github.com/alpersamur3/asoft-hosted/tree/f3af69576aff59c8b54058586c95236e7c290244). The original credits also name [libqmi](https://gitlab.freedesktop.org/mobile-broadband/libqmi) as the source of QMI message and TLV descriptions. The copied MIT sources keep both projects' notices.

## iDroid: display handoff and Metal compatibility

The [iDroid project by tiann and contributors](https://github.com/tiann/iDroid) inspired OneiOS's
[idle display-worker wake coalescing](https://github.com/tiann/iDroid/blob/e9d1ed20b7f54574c7f93b26e57e27ce1be28477/gpu/patches/reims-vgpu.patch#L35-L52)
and the follow-on work to avoid copying stale or unchanged pixels. Their
[Core Animation blur comparison](https://github.com/tiann/iDroid/blob/main/scripts/boot-gpu.sh#L33-L47)
also motivated the optional render-pass blur test. The OneiOS changes are independent
implementations. Separately, [suiyuan (FollowVocal)’s compressed texture fix in iDroid #374](https://github.com/tiann/iDroid/pull/374)
informed the Metal RT patch that accepts a harmless render-target hint for sampled compressed textures
without allowing them to become actual color attachments.

## The Galaxy S25 Gunyah runtime, by Cris

[Cris (crisazas)](https://github.com/crisazas) booted iOS 27 at EL1 on Qualcomm
Gunyah on a locked-bootloader Galaxy S25 (SM-S931B). The source is `ios/`
in [crisazas/OneOS](https://github.com/crisazas/OneOS/tree/ios), commit
`f7d1d9a7` with build scripts at `732c97e`. OneiOS integrates it under the
[Apache License 2.0](runtime/gunyah/LICENSE.Apache-2.0).
See the [Gunyah runtime guide](docs/gunyah.md#9-the-galaxy-s25-gunyah-runtime-by-cris).

| Cris's code | Here | Changes |
|---|---|---|
| the patches to OneiOS, ArmCpu and UniXNU-droidvm | `kernel/native-vm/gunyah/` | none (byte for byte) |
| `drivers/GunyahDataBlock.cpp`, `efi/unixnu.toml` | `kernel/native-vm/gunyah/storage/`, `kernel/native-vm/gunyah/efi/` | none |
| `build-droidvm-storage-linux.py` | `oneios-tool kernel gen gunyah-storage` | ported to Rust |
| the launcher `oneos-ios-kms.sh` | `runtime/scripts/oneios_gunyah.sh`, beside `oneios_switch.sh` | runtime package paths, S25 Ultra panel |
| the crosvm command line of `boot-s25-gunyah.sh` | `runtime/gunyah/src/s25.rs` (`oneios-gunyah`) | ported to Rust |
| `display/oneos-ios-drm.c` (KMS sentinel) | `runtime/gunyah/src/kms_sentinel.rs` | ported to Rust |
| `net/` (Wi-Fi TAP bridge), `hw/` (hardware bridge) | `runtime/gunyah/src/wifi_bridge.rs`, `hw_bridge.rs`, `runtime/bridges/` | merged into the runtime's bridges |
| `ksu-module/oneos-ios-boot` | `runtime/gunyah/ksu/oneios-gunyah-boot` | module id, runtime package paths |
| crosvm, virglrenderer, v4l2r, minijail, edk2, DarwinBoot and host-module patches | `runtime/gunyah/patches/<project>/` | none |
| the C shims in `crosvm/build.sh` | `runtime/gunyah/shim/` | none (taken out of the script) |
| `crosvm/build.sh`, `build-edk2-gunyah.sh`, `build-uefi-loaders.sh`, `build-host-mods.sh`, `build-gh-hugepage.sh`, `build-efi-disk.sh`, `stage-images.sh`, the ADT and trust-cache part of `build-oneios.sh`, `VERSIONS.env` | `oneios-tool build gunyah` (`tools/oneios-tool/crates/oneios-tool/src/build_gunyah/`) | [Rust build and pins](tools/oneios-tool/crates/oneios-tool/src/build_gunyah/mod.rs) |
| `build-root-policies.py` and VerifiedRoot's `manifest.py` | `oneios-tool build gunyah policies` | ported to Rust (VerifiedRoot's format: BSD-2-Clause-Patent, VerifiedRoot contributors) |
| the photos in `assets/` | `docs/images/gunyah/` | none |

The build runs two pinned generators in their upstream trees,
UniXNU-droidvm's `make-droidvm-adt.py` and virglrenderer's `u_format_table.py`.
OneiOS tracks no Python of its own. The local IPSW stays under ignored `out/`. No Apple files enter Git.
The OneOS app offers this engine and passes `engine=gunyah` to the switch.

Cris also credits the following projects and contributors. Each project
retains its own license.

| Area | Contributors and license notes |
| --- | --- |
| Device work | OneiOS, including S25 and S26 contributions from NoNameBuilder, YumikoHayamato, DriftCore647, orumanayurpanjayat-ux and vphone-cli. |
| Kernel | [UniXNU](https://github.com/UniXNU/UniXNU), Droid-VM's [UniXNU](https://github.com/Droid-VM/UniXNU) and [UniXNU-droidvm](https://github.com/Droid-VM/UniXNU-droidvm) (APSL-2.0, BSD-2-Clause-Patent). |
| Display and GPU | Droid-VM's [NativeMobileDisplay](https://github.com/Droid-VM/NativeMobileDisplay), [NativeAdreno](https://github.com/Droid-VM/NativeAdreno) and [NativeMetal](https://github.com/Droid-VM/NativeMetal) (MIT, BSD-2-Clause-Patent), [metal2vulkan](https://github.com/steelbrain/metal2vulkan) ([translator licenses](docs/references.md#5-licences-and-rules)) and Mesa Turnip (MIT). |
| VM and media | Droid-VM's [crosvm](https://github.com/Droid-VM/crosvm), [virglrenderer](https://github.com/Droid-VM/virglrenderer) and [virtio-media](https://github.com/Droid-VM/virtio-media) (BSD-3-Clause, GPL-2.0-or-later, MIT). |
| Boot and memory | [edk2-gunyah](https://github.com/Droid-VM/edk2-gunyah) and [mu_basecore](https://github.com/microsoft/mu_basecore) (BSD-2-Clause-Patent), [gh-hugepage-reserve](https://github.com/Droid-VM/gh-hugepage-reserve) and [gunyah_host_mod](https://github.com/Droid-VM/gunyah_host_mod) (GPL-2.0). |
| Tools | [xnu-linux-toolchain](https://github.com/Allenwdk/xnu-linux-toolchain), cctools-port, apple-libtapi and [iOS-SDKs](https://github.com/xybp888/iOS-SDKs). |
| Android | [OneOS](https://github.com/fahadalijaved/OneOS) (Fahad Ali Javed), [OneLineage](https://github.com/WeWaffles/OneLineage) (WeWaffles) and Diabl0w (KernelSU temp-root). |
