# Device fork surveys

This index covers OneiOS and OneOS branches, independent copies and related
ports reviewed in November and December 2026. Revisions identify snapshots.
A result belongs to the reported phone, engine, build and settings. The
[device table](../README.md#devices) and linked device guides describe later
evidence. The [public tracker](https://hackios.appaiproxy.com) records device
reports separately.

Use the [fork review procedure](fork-backport.md) for a new comparison.
[Credits](../CREDITS.md) maps authors and changes to files. Check the
[upstream licenses](references.md) and each project's notices before reuse.
The November 27–29 and December 6–8 backport reports cover host tests unless
a separate phone result is named. No survey alone qualifies a new hardware
default.

## How one tree supports many phones (the pattern)

Start with the [device baseline](porting.md#1-record-the-exact-device-and-collect-a-baseline).
On an authorized rooted Android device outside a session,
`oneios-tool phone hw --out DIR` captures named files. Replace `DIR` with
a private host directory. Keep firmware, images and identifiers out of Git.

### What a new port still needs

1. Compare the [host table](../runtime/bridges/hw/host_device.rs) and
   [CLI mirror](../tools/oneios-tool/crates/oneios-phone/src/host.rs).
   Profile TOMLs record measurements and assumptions. Android properties,
   SoC files and the device tree drive detection. Respect explicit settings.
2. Scope hardware differences to a profile or Samsung/Treble bridge. Check
   panel modes, touch capabilities, side keys, sensors, GPU, memory and return.
   Port old C runtime behavior and test cases to their [Rust equivalents](../runtime/RUST.md).
   Review [hosted kernel patches](../kernel/patches/oneios-hosted/series)
   individually. Fork patch numbers can refer to different changes.
3. Keep [OneOS](https://github.com/akshaynexus/OneOS/tree/oneios) app work
   and [switch ABI](../oneos/interface.md) changes distinct. Test the
   [full return path](porting.md#4-test-and-submit-evidence) on the exact
   device before reporting a successful session.

## Galaxy S25 and S25+

### S25 (SM-S931B)

- [xaxaapple/s25ver](https://github.com/xaxaapple/s25ver) was an independent
  November 16 snapshot of about 386 files. It informed the Oryon CPU plan,
  SM8750 fixture, S25 survey and panel fallback. The general plan lends
  slower Oryon cores as guest E vCPUs. The Ultra can request all P cores.
  The [CPU classifier](../runtime/bridges/cpu/topology.rs) distinguishes
  Oryon from earlier Qualcomm Kryo parts. The snapshot's separate kit,
  global 1080p fallback and unreconciled shader patch 0104 stayed out.
- [NoNameBuilder/OneiOS](https://github.com/NoNameBuilder/OneiOS) contributed
  the [base profile and test fixtures](s25.md#what-was-changed-for-the-s25).
  Its first eight commits covered the shipped boot image, DTBO, MAX77775
  battery, CPS4038 charging, five thermistors, the 1080p panel and Adreno 830.
  Later `24A446` sessions led to MMAP speaker recovery, Wi-Fi startup and
  restoration, supplicant v3 reporting, opt-in cellular uplink, panel artwork,
  built-in keys and Treble skin temperature. [Commit mapping](../CREDITS.md#nonamebuilderoneios)
  also covers pen defaults, fixture lookup and test isolation.
- The fork reverted automatic cellular fallback (`ee718981`). Its global
  thermal changes, bare-metal stub and legacy iOS 16.5 Metal package stayed
  separate. `6f875ea6` supplied the camera target correction and non-arm64e
  `_MTLDevice` size correction (528 vs 536 bytes).
  [NoNameBuilder/oneios-metal-build](https://github.com/NoNameBuilder/oneios-metal-build)
  was a CI snapshot at `7ee605b` with no independent changes.
- [stoicanicoleta344-blip/OneiOS-S25-Smooth](https://github.com/stoicanicoleta344-blip/OneiOS-S25-Smooth)
  `1886b19` packaged a separate tuning experiment. The review found no
  upstream patch series.

### Cris's Gunyah VM

[Cris's OneOS branch](https://github.com/crisazas/OneOS/tree/ios) at
`3ee9ab2` documented a locked SM-S931B with temporary root, Android 17
`S931BXXUCDZIF` and GKI 6.6.127. The [native EL1 run](s25.md#native-el1-on-sm-s931b)
reached Home and stock apps on `24A446`. It used direct touch, eight Oryon
cores, 6,528 MiB of hugepages in 1,024 MiB parcels, zero-copy 120 Hz KMS
and 2.5–4.5 ms Adreno 830 frames. It returned in place.

The later [OneiOS integration](../CREDITS.md#the-galaxy-s25-gunyah-runtime-by-cris)
used `f7d1d9a7` and build scripts at `732c97e` under Apache-2.0.
It includes the launcher, KMS sentinel, host and guest patches, Rust build
steps and bridges. Upstream components retain their licenses, including
GPL terms for kernel modules. The [packaged runner](gunyah.md) defaults
to a reboot on successful VM return. The phone result above belongs to
the contributor's stack.

### S25+ (SM-S936B)

[Clysmic590/OneIOS-s25plus](https://github.com/Clysmic590/OneIOS-s25plus)
carried patches over runtime 0.1.27–0.1.45. The [Plus record](s25.md#galaxy-s25-plus)
explains the 1440×3120 fallback and why its 1080p fallback, 56% RAM share,
memory reaper and swap settings were excluded. Hosted guest RAM remains locked.

- [#94](https://github.com/akshaynexus/OneiOS/pull/94) added the row, Adreno sync-file handling without the export
  table, brightness write errors, a hold option and speaker PCM peaks.
- [#96](https://github.com/akshaynexus/OneiOS/pull/96) coalesced pending touch motion while preserving swipe starts,
  reused the udmabuf descriptor, moved single-chunk blob descriptors and
  checked redundant interrupts, power repeat events and GPU reply bounds.
- [#91](https://github.com/akshaynexus/OneiOS/pull/91) included [range size limits](../tools/oneios-tool/crates/oneios-image/src/transfer.rs)
  and expanded the [supplemental capture](s25.md#what-the-probe-answers).
- The December snapshot (`93149e5`, `09bc68c`, `63cf87c` and `4934c45`)
  separately tested a 6.2 GiB preset, Rust drm2kgsl packaging, display
  acknowledgements and a manager redesign.

## Galaxy S25 Ultra

The [Ultra guide](s25.md#galaxy-s25-ultra) distinguishes SM-S938B and
SM-S938U, hosted XNU, iKernel and experiments on other engines.

### Early hosted ports

[denis0001-dev/OneiOS-S25-Ultra](https://github.com/denis0001-dev/OneiOS-S25-Ultra/tree/device/s25-ultra)
`2214cf14` reported SpringBoard on SM-S938B. Its two commits supplied
Adreno 830 fence handling and host details. The port also covered preflight,
SSH forwarding and guest helpers. The older topology code would have lost
Oryon handling. [drm2kgsl](../runtime/xnuhost/drm2kgsl/patches) now uses
timestamp waits by default. Patch 0013 superseded the initial fence table
because fence IDs collided across contexts.

[YumikoHayamato/OneiOS](https://github.com/YumikoHayamato/OneiOS)
branched from YMGPwcca. Stiven's `s25-ultra-sm8750` sessions 1–7 reached
SpringBoard at 24–33 s with touch and in-place return. GPU frames took
2.6–4.2 ms. Session 7 ran at 30–40 FPS and reached thermal TRAPPING at
46 °C case. [The port](../CREDITS.md#yumikohayamatooneios) contributed
kernel-trip temperature handling over three samples, smaller udmabufs
after `ENOMEM`, detection of missing renderer builds, additive boot arguments
and the three-buffer AHB presenter. In the fork, 60 frames/s at 49.5%
of a CPU became 114 at 17.1%.

Later changes removed a 150 ms power-key delay (`b4619f8b`), added the
[hardware capture](../tools/oneios-tool/crates/oneios-phone/src/hw.rs)
(`9ff6bbd9`) and supported first image import. Missing imports are a
separate setup task. Ordinary boots keep the installed guest.
The survey excluded unconditional clock boosts, read-ahead with no measured
gain, the fork's VM launcher, IPA installer and personal session defaults.

### Later SM-S938B work

[DriftCore647/OneiOS-S25-Ultra](https://github.com/DriftCore647/OneiOS-S25-Ultra)
`2c07baaf` covered 19 sessions on 0.1.55-s25u.1.
[The original comparison](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/forks.md#L57-L58) maps its patch numbers to OneiOS.
The integration retained the newer AHB buffer tracking, camera, pen and
hardware video. Its Android 17 child-surface fallback, pinned-mode wait,
prime-first CPU placement, individual pins and all-P option came across.
Other changes included Adreno 830 private memory sizing, Wi-Fi frame
counters, TAP DNS and checksum handling, uplink tracking and profile
overrides.

Hosted 0117, 0121, 0125 and optional 0126 cover deferred malloc reclaim,
service add-ons, extra job labels and retaining reusable pages.
`oneios-fault-around=8` later addressed 129,245 table fills in 30 s.
The original port excluded a legacy translator downgrade, 25 Hz sensors,
880×1912 at 2× as a default and the app installer. The [current profile](s25.md#snapdragon-profile-defaults)
uses a 1179×2556 guest at 3× and 60 Hz.

### US hardware and Android 17

- [emiliauh/OneiOS](https://github.com/emiliauh/OneiOS)
  `feat/s25u-gaps-and-bridges`, `10fc36d8d9`, recorded `S938USQUDDZJB`
  hardware. The initial survey identified 15 GPU levels at 160–1,200 MHz,
  the PA3 panel, different key and haptic indices, AIDL Bluetooth v1 and
  Wonder 1.6+. The [later review](https://github.com/emiliauh/OneiOS/commit/01b5b4ea)
  included Android 17's display-mode array overload.
- The [issue fixes](s25.md#diagnosing-hosted-s25-ultra-regressions) covered
  torch concurrency, live IOSurface reuse, audio volume lookup, Bluetooth
  ownership headers, Wonder channel schedules and TSF. Container patch
  0127 in the fork became opt-in 0129 here. Hosted 0130's larger command
  line allowed extra job labels without the proposed shorthand.
- Those reviews kept the cellular, GNSS, sensor FMQ,
  KeyMint v6 (`OB_KS_SEAL_MASTER`, fork `oneios-aks-passcode=1`), telephoto,
  `XHDB`, idle clamp and locking changes separate. Later
  [performance work](s25-ultra-performance-backport.md) and
  [native cellular](cellular.md) have their own evidence.
- [SuperManzDev/OneiOS](https://github.com/SuperManzDev/OneiOS) supplied
  stale-client Bluetooth cleanup and weak alias filtering. Its `take23.1`
  VM and incomplete guard stayed separate. The [SM-S938U bring-up](https://github.com/SuperManzDev/oneios-s25u-bringup)
  `thermalsafe4` and `stability1` informed USB disconnect handling.
  [OneOS #14](https://github.com/akshaynexus/OneOS/pull/14) suspends
  repair offline and requires two consecutive connected samples.

## Galaxy S26

### SM-S948B Ultra

[YMGPwcca/OneiOS](https://github.com/YMGPwcca/OneiOS) and
[its OneOS companion](https://github.com/YMGPwcca/OneOS) supplied device
evidence and implementation ideas. [Nguyễn Tuấn Nghĩa's commit map](../CREDITS.md#ymgpwccaoneios)
identifies changes rewritten for Rust. The [current S26 guide](s26.md)
separates 24B156 iKernel results from the earlier
[24A446 qualification](s26-ultra-backport-audit.md).

- The first transfers covered touchscreen priority, wearable input guards,
  the 2,300 brightness limit, excluding `cpu-hw-trip-*` threshold zones,
  panel diagnostics and flush counts, S Pen fixtures, HAL selection,
  Metal traces and negotiated haptic impacts. A peer advertising no new
  features retains its old behavior. The host table recognizes `m3q` and
  `canoe`. App work included Gradle fixes, early-return shared memory
  restoration and a model warning.
- `9e5a9933` fixed a missed deferred-map acknowledgement that could hold
  the task lock for 200 ms. `bb950679` and `257f7ee7` skipped acknowledged
  empty flushes and redundant timer disarms. `8be9ec18` moved the slow
  queue watermark check to retries and simplified same-layout scanout copies.
  [#96](https://github.com/akshaynexus/OneiOS/pull/96) added adjacent and contained map handling (3,072 host cases),
  exact 19.2 MHz timing, reused timestamps and display damage counters.
- One MMAP starvation caused 18 xrun increments in 0.3 ms and raised the
  audio target to 80 ms. `c4d9e318` limits target increases to one per
  5 ms guest period across devices. `7cf70ce7` and `4dd7242c` prefill
  silence on the S26 Ultra. Compare `speaker prefill`, probe latency
  and sustained audio separately.
- `integration/sm8850-upstream` progressed from `aa31643` to `769c2d8d`.
  The phone reached guest ready, Metal and in-place return. A CPU sensor
  hit 91.1 °C at stock ceilings. [#143](https://github.com/akshaynexus/OneiOS/pull/143) selected 60 Hz and One UI
  CPU ceilings. An 80% trial and 180 s qualification policy remained
  experimental. `r7/candidate-readiness` (`cd1d9c8`) and
  `perf/sm8850-stable60` (`fed98c2`) used separate test tooling.

The original reviews excluded a watchdog rewrite that assumed specific
sysfs attributes, key-driver restrictions and a return sequence that could
restart an untouched One UI. The C framework takeover, freezer, scheduler,
PerfLock and park experiments changed recovery assumptions. The display
and GPU rewrite would also have removed existing features. The fork closed
its own-pmap experiment after no useful gain (`7bded0d3`). See the
[November review](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/forks.md#L163-L180) and [December decisions](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/forks.md#L8-L18).

### Base models

[burugou05-wq/OneiOS](https://github.com/burugou05-wq/OneiOS/commit/e85405f1)
and [OneOS](https://github.com/burugou05-wq/OneOS/commit/d8d58e64)
distinguished Snapdragon `m1q` from Exynos `m1s` where the model prefix
overlaps. The docomo SC-51G (`SM-S942D`) reached Home on Adreno 840 at
1080×2340 and 120 Hz with 2 E and 6 P vCPUs and returned in place.
[OneOS #14](https://github.com/akshaynexus/OneOS/pull/14) used profile
IDs and a warning. The direct `--ro-bind` fallback addressed KernelSU
BusyBox 1.36 exit 70 on single-file remounts.

[Lifeboy-star/OneiOS](https://github.com/Lifeboy-star/OneiOS)
`dcaca25` prepared SM-S942B Exynos documentation. The Exynos profile
lacks a confirmed boot. See the [source mapping](../CREDITS.md#burugou05-wqoneios).

## Other Galaxy phones and tablets

### A-series

Galaxy A-series iKernel is [unsupported](agent-workflows.md#issues).
Assess [hosted XNU](a56.md) separately. The distinction also applies to
community packages and automatic matches.

- [Musicalista/OneiOS-A56](https://github.com/Musicalista/OneiOS-A56)
  combined iOS 16.5 userland with 24A446 kernel components on SM-A566E.
  Initial UI claims and screenshots differed. The later
  [#73 evidence](a56.md#device-results) records the progress, failures
  and repair boundaries. The v1.0.0 archive had 8,340 compressed files
  with an invalid resource map, including dyld. The current image uses
  20F66 volumes, trust caches and Data seed and needs the separate
  24A446 kernel input.
- [Hosted compatibility](a56.md#hosted-compatibility) covers 0068,
  0072–0074, 0077 and build-specific `RAMDisk1`. Unconditionally enabling
  legacy registered ports had broken iOS 27 launchd. Fork `f0cc630`
  (0079, now 0103) converts 0xa0-byte digitizer events with doubles to
  0x68-byte fixed-point events. The fork reported about 10 frames before
  and 371 after, with touch working. Its `e8747cc` network change and
  `3601ccd` database and log work map to 0104–0106.
- `26a2276` informed AIDL Bluetooth. `e7d56f2` published the amdgpu
  renderer source after earlier binary-only evidence. See the
  [Xclipse port](a56-gpu.md) and [OneOS integration](a56-oneos-fork.md).
  December `8a166b6` and `a4612a1` concerned separate RADV/vdrm work and
  arm64 stubs. [winterballs](https://github.com/winterballs/Easy-OneiOS-A56B-A56E)
  packaged a separate Kotlin manager for A56B/E.
- [MRDinar/OneiOS-A56x](https://github.com/MRDinar/OneiOS-A56x)
  `12032ee9` also corrected the build header. The review excluded an
  RX 7900 XTX identity substitution, temporary diagnostics, broad Radeon
  exemptions (`30caf15`, `1cd3e92`) and suppressing CI failures.
- [elecbrsh/OneiOS](https://github.com/elecbrsh/OneiOS) carried the A57
  profile (`53fd150`), display and updater integration (`86990cf`) and a
  RadeonSI startup change (`7f26a55`, merged tree `e356e67`). A56 and A57
  still need distinct evidence. [Ooioi655/OneiOS-A15](https://github.com/Ooioi655/OneiOS-A15)
  `91231da6` added only tracker files for SM-A155F. No A53 port appeared in the
  November 20–22 searches.

### S23, S25 FE, Fold4 and Tab A9

- The [base S23](s23.md) began with [#111](https://github.com/akshaynexus/OneiOS/issues/111). Its December 3 row
  predated phone reports. [Vadinyt/OneiOS](https://github.com/Vadinyt/OneiOS)
  `port/s23-plus` at `b3a78bf` tracked incomplete thermal coverage,
  fault handling, Cortex-A710 detection and a Switch-locked test APK.
  Those changes do not prove a session on SM-S916.
- [i72882055-beep/OneiOS](https://github.com/i72882055-beep/OneiOS)
  [d18be2a](https://github.com/i72882055-beep/OneiOS/commit/d18be2a604deb58c7916a94f7c1e4de6a6b168fa)
  proposed an unbooted SM-S731 2D row. The [S25 FE assessment](port-handoff/s25-fe.md)
  separates another fork's Lock Screen from the later mainline logo report.
- [jinkun1998/OneiOS](https://github.com/jinkun1998/OneiOS) explored
  Fold4 and `iPhone19,4` build `24B91034` in five commits
  (`0fd7724d` through `a3349337`). The branch covered KGSL SVM, HIDL
  Wi-Fi, dual touch and hinge input, cache stubs and an LLVM fallback.
  The last change addressed `EBADARCH` in `newfs_apfs` on 39-bit non-PAC
  hosts. It was unbooted. See [foldable profiles and limits](foldables.md).
- [gemsmp8/OneiPadOS-SM-X110](https://github.com/gemsmp8/OneiPadOS-SM-X110)
  `bf83032` explored a low-memory guest and instruction compatibility on
  MediaTek MT8781/MT6789. The manual CI workflow and device profile
  supplied no OneiOS phone validation.

## Shared changes from the November 29 reviews

The [first audit](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/forks.md#L87-L111) covered 13 OneiOS forks and child forks,
four OneOS forks and child forks, plus independently published repositories.
The [follow-up](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/forks.md#L60-L85) revisited 26 SM8850 commits, AirDrop and
device selection. Switches described as opt-in in those reports may have
different defaults today. Check the [current catalog](switches.md) and
the relevant host row.

### Runtime and kernel

- [#92](https://github.com/akshaynexus/OneiOS/pull/92) added IPv4 and IPv6 UDP segmentation and Wi-Fi drop
  counters from YumikoHayamato. SuperManzDev contributed Bluetooth
  pre-close with `SYST`/`VNDR` and one retry on `ALREADY_INITIALIZED`.
- [#93](https://github.com/akshaynexus/OneiOS/pull/93) covered weak alias filtering in driver generation, optional
  zero-step audio, microphone source controls, 255-byte haptic console
  splits and gated hosted 0111/0112 GPU role and display trimming.
- [#99](https://github.com/akshaynexus/OneiOS/pull/99) adapted [brunostjohn's Switch port](https://github.com/brunostjohn/ios-on-switch-lmao)
  through `e3f17fb2a9` under MIT. Hosted 0113 retries the NECP signing
  identifier. AWDL uses completion type 24 and 1,600-byte `0x88b5` frames
  (MTU 1,484). The changes also covered Bluetooth LE scan coexistence,
  controller reset, lifecycle and self-echo handling.
- [#101](https://github.com/akshaynexus/OneiOS/pull/101) added CPU mask bit scans and a haptic minimum intensity.
  [#103](https://github.com/akshaynexus/OneiOS/pull/103) improved ARM64 trap copies, map acknowledgement and
  deduplication, timer exclusion and contiguous display row copies.
  Guard-page tests covered the register copy.
- [#102](https://github.com/akshaynexus/OneiOS/pull/102) addressed Linux bootstrap order and input checks, sparse
  protection runs (20,000 host cases), defensive pmap handling, gated
  errno and CPU diagnostics and 10 s disk counters. Historical 198-patch
  hosted kernel hash prefixes were `1202892b058e` for 24A446 and
  `c5d176b4f492` for 24B156. These identify the old checks only.

### Graphics, builds and app integration

- [#94](https://github.com/akshaynexus/OneiOS/pull/94) added optional CoreUI memory classes.
  [#95](https://github.com/akshaynexus/OneiOS/pull/95) adapted screen recording, pipeline prewarm, asynchronous
  Core Animation archive compilation and shader-cache reporting for the
  translator used at the time. YumikoHayamato's `ci/metal-upgrade` at
  `d548ab1` separately covered memoryless multisample textures,
  cocos2d-x frame-rate limits and native video pools.
- [orumanayurpanjayat-ux/OneiOS](https://github.com/orumanayurpanjayat-ux/OneiOS)
  supplied refresh-rate and shader changes, boot add-on fallback, CDHash
  artifacts, SDK stub checks and build fixes. [Credit mapping](../CREDITS.md#orumanayurpanjayat-uxoneios)
  names leusernamealadeen and orumanayurpanjayat-ux. The review excluded
  changes to S24 Ultra defaults, the fork's app overlay and CI-specific
  cache and APK work (`dc50aab`–`a7ef30f`).
- [#91](https://github.com/akshaynexus/OneiOS/pull/91) also included host test isolation, memory return bounds,
  first image import, the Mail daemon policy and build fixes.
  [#97](https://github.com/akshaynexus/OneiOS/pull/97) added the survey workflow and tracker synchronization.
  [#104](https://github.com/akshaynexus/OneiOS/pull/104) exposed 16 switches, including memory class, brightness
  hold and haptic intensity. [OneOS #15](https://github.com/akshaynexus/OneOS/pull/15)
  added `s-8750`, `s-plus-8750`, `s-ultra-8750` and `s-ultra-8850`.
  A visible app card alone does not establish a working switch.
- [minhmc2007/OneiOS](https://github.com/minhmc2007/OneiOS)
  `c28981d`–`e65e547` proposed Rust lint fixes and serialization of
  bridge and network tests. The December hardware review excluded them.

## Original survey records

These 2026 snapshots preserve branch lists, commit counts and
per-change decisions, including historical build and test commands.
Use [Building OneiOS](building.md) for current commands.

- **November 22–23**. [Device comparisons](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/forks.md#L182-L243) and
  [S26 Ultra app and runtime](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/forks.md#L163-L180).
- **November 27–28**. [Rust ports and source attribution](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/forks.md#L141-L161)
  and [GPU, audio and build follow-up](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/forks.md#L113-L139).
- **November 29**. [Network and independent projects](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/forks.md#L87-L111)
  and [follow-up PRs](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/forks.md#L60-L85).
- **December 2–13**. [Fold4 and DriftCore](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/forks.md#L53-L58),
  [December inventory and later S25 addition](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/forks.md#L20-L51)
  and [Ultra comparisons](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/forks.md#L8-L18).

The surveyed revisions of [cool11cameron-beep](https://github.com/cool11cameron-beep/OneiOS)
`4acd2d9`, [alghiffaryfa19](https://github.com/alghiffaryfa19/OneiOS)
`8972632`, [gdlukee](https://github.com/gdlukee/OneiOS) `a172c30`,
[jonrazta89](https://github.com/jonrazta89/OneiOS) `169b823b`,
[gageconnor](https://github.com/gageconnor/OneiOS) and
[PixeliOS](https://github.com/mangosaretasty/PixeliOS) were mirrors.
The PixeliOS name supplied no Pixel 11 Pro device evidence.
