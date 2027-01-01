# Optional rootless packages on native iKernel

<a id="optional-rootless-jailbreak-support-ikernel"></a>

**Off by default.** Explicit setup adds the Procursus bootstrap under `/var/jb`
and Sileo (`org.coolstar.sileo`). The [OneiOS Apps tab](guest-apps.md#install-user-apps)
requires a matching guest installer. An ordinary boot or runtime patch does
not require this setup. Keep a backup of the guest and package state.

The current Android setup and Apps tab have build and host coverage.
[Earlier S25 Ultra evidence](#legacy-standalone-installer) covers the legacy
installer. **Do not rely on automatic Safe Mode for recovery.**

The port follows [tqmane's iDroid #1381](https://github.com/tiann/iDroid/pull/1381).
The [guest module](../runtime/ikernel/src/jailbreak.rs) is GPL-3.0-or-later.
The [host builder](../tools/oneios-tool/crates/oneios-tool/src/jailbreak.rs)
is MIT-licensed. See [Apps attribution and license](../userland/OneiOSApp/README.md#apps-on-native-ios)
and [Elijah's bootstrap changes](https://github.com/akshaynexus/OneiOS/pull/634).

## Install from Android

Prerequisites are the full OneOS app with its bundled archive, a compatible
staged runtime and an initialized native iOS guest. Return to One UI and
stop all guest sessions first.

1. On the iOS page open **Jailbreak and hardware options**, choose
   **Set up jailbreak and Sileo** and confirm. The app streams the archive
   to the staged tool. Local input is limited to 128 MiB.
2. Check the installation result and [effective settings](#opt-in-gates-default-off).
   Setup creates a bootstrap marker and respects an explicit Off. It does
   not import an archive's tweak setting.
3. On the next requested iOS boot, check for Sileo and **OneiOS > Apps**.
   Only install trusted, unencrypted apps you have permission to use.
   [Import and receipt checks](guest-apps.md#install-user-apps) cover Files
   and HTTPS. The importer accepts one ZIP32 app, stored or deflated,
   at most 2 GiB archived or expanded, 1 GiB per file and 32,768 entries.
   Links and special files are refused.

## Install from a computer

Use the [iOS build prerequisites](build/guest.md) and
[select the authorized device](build/phone.md#boot-an-installed-system).
Keep the initialized native guest stopped. From the repository root for
an explicitly requested setup, run

```sh
oneios-tool build ikernel jailbreak
oneios-tool phone ikernel install-jailbreak
```

The builder verifies pinned Procursus and Sileo SHA-256 values and creates
`out/ikernel-cache/jailbreak/jb.tar.gz`. Use `--archive PATH` only for trusted
input. A transfer checksum alone cannot establish an override's origin.

| Target | [Installer behavior](../tools/oneios-tool/crates/oneios-phone/src/ikernel.rs) |
| --- | --- |
| Fresh | Installs dpkg, apt, shell tools, Sileo and registration helpers with guest ownership. |
| Managed | Refreshes Sileo and registration tools, preserving packages, sources and preferences. A bundled legacy installer can also be refreshed. |
| Explicit `--replace` | Moves the previous managed tree to `jb.old-<timestamp>`. Preserve it for rollback. |
| Unmanaged, linked or interrupted | Stops. Keep `private/var/.jb-bootstrap-new` and any backups for diagnosis. |

If a missing KernelSU BusyBox precedes a checksum mismatch, check the staged
phone tool version. Both paths now try KernelSU, APatch and Magisk BusyBox,
then Android Toybox, requiring `sha256sum`, `tar` and `chown`. Command failure,
malformed digest and mismatch have separate errors. Stop on a mismatch.

## Opt-in gates (default off)

| Setting | Runtime environment | Guest marker |
| --- | --- | --- |
| `ikernel-jailbreak` | `ONEIOS_IKERNEL_JAILBREAK` | `/var/jb/.oneios_jb_enabled` |
| `ikernel-tweaks` | `ONEIOS_IKERNEL_TWEAKS` | `/var/jb/.oneios_tweaks_enabled` |

[The supervisor](../runtime/xnuhost/src/ikernel_host/run.rs) translates
explicit settings to 0 or 1. Bootstrap Off overrides markers and forces both
features off. Tweak Off preserves package tools. A bootstrap marker alone can
enable packages while the supervisor still forces tweaks off. The standalone
resolver also recognizes `/private/var/idroid/tweaks-enabled` only with the
bootstrap enabled. A resolved setting alone does not prove an injector ran.

### Registration

[Guest preparation](../tools/oneios-tool/crates/oneios-phone/src/ikernel/prepare_v54/guest.rs)
tracks the effective bootstrap setting and executable `uicache` availability
even without a version change. The root `com.oneios.pwdb` job creates missing
`pwd.db` and `spwd.db` under `/var/jb/etc` from `master.passwd` for libiosexec,
preserving existing databases. The separate mobile `com.oneios.uicache` job
requires the helper and logs to `/private/var/tmp/oneios-uicache.log`.

The [package mount service](../runtime/xnuhost/src/ikernel_host/package_apps.rs)
exposes dpkg-owned bundles read-only under `/Applications` for the session.
The root-only `/dev/oneios-appmount` accepts one bundle basename. The shim
replaces Procursus uikittools-ng 2.1.7 and uses `oneios-ipa`. It supports
path registration and removal, all-app rescans, list, info and respring.
Verify the bundle at its registered path. [Full options and registration history](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/jailbreak.md#L86-L124).

## Legacy standalone installer

The standard [Apps flow](https://github.com/akshaynexus/OneiOS/pull/632)
leaves existing OneInstaller copies in place. The optional `oneinstaller`
guest part uses the `userland/OneInstaller` submodule, xtool-built Swift and
Objective-C UI and checksum-pinned 2.1.3 resources and signed helper.
Theos is the fallback without a configured SDK. The standalone CLI
`/var/jb/bin/oneinstaller` requires guest ldid and dependencies.

On 24B156, TrollStore Lite created Happ's container but LaunchServices rejected
`registerApplicationDictionary:` with error 181. The fork's 2.1.1 changes
rescan after MCM container creation and verify the bundle path. The developer
mode helper resolves a missing SDK symbol at runtime. [On 2026-12-23](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/jailbreak.md#L101-L136)
the S25 Ultra (SM-S938B) mounted Sileo and the legacy installer read-only
and completed an IPA install without error 181.

<a id="ellekit-tweak-injection-and-automatic-springboard-safe-mode"></a>
## Automatic Safe Mode recovery

**Host policy tests only.** The [policy module](../runtime/ikernel/src/jailbreak.rs)
models ElleKit eligibility for SpringBoard and app bundles, excluding extensions
and daemons. It requires both gates, a loader, a third-party tweak and no Safe
Mode indication. The current [exec path](../runtime/ikernel/src/proc.rs) and
[signal handling](../runtime/ikernel/src/signals.rs) do not call its injection
planner or crash tracker. The tested behavior below is a design reference.

- Two consecutive injected SpringBoard crashes, each within 60 s of launch
  (ILL, TRAP, ABRT, BUS or SEGV), should suppress third-party tweaks on the
  next launch while preserving system shims. A clean exit or crash after
  60 s resets the count.
- The attribution helper matches supplied addresses to mapped libraries,
  excluding loader infrastructure and Ultra Island. A loaded-library list
  with `exact=0` cannot identify a specific culprit.
- Expected evidence includes `ikernel: jailbreak: safe mode triggered`,
  `/private/var/idroid/safe-mode.txt` and `/var/jb/.oneios_safe_mode`.
  Keep recovery markers until the incompatible package has been removed.
  [Original policy and proposed checks](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/jailbreak.md#L138-L217).

## Security boundaries

- The Rust build extractor handles ustar, PAX and GNU long names. It rejects
  traversal, backslashes, embedded NULs, linked parents and escaping link
  targets. Absolute symlink targets must stay in the guest package tree.
  In-tree hard links can fall back to atomic regular copies. Extraction strips
  setuid and setgid.
- Package metadata (dpkg and apt sources) stays root-owned, mode 0755.
  Sileo lists and their `partial` directory are writable. `tmp` is sticky.
  The installer assigns guest mobile ownership to `var/mobile`.
- The policy rejects path-based setuid. Its code-signing tests scope changes
  to managed processes. The proposed peer-authenticated `pkgd.sock` service
  is not established by the current source. Preserve the [return controls](../oneos/recovery.md).

## Rollback

Return to One UI and record `oneios-tool phone conf show`. To disable both
features for the next session while preserving files, run

```sh
oneios-tool phone conf set ikernel-jailbreak=0 ikernel-tweaks=0
```

For tweaks alone set only `ikernel-tweaks=0`. Preserve explicit Off if markers
remain. Removing an override can reactivate a saved setting. Disabling requires
no image rebuild or deletion of guest Data.

## Planned phone boot proof lines

With explicit Off verify Apps stays hidden, system shims remain available and
unrelated processes retain platform flags. For an authorized enabled session
check `ikernel: uicache: /var/jb/Applications/Sileo.app mounted read-only`,
Sileo launch, `installation registering`, a matching `installed` receipt and
Home Screen launch. Peer PID, dpkg timestamps, package operations and recovery
need independent verification. No current phone result is claimed here.
