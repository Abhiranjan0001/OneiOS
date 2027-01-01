# Ultra Dynamic Island for iKernel

[SpringBoard](UltraIslandTweak.m) checks its bundle ID and `ONEIOS_ULTRA_MODEL`
(`SM-S928*`, `SM-S938*`, `SM-S948*`). [Geometry](ultra_island_geometry.c) uses a 23 pt
lens at y=6.7 on 480 × 1040 pt screens and scales it for 440 and 360 pt tiers.
S26 Ultra uses the family profile pending measurement.

## SpringBoard layout

On [S24 Ultra 24B156 boot 39](../../docs/port-handoff/island-boot39.md), both aperture
windows predated the hook. All 32 reloads found zero views. Startup now checks connected
scenes for `SBSystemApertureWindow` and the capture shim's `SBSystemApertureViewController`
child. Visibility events catch later windows. Reloads repeat discovery only without
tracked controllers. Boot 40 found two attached views.

- [Resolve both curtains](ultra_island_targets.h) independently. `_magiciansCurtainView`
  and `_highLevelMagiciansCurtainView` can occupy different windows. Track stock frame,
  bounds and center. Restore a displaced primary when it becomes secondary. Reapply
  after layout and `_handleCurtainUpdatesFromPreferences:` even without a resize.
- Leave alpha, windows, indicator portals and gestures to SpringBoard. Off reuses a
  transparent mask on idle covers and the primary. Remove only that mask on exit, privacy
  indication or expansion. An external mask wins, which can leave the view visible and
  withhold acknowledgement.
- An indicator overrides `hideActive`. Before the first stack description, keep stock
  geometry for current or outgoing elements. After idle, ignore retained dismissed elements.

## Home Screen grid

V54 can load the dylib on SM-S928 with `ONEIOS_HOME_GRID_ONLY=1` (no Island hooks or
listener). `ONEIOS_HOME_GRID=1` adjusts only centered 4×6 or 4×7 root pages on
480 × 1040 pt displays. Check method encodings, 440 or 480 pt page width (±2), side
difference ≤1 pt, 98–103 pt pitch and room on both edges. Reduce each side inset by
`1.5 × (114 − pitch)` to reach 114 pt center spacing. Icon size, vertical
positions, Dock, folders, App Library and saved arrangements stay unchanged.

On SM-S928B 24C69 a 440 pt page left 165 px before the first 204 px icon. After
waiting for nonzero metrics and using the primary screen for detached lists, `oneios-home:`
showed 4×6 pitch 100.67 → 114.00 and inset 35.00 → 15.00.

For an authorized settings change, record `oneios-tool phone conf show` first.
`oneios-tool phone conf set ikernel-home-grid=0` disables automatic layout next switch.
Restore the prior value or use `oneios-tool phone conf unset ikernel-home-grid` if absent.
Automatic updates preserve manual installations.

## Preferences

Both companions atomically replace `/private/var/mobile/Library/Preferences/com.oneios.island.plist`,
send a nonblocking wakeup to sibling `.oneios-island.sock` and post `org.oneios.island.changed`.
SpringBoard coalesces by file metadata and applies on the main queue. UIKit checks
`org.oneios.island.applied` against `updatedAtMs` for attached views. Its preview updates
immediately, saves at most once per 125 ms during drags and commits on release. Mode
changes reset the preview to idle. Standard keeps compact settings. Reset restores the preset.

| Key | Default | Effect |
|---|---|---|
| `mode` | `punch_dot` | Compact when idle. `off` hides the idle pill. `standard` restores stock geometry and opacity. |
| `topOffsetPt` | `-5.5` | Offset from the 11 pt reference top. The slider spans −11.0 to −4.3 pt, giving 0 to 6.7 pt of travel on the 480 pt tier. |
| `compactScale` | `0.50` | Scale stock dimensions by 0.30–1.0. Height is at least 24 pt and grows as needed to cover the lens. |
| `hideActive` | `false` | Inverse of Expand for Live Activities. When set, `punch_dot` keeps activities compact and `off` hides them. Privacy indicators keep stock layout. |

## Host checks

Run these commands from the checkout root on Linux with Clang, the GNU Objective-C runtime and
headers, and Swift 6. If Clang already finds the Objective-C headers, omit `-idirafter`.

```sh
D=out/island-tests
U=userland/ultra-island
M=userland/OneiOSApp/OneiOS/Models
mkdir -p "$D"
cc -std=c11 -Wall -Wextra -Werror -fsanitize=address,undefined \
  "$U/ultra_island_geometry.c" "$U/test_ultra_island.c" -lm -o "$D/test-geometry"
"$D/test-geometry"
clang -Wall -Wextra -Werror -idirafter "$(gcc -print-file-name=include)" \
  "$U/test_island_targets.m" "$U/ultra_island_geometry.c" -lobjc -lm -o "$D/test-targets"
"$D/test-targets"
swiftc -swift-version 6 "$M/TelemetryModel.swift" "$M/IslandSettings.swift" \
  "$U/test_island_settings.swift" -o "$D/test-settings"
"$D/test-settings"
```

## Idle container and the frame-rate assertion loop

With an idle stack and attached compact cover in Punch Dot, keep the primary's stock
bounds and center and mask its empty content. This stops repeated aperture validation
and frame-rate assertions. Otherwise use the usual activity, indicator and mask rules.

On S24 Ultra 24B156 (2026-12-15), changing only the tweak cut post-drag SpringBoard CPU
from 175.9% to 1.9%. The 106.5 × 31.2 pt cover used y=6.7, scale 0.85 and offset −4.3.
The inactive update logged two acquire/cancel pairs. [Host fixtures and boot evidence](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/userland/ultra-island/README.md#idle-container-and-the-frame-rate-assertion-loop)
leave Off masks, Standard, Live Activities, indicators and visual placement unverified on device.
