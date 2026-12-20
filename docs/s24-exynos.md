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

## Running it

Make the 27.3 (`24C69`) image in the OneOS app (27.2.1 `24B156` also runs), choose iKernel ("Try iKernel"), then Switch. The row needs no
setting; `engine=ikernel` is the app's choice (`config/xnuhost.conf`).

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
