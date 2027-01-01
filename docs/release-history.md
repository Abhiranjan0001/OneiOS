# Runtime release records

[Release guide](releases.md) · [Current package](release-package.md) ·
[Published assets](https://github.com/akshaynexus/OneiOS/releases) · [Public notes](build/release.md#public-release-notes)

Use the tag to identify what shipped. App numbers in parentheses are Android version
codes. Dates beside source links identify the tagged commits. Each result applies
to the recorded build and device. The archived records preserve full hashes, logs,
test names and contributor credits.

[0.1.129](#v01129) · [Upgrade requirements](#upgrading-to-v01111-through-v01120) ·
[0.1.120](#v01120) · [0.1.110](#v01110) ·
[0.1.100](#v01100) · [0.1.94](#v0194) · [0.1.92](#v0192) ·
[Development notes](#unreleased-native-runtime) · [Earlier tags](#released)

## v0.1.129

[Release](https://github.com/akshaynexus/OneiOS/releases/tag/v0.1.129) · [Source `402c3676`](https://github.com/akshaynexus/OneiOS/commit/402c3676005ce2f3030d6876a895471ad8a3dec8) · 31 Dec 2026 ·
[OneOS 0.5.275 (404)](https://github.com/akshaynexus/OneOS/commit/f09d4031) ·
[Notes](changelogs/v0.1.129.md) · [Kit](changelogs/sapd-kit-0.1.129.md)

The manager refreshed stale kits and missing patches at switch or repair. The
runtime paired new FairPlay, Anisette and Store shims with Cloud Library and
iCloud changes. Protected Music playback remained incomplete. [#701](https://github.com/akshaynexus/OneiOS/pull/701)
addressed incoming calls and the iOS 27.3 `identityservicesd` loop. Other changes
covered modem continuity, IPv6, AirPods Spatial Audio, WebM VP9/AV1, faster switching,
cached SELinux labels and CPU clock limits on return.

## v0.1.128

[Release](https://github.com/akshaynexus/OneiOS/releases/tag/v0.1.128) · [Source `63dce75b`](https://github.com/akshaynexus/OneiOS/commit/63dce75b) · 29 Dec 2026 ·
[OneOS 0.5.273 (402)](https://github.com/akshaynexus/OneOS/commit/df989b08) ·
[Notes](changelogs/v0.1.128.md) · [Kit](changelogs/sapd-kit-0.1.128.md)

Fixed the **v0.1.127 iKernel startup hang** and the Galaxy S24 Exynos macOS
display stride. Log summaries added lock waits. Kit behavior stayed unchanged.

## v0.1.127

[Release](https://github.com/akshaynexus/OneiOS/releases/tag/v0.1.127) · [Source `e0ba5e34`](https://github.com/akshaynexus/OneiOS/commit/e0ba5e34) · 29 Dec 2026 ·
[OneOS 0.5.272 (401)](https://github.com/akshaynexus/OneOS/commit/a0415b96) ·
[Notes](changelogs/v0.1.127.md) · [Kit](changelogs/sapd-kit-0.1.127.md)

The prompt, account, native identity, VPN and video/camera changes shipped with
updated Anisette and FairPlay components. See [v0.1.128](#v01128) for the startup regression.

## v0.1.126

[Release](https://github.com/akshaynexus/OneiOS/releases/tag/v0.1.126) · [Source `3d17e121`](https://github.com/akshaynexus/OneiOS/commit/3d17e121) · 29 Dec 2026 ·
[OneOS 0.5.271 (400)](https://github.com/akshaynexus/OneOS/commit/88a2a6779d94af0ceab11839ccba689bd189ba59) ·
[Notes](changelogs/v0.1.126.md)

**APK only.** The runtime and kit stayed at v0.1.125. When both updates were
available the app took priority. **Later** allowed the runtime update.

## v0.1.125

[Release](https://github.com/akshaynexus/OneiOS/releases/tag/v0.1.125) · [Source `b269eeb8`](https://github.com/akshaynexus/OneiOS/commit/b269eeb8) · 28 Dec 2026 ·
[OneOS 0.5.270 (399)](https://github.com/akshaynexus/OneOS/commit/536d8d94) ·
[Notes](changelogs/v0.1.125.md) · [Kit](changelogs/sapd-kit-0.1.125.md)

Android setup and recovery, the guest Apps tab and wireless connections changed
alongside Apple ID connection timeouts. See the [device changes](#device-changes-in-01125)
and [guest provenance](release-pipeline.md#check-hosted-guest-provenance).

## v0.1.124

[Release](https://github.com/akshaynexus/OneiOS/releases/tag/v0.1.124) · [Source `42e8b69e`](https://github.com/akshaynexus/OneiOS/commit/42e8b69e) · 27 Dec 2026 ·
[OneOS 0.5.264 (393)](https://github.com/akshaynexus/OneOS/commit/ed2ffbab) ·
[Notes](changelogs/v0.1.124.md) · [Kit](changelogs/sapd-kit-0.1.124.md)

Restored the [OneMacOS setup files](release-pipeline.md#runtime-assembly) missing
in v0.1.123. The update also covered [GPU checks](#android-compatibility-in-01124),
Wi-Fi names, return to Android and build progress.

## v0.1.123

[Release](https://github.com/akshaynexus/OneiOS/releases/tag/v0.1.123) · [Source `055a7f22`](https://github.com/akshaynexus/OneiOS/commit/055a7f22) · 27 Dec 2026 ·
[OneOS `aee69e68`](https://github.com/akshaynexus/OneOS/commit/aee69e68) ·
[APK 0.5.262](https://github.com/akshaynexus/OneiOS/releases/download/v0.1.123/OneiOS-0.5.262-debug.apk) ·
[Notes](changelogs/v0.1.123.md) · [Kit](changelogs/sapd-kit-0.1.123.md)

OneMacOS setup expanded beyond S24 Ultra with an experimental warning. OneOS
explained unsupported GPUs. The runtime matched UID 501's persona UUID to prevent
app launch error 76 ([#630](https://github.com/akshaynexus/OneiOS/issues/630)), restored GPU patch replay and added
`akcode-progress`. The kit changed sign-in, purchases and retry limits.

## v0.1.122

[Release](https://github.com/akshaynexus/OneiOS/releases/tag/v0.1.122) · [Source `cb8039f2`](https://github.com/akshaynexus/OneiOS/commit/cb8039f2) · 27 Dec 2026 ·
[OneOS `1b09f2bb`](https://github.com/akshaynexus/OneOS/commit/1b09f2bb) ·
[APK 0.5.261](https://github.com/akshaynexus/OneiOS/releases/download/v0.1.122/OneiOS-0.5.261-debug.apk) ·
[Notes](changelogs/v0.1.122.md) · [Kit](changelogs/sapd-kit-0.1.122.md)

Separate platform tabs and OneMacOS setup accompanied [the native port](https://github.com/akshaynexus/OneiOS/commit/d3ef5d74)
through [iDroid `1a7bdada`](port-handoff/idroid-1a7bdada.md), alongside audio,
Wi-Fi, camera, location, Apple ID and App Store sign-in changes.

## v0.1.121

[Release](https://github.com/akshaynexus/OneiOS/releases/tag/v0.1.121) · [Source `fc3f26a2`](https://github.com/akshaynexus/OneiOS/commit/fc3f26a2) · 26 Dec 2026 ·
[OneOS `9aabb282`](https://github.com/akshaynexus/OneOS/commit/9aabb282) ·
[APK 0.5.259](https://github.com/akshaynexus/OneiOS/releases/download/v0.1.121/OneiOS-0.5.259-debug.apk) ·
[Notes](changelogs/v0.1.121.md) · [Kit](changelogs/sapd-kit-0.1.121.md)

OneOS migration, storage and device changes shipped with account fixes.
[Archived v0.1.121–129 asset links](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/release-history.md?plain=1#L13-L85) include the exact APKs.

## Upgrading to v0.1.111 through v0.1.120

**Stop iOS before updating.** Keep the existing iKernel image and data. Pair
each runtime with the OneOS version listed for it.

- For [v0.1.111 and v0.1.112](#v01112), install the APK first to recover missing
  native services.
- For [v0.1.115](#v01115) through [v0.1.120](#v01120), install the matching SAPD
  kit too. Hosted users need **Update the kernel** for patches `0136`–`0139`.

## v0.1.120

[Release](https://github.com/akshaynexus/OneiOS/releases/tag/v0.1.120) · [Kit](https://github.com/akshaynexus/OneiOS/releases/tag/sapd-kit-0.1.120) ·
[Source `e4d40073`](https://github.com/akshaynexus/OneiOS/commit/e4d40073) · 26 Dec 2026

**v0.1.118–120** used [OneOS 0.5.243 (372)](https://github.com/akshaynexus/OneOS/commit/f3d30f2b)
([OneOS #49](https://github.com/akshaynexus/OneOS/pull/49)). All three passed package checks. The records
cover host tests and one live download, with no phone boots.

- [#592](https://github.com/akshaynexus/OneiOS/pull/592) held the first refused-hook error beyond the autorelease
  pool. Returning a freed `NSError` had crashed Settings, `cdpd` and `akd` in
  `objc_retain`. Anisette shared the Apple ID lock and continued after individual
  ABI mismatches. The kit and all three add-ons rebuilt the Apple ID library.
- [#593](https://github.com/akshaynexus/OneiOS/pull/593) fixed v0.1.119's first-frame error 524 on Galaxy A57
  SM-A576B and S24 Exynos SM-S921B. Exynos kept the padded 1,088-pixel framebuffer
  but set `SRC_W` and `CRTC_W` to 1,080. Cropping eight pixels avoided unsupported
  scaling while retaining the 4,352-byte stride.

[Host evidence](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/release-history.md?plain=1#L86-L103) includes 22/22 scanout tests, arm64e ARC
epilogue inspection, ASan and UBSan. The S26 Ultra also lacked a confirming boot.

## v0.1.119

[Release](https://github.com/akshaynexus/OneiOS/releases/tag/v0.1.119) · [Kit](https://github.com/akshaynexus/OneiOS/releases/tag/sapd-kit-0.1.119) ·
[Source `66a0501e`](https://github.com/akshaynexus/OneiOS/commit/66a0501e) · 25 Dec 2026

- [#587](https://github.com/akshaynexus/OneiOS/pull/587) addressed v0.1.118's diagonal bands on Galaxy A57
  (`a57x`, `s5e8865`). On 1080 × 2340, treating 1,088-pixel rows as 1,080
  produced about 17 bands. Exynos DPU now derived `ADDFB2` width from pitch,
  with `ONEIOS_SCANOUT_FB_WIDTH_FROM_PITCH=0` for rollback. Qualcomm stayed unchanged.
  See [v0.1.120](#v01120) for the follow-up.
- [#585](https://github.com/akshaynexus/OneiOS/pull/585) stopped reading the 12 MiB bzip2 slice once the complete
  `070707` cpio entry for AOSKit arrived. A truncated tail had failed kit fetches.

[Host tests](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/release-history.md?plain=1#L104-L121) passed 530/530 display and iKernel checks and 58/58
SAPD tests. A live v0.1.118 kit and Apple OS X 10.9 download placed 16 files,
including verified `AOSKit_x86_64`. A57 and S24 Ultra remained unbooted.

## v0.1.118

[Release](https://github.com/akshaynexus/OneiOS/releases/tag/v0.1.118) · [Kit](https://github.com/akshaynexus/OneiOS/releases/tag/sapd-kit-0.1.118) ·
[Source `54bb1532`](https://github.com/akshaynexus/OneiOS/commit/54bb1532) · 25 Dec 2026

- [#577](https://github.com/akshaynexus/OneiOS/pull/577) and [#581](https://github.com/akshaynexus/OneiOS/pull/581) required `oneios-anisetted`
  in each add-on and the kit. Native sessions could start it on loopback port
  6969 with four runtime shims before kit setup. The phone fetched and verified
  AOSKit, staging it and `AppleAccount_26A434` for both engines. OneOS replaced
  stale kits atomically and retained the previous copy on failure.
- Native Apple ID coverage matched hosted patch `0136` across 27 more processes.
  A built-in `fpdec` signing fallback preserved team identity and entitlements.
- [`7e81db67`](https://github.com/akshaynexus/OneiOS/commit/7e81db67) corrected `09762c39`'s assumption that
  missing KGSL meant Mali. Adreno and Xclipse retained GPU composition, avoiding
  the S24 Exynos `backboardd` software-GL assertion. Only Pixel 6 Pro shifted
  dumb-buffer bytes. This removed the yellow cast on Exynos.
- [`d16ac3fc`](https://github.com/akshaynexus/OneiOS/commit/d16ac3fc) moved NativeMetal surface, KGSL and udmabuf
  descriptors to 2,000 or above, outside the 0–1,023 spawn sweep that caused
  `EBADF` and display aborts. OneOS identified the Galaxy A17 SM-A175 (MT6789,
  Mali-G57 MC2) as unsupported before setup.

The [host checks](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/release-history.md?plain=1#L122-L147) passed 442 integration, six NativeMetal,
38 process, 13 add-on, 57 SAPD, 14 image patch and 19 release tests. They also
covered Anisette with sanitizers, Android unit tests and all three archives.
No S24 Ultra, S24 Exynos, S23 Ultra or A17 boot was recorded.

## v0.1.117

[Release](https://github.com/akshaynexus/OneiOS/releases/tag/v0.1.117) · [Kit](https://github.com/akshaynexus/OneiOS/releases/tag/sapd-kit-0.1.117) ·
[Source `3646d391`](https://github.com/akshaynexus/OneiOS/commit/3646d391) · 25 Dec 2026

[OneOS 0.5.241 (370)](https://github.com/akshaynexus/OneOS/commit/41ba1010) and [#569](https://github.com/akshaynexus/OneiOS/pull/569) offered
24C69 and 24B156 only for the S25 FE combination `SM-S731*`, `r13s` and `s5e9945`.
An A56 reporting SM-S731B stayed excluded. S24 Exynos settings supplied 2D,
1080 × 2340 at 120 Hz, Treble display and haptics, fast cores first, pitch-based
width and proactive reclaim. Takeover remained unverified. S22+ also mirrored
`oneios-compile-s=120`.

[#546](https://github.com/akshaynexus/OneiOS/pull/546) honored the data SIM and checked live cellular connections
before publishing routes or DNS. Wi-Fi discovery survived. Resolver renewals kept
verified routes, radio cycles restored data and NECP reported verified cellular
endpoints. The API 30 path refreshed stale guest helpers and kept child exit status.

[Validation](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/release-history.md?plain=1#L148-L167) passed 22/22 CI checks, 540 OneOS model tests,
7 host-device and 11 phone-profile tests. No S24 Ultra or S25 FE boot was recorded.

## v0.1.116

[Release](https://github.com/akshaynexus/OneiOS/releases/tag/v0.1.116) · [Kit](https://github.com/akshaynexus/OneiOS/releases/tag/sapd-kit-0.1.116) ·
[Source `8023c3c6`](https://github.com/akshaynexus/OneiOS/commit/8023c3c6) · 25 Dec 2026

[OneOS 0.5.239 (368)](https://github.com/akshaynexus/OneOS/commit/5fa8769f) separated macOS setup from the iOS
page. [#566](https://github.com/akshaynexus/OneiOS/pull/566) added Linux builds of universal Mac Reims graphics,
audio, DNS and input. **This release lacked `lib/guest-mac/`** because the Linux
host had no full Mac SDK. CI's v0.1.115 guest seed matched patches `0136`–`0139`.

- Restoring native panel geometry reversed v0.1.115's forced `1179x2556@3`
  and post-boot thermal spike ([#563](https://github.com/akshaynexus/OneiOS/issues/563)). S24 Ultra returned to
  `1440x3120@3` unless overridden. [#564](https://github.com/akshaynexus/OneiOS/pull/564) retired the splash on
  direct and NativeMetal frames. Progress used iKernel milestones up to first frame.
- Staged kits took priority over older image add-ons. Giving `mobile` (501:501)
  ownership of ADI and FairPlay directories avoided provisioning `EACCES`.

[Host results](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/release-history.md?plain=1#L168-L192) include 87 display, 41 integration, four Darwin,
55 SAPD, 48 builder and 28 CPU-cap tests plus return and archive checks. S24 Ultra
was not booted.

## v0.1.115

[Release](https://github.com/akshaynexus/OneiOS/releases/tag/v0.1.115) · [Kit](https://github.com/akshaynexus/OneiOS/releases/tag/sapd-kit-0.1.115) ·
[Source `36095332`](https://github.com/akshaynexus/OneiOS/commit/36095332) · 25 Dec 2026

Pair [OneOS 0.5.237 (366)](https://github.com/akshaynexus/OneOS/commit/dedfa04c) with this runtime and kit.
Native users retained image and data. Hosted users needed **Update the kernel**
for `0136`–`0139`. [#552](https://github.com/akshaynexus/OneiOS/pull/552) made an unset engine select iKernel.
Explicit hosted and Gunyah choices recorded `engine=xnu`.

### Account services and restart

[#558](https://github.com/akshaynexus/OneiOS/pull/558) enabled SAPD (loopback 8099), Anisette/ADI (6969) and
`fpdec`. A device-specific ARM64 NAC engine from tiann/iauth and WindySha/iOSStore
offered an x86-64 AOSKit fallback. Android CoreFP joined the dual-architecture
Unicorn build. AppleAuthStore and tiann hooks covered sign-in, sign-out and
Store downloads, including a 250 ms main-thread limit and 180 s APNs stall guard.

All three hosted kernels gained auth and Store integration, entitlement handling,
the FairPlay pager and explicit `KERN_MEMORY_ERROR` / `SIGBUS` on failure.
Rollback settings included `oneios-anisette=0`, `oneios-fpdec=0` and
`oneios-fp-pager=0`. [The archived compatibility switches](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/release-history.md?plain=1#L193-L206)
cover individual services. Native restart sent `EXIT_RESTART` after guard and
mount cleanup ([`a38fa2de`](https://github.com/akshaynexus/OneiOS/commit/a38fa2de)).

### Devices, performance and recovery

- [#508](https://github.com/akshaynexus/OneiOS/pull/508) measured **3–5 ms less touch/frame latency** on S24 Ultra.
  Wake gating, shared memory reclamation, paced display and delayed KGSL boosts
  retained 120 FPS app transitions, reduced boot spikes and fixed 20 Hz PMIC reads.
  [#441](https://github.com/akshaynexus/OneiOS/pull/441) recorded a Xiaomi Mi A3 Treble GSI boot with ARMv8.0
  and non-PAC support.
- S23 Ultra ranked guest processes at OOM adjustment 800 or higher ahead of
  GPU host 500 (`ikernel-features=-guest-oom-first` to undo). It also gained torch
  routing fixes. S26 Ultra corrected XR color and wallpaper pacing. Base S26 gained
  host-routed cellular data (`ONEIOS_CELL_DATA=0` to disable) and explicit native options.
- [#538](https://github.com/akshaynexus/OneiOS/pull/538) and [#542](https://github.com/akshaynexus/OneiOS/pull/542) covered display, audio and shared
  memory recovery, DRM mode parsing, Exynos card and Treble fallback, protocol A
  touch, saved rotation and Metal preflight. OneOS rejected unsupported Mali,
  read staged kernels from disk and kept status reads from blocking storage.
- Signal handlers preserved `errno`. Speaker opens left the receive loop, failed
  encoders answered promptly and the microphone stayed ready for 60 s after stop
  (`ONEIOS_AUDIO_MIC_LINGER_S=0` for rollback).
- S22+ gained a 120 s compile limit. Changes included optional NativeMetal, selective
  pipeline warmup, a `kevent` fork lock correction, S24 Exynos camera, S23 and
  Pixel 6 Pro work, [macOS desktop](https://github.com/akshaynexus/OneiOS/pull/482), [text input](https://github.com/akshaynexus/OneiOS/pull/502)
  and [OneInstaller](https://github.com/akshaynexus/OneiOS/pull/523).

[Host and device records](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/release-history.md?plain=1#L207-L226) separate the two measurements above
from the new defaults, which lacked a confirming S24 Ultra boot. The host passed
39 kernel, 745 iKernel, 12 switch, 417 integration and 61 config tests plus 54
in each SAPD suite. Sanitizers and archive checks passed. All three kernels built
with zero source corecrypto symbols.

## v0.1.114

[Release](https://github.com/akshaynexus/OneiOS/releases/tag/v0.1.114) · [Kit](https://github.com/akshaynexus/OneiOS/releases/tag/sapd-kit-0.1.114) ·
[Source `bf90eeae`](https://github.com/akshaynexus/OneiOS/commit/bf90eeae) · 22 Dec 2026

[OneOS 0.5.221 (350)](https://github.com/akshaynexus/OneOS/commit/1fbb07d0) retained named profiles. Automatic
profiles matched by device shape, chipset or fold family. Fold8 `SM-F976B`/`q8q`
could borrow portable Fold7 settings. `host:` diagnostics identified the match
and `host-device=none` overrides ([#479](https://github.com/akshaynexus/OneiOS/issues/479)).

- [`729f129e`](https://github.com/akshaynexus/OneiOS/commit/729f129e) restored Wi-Fi capability size queries, PMF
  for required networks, 64-hex-character PSKs, directed scans, 6 GHz channel 2
  (5935 MHz), beacon fallback and diagnostics without secrets.
- Device reports required a runtime and image, return to Android, Home Screen,
  display, touch and safe-return checks, and redacted logs. Profile and session
  details stayed private. Standalone submissions used `POST /api/device-profiles`,
  `X-OneiOS-Profile`, proof of work and server-side verification of redacted ZIP logs.

[Host only](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/release-history.md?plain=1#L227-L238). Passed 319 bridge, 761 host, 24 Wi-Fi and 43 unit
plus 15 integration log tests, Android tests and switch checks.

## v0.1.113

[Release](https://github.com/akshaynexus/OneiOS/releases/tag/v0.1.113) · [Kit](https://github.com/akshaynexus/OneiOS/releases/tag/sapd-kit-0.1.113) ·
[Source `717674d1`](https://github.com/akshaynexus/OneiOS/commit/717674d1) · 22 Dec 2026

[OneOS 0.5.220 (349)](https://github.com/akshaynexus/OneOS/commit/0d97452c) and [`21147f03`](https://github.com/akshaynexus/OneiOS/commit/21147f03)
introduced experimental profiles for identified, unlisted ARM64 phones. Sharing
a chipset no longer selected a tested model. Both warnings remained. A [device
report](../CONTRIBUTING.md#report-a-device-test) left GPU status unknown until
confirmed. Named-profile promotion remained separate.

[Preflight](https://github.com/akshaynexus/OneiOS/commit/f1accb66) required native iKernel, DRM takeover and
hardware Vulkan. Ship the switch script, `xnuhost`, GPU host, Reims and guest
bundle together. Missing or incompatible helpers returned the phone to Android.

[Host only](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/release-history.md?plain=1#L239-L250). Simulated A57 and S24 Ultra chipset collisions,
Android ARM64 builds, Rust/GPU checks, 860 OneOS tests (seven skipped) and
43 packaging checks provided coverage. The public support table stayed unchanged.

## v0.1.112

[Release](https://github.com/akshaynexus/OneiOS/releases/tag/v0.1.112) · [Kit](https://github.com/akshaynexus/OneiOS/releases/tag/sapd-kit-0.1.112) ·
[Source `2acf9c28`](https://github.com/akshaynexus/OneiOS/commit/2acf9c28) · 21 Dec 2026

**Stop iOS and install [OneOS 0.5.217 (346)](https://github.com/akshaynexus/OneOS/pull/38) before updating
v0.1.111 or v0.1.112.** Older phone builds could lack the Weather service kit.
The app restored it on eligible installations and respected disabled services.
Both releases retained the native image and data.

### Display and audio

[#472](https://github.com/akshaynexus/OneiOS/pull/472) addressed two reports from **one** S23 Ultra SM-S918U1
24C69 session. Widget queries waited for BackBoard frames. Reclaim respected iOS
priorities and wake boosts favored verified display threads. Ordered Liquid Glass
reads avoided redundant barriers. A Bluetooth reporting option became optional,
but the missing controller reply left the Settings watchdog cause unconfirmed.
Logs separated that watchdog from later guest shutdown.

Detected OLED panels kept the clock through late fades, advanced guest VSync at
1 Hz and paused performance hints and unused sensors. Orientation and wake stayed
active. Short brightness ranges stayed above off. Samsung LCDs and disabled AOD
stayed dark. The panel still chose its physical refresh rate.

The [iDroid microphone route](https://github.com/tiann/iDroid/blob/2ec513e1971d42efa8d1fbec820fa7d23a3f06e1/app/src/dev/idroid/panel/MicLink.java)
prepared a stopped 48 kHz mono PCM16 input at startup. Capture began on demand,
stopped after about 200 ms idle and discarded unread samples. The first request
could wait for Android. Playback drained before pause and kept the next packet.

### Network, capture and graphics

[#475](https://github.com/akshaynexus/OneiOS/pull/475) updated the guest and graphics pin from
[tiann/iDroid `60710777` to `40914818`](https://github.com/tiann/iDroid/compare/60710777...40914818).
The kernel remained OneiOS Rust. iDroid Android app changes stayed upstream.

- Wi-Fi reported association before DHCP, rejected stale callbacks and could
  select a WPA2-compatible band unless the user specified an access point.
  Control Center disconnected. Settings powered off the radio. Both clients
  refreshed state and independent scan lists. Retries interrupted DHCP.
- ReplayKit restored listeners and defaulted to H.264. The encoder checked hardware
  formats and handled packed or split headers. [iDroid's AirPlay sender](https://github.com/tiann/iDroid/commit/2ec513e1971d42efa8d1fbec820fa7d23a3f06e1)
  carried network policy across processes, negotiated timing and rate control,
  recovered missing slices and preserved HEVC bit depth and final bytes.
- Reims, Metal2Vulkan and Turnip changed Maps routes, App Library transparency
  and two-plane video. Hints followed exiting threads and cores refreshed on CPU
  changes. Repeated memory restarts slowed. IOKit replies stayed per-thread.
  Older Arm cores gained load/store and rounding emulation.
- CarPlay touch followed the receiver display. Other changes covered extraction
  bounds, reversible stopped-root icon cache rebuilds and Mac motion coalescing.

[Host replays and tests](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/release-history.md?plain=1#L251-L375) reduced eight barriers to two for nine
reads, preserving both textures exactly. Two recordings simulated a 5.194 s setup.
All 64 simulated Wi-Fi runs, 91 Vulkan tests on each of two configurations and
24 frame hashes across four HEVC clips passed. S23 and S24 logs showed successful
joins only. No new phone boot confirmed manual joins, Settings, Weather, pacing,
clock visibility, panel power, audio, recording or AirPlay.

## v0.1.111

[Release](https://github.com/akshaynexus/OneiOS/releases/tag/v0.1.111) · [Kit](https://github.com/akshaynexus/OneiOS/releases/tag/sapd-kit-0.1.111) ·
[Source `130ca49c`](https://github.com/akshaynexus/OneiOS/commit/130ca49c) · 21 Dec 2026

[OneOS 0.5.217 (346)](https://github.com/akshaynexus/OneOS/commit/e8cfa2206) came first for service recovery.

- [S24 Ultra SM-S928B, 24B156](https://github.com/akshaynexus/OneiOS/issues/467) stopped reboosting the CPU and
  GPU on a single late 120 Hz frame. GPU demand could persist after CPU minimums
  relaxed. Touch and wake stayed immediate. The 55 °C return and latched 60% CPU
  ceiling stayed active. Zero lux kept True Tone neutral. AirDrop and Quick Share
  listened in both discovery windows without taking more Wi-Fi time.
- [S26 Ultra SM-S948B, 24C69](https://github.com/akshaynexus/OneiOS/issues/468) reopened the rear camera for
  fixed-rate video and kept Samsung torch control. Both reports had Weather off
  and no staged kit. Maps changes covered attachment layouts, barriers, two-plane
  reads and stale vertices. Logs could not identify the Colosseum scene.
- Both phones had recordings end before microphone startup. Low-latency input
  gained an AudioRecord fallback. Camera used the bridge's mono layout.

[Host only](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/release-history.md?plain=1#L376-L411). Kernel, runtime, Android, audio and six-gap S24 replay
checks passed. The camera provider cross-built. All 159 patches applied and 35
focused plus 57 broader tests passed on software and hardware Vulkan. Heat, sharing,
recordings, Weather and Maps still needed device checks.

## v0.1.110

[Release](https://github.com/akshaynexus/OneiOS/releases/tag/v0.1.110) · [Kit](https://github.com/akshaynexus/OneiOS/releases/tag/sapd-kit-0.1.110) ·
[Source `1b5d104c`](https://github.com/akshaynexus/OneiOS/commit/1b5d104c) · 21 Dec 2026

**v0.1.108–110** used [OneOS 0.5.214 (343)](https://github.com/akshaynexus/OneOS/commit/35760d13).
Update both components for v0.1.108. The next two kept the APK. These releases
had host tests and cross-builds only.

[#466](https://github.com/akshaynexus/OneiOS/pull/466) addressed S25 Ultra and S26 Ultra reports
[#463](https://github.com/akshaynexus/OneiOS/issues/463)
and [#464](https://github.com/akshaynexus/OneiOS/issues/464).
The [original record](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/release-history.md?plain=1#L412-L438)
links each fix to its patches and tests.

- Metal2Vulkan `0027`–`0036` and Reims `0026`–`0028` resolved signed storage views
  at dispatch for `postDemosaicProcStage_dotFix`, retained fetched attachments
  and scaled vertices for Maps, and corrected Mali, PowerVR and XR10 alpha paths.
  Interrupt replies could proceed while the presenter waited for ring space.
- iDroid 0.11.0 frame hints used participating main-thread time, panel targets and
  a 31-thread cap. Memory reuse, deferred IOSurface retirement, GPU completion and
  load queries reduced guest work. A worker handled process scans. Ten foreground
  media processes avoided background limits. S25 Ultra required 1 s at HEAVY and
  5 s cooldown. TRAPPING and the 55 °C battery return stayed immediate.
- During takeover Android speaker gain stayed at maximum, recovering from 0/15
  and service restarts. iOS applied gain once. Return restored the saved level.
  Cancelled microphone opens skipped startup. S26 Ultra restored timed Treble
  haptics before amplitude changes (`ONEIOS_HAPTIC_COMPOSE=1`, floor 0.20).
  S24 Ultra kept evdev.
- `p1-2-v30` preserved Weather launch events and restored staged-kit fallback and
  widget access. V54 retained rear video, 4:3 MultiCam and microphone presets
  on refresh. DeviceConfiguration became available on demand.

## v0.1.109

[Release](https://github.com/akshaynexus/OneiOS/releases/tag/v0.1.109) · [Kit](https://github.com/akshaynexus/OneiOS/releases/tag/sapd-kit-0.1.109) ·
[Source `e38aaf51`](https://github.com/akshaynexus/OneiOS/commit/e38aaf51) · 21 Dec 2026

[#461](https://github.com/akshaynexus/OneiOS/pull/461) combined
[camera and recovery fixes](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/release-history.md?plain=1#L439-L462).

- [Microphone opens](https://github.com/akshaynexus/OneiOS/commit/82ca4a58) on
  `/dev/oneios-mic` and `/dev/oneios-mic-demand` received Linux `O_NONBLOCK`
  after Darwin flag translation, resolving errno 13.
  Photo/video transitions retained compatible outputs and high-resolution stills.
  Automatic RAW16 timeouts retried once in YUV on the same connection. Explicit
  RAW settings stayed intact. [Fold5 evidence](foldables.md) covers One UI panels,
  brightness, touch, lid and hinge.
- S26 Ultra kept Samsung's ceiling until policy writes were verified. S25 Ultra
  restored global limits first, retried policy writes once and verified readback.
  Capped or unreadable policies still invoked recovery. Config errors now exposed
  the bad setting and `boot-args-add` hint.
- Gunyah allowed late hugepage module loading with the 288 MiB minimum and Stage 2
  checks. Newly built hosted kernels used patch `0135` for shutdown and restart,
  avoiding the 30 s panic. Native startup allowed one `backboardd` restart after
  12 s of HID activity with zero swaps.
- S25 FE `SM-S731B`/`r13s`/`s5e9945` gained an experimental hosted 2D profile for
  24B156 with takeover off. See [v0.1.117](#v01117) for the later native offer.

## v0.1.108

[Release](https://github.com/akshaynexus/OneiOS/releases/tag/v0.1.108) · [Kit](https://github.com/akshaynexus/OneiOS/releases/tag/sapd-kit-0.1.108) ·
[Source `a3e7eca6`](https://github.com/akshaynexus/OneiOS/commit/a3e7eca6) · 20 Dec 2026

[#443](https://github.com/akshaynexus/OneiOS/pull/443) fixed v0.1.107's 24C69 failure at **step tweaks**.
A retry reused decrypted files in `make/inputs/`. Root tweaks recognized 27.3,
the camera compatibility option and QuartzCore `preferredScale` at `0x3fd8e44`.
[`ae9fff8a`](https://github.com/akshaynexus/OneiOS/commit/ae9fff8a) read top-level manifest fields for preparation
and repair, and added the build to device catalogs.

[#447](https://github.com/akshaynexus/OneiOS/pull/447) updated Fold5 HIDL camera and torch, microphone, Bluetooth
Skywalk, CTM/PCC and pacing. [OneOS #36](https://github.com/akshaynexus/OneOS/pull/36) registered Fold5–7,
Flip5–7, S23+ and S23 Ultra. [Affected reports](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/release-history.md?plain=1#L463-L477) identify the
failed setup stage.

## v0.1.107

[Release](https://github.com/akshaynexus/OneiOS/releases/tag/v0.1.107) · [Kit](https://github.com/akshaynexus/OneiOS/releases/tag/sapd-kit-0.1.107) ·
[Source `10734bcc`](https://github.com/akshaynexus/OneiOS/commit/10734bcc) · 20 Dec 2026

[OneOS 0.5.213 (342)](https://github.com/akshaynexus/OneOS/commit/5d7e3128) and [`f292c19c`](https://github.com/akshaynexus/OneiOS/commit/f292c19c)
recommended iKernel on supported iOS 27 phones once both native binaries were
staged. Explicit choices remained. A35, A55, A56, S22+ and 20F66 stayed hosted
at this point. Gunyah became opt-in even on S25, with a first-use warning and
guest preparation visible only when selected. [Host and cross-build record](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/release-history.md?plain=1#L478-L491).
The image and preparation regressions required [v0.1.108](#v01108).

## v0.1.106

[Release](https://github.com/akshaynexus/OneiOS/releases/tag/v0.1.106) · [Kit](https://github.com/akshaynexus/OneiOS/releases/tag/sapd-kit-0.1.106) ·
[Source `df13d513`](https://github.com/akshaynexus/OneiOS/commit/df13d513) · 20 Dec 2026

The tag pinned [OneOS 0.5.212 (341)](https://github.com/akshaynexus/OneOS/commit/e3dd3ee8).
The [app change](https://github.com/akshaynexus/OneOS/commit/a4d8fe5f) and [`120c5105`](https://github.com/akshaynexus/OneiOS/commit/120c5105)
made 24C69 the default **image** for both engines. Older runtimes fell back to
24B156. Direct native setup checked the manifest, image hash, both pinned roots,
device tree and system version. See [v0.1.108](#v01108) for the schema correction.

- Storage showed active and replaced installations, caches, kernels and Gunyah.
  Users could align hosted and native builds or delete inactive copies separately.
  [#436](https://github.com/akshaynexus/OneiOS/issues/436) let APK updates coexist with read-only status checks.
- [#435](https://github.com/akshaynexus/OneiOS/issues/435) repaired legacy reservation settings only on Switch.
  Below 144 hugepages (288 MiB), preflight checked active acquisition and tried a
  bounded 3 → 2 → 1 fallback before stopping One UI. OneOS explained refusals.

[Host-only record and reservation values](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/release-history.md?plain=1#L492-L520) also identify the
three NativeMetal targets. **The runtime archive's default slot stayed 24B156.**

## v0.1.105

[Release](https://github.com/akshaynexus/OneiOS/releases/tag/v0.1.105) · [Kit](https://github.com/akshaynexus/OneiOS/releases/tag/sapd-kit-0.1.105) ·
[Source `e6516617`](https://github.com/akshaynexus/OneiOS/commit/e6516617) · 20 Dec 2026

[OneOS 0.5.210 (339)](https://github.com/akshaynexus/OneOS/commit/782ecb62) recognized 24C69 for kernel updates.
[#428](https://github.com/akshaynexus/OneiOS/pull/428) switched hosted 24A446, 24B156 and 24C69 to
`NativeAdrenoMetalV2`. UniXNU/NativeMetal `24d15979` and mesa-unixnu `85fda3b3`
compiled NIR to IR3 and emitted Adreno 740/750 PM4 through `AGXDeviceUserClient`
(`0x4149`), drm2kgsl and KGSL. The runtime dropped Vulkan, Turnip and LLVM linkage.
iKernel kept Reims. Hosted `--metal-rt` remained a build fallback. Mixed backends
failed packaging, and sidecar replacement removed stale bundle files.

The [host-only build and audit](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/release-history.md?plain=1#L521-L535) paired 2,712 symbols with 666
good stubs and zero failures. Patch `0134` shipped in 24C69 kernel
`ded473287616` alongside its own add-on, guest bundle and pairing directory.
Hosted `@3x` corrections used offsets `3fd8e94` and `3fd8ea8`.

## v0.1.104

[Release](https://github.com/akshaynexus/OneiOS/releases/tag/v0.1.104) · [Kit](https://github.com/akshaynexus/OneiOS/releases/tag/sapd-kit-0.1.104) ·
[Source `b2aebb08`](https://github.com/akshaynexus/OneiOS/commit/b2aebb08) · 20 Dec 2026

**v0.1.102–104** retained [OneOS 0.5.209](https://github.com/akshaynexus/OneOS/commit/3e64523b).
Maintainers host-tested and cross-built these releases. Separately, [#433](https://github.com/akshaynexus/OneiOS/issues/433) reported **v0.1.102 iKernel**
booting an S26 Ultra in 8.3 s and running 28 minutes without a crash.

- Switch checked 144 × 2 MiB hugepages before stopping One UI. It staged a missing
  KernelSU module and requested one reboot. Status stayed read-only. GKI 6.12
  watchdog contention stopped producing shell noise.
- [#415](https://github.com/akshaynexus/OneiOS/issues/415) traced Wonder 1.6 `E2BIG` to a 16-slot AirDrop schedule.
  About 520 B of vendor data and 596 B of netlink data exceeded 208 B and 512 B.
  [New limits](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/release-history.md?plain=1#L536-L548) were 1,088 B and 2,048 B.

## v0.1.103

[Release](https://github.com/akshaynexus/OneiOS/releases/tag/v0.1.103) · [Kit](https://github.com/akshaynexus/OneiOS/releases/tag/sapd-kit-0.1.103) ·
[Source `46d74c6a`](https://github.com/akshaynexus/OneiOS/commit/46d74c6a) · 20 Dec 2026

[#431](https://github.com/akshaynexus/OneiOS/issues/431) traced S25 Ultra Gunyah startup failure to a 2,048 MiB
request with only 60 MiB of large pages. The 1,926 MiB small-page tail exceeded
SM8750's roughly 1,536 MiB Stage 2 limit. The [fix](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/release-history.md?plain=1#L549-L558) capped that
tail at 1,408 MiB even for explicit memory requests, honored vCPU settings,
removed racing acquisition and stopped before crosvm on shortages. An empty guest
console triggered in-place One UI recovery. Dynamic Android libc and libdl linkage
let the audio bridge load vendor `libagm.so`.

## v0.1.102

[Release](https://github.com/akshaynexus/OneiOS/releases/tag/v0.1.102) · [Kit](https://github.com/akshaynexus/OneiOS/releases/tag/sapd-kit-0.1.102) ·
[Source `95f13d49`](https://github.com/akshaynexus/OneiOS/commit/95f13d49) · 20 Dec 2026

**Fixed the v0.1.101 startup crash on all phones** ([#429](https://github.com/akshaynexus/OneiOS/issues/429),
[#430](https://github.com/akshaynexus/OneiOS/issues/430)). `launchd` died with signal 11 and `xnuhost` exited 4.
A 256 KiB alignment assumption on a 64 KiB bionic thread stack hit the guard page.
Thread-local state and direct fast-syscall dispatch replaced the stack lookup.
A [guarded boundary test](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/release-history.md?plain=1#L559-L566) reproduced it on the host.

## v0.1.101

[Release](https://github.com/akshaynexus/OneiOS/releases/tag/v0.1.101) · [Kit](https://github.com/akshaynexus/OneiOS/releases/tag/sapd-kit-0.1.101) ·
[Source `2bf517e8`](https://github.com/akshaynexus/OneiOS/commit/2bf517e8) · 20 Dec 2026

[OneOS `3e64523b`](https://github.com/akshaynexus/OneOS/commit/3e64523b) and [#422](https://github.com/akshaynexus/OneiOS/pull/422) brought
[iDroid `ab9709aa..60710777`](port-handoff/idroid-225b97ce.md) to all profiles.
**Use [v0.1.102](#v01102) for the immediate startup regression.**

- The app exposed ten `ikernel-features=-NAME` rollbacks, realtime and HDR.
  Queued presents, Android or vendor power hints, Mach QoS, touch-to-frame
  SpringBoard placement and unlocked Mali fence waits changed scheduling.
  Thermal, realtime and return limits stayed in place.
- Night Shift and True Tone used DRM CTM with identity reset on return or parallel
  software LUTs. Ambient XYZ used sensor 6. The clock icon ticked at 1 Hz and
  shape changes cleared display caches, preserving Ultra layout.
- Changes covered Siri multipath TCP, Wi-Fi power validation, CNAME draining,
  unreachable IPv6, `en0` proxy and DNS forwarding. Compatibility work included
  nine-axis motion, mixed-core instruction support, thread-local reads, Mach port
  limits, fault handlers, memory remapping, execution checks, file and endpoint
  reporting, device identities, camera geometry, app cryptexes and on-demand services.
- Gunyah reused installed system files, fetched the kernel inputs separately and
  supported 27.3 by default, 27.2.1 and 27.0.1. Setup fixed `v54ap.im4p`, linking
  and stale locks. Reset retained the image. A PC completed setup with real 27.3
  and stand-in 27.2.1 images. No guest phone boot followed.
- [#419](https://github.com/akshaynexus/OneiOS/pull/419) corrected a 32-bit overflow limiting S26 Ultra to 160 MHz
  and 10 FPS. [ymgpwcca's #366](https://github.com/akshaynexus/OneiOS/pull/366) added 4000 × 3000 rear stills
  at 0.6×, 1×, 2×, 3×, 5× and 10×. Earlier photos left 10×, dim 5× and video
  sound unverified.
- Disabling cellular stopped CommCenter loops. Panel wake used a monotonic
  deadline. AirDrop queued a full sequence to avoid a 50 ms delay. OneOS added
  report progress, up to 30 comments, optional automatic failure reports with
  identity fields removed, private redacted logs and storage for all engines.

[Validation and unresolved reports](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/release-history.md?plain=1#L567-L614) distinguish host checks
from contributor photos. S24 Ultra sharing, the S23 logo stall and the S25 Ultra
Gunyah black screen remained open at release.

## v0.1.100

[Release](https://github.com/akshaynexus/OneiOS/releases/tag/v0.1.100) · [Kit](https://github.com/akshaynexus/OneiOS/releases/tag/sapd-kit-0.1.100) ·
[Source `afea0bf0`](https://github.com/akshaynexus/OneiOS/commit/afea0bf0) · 19 Dec 2026 ·
[OneOS `721bd323`](https://github.com/akshaynexus/OneOS/commit/721bd323)

**v0.1.97–100** each needed the corresponding APK and runtime. The maintainers
recorded host checks only. Earlier device evidence is identified separately.

- v0.1.99 had left S24 Ultra recording broken. [`1c948918`](https://github.com/akshaynexus/OneiOS/commit/1c948918)
  accepted the microphone source list and acknowledged changes. The inferred
  cause still needed a phone test. App-termination diagnostics covered the
  unresolved share sheet. AirDrop reception and S23 startup also remained open.
- [Fold5 #416](https://github.com/akshaynexus/OneiOS/issues/416) gained normal audio fallback, camera-helper torch
  control and a rear camera path without RAW. Hung RAW startup disabled RAW for
  the session across devices.
- [`798249a5`](https://github.com/akshaynexus/OneiOS/commit/798249a5) showed download progress, preventing false
  root timeouts. Retry completed an incomplete Gunyah guest or reused a ready one,
  preserving its data disk. Hosted S23 adopted S24 Ultra heat limits from
  [julfy-0's #402](https://github.com/akshaynexus/OneiOS/pull/402), retaining the 55 °C return and 60% ceiling.
  [Full record](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/release-history.md?plain=1#L615-L644).

## v0.1.99

[Release](https://github.com/akshaynexus/OneiOS/releases/tag/v0.1.99) · [Kit](https://github.com/akshaynexus/OneiOS/releases/tag/sapd-kit-0.1.99) ·
[Source `7701ca8a`](https://github.com/akshaynexus/OneiOS/commit/7701ca8a) · 19 Dec 2026

- [`2bcd9dc1`](https://github.com/akshaynexus/OneiOS/commit/2bcd9dc1) restored microphone volume range, dictation
  and Siri services. Local AI models still required a Neural Engine. See
  [v0.1.100](#v01100) for the second audio fix.
- [`3a580453`](https://github.com/akshaynexus/OneiOS/commit/3a580453) reverted the v0.1.97 stack limit and allowed
  one restart of `backboardd` stalled before HID. The S23 cause remained uncertain.
  The recorded fallback through v0.1.101 was v0.1.96.
- On hosted S23 only, [julfy-0](https://github.com/akshaynexus/OneiOS/pull/402) measured **about 1.5 to 20 FPS**
  with cluster fallback when a single core was unavailable. The host-tested merge
  also unmapped reused GPU addresses and reduced idle jobs while keeping Siri.
- [OneOS `a6e537ed`](https://github.com/akshaynexus/OneOS/commit/a6e537ed) offered 27.3 for new installs through
  27.2.1 and an iKernel update. Existing installations stayed put. Users could
  remove the old copy. Only S24 Ultra had booted 27.3. The [Gunyah guest](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/release-history.md?plain=1#L645-L671)
  still used a separate 27.0.1 system.

## v0.1.98

[Release](https://github.com/akshaynexus/OneiOS/releases/tag/v0.1.98) · [Kit](https://github.com/akshaynexus/OneiOS/releases/tag/sapd-kit-0.1.98) ·
[Source `126aac51`](https://github.com/akshaynexus/OneiOS/commit/126aac51) · 19 Dec 2026 ·
[OneOS `2409eb9d`](https://github.com/akshaynexus/OneOS/commit/2409eb9d)

An S23 reportedly stalled at the Apple logo. No log established whether [#394](https://github.com/akshaynexus/OneiOS/pull/394)
caused it. The release retained those changes. See [v0.1.99](#v0199).

Gunyah became an alpha choice with `/dev/gunyah` and a one-time warning. Only
S25 SM-S931B had earlier testing and automatic selection. Host modules covered
GKI 6.1, 6.6 and 6.12. [Preflight](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/release-history.md?plain=1#L672-L688) rejected other kernels,
missing battery readings and locked Samsung SM8650 firmware before download or
takeover. An earlier attempt had reset an S24 Ultra. A failed or resetting start
on other untested hardware disabled Gunyah there until a firmware update. Thermal
caps followed local CPU clusters. Preflight itself had host coverage only.

## v0.1.97

[Release](https://github.com/akshaynexus/OneiOS/releases/tag/v0.1.97) · [Kit](https://github.com/akshaynexus/OneiOS/releases/tag/sapd-kit-0.1.97) ·
[Source `8552caea`](https://github.com/akshaynexus/OneiOS/commit/8552caea) · 19 Dec 2026 ·
[OneOS `e974cd86`](https://github.com/akshaynexus/OneOS/commit/e974cd86)

The optional [Gunyah setup kit](gunyah.md#on-phone-setup-with-the-guest-kit)
provided verified source-built EFI loaders and a 24A446 native XNU seed. The
phone fetched its own Apple inputs and staged `/data/local/tmp/oneos-ios` only
after assembly. [#396](https://github.com/akshaynexus/OneiOS/issues/396) added `panel-rotate=270` to Fold5 inner
display rendering, leaving portrait and cover panels alone. Linux kernel builds
replaced overlayfs shims with a read-only bubblewrap bind of a symlink tree.

[Host tests](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/release-history.md?plain=1#L689-L708) covered kit build, packaging, preparation and rotation.
The Fold5 A/B and phone setup were unverified.

## v0.1.96

[Release](https://github.com/akshaynexus/OneiOS/releases/tag/v0.1.96) · [Kit](https://github.com/akshaynexus/OneiOS/releases/tag/sapd-kit-0.1.96) ·
[Source `dbc9655b`](https://github.com/akshaynexus/OneiOS/commit/dbc9655b) · 18 Dec 2026

[OneOS 0.5.197 (326)](https://github.com/akshaynexus/OneOS/commit/4fe0b42d) waited for the base S25 device node,
runtime and separate locally built guest before automatically selecting Gunyah.
Otherwise the configured engine stayed active. Explicit selection stopped early
on missing files. A first boot could create `data.img`. An invalid existing disk
required a verified backup.

[APK checks](https://github.com/akshaynexus/OneiOS/commit/2a2c220b) ran in parallel with ordered diagnostics.
The APK build overlapped one shared host CLI build. The Android CLI stayed
separate. The release reused v0.1.95's Gunyah host and 24A446/24B156 pins.
**No automated suite or phone boot** ran for [this release](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/release-history.md?plain=1#L709-L733).

## v0.1.95

[Release](https://github.com/akshaynexus/OneiOS/releases/tag/v0.1.95) · [Kit](https://github.com/akshaynexus/OneiOS/releases/tag/sapd-kit-0.1.95) ·
[Source `df138fe2`](https://github.com/akshaynexus/OneiOS/commit/df138fe2) · 18 Dec 2026

[OneOS 0.5.196 (325)](https://github.com/akshaynexus/OneOS/commit/73fcc6b9) and [#393](https://github.com/akshaynexus/OneiOS/pull/393) offered
takeover with a warning on untested models. Older runtimes reporting `takeover=no`
still blocked it. Fold5 retried occupied GPU mappings. A55 recovered from the
v0.1.94 signal 6 abort before its Xclipse 530 test.

[#385](https://github.com/akshaynexus/OneiOS/pull/385) and [#392](https://github.com/akshaynexus/OneiOS/pull/392) integrated the Gunyah launcher,
scripts, crosvm, EDK2, GKI 6.6 modules and hugepage support. The guest, loaders,
native kernel with data disk support and firmware inputs still required local
assembly. Hosted pins stayed at v0.1.94.

[Cris's earlier SM-S931B test](https://github.com/akshaynexus/OneiOS/blob/v0.1.95/docs/s25.md) reached 27.0.1
Home at 120 Hz and returned to One UI, with some blur and animation stutter.
[The release](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/release-history.md?plain=1#L734-L762) had host coverage for integration and GPU changes.
It skipped standalone and Gradle test lanes. No release boot confirmed other models.

## v0.1.94

[Release](https://github.com/akshaynexus/OneiOS/releases/tag/v0.1.94) · [Kit](https://github.com/akshaynexus/OneiOS/releases/tag/sapd-kit-0.1.94) ·
[Source `b0a58474`](https://github.com/akshaynexus/OneiOS/commit/b0a58474) · 18 Dec 2026

[OneOS 0.5.194 (323)](https://github.com/akshaynexus/OneOS/commit/a22cd1d6) paired with the runtime for the
[new upgrade checks](release-package.md#upgrade-a-native-installation-to-ios-273).
[At release](https://github.com/akshaynexus/OneiOS/pull/386) the Store offered signed-out browsing only. Account
verification, purchases, downloads and protected playback remained unsupported.

- [#356](https://github.com/akshaynexus/OneiOS/pull/356) and [#355](https://github.com/akshaynexus/OneiOS/pull/355) checked space for rollback
  before downloading and retained hard links. Older Android shells gained progress.
  Reports distinguished copy and rollback failures. [OneOS #31](https://github.com/akshaynexus/OneOS/pull/31)
  flagged Apple ID and FairPlay issues before preview while keeping the draft.
- Only base S25 defaulted to Gunyah with a separate launcher. S25 Ultra retained
  Wi-Fi routing alongside cellular. S26 Ultra adjusted edge swipes, defaulted stills
  to processed YUV and preserved pen hover and button ordering. A55 tried Xclipse
  530 with 2D fallback. See [v0.1.95](#v0195) for its check regression.
- Speaker handoff checked Android media steps and route restoration. Failed
  Bluetooth resets retained links and scans. WPA2/3 reporting, socket readiness
  and SAPD discovery without content length changed. CI verified reused artifacts.

[Earlier S26 Ultra tests](https://github.com/akshaynexus/OneiOS/blob/v0.1.94/docs/s26.md) covered pen hover,
initial gestures and JPEGs on five camera routes. Final edge calibration and
telephoto quality remained open. Cris's earlier S25 results used the fork launcher.
[Host results](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/release-history.md?plain=1#L763-L796) covered speaker mocks, Bluetooth and standalone
Gunyah. No S24 Ultra release boot or A55 graphics confirmation was recorded.

[Runtime changes since v0.1.93](https://github.com/akshaynexus/OneiOS/compare/v0.1.93...v0.1.94) ·
[OneOS changes](https://github.com/akshaynexus/OneOS/compare/fa6445de...a22cd1d6)

## v0.1.93

[Release](https://github.com/akshaynexus/OneiOS/releases/tag/v0.1.93) · [Kit](https://github.com/akshaynexus/OneiOS/releases/tag/sapd-kit-0.1.93) ·
[Source `7a16b4bb`](https://github.com/akshaynexus/OneiOS/commit/7a16b4bb) · 16 Dec 2026

[OneOS `fa6445de`](https://github.com/akshaynexus/OneOS/commit/fa6445de) added progress and first-boot guidance
for the [native 24B156 to 24C69 upgrade](release-package.md#upgrade-a-native-installation-to-ios-273).
The [runtime](https://github.com/akshaynexus/OneiOS/commit/3aa71297) and [migration checks](https://github.com/akshaynexus/OneiOS/commit/159b3239)
kept the old installation and blocked selection if either Data copy differed.
The [original host checks](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/release-package.md?plain=1#L46-L66) built the APK and arm64 tool,
rejected a mismatched device tree and caught low space before download.
The full OneOS upgrade still needed a phone test.

## v0.1.92

[15 December 2026, `07760262`](https://github.com/akshaynexus/OneiOS/commit/07760262) ·
[OneOS 0.5.183 (312)](https://github.com/akshaynexus/OneOS/commit/8dad4d68) · [Kit](https://github.com/akshaynexus/OneiOS/releases/tag/sapd-kit-0.1.92)

The [published runtime and Android tool](https://github.com/akshaynexus/OneiOS/releases/tag/v0.1.92) passed
[upload digest checks](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/release-history.md?plain=1#L1116). Install the APK first, then the runtime
in One UI. Existing image, data and configuration stayed valid. OneOS could
prompt for guest preparation.

- The [Turnip cache](https://github.com/akshaynexus/OneiOS/commit/811498c0) survived sessions. BackBoard bounded
  pending swaps. Ordering Reims window reads behind GPU writers gave inconsistent
  gains alone. Empty IOSurface transactions, allocation-free pressure checks,
  idle GPU reclaim and planar formats addressed [#319](https://github.com/akshaynexus/OneiOS/issues/319).
- [#322](https://github.com/akshaynexus/OneiOS/pull/322) restored SM8850 modesetting with an active CRTC.
  [#321](https://github.com/akshaynexus/OneiOS/pull/321) kept the latest session selected when the preview lacked
  an engine. The full log supplied it during attestation. Retained runs used
  recorded versions when available. The selection change had JVM coverage only.
- Transition benchmarks covered rapid launches, Home and Control Center. The
  builder replayed individual patches. [Pruning](https://github.com/akshaynexus/OneiOS/commit/8025167f) previewed
  24B156 backups and identical image copies. Removal required named items.
  **Removing `kernel.prev` discarded the kernel fallback.**

**Published build on S24 Ultra SM-S928B, 24B156.** The [phone log](gpu.md#s24-ultra-release-check-on-15-december-2026)
confirmed app code 312, PSI reclaim, native SAPD image add-on, first flip and Home.
Two Control Center cycles averaged **100 KMS commits/s opening and 95 closing**.
Case and SoC peaked at **35.7 °C and 95.4 °C**. One UI returned in place with
SELinux enforcing. Login, downloads and sustained 120 FPS remained unverified.

[Kit refresh](https://github.com/akshaynexus/OneiOS/commit/043e087b) and [layout-tolerant evidence checks](https://github.com/akshaynexus/OneiOS/commit/b8f7f9da)
were tested against that installation or its logs **after tagging**.
The [original record](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/release-package.md?plain=1#L68-L111)
left [S25 Ultra Settings](https://github.com/akshaynexus/OneiOS/issues/324) and
[S24 Ultra sound and wallpaper](https://github.com/akshaynexus/OneiOS/issues/325) open. GPU pressure alone did
not establish a cause for audio problems or a reboot.

## v0.1.91

[Release](https://github.com/akshaynexus/OneiOS/releases/tag/v0.1.91) · [Kit](https://github.com/akshaynexus/OneiOS/releases/tag/sapd-kit-0.1.91) ·
[Source `f91b7737`](https://github.com/akshaynexus/OneiOS/commit/f91b7737) · 15 Dec 2026

[OneOS 0.5.182 (311)](https://github.com/akshaynexus/OneOS/commit/ed15409e) added troubleshooting. The
runtime limited optional Turnip shader expansion and checked Reims memory before
speculative rendering, reclaiming unused pages during compilation. Native boosts released CPU and GPU minimums at critical heat.
GPU activity alone could no longer extend them indefinitely. Clock maxima and
compiler worker counts stayed unchanged.

[Three graphics binaries](port-handoff/s26-compile.md) ran on a development S24
Ultra runtime and returned to One UI. [Power handling](port-handoff/ikernel-power.md)
had host tests only. The [full release](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/release-package.md?plain=1#L113-L131)
and [S25 Ultra under pressure](https://github.com/akshaynexus/OneiOS/issues/314) still needed phone tests.

## v0.1.90

[Release](https://github.com/akshaynexus/OneiOS/releases/tag/v0.1.90) · [Kit](https://github.com/akshaynexus/OneiOS/releases/tag/sapd-kit-0.1.90) ·
[Source `94c54d0d`](https://github.com/akshaynexus/OneiOS/commit/94c54d0d) · 15 Dec 2026

[OneOS 0.5.181 (310)](https://github.com/akshaynexus/OneOS/commit/9f6ab699) added a live switch log and
filtered sharing of the current attempt. The full log could contain older sessions.
Status checks waited for preparation. The editor checked incomplete values against
catalogs back to v0.1.88. CLI repair kept a backup ([OneOS #26](https://github.com/akshaynexus/OneOS/pull/26),
[#313](https://github.com/akshaynexus/OneiOS/pull/313)).

The runtime repaired missing `launchd` on standard 24B156 roots, reported
shared Data storage and selected the base S25 rear torch.
Release validation required the switch script, Android tool, V54 profile, five
core guest files, native binaries and Reims. OneOS refreshed helpers on existing
and new roots. SAPD remained separate.

[Host and log checks](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/release-package.md?plain=1#L133-L165) covered
APK content, signing, repair and [GPU reconnect](port-handoff/gpu-host-reconnect.md). [S25 Ultra #299](https://github.com/akshaynexus/OneiOS/issues/299)
was reproduced at the filesystem boundary. [Development S24 Ultra measurements](port-handoff/s26-compile.md)
never crossed the pressure threshold. The phone UI remained unchecked.

## Android compatibility in 0.1.124

[`ed2ffbab`](https://github.com/akshaynexus/OneOS/commit/ed2ffbab) let the runtime assess Turnip on Snapdragon
[S22 SCG13 and SM-S9010](s22.md#galaxy-s22-vulkan-checks) advertising Vulkan 1.1.
Host tests covered both. The SCG13 log confirmed Turnip rendering.

[`e688b1ff`](https://github.com/akshaynexus/OneOS/commit/e688b1ff) and the automatic profile identified the reported
[Galaxy A07](https://github.com/akshaynexus/OneiOS/issues/620) and [A24](https://github.com/akshaynexus/OneiOS/issues/640) before setup. OneOS
showed **GPU not supported** and suppressed queued and new unsupported reports.
[Host coverage only](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/release-history.md?plain=1#L797-L808).

## Device changes in 0.1.125

Named [SCG13](https://github.com/akshaynexus/OneiOS/issues/652) and [REDMAGIC 11 Pro+](https://github.com/akshaynexus/OneiOS/issues/642)
profiles retained iKernel and hardware Metal checks for 24C69 and 24B156.
REDMAGIC used shared speaker playback and Android call mode without Samsung
parameters. Older same-SIM replies no longer overrode newer audio routing.
[S26 Ultra SM-S948B](https://github.com/akshaynexus/OneiOS/issues/650) began limiting takeover CPU clocks at
42 °C on Samsung's case sensor. [Original profiles](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/release-history.md?plain=1#L809-L820).

## Unreleased native runtime

These records describe development builds **at the time of testing**. Some changes
later shipped. Use the versioned entries for release status.

### Compatibility and installation

- [iDroid `ab9709aa`](https://github.com/tiann/iDroid/commit/ab9709aa20dbaf95ee869b212f636d0078855cc0)
  supplied [eight fixes](port-handoff/idroid-ab9709aa.md) for
  signals, infinity limits, null paths, file locks, timeouts, task ports, socket
  errors and memory alignment. Presenting at writer submission stayed opt-in on
  S24 Ultra. The [`60710777` sync](#v01101) retained 16-bit PCM. Both passes had
  host tests only.
- [v0.1.95's host fixes](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/release-history.md?plain=1#L821-L872) guarded empty `gpuctl` arguments before
  the A55 heap test. Fold5 retried occupied KGSL ranges on `ENOMEM` and `EEXIST`
  after flushing contexts, with four short waits. Takeover on untested hosts
  reported `takeover=untested`. Older `takeover=no` answers still blocked it.
- [`eb4ddc12`](https://github.com/akshaynexus/OneiOS/commit/eb4ddc12) installed the signed companion separately
  from OneOS and SAPD. New packages required its binary, plist, both icons,
  Ultra helper and 27.3 profile. Older kits remained readable. Host-tested only.
- [Storage v3](native-storage.md#native-iphone-storage-reporting) separated
  auxiliary volumes. Paired updates to `bin/ikernel` and `bin/oneios-tool`
  supported automatic or custom totals, disk reporting and read-only directory
  sizes on copy-backed 24B156 roots without rebuilding the image.

### S24 Ultra service migration and 27.3 upgrade

On SM-S928B, **v22–v27 refer to firmware preparation revisions**. These
[24B156 checks](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/release-history.md?plain=1#L873-L908) kept automatic update preferences, restored
on-demand `dmd` and update services, retained stock Store and Music wakeups and
reverted native H2 policy after immediate exits. Host and Android tools gained
keyboard preflight and hidden terminal input.

| Revision | Device evidence |
| --- | --- |
| v22 | Account sheet opened and keyboard preflight passed. |
| v24 | Service migration and executable UUIDs verified. Software Update reported 21.39 GB free. |
| v25 | Owner confirmed the passcode prompt disappeared. Screen Time reached `dmd`. Storage reported 48.76 GB total and nonzero app sizes. |
| v26 | Owner confirmed catalog loading. SAPD logged eight successes. |
| v27 | Software Update downloaded 27.3. Preparation failed on `EmbeddedDeviceTypeRoot`. |

[`79709311`](https://github.com/akshaynexus/OneiOS/commit/79709311) resolved the boot disk in under 1 ms.
Media scanning then failed.
[APFS metadata](https://github.com/akshaynexus/OneiOS/commit/8cb35f17) passed a generated registry test. The
phone found Preboot and created update directories before misclassifying `source/`
as a symlink. [Directory lookup](https://github.com/akshaynexus/OneiOS/commit/d403a1c3) then reached `pre.bom`,
where the stock delta needed the original system. Preserving System `/.file`
had host coverage only. **Settings OTA remained incomplete.**

A [separate 24C69 installation](build/v54.md#stage-a-native-273-upgrade)
with copied Data booted after [`a6d448a8`](https://github.com/akshaynexus/OneiOS/commit/a6d448a8) decoded the
larger framebuffer swap record. Hosted XNU stayed on 24B156. [Verified cleanup](https://github.com/akshaynexus/OneiOS/commit/b2a628d7)
recovered 2.48 GB on the phone. Account verification and protected playback
remained unverified.

### S24 Ultra graphics and radio

- [Swap pacing](gpu-measurements.md#s24-ultra-swap-pacing) and texture checks
  raised Hello animation flips from **71 to 770 across four 10-second windows**.
  The owner still saw Setup Assistant lag. Packed wallpaper, sampler arithmetic
  and worker waits changed. The Lock Screen reached 120 Hz after setup. Settings
  and app transitions still missed frames after RunningBoard stopped reporting
  zero memory.
- The [Ultra helper](../userland/ultra-island/README.md#home-screen-grid) restored
  a 105 px margin on the compact root grid only. Existing Island settings survived.
  `ikernel-home-grid=0` restored stock layout. A Settings screenshot verified
  takeover and display checks without changing session thermal controls.
- [Mav25 Preboot](cellular.md#native-preboot-across-ios-27-updates) on 24C69
  restored both QMUX channels. CommCenter passed firmware health. Both slots
  reported no SIM, leaving registration, calls and data unverified.
- [iDroid `a4b53295`](https://github.com/akshaynexus/OneiOS/commit/7f200921) passed two 148-patch replays and
  built on Linux. A 24C69 phone boot passed the modem check but showed a 148 ms
  return gap on the second Settings run. [`c554e1d0`](https://github.com/tiann/iDroid/commit/c554e1d05e7e70794c91dd455c6fee82175e46c1)
  passed two 149-patch replays with [PanVK fallback](https://github.com/tiann/iDroid/pull/2483)
  on two Mali drivers. That revision had host coverage only. [Patch provenance](port-handoff/gpu-patches.md)
  records the [ordered series](https://github.com/tiann/iDroid/pull/2130) for the
  [Reims and Metal2Vulkan update](https://github.com/tiann/iDroid/pull/2242) and separate Android commits.

### Backports and test boundaries

The [Android GPU host](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/release-history.md?plain=1#L909-L979) added peer disconnects, heap texture queries
and a Vulkan adapter. Backups included the compiler, hooks, shim, driver, notices
and guest metadata. The packaged kernel and GPU host remained Rust.

- On [24B156](port-handoff/gpu-patches.md#s24-ultra-validation), a missing Reims
  batch command had aborted camera shader warmup. After the Rust host accepted
  48-byte buffer creates, the phone completed two Control Center cycles and
  **3,099 GPU presents**. A texture-format refusal remained. The C++ host and
  recorder only built on the host.
- [Semaphore and Mach lifetime checks](port-handoff/idroid-c5efe1f5.md#phone-verification)
  used a new Rust kernel, updated camera and audio helpers and the installed GPU.
  The reference kernel and rebuilt graphics stack had host builds only.
- The [second pass](port-handoff/idroid-next.md) covered queues, handoff, memory,
  sockets, workgroups, process exit, IOSurface and GPU transport. Five failures
  reproduced on SM-S928B passed after replacing only iKernel and `xnuhost`.
  Four [xtool Metal tests](gpu-native.md#native-guest-graphics-backports)
  embedded shader source and signed on Linux. They did not run on a phone.

## Unreleased reporting changes

[OneOS `2f859b5b`](https://github.com/akshaynexus/OneOS/commit/2f859b5b) streamed verified private ZIP uploads.
Local exports had no default cap. Tracker limits were 100 MB compressed and
256 MiB expanded. [`ad1be88a`](https://github.com/akshaynexus/OneOS/commit/ad1be88a) added a 180 s read timeout
and allowed notes without logs if an older runtime refused the file.
[#276](https://github.com/akshaynexus/OneiOS/pull/276) trimmed sensor padding and removed NULs before redaction.

[Tracker `3d86c8a`](https://github.com/akshaynexus/iOSOnAnd/commit/3d86c8a)
showed admins up to 300 samples per opted-in series and a fault breakdown. Public
results stayed aggregate. [Android, Rust and local API checks](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/release-history.md?plain=1#L980-L991)
ran on hosts only. No phone boot or device upload was tested.

The [archived release checks](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/release-history.md?plain=1#L993-L1030) describe a five-file comparison.
Use the [current add-on rules](release-package.md#check-a-runtime-stage) and
[kit contents](release-package.md#the-sapd-kit) for new builds.

## v0.1.73 build (2026-12-11, published)

[Runtime v0.1.73](https://github.com/akshaynexus/OneiOS/releases/tag/v0.1.73) ·
[OneOS 0.5.152 (281)](https://github.com/akshaynexus/OneOS/commit/743a2c1a) · [Kit](https://github.com/akshaynexus/OneiOS/releases/tag/sapd-kit-0.1.73)

The app pin superseded the published 0.5.150 APK without another version bump.
The archive switched the default kernel and guest to **24B156**. 24A446 moved
into subdirectories and still supplied 20F66's kernel and pairing data. Both
layouts required current `0118` and `0124` records and matching Apple ID,
activation, location and FairPlay libraries. Packaging proved neither sign-in
nor protected playback.

[#227](https://github.com/akshaynexus/OneiOS/pull/227) skipped unchanged frames and copied damaged tiles.
Host tests lengthened audio warmup after [#226](https://github.com/akshaynexus/OneiOS/pull/226) and used fixed
pixel chunks. Tools passed along with 224 runtime, 42 package, 37 kernel and
three release checks. The [original record](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/release-history.md?plain=1#L1031-L1058) documents the
owner's 11 December waiver for this layout change. **No A/B boot was run.**

## Released

These earlier records are selective. Missing rows do not imply missing releases.
The first four recorded packages had no kernel and required OneOS 0.4.74.
From v0.1.12 the records identify APKs alongside runtimes and Android tools.
The linked original rows preserve archive sizes, SHA-256 values and upload checks.
Only an explicit run of the tagged package counts as a release boot.

### 10–15 November 2026

| Tag | Date | Commit | Runtime |
| --- | --- | --- | --- |
| [v0.1.0](https://github.com/akshaynexus/OneiOS/releases/tag/v0.1.0) | 10 Nov | `ba306c5` | 13 files, 502,337 bytes. First hardware checks. |
| [v0.1.7](https://github.com/akshaynexus/OneiOS/releases/tag/v0.1.7) | 12 Nov | `8067cea` | 17 files, 745,405 bytes. First staged release. |
| [v0.1.8](https://github.com/akshaynexus/OneiOS/releases/tag/v0.1.8) | 12 Nov | `ea06d46` | 17 files, 745,567 bytes. Real `xnuhost`. |
| [v0.1.9](https://github.com/akshaynexus/OneiOS/releases/tag/v0.1.9) | 15 Nov | `8644ae9` | 17 files, 805,244 bytes. `hw-backend=samsung\|treble`. |

- **v0.1.0** bundled `xnuhost`, audio, network, camera and display helpers and
  five checks for OneOS 0.4.75. It had no device run. v0.1.1–6 shipped while
  phone work used development builds.
- **v0.1.7** deferred unmaps, added automatic RAM sizing, kept display sockets
  through transient send errors and added thermal, battery and Wi-Fi checks.
  Mac passed 19 package and five kernel tests. [Run 43269875806](https://github.com/akshaynexus/OneiOS/actions/runs/43269875806)
  verified host and drm2kgsl checks. The downloaded asset and every staged file
  matched on the phone. No boot followed. [Run 43277047626](https://github.com/akshaynexus/OneiOS/actions/runs/43277047626)
  covers **v0.1.8**.
- **v0.1.9** incorporated #26–42, locking RAM by default and adding hosted CLPC,
  GPU deadlines and priorities, reduced host overhead, Wi-Fi scan reuse and
  `pen=auto`. Mac ELF, package and 5/5 kernel checks passed. [Run 43703261330](https://github.com/akshaynexus/OneiOS/actions/runs/43703261330)
  and [archive checks](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/release-history.md?plain=1#L1063-L1066) passed. No staging or boot was recorded.

### 21–23 November 2026

| Tag | Date | Commit | OneOS (code) and app revision |
| --- | --- | --- | --- |
| [v0.1.12](https://github.com/akshaynexus/OneiOS/releases/tag/v0.1.12) | 21 Nov | `9288628` | 0.5.46 (175), upstream 0.5.31 merged |
| [v0.1.13](https://github.com/akshaynexus/OneiOS/releases/tag/v0.1.13) | 21 Nov | `c92c087` | 0.5.47 (176), `7e34fa4` |
| [v0.1.14](https://github.com/akshaynexus/OneiOS/releases/tag/v0.1.14) | 22 Nov | `7e4a41b` | 0.5.49 (178), `5ffc71c` |
| [v0.1.15](https://github.com/akshaynexus/OneiOS/releases/tag/v0.1.15) | 22 Nov | `7409ab6` | 0.5.50 (179), `bc837b4` |
| [v0.1.17](https://github.com/akshaynexus/OneiOS/releases/tag/v0.1.17) | 23 Nov | `d51efaf` | 0.5.78 (207), `4416d6f` |
| [v0.1.18](https://github.com/akshaynexus/OneiOS/releases/tag/v0.1.18) | 23 Nov | `973e8f7` | 0.5.78 (207), `4416d6f` |
| [v0.1.19](https://github.com/akshaynexus/OneiOS/releases/tag/v0.1.19) | 23 Nov | `f293cd5` | 0.5.80 (209), `6e3e387` |
| [v0.1.20](https://github.com/akshaynexus/OneiOS/releases/tag/v0.1.20) | 23 Nov | `410a6dc` | 0.5.82 (211), `47c5804` |

**v0.1.12–15** used hosted XNU 12377.121.6 for 24A446, build `703a6b34e73f`,
with original crypto and no source corecrypto. [Runs and asset checks](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/release-history.md?plain=1#L1067-L1070)
cover 26 files per runtime. The kernel reached SpringBoard on a PC. None of
these releases had a phone boot.

- **v0.1.12** first shipped the kernel and iPhone18,2 profile. The Android CLI
  could fetch, decode and prelink. OneOS carried the pairing files for kernelcache
  `349c4692…`. Device tables, GPU work, bridge, Wi-Fi, Bluetooth and haptics options
  joined opt-in patch `0068`.
- **v0.1.13** added complete on-phone image creation, from Apple's download to
  APFS copy, Rust tweaks, seed pack, prelink and file lists. Rust replaced the
  remaining OneiOS Python steps. The tool read Git-counted app versions and fixed
  `serve` request IDs.
- **v0.1.14** first published locally in 260 s. CI detected the existing release
  and only built and tested. Pairing format 2 signed fixtures alone. **OneOS
  0.5.49 introduced the shared debug signer `8b3be966…`. Earlier APKs required
  one uninstall.** See [signing compatibility](release-local.md#the-debug-key).
- **v0.1.15** installed over 0.5.49 and kept the runtime code and CLI bytes.
  Status checked file identities while switching still checked hashes. Timed
  steps, Stop, a 20 s root timeout and live hardware output replaced the stuck
  Checking screen. A hangup aborted the first attempt before publication.

**v0.1.17–20** have [separate build and phone evidence](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/release-history.md?plain=1#L1071-L1074).

- **v0.1.17** first shipped the [Rust runtime](https://github.com/akshaynexus/OneiOS/pull/76). A phone boot on
  `00c174d` with the same runtime code and v0.1.16 kernel returned cleanly.
  The tagged package stayed unstaged. [#74](https://github.com/akshaynexus/OneiOS/issues/74) extended the S928B
  path to all S24 Ultra model numbers, including SM-S928W.
- **v0.1.18** shipped kernel `c889b14b24f3` through patch `0092`, including
  `OneiOSAP` for sound, volume and haptics, scheduler completion, boot add-ons
  and job selection. The kernel booted at 13:45. The package itself was unstaged.
  drm2kgsl `0009` handled ID zero in wallpaper requests. The camera fix
  `a5c244d` still required a separate add-on. Two simultaneous builds verified
  the runtime race fix.
- **v0.1.19** addressed a 60 s switch timeout. On v0.1.18 at 18:19, 1,522
  watchdog descriptors took 48 s. [The app change](https://github.com/akshaynexus/OneOS/commit/6437eef) listed
  descriptors once per process. A manually staged script booted at 18:24.
  `versions:` now identified runtime, Git, kernel, collection, image and APK
  at start and stop. The release itself had no phone boot.
- **v0.1.20** packaged the [A56 20F66 profile](a56.md) and verified compressed
  APFS contents. The kernel retained `c889b14b24f3`, excluding RSSI patch `0093`.
  drm2kgsl `0010` handled 65,532 entries. Wi-Fi gained joined scans and 60 s
  traffic reports. RAM sizing included iOS tasks. Empty logs, fatal signals,
  PID zero and exit reporting changed. Fixes `3e2ee15` and `410a6dc` cleared
  two SIGINT failures in the APK lane and a reused Gradle daemon. The phone
  path was untested and A56 touch was expected to fail.

### 24 November 2026

| Tag | Commit | OneOS and app revision | 24A446 kernel ID suffix |
| --- | --- | --- | --- |
| [v0.1.21](https://github.com/akshaynexus/OneiOS/releases/tag/v0.1.21) | `943ed26` | 0.5.88 (217), `85322d8` | `c889b14b24f3` |
| [v0.1.22](https://github.com/akshaynexus/OneiOS/releases/tag/v0.1.22) | `a7d059e` | 0.5.88 (217), `85322d8` | `7d540ae9e518` |
| [v0.1.23](https://github.com/akshaynexus/OneiOS/releases/tag/v0.1.23) | `4f59927` | 0.5.89, `976b1fc` | `7d540ae9e518` |
| [v0.1.24](https://github.com/akshaynexus/OneiOS/releases/tag/v0.1.24) | `6fa0b67` | 0.5.89, `976b1fc` | `16bd44f9d737` |
| [v0.1.25](https://github.com/akshaynexus/OneiOS/releases/tag/v0.1.25) | `66c7cd9` | 0.5.89, unchanged | `181d8bf2d60a` |

[Galaxy A56 #73](https://github.com/akshaynexus/OneiOS/issues/73) drove this sequence.
[Release checks](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/release-history.md?plain=1#L1075-L1079) verified downloaded assets
and targeted changes before phone testing.
Subsequent A56 reports document the v0.1.21 and v0.1.24 failures below.

- **v0.1.21** fixed three status 70 remount failures by naming both paths and
  verifying read-only scripts. Integration options stayed behind switches.
  Patches `0093`–`0101` were absent. The third build succeeded after fixing SDK
  discovery, formatting and a one-in-three decoder test failure when all buffers
  were in use ([`bb41c75`](https://github.com/akshaynexus/OneiOS/commit/bb41c75)).
- **v0.1.22** addressed the [A56 scratch Data panic](a56.md). iOS 16.5 rejected
  `newfs_apfs -x` with exit 64. Patch `0004` retried without it. The update
  required fetching the runtime, rebuilding the kernel and activating it.
- **v0.1.23** let the manager update 20F66 using 24A446 and display the actual
  staged version. It included orumanayurpanjayat-ux's scanout row reads and
  target preflight. **No Metal plug-in** shipped pending license review.
- **v0.1.24** first shipped Adreno Metal, capture, records and notice for new
  iPhone18,2 24A446 images. A56 gained patches `0102`–`0107` for iOS 16 touch,
  Wi-Fi, LaunchServices, log shutdown and SpringBoard `EXC_GUARD`. It used
  720 × 1560 at 2× and 60 Hz, reduced idle jobs and added AIDL vibration and
  Bluetooth. No iOS 27 Xclipse path was planned. Cargo selection and split HIDL
  log lines required two retries.
- **v0.1.25** followed the v0.1.24 A56 boot. Patches `0108`–`0109` selected
  arm64 from universal binaries and addressed `webbookmarksd`. The 20F66
  CoreImage fix avoided a Bold Text crash without GL or Metal (`ios16-fixup=0`
  for rollback). iPhone X product metadata and `ONEIOS16A56` helped Bluetooth
  and About. The tool added symbol search and caller lookup.

### 25 November 2026

| Tag | Commit | OneOS (code) and app revision | Runtime files |
| --- | --- | --- | --- |
| [v0.1.26](https://github.com/akshaynexus/OneiOS/releases/tag/v0.1.26) | `d1cd8fc` | 0.5.90 (219), `99a7b0e` | 44 |
| [v0.1.27](https://github.com/akshaynexus/OneiOS/releases/tag/v0.1.27) | `a3e1231` | 0.5.90 (219), `99a7b0e` | 44 |
| [v0.1.28](https://github.com/akshaynexus/OneiOS/releases/tag/v0.1.28) | `64be7c4` | 0.5.90 (219), `99a7b0e` | 53 |
| [v0.1.29](https://github.com/akshaynexus/OneiOS/releases/tag/v0.1.29) | `236bed3` | 0.5.93 (222), `1311a47` | 54 |
| [v0.1.30](https://github.com/akshaynexus/OneiOS/releases/tag/v0.1.30) | `9a62113` | 0.5.93 (222), `1311a47` | 54 |
| [v0.1.31](https://github.com/akshaynexus/OneiOS/releases/tag/v0.1.31) | `c5bdeea` | 0.5.93 (222), `1311a47` | 54 |
| [v0.1.32](https://github.com/akshaynexus/OneiOS/releases/tag/v0.1.32) | `7f65cf0` | 0.5.93 (222), `1311a47` | 54 |
| [v0.1.33](https://github.com/akshaynexus/OneiOS/releases/tag/v0.1.33) | `d7ebe29` | 0.5.94 (223), `8545023` | 55 |
| [v0.1.34](https://github.com/akshaynexus/OneiOS/releases/tag/v0.1.34) | `7c42000` | 0.5.95 (224), `e264c75` | Unchanged code |

[Archive checks and pins](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/release-history.md?plain=1#L1080-L1088) cover the downloaded files and
kernel hashes. The historical tests lane ran on v0.1.26–28 and v0.1.34.
The owner skipped it on v0.1.29–33 after a single audio underrun at host load
24. [`3d26f15`](https://github.com/akshaynexus/OneiOS/commit/3d26f15) added a host-load check. Release records
initially lacked phone boots. Later v0.1.29 and v0.1.30 logs drove the fixes below.

- **v0.1.26** paired `5966e71ce2aa` with [A56 Metal and GL](a56-gpu.md) for
  iPhone10,3 20F66. Kernel update installed the sidecar using Mesa radeonsi,
  Jesvi-iOS and iOSPlus10 NegroniGL. The release named `d1cd8fc` but the manifest
  captured `85cb1d6` during the build. Only handoff notes differed.
- **v0.1.27** ported orumanayurpanjayat-ux's native mode and refresh ranges after
  One UI Standard held 1440 × 3120 at 60 Hz. Shader fixes `0101` and `0102` were
  opt-in. Fork CI took the upstream kernel pin.
- **v0.1.28** first included [two iOS builds](ios-27.2.1.md), adding 24B156
  `23df94f24c01` and both camera and Metal slots. Image creation matched the
  kernel, pairing and plug-ins. 24A446 stayed first. **The APK lacked the new
  selector** until v0.1.29.
- **v0.1.29** offered tested 27.0.1 first and unbooted 27.2.1 second. Kernels
  `ec527eee8e69` and `1ff040fc5c9b` stayed through v0.1.31. New defaults included
  UniXNU-sheng audio and volume, Droid-VM codec interrupts and Turnip split,
  data-driven media wakes, YumikoHayamato's S24 AHB presentation, zizhan's
  display changes, 60 Hz minimum, eight slots of headroom, ASTC except on A56,
  ios-garnet snapshot policy, 120 s compilation, Jesvi-iOS camera notifications,
  NativeMetal reflection, shader fixes and ios-redfin QRTR sensors with UniXNU-droidvm
  motion. [Original settings and source pins](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/release-history.md?plain=1#L1083).
- **v0.1.30** followed the 05:05 S24 Ultra 27.2.1 panic. v0.1.29's
  `oneios-motion=7` registered a duplicate `AppleSPUHIDDevice`. Motion was
  withdrawn temporarily while front light sensing stayed active.
- **v0.1.31** reconnected the display helper up to eight times. At 05:22
  v0.1.30 restarted seven seconds into a fresh Data seed. The helper exited
  after zero frames. Following a 10 s timeout the guest drew up to 56 FPS
  with a blank panel.
- **v0.1.32** restored motion only without AppleSPU, removed it and four dependent
  kexts from prelink roots and guarded the HID archive. Kernels changed to
  `abc62d7cd36e` and `e90fb6a59da6` through v0.1.34. The first cached release
  took 170 s, reusing v0.1.31's two Metal builds, capture and A56 plug-ins.
- **v0.1.33** took 264 s with cached plug-ins. OneOS introduced a progress
  checklist, catalog controls and editable config with line errors and restore.
  The runtime shipped 50 switches. Separately, 772 Gradle tests passed.
- **v0.1.34** retained the prepared kernel through failed activation attempts.
  Activation joined the third setup step. The open page checked for releases
  every six hours and could update the runtime, kernel and activation.

### 27 November 2026

These builds shared OneOS 0.5.97 (226, `2324b00`) and kernels `abc62d7cd36e`
and `e90fb6a59da6`. [The original records](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/release-history.md?plain=1#L1089-L1092) identify distinct
plug-in hashes. All four skipped the release tests lane.

| Tag | Commit | Runtime bytes | SM-S928B takeover |
| --- | --- | --- | --- |
| [v0.1.37](https://github.com/akshaynexus/OneiOS/releases/tag/v0.1.37) | `e16ce64` | 46,827,576 | Unbooted |
| [v0.1.38](https://github.com/akshaynexus/OneiOS/releases/tag/v0.1.38) | `686ac41` | 42,661,116 | Unbooted |
| [v0.1.39](https://github.com/akshaynexus/OneiOS/releases/tag/v0.1.39) | `6aca948` | 42,695,621 | 22:08, 9/9 with black panel |
| [v0.1.40](https://github.com/akshaynexus/OneiOS/releases/tag/v0.1.40) | `53942cc` | 42,695,546 | 22:39, 9/9 with DRM on 24B156 |

- **v0.1.37** reverted to `624bab3` after v0.1.36 refused a `BGR10_XR` blend
  and crashed `backboardd` at boot ([#81](https://github.com/akshaynexus/OneiOS/issues/81)). DRM waited for
  flip events after `EBUSY`. **v0.1.38** restored metal2vulkan-rt, mapping
  extended and padded formats to blendable storage such as `RG11B10Float`.
- **v0.1.39** retained S24 Ultra defaults. YMGPwcca contributed deferred-map
  acknowledgments and redundant flush and timer fixes. NoNameBuilder supplied
  mixer fallback, Wi-Fi start and restore, `wifi=cell`, selector handling, Treble
  case temperature, display options and S25 defaults. orumanayurpanjayat-ux
  supplied runtime add-on fallback and fixed VSync. burugou05-wq supplied
  KernelSU read-only binds and base S26 profiles. `LockKeyDelay=0` awaited
  a new kernel. The 58-member runtime had 53 switches. Mixer fallback worked
  but the config merge lost `display=drm`, timing out after 10 s.
- **v0.1.40** merged display, presentation and touch settings, passed KMS
  refresh and cleared KGSL minimum power on wake. Separately, 141 host tests
  passed. The 1440 × 3120 panel ran at 120 Hz but delivered **23–34 FPS**.
  Host CPU reached 720–757% of 800% and SoC 95 °C. HEAVY began at +63 s
  and case TRAPPING at +223 s. The image omitted automatic pen and encoder
  choices. Transitions showed a corrupted band.

### 28 November 2026

The following SM-S928B tests used 24B156 takeover. [The early runs](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/release-history.md?plain=1#L1093-L1097)
and [later measurements](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/release-history.md?plain=1#L1098-L1101) distinguish the skipped release tests
lane from targeted host tests. v0.1.44 ran all three historical lanes.

| Tag | Commit | OneOS (code) and app revision | Release observation |
| --- | --- | --- | --- |
| [v0.1.41](https://github.com/akshaynexus/OneiOS/releases/tag/v0.1.41) | `321445c` | 0.5.97 (226), `2324b00` | 01:07, kernel panic |
| [v0.1.42](https://github.com/akshaynexus/OneiOS/releases/tag/v0.1.42) | `b8a34f4` | 0.5.98 (227), `d71fb35` | 02:26, BackBoard aborts |
| [v0.1.43](https://github.com/akshaynexus/OneiOS/releases/tag/v0.1.43) | `146c080` | 0.5.98 (227), `d71fb35` | Host check, black panel reported later |
| [v0.1.44](https://github.com/akshaynexus/OneiOS/releases/tag/v0.1.44) | `dffbf62` | 0.5.99 (228), `f4d2bb7` | Component tests on phone |
| [v0.1.45](https://github.com/akshaynexus/OneiOS/releases/tag/v0.1.45) | `2326a71` | 0.5.100 (229), `d145ce4` | Host only |
| [v0.1.46](https://github.com/akshaynexus/OneiOS/releases/tag/v0.1.46) | `b639604` | 0.5.100 (229), `d145ce4` | SpringBoard and gestures |
| [v0.1.47](https://github.com/akshaynexus/OneiOS/releases/tag/v0.1.47) | `e05bb49` | 0.5.100 (229), `d145ce4` | Lock Screen, input froze |
| [v0.1.48](https://github.com/akshaynexus/OneiOS/releases/tag/v0.1.48) | `98977e9` | 0.5.100 (229), `d145ce4` | No swap timeouts |
| [v0.1.49](https://github.com/akshaynexus/OneiOS/releases/tag/v0.1.49) | `fe85b69` | 0.5.100 (229) | Booted 29 Nov |

#### Encoder, display and boot add-ons

**v0.1.41** enabled automatic pen and encoder selection, disabled
`oneios-dont-care` to preserve split-pass contents, and moved DRM copying to
a triple-buffered mailbox. The host passed 144 runtime and 188 graphics tests.
The phone published the S Pen, brought up one decoder and used three buffers.
Two seconds after first frame, VideoToolbox hit a data abort reading beyond
the 24-byte shared queue header in `IODataQueue::sendDataAvailableNotification`.

**v0.1.42** shipped patch `0110` ([`51464afb`](https://github.com/akshaynexus/OneiOS/commit/51464afb)) in
`f2fbc658e167` and `83a26f888c4f` through v0.1.46. [#86](https://github.com/akshaynexus/OneiOS/issues/86)
added matching `gpuaddon` and CDHashes for both kernels so images without
their own sidecar could receive updated plug-ins. OneOS added hourly updates,
live prelink progress, nonblocking status and shareable logs. Android tests passed.

On the phone the 9,517,872-byte add-on loaded all five files with two trusted
hashes. The 24B156 image used metal2vulkan-rt for the first time. `backboardd`
aborted three times blending `downsample_blur_vert_lph` and `alpha_threshold_lph`
into `RGB10A8_2P_XR10` (`b3a8`). `launchd` shut down at +66.8 s.

**v0.1.43** mapped `b3a8` and its sRGB counterpart to `RGBA16Float`, translated
Bfloat variants, used stored row formats and allowed single-plane views of
two-plane surfaces. Turnip a750 shim tests created 40/40 attachments and saw
zero metadata refusals across 301 formats. A later phone test found a black screen.

**v0.1.44** corrected linear texture alignment to 16 bytes, excluded render-only
depth/stencil textures from reachability and rounded host imports to 4,096-byte
pages. Those three corrections had phone evidence. The full release was unbooted.

- Linear sampler fallback and revised YCbCr and cubic capability reports addressed
  icon and BackBoard failures. Patch `0009` checked semaphores every 100 ms
  during GPU work to surface device loss. `0010` ported Adreno constants `0101`
  and `0102`. BGRA used `TU_DEBUG=sysmem,nocb` to avoid tile corruption.
- Camera exec cleared inherited realtime signal masks. Encoder warmup left
  the main open step. OneOS kept `mediametrics` running. A temporary path longer
  than 108 bytes had failed the display test. The retry passed 188 runtime,
  15 blob, two bridge and 195 host cases plus ABI, self-test and app checks.

#### XR10 and frame timing

**v0.1.45** temporarily reported no extended XR10 support after posters and
BackBoard interpreted surface bytes differently. Refresh varied from 60 Hz
for light animations to 120 Hz for touch and transitions. Changes included
YMGPwcca's retry watermark and direct copies, coalesced audio underruns, 24 MHz
guest timing, binder stubs, two-plane YCbCr, encoder barriers and [A56 add-on
ordering](https://github.com/akshaynexus/OneiOS/issues/87). Host checks passed 146 runtime, three catalog and
121 bridge tests. Scrolling, transitions and heat awaited a phone boot.

**v0.1.46** restored XR10 through GPU conversion of BGR10, BGRA10 and two-plane
RGB10A8 with sRGB variants to and from `RGBA16Float`. Metal2Vulkan advanced
494 commits from `6462199fa` to `89fb42079`. Patches `0001`–`0012` were rebased
and the build stamped `.oneios-rt-id`. OneOS addressed the kernel update loop.
After a publication API failure, the built files were published and their hashes
verified. Host results included 214/214 runtime tests, two bridge tests and Intel
Vulkan ABI checks.

[The phone boot](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/release-history.md?plain=1#L1098) used collection `0daa7ea98c78` and a 9,655,440-byte
add-on with two hashes. BackBoard and SpringBoard launched without errors or
panics. KMS at 1440 × 3120, 60–120 Hz and three buffers counted **385 flips in
10 s**, no copy waits and no flips over 34 ms. All six gestures produced frames.
HEVC Main10/P010 warmup took 311 ms with takeover binder stubs. The encoder
reported H.264, HEVC, VP9 and AV1. S Pen and haptics started. Speaker latency
was 12 ms. At 30 s CPU was 726% of 800%, SoC 95.7 °C and case 42.6 °C.

**v0.1.47** restored fixed VSync above 60 Hz, added Samsung LTPO low-frequency
drive and ordered DRM flips by generation. Patches `0011`–`0016` covered YCbCr
and XR10 views, compute storage variants, 1D targets, undefined shader values,
animation timing, camera selectors and shader priming. Both add-ons gained
camera pool protection and scaling. AWDL combined a portable C11 core, `awdl0`,
Wonder 1.5 and Bluetooth discovery.

Kernels `4110074d690d` and `f7207e93c9cf` produced `5f1f63f8…` on the phone.
The 9,694,472-byte add-on loaded with three hashes. Lock Screen showed fixed
120 Hz LTPO, `TU_DEBUG=nocb` and Wonder mask `0x7`, with no reported format,
poster or encoder failures. **Input froze.** With `complete_on_post=0` a missing
in-flight guard blocked swaps for 5 s per frame. `wifip2pd` also rejected the
VM session and lacked interface access.

**v0.1.48** corrected all three faults ([`98977e93`](https://github.com/akshaynexus/OneiOS/commit/98977e93)).
Kernels `5b102454e54b` and `d98e1d96a4a9` produced `87e39f07…`. Both this and
the previous prelink reported 666 good stubs and no failures. The same add-on
loaded at fixed 120 Hz. No panic, host error or swap timeout occurred. Wonder
reported available and `wifip2pd` accepted the interface. KMS counted **291 flips
in 10 s**, no copy waits and no flips over 50 ms.

| SM-S928B timing | v0.1.46 | v0.1.47 | v0.1.48 |
| --- | --- | --- | --- |
| Median retirement to guest flush | 100.7 ms | 8,589 ms | 3.1 ms |
| Median helper response | — | — | 2.6 ms |
| Median touch to next flush | — | — | 12.6 ms over 53 touches |

#### v0.1.49 on 29 November

Patch `0018` covered word-bound render buffers. Wonder used `wonder0`. Both
display stride and plane alignment were 64 bytes. The kernel IDs matched
v0.1.48, but the 24B156 binary changed to `37590de2…`. [The staging record](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/release-history.md?plain=1#L1101)
shows a seven-second prelink, 666 good stubs and no audit failures. Collection
`ccf43c95…` and hashes `d7fcff70…` required a manifest resync. **Status showed
ready while image verification rejected stale `kernel.kc.hashes` metadata.**

- Kernel +4.1 s, BackBoard +42.8 s, first frame +62.4 s, SpringBoard +65.1 s
  and guest ready +77.5 s. No panic, host error, jetsam kill or Android kernel
  error appeared. One `chronod` exception remained. `awdl0` reached MTU 1420,
  then rejected set 293.
- The 9,704,200-byte add-on loaded with three hashes. Fixed 120 Hz KMS logged
  41 flips, zero copy waits and no flips over 50 ms. Display properties appeared
  and prior buffer alignment, storage type and shader errors were absent. GPU
  text showed `GM` rows only. In use the phone delivered **20–23 FPS**.
- After lock, median retirement-to-flush windows were 4.2, 5.2 and 12.6 ms.
  A startup window reached 8,589.9 ms median and 20,955.9 ms maximum. Touch
  medians were 117.4, 16.8 and 25.2 ms over 12, three and 15 touches, with a
  2,446.5 ms maximum.
- Host blobs rose from one to 401 (1,772 MiB) in 2.5 minutes, then nearly leveled
  at 40/42 and 78/61 allocations/releases. None were refused. Guest free RAM
  fell from 2,844 to 1,906 MiB. The latest checkpoint was still 25 November,
  so live log extraction could not establish iOS counts. The local record
  identifies `out/session-logs/2026-11-29/`.

### 3–8 December 2026

For v0.1.50–55 the [original index](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/release-history.md?plain=1#L1119-L1124) points to the published
release notes. The following [v0.1.56–67 checks](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/release-history.md?plain=1#L1104-L1110) and
[v0.1.68 record](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/release-history.md?plain=1#L1114) cover host builds. No tag in this table had a
confirmed release boot. Individual phone results are identified below.

| Tag | Date | Commit | OneOS (code) and app revision |
| --- | --- | --- | --- |
| [v0.1.56](https://github.com/akshaynexus/OneiOS/releases/tag/v0.1.56) | 3 Dec | `fa5851b1` | 0.5.104 (233), `078f582` |
| [v0.1.62](https://github.com/akshaynexus/OneiOS/releases/tag/v0.1.62) | 7 Dec | `54394e91` | 0.5.143 (272), `56b15873` |
| [v0.1.63](https://github.com/akshaynexus/OneiOS/releases/tag/v0.1.63) | 7 Dec | `0f1341a9` | 0.5.143 (272), `56b15873` |
| [v0.1.64](https://github.com/akshaynexus/OneiOS/releases/tag/v0.1.64) | 7 Dec | `f4103ee8` | 0.5.144 (273), `f1c0f7e7` |
| [v0.1.65](https://github.com/akshaynexus/OneiOS/releases/tag/v0.1.65) | 8 Dec | `791aab2e` | Runtime only, kept 0.5.144 |
| [v0.1.66](https://github.com/akshaynexus/OneiOS/releases/tag/v0.1.66) | 8 Dec | `4d28a913` | Runtime only, kept 0.5.144 |
| [v0.1.67](https://github.com/akshaynexus/OneiOS/releases/tag/v0.1.67) | 8 Dec | `64a58970` | Runtime only, kept 0.5.144 |
| [v0.1.68](https://github.com/akshaynexus/OneiOS/releases/tag/v0.1.68) | 8 Dec | `1507a7f9` | Runtime only, kept 0.5.144 |

**v0.1.56** combined S24 Ultra batches 11 and 12. Some components had phone
boots and the newest had host checks only. Kernels stayed at `f0de0d88fa28`
and `7a5d4b40cdfd`. Fork tags had caused a 197 KB release body. The retry used
the newest origin tag. The release skipped the historical tests lane.

- Changes included dual-SSPP atomic 120 Hz KMS, three clock tiers, Turnip
  64-byte descriptor alignment, zero render-pass splits, a `WAIT_FOR_IDLE`
  revert and runtime patches `0030`–`0032`. The unbuildable A750 SYSMEM pair
  and idle cap from `180aad25` were withdrawn. Mesa retained 40 batch 9 patches.
- Other fixes covered Wonder 1.6 MCC, AWDL NAT and timing, dyld `__DATA_CONST`,
  camera error −12783, Safari low-latency decoding, AirPlay encoding and
  [quiescence on return](https://github.com/akshaynexus/OneiOS/commit/f850c2e1).

**v0.1.62** moved pairing records and switch and return scripts into the
91-member runtime. OneOS merged upstream 0.5.62. A camera lint fix cleared the
second build. Kernels `c8f4f683cafd` and `21578d7331e6` through v0.1.65 had
213 patches, zero source corecrypto symbols, 666 good stubs and no audit failures.

- S25 Ultra gained Android 17 DisplayControl fallback, Adreno 830 `ENODEV`
  handling for repeated L3 power constraints and `oneios-fault-around=8`.
  Torch recovery spanned the driver, guest capture, physical sub-cameras and
  return script. emiliauh/OneiOS contributed audio, Bluetooth and Wonder changes.
- [#135](https://github.com/akshaynexus/OneiOS/pull/135), [#136](https://github.com/akshaynexus/OneiOS/pull/136), [#137](https://github.com/akshaynexus/OneiOS/pull/137)
  and `01d2e69d` added account, activation and location libraries, device identity,
  AKS selectors and Data VFS protection. Container patch `0129` stayed opt-in.

**v0.1.63** set base S26 (`m1q`, SM8850) to 1179 × 2556 at 3× and 120 Hz,
subtype 2556, radius 39, takeover, send acknowledgment, CPU pinning, brightness
hold-off, automatic memory class, 2,048 MiB reserve, idle trim 20, Treble haptics
and cellular fallback. Unverified and unknown Android profiles defaulted to Treble
unless explicitly configured. S24 Ultra, S25, S25 Ultra and S26 Ultra retained evdev.

**v0.1.64** restored the previous identity default after the [Setup activation
regression](https://github.com/akshaynexus/OneiOS/issues/109) without rebuilding kernels. The app, catalog and
`serve` chose 24B156 for supported iOS 27 devices. A56 retained 20F66. Targeted
unit and invariant checks ran separately. The release skipped its tests lane.

**v0.1.65** adopted [DriftCore647's S25 Ultra settings](https://github.com/akshaynexus/OneiOS/pull/142),
880 × 1912 at 2× and 60 Hz, deadline GPU, skin thresholds 39/42/44/46/47 °C,
uclamp 320 and One UI clock ceilings. It addressed the poster creation loop.
A stale local tag `f2d6bf5f` stopped the last check after publication. Manual
verification confirmed the remote tag `791aab2e` and asset digests.

**v0.1.66** required **Update the kernel** for patch `0130`. Kernels
`ecf0102bbee5` and `7822f14e94f2` through v0.1.68 extended the boot line from
1,024 to 4,096 bytes with detection for older layouts. [#144](https://github.com/akshaynexus/OneiOS/pull/144)
turned off `biomed` and `modelcatalogd` on S25 Ultra. S24 Ultra stayed below
1,024 bytes. Prelink passed with 666 good stubs and zero failures.

**v0.1.67** corrected the S25 Ultra 2×/3× status-bar mismatch to 1179 × 2556
at 3×, subtype 2556, radius 19 and 60 Hz. The catalog exposed auto, balanced
and native resolution plus auto, 60 and 120 Hz. [#145](https://github.com/akshaynexus/OneiOS/pull/145) retained
One UI flashlight brightness on return and passed hosted mode explicitly to
avoid exit 2 when takeover was off.

**v0.1.68** changed the base S26 to deadline GPU, 400 ms animation and 100 ms
UI holds, uclamp 320, 60 s thermal dwell, fault-around 8 and 19 fewer jobs,
keeping hardware clock ceilings. Community telemetry on **SM-S942U1 v0.1.66**
showed 120 Hz battery temperature falling **51.0 to 43.5 °C**, 2.3–5.1 ms GPU
frames and zero drops. The v0.1.68 archive itself lacked a phone test.
`boot-args-add` grew from 512 to 4,096 bytes in the host, switches and config.
[`82b38923`](https://github.com/akshaynexus/OneiOS/commit/82b38923) aligned Rust formatting and [`3a7a7e90`](https://github.com/akshaynexus/OneiOS/commit/3a7a7e90)
fixed XnuPrelink and parallelized CI.

### 11–12 December 2026

See [v0.1.73](#v0173-build-2026-12-11-published) for the archive slot change.
The [v0.1.78](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/release-history.md?plain=1#L1115) and
[v0.1.79–81](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/release-history.md?plain=1#L1111-L1113) records cover
runtime, APK and matching SAPD kit builds with the release tests lane skipped.
All four were host-tested only. The first two also passed prelink audits.

| Tag | Date | Commit | OneOS (code) and app revision |
| --- | --- | --- | --- |
| [v0.1.78](https://github.com/akshaynexus/OneiOS/releases/tag/v0.1.78) | 11 Dec | `22a7ea98` | 0.5.163 (292), `8ba71360` |
| [v0.1.79](https://github.com/akshaynexus/OneiOS/releases/tag/v0.1.79) | 11 Dec | `a742c1e9` | 0.5.163 (292), `8ba71360` |
| [v0.1.80](https://github.com/akshaynexus/OneiOS/releases/tag/v0.1.80) | 11 Dec | `3261e4fb` | 0.5.163 (292), `8ba71360` |
| [v0.1.81](https://github.com/akshaynexus/OneiOS/releases/tag/v0.1.81) | 12 Dec | `5740ac3f` | 0.5.164 (293), `e250e336` |

- **v0.1.78** restored S24 Ultra usage-based clock holds (GPU 1,200 ms, CPU
  250 ms), DRM acceleration, fault-around 8 and case cap 640 for 30 s.
  [#239](https://github.com/akshaynexus/OneiOS/pull/239) targeted 300 Mbps with coalesced interrupts, 64-frame
  receive batches, FISA retry and 256-entry NAPI kernels `02f0226a4a73` and
  `f325dc2711b8`. [#235](https://github.com/akshaynexus/OneiOS/pull/235)–[#238](https://github.com/akshaynexus/OneiOS/pull/238) covered worker
  wake, scanout ownership, preview recovery and idle cache checkpoints. OneOS
  handled Android 11+ paths, split and system APKs for CoreFP and retained
  v0.1.77's kernel finalization correction.
- **v0.1.79** rebuilt 24B156 `529782de4370` and 24A446 `0fe44627f0ba`, retained
  through v0.1.81. [#241](https://github.com/akshaynexus/OneiOS/pull/241) split bit-identical tile hashes across
  four persistent workers. At least 50% change below 40 ms sent the next 24
  frames straight to parallel copy. The update covered reversible 24B156 `gpsd`
  loop suppression on S928/S938 and the FairPlay relay's Protobox interface.
- **v0.1.80** repaired USB/ADB on late plug-in and on return, including USB-C
  power detection, controller binding, configuration fallback and service restart.
  Debugging-off remained respected. `$STAGE/usb-repair.off` or `ONEIOS_USB_REPAIR=0`
  disabled repair. [#240](https://github.com/akshaynexus/OneiOS/pull/240) passed 50 USB tests and seven CI checks.
- **v0.1.81** first shipped the tracker reporting key. Earlier APKs offered
  GitHub copy/open only. [OneOS `e250e336`](https://github.com/akshaynexus/OneOS/commit/e250e336) and
  [tracker `31672b6`](https://github.com/akshaynexus/iOSOnAnd/commit/31672b6)
  added opt-in session metrics without logs or text. A pipeline SIGPIPE in the
  key check stopped the first run before publication. The retry verified the
  downloaded APK, runtime, key, both tags and latest release. [#242](https://github.com/akshaynexus/OneiOS/pull/242)
  counted changed tiles, [#249](https://github.com/akshaynexus/OneiOS/pull/249) reused the 24A446 kernel for
  iOS 16.5 and [#250](https://github.com/akshaynexus/OneiOS/pull/250) documented build hosts.

For the published December 15 phone check, see [v0.1.92](#v0192).
