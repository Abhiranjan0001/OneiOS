# Android camera bridge

`onecamera` supplies one active lens to the [hosted driver](../../../drivers/camera/README.md)
or the [native camera link](../../xnuhost/src/ikernel_host/camera_link.rs).
For device-level results see [camera routing](../../../docs/hardware-camera.md)
and [per-lens acceptance](../../../docs/camera-todo.md).

## Build and inspect

From the repository root, use `oneios-tool build runtime STAGE` for
`STAGE/bin/oneios-camera`, `camctl` and the matching xnuhost. This only builds.
For host checks, run from `runtime/`.

```sh
cargo test -p onecamera
cargo test -p xnuhost --lib ikernel_host::
```

[Header tests](tests/headers.rs) compare Rust to the C protocol and Android
constants. They report skips for missing host compiler, NDK clang or
qemu-aarch64. Fake parcels, stand-in streams, socket tests and header checks
cannot validate a vendor camera.

On an authorized rooted phone with a matching installed runtime, select the
device and keep One UI active with iOS stopped. These commands return
advertised capabilities without opening a stream.

```sh
oneios-tool phone camera-modes
oneios-tool phone camera-modes --backend ndk
```

The default HAL inventory can include physical IDs absent in Camera2 NDK.
`oneios-camera-modes-v1` includes unselected IDs and control ranges.
`oneios-camera-streams-v1` separates default and maximum pixel modes. Sizes
may exceed transport limits. The separate [V54 inventory](../../../docs/port-handoff/rear-hal.md#lens-inventory)
from `camctl --backend hal inventory` emits `oneios-camera-v1` per assigned
lens without claiming callbacks, touching torch or changing Android services.
In a live session use the current helper's startup rows.

### Test a specific Android route

Only for an authorized capture test with One UI active. Close Camera first.
The following low-level commands cover controls beyond the host CLI.
Use the staged `bin` directory in a root shell on the selected phone.
Each capture saves a PNG. Use private, unused paths, keep images and logs
private and remove test copies when finished.

```sh
cd /data/local/tmp/oneios/runtime/bin
./camctl --backend ndk list
./camctl --backend hal list
./camctl -v --backend ndk --camera wide --frames 90 --out /data/local/tmp/wide-ndk.png capture
./camctl -v --backend hal --camera wide --frames 90 --out /data/local/tmp/wide-hal.png capture
./camctl --camera wide --out /data/local/tmp/wide-helper.png helper ./oneios-camera
```

Check exit status, actual dimensions, missed frames, sensor fps versus wall
rate, first-frame latency and luma. A healthy 90-frame test can report
`90 read, 0 missed` near 30 fps with nonblack pixels. Confirm One UI's
Camera still opens afterward. Never stop Android services to simulate takeover.

- `capture` defaults to `--size 1280x720 --fps 30 --frames 60`. Choose
  `wide`, `front`, `ultrawide`, `tele3`, `tele5`, `id:ID` or a list index.
  `helper` takes a role. `--nv12 FILE` keeps a raw copy of the processed frame.
  `--backend test` supplies a synthetic moving image.
- `-v` shows callbacks and counters. `-vv` includes every frame.
  `ONEIOS_CAMERA_VERBOSE=1` or `2` controls helper detail on stderr.
  For a refused NDK physical output, compare a logical `--camera wide --zoom 3`
  or `--zoom 5` capture. Android decides which lens handles that ratio.
- `probe-video` requires explicit camera, size and fps and a contradiction
  with the advertised minimum frame duration. It opens the lens and samples
  60 consecutive frames of the requested size within 15 s. Require increasing
  timestamps spanning at most 5 s, no interval over 1.5 times the target
  and at least 95% of the requested rate.

## Backend selection

[core.rs](core.rs) selects `auto` by default. With `system_server` running,
try Camera2 NDK first so cameraserver tracks clients and shows the privacy
indicator. Then try the direct AIDL and HIDL providers. In takeover,
try the providers first and only consider NDK if cameraserver is running.
The hosted `ONEIOS_CAMERA=0` setting omits the device.
`ONEIOS_CAMERA_BACKEND` selects `auto`, `ndk`, `hal`, `hidl` or `test`.
Explicit `hal` streaming selects AIDL. Read-only `hal` inventory can also
fall back to HIDL.

AOSP's camera permission preflight needs `permission_checker` in
`system_server`. An unavailable service can produce a 10 s wait and
`ERROR_PERMISSION_DENIED` even for root. The vendor-facing
`ICameraService/default` reaches the same check. Direct provider access
bypasses cameraserver bookkeeping. Keep a single client and avoid
conflicting with One UI camera or face unlock.

| Backend | Discovery and implementation |
|---|---|
| [Camera2 NDK](backend_ndk.rs) | [android.rs](android.rs) starts the binder pool with a four-thread ceiling before creating the manager. `AImageReader_newWithUsage` requests four CPU-readable `YUV_420_888` buffers. Use `ACameraMetadata_isLogicalMultiCamera` and `ACaptureSessionPhysicalOutput_create` for hidden IDs. |
| [AIDL](backend_hal.rs) | `ONEIOS_CAMERA_PROVIDER` override, `internal/0`, [VINTF instances](../../../docs/treble.md), `legacy/0`, `default`, `external/0`. [libbinder_ndk calls](backend_hal/ffi.rs) use size-delimited parcels. `getPhysicalCameraCharacteristics` (method 1) reads hidden IDs from `ANDROID_LOGICAL_MULTI_CAMERA_PHYSICAL_IDS` (`0x1a0000`). Pass the physical ID on the parent stream. |
| [HIDL](backend_hidl.rs) | E.g. Galaxy S22 Ultra without an AIDL provider. `ONEIOS_CAMERA_HIDL_INSTANCE` precedes `legacy/0`, `internal/0` and `default`. Use provider 2.4 and [device 3.2](backend_hidl/session.rs) over `/dev/hwbinder`. Leave cameraserver's callback slot alone while it runs. |

[Metadata](meta.rs) uses facing and 35 mm equivalent. Rear roles are ultrawide
below 18 mm, wide below 45 mm or unknown, tele3 below 90 mm and tele5 at or
above 90 mm. Prefer usable preview and a listed ID over a physical substream.
Front ties favor the largest fitting still. Remaining ties prefer a plain
camera over a logical group, then enumeration order.

Pick the requested size, then the largest smaller mode of the same shape,
then the largest fitting output. Prefer fixed fps at the target, then nearest.
If the provider explicitly rejects the stream (status 1 or 4), retry one
smaller advertised same-shape preview on that lens. Malformed replies, busy,
permission and transport errors do not justify resizing. On `EACCES`,
`EPERM`, `ENOENT`, `ENOSYS` or `ENODEV` an alternate backend may open the
same role and facing using its own IDs, orientation and modes.

### Provider lifecycle and buffers

- During takeover Samsung SM8550/Fold5 providers can wait for
  `ISensorManager/default` in open/configure. Check service liveness before
  using an [AIDL](backend_hal/aidl_sensor.rs) or [HIDL](backend_hal/hidl_sensor.rs)
  stand-in. Never displace a live service. Most expose no sensors.
  On SM-S921B Exynos, `libIRTA.so` needs a stationary gyroscope and an event
  queue accepting `enableSensor` or AWB aborts. The sensor stand-in lives
  across camera restarts because the provider drops queues on service death.
- On `STATUS_DEAD_OBJECT` (−32), release handles, reconnect once and
  repopulate devices for list, start or torch. Clear stale torch IDs.
  `SharedCamera::recycle` serializes reaping against new acquisitions.
- Only buffer management version `0` (`HIDL_DEVICE_3_5` at `0x150002`)
  enables management globally. For `SESSION_CONFIGURABLE` (1) inspect
  `HalStream.enableHalBufferManager` per stream. A mismatched `bufferId`
  such as Exynos zero falls back to frame and stream ID.
- A nonpositive override format defaults to `YCbCr_420_888` (`0x23`).
  If vendor format or usage allocation fails, retry with that format and
  `CAMERA_OUTPUT | CPU_READ_OFTEN`. Keep the stream lock clear of binder,
  plane locks and conversion. Validate strides, log the first plane failure,
  use monotonic time if a result precedes shutter notification and wait for
  in-flight copies on teardown.

## Transport

Android links libcamera2ndk, libmediandk, libbinder_ndk and libnativewindow
only into the dynamic binaries. Static xnuhost uses [link.rs](link.rs).
The [helper](helper.rs) stays in the session cgroup and captures only between
START and STOP. `poll` wakes on the control socket, error eventfd or signal.
Explicitly close the linked camera at shutdown. Socket close and parent death
also terminate the helper.

| Layer | Contract |
|---|---|
| [Socket](msg.rs) and [memfd ring](ring.rs) | `SOCK_SEQPACKET` carries control and frame notices. An overflow can lose a notice while the newest frame remains readable. Four preview slots up to 4096×2160 plus one independent still slot up to 4096×3072. Readers map read-only, recheck seqlocks before size errors and reject stale roles. |
| [Conversion](convert.rs) | Planar, NV12 or NV21 with row padding to NV12. BT.601 full-range RGB/BGRA and PNG for inspection. |
| [Hosted](virtio_camera.rs) | `oneios,camera` copies each delivered frame into a [guest buffer](../../../drivers/camera/README.md#virtio-transport) up to 3840×2160. The [hosted plug-in](../../../userland/camera/README.md) requests 1080p30. |
| [iKernel socket](../../../docs/booter.md#native-camera-stream-changes) | `camera.sock` accepts rear 5, front 7, ultrawide `0x11` and telephotos `0x12`/`0x13`. A 16-byte little-endian header gives preview and still dimensions. Frames start with tag and 64-bit ns timestamp. Rotate by `(orientation + 270) % 360`. Send packed unrotated NV12 directly, using persistent parallel strips for padded or rotated frames. |

Native startup collects options for 40 ms with a 64-byte control payload
limit. Start and Stop acknowledgments allow 8 s and 2 s respectively.
After 1.5 s an available first frame can define the header even if its mode
differs. Keep the buffer and offset over short writes. A 4 MiB send buffer
and 15 s no-progress bound tolerate H.264 and QuickTime setup stalls that
exceeded the old 2 s timeout.

### Native still capture

The V54 provider requests RAW on open. `Start.seq=1` selects an optional
dedicated RAW_SENSOR stream. Preview stays NV12. The HAL checks advertised
size, capability, calibration, allocation and CPU access before accepting.
Unsupported combinations try processed YUV. Match xnuhost, `oneios-camera`
and ISP versions using the [camera update procedure](../../../docs/build/v54.md#updating-native-v54-camera-support).

| Path | Behavior |
|---|---|
| RAW16 | Ring format 2, socket tag 3. A 128-byte calibration header describes Bayer pattern, four sensor-order black levels, white level, white balance, color matrices and framing. Send tightly packed 16-bit little-endian samples without host rotation, scaling, demosaic or JPEG encoding. [iOS develops the mosaic](../../../docs/userland.md#native-sensor-still-processing). |
| YUV | NV12 format 1. Recalculate the largest fitting still per lens. Preserve the first connection's output dimensions when switching, including 4000×3000 to 4080×3060. Preview fallback is separate from a dedicated still. |
| Model defaults | SM-S948 uses YUV after 2.5 s and 1.7 s RAW render delays. [Fold5](https://github.com/akshaynexus/OneiOS/issues/416) stalled opening rear RAW. SM-S921B front RAW was noisy at ISO 2918 and 30 ms while YUV stayed clean. |
| Startup timeout | Before sending a header, recycle an automatic RAW open once and retry YUV on the same connection with lens, size, rate and controls. Further opens use YUV for the session. A second timeout closes the socket. A hung switch after the header requires a new open. `ONEIOS_CAMERA_RAW=0` selects YUV. `=1` permits RAW and prevents the automatic timeout downgrade. |

For [SM-S911U1 #452](https://github.com/akshaynexus/OneiOS/issues/452),
check `retrying role ... with YUV stills on the same connection`, a new
helper PID and `role ... streaming`. Recovery is host-tested only.

The AIDL HAL uses one photo template per configured still stream, falling
back to preview defaults and explicit still intent. Keep submitting preview
while metering. AUTO and MACRO can retry a failed lock once within 600 ms.
A second failure with settled exposure releases the shutter. At 850 ms
the next request can shoot without results. Settled exposure plus active
single-shot scan or measured lens motion extends the deadline to 1700 ms
from the original shutter. Manual motion can delay a shot. Manual, fixed
focus and EDOF never initiate a scan. Check `hal: still` decisions.

AIDL queues up to eight asks. The link retains up to 16 pending tags.
`OcFrame.reserved[0]` matches the still request and `[1]` gives bracket
bias in milli-EV. Count saved images independently of acknowledgments.

For YUV, request HIGH_QUALITY (2) only on supported keys and modes.
`ONEIOS_CAMERA_STILL_QUALITY=0` skips this upgrade. RAW requests OFF for
optional processing when supported. Request and result arrays order
aberration, edge, hot pixel, noise reduction, shading, tonemap and distortion.
Preserve custom curves and disabled geometry correction. Missing partial
values are unknown. Restore preview settings on the next frame.

## Native iKernel focus, exposure and flash

- After Start, replay zoom before focus, exposure and torch. Coalesce zoom
  across partial writes and flush the latest ratio before a different control.
  Failed sends remain retryable. Host tests include 1080p30, 4K30 and 4K60.
- Undo rotation, map AF/AE coordinates 0–10000 into the visible crop.
  A 4000×3000 array contributes rows 375–2624 to 16:9. Camera2 ratio
  coordinates already include zoom. Apply extra cropping only for scaler
  zoom. NDK rebuilds cleared metering requests and restores full crop at 1×.
- Cancel queued taps when changing focus modes. Preserve explicit triggers
  and resets. Continuous AF deduplicates unchanged positions. On single-shot
  lenses it scans at entry or when the point changes. Continuous-only lenses
  cancel the tap lock on resuming tracking. Fixed-focus lenses skip scans.
- `0x23` (helper control 14) maps [lens position](https://developer.apple.com/documentation/avfoundation/avcapturedevice/lensposition?language=objc)
  0 near to 1 far through the selected lens's [calibration](https://developer.android.com/reference/kotlin/android/hardware/camera2/CameraCharacteristics#LENS_INFO_FOCUS_DISTANCE_CALIBRATION).
  Boot 23 measured 20 diopters ultrawide and 1.25 at 5×. Replay normalized
  position per lens where manual focus is available. Legacy `0x17` accepts
  raw distance. The guest returns a manual or measured position for the
  current role and omits unmeasured attachments.
- On 24B156 `ExposureBias` is linear gain `round(256 × 2^EV)`. Echo 256
  for neutral and convert to milli-EV for Android. Boot 24 sent 23 repeated
  AF requests and 23 pairs of 0 and +8000 mEV before deduplication.
- When AF or AE turns off, the HAL fills missing distance, ISO or duration
  from live results. Keep the automatic setting until that value arrives,
  then lock once. Explicit positions or complete ISO/time pairs apply
  immediately. Check AE OFF support, request keys and compensation bounds.
  A zero-only range cannot apply bias. NDK has no sensor snapshot.
- Single and Auto photo flash apply only on the HAL's dedicated still request.
  Check Single fires only at capture, Auto responds to light and continuous
  torch persists until explicitly switched off. NDK lacks dedicated flash.

The helper ignores stale frames after a control change. Inline metadata
and complete synchronized FMQ records both count. Advance once per record
and drain physical records in parcel order, accepting only the current lens.
An absent descriptor or incomplete record leaves inline results available.
`ONEIOS_CAMERA_RESULT_FMQ=0` selects inline only. See Android's
[CaptureResult](https://android.googlesource.com/platform/hardware/interfaces/+/refs/heads/main/camera/device/aidl/android/hardware/camera/device/CaptureResult.aidl)
and [PhysicalCameraMetadata](https://android.googlesource.com/platform/hardware/interfaces/+/refs/heads/main/camera/device/aidl/android/hardware/camera/device/PhysicalCameraMetadata.aidl).

For preview `reserved[1]`, bits 0–7 encode normalized lens position, bit 8
marks it valid, 9 and 10 indicate AF scan and AE search, and 11 validates
signed milli-EV in bits 16–31. Missing distance differs from infinity.
Only opted-in providers receive changed feedback. In one S24 Ultra run,
front controls preceded frame 21's first inline result (4.12 diopters,
ISO 3215, 29,994 µs). Boot 27's frame 488 had `af_state=2` and `fd=1.38`.
Neither proves sharpness. Compare near/far detail and `AfMode(1)`,
`AfTrigger(1)` then `AfMode(4)` with `trig=0` for resumed tracking.

## Flashlight and safe return

[Native selection](../../xnuhost/src/ikernel_host/bridge.rs) prefers
the shared camera helper on SM-S918, SM-S928, SM-S931, SM-F946 and SM-S948.
Other models, including S25+ and S25 Ultra, prefer direct sysfs.
`ONEIOS_TORCH_BACKEND=sysfs` selects direct first. `=helper` requires
the helper, which retains its own hardware fallback.

1. Role 0 selects rear flash without opening a stream. The helper reports
   strength steps in `Cameras.b`. Tagged `Torch` messages (kind 7) wait up
   to 450 ms for the matching result. Queue OFF on timeout. Skip repeated
   levels within an acknowledged step until stream changes. Legacy zero-step
   helpers and untagged capture commands remain asynchronous.
2. Use `ANDROID_FLASH_INFO_AVAILABLE` and `STRENGTH_MAXIMUM_LEVEL`.
   Idle AIDL uses parent `turnOnTorchWithStrengthLevel` (7) or `setTorchMode`
   (6). Streaming requests use `ANDROID_FLASH_MODE` (`0x40002`).
   The helper's sysfs fallback prefers writable Samsung `rear_flash`,
   then Qualcomm `led:torch_0` through `_3` or `torch-light0` with
   `led:switch_0` or `_1` when present.
3. On shutdown, release active hardware and retry failed OFF writes.
   A switch controls light. The adjacent current node may stay at 10 with
   the lamp off on SM-S938B. Zeroing current with a switch present broke
   One UI's flashlight ([#121](https://github.com/akshaynexus/OneiOS/issues/121)).
   Setting current alone also left it dark ([#248](https://github.com/akshaynexus/OneiOS/issues/248)).
   [Return](../../scripts/oneios_return.sh) restores `control/base/torch`
   values and clears unsaved active switches or rear flash. Clear unsaved
   current only on phones without a switch.

Backend success cannot establish visible light. Boot 24 logged 75 ON
requests with a dark LED. [S25](https://github.com/akshaynexus/OneiOS/issues/308)
and [Fold5](https://github.com/akshaynexus/OneiOS/issues/416) showed similar
failures. SM-S918B has PM8550 and `s2mpb02` (`torch-sec1`). On
[S26 Ultra](https://github.com/akshaynexus/OneiOS/issues/468) `rear_flash`
lit briefly. Verify `torch link: connected`, strength steps, steady visible
light after the slider settles, OFF, camera reuse and One UI's flashlight
after return. Helper selection changes have host coverage only.

## When no frame arrives

The [initial NDK run](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/runtime/bridges/camera/README.md#L179-L248) on SM-S928B opened 1280×720 at 30 fps
and accepted the repeating request. No frame or error followed. A plain
executable lacks zygote's binder pool. Calls nested inside open can succeed
while later device callbacks and client-owned `dequeueBuffer`/`queueBuffer`
stall. AOSP Android 17 does not hide frames from inactive system UIDs.
Privacy and policy can reject open. Samsung-specific behavior remains possible.

| Signal | Check |
|---|---|
| `no binder threads` or no callbacks | Verify `ABinderProcess_startThreadPool` and the client and stream in `dumpsys media.camera`. |
| Active session, no capture | HAL has the request but no shutter. If captures start, distinguish missing results from failed or lost buffers by frame number. |
| Results without pictures | Inspect reader queue, dimensions, usage and plane errors. Near-zero luma can mean covered lens or incorrect format. |
| Device disconnected or error | `ERROR_CAMERA_DISABLED` indicates policy, `ERROR_CAMERA_DEVICE` the HAL and `ERROR_CAMERA_SERVICE` cameraserver. |
| No provider or HAL status 2 | Check instance and transport, Camera or face-unlock ownership. Check for denied callbacks in existing SELinux logs. Keep enforcement enabled. |
| Session ends with camera busy | Check helper shutdown and provider recovery. Record the vendor service and whether One UI reclaims it. Do not kill services to simulate a failure. |
