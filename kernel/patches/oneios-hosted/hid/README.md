# Hosted HID devices

xnuhost forwards evdev input and sensor hub samples over virtio-input. The hosted kernel
publishes HID devices under the collection's original `IOHIDDevice`. Apple's
`IOHIDInterface` and `IOHIDEventDriver` deliver events to backboardd and locationd.
See [host input](../../../../docs/hardware-input.md) for acquisition and diagnostics.

## Build and startup

[Build the kernel](../../../README.md) to link `liboneioshid.a`. The
[HID generator](../../../../tools/oneios-tool/crates/oneios-kernel/src/build_oneios_hid.rs)
(`oneios-tool kernel gen hid`) checks the ABI and stages these BSD-2-Clause-Patent sources.
An unexpected source anchor stops the build.

- [ShengHidInput 24f1f3f](https://github.com/UniXNU/ShengHidInput/tree/24f1f3fbed6feff42e1ca02e2ce386a5c3c36da8)
  supplies arm64e `NativeHidInput.cpp`. The generator applies `staged/hid.rs`,
  `hid_pen.rs` and `hid_motion.rs` and exports the event driver's slot table.
- [UniXNU-droidvm f9121cd](https://github.com/Droid-VM/UniXNU-droidvm/tree/f9121cdc629d64cbd148980cdeef1f069c7f0068/package)
  supplies `DroidVMVirtioInput.c` (`staged/hid_transport.rs`), `DroidVMMotionHid.inc`
  (compiled separately as C++), `DroidVMSensorProcessor.cpp` and `DroidVMMotion.c`.

`OneiOSBridge.c` calls `oneios_hid_input_start` in [OneiOSHidInput.cpp](OneiOSHidInput.cpp).
Load IOHIDFamily and IOHIDEventDriver and register classes on the `bsd_init` thread.
Running `preModLoad` through `postModLoad` concurrently with a kext load risks a
class-lock/kext-lock inversion. Only the wait for `IOHIDResource` (up to 30 minutes)
and device startup run on another thread.

`oneios-hid=0` disables startup. `droidvm-input=0` disables the transport.
`oneios-hid-log=0` suppresses periodic reports while preserving the wrappers.
If no `oneios-hid:` lines appear with HID enabled, check that the build linked the
bridge from this checkout. An older `ONEIOS_REPO` once selected drivers without the call.

## Original class ABI

[OriginalHidDeviceABI.h](OriginalHidDeviceABI.h) also appears under
`include/IOKit/hid/IOHIDDevice.h`. `oneios-tool kernel layout hid` reads the matching
kernelcache and prelink report (`--kernelcache`, `--prelink-report`, `--out`).
The [24A446 v54 record](IOHIDDevice-24A446-v54.json) covers iPhone18,2.
The iPad fixture shares discriminators but has different addresses.

| Fact | Read from | Value |
|---|---|---|
| Instance size | the class's static initializer, `mov w3, #size` before the OSMetaClass constructor (site `0xfffffe000a0bb29c`) | `0xd0` |
| Metaclass object | the same initializer's `x0` | `0xfffffe000b9789e0` |
| Parent | its `x2` | `0xfffffe000b7b2e18` (IOService) |
| Vtable | the table whose slot 7 is the function returning the metaclass (`0xfffffe000a0b3874`) | `0xfffffe0008314580`, 207 slots |
| Each slot's discriminator | the authenticated fixup of the slot (IA key, address diversity) | in the record and in the header's table |
| Which slots are the class's own | the slot's target lies in the family's `__TEXT_EXEC` (`0xfffffe000a0a60e0`..`0xfffffe000a1231b0`) | 57 slots including 0, 1, 7, 12, 14, 21, 23, 76, 77, 81, 82, 86, 87, 91, 92, 93, 101, 132, 140, and 168..206 but 180 |
| Abstract slot | the one slot from 168 on whose target is the kernel's (`__cxa_pure_virtual`) | 180, `newReportDescriptor` |
| Constructor `IOHIDDevice(const OSMetaClass *)` | the one function that stores vtable + 16; `bti c; pacibsp; ...; bl <parent's>` | `0xfffffe000a0b3834` |
| Base destructor | `bti c; b <parent's>` between the constructor and getMetaClass | `0xfffffe000a0b386c` |
| Abstract class | slots 0 and 1 are `bti c; brk #1` | yes |

The names follow [IOHIDFamily-2238.120.5](https://github.com/apple-oss-distributions/IOHIDFamily/tree/e31e90a24c27ad6cbe981650d12a1a4124065b03)
(APSL-2.0). Arm64 has no reserved slots. Spell out `IOHIDDevice_Methods`
(the generated DriverKit `Dispatch` override) and override `didTerminate` at 77.
Every build compiles a subclass overriding only `newReportDescriptor`. Check the
header table, all 207 compiler discriminators including 168 IOService slots,
family-owned targets and size (`0x88` + `0x48`). A discriminator can collide.
These checks leave private member meanings unverified.

The [prelinker](../../../prelink/README.md#board-drivers-and-original-classes)
retargets `bti c` / `b <name>.original` adapters for 54 family methods, constructor
and base destructor. Two details matter when the collection slides.

1. Qualified calls under `-fapple-kext` load from a named vtable through the GOT.
   Absolute addresses there stay unslid. Define `__ZTV11IOHIDDevice` locally with
   each slot signed for its new address and original discriminator, targeting the
   adapter or inherited kernel method. Instances retain their own vptrs.
2. Before registration, check the live metaclass against link address plus slide
   and verify size. Use the live superclass. The generator rejects references such
   as `OSDynamicCast(IOHIDDevice, x)` that would use the unslid address.

## Event driver selection

Nine `IOHIDInterface` personalities give `IOHIDEventDriver` score 100000 without
`IOMatchDefer`. SPI matches Digitizer page `0x0d` for touch and pen. Virtual matches
Desktop Keyboard `(1, 6)` because the Consumer controls share a boot keyboard's
report descriptor. Matching only page 12 delayed buttons to +256 s while touch
attached at +1 s. Seven exact SPU pairs cover the sensors below.

`oneios-hid-driverkit=1` restores catalogue order. In an
[S24 Ultra boot](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/kernel/patches/oneios-hosted/hid/README.md#which-event-driver-lead-2026-11-11) that order deferred matching
until driverkitd, then waited 120 s for DriverKit server check-in. AppleUserHIDEventService
accepted reports but counted zero contacts. The kernel driver attached after about
233 s and queued 447 events for backboardd, including 11 contacts (7 at an edge).

## Buttons

`OneiOSSideKeys.inc` maps to a dedicated `NativeHidInput` device on `/arm-io/input-0`.
The transport also accepts buttons without touch. Never grab side-key nodes.
Both iOS and the Volume Up + Volume Down return watcher must receive events.

| Report 2 bit | Usage | Host key (evdev code) | One S24 Ultra session (nodes vary) |
|---|---|---|---|
| 0 | Consumer / Menu (Home) | `KEY_HOMEPAGE` 172 | No such key. Swipe from the bottom edge for Home. |
| 1 | Consumer / Power | `KEY_POWER` 116 | event2 |
| 2 | Consumer / Volume Increment | `KEY_VOLUMEUP` 115 | event0 (gpio-keys) |
| 3 | Consumer / Volume Decrement | `KEY_VOLUMEDOWN` 114 | event4 |
| 4 | Telephony / Ring Enable | `KEY_MUTE` 113 toggles via `oneios_hid_ringer_set()` | no ringer switch |

Ring Enable polarity on iOS 27 remains unconfirmed. `oneios-hid-buttons-builtin=1`
(default) publishes `Built-In` on device, interface and event service. After attach,
the latter two advertise Consumer Control `(0x0c, 1)` through `PrimaryUsagePage`,
`PrimaryUsage` and `DeviceUsagePairs`. Setting 0 restores `externalKeyboard` classification.

For Power, backboardd's `IOHIDKeyboardFilter::processLockKeyDelay` normally holds a
keyboard key-down 150 ms. The service publishes `LockKeyDelay=0` under
`HIDEventServiceProperties` and restores it up to four times if removed
([YumikoHayamato/OneiOS b4619f8b](https://github.com/YumikoHayamato/OneiOS/commit/b4619f8b)).
Check `Event latency` in iOS logs. `oneios-hid-lock-key-delay=150` restores that hold.

## Touch

Select `sec_touchscreen` by name and capabilities. One S24 Ultra session used
event8 (both axes 0–4095) and ignored `sec_touchpad` on event9. Node numbers vary.
Only the touchscreen can use `touch-exclusive=1`. Release it on stop.
After `SYN_DROPPED` discard through `SYN_REPORT`, reread `EVIOCGMTSLOTS` and
`EVIOCGKEY` and send differences.

- The second `NativeHidInput` on input-0 handles ten slots by tracking ID. Scale
  `EVIOCGABS` MT positions to 0–32767 across the whole panel. Letterboxing would
  require an offset. Snap initial contacts in the bottom 4% to the Home edge.
  Use a 3 mm band (fractions 54/1320 and 54/2868) and mark
  `kIOHIDDigitizerEventFromEdgeTip` on dispatch. Reattach the wrapper if drivers change.
  `touch_still` resends held sets every 8 ms with a one-unit X offset.
- Rotate through free contact IDs 1–28, reserving 29 for the pointer. The former
  modulo-120 mapping lost touches as Linux tracking IDs increased. One session
  logged 8,711 `MAX_PATH_COUNT` drops. backboardd rejected IDs starting at 30.
- `IOHIDEventServiceUserClient` reads `QueueSize` in bytes at open (16 KiB
  fallback). A phone session queued 5,105 events and dropped 6. Losing a lift
  could leave a second contact and trigger keyboard trackpad mode. This explanation
  remains unproven. The experimental `oneios-hid-queue-kib=256` must apply before
  open (0 disables the override, maximum 4096). Apple's `hidq_size=BYTES` wins.

Check device start, kernel driver attachment, backboardd user client, `DebugState`
queued/dropped counts and contacts once per active second. A Home swipe should
begin around X 50%, Y 100% and lift at a smaller Y. The historical host demo
queued 444 touch and 66 button events without drops, with 10 edge contacts out
of 21. Queue delivery alone cannot establish a visible response.

### Latency

[Host input](../../../../runtime/xnuhost/src/input.rs) reads up to 64 evdev events
per batch with `CLOCK_MONOTONIC` stamps. Before `SYN_REPORT` it sends `EV_MSC` /
`MSC_TIMESTAMP` containing the low 32 bits of the scan counter (19.2 MHz, about
223 s per wrap on S24 Ultra). `OneiOSTouchTime.inc` reconstructs 64 bits against
`CNTVCT_EL0`. Missing, future or over-one-second-old times and held resends use
current time. Keep `handleReportWithTime` strictly increasing for velocity.
XNU's `cpu_base_timebase` offset changes only at system wake.

Trace scan to host read, waits for posted buffers, SPI to sleeping worker
(`droidvm,intid`), then work-loop `runAction` through HID delivery. The next-frame
metric needs 100 ms without a preceding frame and excludes display composition.
The [lock-screen sample](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/kernel/patches/oneios-hosted/hid/README.md#latency-touch-2026-11-12) covered 15 real S24 Ultra gestures
(kernel `8eff915f` from `bd7c1fb`, runtime `0.1.9-dev`). Ranges are per-gesture
minimum / mean / maximum.

| Stage | Time after scan |
|---|---|
| Synaptics S3916T interval | 7.5–8.7 ms (120 Hz), two gestures with a 16–18 ms gap |
| Host read | 14–24 µs / 50–124 µs / 0.2–7.0 ms |
| Guest worker | 0.15–0.24 ms / 1.6–3.5 ms / 16–59 ms |
| Event driver | 0.19–0.30 ms / 2.1–3.9 ms / 17–59 ms |
| Next guest frame | None for all 15 gestures during the unlock failure |

Compare interrupts, sleeps, timer ends and guard ends that found frames. The
worker's 4 ms guard may explain part of the delay. The loss of touch frames
after a power-key wake in that session remains unexplained.

## Pen

With `pen=auto` and a matching device, xnuhost reads `sec_e-pen` without grabbing
it and supplies `/arm-io/input-1` and `oneios-pen=1` unless overridden.
The kernel defaults to 0 and requires both the device and flag.

`native_hid_pen_allocate` uses `penOnly` with its own SPI digitizer sink and work
loop. Report 4 spans 11 bytes including ID. Bits 0–3 mean Tip Switch, Barrel
Switch, In Range and Eraser. X/Y use 0–32767, Z 0–255, pressure 0–4095 and tilt
−90° to 90°. The service and interface need Stylus `(0x0d, 0x20)`, `Built-In`,
`DisplayIntegrated`, `DigitizerCollectionDispatch`, `MaxHoverHeight=1` and
`AccurateMaxDigitizerPressureValue=500`.

IOHIDEventDriver drops tilt and normalizes pressure. `penNotify` / `penAction`
preserve the transport's angles, height and pressure. The wrapper checks type 0
and 0xa0 bytes of event data before setting polar orientation 1 at +0x58.
`setFixedValue` (slot 26, discriminator `0x6e23`) writes altitude, azimuth,
pressure (4095 → 500) and Z (255 → 1). `edge wrapper 0` before the first report is normal.

The [host pen demo](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/kernel/patches/oneios-hosted/hid/README.md#pen-spen-2026-11-15-off-by-default) produced 6,141 reports,
6,055 completed stylus events, no unknown layouts and 3,780 queued events without
drops. backboardd logged `acquired pencil digitizer`. Phone behavior requires separate validation.

## Motion sensors

With `sensors=auto`, a working hub, accelerometer and free virtio slot, xnuhost
can publish `OneiOS motion sensors` (`INPUT_PROP_ACCELEROMETER`). Unless overridden,
it supplies `oneios-motion=7` or 15 with magnetometer (kernel fallback 0).
Each bit selects an `AppleSPUHIDDevice`.

| Bit | SPU page, usage | Input | Guest report |
|---|---|---|---|
| 0 | `0xff00, 3` | ABS_X/Y/Z in panel coordinates, 256/g, face up Z −256 | Milli-g |
| 1 | `0xff00, 9` | ABS_RX/RY/RZ, 16 per degree/s, positive counterclockwise | Milliradians/s |
| 2 | `0x20, 0x8a` | Orientation from gravity | One bit per UIDeviceOrientation plus vendor timestamp child |
| 3 | `0xff00, 0x0a` | ABS_HAT0X/HAT0Y/HAT1X, 16/µT | Compass 3D `0x0485–0x0487` in 0.001 µT (ios-redfin 0971, units unconfirmed on 24A446) |

The hub sends a frame per accelerometer sample while the display is on
(`sensors-hz` 5–200, fallback 50, S24 Ultra 20). Include magnetic axes under the
frame seqlock. `oneios_motion_kick` re-arms timers on each frame, with a 1 s
idle guard for 2 s and 30 s orientation resends. `kern.droidvm_motion` exposes
the latest frame and orientation read-only.

`OneiOSMotionOrientation.inc` applies hysteresis with `oneios-motion-stable=1`.
Require norm 192–320 for 160 ms and reset on backward time or gaps over 250 ms.
Check [board selection](../../../../runtime/xnuhost/src/session/board.rs) for
automatic enabling on S24 Ultra B with orientation.

### Registration and compatibility

- The sandbox expects `AppleSPUHIDDevice` and `AppleSPUHIDDeviceUserClient`.
  Register after touch in separate module loads. CoreMotion opens the latter
  through AppleSPULib (`ashd`, selectors 0–6 acknowledge without work).
  Without this channel, iPad clients crashed. Omit orientation if registration fails.
- Reject occupied names and any collection containing `com.apple.driver.AppleSPU`,
  even if unloaded (state 4). A later load caused a duplicate-class panic in
  v0.1.29. Keep [prelink exclusions](../../../prelink/README.md#extension-selection)
  for extensions that pull it back, including AppleALSColorSensor whose
  AppleSPUCT7xx also matches `0xff00, 4`.
- Remove the upstream empty Wake Gesture collection `0xff0c, 3`. With iPhone18,2
  identification, `CLGestureService` sent the 8-byte orientation timestamp to
  `CMWakeGestureManager`. SpringBoard aborted in `toPropertyC:` three times and
  launchd entered recovery. For motion with kernels before `6cc8538f`,
  xnuhost skips the automatic product ID to prevent recurrence.
- Check per-kind publication, 60 s frame/report counts, SPU opens and commands,
  locationd's `CLIoHidInterface` and backboardd rotation. The upstream iPadOS
  24A446 results cover the first three kinds only.

## Light, proximity and pressure

The legacy Sensor `(0x20, 0x41)` service reached AppleUSBALSService on a host but
provided no lux on the phone. [OneiOSALSDevice](../../../../drivers/brightness/OneiOSALSDevice.cpp)
shares a metaclass across three SPU roles. Each kernel flag defaults to 0.
xnuhost can enable them from sensor availability and profile settings.

| Flag | SPU page, usage | Properties and event |
|---|---|---|
| `oneios-als-spu=1` | `0xff00, 4` | Built-In, VendorID 0x5ac, ALSCurveInfo, Placement 0. Type 12, lux and illuminance |
| `oneios-prox=1` | `0xff00, 8` | Placement 1, HIDDefaultBehavior true. Built-in type 14, near `0x42` (LargeBodyContact and Receiver) |
| `oneios-baro=1` | `0x20, 0x31` | CMAltimeter type 31, 16.16 kPa and sequence |

The light service follows Jesvi-iOS `inject_sensors.c` (`a13e406`, MIT) and
ios-redfin 0971/1298 (`23019ab4`, MIT).
Accelerometer fields carry lux (X low 15 bits, Y upper bits, Z fractional
millilux). [OneiOSALSEvents.cpp](OneiOSALSEvents.cpp) checks all 220 driver slot
discriminators before cloning the vtable and wrapping `dispatchEvent`.
`setType(12)` (slot 19, `0x856b`) reallocates event data. Set integer level
`0xC0000` and raw channel `0xC0001`, plus 16.16 illuminance `0xC000B`.
The discriminators for integer set, fixed get and fixed set are `0x130e`,
`0xf637` and `0x6e23` respectively.

`watchLightSensor` checks pending wrappers every 100 ms for the first 10 s, then
every 5 s up to 30 minutes even with logging disabled. A Report Interval feature
(`0x030e`) transition from zero to positive triggers a cached sample within
15 ms. Resend 20 ms after wrapping to beat CoreBrightness's 250 ms
`FirstALSSampleTimeout`. If wrapping fails, the driver emits unmatched accelerometer
events. Compare `ONEIOS ALS:` wrap status, 60 s counts and `ReportInterval` against
`CBALSService` in iOS logs. Which light field CoreBrightness uses on 24A446 remains open.

Host checks in `kernel/tests/host.sh` and `drivers/tests/host.sh` cover descriptor
and fixed-point behavior. Run `cargo test -p xnuhost` from `runtime/` for host input.
Use phone logs to establish device behavior.
