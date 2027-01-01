# Sensor hub over QRTR

[Hardware and iOS diagnostics](../../../docs/hardware-input.md#7i-motion-ambient-light-pressure-and-proximity) · [Brightness bridge](../brightness/README.md)

`sensors=auto` reads Qualcomm's Sensors Execution Environment (SEE) on the
ADSP via Linux `AF_QIPCRTR`, QMI service 400. Each sensor gets a client
independent of Android's HAL. Closing sockets ends requests (`DEL_CLIENT`),
including on process death. No Binder, framework process or Android library
is required. `sensors=off` opens no socket. In hosted XNU, `auto` falls back
to no motion device and the rear light path if the hub is unavailable.
`sensors=ssc` identifies a failed explicit request in the log.

## Discover sensors on an authorized phone

1. With root beside One UI, run `oneios-tool phone qrtr --sensors`. This
   queries the local services, sensor IDs (SUIDs) and attributes without
   starting streams. Omit `--sensors` for just the services and an
   accelerometer lookup. `--save FILE` saves results. The tool uses the
   staged `sensorctl` or temporarily pushes a local binary (`--binary FILE`).
2. Look for `qrtr: SSC: service 400`, an `accel` SUID and `ok`. A socket
   error or missing service rules out this route in that context.
   Discovery also checks `gyro`, `mag`, `ambient_light`, `proximity`,
   `pressure`, `gravity`, `rotv` and `rgb`.
3. For an authorized live stream test, run `sensorctl stream --seconds 10 --hz 50`
   on the phone. [sensorctl](../tools/sensorctl.rs) starts the worker,
   reports once a second and stops the streams on exit.

## Protocol and lifecycle

- [qrtr.rs](qrtr.rs) sends `NEW_LOOKUP` to the control port and reads
  `NEW_SERVER` through the empty terminator. [Hub::open](mod.rs) looks up
  service 400 (default timeout 1.5 s). Temporary sockets discover SUIDs,
  vendors, names, rates and stream types. Motion uses default SUIDs. For
  light, select `sensors-light=N` or the first name/vendor without "rear".
  Each selected stream gets a fresh client. Discovery starts no stream.
- [sns.rs](sns.rs) wraps [proto2 fields](pb.rs) in QMI (7-byte header and
  TLVs). The decoder validates the whole report even if the SUID comes last,
  without allocating field lists per sample. Only selected SUIDs supply
  samples and physical rates. Errors include the source and receiving client.
  `sns::c_text` strips hub strings at the first NUL. Older S24 Ultra logs had
  14 NULs per session and failed tracker redaction as binary.
- `Hub::start` accepts motion and light. `start_with(Listeners)` adds
  pressure and proximity. One worker blocks in `poll` on sockets and an
  eventfd. Accelerometer samples trigger aggregate frames with the latest
  gyro and compass. Light goes through `Bright::als_feed`. Check
  `sensors: streaming:` and `sensors: 60 s` for actual rates, drops and
  paused time. Fully quiet paused minutes can omit the line.
- `display(false)` stops all streams. Wake replays cached environmental
  values. `display_with_motion` changes motion demand without replaying
  those values. Unchanged requests cause no wake. Stopping motion releases
  ports, cached motion and pending frames. Resuming uses new ports at the
  existing rates and batch settings. A demand change can retry failed opens.
  A dead socket (`ENETRESET`) can lose its sensor until rediscovery next
  session. `close` joins the thread, disables streams and releases sockets.

| Message | IDs |
|---|---|
| QMI client request, report, jumbo | `0x20`, `0x21`, `0x22` |
| SEE SUID and attribute requests/replies | 512/768 and 1/128 |
| Configure stream, on-change, disable | 513, 514, 10 |
| Sample, proximity, error | 1025, 769, 130 (including 6 `NOT_AVAILABLE` and 4 `INVALID_STATE`) |

## Continuous motion rate and guest backpressure

Distinguish the requested rate, advertised physical rate and guest deliveries.
`pick_rate` prefers the first supported rate at or above target within 1.5×,
then the highest lower rate, then the minimum. It keeps the target if rates
are unknown. Gyro and acceleration use the effective rate, magnetometer at
most 25 Hz as its target, pressure 1 Hz. An `ak0991x` can therefore get
20 Hz for a 25 Hz target instead of jumping to 50 Hz. Physical configuration
shares a discovery event ID and only counts on streaming sockets.
See [Android's CHRE decoder](https://android.googlesource.com/platform/system/chre/+/d020c8b148343e39140397e5a38e1431307fadd2/platform/slpi/see/see_helper.cc).

`Options::batch_ms` defaults to zero and caps at 1,000 ms. Streams retry
unbatched on refusal or timeout and preserve SSC timestamps. With host
coalescing, the worker offers the first frame immediately after wake and
paces later attempts, even on a full guest ring. It replaces pending frames,
expires them after two periods and clears them on display-off. SSC timestamps
reject stale accelerometer samples. The host clock controls cadence. This
limits guest traffic independently of physical wakeups or on-change events.
See [device settings and evidence](../../../docs/hardware-input.md#motion-cadence).

## Units and frame

The expected installation is portrait with Y pointing up the panel. Verify
rotation in an app on other mounts. Hosted axes follow UniXNU-droidvm's
`DroidVMMotionHid.inc` with OneiOS magnetic units.

| Signal | The hub (Android's frame) | The guest's motion device |
|---|---|---|
| Acceleration | m/s^2, the reaction to gravity (face up: z = +9.8) | `ABS_X/Y/Z` in 256 per g (face up Z = −256), ±16 g |
| Angular velocity | rad/s, counter-clockwise positive | `ABS_RX/RY/RZ`: **16 per degree per second**, same sign, ±2000 deg/s |
| Magnetic field | microtesla | `ABS_HAT0X/HAT0Y/HAT1X`: **16 per microtesla**, same sign, ±2000 uT (only with a magnetometer) |
| Light | lux, on change | `OB_BRIGHT_ALS` millilux (SPU `IOHIDEvent` illuminance in 16.16 `IOFixed` lux) |
| Pressure (barometer) | hPa (mbar), streaming (~1 Hz) | `OB_BRIGHT_PRESSURE` Pascals (`pascals(hpa)`), SPU `kIOHIDEventTypeAtmosphericPressure` (31) in kPa 16.16 `IOFixed` |
| Proximity | `SNS_PROXIMITY_EVENT` (msg 769: `0=FAR, 1=NEAR`, raw) or msg 1025 distance (cm), on change | `OB_BRIGHT_PROXIMITY` (`near` + raw), SPU `kIOHIDEventTypeProximity` mask `0x42` (`LargeBodyContact \| Receiver`) |

For distance events, near means below half the advertised maximum, or below
1 cm without a usable range.

## Raw motion for native adapters

`Hub::start_with_raw_motion` offers each valid physical sample once to a
nonblocking callback, without stale cross-channel values or fusion. Portrait
axes point right, up and out. Units are signed g (face up Z ≈ −1), rad/s
and µT. SSC ticks, host monotonic nanoseconds and unknown time have distinct
tags. Never relabel ticks as host time without verified conversion.

[MotionSource](motion_source.rs) opens only the three motion sensors and
honors the switch and rate. One worker owns the hub per process. The adapter
owns activation (`set_active`), delivery, fusion and fallback, independent
of hosted display events. Dropping the source disconnects the queue and
joins the worker.

[MotionHandoff](motion_handoff.rs) starts paused and keeps at most one
unread sample per channel. A busy drain drops the incoming reading. Both
drops and replacements count as missed. Drain with `take_latest`, then send
outside the lock. Pause discards pending and in-flight samples across resume.
Disconnect is permanent. Serialize transport sends with both transitions
and discard undelivered batches already taken from the queue.

## If QRTR is unavailable

An Android sensors HAL backend remains a proposal. It would require
AIDL `android.hardware.sensors.ISensors/default` or HIDL 2.1, handles from
`getSensorsList` (1 accelerometer, 4 gyro, 2 magnetic, 5 light), and
`initialize(eventQueue, wakeLockQueue, callback)`. Both FMQs need shared
memory, read/write counters and an EventFlag futex. After `batch` and
`activate`, block on the event flag, consume timestamped events (type,
handle, 16 floats) and acknowledge wakeups. Deactivate and release queues
on stop. Verify that One UI sensorservice reinitializes the single-client
HAL on return. [Design notes](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/runtime/bridges/sensors/README.md#L90-L111).

## Host tests and provenance

```sh
cd runtime
cargo test --locked -p onebridges --lib -- sensors:: brightness::tests::external_light
cargo test -p xnuhost motion
```

Local datagram pairs and eventfd exercise subscriptions, orientation, late
packets, calibration, cadence and raw lifecycle. The [phone stand-in](../../../tools/oneios-tool/tests/phone/qrtr.sh)
checks the CLI. Neither validates live QRTR for the raw adapter.

Ported from [DenialOfGravity/ios-redfin](https://github.com/DenialOfGravity/ios-redfin) 23019ab4 `phone/sensors/`
(MIT, Copyright (c) 2026 dipa-studio): `sns.c`, `pb.c` and `phone/wifi/qmi.c` (message build and parse: `sns.rs`,
`pb.rs`), `sensor.c` (the lookup, attribute and stream sequence, the data types `accel`, `gyro`, `mag`, `ambient_light`:
`mod.rs`), and the byte vectors of `test_sensd.c` (`tests.rs`). redfin's own QRTR device for XNU (`rqrtr.c`) is not
needed: Linux has `AF_QIPCRTR`.
