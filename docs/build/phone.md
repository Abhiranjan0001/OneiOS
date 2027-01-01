# Inspect or boot an installed system

[Build guide](../building.md) · [Component updates](../../CLAUDE.md#existing-phone-installations) · [Recovery](../../oneos/recovery.md)

<a id="6-on-the-phone"></a>
## Boot an installed system

This procedure covers hosted XNU and iKernel iOS. For a Gunyah installation, read
[VM readiness and return](../../oneos/startup.md#4c-gunyah-readiness) before checking
the stage. Its preflight can load modules and reserve memory.

A normal boot uses the existing engine, guest, image and Data. Skip all build, installation
and staging steps. **Stop if a check fails or proposes work outside the request.**

1. With One UI running, identify the authorized phone. Replace `SERIAL` with the exact
   device ID. The native CLI requires it even with one phone attached.

   ```sh
   adb devices -l
   export ANDROID_SERIAL=SERIAL
   oneios-tool phone status
   ```

2. Confirm the engine, guest, session mode, build and readiness. Inspect any open session.
   [CLI switching](../../tools/oneios-tool/crates/oneios-phone/src/phone.rs) sends only
   `switch VERSION_CODE 1`. It omits app overrides for takeover, engine and `ikernel-metal`.
   Check [configuration resolution](../../oneos/startup.md#session-mode-and-takeover).
   The [manager’s Switch action](../../oneos/startup.md#cli-and-manager-launch-paths)
   may stage boot files and refresh add-ons before root preflight. Never use it as an
   automatic fallback. Stop on ambiguity or out-of-scope writes. With iOS stopped,
   run all applicable checks below.

   | Installation | Checks |
   | --- | --- |
   | Hosted image present | Run `oneios-tool phone sums` and `oneios-tool phone image-check`. Verify the expected kernel pair and seed record. Stop if the existing Data store is missing, damaged or belongs to another seed. [Hosted startup can reformat it](../../kernel/patches/oneios-hosted/0004-README.md). |
   | Native iPhone18,2 | Run `oneios-tool phone ikernel status` and `oneios-tool phone ikernel prepare-v54 --check`. The `staged` and `root` fields describe standalone files. `native takeover: root present` only locates `launchd`. |
   | Additional checks for image-free native boot | Expect a verified `24B156` or `24C69` root, a compatible switch script, and no `image/`, `image.conf`, `image.ids` or `image.sha256`. Even a dangling link triggers hosted checks. Preserve partial installs and investigate. |

   ADB-backed `ikernel` commands default to models starting with `SM-S928`. For another
   authorized, supported target, specify its exact prefix, for example
   `export ONEIOS_IKERNEL_MODELS=SM-S938` for the Galaxy S25 Ultra. This guard applies to the CLI.

3. Check both volume keys, at least 2 GiB free on `/data` and readable battery values
   below 42 °C and at least 30% charge (less only if Charging or Full).
   For a matching CLI path, run `oneios-tool phone preflight`. It checks the top-level
   `oneios_switch.sh`. Before launching, the manager can replace both switch and return
   scripts from the verified runtime. Confirm the effective scripts and read any
   `iKernel root needs preparation before takeover` reason. Even `PREFLIGHT OK`
   can precede [writes](../../runtime/scripts/oneios_switch.sh) that a later refusal leaves in place.

   | Preparation result | Effect of switching |
   | --- | --- |
   | `iKernel root ready` | The installed root passed the loader check. |
   | `refresh iOS storage` or `refresh Android labels` | Routine capacity or SELinux maintenance on the existing installation. |
   | `local image`, `Apple device tree download required` or an Apple firmware download | First installation. Stop on a boot-only request. |
   | `V54 guest update` | Replaces guest components. Confirm update scope and [backups](v54.md#update-a-stopped-native-v54-root) first. |
   | `interrupted V54 selection` | Recovery of a root and disk exchange. Preserve both pairs and the journal. Stop before recovery. |

4. Only for a confirmed CLI boot with no unexpected changes, run
   `oneios-tool phone switch`. Use `oneios-tool phone log --follow --markers` to confirm
   a first frame. Hosted `guest ready: first frame` can report an all-black timeout.
   Verify visible content, input and the requested behavior separately. A switch
   acknowledgment only means startup began.
5. For return, hold both volume keys for three seconds or use `oneios-tool phone return`.
   Check for a **fresh** `One UI restored in place`, an `inplace` outcome and responsive Android.
   On failure [collect logs](../agent-workflows.md#phone-diagnostics) before another switch.
   Do not reinstall, clear a partial root or change engines to make a check pass.

## Restart native iOS while One UI stays stopped

After a first frame on a compatible switch script, `oneios-tool phone restart-ios` restarts
the guest. For an explicitly requested test, add `--patch out/ikernel/bin/ikernel`.
Repeat `--patch` for trusted Android ARM64 binaries named `ikernel-gpuhost` or `xnuhost`.
Check the relaunch and a new first frame with
`oneios-tool phone log --follow --grep 'restarting native|session patch|guest ready'`.
Return to discard session mounts. [Persistent updates](v54.md) are separate.

## Set the built-in speaker level

After native iOS returns (`control/state=returned`), `oneios-tool phone ios-volume`
reads the [existing preference](../../tools/oneios-tool/crates/oneios-phone/src/ios_volume.rs)
in the standard `ikernel-root`. Save the value first. Writes accept whole percentages
0–100 only. Preserve the original separately before changing a fractional level, or skip
the change if you cannot restore it exactly.

For an authorized mute test, use `oneios-tool phone ios-volume 0`. Verify the live route
and `ikernel: volume 0.00`. Restore and read back the saved value after return.
Bluetooth, AirPlay, ringer and Android levels are independent.

## First iKernel switch on iPhone18,2 24B156

Only for a new native installation, install the matching runtime and original 27.2.1 image.
Allow another 24 GiB free. With iOS stopped, run `oneios-tool phone ikernel prepare-v54 --check`.
Preserve partial roots, `disks/` and `.ikernel-prepare/` on failure.

For authorized installation, select iKernel in the manager and switch, or run
`oneios-tool phone ikernel prepare-v54` to prepare without booting. Keep One UI running.
Preparation verifies and extracts System and the OS cryptex. It reuses a verified V54
device tree or fetches it with IPSW metadata from Apple. Check for
[loader readiness](../native-runtime.md#first-switch-and-loader-check) before boot.

### Android boot after iKernel installation

The first SELinux pass can take minutes. Look for `CHECKING` per verified root in
`switch.log` even if the app viewer pauses. Subsequent Android boots can
[skip unchanged trees](../native-runtime.md#android-boot-and-selinux-labels).
On failure the next switch retries once, then waits for a guest or Android update.
Custom roots, storage queries and `--check` skip the pass.

A pending guest update can refresh Reims, DNS, audio, camera, GPS, AirPlay,
[ReplayKit defaults](../port-handoff/fwprep.md#replaykit-recording-on-updated-roots)
and seven wallpaper providers with LaunchServices registration. The stamp covers
guest files, model, build, installer, camera tool and options. A host-only binary
change normally leaves it valid. Island controls and SAPD require separate setup.
For optional guest packages see [jailbreak setup and rollback](../jailbreak.md).

### Native iOS storage

Use **iOS → On this phone → iOS storage** or `oneios-tool phone ikernel storage`.
A live value is an estimate. For a verified default `24B156` or `24C69` root, record
the old setting and stop iOS before choosing **one** option.

- `storage --gib 32` sets a whole-GiB total including the guest and Data. Choose a value
  between measured use and the displayed maximum. For 10 GiB free, round use plus 10 GiB up.
- `storage --auto` uses available shared space above One UI's 2 GiB reserve.

Recheck [reported capacity](../native-runtime.md#native-iphone-storage-reporting) on the
next boot. This sets no physical quota and deletes no files. Restore the previous setting
the same way. Keep automatic updates off during compatibility tests. Storage checks do
not establish OTA compatibility.

### Repair native system files

Stop iOS and save the root, matching disks and any journal before authorized repair.
Run `oneios-tool phone ikernel prepare-v54 --check`. Stop on a pending exchange
unless recovery was also approved. Require a nonempty standard root and verified
image for that exact firmware repair. A retained `24B156` image cannot repair `24C69`.
Allow 1 GiB free for missing `launchd` or 10 GiB for the OS cryptex.

**Repair iKernel** or `oneios-tool phone ikernel prepare-v54 --repair`
[recovers an interrupted root and disk exchange first](../../tools/oneios-tool/crates/oneios-phone/src/ikernel/prepare_v54.rs).
It can install the guest kit, refresh labels and capacity and clear retired
[`dirs_cleaner` trees](../../tools/oneios-tool/crates/oneios-fwprep/src/data.rs).
Confirm scope before writing.

[Firmware repair](../../tools/oneios-tool/crates/oneios-phone/src/ikernel/prepare_v54/repair.rs)
can restore missing `launchd` or stock `/sbin` if absent. It attempts rollback of
that publication or a cryptex replacement only if the immediate loader check fails.
Rollback can fail. Later errors leave earlier writes in place. Preserve both firmware
copies and the last diagnostic, then repeat `--check`. See [#327](https://github.com/akshaynexus/OneiOS/issues/327).
