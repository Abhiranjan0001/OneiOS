# Hosted devices, display and input

[Boot guide](booter.md) · [Runtime settings](booter-options.md) · [Native scanout](booter-native.md#native-direct-scanout-on-sm-s928)

Check the engine, runtime build, device profile and effective settings before
interpreting a report. This chapter covers hosted XNU. The two engines share
some display and hardware code but submit frames differently.

## Board and interrupts

[Board setup](../runtime/xnuhost/src/session/board.rs) assigns virtio-mmio v2
window `n` at `0x0a000000 + n × 0x1000` with SPI `32 + n`. Nodes carry
`interrupts` and `droidvm,intid`. Disks precede input, optional pen and motion
devices, GPU and [session bridges](../runtime/xnuhost/src/session/bridges.rs).
The exact bridge order depends on working backends and simulated devices.
Use the device tree to locate optional windows.

| Device | Host implementation | Guest interface |
|---|---|---|
| Read-only disks | `blk.rs` and `virtio_blk.rs` serve image partitions and tar seed with `F_RO` | `NativeVirtioBlock`, `virtio-mmio-N`, `virtio,mmio` |
| Writable disk | Sparse `<data>/data.img` | `data-store` |
| Touch, keys, pen and motion | `input.rs`, `pen.rs` and `motion.rs` feed `virtio_input.rs` | `DroidVMVirtioInput.c` |
| 2D and 3D GPU | `virtio_gpu.rs`, `display.rs` and renderer | `DroidVMVirtioGpuDisplay.cpp` under IOMobileFramebufferLegacy, native contexts for 3D |
| Bridge, network and sound | [Runtime bridges](../runtime/bridges) | `drivers/bridge`, `DroidVMVirtioNet.c`, `DroidVMVirtioSnd.c` |
| Camera and media | `onecamera` and `oneencoder` | Camera transport and [paravirtualized VideoToolbox](../kernel/patches/oneios-hosted/codec/README.md) |
| UART | `uart.rs`, separate MMIO at `0x6000` | PL011, `uart0` |
| CPU frequency | Separate MMIO from `0x09000000`, one window per vCPU | `DroidVMCpufreq.c`, `/arm-io/cpufreq` |

[The transport](../runtime/core/src/virtio.rs) supports split queues, indirect
descriptors and status/feature negotiation. A returned chain sets status at
`0x60`. Transition from zero to nonzero asserts the SPI. Acknowledgement at
`0x64` clears acknowledged bits. This avoids redundant assertions
(Clysmic590/OneIOS-s25plus `6103eb5a`). `VIRTQ_AVAIL_F_NO_INTERRUPT` applies
only to `quiet_queues`, currently network RX and both media queues.

## Disks

For image roles and sidecars see [image format](image-format.md).
[Verify::range](../runtime/xnuhost/src/imageset.rs) checks each touched
1 MiB chunk of a verified read-only image against its `.hashes` SHA-256.
Threads read and hash into local buffers and publish results in a lock-free
acquire/release bitmap. Several vCPUs can check the 5.8 GiB shared cache.
The arm64 implementation uses SHA2 instructions when available.

The host stores Data as a raw sparse file (32 GiB logical default).
On a missing store the host fills a temporary `.new` file, syncs it and renames it.
An image seed can initialize that file while preserving holes. A tar seed
is a separate block device for the guest. Check [first-boot and seed safety](../kernel/patches/oneios-hosted/0004-README.md)
before booting after an image change. **Stop on suspected Data damage or a seed
mismatch.** A boot request never authorizes reinitialization.

`OneiOSHostedDisk.cpp` polls one request at a time per disk. Reads and writes
use `pread` / `pwrite` in the notifying vCPU and a 10 µs guest wait between
checks. APFS transactions, SQLite commits, `F_FULLFSYNC` and `F_BARRIERFSYNC`
can require `fdatasync`, blocking every other request to that disk.

- With `blk-late-flush=1`, writable disks offer OneiOS
  `VIRTIO_BLK_F_LATE_FLUSH` (bit 23). When negotiated, `xh-blk-flush` runs
  `fdatasync` and completes the used ring. The guest waits with `IOSleep(1)`
  and resets the disk after 60 s. Reset drops in-flight completion.
- With 0 or an older driver, the vCPU runs the same flush and cannot take
  interrupts until it returns. The worker frees the vCPU while the flush runs.
- Compare `disk N: 60 s:` for read/write time including chunk checks and
  flush location with `disk NAME: 30 s:` and stop totals for all flushes.
  `blk.rs` logs the first 16 flushes taking at least 500 ms individually.

## Bridge selection and restoration

Bridges normally run in a phone session. In bench mode they default off.
A missing Linux backend normally logs the reason and omits the device.
`--set bridges=0` still permits explicit stand-ins.

- [Wi-Fi](hardware-wifi.md) auto uses the primary STA interface (normally
  `wlan0`, discovered on Treble) as guest `en0`. AF_PACKET carries Ethernet.
  Station frames of type `0x88b5` go through nl80211 and the vendor supplicant.
  The session saves GRO and IPv6 changes in `wifi.state`. Stop leaves the network
  and restores the interface. `off` omits networking. Bench `tap` uses NAT
  and removes its rules on stop. `sim` supports scan and join without traffic
  on “OneiOS open” and “OneiOS WPA2” (simulated password `password`).
- [Audio](hardware-audio.md) uses virtio-snd and an AAudio helper.
  `oneios-audio-latency=FRAMES` takes precedence. Otherwise the helper has
  **3 seconds** to measure silent startup, allowing time to fall back from
  dead MMAP to a mixer track. Failure or `ONEIOS_AUDIO_PROBE=0` leaves
  the guest default. The `audio:` line gives the source and frame count.
- [Bluetooth](hardware-bluetooth.md) auto checks for
  `android.hardware.bluetooth@1.x::IBluetoothHci/default`, deferring HAL open
  until bluetoothd connects. HIDL uses H4 at 3,000,000, initial tree encoding 1
  and the controller address. Without it, `virtual` hides the nub with encoding
  10. `sim` supplies a stand-in controller and chosen address through H4.
  [Patch 0087](../kernel/patches/oneios-hosted/notes-services.md#bluetooth-power-and-transport-0087)
  changes the served nub to 10 for VM power-on and sets `BT_HCI_TRANSPORT=H4:POSIX`.
  Other `bt-transport-override` values can break startup.
- [Haptics](hardware-haptics.md) auto uses the configured backend. `off` omits
  the actuator and `/product/haptics`. `sim` counts requests and can share
  the stand-in Bluetooth bridge. Native impacts require all three HAL presets,
  otherwise VIB/STOP remains available. Check the first eight effects, then
  power-of-two counts, active 60 s intervals and final totals. Stop the motor
  before return.
- [Video](hardware-video.md) defaults off at the base level and auto on
  profiles including S24 Ultra. The enabled path reserves 48 MiB after the
  GPU pool and before the boot framebuffer, for four sessions on
  `/arm-io/virtio-media-0`. Check `media-host-pool`, `droidvm-vt-paravirt=1`,
  `bin/oneios-encoder` and separate `encoder:` / `decoder:` lines.
  Auto without bridges and `sim` use stand-ins, including uncompressed I_PCM.
  The command queue completes in notify. The event worker wakes for commands,
  buffers, decoder results or coded units, with a 50 ms guard while encoding
  or waiting for buffers. A backend unable to signal may require 1 ms checks.
  See [worker counters](../runtime/bridges/encoder/README.md).

**VM visibility is per daemon.** Working Wi-Fi adds `wifip2pd` and `airplayd`
to `owner-hide-vmm` for AWDL and AirPlay discovery. xnuhost removes `audiomxd`
from this list because it must start `com.apple.audio.hapticd`. An SM-S928B
run recorded 1,104 CoreHaptics XPC timeouts without it. The host warns on
`bluetoothd` (24A446 crash loop) and `mediaplaybackd` (Buffered AirPlay PTP
clock stalls Safari). Check [camera settings](hardware-camera.md) separately.

## Display mode and scale

With `display=shm`, SurfaceFlinger and the composer own the panel. Use direct
`display=drm` only when takeover releases it to xnuhost. `none` keeps the
frame in memory. A host waiting 10 s for a helper while the switcher selected
DRM indicates mismatched configuration. Check the effective backend on both
sides before changing the image.

For each of width, height and refresh rate, the first available value wins.

1. Explicit settings according to [configuration precedence](booter-options.md#image-and-configuration).
2. The selected KMS mode for DRM. For a shared-memory session with missing
   values, wait up to 10 s for the helper and 8 s for its panel report.
   Helper takeover requests native mode first, otherwise reports active mode.
3. The largest mode on a connected built-in LVDS, eDP, DSI or DPI connector.
   Ignore virtual writeback connectors, which may offer 5120×2560.
4. `panel-fallback=WxH[@HZ]` or 1440×3120 at 120 Hz. Bench uses the fallback
   without a phone panel. A missing rate uses the fallback rate. On a
   1080×2340 panel, the S24 Ultra fallback would process 1.78× the pixels.

A 1440×3120 frame gives 480×1040 points at `scale=3` or 720×1560 at 2.
Use the same value for `/chosen display-scale`, `/product artwork-scale-factor`,
`/chosen/xnuhost` and `offline-legacy-unit-scale`. Display rotation starts at 0.
Compare the built `identity.expect` with `oneios-mg` when overriding scale.
The [guest driver](../kernel/patches/oneios-hosted/display/README.md) reads
`sheng-vsync`. Above 60 Hz the host requests fixed ticks unless overridden.
`display-ack=send` also requests the absolute vsync grid.

For 3×, [`SCALE_FIXUPS_3X`](../runtime/xnuhost/src/config.rs) supplies two
QuartzCore `preferredScale` fixes on **24A446, 24B156 and 24C69**. Without
these, virtual modes normally answer 2. `scale-fixup=0` suppresses automatic
entries. Repeat `--text-fixup FILE,OFFSET,ORIGINAL,REPLACEMENT` for explicit
entries. An unrecognized build gets no automatic scale fixups.

| Format | Hello ID | Bytes/pixel | Interpretation |
|---|---|---|---|
| `bgrx` | 1 | 4 | B,G,R,X, 8-bit encoded sRGB. Guest BGRA composition can clip Display P3 |
| `rgba16f` | 2 | 8 | Linear extended sRGB half floats, guest `RGhA`, Android `RGBA_FP16` with `SCRGB_LINEAR` |

The host stride is in bytes (5,760 for 1,440-wide BGRX). Gralloc's stride is in
pixels. `rgba16f` needs SHM for panel output and adds `oneios-display-wide=1`
unless specified. `RESOURCE_CREATE_2D` and `SET_SCANOUT_BLOB` accept custom
`0x52476841` beside the eight 8-bit formats. Stride must span whole pixels.
[Pixel conversion](../runtime/core/src/pixels.rs) linearizes 8-bit console
pixels on a wide frame and clamps extended values when converting to sRGB.
`oneios-tool kernel display-capture` reads both formats. Wide rendering also
depends on the guest Metal plug-in.

## Readiness

[The ready rule](../runtime/xnuhost/src/ready.rs) creates `session/ready` once,
from the guest's ready host call or a guest-owned frame. Resources starting at
`boot_args.Video` are the boot framebuffer. They never count, even when lit.
The main loop stops copying that framebuffer at the first guest-owned frame.

- Until ready, sample every 16th pixel in every 16th row, including direct
  frames in guest pages (17,550 samples at 1440×3120). Any R, G or B above
  16/255 counts after conversion. A lit 16×16 region always hits the grid.
- A black first frame starts `ready-content-wait` (120 s, range 0–480).
  A lit frame ends it. A main-loop tick can expire it even without another
  frame. Zero accepts the first guest-owned frame immediately. The timer
  starts only after a guest frame.
- Read the suffix of `guest ready: first frame`. A timeout or kernel call
  cannot prove visible output. An early phone session at `3233fed` dismissed
  the boot screen at +133 s on black. A separate QEMU run with `bf31eb0d`
  ignored 2,742 console flushes and reached a lit frame at +576.3 s.
  The [helper](../runtime/display/README.md#the-oneos-boot-screen-and-this-layer)
  holds its first post for readiness.

## Shared-memory presentation

The [socket protocol](../runtime/display/README.md#socket-protocol) specifies
`display.sock`, `SOCK_SEQPACKET`, `SCM_RIGHTS`, message fields and AHB options.
For 2D resources, unsupported formats, out-of-RAM scanouts or helpers lacking
direct support, xnuhost writes the frame memfd and sends `XHDF`. The 2D
backing limit is 16,384 entries. `display-direct=0` or helper `--no-direct`
selects the copy path.

For eligible BGRX/A blobs, the helper maps RAM and a four-slot table read-only
and consumes `XHDS` descriptors (up to 16,384 segments). Index RAM from
`fd_phys` with length `head + size`. Using `phys` lost the 16 KiB prefix and
read unrelated pages in 0.1.13–0.1.15. After correction, a phone copied
24–43% of rows in motion and skipped 15/99 still frames.

- `display-ack=done` holds the guest flush on the context-0 fence list until
  `XHDA` confirms snapshot capture. Disconnect, helper replacement or 100 ms
  without reply releases pending flushes. Failure bit 0 disables direct mode
  for that helper.
- `display-ack=send` (including S24 Ultra profile) may acknowledge at send
  while fewer than three earlier frames remain unconfirmed. Later helper
  confirmations measure copy latency. Guest swap retirement is a separate
  setting. `oneios-complete-on-post=0` protects two rotating surfaces.
- Separate reader and poster threads keep SurfaceFlinger buffer waits away
  from snapshots. One serial loop started reads 5.5 ms late on the phone.
  `display-post=serial` restores serial timing. The helper tracks stale
  regions per buffer because Android partial-lock copy-back lost changes
  with three buffers. `display-present=ahb` uses three write-only buffers.
  The NDK cannot simply wrap arbitrary guest pages as gralloc buffers.

## Direct DRM presentation

[Display code](../runtime/xnuhost/src/display.rs) selects a connected KMS
card, normally `/dev/dri/card0`. A Treble or fallback configuration may find
the panel on a different card. Check `display: KMS` for connector, CRTC,
resolution, refresh and buffer count. Select largest mode, then fastest,
then preferred, with room for 256 modes. If `vrefresh` is absent derive it
from clock and totals.

### Initial modeset

1. Allocate up to four dumb buffers (two required). Enable `DRM_CLIENT_CAP_UNIVERSAL_PLANES`
   and `DRM_CLIENT_CAP_ATOMIC`. Create MODE_ID with `DRM_IOCTL_MODE_CREATEPROPBLOB`.
   Set connector CRTC_ID,
   CRTC ACTIVE and MODE_ID, primary-plane FB_ID and CRTC_ID and source and
   target rectangles. Use a synchronous atomic commit allowing modeset.
2. On Qualcomm set `frame_trigger_mode=default` (0) where available so
   kickoff waits for PP_DONE. Request the target refresh even after One UI
   left the panel at 30 or 60 Hz. If the reported VRR stays lower, switching
   through an alternate same-resolution rate can force DDIC programming
   despite DRM's cached mode equality.
3. On S26 Ultra iKernel, final atomic `E2BIG` can trigger one CRTC reset,
   active-mode readback and plane-only retry, then legacy SETCRTC. Require
   verified exclusive CRTC ownership. Shared CRTC or incomplete connector
   inventory stops this recovery.

On SM8650's `E3_S6E3HAF_AMB679FN01` command panel, one SSPP at a maximum
514 MHz took 8.64 ms at 1440×3120, missing the 8.32 ms tearing-effect (TE)
interval by about 320 µs. The write pointer reached 3015/3120 and presentation
fell to 60 Hz. DSI's 7,533 µs transfer budget leaves about 800 µs per refresh.

For `has_src_split=1` and even width at least 1,024, inspect CRTC and plane
capability blobs. Use two independent physical SSPPs (720+720 here), excluding
SmartDMA slaves (`primary_smart_plane_id`) and duplicate `xin_id` values.
Normalize z-order, alpha, opaque blend, no multirect and zero rotation.
Validate with TEST_ONLY and ALLOW_MODESET. This matches Samsung/QTI
`SrcSplitConfig` and reduced `wr_ptr_irq` to `ctl_done_irq` to about 6.65 ms,
1.67 ms before the second TE.

### Commit and recovery

- The `xh-drm-flip` worker reserves `Chain.submitting` and releases the DRM
  mutex across commit ioctls. It waits on the DRM fd or sync fences and
  `drm_wake`, with no idle timer. Four buffers permit front, two in flight
  and a ready or free buffer. A newer ready frame replaces its predecessor.
- Qualcomm’s atomic commit sets `DRM_MODE_ATOMIC_ALLOW_MODESET` and
  `DRM_MODE_ATOMIC_NONBLOCK` (`0x600`) to update both planes. Prefer the CRTC `output_fence` at PP_DONE over
  `RETIRE_FENCE` at the earlier write-pointer interrupt. This path allows
  two in flight without OUT_FENCE_PTR or flip events. Other drivers can use
  OUT_FENCE_PTR or a page-flip event with one in flight.
- Retry `EBUSY` after 4 ms or an earlier completion. On permanent failure,
  step down through PAGE_FLIP with events, SETCRTC and DIRTYFB. Match the
  monotonic `user_data` sequence and ignore stale events. At 50 ms late,
  keep both buffers pinned. At 1 s without completion or on event-source
  failure, return to Android without reusing either buffer.
- Estimate presentation FPS from **confirmed completions / actual window**.
  Queued frames, successful ioctls, SETCRTC, DIRTYFB, poll errors and timeouts
  are insufficient. Driver completion cannot establish optical refresh.
  Compare commit p50/p95/max and flip interval p50/p95/p99.
- Set `Drm.closed` and wake the workers before dropping master. Stop KMS
  ioctls before hand-back. See [panel policy](hardware-power.md#s24-ultra-panel-policy-boot-35)
  for LTPO. `display.vrr` reflects the configured normal range or unknown.
  Keep SM-S928 block data read-only through AOD and wake. Only one valid
  legacy inline `client=disp, scope=normal` divider row with zero scalability
  qualifies for automatic cap clearing. Invalidate cached range on write
  and restore the saved request on close. `display-vrr=off` or
  `ONEIOS_DISPLAY_VRR=off` disables legacy writes.

### Copies and damage

`xh-drm-copy` accepts blob jobs while the GPU command lane continues. A single
mailbox retains superseded damage and retires skipped flushes. Synchronous
console, 2D or converted frames take `drm_write` and advance the generation
so an older popped BGRA job cannot overwrite a newer image.

- Large BGRX rectangles (height ≥256, at least 262,144 pixels) use four
  persistent strips, `xh-drm-copy` plus `xh-drm-cp1..3`, `SCHED_OTHER` with
  a 384 UI hint. Each writer orders write-combining stores with `dsb oshst`
  before atomic submission. Avoid single-threaded frame work.
- Treat guest damage as a hint. Hash 64×64 tiles excluding row padding across
  workers. Without parallel hashing, copy the full frame. Identical frames
  still acknowledge the flush. Each buffer accumulates missed tile damage.
  DIRTYFB copies the stale set rectangle by rectangle.
- At least 50% dirty pixels and gaps below 40 ms skip hashing for the next
  24 close frames. A gap of 40 ms ends bypass. Rebuild the baseline with one
  whole-frame copy. A synchronous write or fallback to DIRTYFB also invalidates
  the damage epoch. Check `damage:`, copy times, bytes and skipped frames.
- `display-drm-gpu-blit` can offload eligible native-resolution transfers
  without scaling. Failed blits use CPU copy. The separate experimental
  `ONEIOS_DISPLAY_SCALE=1` requests Qualcomm plane scaling for a smaller
  configured frame of identical aspect ratio (e.g. 720×1560 to 1080×2340).
  Check actual fit if the atomic test fails. This still copies pixels.
  An earlier S25 test rejected direct guest-page DMA-BUF import.
- In 0.1.40 two 17.9 MB copies and a possible vblank blocked the next
  submission by 16.8 ms median. The 120 Hz panel delivered 23–34 fps.
  Keep copy completion, flush acknowledgement and hardware retirement distinct.

### GPU lifetime rules

See [host GPU](gpu-host.md) for DRM native context capset 6, blob limits,
import coherence and fences. On S24 Ultra, split large blobs at the observed
64 MiB or 1,024-run udmabuf limits. Check `gpu: KGSL imports` for coherence. Preserve these ordering constraints.

- Route context-0 unrefs of slow-lane or slow-attached blobs behind pending
  submissions and detaches. Fast-only unrefs stay fast. Wake backboardd on
  its specific missing resource ID. Destroy contexts before releasing blobs.
  Roll back `fg_pending` and pending ring entries on failed fence submission.
- drm2kgsl 0012 requests IO-coherent cross-context and display imports.
  Destroy live KGSL queues before unbinding the VBO slice and freeing objects.
  Avoid duplicate unbinds after success. Release animation references when
  clearing constraints. Clear `oneios_low_queue` before ID reuse and close
  parked DMA-BUF fds on early blob failure.
- 0014 drops the boost on idle or step-down. 0015 adds Governor / Mid / Top
  hints 0 / 384 / 640 (`DRM2KGSL_VCPU_UCLAMP_MIN` override) and L3 power
  constraints (`0x22`, level 1 for Mid and Top). Mid targets about 63%
  (629 MHz, index 7 on S24 Ultra). Restore the saved floor on Governor,
  display-off and quiesce. Check touch pre-boost, `touch_wake`, 500 ms hold
  and the sleeping `xh-gpu-mid` watchdog.
- [Deadline policy](../runtime/xnuhost/src/gpu3d_kgsl/policy.rs) widens the
  8,333 µs budget only beyond 35 ms intervals. Bound measured Mid cost by
  hardware (2.5× on S24 Ultra). `MID_DECAY_DELAY` is 32 fast frames, then
  decay one step every four frames.

## Input and sensors

See [input hardware](hardware-input.md) and the [HID contract](../kernel/patches/oneios-hosted/hid/README.md)
for axis units, event-driver matching, sensor masks, diagnostic counters and
regression evidence. **Never grab side keys.** The return watcher must receive
Volume Up and Volume Down. Use names and capabilities because event numbers vary.

- `xh-input` requests CFS nice −5. `touch-exclusive=1` can grab only the
  native touchscreen. Check `INPUT_PROP_DIRECT` and MT axes to exclude
  `sec_touchpad`. Drop power autorepeat (2), preserving down and up.
  `EVIOCSCLOCKID` changes only the reader's fd. `MSC_TIMESTAMP` precedes
  `SYN_REPORT`. After `SYN_DROPPED` reread slots, keys and current slot,
  sending missed lifts before the current contacts.
- [Virtio input](../runtime/xnuhost/src/virtio_input.rs) batches used-ring
  writes via `push_quiet` and calls `signal_queue(0)` after the report.
  Merge only complete queued MT motion with identical codes, order and
  slot values (`ABS_MT_POSITION_X/Y`, `ABS_MT_PRESSURE`, `ABS_MT_TOUCH_MAJOR`
  and `MSC_TIMESTAMP`). Preserve first
  motion after down, keys, lifecycle edges, partially drained reports,
  pen and sensor FIFO order. See Clysmic590/OneIOS-s25plus `b927befa`,
  `58d61195` and `e5b1ccdc`. At final lift compare scan delay, buffer waits,
  merged count and the next guest frame after a still screen.
- The [brightness bridge](../runtime/bridges/brightness/README.md#the-touch-ic-follows-the-display)
  coordinates Samsung touch power with backlight and key events. Brightness
  zero alone leaves touch awake. `touch-sleep=0` keeps the controller awake
  through display-off. After forced exit One UI's HAL wakes it.
  [Firmware double-tap](hardware-input.md#firmware-double-tap-to-wake)
  forwards a supported native `KEY_WAKEUP` only while the guest screen is
  off, as a power press and release. It cannot unlock, enable firmware
  gestures or synthesize taps. `touch-wake-gesture=0` disables forwarding.
- [Pen lookup](../runtime/xnuhost/src/pen.rs) scores read-only event0–63
  candidates with `BTN_TOOL_PEN`, X/Y and pressure. Prefer tilt, stylus,
  distance and pen names. Exclude side keys and MT position devices.
  Backends can replace `set_lookup`. Rotate clockwise, then mirror if set.
  Hover distance stays nonzero (midpoint without distance). Convert tilt
  using resolution, degrees or full range, capped at ±89°. Resync after drops.
- A 480 Hz S Pen once occupied 100–160% CPU in backboardd. Send range,
  tip, eraser and button transitions immediately. For motion keep the latest
  position and peak contact pressure per 8.33 ms, using event time unless stale
  by 1 s. Ignore subpixel hover only at unchanged tilt and height. Pen has
  no `MSC_TIMESTAMP`. Check `SW_PEN_INSERT` (1 out) and screen-off keys.
  `ONEIOS_PEN_IC=1` ties pen power to touch.
- [Input scripts](../runtime/xnuhost/src/input_script.rs) share the filter
  with evdev or run alone with `--no-input`. Declare `abs` axes before boot.
  `ready` waits for DRIVER_OK. See [the example](../runtime/xnuhost/tools/input-demo.script)
  for taps, swipes, keys, raw events, waits, repeats, pen hover and strokes.
  Script timestamps measure injection time.
- [Sensor hub](../runtime/bridges/sensors) discovery queries QRTR service
  400, SUIDs and attributes (up to 1.5 s per answer). Close discovery sockets
  before streaming. Without a hub, `auto` can fall back to rear light. Forced
  `ssc` omits rear fallback. The S24 Ultra rear sensor reported zero lux.
  A hub light feeds `Bright::als_feed`. Check `sensors-light` selection.
  Pause on display-off and stop streams first on close.
- Motion requires an accelerometer, free slot and no AppleSPU in the
  collection. Rate-limit each callback to `sensors-hz` despite SSC streams
  reaching 236 Hz. Magnetic sampling caps at 25 Hz. Drop motion above 60
  queued events. Compare sample, frame, drop, light and pause counts over
  the same 60 s interval.

Host tests cover transport, configuration, snapshots, KMS queues, touch resync,
pen and rate limiting. Verify panel timing, wake gestures, sensor delivery and
safe return on the actual profile before claiming hardware support.
