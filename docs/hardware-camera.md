# Camera preview, photos and recording

[Hardware bridges](hardware.md) · [Lens checklist](camera-todo.md) · [Device coverage](../README.md#devices)

## 7. Camera

Both engines use [oneios-camera](../runtime/bridges/camera/README.md) on Android.
The guest interface, capabilities and acceptance tests differ.

| Engine | Guest path | Validation boundary |
|---|---|---|
| Native iKernel | `camera.sock` to `ISP.mediacapture` and the V54 profile | [Five JPEG routes on SM-S928B](port-handoff/rear-hal.md) on 24C69. RAW rendering and saving require separate checks. |
| Hosted XNU | [Virtio and AppleH9CamIn](../drivers/camera/README.md) to [H9ISP.mediacapture](../userland/camera/README.md) | One active stream. The 24B156 graph reached color validation. A displayed frame and saved still remain unverified. |

A boot request alone leaves the installation unchanged. For an authorized update
use the [native V54 procedure](build/v54.md#updating-native-v54-camera-support)
or [hosted add-on procedure](../userland/camera/README.md#update-an-existing-hosted-installation).
Build, update and boot are separate operations.

## V54 native camera routing on the Galaxy S24 Ultra

The provider publishes the triple group first. Its active lens can differ from
synchronization, focus, exposure and white-balance sources. On 24B156, rear
groups require `SynchronizationPrimaryStream` and `PrimaryStreamConfiguration`
with access descriptors. The provider remembers a choice made before wide
opens. A live switch must stay in the group.

The 24C69 stitcher uses one transport. Fig called Start even for secondaries
marked `StreamingOutputsEnabled:0`. Opening each preempted roles 1 and 3,
leaving role 4 streaming to an inactive port. Grouped requests now keep
the wide connection, switch physical roles and center-crop the active frame.
Standalone ports may open independently. The HAL controls convergence.

- The [lens inventory](port-handoff/rear-hal.md#lens-inventory) supplies optics,
  focus limits and still sizes. SM-S928B advertised one aperture per lens,
  AF modes 0–4, P010 and no sensor pixel-mode request key. The native path
  uses NV12 preview with [RAW16 or processed stills](../runtime/bridges/camera/README.md#native-still-capture).
- V54 represents 3× and 5× on one telephoto port. The bridge uses measured
  35 mm equivalents when the ratio differs by more than 10% from nominal.
  [Lens restarts](https://github.com/tiann/iDroid/commit/5dee2c6d)
  restore calibrated zoom before focus. [Zoom ramps](https://github.com/tiann/iDroid/commit/b6cabbe1)
  flush the latest ratio before a shutter or lens switch.
- After [control changes](../runtime/bridges/camera/README.md#native-ikernel-focus-exposure-and-flash),
  confirm `mode 5` and `role 1 streaming`, mode 7 on front, then roles 3–5.
  Test saved focus and exposure on each. A start acknowledgment cannot show
  whether a movie or still reached Photos.

### Localize missing rear requests

| Evidence | Interpretation |
|---|---|
| Boot 21 opened wide nine times at 1280×720 and recorded a 1920×1080 still. Boots 23, 24 and 27 enumerated five roles but opened only mode 7. | Check the [primary properties](https://github.com/akshaynexus/OneiOS/commit/553ec9f996a4781549b52d14af4257d17d3e4737) before blaming Android. Both Boots 21 and 27 logged the same dotFix Metal refusal. Thermal pressure preceded Camera. |
| [Boot 38](port-handoff/boot38-camera.md) listed five roles and streamed front only. | Groups lacking `CameraViewMatrix` need readable `Extrinsics`. The ISP returns an empty dictionary of calibrated pairs. Profiles include `PixelSize` in µm and `FocalLength` in mm. |
| [Boot 48](userland.md#v54-rear-camera-on-boot-48) got past the missing input. | Rear preview still failed in the 24B156 guest graph before a HAL open. Keep these findings separate from the later 24C69 JPEG results. |

## iKernel rear video and 4:3 capture

[Profile generation](../tools/oneios-tool/crates/oneios-fwprep/src/camera.rs)
filters rates by `min_frame_duration_ns ≤ ceil(10⁹/fps)`. At each size it
prefers exact fixed ranges and accepts a covering variable range only if
no fixed rate fits. Credible measured modes also qualify. Physical wide
offers 1920×1440 and 1440×1080 MultiCam at 30 fps when supported.
Legacy profiles use sensor dimensions.

Virtual Triple, Dual and Dual Wide use the intersection across sub-lenses,
including both shared telephotos. An empty intersection falls back to the
populated lenses' common modes, then Back Camera's modes, then standard
1080p30/720p30 presets. This keeps Video selectable without establishing
that every lens can record every preset.

Continuous samples use PrimaryScaler dimensions. Named sensor and
full-resolution StillImage sizes stay independent. A shared VGA/Photo
preset cannot override dedicated video modes. If Fig omits a fixed pair,
the ISP sends the named rate. Compatible formats reuse the live stream.
For incompatible formats the ISP drains the frame pump, applies the latest
lens, size, speed and controls, then reopens. Stop cancels the restart.
Per-output changes preserve other ports. A stopped session receives no frames.

| Report | Phone evidence | What to verify after the host-tested changes |
|---|---|---|
| [Fold5 #453](https://github.com/akshaynexus/OneiOS/issues/453), [S25 Ultra #460](https://github.com/akshaynexus/OneiOS/issues/460) | On 0.1.108 Fold5 front preview ran at 1920×1080. H.264 opened at 3648×2736 and the graph timed out stopping after 35 inputs. Both rears streamed 1080p without a recording session. | Check roles 1 and 2 at 1080p30, encoder dimensions, `BWPixelTransferNode` errors and clean codec close. Signed iDroid `60710777dd40` built. Linux tested reuse and delivery guards. Fold5 Objective-C tests passed SDK syntax checks only. |
| [S26 Ultra #468](https://github.com/akshaynexus/OneiOS/issues/468) | SM-S948B 24C69 report 61 showed 1440×1080 rear Photo preview, flush and role 2. No fixed-rate rear request reached Android. Fig can report 1080p30 for both modes. | Use the matching ISP and profile. Expect `oneios-mode: format restart result=0` on a live change and `mode 5 -> starting role 1 1920x1080@30`, then sustained frames and encoding. |

SM-S948 processed stills use a 4:3 HAL preview (1440×1080 for a 1080p
request) to avoid a cropped 3× image or black 5× frame. Fixed-rate wide
video preserves 16:9. Without a requested rate, processed 5× uses 60 fps.
Request the largest supported still, including 4080×3060 on 5×. A hard
4000×3000 request fell back to 1920×1440. Guest output stays 4000×3000.

On each phone, record front and rear, play the saved movies with sound
and switch back to a full-resolution still. Compare guest selection and HAL
acknowledgment. Check [mic reuse](hardware-audio-capture.md) and
[encoding](hardware-video.md) independently. Neither report locates the
blocking Fig property.

## S24 Ultra sensor map

The device tree lists `qcom,cam-sensor*` slots 0, 1, 2, 3, 6 and 12.
Roles below follow the [Samsung module files](https://github.com/samsung-sm8650/android_device_samsung_sm8650-common/blob/48c66f6543b31784fce4e7d23ea855897f18ce6e/proprietary-files.txt).
Sensor ratings can exceed sizes exposed to clients.

| Slot | Module file | Sensor | Inferred role | Bridge role |
|---|---|---|---|---|
| 0 | `com.samsung.sensormodule.0_lsi_s5khp2.bin` | Samsung S5KHP2 (200 MP) | rear wide | `wide` |
| 1, 12 | `1_lsi_s5k3lu.bin`, `12_lsi_s5k3lu_full.bin` | Samsung S5K3LU (12 MP) | front | `front` |
| 2 | `2_sony_imx564.bin` | Sony IMX564 (12 MP) | rear ultra-wide | `ultrawide` |
| 3 | `3_sony_imx754_x3.bin` | Sony IMX754 (10 MP) | rear 3x | `tele3` |
| 6 | `6_sony_imx854.bin` | Sony IMX854 (50 MP) | rear 5x | `tele5` |

On SM-S928B Android 17 `CP2A.260605.016.S928BXXU6EZIF`, cameraserver
listed four Camera2 NDK IDs. Listed YUV modes reached 1920×1080 with
15–15, 24–24, 15–30, 30–30, 15–60 and 60–60 fps ranges.

| Id | Facing | Focal length (35 mm equivalent) | Sensor array | Turned | Kind | Bridge role |
|---|---|---|---|---|---|---|
| 0 | back | 6.30 mm (22) | 4080x3060 | 90 | logical multi-camera | `wide` |
| 1 | front | 3.30 mm (25) | 4000x3000 | 270 | | `front` |
| 2 | back | 2.20 mm (14) | 4000x3000 | 90 | | `ultrawide` |
| 3 | front | 3.30 mm (30) | 3392x2544 | 270 | | `other` (not given to the guest) |

Physical telephotos 6 and 7 open through logical 0. Compare the
[HAL route table](port-handoff/rear-hal.md) before assigning an ID from
a different phone or assuming the device tree slot equals the Android ID.

## Hosted camera identity

[Session setup](../runtime/xnuhost/src/session/bridges.rs) waits up to
3 s for the helper's list (170 ms measured). The [loader](../runtime/loader/src/machine.rs)
adds camera properties only for reported facings on `oneios,camera`.

| Property | Source and effect on 24A446 |
|---|---|
| `/arm-io/isp` `camera-rear` or `camera-front` | u32 1 for each facing. Any rear lens qualifies. MobileGestalt sets the corresponding facing and `still-camera`, required by Camera's `SBAppTags`. |
| `/product/camera` | Presence supplies `video-camera`. A rear role adds `flash=1`. Leave iPhone-only ISP matches, registers, exclave services and unsupported mode flags out. |
| `/product` `unique-model` | The session sets `camera-model=NAME` (default `ONEIOSV54AP`), overriding the identity tree. The loader alone preserves a supplied identity unless overridden. Use 3–15 alphanumerics ending in AP. Hosted 0084 rebuilds MobileGestalt's cache once per identity change. |

In `BWFigCaptureDevice`, `FigCaptureExternalCameraReplacesBuiltIn` drops
Back, BackTelephoto and BackSuperWide when `kern.hv_vmm_present` is set.
The session adds `cameracaptured` to `owner-hide-vmm` when cameras are
present. Keep the VM visible to `bluetoothd` and `audiomxd`. `camera-vm=show`
suppresses automatic addition. Check explicit boot arguments too.
[44d9c49](https://github.com/akshaynexus/OneiOS/commit/44d9c49) retained
Back and created two sources. The front must use `PortTypeFrontSuperWide`.

### Why the model contains V54

MobileGestalt uses `unique-model` for `HWModelDescriptionForCamera`,
Analytics, Audio, PowerPerf and AutomatedTesting. Audio tunings still use
`HWModelStr` (`oneios,xnuhost`, hosted 0078). The
[model failures](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/hardware-camera.md#L233-L342) constrain the choice.

| Model | Result |
|---|---|
| Absent | `FigCaptureGetModelSpecificName` has no folder. `modelSpecificAVCaptureSessionPlist` at `FigCaptureSourceBackingsProvider.m:2316`, −12780, zero built-in backings despite H9ISP loading on [203a9e7](https://github.com/akshaynexus/OneiOS/commit/203a9e7). |
| `V54AP` | 24A446 AVFCapture finds V54 in its 41-entry AVGestalt table. All rows enable webcam recording. `RoutingSettings_N71` requires `webcamRecordingDSPList` with input processing disabled. Runtime 0.1.16 logged `VA Init Status: 1` and 1,618 not-ready messages. Sound, volume and haptics failed. |
| `OneiOSAP` | On S25 Ultra 24B156 0.1.72, `stripLongPrefix` failed without digits. CommCenter found the baseband but initialized `NoBBRadioModule`. See [cellular startup](cellular.md). |
| `ONEIOSV54AP` | Telephony parses V, 54, AP, release 2. CMCapture and AVGestalt find no `ONEIOSV54` row, so hashed features take defaults. Hosted 0088 supplies the V54 plists and tuning separately. |

On 24B156 `TelephonyUtilParseHardwareModel` reads up to 31 ASCII characters
from the end. Strip trailing non-digits, parse the final digit run and
uppercase the single preceding letter. Ignore earlier characters. Release
types are DEV 1, AP 2, SIM 3, FPGA 4, other 5. Fig strips AP or DEV and
normalizes case. No VMdddd alias or V6x/V68 match applies. Continuity
Camera and VirtualAudio's microphone-interference checks depend on platform
or product type. Which hashed overrides affect capture remains uncertain.

Hosted 0088 creates `/private/var/oneios/addons/CMCapture/ONEIOSV54 -> V54`
and mounts the folder read-only over `CMCapture.framework` before launchd
(0031). There is no Default folder. An existing sealed folder or absent
model needs no mount. `oneios-cmcapture-model=0` disables the link, `=NAME`
chooses another target.

Check `ONEIOSV54 -> V54`, `stage 5, status 0`, `Successfully set the hardware model info`
and [H9ISP frame delivery](../userland/camera/README.md#trace-a-hosted-capture).
Check `oneios-tool ioslog health ioslog.txt` for `started 1, webcam 0`,
then the guest log for `VA Init Status: 0` and Speaker. The default
[speaker curve](hardware-audio-capture.md#speaker-volume) reports −36 to
0 dB. The earlier linear curve reported −64 to 0 dB. Confirm nonzero
speaker frames, volume changes out of 128 and haptic `StartIO`.
Loader `machine_cameras_and_identity`,
`machine_identity_tree` and xnuhost config tests check selection and caching
inputs. A tagged S24 Ultra default change still requires an A/B phone boot
comparing `frame:`, `touch:` and `thermal:` plus camera and audio behavior.

[Earlier hosted diagnoses](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/hardware-camera.md#L398-L725) cover graph and Metal failures.
For the separate [Weather XR10 regression](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/hardware-camera.md#L820-L831) on 24B156, the
[Reims patch](../runtime/ikernel-gpuhost/patches/reims-vgpu/0002-ios-withhold-xr10-from-render-server.patch)
withholds two-plane XR10 only from `backboardd` to avoid unsupported
Turnip blends. A Poster-only allowlist had broken Weather.
