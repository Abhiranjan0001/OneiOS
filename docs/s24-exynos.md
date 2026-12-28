# The Galaxy S24 Exynos (SM-S921B) port

> Status (2026-12-23): **iKernel takeover runs on an SM-S921B** (iOS 27.3 `24C69`, the default, and 27.2.1 `24B156`;
> engine=ikernel, runtime 0.1.100-0.1.114 with the changes of this record): Lock Screen and Home Screen at 120 Hz @3x,
> touch, apps, the camera (section "Camera"), and the return to One UI in place, over sessions of up to 30 minutes on
> one contributor's phone ([#437](https://github.com/akshaynexus/OneiOS/pull/437)); the owner's `bench/home.seq` and
> `bench/appspam.seq` measured below. The record includes the row's proactive zram reclaim (section "Memory"); the
> 55 C battery safeguard is unchanged. This tree, merged with current `main`, has not been phone-booted as a whole.
> Hosted XNU is not part of this record: the row keeps it 2D (`gpu=2d`), as the other Exynos rows. The S24+
> (SM-S926B, `e2s`, 1440x3120), the S24 FE (SM-S721, `r12s`) and the S25 FE on the same SoC have not run and are not
> matched. Runtime and CLI detection require the exact model, codename and SoC; the OneOS app catalog UI uses
> model-prefix and SoC checks for most devices, so a spoofed identity can still show the experimental card. Marks as
> in [s25.md](s25.md): [F] read on the phone, [I] inferred, [U] unknown.

## The phone

| | Galaxy S24 Exynos | Source |
|---|---|---|
| Model, codename | `SM-S921B`, `e1s` | [F] `ro.product.model`, `ro.product.device` |
| SoC, platform | Exynos 2400, `ro.soc.model=s5e9945`, `ro.board.platform=erd9945` | [F] getprop. The S24 FE (`r12s`) and the S25 FE (`r13s`) report the same pair ([port-handoff/s25-fe.md](port-handoff/s25-fe.md)): the row requires the exact model, codename and SoC together |
| GPU | Xclipse 940: `sgpu`, the amdgpu UAPI 3.42.0, device `0x73a0`, family 147, render node `/dev/dri/renderD128` (`card0`) | [F] `gpuctl`, sysfs |
| Panel | `card1` (`exynos-drm`), connector `DSI-1`, 1080x2340, modes up to 120 Hz, DSC command mode; plane 59 primary on CRTC 184 | [F] `/sys/class/drm`, xnuhost's KMS lines |
| One UI's composer | `vendor.hwcomposer-3` (stopped by the switch's takeover) | [F] `init.svc` |
| RAM, swap | 8 GB (MemTotal 7,397,292 kB), zram 8 GiB (`lzo-rle`), One UI's `vm.swappiness` 100 | [F] `/proc/meminfo`, `/proc/swaps`, `/proc/sys/vm` |
| Cgroups | cgroup v2 at `/sys/fs/cgroup` with `memory.reclaim`; no memory controller in the session's subtree | [F] mounts, the switch's `oneios_session` line |
| Firmware, kernel version | not recorded | [U] |

## What it takes

Each in its own commit:

1. **The host row** `galaxy-s24-exynos` (`runtime/bridges/hw/host_device.rs`, its CLI mirror, `devices.json`,
   `scripts/port/verify-host.sh`): `hw-backend-display=treble`, because the panel is `card1` while `card0` is the
   sgpu node; Samsung's own display path opens `card0`, where iKernel's modeset failed with "not the DRM master".
   `hw-backend-haptics=treble`, `hw-backend-fallback=1`, `panel-fallback=1080x2340@120`, `gpu=2d` for hosted, and
   `ONEIOS_CPU_FAST_FIRST=1` (no Qualcomm `core_ctl`).
2. **A direct scanout buffer from Samsung's gralloc** (`runtime/ikernel-gpuhost/src/scanout_window.rs`): the stock
   allocation of the direct window came back from Samsung's gralloc as "incompatible scanout buffer format or
   geometry (format 0x1)" and nothing reached the panel (2026-12-20 04:25, "KMS 1 queued, 0 committed" in 316 s).
   A refused buffer is now asked again as a CPU-readable linear one, which gralloc lays out plainly:
   "direct gralloc window ready ... stride 4352 modifier 0" (1080 wide, 64-pixel-aligned rows).
