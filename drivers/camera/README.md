# Hosted camera driver

The [Android bridge](../../runtime/bridges/camera/README.md) supplies finished pictures.
The [iOS plug-in](../../userland/camera/README.md) reads them through IOKit.
Native iKernel uses [a separate socket](../../docs/booter.md#native-camera-stream-changes).

## Virtio transport

`oneios_drivers_start()` starts [oneios_camera.c](oneios_camera.c) when
`/arm-io/camera` exists (`XL_DEV_CAMERA`, compatible `oneios,camera`, `reg`,
`droidvm,intid` or `interrupts`). Match the node, since ID `0x4f43` is unregistered.
`OB_CH_CAMERA` stays reserved. `oneios-camera=0` or a missing node leaves the device off.

[Protocol v1](oneios_camera_proto.h) uses little-endian values and two 16-descriptor queues.

| Queue | Payload |
|---|---|
| 0 | 32-byte request, 264-byte immediate reply. INFO (1) lists up to eight cameras. START (2) selects role, size and rate. STOP (3) ends capture. `OC_CMD_TORCH` (4) uses `width` for level 0–1000. |
| 1 | 64-byte `OCF1` header, NV12 (format 1), `stride × height × 3/2` bytes up to 3840×2160. Empty payload with nonzero status reports a stop or failed start. |

Startup allocates three contiguous frame buffers once. Expect `3 frame buffers of 12441664 bytes`
and `interrupt` or `polling`. The reader validates sizes, returns older buffers and keeps the newest frame.

## Guest interfaces

[oneios_camera_dev.c](oneios_camera_dev.c) exposes `/dev/oneios-camera` (`root:mobile`, 0660)
for unsandboxed clients. One streaming session owns `d.open`. First read starts capture
(default wide 1280×720 at 30 fps), close stops it. Reads time out with `EAGAIN` after
6 s initially, then 1 s. Sequence gaps indicate missed frames.

- [Reader ABI](oneios_camera_abi.h) follows iOSPlus10 `/dev/negronicam` and HakiOS
  `/dev/hakios-camera` (MIT, © 2025–2026 HakiOS authors). A 120-byte `NCFRAME1` header
  precedes NV12 (format 2). `time` is guest `mach_absolute_time()` at read,
  `host_time_lo/hi` the sensor's timestamp in ns.
- [24-byte commands](oneios_camera.h) select sensor 1–5 (`ONEIOS_CAMERA_SENSOR`,
  3) or even dimensions from 16 through the transport limits (`ONEIOS_CAMERA_FORMAT`,
  6) with 0–240 fps (0 means 30). Changes restart on next read.
  EXPOSURE, KEEP, FOCUS and MODE are accepted and ignored.
- [OneiOSCameraService.cpp](OneiOSCameraService.cpp) publishes `AppleH9CamIn` at
  `IOService:/IOResources/oneios-camera` unless `oneios-camera-plugin=0`.
  `cameracaptured` can open `AppleH9CamInUserClient`. Selector 0 lists cameras,
  1 takes a command, 2 copies the frame and returns its byte count. Listing and
  standalone `ONEIOS_CAMERA_TORCH` (7) need no streaming session. Role 0 uses the
  selected rear sensor or the host's default rear flash.

`oneios-tool kernel drivers --check` checks compilation. [Host tests](tests/test_camera_dev.c)
cover commands and frame validation. Verify [capture](../../docs/camera-todo.md) separately.
