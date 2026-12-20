# The Galaxy S24 Exynos (SM-S921B) port

> Status (2026-12-21): **iKernel takeover runs on an SM-S921B** (iOS 27.3 `24C69`, the default, and 27.2.1 `24B156`;
> engine=ikernel, runtime 0.1.100-0.1.111 with the changes of this record): Lock Screen and Home Screen at 120 Hz @3x,
> touch, apps, and the return to One UI in place, over sessions of up to 30 minutes on one contributor's phone; the
> owner's `bench/home.seq` and `bench/appspam.seq` measured below. Not working yet: the camera (below). Hosted XNU is not part of this record: the row keeps it 2D (`gpu=2d`), as the other Exynos rows.
> The S24+ (SM-S926B, `e2s`, 1440x3120) and the S24 FE (SM-S721, `r12s`) on the same SoC have not run and are not
> matched. Marks as in [s25.md](s25.md): [F] read on the phone, [I] inferred, [U] unknown.

## The phone

| | Galaxy S24 Exynos | Source |
|---|---|---|
| Model, codename | `SM-S921B`, `e1s` | [F] `ro.product.model`, `ro.product.device` |
| SoC, platform | Exynos 2400, `ro.soc.model=s5e9945`, `ro.board.platform=erd9945` | [F] getprop. The S24 FE (`r12s`) and the S25 FE (`r13s`) report the same pair ([port-handoff/s25-fe.md](port-handoff/s25-fe.md)): the row matches by model or codename only |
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
4. **A framebuffer as wide as the pitch** (`runtime/xnuhost/src/ikernel_host/scanout_link.rs`,
   `ONEIOS_SCANOUT_FB_WIDTH_FROM_PITCH=1`): exynos-drm's DPP reads a linear framebuffer at width x 4 bytes a row,
   whatever pitch `ADDFB2` was given. The 1080-wide frame came out sheared in about 17 bands (8 pixels a row, the
   32 bytes between 4352 and 4320), the same with a pitch of 4352 or 4320; 4384 was refused (it does not fit the
   buffer). A dump of the buffer (`dmabuf_size` 10,186,752) was a clean Lock Screen at 4352 bytes a row. The
   framebuffer is now 1088 wide with the 4352 pitch, and the plane's source rectangle (the panel's 1080 from the
   modeset) leaves the padding off the panel: a clean picture since 2026-12-20 06:27.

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

- **Camera.** The camera helper lists the phone's 7 cameras through the Android HAL with system_server stopped
  ([F] 13:18), but `cameracaptured`'s compute pipeline `H13FastPostDemosaicProc::postDemosaicProcStage_dotFix` is
  refused by the GPU host (`status 1`). No preview or still verified.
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
