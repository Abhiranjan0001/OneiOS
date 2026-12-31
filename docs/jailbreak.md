# Optional Rootless Jailbreak Support (`ikernel`)

OneiOS provides **strictly opt-in** rootless jailbreak support for the native `ikernel` runtime:

- **Procursus rootless bootstrap** installed under `/var/jb` (`dpkg`, `apt`, coreutils, `dash`/`bash`, CLI tools)
- **Sileo** (`org.coolstar.sileo`) rootless package manager
- **Apps** in OneiOS for confirmed user-app installations from Files or HTTPS
- **Opt-in ElleKit tweak injection** separated from bootstrap installation
- **Automatic SpringBoard Safe Mode crash recovery** with backtrace culprit attribution

This subsystem is ported from upstream [`tiann/iDroid#1381`](https://github.com/tiann/iDroid/pull/1381) by `tqmane`
(GPL-3.0-or-later for `runtime/ikernel/src/jailbreak.rs`; MIT for `tools/oneios-tool/crates/oneios-tool/src/jailbreak.rs`)
and adapted to OneiOS's opt-in configuration, Rust build interface, and security boundaries.

The current Android setup and guest Apps tab have been cross-compiled and host-tested. They have not
been booted on a phone. The earlier device evidence below covers registration with the legacy app.

## Opt-In Gates (Default Off)

Stock `ikernel` boots are completely unaffected unless the user explicitly opts in. Bootstrap installation and tweak
injection are separated into two independent gates:

| Feature | `xnuhost.conf` switch | Environment variable | Guest root marker | Default |
|---|---|---|---|---|
| Rootless `/var/jb` support | `ikernel-jailbreak=1` | `ONEIOS_IKERNEL_JAILBREAK=1` | `/var/jb/.oneios_jb_enabled` | **Off (`0`)** |
| ElleKit tweak injection | `ikernel-tweaks=1` | `ONEIOS_IKERNEL_TWEAKS=1` | `/var/jb/.oneios_tweaks_enabled` | **Off (`0`)** |

Precedence rules:

1. An explicit `ONEIOS_IKERNEL_JAILBREAK=0` (`ikernel-jailbreak=0`) forces both jailbreak support and tweak injection
   off, even if guest marker files exist.
2. Tweak injection requires jailbreak support to be enabled; setting `ONEIOS_IKERNEL_TWEAKS=1` alone while jailbreak is
   off has no effect.
3. An explicit `ONEIOS_IKERNEL_TWEAKS=0` (`ikernel-tweaks=0`) disables ElleKit tweak injection while keeping `/var/jb`
   CLI tools and Sileo available.

## Install from Android

Start the native iKernel iOS guest once and return to Android. In the full OneOS app, open
**Jailbreak and hardware options** on the iOS page, choose **Set up jailbreak and Sileo** and confirm.
The app streams its bundled archive to the staged runtime. Installation creates the jailbreak marker
and respects an explicit Off. Loading tweaks requires its own setting and a compatible installed loader.

If setup reports `/data/adb/ksu/bin/busybox: inaccessible or not found` followed by a SHA-256
mismatch, update the staged OneiOS runtime and retry. The app runs that runtime's `oneios-tool`.
Both the app and computer installers try BusyBox from KernelSU, APatch and Magisk in that order,
then Android's `/system/bin/toybox`. They report a failed checksum command separately from a
mismatch and only extract the staged archive when its SHA-256 matches the original.

Start iOS and open **OneiOS → Apps**. Use **+** to select a local IPA or an HTTPS download, then confirm.
The tab shows user apps successfully installed from here. Use the Home Screen to delete them.
Use only unencrypted apps you trust and have permission to install. The importer accepts a single app
in a ZIP32 archive with stored or deflated files, up to 2 GiB total. Links and special files are refused.
The tab stays hidden without the active jailbreak gate and the matching guest installer.

## Install from a computer

From the project root with the iOS toolchain set up and iOS stopped, run

```sh
oneios-tool build ikernel jailbreak
oneios-tool phone ikernel install-jailbreak
```

The build verifies Procursus and Sileo against pinned SHA-256 values and produces
`out/ikernel-cache/jailbreak/jb.tar.gz`. Use `--archive PATH` only with a trusted override.
A fresh install stages the full bootstrap, including dpkg and apt, and sets guest ownership.
Refreshing a managed installation replaces Sileo and registration tools while preserving packages,
sources and preferences. `--replace` keeps the previous managed tree as `jb.old-<timestamp>`.
An unmanaged or linked root is refused. The first-install and ownership changes adapt
[Elijah's bootstrap work](https://github.com/akshaynexus/OneiOS/pull/634).

The next guest preparation updates the registration job when the effective jailbreak setting or the
installed `uicache` executable changes, even if the runtime version stays the same.

Native iKernel guest preparation installs a root launchd job that creates
missing `/var/jb/etc/pwd.db` and `spwd.db` from the bootstrap's
`master.passwd`. Procursus tools linked to the prefixed-root version of
libiosexec use these databases for account lookups. Existing databases are
preserved. The job runs when the jailbreak and its registration helper are
enabled during guest preparation.

The build's Rust tar extractor (`tools/oneios-tool/crates/oneios-tool/src/jailbreak.rs`) enforces:

- POSIX ustar, PAX (`x`/`g`), and GNU LongName (`L`/`K`) support
- Rejection of `..` path traversal, backslashes, NUL bytes, and writes through symlinked ancestor directories
- Validation of symlink targets (no relative escape above `/var/jb`; absolute targets restricted to `/var/jb` or
  `/private/var/jb`)
- Validation of hardlink targets inside the destination root, with an atomic regular-file copy fallback when Android
  SELinux denies hard links
- Stripping of setuid (`04000`) and setgid (`02000`) mode bits on extraction

The bootstrap includes `oneios-ipa` and the OneiOS `uicache` shim. The shim is a drop-in replacement for Procursus uikittools-ng's `uicache` (same options
`-a -f -p -s -u -r -l -i -v -h`, same order of operations): `-p` mounts a `/var/jb/Applications` bundle
read-only at `/Applications` through the root-only `/dev/oneios-appmount` endpoint when xnuhost asks for
it, then every requested bundle is registered by forcing a LaunchServices rescan and verifying it is
listed at its path; `-u` unregisters, `-a` registers everything under `/Applications` and
`/var/jb/Applications`, `-l`/`-i` list and inspect, `-r` resprings. The original bundle stays under dpkg
ownership. Verify on a booted guest with:

```sh
/var/jb/usr/bin/uicache -a
```

On iKernel with iOS 27.2.1 (24B156), TrollStore Lite itself was registered at boot. Installing Happ from
inside TrollStore Lite returned error 181. Its helper created the app container, then LaunchServices
rejected registration through the legacy `registerApplicationDictionary:` API. TrollStore Lite calls LaunchServices
separately for its own IPA installs. The original Procursus `uikittools` 2.1.7 executable also references that API.
The bootstrap build writes the OneiOS shim over the executable at `/var/jb/usr/bin/uicache`.

Phone-proven on the S25 Ultra (SM-S938B, iOS 27.2.1 24B156) on 2026-12-23: the bootstrap's `uicache` shim
mounted the installer and Sileo read-only at `/Applications` at boot, and an IPA installed from
inside the installer completed (no error 181).

Two source changes on top of upstream 2.1.1, both carried by the OneInstaller fork (next section):

- `RootHelper/uicache.m`, `registerPath()`: replace the retired `registerApplicationDictionary:` call with
  creating the app's MCM data container, forcing a LaunchServices rescan
  (`_LSPrivateRebuildApplicationDatabasesForSystemApps:internal:user:` — the mechanism `oneios-ipa register`
  uses successfully on this build), and verifying the app is listed at its bundle path before reporting success.
  This is what removes error 181 from TrollStore Lite's own IPA installs.
- `RootHelper/devmode.m`: the iOS SDK stubs hide `xpc_connection_create_mach_service` (Apple marks it
  macOS-only); resolve it with `dlsym(RTLD_DEFAULT, ...)` at runtime instead of linking it.

## Legacy standalone installer

The standard runtime uses the Apps tab adapted from [#632](https://github.com/akshaynexus/OneiOS/pull/632).
Setup does not install OneInstaller or remove an existing copy. For compatibility the separate
`oneinstaller` guest part is still available. Initialize `userland/OneInstaller` with
`git submodule update --init userland/OneInstaller` and run
`oneios-tool build ikernel guest --guest-parts oneinstaller`. With xtool installed, the pinned Swift
and Objective-C UI is compiled locally. The checksum-pinned 2.1.3 release supplies resources and the
signed helper. Theos remains the fallback without a configured xtool SDK. This standalone app needs
guest ldid and its dependencies.

The standalone OneInstaller CLI is linked at `/var/jb/bin/oneinstaller` when installed with `phone ikernel install-guest-app`. Run `oneinstaller --help` in the guest. The helper also requires guest `ldid` and its dependencies.

## Installing packages with Sileo

`phone ikernel install-jailbreak` installs the whole bootstrap (Procursus with `apt` and `dpkg`, Sileo,
`uicache`, `oneios-ipa`) into the staged root's `/private/var/jb`. Over an existing OneiOS `/var/jb` it keeps
`Library/dpkg`, the APT sources, keyrings and lists, so installed packages survive a reinstall.

On a root the V54 guest kit does not cover (the Galaxy Tab S9's iPadOS root), `phone switch` adds the
`com.oneios.uicache` launchd job to the root's launchd cache itself when the jailbreak is on, and removes it when it
is off, so Sileo is registered at every guest start.

xnuhost mounts each `/var/jb/Applications` bundle read-only at `/Applications/NAME.app` at boot, on an empty mountpoint
it makes and removes again at the end of the session. A session that ended without that cleanup (xnuhost killed) left
the empty directories behind, and every later boot failed with `uicache: could not mount Sileo.app: File exists`: no
Sileo and no installer on the Home Screen (Tab S9, 2026-12-26). xnuhost now takes over an existing empty directory
(`claim_mountpoint` in `runtime/xnuhost/src/ikernel_host/package_apps.rs`; `remove_dir` refuses one with contents,
and a link or a file is left alone) and logs `took over the empty mountpoint`.

Packages' launchd daemons (`/var/jb/Library/LaunchDaemons/*.plist`, which a jailbreak's launchd hook loads on
other ports) are mirrored into the same launchd cache at each switch while the jailbreak is on. Each job goes in
under the key `/System/Library/LaunchDaemons/oneios-jb.FILE`: launchd ignored keys under `/var/jb` (Tab S9
2026-12-25). Only jobs whose program is under `/var/jb` and whose label no system job uses are taken; jobs of
removed packages, and all of them when the jailbreak is off, come out. Tested on the Tab S9 (2026-12-25): iauth's
`idroid-anisetted` (`READY listening on http://127.0.0.1:6969`) and `idroid-nacd` (port 19836) started at boot.

Sileo runs apt and dpkg as root through a persona spawn (Security Boundaries below). Tested on the Galaxy Tab S9
(SM-X710, 2026-12-25): Sileo loaded the Procursus repository, installed `htop` 3.3.0
(`Status: install ok installed`, `/var/jb/usr/bin/htop` present), removed it and installed it again; the iPad
completion sheet closed with Done each time.

The build needs no `zstd` or `ldid`: the Procursus `.tar.zst` is read with `ruzstd`, and `oneios-ipa` is signed
with `oneios-tool ios sign`.

## ElleKit Tweak Injection and Automatic SpringBoard Safe Mode

When both `jailbreak` and `tweaks` are opted in:

1. At every spawn and exec (`proc::tweak_injector`), `ikernel` checks whether the executable is SpringBoard
   (`/System/Library/CoreServices/SpringBoard.app/SpringBoard`), a foreground UIKit `.app/` bundle (excluding
   `.appex/` extensions), or a program whose file name an installed tweak's filter plist lists under
   `Filter` > `Executables` (XML plists beside a tweak `.dylib`; re-read when a tweak folder changes). The last case
   covers daemon tweaks such as iauth's `AuthCompat` (`akd`, `accountsd`, `appleaccountd`, `cdpd`, ...).
2. `ikernel` only injects `/var/jb/usr/lib/TweakInject.dylib` (or fallback `/var/jb/usr/lib/ellekit/libinjector.dylib`)
   when the injector exists **and** at least one third-party `.dylib` is present in `/var/jb/usr/lib/TweakInject` or
   `/var/jb/Library/MobileSubstrate/DynamicLibraries`, merged after OneiOS's own dylibs in `DYLD_INSERT_LIBRARIES`.
   Each injection logs `ikernel: tweaks: injecting /var/jb/usr/lib/TweakInject.dylib into PROGRAM`. The injector
   applies each tweak's own filter.
3. Before 2026-12-25 nothing called these rules, so no tweak was injected into any process. The per-process
   `tweak_injected` flag and the crash counting below are not wired into the process table yet: today Safe Mode is
   entered only through its marker files (`/var/jb/.oneios_safe_mode` and the ElleKit markers), and
   `ikernel-tweaks=0` turns injection off.

### Automatic Safe Mode Recovery

To prevent a broken tweak from boot-looping SpringBoard:

- `SafeModeState` lives in `ikernel`'s shared-memory process table (`#[repr(C)]`, atomic fields) so crash counts survive
  `launchd` respawning SpringBoard.
- If a `tweak_injected` SpringBoard terminates on a fatal crash signal (`SIGILL`, `SIGTRAP`, `SIGABRT`, `SIGBUS`, or
  `SIGSEGV`) within **60 seconds** of launch, the crash counter increments.
- During `signals::crash_report`, `identify_tweak_culprit_from_maps` walks `pc`, `lr`, and the arm64 frame-pointer chain
  (masking PAC bits `& 0x0000_007F_FFFF_FFFF`) against `/proc/self/maps` to attribute the faulting `.dylib` while
  excluding ElleKit/Substrate infrastructure and `liboneios-ultra-island.dylib`. If no tweak frame is on the stack, it
  records the loaded third-party tweak list as a fallback.
- After **2 consecutive startup crashes** within the 60-second window, the next SpringBoard exec triggers Safe Mode:
  - Emits `ikernel: jailbreak: safe mode triggered (crashes=2, culprit=..., exact=0|1); suppressing /var/jb ElleKit injection while keeping OneiOS system shims intact`.
  - Atomically writes `/private/var/idroid/safe-mode.txt` and `/var/jb/.oneios_safe_mode`.
  - Suppresses `/var/jb` ElleKit injection for SpringBoard while keeping OneiOS's own system shims (such as
    `/usr/local/lib/liboneios-ultra-island.dylib`) active.
- Running stably for 60+ seconds or exiting cleanly (`status == 0`) resets the consecutive crash counter automatically.
- Remove the incompatible tweak before clearing the Safe Mode markers `/var/jb/.oneios_safe_mode` and
  `/private/var/idroid/safe-mode.txt`.

## Security Boundaries

- **No ambient root elevation or setuid in `ikernel`:** `allow_jb_setuid` always returns `false`. Sileo gets root
  for apt and dpkg the way it does on rootless jailbreaks: it spawns them with a persona override
  (`posix_spawnattr_set_persona_uid_np(0)`), which iKernel accepts, as XNU does, only from root or a process
  signed with `com.apple.private.persona-mgmt` (Sileo is). Any other app's persona spawn fails with `EPERM`.
  `giveMeRoot` is not used. iKernel answers `LOCAL_PEERPID` / `LOCAL_PEEREPID` on `AF_UNIX` sockets from Linux
  `SO_PEERCRED`, for guest services that authenticate their peer.
- **Scoped `CS_STATUS` relaxation:** `cs_status_flags` only drops `CS_HARD | CS_KILL | CS_RESTRICT | CS_REQUIRE_LV` and
  sets `CS_DEBUGGED` for processes with `Proc::tweak_injected == true`. Unrelated processes — including non-injected
  `/var/jb` binaries and processes that set `DYLD_INSERT_LIBRARIES` themselves — retain unmodified hardened platform
  flags.
- **Root-owned package metadata:** `/var/jb/Library/dpkg` and `/var/jb/etc/apt/sources.list.d` remain `0755` root-owned
  and protected from non-root `chown`. Only `/var/jb/var/lib/apt/sileolists` and `/var/jb/tmp` are writable by `mobile`.
- **One UI return path unchanged:** No side-key grabs, realtime threads, cgroup escapes, OOM score changes, or
  `/sys/power` writes are added.

## Rollback

To disable jailbreak behavior on the next boot without rebuilding the image or runtime, run

```sh
# Disable via session config (overrides guest markers):
oneios-tool phone conf set ikernel-jailbreak 0
oneios-tool phone conf set ikernel-tweaks 0

# Or disable tweaks only while keeping /var/jb CLI tools:
oneios-tool phone conf set ikernel-tweaks 0
```

To remove the rootless environment completely, delete `/private/var/jb` and `/private/var/idroid/safe-mode.txt` from the
`ikernel` guest root.

## Planned Phone Boot Proof Lines

Stage the updated Android app, phone tool, iKernel and guest kit. Verify Apps is hidden with an explicit Off.
With jailbreak enabled, check for `ikernel: uicache: /var/jb/Applications/Sileo.app mounted read-only`.
Open Sileo, install a trusted test IPA and verify `installation registering` in the iOS log,
the final `installed` receipt and a successful Home Screen launch.

1. **Stock regression check (`ikernel-jailbreak=0`, default):**
   - No `ikernel: jailbreak:` lines appear.
   - `SpringBoard` loads `/usr/local/lib/liboneios-ultra-island.dylib` only (no `/var/jb` injector).
   - `csops(CS_OPS_STATUS)` preserves hardened platform flags and leaves `CS_DEBUGGED` clear.
2. **Opt-in bootstrap + Safe Mode check (`ikernel-jailbreak=1`, `ikernel-tweaks=1`):**
   - `AF_UNIX` `getsockopt(SOL_LOCAL, LOCAL_PEERPID)` returns the peer's guest PID.
   - `dpkg`/`tar` timestamp updates succeed without `EINVAL` (Darwin 32-bit `tv_usec` decode).
   - Deliberate SpringBoard tweak crash twice within 60 s logs `ikernel: jailbreak: safe mode triggered`, writes
     `/private/var/idroid/safe-mode.txt` and `/var/jb/.oneios_safe_mode`, and relaunches SpringBoard cleanly with
     Ultra Island intact.
