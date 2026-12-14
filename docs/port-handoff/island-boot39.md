# S24 Ultra Dynamic Island settings after boot 39

## Failure on the phone

SM-S928B, native iKernel V54, iPhone18,2, 24B156. The evidence is in the local
`out/session-logs/2026-12-14/boot39/` directory. The iOS timestamps below are from the same log.

- The boot 38 and 39 host logs show injection. Boot 39's `island-check.txt` matches the boot 24
  layout binaries (`e839a4f8…` tweak and `ce52aa2a…` app) and records SpringBoard owning the
  datagram socket. The saved plist held `mode=off`, offset −10.9 pt, scale 1 and `hideActive=0`.
- In `ios-fail/early.txt` both 480 × 1040 pt Jindo windows appear at 13:39:34.500 and
  13:39:34.568. The main-queue installer ran at 13:39:37.263. Its initial read had
  `views=0 plist=ok` and the install had `curtain=1 notify=0 socket=1`.
- In `ios-fail/island-events.tsv` all 32 subsequent socket reloads had `views=0 plist=ok`.
  This includes both Off selections at 13:43:47 and 13:45:20. The app saved the changes and
  SpringBoard read them. The old code only enrolled covers inside a future controller layout
  and only looked up the primary at its end. Reloading an empty weak table could never recover it.

## Changes in [PR 275](https://github.com/akshaynexus/OneiOS/pull/275)

- **SpringBoard.** The 24B156 window creation paths install capture shims. The main shim adds
  the aperture controller as a child. Discover that child at install and on window visibility.
  Refresh the two real sensor covers and optional primary on layout, stack updates and reload.
  The before-CA preferences path calls `_handleCurtainUpdatesFromPreferences:` independently of
  controller layout. It follows the container update and SpringBoard's visible-content decision.
  The tweak checks the same indicator and element descriptions. A privacy indicator always retains
  stock presentation. A replaced primary regains its original geometry and opacity.
- **Companion.** Mode changes show the idle preview. The UIKit stock preset preserves the prior
  compact layout. Its footer waits for the matching save acknowledgement before claiming an apply.
  Both companions retain unrecognized layout keys. Swift now sends the same socket wakeup as UIKit
  and writes its preferences suite only on a failed file save. No plist migration is required.

## Linux validation

The [host tests](../../userland/ultra-island/README.md#host-checks) passed. On this Arch host GNU
libobjc was installed without its native development headers. Clang used
`-idirafter "$(x86_64-w64-mingw32-gcc -print-file-name=include)"` for the GNU runtime declarations
and linked the native `libobjc`. The replay in `out/boot40-island/replay.m` used the original
`setCurtainFrame` callback outside controller layout with fixture views. It enrolled zero views.
The new discovery code found both covers without a primary or later layout. The fixture also covers
replaced and unrelated views, dismissed elements, Live Activities, privacy priority and Standard.
These are host objects exercising the production selectors and policy, without UIKit rendering.

All six geometry tests passed with ASan and UBSan. The extracted UIKit preview matched the C
layout for 57,936 mode, activity, offset and scale combinations. The Swift fixture initially failed
with `missingIslandWakeup` on the old store. It passed with real local datagrams, atomic preview
and final saves, legacy offsets, custom scale and preserved extra keys. Swift 6 parsed the app
sources. No Xcode build was run.

```sh
T=tools/oneios-tool/target/debug/oneios-tool
D=out/boot40-island
$T build ikernel guest --src out/ikernel-cache/src/3bf37771725b \
  --guest-parts ultra-island,oneios-app --out "$D"
TWEAK="$D/guest/usr/local/lib/liboneios-ultra-island.dylib"
APP="$D/guest/Applications/OneiOS.app/OneiOS"
$T ios codesign --verify "$TWEAK"
$T ios codesign --verify "$APP"
$T ios macho-check --tbd out/ios27-tbd "$TWEAK" "$APP"
sha256sum "$TWEAK" "$APP"
```

Both signed arm64e binaries passed. A second check against stubs freshly generated with
`ios tbds --cache ../dsc-24B156` for the linked libraries plus UIKitCore and UIFoundation
resolved all 83 tweak imports and 164 app imports. The build log, checks and `sha256` file stay
under `out/boot40-island/`.

## Next phone validation

**Not booted.** During an inactive V54 sync stage the dylib and the complete
`guest/Applications/OneiOS.app/` from this output together. Preserve the live settings and other
modifications. Keep the boot 24 layout pair for rollback. No runtime, image or launchd change
is needed for this fix.

1. Check the guest log for `oneios-island: SpringBoard aperture installed` with `curtain=1`,
   `stack=1` and `covers=1`. On changing mode, expect `preferences reloaded (socket)` or
   `(notify)` with `plist=ok` and attached views, normally two covers and optionally a primary.
2. Confirm Off leaves only the physical camera hole when idle. In Punch Dot drag both sliders
   and compare the `oneios-island: compact` size and top with the real pill. Confirm Standard
   restores the stock position and opacity, then switching back retains the compact settings.
3. Check Music or a timer expands, accepts touches and collapses on dismissal. Check the camera
   and microphone privacy indicators in all modes, including with expansion disabled. Restore
   the owner's original settings and confirm persistence after reopening the app.
