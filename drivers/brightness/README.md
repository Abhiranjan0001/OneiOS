# Backlight service and ambient light in iOS

[OneiOSBacklight.cpp](OneiOSBacklight.cpp) drives the [host panel](../../runtime/bridges/brightness/README.md)
through `OB_CH_BRIGHTNESS`. [BacklightMode.inc](BacklightMode.inc) runs only
in backboardd through the Metal plug-in. [Native iKernel](#native-ikernel-display-discovery)
must keep a different display-discovery path.

## The backlight service

The hosted driver adapts iOSPlus10's Mi A3 patches
`2201-laurel-backlight-panel-power.patch` and `9005-laurel-backlight-calibration.patch`.
iOSPlus10 documented 20H392 and 23F84. The observed request formats below
apply to iPhone18,2 24A446.

1. [oneios_drivers_start](../bridge/OneiOSBridge.c) calls `oneios_backlight_start()`
   before battery and HID setup. Wait up to 1 s for `OB_BRIGHT_QUERY`.
   `oneios_bl=0` disables the service. Check `ONEIOS BACKLIGHT: on:` or `off:`.
2. Publish `backlight-control=true` and name the service `AppleARMBacklight`.
   The collection already contains that class in AppleARMPlatform, matched
   on `IOPlatformDevice` named `backlight`. Duplicating it would break load.
   Never add that node to the guest device tree without a working hardware
   implementation.
3. For `IOObjectConformsTo`, wait up to 600 s for the original metaclass.
   Link the `OneiOSBacklight` superclass to it only after checking its ancestry
   and finding a unique `IOService` pointer. Undo failed conformance.
   This runs no original methods. A client calling Apple-specific methods
   directly would be unsafe. `oneios_bl_conform=0` disables the link.
4. Grant property writes to backboardd only (`NativeSandboxGrantProcess`,
   Droid-VM-UniXNU `zzwb-native-sandbox-grant-set-properties.patch`). Its
   sandbox otherwise rejects `FadePeriod` on a replacement backlight.

### Capabilities and calibration

| Property | Value |
| --- | --- |
| `IODisplayParameters.brightness` | Range 0–255, initial value from the host |
| `BrightnessMilliNits` under `IODisplayParameters` | Min, max and current in millinits, e.g. 38–500000 on S24 Ultra |
| `max-nits`, `min-nits`, `brightness-nits` | Whole maximum and rounded-up minimum, current in signed 16.16 |
| `backlight-calibration-parameters` and `backlight-marketing-table` | 17 points, maximum × squared slider bounded by the panel minimum. Publish product and panel low, mid and high values with zero currents. Omit `digital-dimming-min-nits`. |
| `LmaxProduct`, `LmidProduct`, `LminProduct` | 16.16 nits. Four bytes for max, numbers for mid and min. At 500 nits use 125 and 1 for mid and min. |

Fail service creation if calibration is missing. On 23F84 omission caused
`_DisplayCreateWithCapabilitiesAndID` to fault. On 24A446, publishing whole
numbers instead of 16.16 made mid and min appear as 0.001907 and 0.000015 nits.
Compare `Lmid_product=125` and `Lmin_product=1` in the iOS log.

### Request decoding

[oneios_bl_request.h](oneios_bl_request.h) uses integer arithmetic in the kernel.
`OB_BRIGHT_SET` uses levels 0–65535, flags and a fade in milliseconds.

| Input | Handling |
| --- | --- |
| `brightness`, `FadePeriod` | Clamp 0–255 and scale to the bridge. The host squares this slider fraction. Fade is 16.16 seconds. |
| `DisplayBrightnessSliderPosition` | Signed 16.16 position 0–1. Ignore after the first positive `brightness-nits`. |
| `brightness-nits-cap` | Signed 16.16 nits. Retain a positive cap. A nonpositive value removes it. No panel write for a cap alone. |
| `brightness-nits` | Ignore nonpositive values. Clamp positive 16.16 nits, set `OB_BRIGHT_LINEAR` and publish the corresponding square-root slider value. |
| `DisplayBrightness` | Accept unambiguous IEEE number bits (2⁻²⁷ to 1), 4/8-byte little-endian data, decimal text or dictionary `Brightness` with `Period` in seconds. `Commit` marks a transaction. Reject ambiguous integers 0 and 1. |

24A446 `DoCFSerializeBinary` converts CFNumbers to signed long long and uses
31/63-bit widths for Float32/Float64. `Brightness number 0x0 (31 bits)` is a
lost fraction, so the driver needs the position or nits property. On
[9f6dc38](https://github.com/akshaynexus/OneiOS/commit/9f6dc38) a zero nits
request followed level 27496 while the display remained on. Never sleep touch
on a brightness value.

Hosted patch 0069 observes `IOMobileFramebufferRequestPowerChange` (selector
12) even if the method returns unsupported. `oneios_display_power_request`
logs raw transitions and sends `OB_BRIGHT_POWER` (zero Off, nonzero On).
Force the next level through. Otherwise `obl_send_wanted` suppresses identical
level/fade/flags for 1 s and `obl_publish_wanted` updates only changed
properties. This avoids restarting fades and allocating nine registry objects
per repeat during ~550 requests/s drags. Log the first 64 requests and every
64th, with a repeat summary every 1024. [Original decoder evidence](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/drivers/brightness/README.md#L196-L290).

## Diagnose a slider that does nothing

| Signal | Cause and check |
| --- | --- |
| No `ONEIOS BACKLIGHT:` requests | Confirm service registration and `the service conforms to AppleARMBacklight now`. Check for a `native-sandbox-grant` rejection. |
| `Set VM Mode 3 BLControl` or `No container for handle Display(id: 1)` | `IsVirtualDevice` from `kern.hv_vmm_present` selects `VMBLControl`, a remote XPC listener for `com.apple.virtualization.corebrightness`. Verify the plug-in loaded before BrightnessSystem. |
| `UseSyncBrightnessTransactionForDisplay: 1` with `no brightness handler registered` on hosted XNU | Core Animation expects a DCP handler. The hosted plug-in forces `useSyncBrightnessTransactionForDisplay:` to NO so BLControl sends nits directly. |
| Nits requests follow the slider | Compare guest `request` levels, host `brightness:` writes and actual panel response. |

In the November 12, 2026 sessions, the plug-in loaded 20–90 ms before
BrightnessSystem. The startup freeze cleared after 1.2 s. As in UniXNU-sheng's
`BacklightMode.m`, change `initBLControl:` from 3 to 1 only. Keep `vmm-present`
for AMFI, VirtualAudio, Bluetooth and QuartzCore. `oneios-bl-mode=0` keeps the
original mode. `oneios-bl-sync=1` independently keeps the synchronous selector.
The hooks check method signatures and log incompatible versions.
The November 23 session (kernel `988c2a7b`, runtime 0.1.16 with local fixes)
showed only one effective nits write, level 22020, despite a 168 → 218.75
luminance ramp. [CoreBrightness trace](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/drivers/brightness/README.md#L119-L195) · [Calibration evidence](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/drivers/brightness/README.md#L291-L335)

## Native iKernel display discovery

The NativeMetal bundle includes the hosted `BacklightMode.inc` hooks. In both 24B156 and 24C69,
`-[BLControl findDisplays]` consults `useSyncBrightnessTransactionForDisplay:` before calling
`handleCAWindowServerDisplay:`. Forcing NO skips that handler. In
[#597](https://github.com/akshaynexus/OneiOS/issues/597) and
[#598](https://github.com/akshaynexus/OneiOS/issues/598), the subsequent `handleCADisplay:`
path reached `DisplayCreateWithCapabilitiesAndID` without the required `context.display`.

For iOS `backboardd` with NativeMetal, [iKernel](../../runtime/ikernel/src/bsd_sysctl.rs) supplies `oneios-bl-sync=1` to the plug-in's
`kern.bootargs` check. This leaves the original selector in place, as with Reims. Hosted XNU
keeps its existing slider workaround. The iKernel `bsd_sysctl` host test exercises the bundle's
sysctl query on both supported Adreno models. On a phone, check the iOS log for
`OneiOS backlight: oneios-bl-sync=1: CoreBrightness keeps frame-synchronous brightness` and
verify that the panel follows the slider. Not booted with the fix.

## The light sensor

`OB_BRIGHT_ALS` carries millilux, clear, infrared and UV. `oneios_als_read`
retains the last sample, `oneios_als_listen` passes changes to HID and
`oneios-als-millilux` exposes the value. The [HID archive](../../kernel/patches/oneios-hosted/hid/README.md)
builds [OneiOSALSDevice](OneiOSALSDevice.cpp) against `OriginalHidDeviceABI.h`.
Start it after IOHIDFamily, touch and buttons.

- With `oneios-als-spu=0`, usage `0x20/0x41` and vendor `0x05ac` target
  AppleHIDALSService's `AppleUSBALSService`. A November 11 host boot showed
  attachment without a sensor. CoreBrightness use of this fallback remains unverified.
- With hub light, xnuhost adds `oneios-als-spu=1`. Use Apple's `0xff00/4`, SPU,
  Built-In, VendorID `0x5ac` and Placement 0. `ALSCurveInfo` maps
  `E0a/E0b/E1/E2` 0/10/150/1500 lux to `L0a/L0b/L1/L2` 3/30/150/500 nits,
  `Prefs.thirdSlope=0`. Sources are ios-redfin 23019ab4 patches 0971 and 1298
  and Jesvi-iOS a13e406 `inject_sensors.c` (both MIT).
- [HID reports](oneios_als_hid.h) carry lux in accelerometer fields because
  IOHIDEventDriver does not dispatch ALS here. Report 1 uses three little-endian
  16-bit values `lux & 0x7fff`, `lux >> 15`, `millilux % 1000`.
  [OneiOSALSEvents.cpp](../../kernel/patches/oneios-hosted/hid/OneiOSALSEvents.cpp)
  converts dispatch to an ambient-light event.
- Feature report 2 carries `ReportInterval` (Sensor `0x030e`). On 0 → positive,
  schedule the cached reading in 10 ms, targeting ≤15 ms. Repost 20 ms after
  wrapper installation to beat `FirstALSSampleTimeout` (250 ms) and avoid a
  435-nit flash. Compare `ONEIOS ALS: wake:` and `ONEIOS ALS: 60 s:` samples
  with dispatched events.

### Auto-brightness and iOS's sliders

On 24A446 `CBBrightnessBroadcaster init failed` is expected. Its product ID
check excludes iPhone18,2. With `CBUIBrightnessNotificationTakenOver` false,
backboardd handles `BrightnessSystemDidChange` with options 4 and posts
`UIBacklightLevelChangedNotification` (5% steps × 10⁶) outside an explicit
`BKSDisplayBrightnessTransaction`. UIScreen posts
`UIScreenBrightnessDidChangeNotification` and Control Center reads
`BKSDisplayBrightnessGetCurrent()`. Check for an unmatched `Begin transaction:`
if the slider stalls. In v0.1.44, 1077 backboardd changes followed AABC ramps,
including 88.53 → 25.22 nits and 0.420 → 0.228 slider value over 8 s. This
confirms the input to the UI, not visible movement.

Missing `CBALSNode` fields can log five warnings per node across four nodes.
Defaults are orientation, placement and sensor type 0, fast/super-fast/slow
integration 100000/99000/250000 µs. Do not publish timings just to silence
these. Without `FDRCalibration`, AABC reads Float32 microseconds over its own
0.1/0.05/1.6 s defaults. It reloads them only when calibrated. Type 8, 9 or
11 enables a separate AABC flag. [Original product IDs and analysis](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/drivers/brightness/README.md#L352-L415).

Run `drivers/tests/host.sh` for [request](test_bl_request.c) and
[descriptor](test_als_hid.c) tests. Confirm slider, fade, wake and changing
ambient light on the target engine separately.
