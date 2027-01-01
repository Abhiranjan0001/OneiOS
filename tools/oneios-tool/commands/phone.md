# Phone command reference

[CLI reference](../README.md) · [Boot an installed system](../../../docs/build/phone.md#boot-an-installed-system) ·
[Native V54 updates](native.md#native-v54-update-and-rollback-files) · [Treble GSI](gsi.md)

Use `oneios-tool phone` for one operation on an authorized target. For an ordinary boot,
keep the installed engine, image, guest Data, settings and add-ons.
The tables list alternatives. A failed check is a reason to stop writes and keep logs.

## Phone

1. Identify the target with `adb devices -l`. Use `oneios-tool phone --serial SERIAL status`
   or `export ANDROID_SERIAL=SERIAL`. The adb client refuses ambiguity and states other
   than `device`. Adb-backed `ikernel` commands require an explicit target even for one phone.
   Their default model guard is `SM-S928`. See [model selection](native.md#phone).
2. Confirm root, model, app, session, boot-screen step, engine and build.
   `status` reads `oneios_root.sh status` or the standalone Treble slot, live PIDs and logs.
   A retained `session/xnuhost.pid` alone proves nothing. The session check verifies
   `/proc/PID/cmdline`. `status --watch` refreshes every 5 s by default, until Ctrl-C.
3. For a stopped installation, record `phone sums` on hosted XNU or `phone ikernel status`
   on native. Resolve mismatches before continuing. Native `staged` and `root` describe
   the separate standalone guest. `native takeover: root present` checks only for launchd.
   `sums` needs a hosted kernel pair, manifest and `data.seed` record. It refuses live sessions.

Root operations check UID 0 through `su` or root adbd (LineageOS on Mi A3, `sh -s`).
Recheck KernelSU after a restart. Use named diagnostics. A recursive sysfs or procfs
walk caused a kernel panic on 2026-11-12. [Shell argument checks](../crates/oneios-phone/src/adb.rs)
restrict stage words to ASCII letters, digits and `._+-/,@`, with no leading hyphen,
empty path component or `..`. `STAGE` below means `/data/local/tmp/oneios`.

### Boot and return

These steps apply to **hosted XNU and iKernel**. Confirm the configured engine before
`phone preflight`. For [Gunyah](components.md#gunyah-preflight-and-return), full
preflight can install, repair or load a hugepage module and reserve RAM. Its KMS
sentinel uses both volume keys for 1.5 seconds and normally returns by reboot.

1. Confirm the existing Data store. [Hosted startup](../../../runtime/xnuhost/src/blk.rs)
   can create a missing one. With iOS stopped, run `oneios-tool phone preflight`
   and `oneios-tool phone image-check` when hosted files exist. On native iOS also run
   `oneios-tool phone ikernel prepare-v54 --check`. **Read the reason even with `PREFLIGHT OK`.**
   `local image` or `Apple device tree download required` means first install,
   `interrupted V54 selection` means recovery and `V54 guest update` can replace components.
   These differ from routine storage or Android label refresh. [Stop before a switch](native.md#preparation)
   if the work exceeds the request. A later refusal does not undo preparation.
2. Run `oneios-tool phone switch` only when the CLI resolves the requested guest,
   engine and mode. It sends no app-only overrides. Check the
   [actual launch path](../../../docs/build/phone.md#boot-an-installed-system).
   The launcher uses BusyBox
   `setsid` and `oneios_root.sh switch VERSION_CODE 1`. It reads `com.akshaynexus.oneios`
   first, then legacy `com.fahadali.oneos`. `--version-code N` overrides that lookup.
   `@@REFUSED`, `@@ERROR` or `@@USAGE` fails with status 1. `@@OK switch` or a new
   `switch.log` epoch within 15 s confirms only that the request started.
3. Follow `oneios-tool phone log --follow --markers --grep 'versions:|guest ready: first frame'`.
   Check the engine, first frame and requested behavior. Preserve logs on failure.
4. To end the session, run `oneios-tool phone return`. Confirm a fresh
   `One UI restored in place`, corresponding `inplace` outcome and responsive Android.
   Report an early abort or failsafe reboot separately. With no session, success can
   print an **old** `return.outcome`. With a live session the command writes
   `session/return.request`, optionally with `--note TEXT` (ASCII letters, digits,
   spaces and `.:_-`), and checks new `return.log` bytes every 2 s. After `--timeout`
   (default 180 s), exit 1 includes the log tail and warns of lost adb. A failsafe
   restart may require root again.

The base `return-graceful-ms=0` gives the guest no shutdown interval. Profiles and
explicit settings can change it. The [return script](../../../runtime/scripts/oneios_return.sh)
allows xnuhost 20 s after SIGTERM before forced cleanup. During Android takeover the
[battery safeguard](../../../runtime/scripts/oneios_switch.sh) requests return at 55 °C
and holds a 60% CPU ceiling or a stricter active cap until return, regardless of case temperature.

**Native without a hosted image.** Only when `image/`, `image.conf`, `image.ids` and
`image.sha256` are all absent can `switch` skip the hosted check. A regular, unlinked
`oneios_switch.sh` must advertise `ONEIOS_IKERNEL_WITHOUT_IMAGE=1`. Status must report
`@@RESULT engine ikernel 1 1`, iOS, installed `24B156` or `24C69`, `@@RESULT ready 1` and
`@@OK status`. The app repeats full preflight. Host-tested only. Partial stages and links
still trigger image verification. Preserve them. `image-check` requires a hosted manifest.

### Hosted patches and rollback

Confirm hosted XNU and return to One UI first. Follow the [staging and readback guide](../../../docs/phone-staging-flow.md).
Use a private ignored parent. Store checksums outside patch and backup directories.
Check the [scope of the requested update](../../../CLAUDE.md#existing-phone-installations).
Use new backup directories. Commands below follow `oneios-tool phone`.

| Scope | Save and restore | Apply |
| --- | --- | --- |
| Kernel pair | `pull-kernel BACKUP_DIR` verifies copied bytes against staged sizes, SHA-256 and records. Restore with `manifest BACKUP_DIR --stage`. | Put only matching `kernel.kc` and `kernel.kc.hashes` in `PATCH_DIR`. Preview `manifest PATCH_DIR`, then use `manifest PATCH_DIR --stage`. |
| Existing boot add-on | `addon --backup ADDON_BACKUP` requires a sidecar and owner trust. Check for intervening trust changes before restoring both with `manifest ADDON_BACKUP --stage`. | `addon FILE` replaces the entire sidecar. Use matching `FILE.cdhashes` or `--cdhashes LIST`. Stop unless the list belongs to this build and the payload preserves unrelated components. The CLI checks syntax only. |
| Runtime | Retain the original package or complete installed copy. Restore with the corresponding staging mode. | `stage runtime DIR` imports an unpacked package. `stage runtime-asis DIR` recomputes sizes and hashes. Both stage the full `runtime.json` list and modes, retaining supplied metadata. A selective backup is insufficient. |
| All runtime plug-ins and existing SAPD | Preserve the matching old runtime, add-on, trust and public kit. The two placements commit separately. | Only for this combined scope, stage the matching runtime, then `refresh-addons --sapd-kit DIR` with a trusted unpacked kit and SAPD already installed. |

For an absent sidecar, plan first-install rollback separately. For a native binary, use
[ikernel update](native.md#native-v54-update-and-rollback-files). For hosted patches or rollback,
repeat the appropriate backup into a **fresh** directory. Compare the pair or sidecar
byte for byte with intended files and check owner-trust changes. Run `sums`,
`image-check` and `preflight`. Stop on any mismatch.
`sums` hashes the kernel, hash list, manifest and present legacy and separate configs.
It prints the recorded `data.seed` line, `runtime.conf` and `runtime.sha256`.
`image-check` compares `image/manifest.json` with `image.sha256`, skipping both mutable
`xnuhost.conf` paths. It rereads neither payload bytes nor unlisted sidecars.
[Full preflight](../../../runtime/scripts/oneios_switch.sh) hashes runtime files, verifies image
file identities and by default rehashes image files smaller than 64 MiB.

[Boot add-ons](ios.md) must be `NGPUADD2`, at most 64 MiB. `addon` requires a listed
`overlay/userland/owner-trust.json`. It sorts and deduplicates the `CDHASH NAME` entries,
preserves other keys and stages trust, manifest and `image/kernel.kc.gpuaddon`.
Hosted patches 0031 and 0090 write the payload into Data on the next boot without reseeding.
`addon --remove` deletes the sidecar and its list entries. It leaves owner trust and
previous Data writes intact. Kernel unions revert to seed directories.

[Combined refresh](../crates/oneios-phone/src/refresh_addons.rs) checks the image before
and after, verifies 12 public files from the kit (for example `out/release-local/VERSION/kit/stage`),
runs OneOS `addon-merge replace` then `sapd-place` and replaces public files.
Private `sapd-home` remains on the phone. If interrupted, inspect partial changes before
retrying the same authorized refresh or restoring saved files.

### Manifest and stage behavior

- `manifest DIR` starts from the phone's manifest. It prints JSON or writes `--out FILE`.
  `--stage` also installs the files and checks the result. Unchanged entries must agree with
  stored hashes. Key order and two-space indentation support OneOS `manifest_rekernel`.
  Hashes stream in blocks, including for images above 10 GiB.
- New paths are restricted to the boot sidecar, session config and
  `overlay/userland/` subtrees `corefp`, `sapd`, `bin`, `addons`, `services.d` and `enabled`.
  Top-level `xnuhost.conf` and the sidecar stay outside normal manifest updates.
  A missing `overlay/userland/xnuhost.conf` can enter in sorted order for v0.1.54 images
  and OneOS ≤0.5.104. Use [phone conf](#settings-and-apps) for settings.
- **OS replacement has wider effects.** Despite the short help, a local `manifest.json`
  can supply complete matching entries, including APFS UUIDs, and `os`, `version`, `build`,
  `device`. This requires at least one matching `os`, `systemos` or `app` role and matching
  SHA-256 for all staged files it lists. Otherwise old OS fields remain.
  On S24 Ultra (2026-12-04), a 27.2.1 `os.img` with 27.0.1 volume metadata waited for a missing disk.
- `stage image DIR` replaces supplied paths and updates `image.sha256` and `image.ids` when
  both `image/` and `image.conf` exist. Otherwise it attempts a first import and needs a
  whole set with manifest. It can report a post-stage mismatch as a **warning**.
  Stop on partial installations or warnings. Stage and manifest operations can leave partial
  writes. Only import when authorized. The first import uses `begin`, `receive`
  with manifest sizes and hashes, then `finish image`. It removes pushed files after receipt
  (YumikoHayamato/OneiOS `1fadd759`).
- Both runtime modes use `begin/receive/finish`. The ten `finish` fields are `runtime`,
  file count, version, session ABI, xnuhost, comma-separated image formats, placeholder,
  kernel build ID, SHA-256 and XNU (last three `none` when absent, OneOS `53abb04`).
  A failed transfer can leave files in `/data/local/tmp/oneios-stage-tmp`. Staging clears
  that temporary directory first.

**Cleanup is separate.** `prune` previews candidates on a ready, stopped `24B156` V54
installation with no active mounts or imports. `prune --apply NAME ...` rechecks exact names
and deletes only approved files. Eligible DMGs must match live images byte for byte.
Other candidates include inactive kernel records and an empty `tmp-bundle`.
Deleting `kernel.prev` discards **Restore kernel**. Preserve that fallback unless explicitly
asked to remove it. The staged image, guest, Data, settings, DeviceTree and return files remain.

### Settings and apps

Save the current configuration before writes. `conf show` also works during a session.
Writes require iOS stopped and affect the next session. `STAGE/config/xnuhost.conf` maps
to read-only `/data/config/xnuhost.conf` and overrides legacy image settings.
App overrides take precedence where supplied. Native iKernel forces takeover and DRM.
Writes use atomic rename,
root ownership and mode 0644 under a 0700 directory. No manifest or image list changes.

| After `oneios-tool phone` | Effect |
| --- | --- |
| `conf set KEY=VALUE ...`, `conf unset KEY ...` | Validate against the [catalog](configuration.md), edit or remove keys. |
| `conf push FILE`, `conf clear` | Replace the configuration or remove it entirely. `--force` on push ignores catalog errors. Restore the original file or remove only your overrides. |
| `identity show` | Shows profile, ECID, derived UDID and phone IMEI. Serial, MLB, IMEI and UDID are masked to the last four unless `--reveal`. Keep output private. |
| `identity generate` | Uses host randomness for a 10-character serial, 17-character MLB and `MXXXXrr/A` model. Sets UDID version 2 unless `--no-udid`. `--force` changes an existing identity. |
| `identity imei --from-phone`, `identity imei VALUE` | Saves a Luhn-checked IMEI. Android `iphonesubinfo` calls 1 and 2 need root, no SIM. `identity clear` removes all `identity-*` settings. |
| `system-apps prepare-upgrade`, `system-apps restore` | Hosted 0123 requests stock app migration or LaunchServices registration rebuild on next boot. Check apps, return, then `system-apps clear` to remove the request. |
| `shell`, `shell id` | Interactive, piped or single-command SSH via temporary adb forwarding. Check [host keys](../../../docs/building.md#oneinstaller-and-ssh-on-the-running-guest). |
| `oneinstaller install FILE.ipa`, `oneinstaller uninstall BUNDLE_ID` | Live guest SSH and `/var/jb/bin/oneinstaller` required. Default custom method, optional `--installd`. Install `--force` replaces a conflicting app. |
| `install-ipa FILE.ipa --ios-udid UDID` | Uses host `ideviceinstaller` on an explicitly selected, paired USB iOS device. Requires a signed, provisioned IPA. This operation is outside adb. |

### Capture a session

`phone log --list` shows [named logs](../crates/oneios-common/src/logs.rs) and earlier
`logs/xnuhost-EPOCH.log` files with sizes and times. `--file` accepts `xnuhost` (default),
`ioslog`, `treble-init`, `switch`, `return`, `outcome`, `display`, `bootui`, `cpu-cap`,
`watchdog`, `usb` and `musicbridge`. Where two paths exist, newer Treble `logs/` files supersede OneOS
`session/` or `control/` files. OneOS wins ties.

```sh
oneios-tool phone log --follow --markers --save-auto
oneios-tool phone log --file cpu-cap --tail 50
oneios-tool phone ioslog --follow --grep SpringBoard
oneios-tool phone log --file musicbridge --tail 100
oneios-tool phone log --file musicbridge --save out/private/radio.log
```

`--file musicbridge` selects the newest regular
`<UUID>/tmp/oneios-music-bridge.log` in the native app data directory. Each read
verifies the open file's path and rejects links. For this log `--save` and
`--save-auto` create a new mode `0600` file, reject existing files and symlinks and
include lines hidden by display filters. `--tail 0` checks access and prints no
lines. With `--follow` it starts at the end.

- `--save FILE` and `--save-auto` (`out/session-logs/DATE/live-HHMMSS.log`) keep **all**
  lines read. `--since SECONDS` uses the log's `[seconds.millis]` clock.
  `phone ioslog` streams `oneios-oslog` over `/dev/oneios-oslog` (`OB_CH_OSLOG`)
  and also accepts UTC or RFC3339.
- `--follow` ignores the prior session until the current log appears (about 40 s after switch).
  After an adb drop it reconnects in 1–5 s, resuming after the last complete line if inode,
  first line and length agree. The descriptor follows one file at a time. Replacement
  checks every 2 s restart from the beginning on rotation or truncation.
- Ctrl-C ends a follow with status 0. `--analyze` then runs [timeline and stack summary](log.md)
  on the captured lines. Stacks require `ONEIOS_DSC_INDEX` or `out/dsc-index/latest`
  in the current or main checkout.

Repeat `--grep REGEX` or combine [named filters](../crates/oneios-phone/src/log.rs).
Any match prints the line. No filter prints everything.

| Filter | Signatures |
| --- | --- |
| `--markers` | Once per boot for xnuhost, kernel, Darwin, BSD root, init, launchd, backboardd, SpringBoard and ready, plus panic and end lines |
| `--panic` | `panic(`, truncated guest panic headers, `xnuhost !!`, `xnuhost E`, `kernel fault`, `sheng-exc`, `sheng-exit`, `crashed:`, stopping and exit lines |
| `--display` | `oneios-display`, `sheng-vsync`, `ONEIOS BACKLIGHT`, `ONEIOS ALS`, `oneios-swap`, `displayctl`, `brightctl` |
| `--gpu` | `oneios-gpu`, `sheng-gpu`, `oneios-adreno`, `kgsl` |
| `--wifi` | `ONEIOS WIFI`, `oneios-wifi`, `sheng-wifi`, `oneios-net`, `wifictl` |
| `--hid` | `oneios-hid`, `ONEIOS HAPTIC`, `oneios-haptic`, `ONEIOS VIBRATOR`, `oneios-actuator`, `haptics:`, `DroidVMAudio:` |
| `--mem` | `oneios-swap`, `oneios-fault-around`, `oneios-gpu-memory`, `memorystatus`, `jetsam`, `vm_pageout`, `low swap`, `Too many corpses` |
| `--pen` | Host and guest `pen:`, `droidvm input /arm-io/input-1` and `oneios-hid: virtio-input:` |

### Export one boot

Use a fresh private directory. [Analyze saved logs](ioslog.md) in `ioslog.txt`,
`ioslog-health.txt`, `ioslog-keyboard.txt` and `ioslog-haptics.txt`.
Use [pull-data](transfer.md) only for the full store.

| After `oneios-tool phone` | Source |
| --- | --- |
| `pull-log DIR` | Hosted runtime decodes the newest APFS checkpoint and sends gzipped text. Select `--boot last` or a UUID prefix. With an open session and no current entries, it can fall back to the live stream. `--live` reads it directly. `--keep` retains the phone gzip. |
| `pull-log DIR --native` | Live iKernel Persist and Special traces newer than the PID record, decoded on the host. `--dyld-cache MAIN` uses matching siblings. `--keep` retains `DIR/native/db/` even after decode failure. `--stopped` selects the terminated session before the next switch. Native conflicts with `--boot` and `--live`. |
| `pull-log DIR --native --apple-account` | Only account logs and the sign-in report. `--since UTC` limits the interval. |
| `pull-log DIR` on a flashed GSI | Automatically selects native traces for the latest launch, including after exit. Check [GSI recovery](gsi.md#service-recovery) if held after reset. |

For hardware and input see [session controls](session.md), [benchmarks](native.md#native-benchmarks)
and [MCP](mcp.md). For local `sums`, `log-list`, `log` and `cpu` without adb, see
[serve](serve.md#the-commands).

### Evidence and limitations

On 2026-11-12 a Mac and SM-S928B exercised status, runtime 0.1.7, image staging, sums,
check, switch and log commands. An unrelated `24A446` manifest (`data.seed` `58db87e4`
versus `f201d6ca`) ended a session 2 s after One UI stopped with
`trust caches of /data/image: a file of the image set is not the one manifest.json lists`.
The corrected manifest matched 21 entries. On Nov 22, 615,713 entries crossed adb as 11 MB
in 9.4 s versus 0.8–2.8 GB and about 7.5 min for the full store.

On Nov 30, Mi A3 root adbd worked for `status`, `conf push` and `pull-log`.
The original `addon` and host matching checks used stand-ins.
[Comparison results](migration.md) and the [full host and phone record](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/tools/oneios-tool/commands/phone.md)
separate synthetic sessions from device observations.
