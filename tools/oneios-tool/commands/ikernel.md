# Native runtime build targets

[CLI reference](../README.md) · [Source pins](sources.md) · [Installed updates](native.md#phone)

## Native Rust ikernel build (Alpha)

From the repository root, `oneios-tool build ikernel` builds the GPL-3.0-or-later Rust ports
of tiann/iDroid for Android ARM64 with the pinned NDK. The default `rust gpuhost` targets
produce `bin/ikernel` and `bin/ikernel-gpuhost` under `out/ikernel`. Override with `--out DIR`.
These commands create local artifacts. `all` selects `ref rust fwprep guest gpu gpuhost`.
Add `jailbreak` explicitly. Repeat `--skip TARGET` to omit a target. `--src DIR`
uses a local iDroid checkout. `--rust-optional` can return success even if `rust`
or `gpuhost` failed. Check both results and file provenance before packaging.

| After `oneios-tool build ikernel` | Use |
| --- | --- |
| `fwprep` | Rust `host/fwprep` and `bin/fwprep` apply [iPhone launchd policy v35](../crates/oneios-fwprep/src/launchd.rs) (`p1-2-v35` or `p1-2-v35-noapp`) and enforce [IPSW and APFS bounds](../../../docs/port-handoff/fwprep.md#image-read-boundaries). A [stopped takeover root](../../../docs/building.md#update-a-stopped-native-v54-root) needs only the host CLI for sync. |
| `gpu --gpu-parts bundle` | Selects Reims Metal declarations by compiling against the chosen iPhoneOS SDK. |
| `gpu --gpu-parts lib,driver` | Builds the [Reims memory policy](../../../docs/port-handoff/s26-compile.md) and [Turnip shader loop fix](../../../docs/port-handoff/turnip-loop-expansion.md). A `TURNIP` override must already include the fix. |
| `guest --guest-parts oneios-app,installer` | Builds the Apps tab and installer together. Check `xtool sdk status` and `swift sdk list` first. The installer strips debug symbols so Linux needs no `dsymutil`. |
| `jailbreak` | Creates `out/ikernel-cache/jailbreak/jb.tar.gz` for Procursus and Sileo. Also available through `build all --with-jailbreak`. |

### Guest parts

The default iOS list is `audio,camera,clipboard,dns,gpsd,ultra-island,vpn-auth,boot-guard,status-bar,camera-zoom,oneios-app,installer,tests,netbench`.
Select a comma-separated subset with `--guest-parts`.

- Signed `guest/usr/libexec/idroid-dns` serves loopback IPv4, publishes through configd
  and excludes `.local`. Stock mDNSResponder owns both DNS-SD transports. To build the
  [Go reference pair](../../../docs/port-handoff/airplay-resolver.md) with its original Mach listener,
  use `oneios-tool build ikernel fwprep guest --guest-parts dns --fwprep-ref --out out/ikernel-ref`.
- `oneios-app` links NetworkExtension and carries the [hotspot entitlement](../../../docs/userland.md#import-a-saved-wi-fi-network).
  Build it with [ultra-island](../../../docs/port-handoff/island-boot39.md) for layout changes.
  `status-bar` supplies the signed [2× notch helper](../../../docs/userland.md#split-status-bar)
  in `guest/usr/libexec/`. `boot-guard` provides the [S25 FE startup guard](../../../docs/native-runtime.md#s25-fe-springboard-startup).
- V54 installs `camera-zoom` only on `SM-S948*` with `24B156`. It affects Camera.app zoom stops.
  The [camera provider](../../../docs/port-handoff/boot39-camera.md) configures each rear stream.
- `netbench` builds [one source](../../../runtime/ikernel/tests/netbench.c) into static arm64
  `bench/netbench-android` and signed arm64e `bench/netbench-ios` for `phone ikernel netbench`.
  Explicit selection requires NDK and iOS tools. An unfiltered guest build can skip the Android
  peer without an NDK. The pair builds once in `build all --with-ikernel` and stays outside the package.

### Optional components and installation

Build the experimental [passcode library](../../../docs/native-runtime.md#native-iphone-passcode-state)
with `guest --guest-parts passcode` (`out/ikernel-passcode`). Select `passcode,face-id`
for the camera UI and daemon (`out/ikernel-faceid`). Both share the native build cache.
For local packaging add `--with-ikernel --with-ikernel-passcode` to `build all`,
plus `--with-ikernel-face-id` for Face ID.

**Installation changes a stopped guest.** Save originals before any [native update](native.md).
`phone ikernel update --passcode FILE` updates the V54 runtime, hashes, IDs and guest.
Add `--ikernel FILE` only when required. First Face ID installation needs `--passcode`,
`--face-id` and `--face-unlock` together. Later updates can reuse hash-matched helpers.
`phone passcode reset` clears the default root's software passcode and refuses active sessions.

- `oneinstaller` builds the optional standalone app. `phone ikernel install-guest-app APP`
  copies it into `/var/jb/Applications` and links `/var/jb/bin/oneinstaller`.
- [Jailbreak installation](../../../docs/jailbreak.md#install-from-android) uses
  `phone ikernel install-jailbreak` after return to One UI. Refresh preserves packages.
  `--replace` backs up a managed root as `jb.old-<time>` and replaces it.
  Android `--local` accepts a trusted APK asset on stdin (128 MiB maximum). Both use BusyBox
  from KernelSU, APatch or Magisk, then `/system/bin/toybox`. A SHA-256 command failure
  and a digest mismatch are distinct pre-extraction errors. Extraction drains pipe padding,
  checks child status and avoids an uncompressed archive copy. The `uicache -p` shim mounts
  package apps through iKernel before a LaunchServices rescan.

### Packages and macOS

`build all --with-ikernel` shares caches, honors `JOBS` or `--jobs` and requires NativeMetal.
The release workflow and CLI pass `--with-ikernel` to `build package`. Both programs, Reims,
Turnip, Vulkan shim and hooks, signed graphics and licenses must be present and wire versions
must match. `IKERNEL_DIR` supplies a complete prebuilt stack. CI can combine it with a verified
same-checkout `ONEIOS_HOSTED_RUNTIME_STAGE`. Local builds need neither override.

With a full macOS SDK, `build runtime STAGE`, `build package VERSION` and `build all` with `--with-ikernel`
also build universal graphics, audio, DNS and input. To isolate these artifacts, run

```sh
oneios-tool build ikernel gpu guest --gpu-parts bundle-mac --guest-parts audio-mac,dns-mac,mac-input
```

The ad hoc signature covers the full bundle including the wire marker in `Contents/Resources`.
On macOS, Cargo and jemalloc use NDK `llvm-ar` and `llvm-ranlib` for Android ELF.
The separate archive cache avoids old empty jemalloc outputs and pins Autoconf's ranlib.
Without the SDK, stage matching signed files under `out/ikernel/guest-mac/`.
Publication requires graphics, audio and DNS in `lib/guest-mac/`. An iOS-only local release needs `--build-only`.

Only for an authorized separate installation, `phone ikernel prepare-macos` prepares
MacBookAir10,1 (`26B131`) outside `ikernel-root` and `image/`. Over adb the defaults are
`--root /data/ikernel-macos-root` and `--scratch /data/ikernel-macos-scratch`.
`--ipsw` accepts an HTTPS URL or absolute phone path. `--guest-mac DIR` supplies bundles.
`--force` rebuilds an existing macOS root.
