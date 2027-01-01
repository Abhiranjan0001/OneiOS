# Touch, S Pen, brightness and motion

[Hardware bridges](hardware.md) · [Device coverage](../README.md#devices) · [Panel power](hardware-power.md#s24-ultra-panel-policy-boot-35)

## 7a. Panel backlight and ambient light

Use the [host bridge](../runtime/bridges/brightness/README.md) for safe panel
inspection, write failures and touch power. The [guest driver](../drivers/brightness/README.md)
covers CoreBrightness, sliders, calibration, ALS events and firmware interfaces.

The S24 Ultra's `E3_S6E3HAF_AMB679FN01` runs in command mode. The device tree
(lines 9233–9243) selects `bl_ctrl_dcs`, minimum 1, default `0x9f6` (2550).
It omits `bl-max-level`. The 25500 and `0xfff` values belong to `PBA_BOOTING`
panels. Check `panel0-backlight/max_brightness` (12750 observed). Samsung's
vendor `ss_dsi_panel` builds DCS commands from `ss_candela_map_table_revA`.
See [firmware evidence](s24u-firmware-mining.md) for per-refresh brightness
and gamma banks, HBM coupling and flicker on a switch to 120 Hz.

On iKernel with NativeMetal, keep CoreBrightness's frame-synchronous choice.
Verify the first frame and slider on S24 Ultra and S23 Ultra after the
[discovery fix](../drivers/brightness/README.md#native-ikernel-display-discovery).
For [zero lux](https://github.com/akshaynexus/OneiOS/issues/467), compare
True Tone in darkness and daylight with Night Shift off. Check
`brightness/als: first ALS reading`, `HID ambient light sensor (XYZ)` and
`display colour matrix` against panel white point and auto-brightness.
Both fixes have host coverage. Visible behavior needs device checks.

### Brightness limits

24A446 QuartzCore reads `MaxNits`, `MinNits`, `MaxNitsEDR` and
`EDRPotentialHeadroom` via `IOMFBDisplay::update_brightness_capabilities`.
The iPhone18,2 `/backlight` and `/exbright` tree values decode to potential
and reference headroom 8 and 12, EDR maximum 1600 nits, user maximum 1060,
boot 80, gamma 2.2, product limits 10–3000 and DBV 117–2047. The hosted
8-bit sRGB path advertises 0.038–500 nits, headroom 1 and no EDR keys.
Before adding EDR, verify the panel's `HDR types` and `luminance max` log
and [half-float display path](../kernel/patches/oneios-hosted/display/README.md).

S24 Ultra Boot 15e logged 19 trusted readings (4–18 lux) and ramps to
94.6–102 nits. Without V54 AAB limits the default curve used 97.37 nits at
0 lux and 150 at 600 lux. V54 uses `aab-constraint-e2/l2` 600/220,
`l0b` 135 and `emax/lmax` 5000/1060. Missing `aab-cap-e/l` produced a
4/0/0 size mismatch. Scaling these for 500 nits still needs an A/B boot.

<a id="7b-touch-screen-and-buttons-fable-hid-2026-11-11"></a>
## 7b. Touch screen and buttons

**Never grab side keys.** The Volume Up + Volume Down watcher must see both
keys for return. The S24 Ultra rocker produced six events in three seconds.
OneOS `7839e4b` tolerates releases under 0.5 s. Use capabilities to discover
nodes. The event numbers below came from one One UI 8 session.

| Source | evdev | Hosted HID |
|---|---|---|
| `gpio-keys`, event0 | `KEY_VOLUMEUP` 115 | Consumer Volume Increment |
| `pmic_pwrkey`, event1 | `KEY_POWER` 116 | Consumer Power, discard autorepeat (2) |
| `pmic_resin`, event2 | `KEY_VOLUMEDOWN` 114 | Consumer Volume Decrement |
| No physical Home key | `KEY_HOMEPAGE` 172 | Consumer Menu |
| No physical ringer switch | `KEY_MUTE` 113 | Toggle Telephony Ring Enable. iOS polarity unverified. |

`sec_touchscreen` (event8, direct) is a Synaptics S3916T, firmware
SY35030014. It reports protocol B, ten slots, X/Y 0–4095, major/minor
0–255, IDs 0–65535 and no pressure. `sec_touchpad` (event9) has similar
axes but is a pointer. OneiOS leaves game mode, dead zone, grip and palm
settings to firmware. [Observed capabilities and status](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/hardware-input.md#L147-L160).

### Hosted XNU

1. [input.rs](../runtime/xnuhost/src/input.rs) reads shared evdev devices.
   `touch-exclusive=1` can grab only `sec_touchscreen` for takeover or
   bench+SHM preview. Preview opens no side keys. Stop releases the grab
   before waiting for the reader. A closed descriptor releases it on exit.
2. `/arm-io/input-0` carries axis ranges, side keys and `EV_MSC/MSC_TIMESTAMP`
   scan ticks (low 32 bits, 19.2 MHz on S24 Ultra, wrap ≈223 s).
   After `SYN_DROPPED` skip through `SYN_REPORT` and resync slots and keys to
   prevent stuck contacts. Only complete, consecutive motion reports of the
   same shape can merge. Preserve first motion after down, key and contact
   transitions, partial reports and pen order.
3. `DroidVMVirtioInput.c` and `OneiOSSideKeys.inc` feed two NativeHidInput
   devices, a built-in, display-integrated ten-finger digitizer and buttons
   with a boot keyboard. Apple's IOHIDFamily and IOHIDEventDriver deliver
   `handleReportWithTime` scan times to backboardd. See [HID and latency](../kernel/patches/oneios-hosted/hid/README.md).

Each axis maps to 0–32767 on the S24 Ultra's 1440 × 3120 panel.
Account for letterboxing separately. For SpringBoard edge gestures,
[hosted NativeHidInput](../tools/oneios-tool/crates/oneios-kernel/src/staged/mod.rs)
flags about 3 mm on each edge (54/1320 on X, 54/2868 on Y).
[Native iKernel](../runtime/xnuhost/src/ikernel_host/touch.rs) snaps only
the rotated DOWN position at the top and bottom (5 mm of 157 on SM-S948).
MOVE stays raw and UP repeats the last position. Unknown panel height
disables snapping.

### Firmware double-tap to wake

Hosted exclusive takeover forwards `KEY_WAKEUP` from `sec_touchscreen`
on matching Galaxy S23, S24 Ultra, S25/S25+/S25 Ultra and Snapdragon
S26/S26 Ultra profiles. Check model, device and SoC. Only SM-S928B permits
missing device or SoC properties. iKernel uses the selected touchscreen's
wake capability, excluding stylus, side-key, wearable and power devices.
SM-S928 also recognizes raw double taps during AOD. Explicit Off excludes
raw taps. Awake panels ignore firmware wake events.

`touch-wake-gesture=0` disables forwarding. iKernel also honors
`ONEIOS_TOUCH_WAKE_GESTURE=0`. Wake never unlocks the guest or enables AOD.
Verify a real double tap from locked and dark on each new family.

### iKernel touch discovery and rotation

[Native touch](../runtime/xnuhost/src/ikernel_host/touch.rs) scans
`event0..63`, prefers `sec_touchscreen` and direct multitouch, and accepts
non-direct non-stylus MT as fallback (HONOR `thp`, `ts_kit`). No grabs.
Startup lists skipped candidates, axes and protocol. Without
`first touch frame from PATH sent to iOS`, check the device or vendor daemon.

- **Stuck first finger.** Protocol B has `ABS_MT_SLOT` and sends ID −1 on
  lift. Protocol A lists contacts separated by `SYN_MT_REPORT`. Track by ID
  or position in the frame and lift missing contacts. HONOR PTP-N59 report
  87 selected `input_mt_wrapper` (event6, 10111 × 22399 on 1280 × 2800).
  Confirm its protocol in a new report. THP can depend on a vendor daemon.
- **Rotated input.** `touch-rotate=0|90|180|270` turns normalized
  coordinates clockwise before rim snapping. Default 0. SM-F971U report 92
  selected DSI-1 (connector 70, 1848 × 2448) and event10, both axes
  0–4095. Those ranges cannot distinguish 90° from 270°. Check the logged
  Android `.idc` orientation. In the iOS OneiOS app, choose Overview →
  Touch & S Pen → Touch Rotation. `touch_rotate.request` applies next frame
  and saves `touch-rotate=N` in `config/xnuhost.conf`. Check `saved as`
  or `not saved`. Select the previous angle to revert.
- **No connected panel.** Exynos can put `sgpu`/`amdgpu` on card0 and
  `exynos-drm` DSI-1 on card1. With fallback enabled, KMS checks cards 1–7
  after an empty card0. Automatic `drm-amdgpu` or a first panel elsewhere
  selects Treble scanning cards 0–7. `DRM_IOCTL_VERSION` identifying Exynos
  triggers a CRTC/plane reset before atomic modeset. Inspect per-card
  connector rejections. Galaxy A57 report 80 (SM-A576B, s5e8865,
  1080 × 2340 at 120 Hz) predates this selection. Automatic discovery
  does not establish A-series iKernel support.

Host regression tests cover these paths. Reports 80, 87 and 92 in the
[log audit](https://github.com/akshaynexus/OneiOS/issues/551) used runtime 0.1.114. [Original logs and test names](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/hardware-input.md#L223-L272).

## 7f. S Pen

The Galaxy S24 Ultra profile sets `pen=auto`. The generic configuration
starts with `pen=off`. Check image and session overrides before comparing
devices. Wacom EMR writing requires neither battery nor Bluetooth pairing.

### Digitizer and power

`sec_e-pen` (event11 in runtime 0.1.15) reports X 0–7229, Y 0–15662,
pressure 0–4095, distance 0–255 and tilt ±63 without axis resolution.
Samsung queries IC maxima at probe (DT fallback 7315 × 15687, fuzz 4).
The driver has no transform or `INPUT_PROP_DIRECT`. The 0.462 aspect ratio
gives `pen-rotate=auto` 0°. Verify origin with a top-left Notes stroke,
distance polarity with `height a..b/255 hovering` and palm rejection with
the separate finger digitizer active.

- Reports carry X/Y, `BTN_STYLUS`, `BTN_TOUCH`, `ABS_PRESSURE`,
  `ABS_DISTANCE`, `ABS_TILT_X`, `ABS_TILT_Y` and `BTN_TOOL_PEN` or `BTN_TOOL_RUBBER`.
  No `BTN_STYLUS2`. The driver drops the first proximity
  frame. Leave clears pressure, button and tip before distance and tool
  keys in a second frame. `SW_PEN_INSERT=1` means removed.
- `sec,enable_sysinput_enabled` lets the [brightness bridge](../runtime/bridges/brightness/README.md)
  wake `sec_epen/enabled` with the touch IC (`ONEIOS_PEN_IC=1`). In AOP
  survey mode the pen may emit only `KEY_WAKEUP_UNLOCK`, `KEY_HOMEPAGE`
  or taps. Suppress those keys. Never grab the digitizer.

Sources include `wacom_core.c` in Elchanz3/android_kernel_samsung_pineapple_e3q
`34d7e2d` and samsung-sm8650's lineage-22.1 kernel, plus `wacom@56`
(`wacom,wez02`) in `samsung/e3q_eur_openx_w00_r09.dts` at `2f6a973`.
[Driver investigation](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/hardware-input.md#L293-L330).

### Delivery and Pencil recognition

[pen.rs](../runtime/xnuhost/src/pen.rs) selects `BTN_TOOL_PEN` with X/Y
and pressure, preferring tilt, button, distance and pen name. Reject side
keys and multitouch. Normalize position to 0–32767, tip pressure to
0–4095 and hovering height to 1–255. Treat the S24 Ultra tilt as degrees
(clips at 63°). Resync after `SYN_DROPPED`.

The filter uses scan times to limit movement to 120 Hz (8.33 ms). Range,
tip, eraser and button changes pass immediately. Coalesce the latest
position and highest contact pressure, drop subpixel hover movement and
flush a pending final position on the deadline. Unchanged frames cost
no guest events.

**iKernel** sends `IDPN` stylus events including stationary hover height and
tilt changes. Range-out retains the last positive child Z while clearing
range and touch. Otherwise `__UIEventHIDPencilMaximumPositionZForEvent`
returns zero and UIKit misses `RegionExited`. `ONEIOS_IKERNEL_PEN_MODE=touch`
restores tip-only compatibility. [Side-button actions](s26.md) use `IDKY`
(Telephony `0x0b/0x2d` for Action, Consumer `0x0c` for media/volume) or
toggle host speaker gain. UIKit double tap and squeeze are separate
generic-gesture events (type `0x27`).

**Hosted XNU** adds `oneios-pen=1` and a second virtio device
`/arm-io/input-1`. `KIND_PEN` recognizes a direct device, computes polar
angles and dispatches report 4 through the SPI NativeHidInput driver.

| Stage | Contract |
|---|---|
| Driver | Built-In, DisplayIntegrated, DigitizerCollectionDispatch, Stylus `0x0d/0x20`. Tip, barrel, range, eraser, X/Y, Z 0–255, pressure and tilt ±90°. IOHIDFamily-2238.120.5 drops tilt and maps barrel/eraser to buttons 1/2. |
| Wrapper | Fill polar angles (`0xb000f/0xb0010`), pressure 0–500 and Z 0–1. Publish `MaxHoverHeight=1` and `AccurateMaxDigitizerPressureValue=500` on service and interface. Check `IOHIDDigitizerEventData` size `0xa0` and polar type 1 at +`0x58`. `setFixedValue` is slot 26, discriminator `0x6e23` (getter 25, `0xf637`, 37 slots on 24A446). |
| backboardd | Accept one built-in stylus. Main display and AOP use `0x0d/4` and `0x0d/1`. Expect `acquired pencil digitizer`. |
| UIKit | Child transducer field `0xb0004` = 0 gives `UITouchTypePencil` (2). Hover requires Hummingbird enabled, nonzero child Z (`0xb0002`) and maximum Z. The iPadOS-derived force estimate is pressure / 120 (maximum 4.17). Verify actual PencilKit width. |

`DeviceSupportsApplePencil` occurs in PencilKit, NotesSupport, Preferences
and AnnotationKit. The stock iPhone tree lacks `supports-apple-pencil`.
Its effect on UI remains uncertain. [24A446 selectors and UniXNU-droidvm inferences](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/hardware-input.md#L332-L373).

### Diagnose missing strokes or pressure

1. Check `oneios-tool phone pen status`. On an authorized session
   `oneios-tool phone pen wake` wakes the IC. Expect `pen: the first event`.
2. For hosted XNU use `oneios-tool log pen xnuhost.log` or
   `oneios-tool phone log --pen --follow`. Compare range, pressure,
   coalescing and sent counts with guest HID reports, queued events and
   drops. Initial `edge wrapper 0` precedes installation. Check for
   `stylus events given` above zero and zero unknown layouts. A mismatch
   leaves pressure 0–1 and no angles.
3. On a local Data image run
   `oneios-tool ioslog show DATA.img --proc backboardd --grep 'pencil digitizer'`.
   Check `digitizer attached`, service ownership and any `ignoring digitizer event`.
   Test hover exit, tilt and pressure-sensitive strokes in Notes.

[The S24 Ultra recording](https://www.reddit.com/r/hackios/comments/1y7j0oz/s_pen_emulated_as_apple_pencil_on_ios_27/)
shows pressure and hover on iOS 27.2.1 with runtime 0.1.44.
Earlier S24 Ultra drawing reached ~480 frames/s (91 in 188 ms), with
backboardd at 99–164% CPU versus 30–45% without pen. The wrapper processed
12,542 stylus events in 12,572 reports with zero layout misses, despite
reported width problems. Measure CPU and ink separately after coalescing.
A historical 24A446 host boot routed 6,141 reports, 6,055 stylus events
and 3,780 queued events with no drops. It established routing only.
[Host tests, device evidence and counters](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/hardware-input.md#L375-L465).

## 7i. Motion, ambient light, pressure and proximity

See [SSC transport and units](../runtime/bridges/sensors/README.md),
[HID](../kernel/patches/oneios-hosted/hid/README.md),
[GNSS across fork](port-handoff/idroid-gnss-fork.md) and
[device acceptance checks](s24-ultra-performance-validation.md).

S24 Ultra Boot 13 found service 400 on node 5, port `0x17`. The hub
streamed `lsm6dsv` acceleration/gyro (30–960 Hz), `ak0991x` magnetic
field (10–100 Hz) and front `STK33F11 Light` (5–15 Hz). A saved
`oneios-als-spu=0` blocked SPU auto-brightness despite live samples.
Boots 15h/15j also observed 59 pressure samples (last 964.59 hPa),
two proximity events and 60 guest barometer readings.

### Hosted HID and CoreMotion

| Signal | Contract |
|---|---|
| Motion | Virtio `/arm-io/input-N`, `INPUT_PROP_ACCELEROMETER`, `oneios-motion=7` or 15 with compass. SPU acceleration `0xff00/3`, gyro `0xff00/9`, compass `0xff00/0x0a`, orientation `0x20/0x8a`. Commands through `AppleSPUHIDDeviceUserClient`. |
| Light | Hub readings select `oneios-als-spu=1` unless overridden. The [driver](../drivers/brightness/README.md) publishes built-in SPU `0xff00/4`. |
| Proximity and pressure | `oneios-prox=1` and `oneios-baro=1` are on in the S24 Ultra profile, off in the bare kernel. `OneiOSALSDevice` uses [`OB_CH_BRIGHTNESS`](../drivers/bridge/oneios_bridge_proto.h) (channel 4). SPU proximity `0xff00/8` uses Placement 1 (top). Barometer `0x20/0x31` includes a sequence for CMAltimeter. |

[Sensor payloads](../drivers/brightness/oneios_als_hid.h) contain four little-endian
32-bit words (16 bytes). `OB_BRIGHT_PROXIMITY` (6) starts with near (0 far, 1 near)
and the raw ADC count. `OB_BRIGHT_PRESSURE` (7) starts with pascals and signed
hundredths of a degree Celsius. The [sender](../runtime/xnuhost/src/session/bridges.rs)
supplies zero for temperature and [clears flags and the reserved word](../runtime/bridges/devices/bridge_dev.rs).

If iOS sees no accelerometer despite HID reports, check these dependencies.

1. [Prelink roots](../kernel/prelink/README.md) exclude `com.apple.driver.AppleSPU`
   and four dependents to prevent duplicate `AppleSPUHIDDevice` classes.
   xnuhost and `oneios_motion_register` guard the clash. A legacy collection
   can leave light working without motion.
2. Boot 15e delivered 1,121 frames/min and 29 orientation reports, but
   CoreMotion logged `hwType,1,formFactor,0`. Its 24B156 platform lookup
   (`MGIsDeviceOfType` around `0x1a842e978`) needs `/product product-id`.
   Without an identity tree, `product-id=auto` supplies V54's 20 bytes
   `198f22780020de24b092bead6616e6f88085e33c` (24A446 and 24B156).
   Hosted 0084 refreshes MobileGestalt once when `/chosen oneios-identity`
   changes. `product-id=off` restores omission. Keep `oneios,xnuhost` as
   the board name to preserve [audio tunings](hardware-haptics.md).
3. Boot 15j reached `hwType=192` but SpringBoard opened the iPad-only
   `0xff0c/3` collection. `CMWakeGestureManager` read an 8-byte orientation
   clear timestamp as `IsSuppressionActive:192`, aborted three times at
   `CMWakeGesturePhone.mm:591` and triggered launchd recovery. The staged
   descriptors omit that collection and match the four SPU usage pairs
   directly (score 100000). [board.rs](../runtime/xnuhost/src/session/board.rs)
   suppresses automatic ID injection with active motion and legacy descriptor
   bytes `06 0c ff 09 03 a1 01 c0` (before `6cc8538f`).
4. Compare `oneios-tool ioslog health ioslog.txt` from the
   [exported boot](../tools/oneios-tool/commands/ioslog.md#select-a-session)
   against Boot 15e's four missing accelerometer, two missing DeviceMotion
   and two orientation timeout messages. Expect zero, usage pairs
   `{65280, 3}`, `{65280, 9}` and `{32, 138}`, SPU opens and commands,
   autorotation, proximity dimming and changing light and pressure.

The product ID also selects framework tables including CoreBrightness and
CoreLocation. Bluetooth selects `APPLE_VIRTUAL` first. If
`CMSuppressionManager` becomes available, watch `cameracaptured` for
`pocketDetectionNode` error −12780 (guard `211d9ff4`).
[Cache consumers and proof lines](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/hardware-input.md#L544-L607).

### Motion cadence

The generic target is 50 Hz. The [host table](../runtime/bridges/hw/host_device.rs)
sets 20 Hz on S24 Ultra and 25 on Xiaomi Mi A3. Hosted frames carry nine
axes plus `SYN_REPORT` (29,970 queue events/min ≈50 Hz). Even with zero
SPU commands, 50 Hz produced 150 HID reports/s and ~60% of one A73 for
backboardd over 2.3 hours on Mi A3. Demand-driven hosted delivery would
require Report Interval features on the motion descriptors.

SM-S928B/U coalesce by default (`s24-motion-coalesce=0` rolls back).
On SM-S911B and SM-S948B, `oneios-tool phone conf set motion-coalesce=1`
opts in for the next session. Restore the prior setting or set 0 to disable.
[Issue #281](https://github.com/akshaynexus/OneiOS/issues/281) and
[BlueOutside's capture](https://github.com/BlueOutside/OneiOS/commit/7322048779af2e7d5482dea678d5cd62cea4d8fe)
record over 11,000 rejected deliveries/min. Compare `sensors: 60 s`
drops, coalescing, rotation around sleep, `frame:`, `touch:` and `thermal:`
with matched workloads. Host coverage alone cannot establish a device fix.

### Native motion during Always On Display

[iKernel](../runtime/xnuhost/src/ikernel_host/sensors.rs) follows iOS demand
both awake and in AOD. The fastest streaming request wins (5–200 Hz).
Orientation alone requests 20 Hz. DeviceMotion adds gyro, CompassMotion
also uses magnetometer and calibration. Raw gyro and magnetic subscriptions
need acceleration as the aggregate clock. No motion subscription leaves
only requested environmental streams. Display-off stops all streams.

Earlier S23 Ultra 1 Hz AOD produced 12,748 gyro and 3,000 magnetometer
samples/min with orientation alone. Two S24 Ultra minutes overlapping
48 s of AOD each recorded 14,223 and 3,000. Check a full orientation-only
minute between `panel power aod` and `panel power on` for zero new gyro
and magnetic samples, responsive orientation and light, then prompt
motion/compass resumption on demand. Energy savings remain unmeasured.

Boot 23 saw 14,225 gyro and acceleration samples each but 1,182 guest
frames/min. A portrait → face-up → portrait sequence took 153 ms.
Upright-to-flat now requires two matching frames (~50 ms extra at 20 Hz).
Boot 21's errors on all six discovery clients did not establish a firmware
cause. Compare sender SUIDs and continued sample counts after the
[client separation and decoder changes](../runtime/bridges/sensors/README.md#protocol-and-lifecycle).
[Original native captures](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/hardware-input.md#L498-L542).
