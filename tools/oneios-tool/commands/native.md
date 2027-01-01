# Native update and rollback

[CLI reference](../README.md) · [Phone](phone.md) · [Live checks](#live-native-checks) ·
[Native benchmarks](#native-benchmarks)

Use the installed iKernel takeover root for these commands. Stop iOS and standalone guests
before persistent updates. Keep the root and its sibling `disks/` together. For the separate
headless root, follow the [standalone comparison](../../../docs/build/ikernel.md#standalone-headless-comparison).

## Phone

Confirm the configured engine is iKernel before running full preflight.
[Gunyah preflight](components.md#gunyah-preflight-and-return) can change the host.
Set `ANDROID_SERIAL` to the authorized adb target, even with one device. Alternatively,
pass `phone --serial SERIAL ikernel …`. Respect `ONEIOS_ADB_DENY`. The model guard defaults
to `SM-S928`. Set `ONEIOS_IKERNEL_MODELS` to the supported prefix where required, for example
`SM-S938`. Commands accepting `--allow-treble` can admit a named GSI phone with a reported
model. This flag confers no support status.

```sh
export ANDROID_SERIAL=SERIAL
oneios-tool phone status
oneios-tool phone ikernel status
```

Read the manager's engine, guest, build and readiness in `phone status`. In `ikernel status`,
`staged` and `root` describe the standalone tree. `native takeover: root present` checks
only for launchd. Other fields distinguish the image SAPD kit, live `GET /readyz`
(200 ready, 503 warming), listener and saved history. DNS failures survive a later warm-up
timeout. No signing request or account details are sent. Check uplink type, address,
gateway, DNS availability and USB counts/error code separately. Turnip and Reims sizes
in KiB, completed Reims pipeline blob count and bytes show persistence between sessions.
`absent` means no cache. Sizes reveal neither keys nor hit rates.

The same `dmesg` read reports the last three distinct `Android kernel OOM` victims
in buffer order, each with `host-pid`, optional kernel `time-s` and `rss-kib` (the
sum of `anon-kib`, `file-kib` and `shmem-kib`). Only complete system or memory
cgroup OOM kill records qualify. Raw lines and process names stay on the phone.
Check PID and time against the session. A `SIGKILL` alone or missing kernel
evidence is inconclusive.

### Preparation

With iOS stopped and the expected iKernel installation selected, check what a switch
would change. Keep `--check` on the preparation command.

```sh
oneios-tool phone ikernel prepare-v54 --check
oneios-tool phone preflight
```

Read **every pending action**, even after `PREFLIGHT OK`. The switch refreshes the
installed script from the runtime, repeats checks, forces native takeover and DRM,
and can write before stopping One UI. Later refusal leaves those writes in place.
[Boot an installed system](../../../docs/build/phone.md#boot-an-installed-system)
only if the selected installation, Data store and pending work match the request.

| `prepare-v54 --check` result | Effect of applying preparation |
|---|---|
| `local image` or `Apple device tree download required` | First install into the missing or empty default root. Stop for installation approval. |
| `interrupted V54 selection` | Recovery of the original system and disk under the stage lock. Preserve partial roots, disks, `.ikernel-prepare` and journals. |
| `V54 guest update` | Replaces guest components, including the ISP. Preserve matching originals first. |
| Android labels or iOS storage refresh | Refreshes the SELinux digest or reported capacity. Assess these separately. |

Bare `phone ikernel prepare-v54` **applies** pending changes. Its internal `--local STAGE`
form runs directly on the phone. First install uses staged iPhone18,2 `24B156` (27.2.1)
or `24C69` (27.3) volumes. Allow 24 GiB free and network access for a missing signed
device tree. `--firmware DIR` accepts AEA, decrypted DMG or raw IMG and DeviceTree
(default `24C69`, select with `--build`). Keep adjacent regular `.key` files private.
Installation refuses custom destinations and nonempty replacements. Existing installations
can still receive updates and [retired directory cleanup](../../../docs/port-handoff/fwprep.md#retired-boot-directories).

Preparation stages `reims-graphics.bundle` and the matching verified
[UniXNU/NativeMetal](https://github.com/UniXNU/NativeMetal) bundle from
`lib/guest/<build>/NativeAdrenoMetal.bundle` or `lib/guest/NativeAdrenoMetal.bundle`.
Both are required. `ikernel-gpu-engine` selects `reims` (default) or `nativemetal`.
Android can cache SELinux policy digests to skip verified trees at boot. Installation,
guest updates, firmware staging and selection cover private V54 slots too. The first
pass streams progress for several minutes and retries once per root.

- `prepare-v54 --repair` retries labeling and can **also apply pending changes**.
  Firmware repair requires the standard root and a verified image of the same build.
  It restores missing launchd, a missing `/sbin` atomically or the OS cryptex, preserves
  existing files, rejects unsafe paths and rolls back restoration on failed root checks.
  A retained 24B156 image cannot repair 24C69.
- `phone ikernel storage [--json]` reports shared capacity including the guest. With
  either verified default build stopped, choose `--gib N` **or** `--auto` (default,
  One UI keeps 2 GiB). Neither setter imposes a quota, deletes or resizes files.
- `phone ios-volume [PERCENT]` reads or sets saved speaker media volume (0 mute,
  100 maximum) after native return on the standard root. Inputs are whole percentages.
  Follow [speaker rollback](../../../docs/build/phone.md#set-the-built-in-speaker-level) for fractional originals.

### Standalone root

`phone ikernel stage DIR` writes the standalone components under
`/data/local/tmp/oneios/ikernel`. Only for an approved installation,
`phone ikernel prepare-root` starts a detached `fwprep` job for iPhone14,7
24B156. It defaults to the C++ reference. `--rust` selects the Rust kernel.
Stage `fwprep` and the chosen binary first. The default HTTPS download also
needs the installed runtime CLI. `--ipsw` accepts HTTPS or an absolute
**phone** path to a complete IPSW.

- `--min-free-gb` defaults to 40 for `/data` (about 10.8 GB of inputs,
  24 GB of root). Preserve previous files first. **`--force` deletes the
  standalone root after starting the job**, even if the job then fails.
  The [launcher](../crates/oneios-phone/src/ikernel.rs) checks free space
  before removal and normally refuses an existing `root/sbin/launchd`.
- A start PID only confirms detachment. Follow `phone ikernel log --file prepare --follow`
  to `@@DONE` or `@@FAILED`. HTTPS downloads can resume. A successful install
  removes `ikernel/fw` before the launchd check. Inspect rotated logs
  (`logs/prepare-root.prev.log`) before another attempt.
- `run` and `boot` pass guest arguments directly. Startup and `stop` inspect
  `cgroup.procs` contents because a zero file size can hide a busy group.

### Native V54 update and rollback files

1. Choose a new private directory, with iOS stopped and `runtime/bin/ikernel` installed.
   Require both backup and verification to succeed.

   ```sh
   umask 077
   mkdir -p out/private
   B=out/private/before-v54-UNIQUE
   oneios-tool phone ikernel backup --out "$B" &&
       (cd "$B" && sha256sum -c SHA256SUMS)
   ```

2. Compare each intended target with `SHA256SUMS`. The [backup list](../crates/oneios-phone/src/ikernel/backup.rs)
   checks up to **48** paths, skips absences and rechecks the source manifest after
   verifying host copies (directories 0700, files 0600). Limits are 64 MiB per file,
   256 MiB for the large VGPU, compiler and Turnip files. Coverage includes installed
   kernel, encoder, phone CLI, camera helpers, audio driver and plist, launchd cache
   and overrides, both startup guards, GPU host, Reims and Turnip executables, hooks,
   libraries, notices, plist and build record. Record absences and preserve other
   originals separately, including scripts, `runtime.json`, custom registry, identity,
   preferences and Data. This subset cannot stage a full runtime.
3. Use only the needed `oneios-tool phone ikernel update` options below. Each file
   moves separately. A failure can leave partial changes. Check `runtime.sha256` and
   `runtime.ids` as well as the files.
4. Verify every affected destination against its intended bytes with a fresh backup
   or independent readback for uncovered files. Repeat preparation check and preflight.
   For an iKernel-only rollback use
   `oneios-tool phone ikernel update --ikernel "$B/runtime/bin/ikernel"`.
   Restore any changed companions too, then repeat verification against the originals.

| Update option | Destination and checks |
|---|---|
| `--ikernel FILE`, `--xnuhost FILE`, `--gpuhost FILE` | Installed `runtime/bin/` executable, including `ikernel-gpuhost`. |
| `--runtime-file REL=PATH` (repeatable) | Relative to `runtime/`. [Three helper paths](../../../docs/build/v54.md#authentication-helpers) also write the guest. Back up both copies separately. Switch and return scripts, Reims and Turnip libraries, `lib/guest/reims-graphics.bundle/reims-graphics` and guest executables use 0755 even from a private backup. `lib/guest/reims-graphics.build.json`, icons and plists use 0644. |
| `--bundle FILE`, `--registry FILE` | Guest Reims executable under `System/Library/Extensions` or `System/Library/Caches/idroid/registry.bin`. |
| `--ultra-island FILE` | Existing `ikernel-root/usr/local/lib/liboneios-ultra-island.dylib` only. Checks Ultra model, 24B156 cache UUID, Mach-O and installed file. Use the backup's same path to revert. `phone ikernel island` reads SHA-256, mode, top offset, scale and activity preference. |
| `--vpn-auth FILE` | Signed guest VPN helper. |
| `--passcode FILE`, `--face-id FILE`, `--face-unlock FILE` | Signed arm64e passcode library, Face ID UI and daemon in **both** runtime and guest. Supply the complete set for Face ID unless the other installed components verify. |

For a **session-only** restart after the first frame, use `oneios-tool phone restart-ios`.
Repeat `--patch PATH` for trusted Android ARM64 files named `xnuhost`, `ikernel` or
`ikernel-gpuhost`. Transfer verification precedes teardown. Exit 3 or a PID-matched
requested clean exit can relaunch up to 16 times. Pending return takes precedence.
Check for a new PID and a fresh first frame with `phone log --follow --grep 'guest ready'`.

### Firmware slots and recovery

These commands follow `oneios-tool phone ikernel`. Stop on any failure. A prior slot can
still exist. [Stage a native upgrade](../../../docs/build/v54.md#stage-a-native-273-upgrade)
separately from Settings OTA.

| Command | Boundary |
|---|---|
| `firmware-backup --out NEW.tar.zst` | Private archive of **only** `System/Library/Frameworks`, `System/Library/PrivateFrameworks` and `private/preboot/Cryptexes/OS`. The phone independently walks the trees. Save Data separately. |
| `firmware-offload --archive FILE --check` | Compares with current firmware. Omitting `--check` **removes those trees**. Use `firmware-offload --archive FILE --restore` on the matching slot before selecting it for rollback. |
| `upgrade-v54 --firmware DIR` | Publishes an independent guest and disk with a verified local Data copy. Require `iKernel: staged 24C69, existing session configuration unchanged`. Staging ends here. |
| `select-v54 24C69` | Only on request. Checks SystemVersion, device tree and native boot files, then exchanges system and disk. Require `iKernel: selected and verified iPhone18,2 build 24C69`. Recheck preparation and preflight before any separate boot. Data changes never synchronize between slots. |
| `update-v54 --local STAGE --check` | Identifies the installed build offline. Without `--check`, the on-device path verifies a complete companion kit before downloading, installing and selecting 27.3 from 27.2.1. It stops before boot. |
| `clean-v54 --firmware DIR --check` | Verifies a duplicate SystemOS archive against the retained host copy and receipt. Omitting `--check` deletes only that duplicate, even during a session. |
| `old-v54 --local STAGE` | Previews the previous installation with 27.3 whole and stopped. Refuses a pending exchange. |

**Deletion requires explicit approval.** Adding `--remove` to `old-v54` can recover an
interrupted exchange before evaluating deletion. It permanently discards the old system,
disk, independent Data and rollback path. A download cannot recover that Data.

Host staging and cleanup check V54 hardware, build, sizes and SHA-256 against the trusted
profile named by basename under `profiles/` in the fetch receipt, or `--profile FILE`.
`upgrade-v54 --local STAGE` prepares a staged private slot on the phone. Older host kits
cannot omit an already installed companion. Before registration the copy restores verified
hard links internally without linking to the original.

### Guest synchronization

OneOS normally applies the [signed guest kit](ikernel.md) on the next iKernel switch.
`build package --with-ikernel` puts the guest components under `lib/guest/ikernel/24B156/`.
Prebuilt inputs need the corresponding `build ikernel guest --guest-parts` components.
Older kits may lack Ultra layout or the companion. New releases require both. Building
missing files requires the guest toolchain. Preparation restores `OneiOS.app` icon names
from OneOS `-2x` and `-3x` to `@2x` and `@3x`. Only verified `SM-S948*` gets the Camera
zoom shim automatically. On SM-S928 the helper corrects the compact Home grid without
changing Island preferences or taking over an owner-installed library.
`phone conf set ikernel-home-grid=0` opts out at next switch.
`phone conf unset ikernel-home-grid` restores automatic selection.

**Full `phone ikernel sync-v54` changes the guest even without file flags.** It applies
[iPhone launchd policy v35](../../../tools/oneios-tool/crates/oneios-fwprep/src/launchd.rs),
rebuilds identity and `registry.bin`, merges preferences and jobs, adapts
camera settings and can patch 24B156 preferredScale to @3x. Registry changes include
stripping exclaves, sRGB, a 256-byte linear display pipe and `IOMFBNumLayers`. Only
missing SystemConfiguration seeds are created. Existing `com.apple.wifi.plist`,
`NetworkInterfaces.plist` and `preferences.plist` retain contents and metadata.

| Optional input | Effect |
|---|---|
| `--devicetree FILE` | Overrides installed `System/Library/Caches/idroid/DeviceTree`. |
| `--audio-driver DIR`, `--gpsd FILE` | Stages `iDroidAudio.driver` (binary and plist) or `ikernel-gpsd`. |
| `--dns FILE` | Signed UDP-only `idroid-dns`, one stock mDNSResponder DNS-SD Mach listener. Omitting this keeps a legacy helper's job. Restore helper and matching launchd cache together. |
| `--ultra-island FILE` | First installation of the arm64e library on a supported Ultra with verified 24B156 cache. |
| `--oneios-app DIR` | Entire system bundle. Adds missing Home placement on a final page, preserving icons, widgets and folders. |
| `--camera-provider FILE` | Signed `ISP.mediacapture` plus camera profile. Omitting `--camera-only` performs the full sync. |

For [camera-only changes](../../../docs/build/v54.md#updating-native-v54-camera-support),
verify the backup, matching `camctl` and `oneios-camera`, stopped previously synced root,
`AVCaptureSession.plist.idroid-original` and **no pending V54 guest update**.
`phone ikernel sync-v54 --camera-only --camera-provider FILE --camera-lenses hal`
replaces **both profile and provider** from that original. Stop if authorized for only
the provider or if separate preparation is needed. Non-camera inputs are incompatible.

- `hal` requires enumeration. Default `auto` falls back to the measured SM-S928 map
  only on older S24 Ultra runtimes lacking inventory support. `s24` requests that map.
  Preparation preserves the current profile if HAL inventory is unavailable. Retry later.
  On S26 Ultra keep the ISP and rear wide profile matched for 4:3 Photo and fixed-rate video.
- The `cam3` stamp refreshes presets on existing roots. An installed or incoming
  input-capable iDroidAudio driver enables firmware microphone presets. Duplicated mono
  preserves stereo output but lacks the cinematic microphone array. Use
  `ONEIOS_IKERNEL_MIC=0` at sync or preparation to omit presets. Offline,
  `fwprep camera ROOT PROVIDER CAPABILITIES.json -microphone` retains them only for
  input-capable drivers. Full sync respects existing lens and format choices, stops on
  failed reads and skips concurrently changed preferences.

**Service policy.** Preparation and sync seed [ReplayKit](../../../docs/userland.md#screen-recording)
only without a codec choice. Manual sync rejects links, checks for changes, preserves
malformed overrides and existing metadata, and uses 0644 for new domains. Missing stock
[listeners](../../../docs/port-handoff/fwprep.md#screen-service-repair) come from
`System/Library/xpc/launchd.plist.orig`. Only actual restoration clears a prior disable.
Preserve local jobs, overrides, custom event dictionaries and Watch policy. If a required
job and its backup are missing, stop and preserve the root.

| Area | Restored or adapted |
|---|---|
| Sharing and UI | AirPlay, ReplayKit, [`rapportd`](../../../docs/port-handoff/airplay-services.md) (PairingManager), `deviceaccessd`, `coreduetd`, `biomed`, `searchd` and [`intelligentroutingd`](../../../docs/port-handoff/media-routing.md). With either cellular setting, `duetexpertd` and `mobileassetd` serve Add New Wallpaper, `passd` and `financed` serve Passbook widgets. |
| [Store and Music](../../../docs/userland.md#native-app-store-and-music-service-audit) | [Account jobs](../../../docs/userland.md#native-iphone-storefront-jobs), shared providers, subscription, library and download events. Screen Time gets `dmd`. Removes unresponsive v24/v25 H2 job unless locally changed or explicitly enabled. |
| System | v27 restores `com.apple.mobile.softwareupdated` on demand without changing Automatic Updates or requesting downloads/installation. `spaceattributiond` gets the per-app sizing device-tree condition. |

Base image, overlay and session config apply in order. Default cellular restoration
(CommCenter, mobile helper and CallKit listeners) requires `SM-S938*`, `pa3q` and `SM8750`
together. A matched S26 Ultra needs `s26-cellular=1`. Other phones need `native-cellular=1`.
`native-cellular=0` always disables it. A changed effective setting triggers refresh even
with an unchanged runtime. Preparation updates three overrides while preserving unrelated
ones, including after Data copy. The S25 Ultra migration has host checks only. After S26
full sync, check for required preparation. Sync removes the obsolete cell-data job but
leaves its executable, which triggers refresh, and omits the guarded dual-SIM adaptations.

Full sync copies the first usable Android `gsm.version.baseband` entry to `baseband_version`
and `/baseband` properties `baseband-firmware-version` and `firmware-version`. Empty and
`unknown` slots are skipped. With none usable, all three disappear even with an IMEI.
A rebuilt CLI clears older placeholders. These fields cannot prove network registration.

On stopped roots [`fwprep`](../../../docs/port-handoff/fwprep.md) also supports
`wifi -root DIR` (register in current location, `-remove` removes across all locations
and keeps other proxies), `locale` (legacy iPhone 14 GB region only), Mac registry
refresh of matching synthetic volume UUIDs, desktop defaults preserving choices and
`job -root DIR` (Mac Shortcuts stock listeners, `mac-4` pruning stamp).

### Home and recovery

| `phone ikernel` command | Conditions and rollback |
|---|---|
| `home ID…` | Saved one-based Dock, page and folder positions for requested bundle IDs only. No layout retained. Widgets can shift visual slots. |
| `companion [--allow-treble]` | Lists system bundle, matching containers and placements. Stopped, `--pin out/ikernel/guest` verifies the bundle and appends missing placements. `--restore companion-home.XXXXXXXX` uses the printed private backup and refuses later changes. Neither installs nor registers apps. |
| `rebuild-icons` | Stage a matching Android CLI first. Parks the entire [V54 icon cache](../../../docs/userland.md#persistent-icon-recovery) while stopped. `--restore` preserves replacements. |
| `repair-ambient-clock` | Parks broken [ClockPoster](../../../docs/userland.md#ambient-clock-recovery) privately after two matching crashes, missing ambient descriptor IDs and empty descriptor directories. Leaves SQLite alone. |
| `repair-setup-seed --allow-treble` | Flashed GSI only after migration. Requires prepared root and a 90-byte binary `com.apple.purplebuddy.plist` containing only `lastPrepareLaunchSentinel` (date and integer 1). Reapplies installer keys, preserving marker, metadata, activation, lock and other settings. Save the printed backup. Checks both hashes and refuses changes or repeat repair. |

### Stopped-root checks

Build signed tests and network tools with
`oneios-tool build ikernel guest --guest-parts tests,netbench --out out/ikernel`.
Use `oneios-tool phone ikernel COMMAND --from out/ikernel` with the installed kernel.
Guest checks validate programs, limit each to 30 seconds and remove temporary uploads.

| Command | What to check |
|---|---|
| [`clockcheck`](../../../docs/port-handoff/clockcheck.md) | 125/3 timebase, session identity, system and calendar services, 10 ms wait, two local conversions. Intervals and checks only, offline. |
| [`aiocheck`](../../../docs/port-handoff/boot45-playback.md) | Two 16 KiB writes to an unlinked file, list wait, reverse reads, data, gap, guards, reuse and completion. `aiocheck ok writes=2 reads=2 wait_ms=10 reuse=2`. |
| [`ipccheck`](../../../docs/port-handoff/idroid-c5efe1f5.md) | One semaphore post permits one wait. Check names after duplicating and dropping Mach send rights. `ipccheck ok permits=1 work_interval=retired audit_session=retired`. |
| [`backportcheck`](../../../docs/port-handoff/idroid-next.md) | Valid/invalid Mach handoffs, 8 GiB VM alignment, task headroom, local UDP, 6,000 kqueue cycles, then upstream `workgroup`, `once`, `kqclear`, `exitquiet`. `backportcheck ok handoff=1 alignment=1 memory=1 udp=1 queues=1`. |
| [`netbench`](../../../docs/port-handoff/netbench.md) | Pass parent of `bench/`. Verifies both binaries, removes uploads. Four 64 MiB loopback TCP downloads, Android before iKernel for each 16,384 and 65,536 byte receive size. Compare elapsed time and calls over repeated pairs. Excludes Wi-Fi and Internet. |

### Live native checks

Use `oneios-tool phone` before the following commands. Save private captures outside
timing runs. [Boot 40, S24 Ultra](../../../docs/build/diagnostics.md#native-phone-validation)
([PR 275](https://github.com/akshaynexus/OneiOS/pull/275)) verified 16 backup files,
paired netbench, V54 sync and first frame. The first screenshot produced no new PNG.

| Command | Conditions and evidence |
|---|---|
| `pull-log DIR --native` and `screenshot --out NEW.png` | Capture before returning. An awake upright SDR iKernel session with an updated runtime produces a new 0600 sRGB PNG from the compositor before panel calibration and brightness. Reserve `--photos` for explicit [Photos testing](../../../docs/port-handoff/native-screenshot.md) only. It injects Power + Volume Up in hosted or native takeover and leaves a copy. Full-Screen Previews can require manual saving. |
| `wifi throughput --save before.json` then `wifi throughput --since before.json --save during.json` | Start a foreground transfer between [samples](../../../docs/port-handoff/boot39-throughput.md), at least 100 ms apart on the same phone, boot, interface and session. Numeric JSON, interval wlan0 RX/TX Mbps and CPU load. TCP/UDP deltas include system loopback. Largest external socket can change. |
| `wifi lan` | Trusted LAN, 64 MiB PC to wlan0. [`--phone-listen`](../../../docs/port-handoff/boot42-lan.md) lets the PC initiate. |
| `wifi speed OUT --no-screenshot` | Internet, fast.com via Safari taps (`--safari 38 92` in percent, uncalibrated keyboard). Use `--no-open` for a manual start. `--seconds 45` (5–300), one-second wlan0 RX/TX, `speed.tsv`, `summary.txt` and `wifi.log`. Keep `--no-screenshot` to avoid a Photos gesture. Use `phone screenshot --out OUT/fast.png` separately. |
| `wifi bonjour` | Passive groups and UDP 5353 counts. After DHCP, `--browse` asks guest mDNSResponder on en0 for AirPlay and RAOP (`--seconds 5`, 1–30). Repeat `--receiver NAME` for exact ASCII case-insensitive local matches, otherwise counts. Timeout is inconclusive. [Discovery](../../../docs/port-handoff/airplay-browse.md) alone cannot establish pairing or playback. |
| `wifi p2p [--station IFACE] [--save FILE]` | Read-only staged `wifictl` radio, Wonder files and AirDrop verdicts, default wlan0. |
| `wifi wonder --seconds 30 --freq 2437 [--save FILE]` | Streams the temporary monitor for 1–600 s on 2437, 5220 or 5745 MHz. Supply `--country CC` for unknown driver country. Mismatches fail. |
| `sim status [--detail] [--save FILE]`, `sim esim` | Both slots, IPv4 uplink, hosted `wifi=cell` and One UI counts without identifiers. Unavailable fields stay unknown in takeover. Bidirectional `esim-check:` QMUX shows transport only. Check `ios_endpoint`, `settings_add_esim` and `add_esim` separately. [Provisioning remains blocked](../../../docs/port-handoff/esim-settings.md). |
| `sim probe [--slot 1] [--binary FILE] [--save FILE]` | Samsung `rild` AIDL IRadio v2 over Binder, slot 1, 2 or both. Optional temporary `cellctl` upload. `--live` queries callbacks only during takeover with `com.android.phone` stopped (`--timeout-ms 2500`). |
| `sim profiles --slot 1` or `--slot 2` | Exclusive S24/S25 Ultra takeover. Shared host eUICC enabled, disabled and unknown counts. No identifiers, profile changes or isolated guest eUICC. Host-tested only. |

Compare [`media-waits`](../../../docs/port-handoff/media-waits.md) only across matching
session and process start times. AirPlay TCP queues and timers omit addresses.
`--client NAME` adds one process's TCP and UDP queues (1–14 ASCII alphanumerics, dot,
hyphen or underscore). `--stacks` for playback and `--clock-stacks` for the clock daemon
write guest stacks asynchronously to the private host log. To check playback, open
[`media-sample`](../../../docs/port-handoff/boot45-playback.md)'s printed URL in Safari
on that phone. It serves a local 40 s, 48 kHz stereo WAV and removes the temporary adb
reverse mapping. Check contiguous bytes, then listen and seek after server exit.

## Native benchmarks

Use a live matching iKernel, GPU host and xnuhost. These commands inject **real input**.
Check the intended view, icon centers and safe dismissal first. Stop on unexpected UI.
Use `--unlock` only for a needed preliminary swipe. `--save FILE` saves the full session
log. Keep screenshots and diagnostics outside the measured interval.

### Continuous drag

```sh
oneios-tool phone ikernel bench --seconds 15 --hz 120 --step 36 --save drag.log
```

Default 6 seconds and 120 Hz clamp to 1–30 s and 10–240 Hz. `--step` uses 1–2900 raw
horizontal units per move. On Samsung 0–4095 axes the first leg starts at 3400, then
reversals clip at 600 and 3500. Steps 18, 36 (default) and 54 give 162, 81 and 54
moves per traversal. A flashed Mi A3 (0–720 X) can use `--allow-treble --step 6` or
`ONEIOS_IKERNEL_MODELS=Mi` with an explicit serial. The tool checks session PID,
logged device and ranges against sysfs and scales start, endpoints and unlock.

| Report | Interpretation |
|---|---|
| Injector | Host rate excludes finger-up and adb shutdown. Reports reversals, worst write lateness and whole missed slots. Over half a period late resets the deadline one period after that write, so runs can lengthen without bursts. Phone delivery and display FPS can differ. |
| GPU host | After unlock, complete nonoverlapping windows only. Discards first, last and receiver ten-second flip reports. Total frames sent / observed seconds, lowest window and timestamp, drops and release waits. Short runs can lack complete windows. Legacy counters can be `unknown`. Distinct present warnings over 50 ms are rate-limited across the gesture. |
| KMS | Successful commit timestamps returned by xnuhost, including gaps across reports. Count over 12.5 and 20 ms, worst gap, returns without commit. At 120 Hz a period is ~8.33 ms. Older hosts may report only send rate. No optical refresh or touch-latency proof. |
| Guest SwapEnd | Submission gaps over 12.5 ms and worst interval. KMS and guest clocks trim their own first and last reports. Maxima can refer to different frames. |
| Swap worker | Superseded frames in complete windows, peak selected-swap queue time and host present-call duration. Coalescing precedes scanout. Neither duration measures GPU execution. |

### Short transitions

1. Start on unlocked S24 Ultra Home. Set `CLOCK_XY` and `SETTINGS_XY` to confirmed raw
   `X,Y` touchscreen centers (0–4095), allowing for folders and widgets. Try one pair
   before repeating. Apps may resume from memory. A tap opens one, a bottom swipe
   returns Home. Control Center uses upper-right down and bottom up.

   ```sh
   oneios-tool phone ikernel transitions apps --icon "$CLOCK_XY" --icon "$SETTINGS_XY" --cycles 1 --save apps.log
   oneios-tool phone ikernel transitions control-center --cycles 2 --period-ms 2000 --save settled.log
   ```

2. Repeat `--icon` to alternate positions. Default `--cycles 6` accepts 1–30.
   `--period-ms 850` (650–3000) sets touch-down spacing. Use 2000 separately for settling.
   Timing begins after the touch device opens. Before each pair, missing or stale
   (>12 s) samples, case ≥42 °C or SoC ≥95 °C stop the test. Compare pre-run and
   subsequent readings. Five-second samples can miss peaks.
3. Score two half-open 600 ms windows per pair from device touch-down. At 120 Hz each
   fits 72 KMS commits. Worst gap and counts over 12.5 and 20 ms include both clipped
   edges. Missing timestamp coverage at either edge invalidates the score.
4. Check actual visibility against UTC capture time. Repeated content can still commit.

   ```sh
   oneios-tool phone pull-log --native out/session-logs/transition-guest
   oneios-tool phone ikernel transition-evidence out/session-logs/transition-guest
   ```

   Offline counts cover the **entire** supplied log. App round trips require main-display
   layouts, sometimes absent after the first Home event. A separate Control Center count
   requires SpringBoard's accessibility overlay, completed opening and closing animations
   in order, then disappearance of that overlay. Interruptions cancel the sequence.
   Counts can overlap. Never add them.

### Other workloads and diagnostics

- `phone benchmark report LOG [LABEL START END]…` accepts disjoint monotonic windows.
  `phone benchmark run OUT PHASE [PERCENT]…` drives prearranged S24 Ultra native
  120 Hz KMS or S25 Ultra display-helper workloads. Choose `idle`, `lock-wake`, `safari`,
  `apps` (`--app-dwell-ms 4000`), `audio` or `stutter` (Home flicks and app bursts,
  icon X Y). `--boot` requests boot and return only for S24 idle or lock-wake.
  Check [pending work](#preparation) first.
- `phone benchmark apple-account run NEW_DIR` performs one prearranged rejected sign-in
  on the S24 Ultra. Use only an authorized test account. After the Settings result,
  `apple-account collect DIR` limits logs to the attempt's UTC start. Use `--stopped`
  after returning from that session.
- `phone benchmark NAME OUT_DIR` runs the checks below. Use `--analyze DIR` instead
  of the output argument for offline classification. `--json` structures the verdict.
  `--no-screenshots` skips direct GPU captures. Confirm tap percentages (1–99), microphone
  consent and private storage before live runs.

| `NAME` | Controls |
|---|---|
| `apple-music` | `--mode radio` (18,19), `stream` (79,88.5) or `observe` (no tap). `--tap-xy X,Y`, `--dismiss-alert` (50,55.5), `--wait-secs 12` (1–30), `--dyld-cache MAIN`. `observe` rejects both tap options. Offline uses `ioslog.txt`, `xnuhost.log`, `sapd.log`, `sapd-health.json` and optional `bridge.log`. [Pass criteria](../../../docs/phone-benchmark.md#apple-music-radio-and-streams). |
| `voice-memos` | `--record-secs 4`, `--open-via spotlight` or `coords` with `--app-xy X,Y`, `--record-xy X,Y` and optional `--stop-xy X,Y`. Uses host and iOS logs. |
| `siri` | `--listen-secs 4`, `--trigger spotlight`, `side-button` or `coords` with `--siri-xy X,Y`. |
| `mic-suite` | Both microphone checks, `--siri-trigger` instead of `--trigger`, optional `--spotlight-result-xy X,Y`. |

`phone ikernel diag` reports controller FPS, last frame retirement, Samsung VRR, ALPM,
`vrr_lfd` requests/result and any `msm_drm` GNU build ID from
`/sys/module/msm_drm/notes/.note.gnu.build-id`. Zero means no new frames in sample.
LFD policy and counts cannot establish panel self-refresh. On direct linear AB24/XB24
scanout check `phone log --grep 'RGB changes:'` for asynchronous counts from up to
24 adjacent pairs. No pairs means no comparison. For stalls use `diag --stacks --save boot.log`.
Match Android top's last one-second TIDs with GPU-host stacks.

With iOS stopped, `phone ikernel cold-gpu-cache` parks default Mesa and Reims caches.
`cold-mercury-cache` parks only generated Mercury pair previews. Open Settings >
Wallpaper in the test session to regenerate. Saved pairs, other providers, descriptors
and shaders stay intact. After return use the corresponding command with `--restore`.
Trials remain separate. Mercury refuses another park until restoration. Retry interrupted
restoration with `--restore`.
