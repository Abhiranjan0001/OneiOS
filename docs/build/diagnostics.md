# Diagnose a native iKernel session

For an [existing installation](phone.md#boot-an-installed-system), select the authorized
phone with `ANDROID_SERIAL`. Keep logs, screenshots, stack traces and backups private.
Use a fresh directory for each attempt. A failed check does not authorize a repair.

## Check a live native takeover

1. Confirm the expected guest and engine. In a **live** session use
   `oneios-tool phone log --follow --markers --grep 'versions:|guest ready: first frame'`.
   Check for `engine ikernel` and the first frame. Verify the requested behavior separately.
2. Record `oneios-tool phone ikernel status`. Distinguish the standalone and takeover
   roots, live and saved service events, and current address, gateway and DNS status.
   The last 64 KiB of SAPD events and loopback readiness help diagnose service startup.
   They cannot confirm Store access. USB ring-buffer counts can include earlier boots.
3. Capture the [native log](../port-handoff/native-pull-log.md) before return. For this
   24B156 example, keep the main cache and its siblings together. Omit `--dyld-cache`
   if unavailable. `--keep` preserves `native/db/` for offline analysis even on a decode error.

   ```sh
   umask 077
   mkdir -p out/private
   MAIN=out/dsc-24B156/dyld_shared_cache_arm64e
   oneios-tool phone pull-log out/private/native-boot --native --dyld-cache "$MAIN" --keep
   oneios-tool ioslog show out/private/native-boot/native --boot last --dyld-cache "$MAIN" \
     --proc SpringBoard -o out/private/native-boot/springboard.txt
   ```

4. Confirm the traces belong to the current boot. `--native` selects Persist and Special
   files newer than `session/xnuhost.pid`, plus metadata. Host decoding writes
   `ioslog.txt`, health, keyboard and haptics reports. Keep evidence of failures.
5. For an authorized takeover test, use `oneios-tool phone return` and verify
   [Android recovery](../../oneos/recovery.md). After a crash or return, capture with
   `oneios-tool phone pull-log DIR --native --stopped` before another switch replaces the
   PID and exit record. Do not combine native selection with `--live` or `--boot`.

**Without a hosted image**, [switch validation](../../tools/oneios-tool/crates/oneios-phone/src/phone.rs)
requires all of `image/`, `image.conf`, `image.ids` and `image.sha256` absent,
`ONEIOS_IKERNEL_WITHOUT_IMAGE=1` in the installed switch script, and a ready,
verified iKernel iOS 24B156 or 24C69 root. Partial stages still require image checks.
`phone image-check` always requires the hosted image. This exception has host coverage only.

After an unexpected exit, run `oneios-tool phone ikernel status` promptly and match
the `Android kernel OOM` lines to the process's Linux host PID and exit time. The
buffer can include other sessions and Android processes, and Linux reuses PIDs. Up
to three recent victims show a kernel timestamp in seconds when available and total
RSS in KiB with its anonymous, file and shared parts. Process names and raw kernel
messages stay on the phone. A `SIGKILL` alone cannot identify the cause, and a
missing match cannot rule out an OOM kill.

### Select a symptom

| Symptom | Check and interpretation |
| --- | --- |
| Receiver absent | `oneios-tool phone wifi bonjour` checks memberships and UDP 5353. After DHCP, `oneios-tool phone wifi bonjour --browse --seconds 6 --receiver 'Example TV'` tests [AirPlay and RAOP discovery](../port-handoff/airplay-browse.md) on en0. Repeat `--receiver` for exact names. Test pairing and playback separately. |
| Slow download | Save `oneios-tool phone wifi throughput --save out/private/start.json`. During the transfer run `oneios-tool phone wifi throughput --since out/private/start.json --save out/private/end.json`. Use the same boot, session and interface ≥100 ms apart. [Counters](../port-handoff/boot39-throughput.md) include all wlan0 traffic and system-wide TCP/UDP including loopback. |
| Local network | On a trusted LAN, `oneios-tool phone wifi lan` sends [64 MiB](../port-handoff/boot42-lan.md) from host to wlan0. The phone connects by default. `--phone-listen` reverses connection setup only. |
| eSIM | Compare `oneios-tool phone sim esim` under One UI and takeover. `guest_qmux=bidirectional` proves modem traffic. [Provisioning](../port-handoff/esim-settings.md) remains blocked. |
| Playback stall | Compare [`oneios-tool phone media-waits`](../port-handoff/media-waits.md) before and during the stall. Match PID and start time. `--client YouTube` or `--client Music` adds queue snapshots. Use `--stacks` for mediaplaybackd or `--clock-stacks` for clocksyncd. Save the private host log after the dump. |
| Safari buffering | `oneios-tool phone media-sample` serves a 40 s stereo WAV over temporary adb reverse. Open its loopback URL. `contiguous_bytes=7680044` proves socket delivery. Check [playback and replay](../port-handoff/boot45-playback.md) separately. |
| Display contents | For an awake, upright SDR iKernel guest, `oneios-tool phone screenshot --out out/private/current.png` writes a private sRGB PNG before panel calibration and brightness. Capture outside timing runs. Reserve `--photos` for explicit [Photos tests](../port-handoff/native-screenshot.md). |
| USB | Check [USB mux prerequisites and rollback](../usb.md) before changing the runtime, scripts or `usb-mux.on`. |

### Flashed standalone GSI

Use `oneios-tool phone gsi service status` on the running GSI. Start and stop requests
are asynchronous. Check init state after each request. See [Mi A3 evidence and Turnip
presets](../laurel-sprout.md) and [GSI service recovery](../../tools/oneios-tool/commands/gsi.md#service-recovery).
A service stop leaves slot choice and bootloader rollback intact.

- `oneios-tool phone pull-log out/private/gsi-boot --keep` selects current native logs
  automatically, including after service exit. Save `oneios-tool phone log --save out/private/gsi-host.log`.
  A reset can lose buffered traces. After `GSI held after TZ-xpu-uio reset`, capture
  `--native --stopped` before restarting. The guard has a PID but no guest. The reader
  uses adjacent launch records in `treble-init.log` to isolate the interrupted launch.
- For a stall, locate the Linux PID with `oneios-tool phone procs --seconds 0`.
  Names truncate at 15 bytes. A two-second sample excludes exited children from the
  interval total. `oneios-tool phone gsi stacks HOST_PID` requests SIGPWR stacks for
  launchd or a direct child. Look for `ikernel: thread` in the private log.
- Only for authorized loop recovery on verified slot B, use
  `oneios-tool phone -s SERIAL gsi recover --slot b --pstore out/private/console.log`.
  This waits once for root adb, verifies the service, requests a stop and can save
  up to 4 MiB to a new 0600 file. Check status again. Init can restart the service.

## Native phone validation

[S24 Ultra Boot 40](https://github.com/akshaynexus/OneiOS/pull/275) verified 16 rollback
files and both netbench pairs before and after the update. V54 DNS, camera, Island,
companion and launchd synced. The guest reached first frame. Two current traces decoded
and all three reports were written. The first capture produced no PNG. Exact receiver
suffixes raised discovery from one match to two, including one RAOP service. QMUX was
bidirectional with eSIM provisioning blocked. Camera preview, Island layout and
AirPlay playback remained unverified. See the [original record](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/build/diagnostics.md#native-phone-validation).

## Native companion icon

`oneios-tool phone ikernel home com.apple.mobilesafari` reads the saved SpringBoard
layout for up to 32 requested IDs. Positions are one-based. `mixed-layout` means
earlier non-icon entries prevent direct grid mapping. A missing placement alone cannot
establish whether an app is installed.

1. On a named flashed GSI run `oneios-tool phone ikernel companion --allow-treble`.
   This read-only check covers `/Applications/OneiOS.app`, matching user containers
   and saved placements. Check LaunchServices registration independently.
2. Only to pin a verified system companion missing from saved Home pages, request
   `oneios-tool phone gsi service stop`. Confirm stopped status and run
   `oneios-tool phone ikernel companion --allow-treble --pin out/ikernel/guest`.
   The tool compares executable, plist and both icon hashes. It appends a page only
   to affected `IconState.plist` or `DesiredIconState.plist` layouts, retaining Dock,
   folder and page positions.
3. Save the private `backup=companion-home.XXXXXXXX` name. Recheck placement after
   the authorized service start. To undo, stop and verify again, then run
   `oneios-tool phone ikernel companion --allow-treble --restore companion-home.XXXXXXXX`
   using the printed name. Restore refuses changed layouts. Host simulation covered
   synthetic layouts only.

## Native display and service diagnostics

Compare `oneios-tool phone ikernel diag --stacks --save out/private/boot.log` before
lock, during AOD and after wake. Match thread IDs across the one-second worker
sample and stacks. Compare SDE retirement, controller FPS, VRR, ALPM, `vrr_lfd`
requests and limits, and the `msm_drm` build ID when available. Internal OLED
refresh requires separate measurement.

On linear AB24/XB24 direct windows, use `oneios-tool phone log --grep 'RGB changes:'`
after the dump. Compare equal and <1% changed frame pairs before input and during
a drag. Zero pairs are inconclusive. This temporary comparison adds CPU and memory
traffic without saving screenshots. Run timing tests separately.

### Measure an authorized interaction

- [Continuous drag](../../tools/oneios-tool/commands/native.md#continuous-drag)
  injects real input. Compare injection rate, complete GPU windows, KMS commit gaps,
  guest SwapEnd and worker queues separately. Boot 35 host replay reproduced
  2,861 frames in 27.20 s (105.18 FPS) and 2,747 in 28.14 s (97.62 FPS). The six
  later lock warnings fell outside both gestures.
- [Short transitions](../../tools/oneios-tool/commands/native.md#short-transitions)
  require safe, visible icons and verified touch coordinates. Start with one pair.
  Stop for an unexpected view or missing thermal evidence. Keep the 42 °C case and
  95 °C SoC stops. Evaluate actual transitions against the UTC guest timeline.
  Repeated content can sustain 72 commits per 600 ms at 120 Hz. Control Center
  overlay and layout counts can overlap. Never add them.

### Reversible comparisons and repairs

With iOS stopped, preserve original paths and receipts. Use the matching host and
Android CLI. Run only the operation authorized for the symptom.

| Symptom | Operation and recovery |
| --- | --- |
| Suspected shader cache issue | Compare `phone ikernel status` before and after. KiB and completed pipeline counts show persistence only. `oneios-tool phone ikernel cold-gpu-cache` parks default `mesa_shader_cache` and `reims-vgpu-rt` under `data/.cache/.oneios-warm`. Restore after return with the same command plus `--restore`. Keep trial files separate. |
| Stale Mercury pair previews | `oneios-tool phone ikernel cold-mercury-cache` parks only generated `versions/0/scratch/SnapshotCache.cachedb` directories from PosterBoard store 61 under `.oneios-mercury-previews`. Check Settings > Wallpaper. Use `--restore` after return or an interrupted move. |
| Stale V54 icons | [Rebuild and restore the icon cache](../userland.md#persistent-icon-recovery). |
| ClockPoster descriptor crash | [Back up and repair the ambient clock](../userland.md#ambient-clock-recovery). |
| First-boot setup lost | Check the [stopped-root repair](../../tools/oneios-tool/commands/native.md#home-and-recovery) for a 90-byte sentinel-only `com.apple.purplebuddy.plist`. Preserve the printed backup. A changed or already repaired file must be refused. |
