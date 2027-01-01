# Native guest recovery and diagnostics

<a id="native-guest-behavior-and-recovery"></a>

[Userland](userland.md) · [Update a stopped V54 root](build/v54.md#update-a-stopped-native-v54-root)

Use matching host and staged Android tools. Before any repair, verify the selected
device and stop iOS. Return to One UI on a takeover phone. Retain the printed
backups until you verify the result. Each repair below addresses one symptom.

## Persistent icon recovery

Use this only for persistent placeholders or unrelated apps sharing one icon on
a verified default V54 root. A GPU access failure can cause similar symptoms.

1. Run `oneios-tool phone ikernel rebuild-icons` once. The [repair](../tools/oneios-tool/crates/oneios-phone/src/ikernel/prepare_v54/repair.rs)
   locks preparation and moves the index and bitmaps together from
   `private/var/containers/Shared/SystemGroup/systemgroup.com.apple.lsd.iconscache/Library/Caches/com.apple.IconsCache`
   to `/data/local/tmp/oneios/icon-recovery/com.apple.IconsCache`. It refuses linked
   paths, custom roots, interrupted firmware selection and backup collisions.
2. Switch normally. Check the icons after unlocking and after a restart.
3. To roll back, stop iOS and run `oneios-tool phone ikernel rebuild-icons --restore`.
   If a new cache exists, the directories exchange places. The backup now holds
   the replacement.

This adapts [iDroid #4126](https://github.com/tiann/iDroid/commit/2a991cbc) while
preserving GPU access, installed apps and SpringBoard layouts. Restricting
iconservicesagent previously lost icons. Backup and rollback have host coverage only.

## Ambient clock recovery

Check selection first. The command never reads selection state or edits the poster
database. On S24 Ultra 24B156 boot 29, all five clocks were unselected, all lacked
`com.apple.posterkit.provider.descriptor.identifier`, and PosterBoard asserted 38 times.
SQLite integrity and foreign keys passed. The cause of the missing files remains unknown.

1. Confirm at least two `descriptors must have descriptorIdentifiers` lines in the
   last `session/xnuhost.log` for the same stored ambient UUID.
2. With iOS stopped, run `oneios-tool phone ikernel repair-ambient-clock`.
   [The command](../tools/oneios-tool/crates/oneios-phone/src/ikernel.rs) refuses
   non-ambient configurations, existing sidecars and nonempty descriptor directories.
   It moves only `com.apple.ClockPoster.ClockPosterExtension` to a private backup.
3. Check for regenerated descriptors and identifiers after a normal launch and a
   power-key test. Boot 30 rebuilt all five pairs and stopped the assertion.
   A separate chronod abort preceded scanout.
4. To roll back, stop iOS, move any replacement aside and return the saved extension
   to `private/var/mobile/Library/Application Support/PRBPosterExtensionDataStore/61/Extensions/`
   under the native root.

## Native setup preferences after migration

On a Mi A3 test root, migration left a 90-byte `com.apple.purplebuddy.plist` with only
a two-element `lastPrepareLaunchSentinel`. For that exact state, stop the GSI service
and guest before using `oneios-tool phone ikernel repair-setup-seed --allow-treble`.
The [repair](../tools/oneios-tool/crates/oneios-phone/src/ikernel/setup_seed.rs)
verifies the prepared root and unchanged file, saves the original, keeps the sentinel
and restores installer defaults. Additional keys or linked paths stop the repair.

## V54 camera profile

[Camera preparation](../tools/oneios-tool/crates/oneios-fwprep/src/camera.rs) starts from
the original firmware profile. It retains supported wide 4:3 MultiCam formats and
clears unsupported vision delivery. [Choose the affected component](build/v54.md#updating-native-v54-camera-support)
before changing a stopped installation.

- **Microphone.** On 24B156 and 24C69 the driver's input FIFO keeps microphone presets
  and stereo support. iDroidAudio duplicates one 48 kHz mono signal across both channels,
  so the profile omits cinematic array processing. `ONEIOS_IKERNEL_MIC=0` omits the input.
- **SM-S948 rear wide.** Fixed-rate video uses a separate transport from 4:3 Photo
  preview. The ISP drains the previous stream and honors Stop during the format change.
- **Registry.** A [native refresh](port-handoff/fwprep.md) clears stale mobile and
  SystemGroup MobileGestalt caches once. Cache-only migration preserves valid custom
  V54 services and subsequently regenerated caches.

## V54 rear camera on Boot 48

| Evidence | Cause and response |
| --- | --- |
| 24B156 boot 47, `Input can't be nil` | A third preview source reached a still coordinator with primary and optional telephoto inputs. [Still routing](../userland/ikernel-camera/still_ports.inc) filters only recognized still sinks. On S22 Ultra, the reverse mismatch caused `Output can't be nil`. Hide telephoto from that sink when `isBravoVariant` requests a missing output. |
| S24 Ultra SM-S928B boot 48 | All five lenses enumerated. The input abort stopped, but `BWDockKitNode` → `BWPreviewStitcherNode` lacked `SynchronizedSlaveFrame`. Error `-16401` preceded any rear stream or saved photo. |
| Same phone, 24C69, 240 failed graph builds | A single active sensor has no secondary frame. The [preview adapter](../userland/ikernel-camera/preview.inc) matches the exact rear initializer and zoom inset, preserving unknown signatures and front-only graphs. |
| `420f` pool rejected | Aligning all eight Fig formats still left missing output fields. The ISP fills missing rear preview and still values on readback, retaining explicit pools, dimensions and formats. Same-size NV12 copies complete in parallel before unlock. |

Only Back stays active in the multiplexed group. On 24C69 the selector converts
virtual zoom using the wide base before overscan. The host selects the lens and
remaining digital zoom. Later scaler writes cannot override it. Standalone streams
keep stock selection. Lens role supplies pitch, focal length and aperture, including
the second telephoto on a shared port.

Smooth continuous focus maps to video and ordinary continuous focus to picture.
A near restriction requests MACRO on the next single scan. Reopening restores the
region first. The bridge resolves unsupported modes per lens. Single-shot focus also
meters exposure unless separately set. Continuous focus clears only a linked exposure
point. HAL feedback supplies lens position, scan, exposure search and measured EXIF
compensation in EV. Until then the ISP converts requested Fig gain. Mode translations
have host coverage. See the [original sequence](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/guest-recovery.md#L47-L100) and [later phone results](port-handoff/rear-hal.md).

## Native sensor still processing

The ISP receives [RAW16](booter.md#native-camera-stream-changes) in sensor coordinates,
separately from NV12 preview. A [4096-byte DNG header](../userland/ikernel-camera/dng.inc)
describes Bayer pattern, levels, orientation, neutral point and calibration in memory.
There is no embedded JPEG or second photo.

1. The [system renderer](../userland/ikernel-camera/system_raw.inc) tries Apple's
   [CIRAWFilter](https://developer.apple.com/documentation/coreimage/cirawfilter?language=objc),
   then CIImage's DNG reader. Core Image frames the result for zoom and the Fig buffer.
2. If both fail, the [guest converter](../userland/ikernel-camera/raw.inc) uses
   parallel vImage or software strips. Devices without compatible RAW use Android YUV.
3. Match the render acknowledgement and physical lens to a new Photos file. Camera
   encodes the processed still. This path supplies neither Apple ProRAW nor Neural
   Engine processing.

On SM-S928B 24C69, an earlier session saved JPEGs from all five routes. A later run
logged `RAW16 guest render ok (Apple CIRAWFilter)` twice on ultrawide and once on wide.
[Telephoto and front RAW rendering and post-render saves remain open](camera-todo.md).

## Native phone artwork

V54 keeps 3× metadata on disk. Conventional-notch 720×1560 at 2× uses subtype
2340, scale 2 and a 75-pixel radius in memory. UIKit sees 360×780 points while
touch axes, backing dimensions and saved icon and widget positions stay unchanged.
See [split status bar](guest-platform.md#split-status-bar).

## Native GPS daemon selection

Mi A3 GSI 24C69 failed Android GNSS discovery. Stock gpsd asserted twice in
`GnssHalCommSpi.cpp` about 11 s apart looking for Apple SPI hardware.
With a nonempty `--gnss-socket`, [iKernel](../runtime/ikernel/src/gnss.rs) redirects
`/usr/libexec/gpsd` to installed `/usr/libexec/ikernel-gpsd` even before the socket
exists. Automatic discovery requires a socket. The stock binary and job stay intact.

The [bridge](../userland/ikernel-gpsd/ikernel-gpsd.m) opens GNSS on CoreGPS `START`.
Normal and emergency subscriptions and replies belong to each XPC connection.
Idle clients cannot keep GNSS open. Read-source failures close the descriptor.
Stale CoreLocation status is discarded and missing status retains best accuracy.
Host checks cover selection. Device access to status and appstatus under
`com.apple.coregps` is unverified. Check for `listening on Mach service com.apple.gpsd`,
no SPI repeats and a [separate location fix](hardware-radio.md#native-gnss-availability).

## Native cellular call services

- **Radio manager.** On S24 Ultra 24B156, [#316](https://github.com/akshaynexus/OneiOS/issues/316)
  and [#317](https://github.com/akshaynexus/OneiOS/issues/317) showed 10 and 13
  `Unable to communicate with AppleBaseband driver` exceptions about 15 s apart.
  Without a socket [iKernel](../runtime/ikernel/src/baseband.rs) adds an unclaimed
  `com.apple.WirelessRadioManager` disable to prepared V54 XML and marks ownership in
  `/private/var/oneios/wireless-radio-manager-no-baseband`. It removes only its own
  override when the bridge returns or profile changes. Explicit entries and binary
  plists stay intact. Only `bin/ikernel` changes on a prepared root. The no-bridge
  path has host coverage. The enabled boot logged `baseband: guest QMUX iface 5 tx 256 rx 309`.
- **CallKit.** Boot 33 retained CommCenter but lost callservicesd and
  `com.apple.callkit.service`. [Native cellular migration](build/v54.md#native-cellular-migration)
  restores the job on demand from the stock cache, without launch events, KeepAlive
  or automatic startup. Boot 36's display discovery abort required a
  [first-launch wait](native-supervision.md#call-services-and-backboard-startup).
  Both caches retained `com.apple.CARenderServer`. A migrated root needs no repeat
  sync for the wait. Verify modem startup and a call separately.
- **Messages.** Cellular also restores imagent, StatusKitAgent and cmfsyncagent.
  Preparation fills a missing build marker from the installed system and preserves
  other preferences. Upgrades operate on verified Data copies. Disabling cellular
  restores disabled policy. S26 Ultra 24C69 [#580](https://github.com/akshaynexus/OneiOS/pull/580)
  confirmed SMS both ways, lock-screen notification and volume-chord return on the
  earlier build. Later policy transitions and upgrades have host coverage only.

## DeviceConfiguration services

The [iPhone launchd migration](../tools/oneios-tool/crates/oneios-fwprep/src/launchd.rs)
restores deviceconfigurationd and DeviceConfigurationAgent on demand, including
previously suppressed jobs. Watch policy and UsageTrackingAgent remain unchanged.
Host migration tests cover that transition.
