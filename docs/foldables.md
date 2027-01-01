# Galaxy foldables and the experimental iPhone Duo profile

Only the **unfolded Fold5** has a documented boot here. [#453](https://github.com/akshaynexus/OneiOS/issues/453) used
iKernel and iOS 27.2.1 (`24B156`). No result establishes live cover switching
or a boot of iPhone Duo (`iPhone19,4`, `24B91034`).

## Host device matrix

The [runtime table](../runtime/bridges/hw/host_device.rs) targets the open panel.
All six profiles set a 120 Hz panel fallback, bridge fallback, 20 Hz sensors
and 2048 MiB return reserve. All except Flip6 explicitly select Treble haptics.
`takeover: false` marks takeover untested. Only Fold5 and Flip6 have measured
panel data below. The other dimensions are estimates.

| Galaxy Z | Model prefix and device | SoC / Adreno | Open fallback | Cover |
| --- | --- | --- | --- | --- |
| [Fold5](../profiles/host-galaxy-fold5-sm8550.toml) | `SM-F946` / `q5q` | SM8550 / 740 | 1812×2176, rotated | 904×2316 at 120 Hz |
| [Fold6](../profiles/host-galaxy-fold6-sm8650.toml) | `SM-F956` / `q6q` | SM8650 / 750 | 1856×2160 | 968×2376 at 120 Hz |
| [Fold7](../profiles/host-galaxy-fold7-sm8750.toml) | `SM-F966` / `q7q` | SM8750 / 830 | 1968×2184 | 1080×2520 at 120 Hz |
| Flip5 | `SM-F731` / `b5q` | SM8550 / 740 | 1080×2640 | 720×748 at 60 Hz |
| [Flip6](flip6.md) | `SM-F741` / `b6q` | SM8650 / 750 | 1080×2640 | 720×748 at 60 Hz |
| Flip7 | `SM-F766` / `b7r`, `b7s`, `b7q` | s5e9955 or SM8750 | 1080×2520 | Unknown |

The Flip's tall main panel suits the portrait [iPhone18,2 profile](../profiles/ios-27.2.1-iPhone18,2.toml).
On a nearly square Fold, that layout can produce pillarboxing or distorted
UIKit metrics. Fold rows advertise `ipsw-profile=24B91034` for experimental
dual geometry. The [app manifest](../devices.json) still offers only `24C69`,
`24B156` and `24A446` on these phones. A host hint never changes the installed image.

## Galaxy Z Fold5 measurements

Both command-mode panels exposed 120, 96 and 60 Hz in One UI, backlight maximum
765 and touch axes 0–4095. Runtime 0.1.108 committed 2176×1812 at 120 Hz on CRTC
181. iOS drew 1812×2176 with `panel-rotate=270` clockwise.

| Panel | DRM connector / CRTC | Backlight | Touch |
| --- | --- | --- | --- |
| Inner | `card0-DSI-1` / 181 | `panel0-backlight` | `sec_touchscreen`, event8, `tsp1` |
| Portrait cover | `card0-DSI-2` / 243 | `panel1-backlight` | `sec_touchscreen2`, event13, `tsp2` |

Android reported `SW_LID` on `flip` (event2) and `hall_ic/flip_status` changed
from 1 to 0. Panel and touch handover took about 2.4 s. Only the sensor hub
exposed half-fold state (65686, hinge angle type 36 and 65695).

## Unlisted foldables

For a complete unmatched identity, [automatic detection](../runtime/bridges/hw/host_device.rs)
classifies `SM-F9*` or `q[0-9][qrs]` as `fold-book` and `SM-F7*` or
`b[0-9][qrs]` as `fold-flip`. Otherwise a panel with a short edge of at least
1200 pixels and at least 72% of its long edge suggests a book. Two built-in
connectors without such a mode suggest a clamshell.

1. Prefer the same form factor and SoC or platform (`base-by=form-factor+soc`).
2. For Samsung, try the newest matching family (`fold-family`).
3. Otherwise try the SoC across all rows, then the newest matching form factor.

Automatic profiles require iKernel, DRM takeover and hardware Metal. They
use Samsung or Treble bridges, Treble haptics and fallback. A non-primary DRM
card or `drm-amdgpu` selects Treble display. Measured geometry wins over the
base fallback. The base can supply 20 Hz sensors and the 2048 MiB reserve,
but never its validation status, guest profile, rotation, GPU or clock policy,
boot arguments, pen setting or brightness cap. See [profile diagnostics](porting.md#1-record-the-exact-device-and-collect-a-baseline).

## Experimental iPhone Duo guest

The [V68AP profile](../profiles/ios-27.2.1-iPhone19,4.toml) records the December 13,
2026 metadata for arm64e T8160 (chip `0x8160`, board `0x0E`), build `24B91034`.
The ZIP directory and `v68ap` Customer Erase Install identity identified 13 of
188 members, 11.16 of 12.81 GiB uncompressed. The profile lists the three volumes,
`DeviceTree.v68ap.im4p` and `kernelcache.release.v6x-pandia`. AEA hashes remain
incomplete. Inspect the local record first. The second command checks remote
metadata without fetching the full archive.

```sh
oneios-tool image profile profiles/ios-27.2.1-iPhone19,4.toml --members
oneios-tool image check-ipsw profiles/ios-27.2.1-iPhone19,4.toml
```

- [Camera preparation](../tools/oneios-tool/crates/oneios-fwprep/src/camera.rs)
  derives `V68/AVCaptureSession.plist` from identity, stripping `AP` or `DEV`
  with a directory fallback. Removing sidecar, ANE, Apple ISP and shader prewarm
  dependencies limits `cameracaptured` memory pressure.
- [Registry preparation](../tools/oneios-tool/crates/oneios-fwprep/src/registry.rs)
  fills V68 syscfg placeholders, removes exclave flags and publishes backlight
  and haptics. It prunes unemulated WLAN, baseband and external display nodes
  to avoid a 30 s framebuffer wait. Only `disp0` has an `IOMobileFramebufferShim`.
  A second internal pipe may be necessary.
- [Cache patches](../tools/oneios-tool/crates/oneios-fwprep/src/cache.rs) for
  `24B156` do not validate the Duo cache UUID or QuartzCore offsets
  (`AccelServer::renderer`, `CAMetalContextCreate`). Hosted prelink and XNU
  compatibility, native scanout and 256-byte-aligned SDR surfaces need validation.

## Tester feedback checklist

1. Follow the [porting baseline](porting.md). Keep raw data local. Report
   both connectors, modes, backlight paths and manual maxima, inner and cover
   touch axes, side keys, vibrator, lid and hinge devices. Never grab side keys.
2. For an authorized boot, report the initial fold state, guest build, engine,
   GPU and scanout, touch alignment, audio, haptics, Wi-Fi, camera, temperatures
   and return. Guest hinge events and live panel switching remain unimplemented.
3. Separate the Fold5/6 pen tests from touch. Fold6/7 still need touch maps
   and backlight limits. Measure skin and SoC trips on each Fold, especially
   Fold7's Oryon. Share [redacted evidence](porting.md#4-test-and-submit-evidence).
   Link the public boot report from the [device tracker](https://hackios.appaiproxy.com).