3. **A clean CRTC before the modeset** (`runtime/xnuhost/src/display.rs`, gated on the row and engine=ikernel): with
   the composer stopped, its CRTC and planes stay on; the session of 04:42 committed 60 frames a second to a panel
   that stayed black until the power key cycled it. The CRTC and every plane on it are now turned off first
   (`reset_crtc_for_modeset`, the S26 Ultra's E2BIG recovery), then the modeset turns it on.
4. **A framebuffer as wide as the pitch** (`runtime/xnuhost/src/ikernel_host/{run,scanout_link}.rs`,
   `runtime/xnuhost/src/display.rs`, #584): exynos-drm's DPP reads a linear framebuffer at width x 4 bytes a row,
   whatever pitch `ADDFB2` was given. The 1080-wide frame came out sheared in about 17 bands (8 pixels a row, the
   32 bytes between 4352 and 4320), the same with a pitch of 4352 or 4320; 4384 was refused (it does not fit the
   buffer). A dump of the buffer (`dmabuf_size` 10,186,752) was a clean Lock Screen at 4352 bytes a row. The
   framebuffer is now 1088 wide with the 4352 pitch, while `ImportedFb.width` stays at the visible 1080 frame
   width so each atomic flip sets `SRC_W = 1080` (1:1 with `CRTC_W = 1080`, cropping the 8 right-edge padding pixels
   off the panel without triggering `-ENOTSUPP` / `os error 524` on non-scaling Exynos DPP planes, #589/#590): a clean
   picture since 2026-12-20 06:27. This is now enabled automatically on every Exynos DPU KMS host
   (`display::is_exynos_drm()`, covering automatic profiles such as Galaxy A57 `SM-A576B` on `exynos-drmdpu` as well
   as S24 Exynos, S25 FE, A55/A56, and S26 Exynos) and can be disabled with `ONEIOS_SCANOUT_FB_WIDTH_FROM_PITCH=0`.
5. **Full GPU floor and standard `XRGB8888` panel pixels** (`runtime/xnuhost/src/ikernel_host/{run,panel}.rs`,
   #575, host-tested only): Xclipse 940 (`sgpu` / `DrmAmdgpu`) keeps the full Metal2Vulkan floor and GPU-composited
   `backboardd` (not Pixel 6 Pro's Mali-G78 `M2V_SMALL_FLOOR=1` + `--gpu-not backboardd` fallback, which broke GPU
   presents and triggered `ogl-context.cpp:1309` software-GL aborts) and standard `rgba_to_bgrx` `IDFB` conversion
   (not Pixel 6 Pro's `[0, R, G, B]` shift, which turned white pixels yellow on `exynos-drmdpu`).

## Memory

On 8 GB the switch's zero-swap default for engine=ikernel (`takeover-swappiness`, `swappiness=0`) leaves nothing
between iOS and iKernel's jetsam. Measured 2026-12-20 06:19-06:26: available memory 5.3 GB at the start, under
1 GB after three minutes (iOS processes 2.4 GB anonymous, `ikernel-gpuhost` growing from 263 to 888 MB, the rest
GPU and kernel memory), then 371 jetsam kills in five minutes (poster and widget extensions that chronod
relaunched), two runningboardd mass kills of about a hundred processes each (SpringBoard too), host CPU 90-97 %
(mostly system time), 1-10 frames a second and stalls up to 22 s, the case at 47 C, and the zram 97 % free.

`ONEIOS_PROACTIVE_RECLAIM=1` (`runtime/xnuhost/src/ikernel_host/s24_reclaim.rs`) raises `vm.swappiness` to 200
for the session and, below 18 % available until 22 %, writes 128 MiB (256 below 14 %) to the root cgroup's
`memory.reclaim` every 1.5 s, never with 1 GiB of swap or less free. It writes the swappiness it found back when
xnuhost ends; the return restores One UI's either way. With it (sessions of 13:18, 13:48 and 14:32): no jetsam
shedding (25 widget kills in 30 minutes), 20-33 % available, zram holding 2.5 GB in 660 MB, host CPU 15-45 %, the
case at 38-46 C. This goes against the zero-swap default on purpose, for this row only; it is the owner's call
whether a RAM-based rule should replace it.

## Measured (iKernel, 24B156, runtime 0.1.104, 120 Hz @3x)

| Session | Frames | Stalls | Host CPU | Case |
|---|---|---|---|---|
| 14:32-14:41 | 119.9 fps from minute 2 to 4 (max 29 ms), 20-70 fps while apps opened | up to 10-12 s in the first 90 s | 15-29 % | 33-38 C |
| 13:48-14:19 (120 Hz, @2x) | 45-78 fps in use, the screen off after minute 18 | up to 13 s in the first 2 minutes | 13-56 % | 34-46 C |

## Not working, not tested

- **Camera** under hosted XNU: the helper lists the phone's 7 cameras with system_server stopped ([F] 13:18), but
  `cameracaptured`'s compute pipeline `H13FastPostDemosaicProc::postDemosaicProcStage_dotFix` is refused by the GPU
  host (`status 1`). Under iKernel preview and stills work (section "Camera").
- **Start-up stalls** of several seconds in the first one to two minutes.
- **Hosted XNU** with Xclipse 3D, the S24+, the S24 FE: not run with this tree.

## Running it

Make the 27.3 (`24C69`) image in the OneOS app (27.2.1 `24B156` also runs), choose iKernel ("Try iKernel"), then
Switch. The row needs no setting; `engine=ikernel` is the app's choice (`config/xnuhost.conf`). Proof lines in
`xnuhost.log`: `display: Exynos: CRTC 184 and its planes off before the modeset`, `ikernel: scanout: imported buffer
... (1088x2340 stride 4352 ...)`, `ikernel: reclaim: vm.swappiness 0 -> 200 for the session`, and the
`gpu-host: the scanout: N frames to the panel` lines.

## Benchmarks (2026-12-21, iOS 27.3 24C69, runtime 0.1.111, on battery)

[F] `bench/home.seq` (swipes) and `bench/appspam.seq` (app open/close), five passes each, 20 s idle around them,
played on the phone by writing the touches into `sec_touchscreen` (iKernel never grabs it). Frames are xnuhost's
`ikernel: scanout: N frames flipped ... in 10 s` lines on the 120 Hz panel:

| Window | Flips per 10 s | Notes |
|---|---|---|
| idle Home | 12 | nothing redrawn |
| home.seq | 555, 890, 965, 561 | 89-97 fps in the full windows |
| appspam.seq | 605, 1019, 1077, 1090 | 102-109 fps in the full windows |
| idle after | 11-14 | |

Most flips that miss 120 Hz are `ebusy` (the DSC command-mode panel has not taken the previous frame yet). No guest
crash, no jetsam, MemAvailable never under 26 %. Thermal peak: case 44.4 C, SoC 62.7 C (pressure heavy, background
threads capped by the thermal backoff), back to 43 C and light a minute after. The same run on the charger peaked at
SoC 63.4 C, battery 42 C.

## Camera

[F] The rear camera opens and configures (YUV 1080p preview), then Samsung's provider aborts on its first request:
`libIRTA.so` (the AWB task) asserts `[CreateGyro] g_gyroLibHandle->Enable() failed`. It asks for the gyroscope
through `libexynos_sensor_interface.so` -> `ASensorManager` -> `libsensorndkbridge` -> the AIDL
`android.frameworks.sensorservice.ISensorManager`, whose takeover stand-in has no sensors. A stand-in that offers a
gyroscope is the next step; the provider's reconnect after `DEAD_OBJECT` then lists 0 cameras until it restarts.

The stand-in now offers one (`runtime/bridges/camera/backend_hal/aidl_sensor.rs`), only where the vendor ships
`/vendor/lib64/libIRTA.so`; elsewhere it still has no sensors. `getSensorList` and `getDefaultSensor(GYROSCOPE)` give
the same `SensorInfo` (`libsensorndkbridge` matches the two field by field), `createEventQueue` gives a VINTF
`IEventQueue` whose `enableSensor` / `disableSensor` answer OK, and readings at rest (0, 0, 0 rad/s) go to the queue's
callback at the asked rate, 200 Hz at most. The stand-in runs in a process of its own,
`oneios-camera --sensor-stand-in XNUHOST_PID`, started by the first helper and ended with xnuhost: when it lived in a
helper that xnuhost recycled, `libsensorndkbridge` dropped its event queues with the dead service and `libIRTA`'s
`DestroyGyro` aborted the provider on a freed queue (`FORTIFY: pthread_mutex_lock called on a destroyed mutex`).
[F] 2026-12-21 and 2026-12-22 (runtime 0.1.111-0.1.114 with this change): `CreateGyro` and `Enable() Done` in the
provider's log, the gyroscope on at 100 Hz, no provider crash in a session, front and rear opened and configured.

With the provider alive the preview still stopped after one frame: the helper got frame 0's metadata but no picture,
xnuhost recycled it after "no usable preview frame", and the provider logged "There's no frame..lastFrameNumber:8
... frameQueueSize:0" every 33 ms, waiting for requests the helper no longer sent. [F] 2026-12-22 16:35, logging every
`processCaptureResult`: the provider gives every buffer back with `bufferId` 0 instead of ours (its `streamId` is
right), so the helper dropped them unfreed until its buffers ran out. A buffer whose id is not ours now goes back to
its request by frame and stream (preview 0, still 1).
[F] 2026-12-23 15:11 (runtime 0.1.114 with both changes): rear preview 1920x1080 at 30 fps half a second after the
start, front likewise, autofocus on, a 4080x3060 still from the rear and a 4000x3000 still from the front, both
saved in Photos sharp and correctly shown, no buffer error and no helper recycled. That build also waited 5 s for the
first preview frame on SM-S921B (not part of these changes; the first frame came in 0.5 s).

Stills are YUV by default on SM-S921B (`YUV_STILL_MODELS` in `runtime/xnuhost/src/ikernel_host/camera_link.rs`;
`ONEIOS_CAMERA_RAW=1` asks for RAW16 again). [F] 2026-12-23 16:02, RAW16 (the camera code of this branch alone):
three stills rendered by the guest's `CIRAWFilter`, but the front ones (ISO 2918, 30 ms, indoors) came out very noisy;
the provider's processed YUV stills of 15:11 in the same room were clean.
[F] 2026-12-28 04:25 (v0.1.124 with this change alone, engine=ikernel, takeover): a 4080x3060 still from the rear and
a 4000x3000 still from the front, both delivered as NV12 (`format=1` in the helper's still line); the front one, at the
same ISO 2918 and 30 ms in a dim room at night, was acceptable. The 4-minute session returned to One UI in place
(exit 0).
