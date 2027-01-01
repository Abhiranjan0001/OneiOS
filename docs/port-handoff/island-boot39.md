# S24 Ultra Dynamic Island settings after boot 39

On SM-S928B iPhone18,2 24B156, [Boot 39](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/island-boot39.md#failure-on-the-phone)
loaded the Boot 24 tweak (`e839a4f8…`) and app (`ce52aa2a…`).
SpringBoard owned the socket and read Off, −10.9 pt, scale 1 and
`hideActive=0`. Both 480 × 1040 pt Jindo windows predated installation
by about 2.7 s. All 32 later socket reloads, including both Off selections,
reported `views=0 plist=ok`. Waiting for future controller layout left
the weak table empty.

## Discovery and preferences

The [layout hooks](../../userland/ultra-island/README.md#springboard-layout)
in [PR 275](https://github.com/akshaynexus/OneiOS/pull/275) find the aperture controller under the window’s capture shim
at install and visibility changes. Refresh both covers and the optional
primary on layout, stack changes and reload. The before-CA path
`_handleCurtainUpdatesFromPreferences:` runs independently after the
container and visible-content decision. Check indicator and element
descriptions there. Privacy indicators take priority. Restore displaced
primary geometry and opacity.

Both companions keep unknown keys. Mode changes preview idle state.
UIKit preserves compact settings under Standard and waits for the matching
save acknowledgment. Swift shares the socket wakeup and uses the preferences
suite only on file-save failure. No migration is required.

## Boot 40 on S24 Ultra

The [discovery and companion changes](https://github.com/akshaynexus/OneiOS/commit/471505b4) yielded `views=2 plist=ok` with
`curtain=1 notify=0 socket=1 stack=1 covers=1`. After charging disappeared,
the same inactive-content alpha property triggered 81,054 backlight
assertion messages in 73.03 s, including cancellations. Boot 39 had two.
Swaps increased from 82 to 98 in 56.85 s.

SpringBoard reads alpha back during transitions. Ending an assertion
triggers another preferences check. Off forced zero on every request,
so a nonzero target never settled. Leave both alpha setters intact.
Install one transparent mask per eligible idle view. Existing UIKit or
layer masks take priority and can prevent hiding and acknowledgment.

## Verification

The [host tests](../../userland/ultra-island/README.md#host-checks) found both covers without further layout or a primary,
including replacements, unrelated views, dismissed elements and privacy
priority. For 128 requests for alpha 1 the old setter always read zero.
The fix needed one transition and one mask per view. Objective-C and
geometry fixtures passed ASan and UBSan. UIKit preview agreed with C
on 57,936 combinations. Swift’s `missingIslandWakeup` regression passed
with local datagrams, atomic saves, legacy offsets and custom scale.
These checks exclude UIKit rendering.

For a matching 24B156 stub set in `out/ios27-tbd`, run

```sh
oneios-tool build ikernel guest --guest-parts ultra-island,oneios-app
TWEAK=out/ikernel/guest/usr/local/lib/liboneios-ultra-island.dylib
APP=out/ikernel/guest/Applications/OneiOS.app/OneiOS
oneios-tool ios codesign --verify "$TWEAK"
oneios-tool ios codesign --verify "$APP"
oneios-tool ios macho-check --tbd out/ios27-tbd "$TWEAK" "$APP"
```

The historical arm64e builds resolved 83 tweak and 164 app imports,
including UIKitCore and UIFoundation. Mask dylib SHA-256 was
`6a7529d7b0935ae40e7d005996328714053a7bb092c10ded2f29e6e80aef534d`.
[Later Punch Dot evidence](../../userland/ultra-island/README.md#idle-container-and-the-frame-rate-assertion-loop)
leaves Off unverified.

1. For an installed tweak, [update and back up only the dylib](../build/v54.md#choose-the-component).
   Keep the app and settings intact. Check the installation markers above
   and socket or notify reloads with attached views.
2. Dismiss charging in Off. Confirm responsive transitions, a bare camera
   hole at idle and no repeating alpha assertion.
3. Compare both Punch Dot sliders with `oneios-island: compact` size and top.
   Check Standard restores stock geometry and opacity and preserves compact settings.
4. Check Music or timer expansion, input and dismissal. Verify camera and
   microphone indicators in every mode, including disabled expansion.
   Restore original settings and reopen to confirm persistence.
