# Configure and test a session

[Boot an installed system](phone.md#boot-an-installed-system) · [Check a native session](diagnostics.md) · [Hardware reports](hardware.md)

## Staging and session settings

Select the authorized phone and check `oneios-tool phone status`. For a configuration
change, leave iOS stopped and save the current `oneios-tool phone conf show` output
privately. The mutable file is `/data/local/tmp/oneios/config/xnuhost.conf`.
It overrides legacy `image/overlay/userland/xnuhost.conf` and `image/xnuhost.conf`.
No manifest update is necessary.

1. Change only the requested key with `oneios-tool phone conf set KEY=VALUE`.
   `conf push FILE` replaces the whole file. Preserve unrelated overrides.
2. Check `conf show` and the effective [switches](../switches.md) on the next authorized boot.
3. Restore the saved value. For a key previously absent, use `oneios-tool phone conf unset KEY`.

| Change | Scope |
| --- | --- |
| [S25 Ultra AV1](../s25.md) | `decoder-av1-seq=1` prefers the stream header when both sources supply one. `decoder-av1-seq=0` restores pass-through. Runtime change, host replay only for [#666](https://github.com/akshaynexus/OneiOS/issues/666). |
| [Native speaker handoff](../hardware-audio-capture.md#ikernel-takeover-speaker-handoff) | Software volume remains available if handoff fails. `ONEIOS_AUDIO_HOST_VOLUME=keep` on a direct switch or an empty root-owned `/data/local/tmp/oneios/ikernel-speaker.keep` for OneOS preserves the Android level. Remove the override to resume handoff. This is outside `xnuhost.conf`. |
| [Hosted kernel pair](../phone-staging-flow.md#replace-the-kernel-pair) | Save and verify both files before replacing them. For [iKernel](v54.md#choose-the-component), use the native updater. |
| [One camera plug-in](../../userland/camera/README.md#update-an-existing-hosted-installation) | Merge it with the existing sidecar. `phone addon FILE` replaces the entire archive. |
| [All runtime plug-ins and SAPD](../phone-staging-flow.md#replace-a-hosted-add-on) | `oneios-tool phone refresh-addons --sapd-kit DIR` requires an existing installation with all four private assets. Back up the full affected set. Runtime merge, SAPD placement and public kit updates can fail independently. |

## Installing a signed IPA

Use this path only for an iOS USB target already paired with the host and
listed by `idevice_id -l`. Install [ideviceinstaller](https://github.com/libimobiledevice/ideviceinstaller)
with the `install` subcommand on `PATH`. Verify the exact UDID. Android adb visibility
alone is insufficient. The IPA must be signed and provisioned for that device.
Development builds also require Developer Mode.

```sh
oneios-tool phone install-ipa ./MyApp.ipa --ios-udid YOUR_IOS_UDID
```

Check the installer result and open the app on that device. On failure check pairing
and provisioning. The command neither changes signing nor installs system apps.

## OneInstaller and SSH on the running guest

With Android adb connected and guest SSH listening on port 2222, check the device
serial and guest key. `oneios-tool phone shell id` runs a command. `oneios-tool phone shell`
accepts piped input or requests a PTY on a terminal. The shell accepts new keys and
rejects changed keys. Verify a mismatch before reconnecting.

[SSH forwarding](../../tools/oneios-tool/crates/oneios-phone/src/oneinstaller.rs)
uses an ephemeral adb port with `--no-rebind` and removes it on exit or Ctrl-C.
The alias follows the serial. Use `ONEIOS_SSH_HOST_KEY_ALIAS` for an existing verified
alias, `ADB` and `SSH` for alternate executables. Dropbear selects the bootstrap zsh
with `TERMINFO=/var/jb/usr/share/terminfo` when available and substitutes
`xterm-256color` for empty or dumb terminals.

Dropbear requires the client public key in `/private/var/root/.ssh/authorized_keys`.
For a hosted TAP guest, [ssh-forward.sh](../../scripts/phone/ssh-forward.sh) provides
the BusyBox relay to `192.168.77.2:2222` that a direct adb forward cannot reach.
Set `ADB_SERIAL` to the selected phone, run `scripts/phone/ssh-forward.sh start`,
check `status` and use `ssh -p 2222 root@127.0.0.1` with host-key checking enabled.
Run `scripts/phone/ssh-forward.sh stop` afterwards. `SSH_TRANSPORT=tap` or `direct`
overrides detection. Native iKernel normally uses the direct CLI path.

For apps, require `/var/jb/bin/oneinstaller` on the guest. OpenSSH's configured
first-use policy applies. Choose one operation.

| Goal | Command |
| --- | --- |
| Install and check the resulting app | `oneios-tool phone oneinstaller install ./MyApp.ipa` |
| Remove an app managed by OneInstaller | `oneios-tool phone oneinstaller uninstall com.example.app` |

Install streams a temporary IPA, checks size and removes the copy. Add `--installd`
for the system method. Use `--force` only for an approved replacement.

## System apps after an iOS upgrade

These hosted 0123 requests are also in OneiOS Studio under **Samsung → System apps**.
They use the installed image's stock bundles. With One UI running, choose one request.

| Condition | Command and evidence on the next approved boot |
| --- | --- |
| Before first boot of an already staged upgrade | `oneios-tool phone system-apps prepare-upgrade` copies stock apps to writable migration staging at boot. Require `oneios-apps: upgrade staging: stage 2`, zero copy failures and `Data migration complete`. |
| Bundled apps show cloud icons after upgrade | `oneios-tool phone system-apps restore` requests a LaunchServices registration rebuild. Check `oneios-apps: registration rebuild removed` and the cache count. |

Open Safari, Camera and App Store. Return to One UI and run
`oneios-tool phone system-apps clear` to remove the request. If registration still
fails, preserve the logs and Data. [S24 Ultra evidence](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/build/session.md#system-apps-after-an-ios-upgrade)
on 24B156 (`8d23621de81a`) confirmed two caches removed and registration success.
App launch and pre-upgrade migration need independent checks.

## Test cycle on the phone

A [hosted 24B156 test cycle](../../tools/oneios-tool/commands/cycle.md#cycle)
can build, stage, switch, hold, return and collect. Preview the exact selection.
Use [the pinned app checkout](app.md) for app work.

```sh
oneios-tool cycle --dry-run --kernel-out NAME --runtime-version VERSION --tests --hold 120 --name RUN
```

Check the planned kernel pair, runtime, pending work and rollback files before
any authorized run. `--force app` can install the APK before tests. A cycle lock
does not exclude other phone tools. If a split cycle left an open session, use
`oneios-tool cycle --only return,collect --name RUN` on the same device. Verify
[Android recovery](../../oneos/recovery.md), then inspect the [step results](../../tools/oneios-tool/commands/cycle.md#read-the-result).
A successful switch request alone cannot prove a frame or clean return.

For targeted checks use [session controls](../../tools/oneios-tool/commands/session.md),
[private log capture](../../tools/oneios-tool/commands/phone.md#capture-a-session) or
[store transfer](../../tools/oneios-tool/commands/transfer.md). Prefer `phone pull-log`
over a full Data copy. For an awake, upright SDR iKernel session, use
[direct GPU capture](../phone-takeover-screenshot.md). Reserve `--photos` for explicit
tests of iOS’s own screenshot and Photos workflow.

<a id="apple-id-sign-in-check-the-runtime-kernel-and-boot-add-on"></a>

## Diagnose Apple Account sign-in

1. Identify the running guest, engine and versions. Check [service requirements](../sapd.md).
   For hosted XNU, run `oneios-tool ios check-release-addons STAGE --source .` on the
   unpacked runtime. Confirm hosted 0124 and `addons/liboneios-appleid.dylib` in
   the matching `gpuaddon.cdhashes`. Determine the default build from
   `kernel/xnu.macho.build.json` before choosing `kernel/` or `kernel/BUILD/`.
2. Check the active add-on, log and `oneios-tool phone conf show`. The hosted image
   sidecar takes precedence. Look for `oneios-appleid-compat=0` or `sheng-gpu-addon=0`.
   [Native iKernel](../sapd.md#native-ikernel) can refresh the library in session scratch.
   Preserve identity, security checks and Data while diagnosing.
3. Distinguish a loaded shim from an authenticated account. For an authorized test,
   use your own account and normal verification. If web sign-in also fails, resolve
   account or network errors first. Report versions, exact error and minimal redacted
   evidence. Remove account and device identifiers, codes, credentials and tokens.

<a id="the-fairplay-apple-id-and-sapd-pieces-on-the-phone-the-apps-root-verbs"></a>

## Check service components on the phone

The manager uses the staged `runtime/bin/oneios-tool` as root. For a read-only report,
run `/data/local/tmp/oneios/runtime/bin/oneios-tool image patches`. Inspect every
[patch row](../../tools/oneios-tool/commands/ios.md#inspect-or-prepare-a-staged-set).
`@@PATCHES done` means the scan finished. Individual items may be missing or unknown.

[Kit retrieval](../../tools/oneios-tool/commands/corefp.md#placement-and-sapd) uses the
network. `image addon-merge` and `image sapd-place` prepare separate outputs.
A `none` result can exit successfully without placing files. The manager applies
a `placed` result separately. Verify the sidecar, owner trust and manifest together
using the [hosted readback procedure](../phone-staging-flow.md#verify-or-roll-back).
