# Guest apps and Home Screen

[iOS userland](userland.md) · [Native preparation](port-handoff/fwprep.md)

## Install user apps

The [UIKit companion](../userland/OneiOSApp/README.md#apps-on-native-ios) requires an
[enabled session](jailbreak.md) and executable `/usr/libexec/idroid-installd`. Both check
`kern.oneios_jailbreak`. Choose **Apps**, select an IPA from Files or HTTPS, and confirm.
Verify that the registered app opens. Remove it from the Home Screen.

The [importer](../userland/OneiOSApp/LinuxUIKit/OneiOSImport.m) validates the payload,
atomically renames a private directory to a UUID under `/private/var/mobile/Library/OneiOSInbox`
and wakes the signed iDroid installer through a FIFO. The installer registers the bundle,
writes `.results` and posts `org.oneios.installer.receipt`. The app accepts only a receipt
matching the job and bundle ID. It needs neither HTTP nor another Android app.

## Home on native iOS

On iPhone and iPad, [data preparation](../tools/oneios-tool/crates/oneios-fwprep/src/data.rs)
and job refresh default `SBDisableHomeButtonDoublePress` to true for mobile. False restores
the second-press delay. Home release can also start the bounded `HomeCores` window. Lock
and Island settings are independent. Host checks cover the preference and input path.
Guest latency remains unmeasured.

### Wallpaper gallery on V54

Preparation keeps Astronomy, Weather, Emoji, Gradient, Kaleidoscope, Pride and Unity in
`/Applications`. On affected roots, a guest update repairs these dependencies.

- Restore a missing bundle from `/private/var/staged_system_apps/.pruned` only with a regular
  `Info.plist`. Clear the internal daemon's LaunchServices stores once for a rescan.
- For providers with extensions, move the matching `System/Library/AppPlaceholders` stub
  to `System/Library/Posters/<app>.placeholder`. This prevents automatic removal while
  the provider populates the gallery. Download metadata stays intact.
- For known providers in PosterBoard store 61, park `SnapshotCache.cachedb` with suffix
  `.oneios-incomplete` only when every version 0 descriptor snapshot contains just
  `Contents/Info.plist` and empty `Resources`. Preserve backups, mixed caches, other
  versions, personal wallpaper pairs and unrelated parked apps.

### Guest source revisions

The [iDroid camera provider](https://github.com/tiann/iDroid/tree/2ec513e1/guest) added an
encoder constructor. OneiOS removes it and its header because native VideoToolbox handles
AVC and HEVC. The Android panel's `camera.sock` and `H264H7.videoencoder` have no peer.
The installer includes the [orientation retry](https://github.com/tiann/iDroid/commit/b40e40fc).

For profile-specific changes see [microphone and video capture](guest-recovery.md#v54-camera-profile),
[registry, locale and Mac defaults](port-handoff/fwprep.md), and [SAPD selection](sapd.md#native-ikernel).
An overlay with `--disable-sapd` or an explicit launchd opt-out takes precedence over a nearby kit.

### Historical 24A446 host test

The [hosted QEMU run](guest-startup.md#historical-hosted-boot) reached launchd and about
120 processes. The Metal plug-in was present but unexecuted. Guest helpers were absent.

## Screen recording

A stopped V54 update can [restore missing stock listeners](port-handoff/fwprep.md#screen-service-repair)
for `replayd`, `airplayd` and `avconferenced` on demand. Custom jobs and explicit disables survive.

[ReplayKit](https://github.com/tiann/iDroid/commit/2b1227b2) defaults SDR capture to H.264 by
adding `recordingHEVC.Enabled=false` only when `recordingHEVC` is absent in
`/private/var/preferences/FeatureFlags/Domain/ReplayKit.plist`. True selects HEVC. Malformed
files and symlinks are skipped. Camera and AirPlay negotiate independently.
See [recording checks](port-handoff/fwprep.md#replaykit-recording-on-updated-roots).
