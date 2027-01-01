# Hosted camera plug-in

`H9ISP.mediacapture` lets iOS 27's `cameracaptured` read one
[hosted camera stream](../../drivers/camera/README.md). It requests
1920×1080 NV12 at 30 fps and scales it to the selected output. The
[Android helper](../../runtime/bridges/camera/README.md) processes the sensor data.
For iKernel use the [native V54 ISP](../../docs/build/v54.md#updating-native-v54-camera-support).

## Build and test

Use the [iOS guest toolchain](../../docs/build/guest.md) from the repository root.
Match the build ID to the guest. This example targets 24B156.

```sh
oneios-tool build guest camera --build 24B156 --camera-out out/userland/camera
userland/camera/tests/host.sh
```

The Rust build compiles in parallel (`JOBS` or `--jobs` limits workers), signs,
checks and packs `H9ISP.mediacapture`, `cdhashes.txt`, `H9ISP.gpuaddon` and
`H9ISP.gpuaddon.cdhashes`. Default target is arm64e iOS 27 with 4 KiB pages.
`IOS_MIN=16.5 IOS_TARGET=arm64-apple-ios16.5` selects arm64. Capture ABI
compatibility on that guest remains unverified.

[Host tests](tests/host.sh) exercise reader stand-ins, torch commands, stream
formats, scaling, pool reuse and timestamps. On macOS, [test_device_mac.m](tests/test_device_mac.m)
also checks Fig class identity, properties, vendor creation, plist resolution
and PrimaryScaler delivery. The original macOS 27 run passed 35 checks.
Later Linux results cover the portable code only. A real iOS graph and
displayed frame need [device evidence](#trace-a-hosted-capture).

## Update an existing hosted installation

Use this procedure only for an authorized **camera component update** on
a [stopped, verified installation](../../tools/oneios-tool/commands/phone.md)
with an existing boot add-on, matching owner trust, `AppleH9CamIn` and
hosted patches 0056 and 0090. Select the authorized phone and use fresh
private paths. Stop on any failure or unexpected difference.

1. Save the existing sidecar and trust file. Merge just the rebuilt camera.
   `phone addon` replaces **the entire sidecar**. A camera-only payload once
   left `0 of the Metal plug-in` and disabled Metal. Preserve Metal, SAPD,
   compatibility libraries, services and other unrelated members.

   ```sh
   oneios-tool phone addon --backup out/camera-before
   oneios-tool ios addon out/combined.gpuaddon --merge out/camera-before/kernel.kc.gpuaddon \
     --camera out/userland/camera --replace
   ```

2. Check the merged members and matching `.cdhashes` against trusted inputs.
   Stage the complete payload. The CLI updates owner trust and the manifest.

   ```sh
   oneios-tool phone addon out/combined.gpuaddon
   oneios-tool phone addon --backup out/camera-after
   cmp out/combined.gpuaddon out/camera-after/kernel.kc.gpuaddon
   oneios-tool phone sums
   oneios-tool phone image-check
   oneios-tool phone preflight
   ```

3. Compare the trust records. At the next authorized boot, 0090 writes
   `/private/var/ngpu/camera/MediaCapture/H9ISP.mediacapture` and 0056 mounts
   the folder over `/System/Library/MediaCapture`. Expect one capture plug-in,
   the original Metal files, `stage 5, status 0` and signature validation
   `error 0`. Trace the stream separately.
4. To roll back, stop iOS and check for intervening trust or add-on changes
   before restoring both files with `oneios-tool phone manifest out/camera-before --stage`.
   Repeat the readback and checks using a fresh directory.
   `phone addon --remove` removes the whole sidecar and leaves trust entries
   and prior Data writes behind.

If there is no sidecar, stop and plan first-install rollback. A new image's
`camera-plugin` tweak places the plug-in in `/private/var/oneios/addons/MediaCapture`
and its CDHash in `overlay/userland/owner-trust.json`. `ONEIOS_CAMERA_PLUGIN`
selects another input directory. **Reseeding replaces iOS Data**, including
settings and saved networks. An existing installation needs no reseed.

`oneios-camera-plugin=0` suppresses publication and mount.
`/private/var/oneios/camera/off` makes the loaded plug-in decline device creation.

## How iOS 27 finds a camera

On 24A446, `fcc_probeCameraDriverService` registers first-match notifications
for `sCameraDriverInfo` and waits 5 s. `FigCaptureGetCaptureDeviceCreateFunction`
loads the matched plug-in. `BWFigCaptureDeviceVendor` calls
`create(allocator, options, &device)`.

| Service | MediaCapture plug-in | Entry point |
|---|---|---|
| `AppleCamera` | `ISP.mediacapture` | `ISPCaptureDeviceCreate` |
| `AppleH16CamIn` | `H16ISP.mediacapture` in shared cache | `H16ISPCaptureDeviceCreate` |
| `AppleH13CamIn`, `AppleH10CamIn`, `AppleH9CamIn`, `AppleH6CamIn` | Corresponding `H…ISP.mediacapture` | `H9ISPCaptureDeviceCreate` on OneiOS |

The hosted kernel publishes the otherwise unused H9 class. Leave `AppleCamera`
to the ANE driver and `mobilerepaird`. `cameracaptured`'s sandbox permits
`AppleH9CamInUserClient`. [The reader](oneios_camera_reader.c) validates the
header and copies the planes through IOKit (`ONEIOS_CAMERA_IOKIT` on iOS),
with `/dev/oneios-camera` for clients without the service.

The 24A446 H16ISP layout matches HakiOS's iOS 16.5 interfaces. Base v1
handles identity, lifetime and properties. Device v3 adds processing sessions,
stream request/release and Pearl calibration. Stream v2 provides Start, Stop
and sample attachments. [OneiOSCaptureDevice.c](OneiOSCaptureDevice.c) caches
camera discovery across `EBUSY` so the next device still sees front.

## Stream format resolution

The [hosted identity](../../docs/hardware-camera.md#hosted-camera-identity)
selects V54's `AVCaptureSession.plist` and `CameraSetup.plist`. Read both at
first create. `BWFigCaptureStream` rejects a required property missing from
`SupportedPropertiesDictionary` with −12787 before invoking the getter.

- `ModuleInfo.sensorID` becomes `0x%04x`. Match port plus `DefaultSensorIDs`
  (Back `0x0903`, FrontSuperWide `0x0914`, BackSuperWide `0x0972`,
  BackTelephoto `0x0973`). Only Back and FrontSuperWide have hosted streams.
- Merge each port's device formats and `deviceInfoBase`. Front Ultra Wide,
  Front Virtual and Front Ultra Wide Metadata share one stream. Their V54
  bases add 22, 15 and 1 entries. The session's eight Front Ultra Wide entries
  alone missed 41 of 49 names, including `Video-16x10-FES-30`, preventing
  `AVCaptureSessionPresetHigh`. A 4896×4896 format still uses scaled input.
- For each supported `MultiStream.FigCaptureStreamFormats` entry,
  `csu_resolveFormatIndexForNamedStreamFormat` takes the first nonexperimental
  match. [oneios_camera_formats.c](oneios_camera_formats.c) checks this rule
  at creation. V54 tests resolved all 28 rear and 49 front requests.

| Entry key | Format condition |
|---|---|
| `SensorWidth`, `SensorHeight`, `OptimizedForMidFrameSynchronization` | Equal values |
| `Binned`, `HDR`, `SecureSigningFaceIDSupported` | Match `VideoIsBinned`, `SensorHDRMode > 0` and `SensorSigningEnabled` respectively |
| `FES`, `FESWidth`, `FESHeight` | Front-end scaler output size present for FES, matching supplied dimensions |
| `MaxFrameRate` | Match `VideoMaxFrameRate` if given |
| `SIFREnabled`, `SIFRBinningFactor` | Equal flags. If enabled, default requested factor to 2 when binned or 1 otherwise. Compare with format factor clamped to at least 1. |
| `QuadraBinningFactor` | Absent on both or equal using entry default 2 |

### Companion rules

CMCapture copies the parent, applies `ocf_companion_rule` and resolves
`parent[TypeCompanionFormat]`. “Take” removes an absent key. “Copy” changes
only supplied keys. A plain overlay missed Photo FES and both mid-frame
companions because CMCapture sets flags absent from the plist.

| Companion | Changes to the parent |
|---|---|
| `FESCompanionFormats` | Once per entry, enable FES, take FES width/height and MaxFrameRate, disable CaptureStillsFromVideoStream. |
| NonSIFR | Disable SIFR, remove SIFRBinningFactor, copy sensor size, take FES, its dimensions and MaxFrameRate. |
| FullBinSIFR | Set SIFRBinningFactor to 2. |
| MidFrameSynchronizationOptimized | Skip Unsupported. Copy sensor size, FES and dimensions, SIFRBinningFactor. Enable OptimizedForMidFrameSynchronization. |
| ActionCamera | Copy sensor and sensor crop sizes and SIFRBinningFactor. Remove FES. |
| Depth and FSDNet | Enable FES, take its dimensions, copy sensor size, SIFRBinningFactor and MaxFrameRate. |
| StereoVideo | Copy sensor and sensor crop sizes, SIFRBinningFactor and StereoVideoAEMaxGain. Remove FES, its dimensions, CropWidthForFES and CropHeightForFES. |
| FaceID | Enable SecureSigningFaceIDSupported. |
| HasSensorHDRCompanionFormat | Enable HDR for SensorHDRCompanionFormat. |
| UltraHighRes | Overlay supplied keys. The observed resolver did not request this companion. |

## Frame and property contracts

- CMCapture checks the device pixel format on each output, including variants.
  V54 requested `x420` 36 times, `x422` 27 and `btp2` 16. Default is `420v`
  or `420f`. ProRes RAW cannot be synthesized from processed NV12. The 11
  nonexperimental `btp2` entries (3 rear, 8 front) explain corresponding
  `pixelFormatIsSupported` assertions.
- `lifecycle_lock` serializes one active stream across devices. A two-second
  vendor reservation publishes the device. Only graph Start opens the camera.
  CoreMedia posts StreamStarting/Started and StreamStopping/Stopped with the
  stream object, following Jesvi-iOS `a13e406` (MIT). Without notifications,
  `BWFigVideoCaptureDevice` can time out on Stop. `oneios-camera-notify=0`
  suppresses them.
- Active outputs are PrimaryScaler, SecondaryScaler, StillImage and IntermediateTap.
  [Pool acquisition](oneios_camera_pool.c) skips surfaces with use count above
  one, keeps busy held slots and drops a frame when all are busy. Clear old
  attachments, tag color, advance host-time PTS strictly and call
  `PixelBufferHandler` outside `s->lock`. [Scaling](oneios_camera_scale.c) uses
  same-size copies, stack LUTs, DDA stepping without per-pixel division and
  16.16 BGRA conversion. Formats include `420f`, `420v`, video-range `x420`/`x422`,
  full-range `xf20`/`xf22` and `BGRA`.
- Passive outputs preserve handlers, configurations and enable flags without
  emitting synthetic samples. They include Depth, StillImageIntermediateTap,
  Metadata, StillImageRaw, Raw, StillImageQuadra, HueMap, FrontEndPyramidScale0/1
  and SecureSurfaces. Metadata merges alignment, dimensions and format defaults
  for LTM (including PostLTMThumbnailSupported), PreLTM and PostColorProcessing
  thumbnails and `L008` semantic masks.
- `ModuleLensID`, `ModuleActuatorID` and `ModuleIntegratorID` use the sensor ID.
  `ModuleFocusID=1` avoids legacy fixed-focus lookup. `ModuleIRFilterID=0`.
  Device `FocalLengthCharacterization` supplies numeric IDs, scheme version 1,
  gravity factor 1.0 and lens coefficients `[focal length, 0]`. `WhiteBalanceGain`
  uses 4096 per channel (unit 4.12 fixed point). Whether clients need the
  unanswered optional `WhiteBalanceCalibrations` remains unknown.
- Every format advertises `StillImageRaw`. `SensorRawPixelFormat`, raw output
  defaults and pool requirements use `bvc8`. Offer `bvc8` and `bxc8` first, then
  Bayer and processed alternatives. `SensorRawOutputBufferPoolRequirements`
  is a dictionary with MinimumBufferCount, Width, Height, BytesPerRowAlignment,
  PlaneAlignment, PixelFormatType and IOSurfaceProperties. The
  `ActiveNondisruptiveSwitchingFormatsSensorRawOutputBufferPoolRequirements`
  value is **an array of dictionaries**. Preserve CF types for plural
  buffer pools and retained counts.
- Rear `TorchLevel` 0–1 maps to 0–1000 through `global_torch_milli`.
  Standalone [torch commands](../../drivers/camera/README.md#guest-interfaces)
  avoid the streaming lock. A busy reader can defer changes across streams.
  Finalization turns torch off. Beam width, low/high current and `FlashMode`
  readback alone cannot prove a flash fired.

## Trace a hosted capture

Use existing `xnuhost.log` and [iOS logs](../../tools/oneios-tool/commands/ioslog.md).
[OneiOSCamera.c](OneiOSCamera.c) logs `ONEIOS CAMERA: ios:` through the unified log,
console and `/private/var/oneios/log/camera.log` where allowed. It caches file
permission failures. Unanswered or unused properties log once per name.

1. Check helper count, `AppleH9CamIn published`, add-on mount and
   `Camera driver AppleH9CamIn is active`. An absent match hit the 5 s
   timeout 21 times in an early session (−12786, no create function).
   `stage 1 status 2` suggests a missing plug-in. Load errors warrant checking
   mount and trust. `Operation not permitted` suggests sandbox denial.
2. Verify `loaded`, `user client opened by cameracaptured`, identity cache,
   both plists and front base reads, `X of X resolve` and nonzero built-in
   backings. Back should survive initialization. No stream exists for
   telephoto, ultrawide, dual/triple, infrared, TrueDepth, ToF, LiDAR or
   Desk View. Failures opening these devices alone are expected.
3. Keep Camera foregrounded. A brief prewarm may suspend. Check nonzero
   connections, `the graph starts the stream`, `StreamStarted`, `reading
   frames through AppleH9CamIn` and advancing `camera#0 q0`. No `OC_CMD_START`
   points upstream of the Android HAL.
4. Look for `the first frame`, `PrimaryScaler: the first picture given`
   and a visible preview. For a still, match `StillImageCaptureNow` with
   `the photograph is given` and inspect the saved photo. Return to One UI
   and confirm camera and flashlight still work.

### Known graph failures

These are historical observations on SM-S928B. Later iKernel successes
do not establish hosted recovery. See [24A446 discovery](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/userland/camera/README.md#L6-L74),
[24B156 graph evidence](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/userland/camera/README.md#L75-L237) and [format traces](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/userland/camera/README.md#L403-L508).

| Symptom | Cause and regression check |
|---|---|
| 24A446 heap refusal `0x600200` and nil compute function | Strip unknown `0x600000` bits in the Metal frontend. `NBLibrary` must answer `newFunctionWithName:constantValues:pipelineLibrary:error:`. Seven subsequent SIGSEGVs lacked stacks. A causal link remains unconfirmed. |
| `Compile(Budget(Time))` in `kMotionThreshold` or `kIIRUpdateCoefficient` | Busy cores exceeded 20 s. See [compile deadlines](../../docs/gpu-pacing.md). A separate reflection crash needed the function retained through rebuild with zeroed constants (Droid-VM/NativeMetal `3c46b5e`, MIT). |
| −12783, −12780 and retries every 30 ms before Start | Missing module IDs caused 1,806 assertions. `cameracaptured`, Camera and logd reached 226%, 154% and 56% CPU. Nonzero focus and actuator IDs select the module lookup. Check `FigMotionProcessingUtilities.c:1860` independently of output validation. |
| `Unknown pixel format ()` on Video format 27 | Absent IntermediateTap yielded FourCC zero in bandwidth selection and two SIGABRTs. A separate 150 MB InactiveHard jetsam during shader preload had a different cause. |
| Photo graph teardown at `BWMultiStreamCameraSourceNode.m:1781` | Check metadata capabilities, LTM, front virtual Depth and StillImageRaw on every active format. Depth alone still left black preview and 155–161% capture CPU. Boot 13 cleared both :1781 and :1860 on formats 19 and 34. |
| `BWSmartStyleLearningNode` −31701, pipeline −12786 | All 188 builds (97 front, 91 back) required unavailable ANE VMRefiner. V54 enables SmartStyle v1. The plug-in gates 10 SmartStyle/TextureStyle getters on common settings, video formats and parsed/session configurations. Boot 14 intercepted 8 and cleared the failure. `oneios-camera-smartstyle=1` opts out. |
| `__NSCFConstantString objectForKeyedSubscript:` SIGABRT | A flat raw requirements dictionary enumerated string keys. Use the array form above for nondisruptive switching. |
| `BWGraph.m:1395` −16401, AVFoundation −11800 | Read/write `SceneClassifierVersion` (1282) resolved −12787 but 116 graph failures persisted. `resolveCommonBufferFormat` found `bgg4` incompatible with the still consumer's `bxc8`/`bvc8` and 16-pixel alignment. Both coordinator and compressed shot buffer pass requirements through. Disabling Responsive Shutter alone still failed ~12 times/s. Reporting `bvc8` resolved this. Leave the gate in place because raw outputs are passive. |
| Cover Sheet −12780 at `FigCapturePreviewSinkPipeline.m:1092` | Disable pocket detection only when `CMSuppressionManager` is unavailable. Boot 15f cleared this. Interruption −16403 means the client was backgrounded. |
| `_verifyColorSpacePropertiesForAllOutputs` −12780 at :15630 | Boots 15h–15l reached color checks. CMCapture never set `VideoOutputsColorInfo`. Several accessors use direct calls, so intercept `allocateOrReuseBufferPoolsFromSourceNode:` to track the source thread-locally. Use `colorSpaceProperties` and the still 10-bit rule to derive expected attachments. Report and tag them per output. Host checks passed. Device confirmation is pending. |

The format diagnostic preserves return values and logs at most eight failures
per process, with conflicting requirements, sizes, alignments and downstream
consumers up to four hops away. Treat `mediaType` as a FourCC. Sending
`description` to `vide` crashed Boot 15e. For recurring crashes, inspect
exception PC, LR, FAR and return addresses with `oneios-tool sym`. The
`sheng-exc-name=newfs_apfs,cameracaptured` boot argument can collect these
during an authorized fix test. Remove diagnostic settings afterward.

Full-resolution stills, stabilization, noise reduction, portrait prewarm
and sensor controls need hosted validation. A future ultrawide stream needs
`PortTypeBackSuperWide` and its device flag. The 5× route could fill V54's
4× `PortTypeBackTelephoto` with 3× treated as wide zoom. Synchronized groups
would require concurrent camera support in both driver and helper.
