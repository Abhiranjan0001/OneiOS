# OneiOS companion app

<a id="oneios-companion-app-orgoneioscontrolcenter"></a>

The native V54 kit ships the arm64e [UIKit app](LinuxUIKit/main.m) as
`/Applications/OneiOS.app` (`org.oneios.ControlCenter`). The [SwiftUI project](OneiOS/)
is a separate Xcode build. Features and control paths differ.

<a id="project-layout"></a>

## Build and check the packaged app

With the [native guest toolchain](../../docs/build/ikernel.md), run these commands from
the repo root. Include `installer` only when building both parts of the Apps feature.

```sh
oneios-tool build ikernel guest --guest-parts oneios-app,installer
cc -std=c11 -Wall -Wextra -Werror userland/OneiOSApp/tests/import_test.c -lz -o out/oneios-import-test
out/oneios-import-test out/ikernel/guest/Applications/OneiOS.app/OneiOS
```

The host test checks ZIP, Mach-O, FIFO publication and receipts. The [package](../../docs/releases.md)
also needs [Info.plist](LinuxUIKit/Info.plist) and opaque 120 and 180 px icons. V54 preparation
restores both icon files. Only first install updates compatible saved Home Screen layouts.

For `____UIApplicationEvaluateRuntimeIssueForNoSceneLifecycleAdoption`, check
`UIApplicationSceneManifest`, `Default Configuration` for `UIWindowSceneSessionRoleApplication`
and window creation in `OneiOSSceneDelegate`. See [icon checks](../../docs/build/diagnostics.md#native-companion-icon)
for a missing Home Screen icon.

## Apps on native iOS

[Installation and receipt protocol](../../docs/guest-apps.md#install-user-apps) covers the
session gate and import steps. The searchable list records only successful imports here.
Standalone installer history remains separate. [Elijah's contribution](https://github.com/akshaynexus/OneiOS/pull/632)
adapts [TrollStore](https://github.com/opa334/TrollStore/tree/88424f683b2a08f34a3f88985f790f97d84ce1df)
by Lars Fröder. Retain the [MIT notice](LinuxUIKit/LICENSE.TrollStore) with copies.

## Features

- **Logs** shows recent runtime lines and up to 256 iOS errors and faults in UTC. Runtime
  skips stale backlog and remains available if archive access fails. Pause or search
  before copying or sharing. Only filtered entries are exported.
- **Overview** includes [saved Wi-Fi import](../../docs/guest-platform.md#import-a-saved-wi-fi-network),
  touch rotation, S Pen and model-specific display controls. [SM-S948B on 24B156](../../docs/s26.md)
  ran the UIKit build with S Pen and Privacy Display.
- [Island controls](../ultra-island/README.md#preferences) use a 480 pt reference preview.
  Use the Android app for diagnostic bundles and opt-in session history.

## Shared IPC & Preference Paths

[Native host control](../../runtime/xnuhost/src/ikernel_host/control_link.rs) uses
`/private/var/oneios/run`. It publishes `telemetry.json` (version 1) and `recent.log`
(128 lines, 512 bytes per line) atomically. UIKit also recognizes `/private/var/run/oneios`
as a fallback. For each JSON action, write `ACTION.request` atomically and read
`ACTION.response.json`. Match the echoed `request_id` and check `ok` and `message`.

| Action | Request | Result and limits |
| --- | --- | --- |
| `import_wifi` | Fresh `request_id`, 1–64 bytes | `networks` lists eligible networks without passwords. |
| `privacy_display` | `enable` (boolean), `level` (0 normal, 1 maximum) or both | S26 Ultra only. Returns `enabled`, `mode` and `level` from `/sys/class/lcd/panel/screen_mode`. |
| `touch_rotate` | `degrees` of 0, 90, 180 or 270 | Applies immediately. Check `saved` before assuming `touch-rotate=N` persists ([#520](https://github.com/akshaynexus/OneiOS/issues/520)). |
| `pen_button` | `mapping` from the list below | Session only, starts at `none`. Requires an active S Pen reader. Returns `mapping`. |

The last three actions accept optional IDs. Privacy switches wait for the matching response,
a write failure or five seconds. A pending file survives timeout. For `BTN_STYLUS`,
`action_button` follows press and release. `media_play_pause`, `media_next`, `media_previous`,
`volume_up` and `volume_down` trigger on press. `mute` toggles host speaker gain.

UIKit attempts `return_to_android` over `control.sock` and also writes the plain-text
`return.request` marker. Verify the return to One UI independently. The native host watches
files. The [Swift client](OneiOS/Models/ControlProtocol.swift) targets `/private/var/run/oneios`
for newline-delimited JSON over an AF_UNIX stream with file fallbacks for return, `attest`
and the older Wi-Fi request. It lacks UIKit's network selection flow.

<a id="liquid-glass--sdk-compatibility"></a>
<a id="build-status"></a>

## Building on macOS (Xcode 26 / 27)

For the SwiftUI variant, use Xcode with an iOS SDK, then sign the local bundle with
[system-app entitlements](OneiOS/entitlements.plist).

```sh
cd userland/OneiOSApp
xcodebuild -project OneiOS.xcodeproj -scheme OneiOS -configuration Release \
  -sdk iphoneos -destination 'generic/platform=iOS' ARCHS=arm64e \
  CODE_SIGNING_ALLOWED=NO CODE_SIGNING_REQUIRED=NO CODE_SIGN_IDENTITY="" \
  CONFIGURATION_BUILD_DIR="$PWD/build/Release-iphoneos" build
codesign --force --sign - --entitlements OneiOS/entitlements.plist \
  --identifier org.oneios.ControlCenter build/Release-iphoneos/OneiOS.app
```

The target is iOS 26.0. [Liquid Glass](OneiOS/Theme/LiquidGlassKit.swift) checks Swift 6.2
and iOS 26 with an `ultraThinMaterial` fallback. The asset catalog supplies a 1024 px icon.
[Earlier host checks and alternative signing](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/userland/OneiOSApp/README.md#building-on-macos-xcode-26--27)
cover Swift parsing and project structure, not a device launch.

### SwiftUI Island preferences

The [preview sliders](OneiOS/Views/DynamicIslandView.swift) offer offsets from
−11 to −4.3 pt in 0.1 pt steps and compact scales from 0.30 to 1.00 in 0.05 steps.
The [settings writer](OneiOS/Models/IslandSettings.swift) preserves unknown keys and
replaces `com.oneios.island.plist` atomically. Only a successful plist write triggers
the SpringBoard socket and `org.oneios.island.changed` notification. A failed save
outside preview can fall back to the `com.oneios.island` defaults suite. A local save
alone does not confirm a [live layout change](../ultra-island/README.md#preferences).

### SwiftUI telemetry and reports

The dashboard shows FPS, VRR, temperatures, CPU clusters, GPU, RAM, swap and bridge state.
Charts retain 120 samples with 43, 46 and 49 °C guides. Without telemetry the
[local sampler](OneiOS/Services/LocalDeviceSampler.swift) uses Mach CPU/RAM statistics,
ProcessInfo thermal state, battery level and CADisplayLink. Logs merge `recentLogs` and `recent.log`.

Review the destination, notes, settings and live snapshot before sharing. AirDrop,
Dynamic Island and Touch/S Pen start untested among 13 categories. The
[tracker client](OneiOS/Services/TrackerReportService.swift) requests `POST /api/reports/challenge`
from [iOSOnAnd](https://hackios.appaiproxy.com), obtains `metrics`, `attestation` and
`fingerprint` from the host and submits `POST /api/reports` (text limit 2,000, field limit 120).
It saves up to 12 IDs for `GET /api/reports/{id}`. Without host attestation, copy the draft JSON locally.
