# Native scanout protocol

<a id="the-scanout-link-gpu-host-frames-to-xnuhosts-panel-with-no-copy"></a>

[GPU host](src/scanout.rs) (GPL-3.0-or-later) · [Panel receiver](../xnuhost/src/ikernel_host/scanout_link.rs) (MIT) · [Frame timing](../../docs/gpu-native.md)

<a id="what-it-replaces"></a>
## Direct scanout and relay paths

iDroid sends `AHardwareBuffer` images to an Android app and SurfaceFlinger. In takeover,
`xnuhost --mode ikernel` owns DRM. `ikernel-gpuhost` passes gralloc dma-bufs and fences
directly to it. Each buffer needs one KMS import per connection and no CPU pixel copy.
Implement the receiver from this contract. Keep GPL GPU host code out of xnuhost.

### Automatic profile startup

Before stopping Android, the [switch](../scripts/oneios_switch.sh) checks
[known incompatible devices](../../docs/gpu-paths.md#automatic-profile-graphics).
For other automatic profiles it runs `ikernel-gpuhost --check-metal` without a socket
or scanout. Require exit 0 and `gpu-host: hardware Metal ready`. Known refusals and
specific missing Vulkan requirements start with `PREFLIGHT REFUSED: ONEIOS_GPU_UNSUPPORTED`.
The switch selects the reason before OneOS's 400-character limit. Missing libraries,
timeouts and generic creation errors stop startup with their own diagnostics.

Automatic profiles require `ikernel-gpu-host=auto` and the bundled binary during
[configuration](../xnuhost/src/config.rs). Supported NativeMetal sessions use
[direct KGSL](../xnuhost/src/ikernel_host/run.rs) without starting this process or
waiting for its readiness markers.

For Reims with `ONEIOS_REQUIRE_METAL=1` the supervisor waits for
`gpu-host: hardware Metal ready on @oneios-ikernel-gpu` before starting iKernel.
This precedes `listening` and requires the scanout window, Reims hardware
confirmation API, hardware Vulkan and device handshake. Match the host and library.
Other Reims sessions use `listening`. These checks have host coverage. Verify
[the first visible frame and recovery](../../docs/gpu.md#automatic-profile-graphics) separately.

### Reims and guest connections

The following guest operations use a separate link. OneiOS leaves [Reims 3b899cbd](https://github.com/steelbrain/reims-vgpu/commit/3b899cbdf39314775630789ea9969b660c89e82a)'s
optional `scanout_written` dirty callback unset.

- Validate type, size and context of **all** lifecycle records before posting a batch.
  `RGFX_CMD_BUFFER_CREATE` takes 48 bytes. Zero means standalone. Rejection blocks the
  next synchronous pipeline creation while the guest flushes. The [wire test](tests/wire.rs)
  compares sizes against the [Reims gate](https://github.com/steelbrain/reims-vgpu/blob/3b899cbdf39314775630789ea9969b660c89e82a/guest/kext/src/RgfxSubmitGate.hpp).
- On guest exit the [disconnect watcher](https://github.com/tiann/iDroid/pull/1829)
  wakes completion and shared-event waits. Watcher or epoll registration failure restores
  peer checks every 200 ms or at the earlier guest deadline. Finish pending device
  imports before reclaiming blocks.
- On a texture size cache miss, try the [direct query](https://github.com/tiann/iDroid/pull/2124).
  Missing symbols, API errors or malformed results use control ring 0.

The host supplies a matching `RvgMemoryRangeFile` for the IOSurface range when it
can seal the memfd against resizing. Reims duplicates the descriptor. Retired
ranges stay eligible for hole punching. The address-only fallback keeps the same
wire version.

The optional `rvg_android_reclaim_unused() -> uint32_t` export runs on the Android
memory pressure worker. Bit 0 reports an idle pool trim request and bit 1 a
successful jemalloc purge. Older libraries omit the export and keep the bionic
purge. No guest wire change is required. Region blocks use the tightest free span
that satisfies their alignment and retain both unused fragments.

<a id="the-buffers"></a>
## Buffer layout and modifiers

Use the first fd of each native handle. Reims presents through a [direct window](src/scanout_window.rs)
or an SDR `AImageReader` ring. `--scanout-images N` accepts 2–8, default 4.
The direct window advertises four minimum undequeued buffers and can negotiate five
or six images with Vulkan. Outstanding frames cannot exceed the ring.

| Field | Contract |
| --- | --- |
| Dimensions | Allocated mode, normally rotated guest size. `--scanout-mode WxH` overrides it. One layer, positive dimensions, stride at least width. |
| Format | RGBA8 → `DRM_FORMAT_ABGR8888` (`AB24`, prefer opaque `XB24` on the primary plane), RGBX8 → `DRM_FORMAT_XBGR8888` (`XB24`), negotiated RGB10A2 → `DRM_FORMAT_ABGR2101010` (`AB30`). |
| Pitch and offset | Actual gralloc stride in pixels × 4 bytes. First pixel offset is 0 on Qualcomm. Keep visible `SRC_W` even when importing a pitch-padded framebuffer on Exynos. |
| Modifier | `DRM_FORMAT_MOD_LINEAR` (0) or confirmed layout. Test non-linear imports with KMS. |

For 8-bit RGBA without CPU access a Qualcomm compression request sets
`GRALLOC_USAGE_PRIVATE_ALLOC_UBWC` (bit 28). Only the private handle confirms
`DRM_FORMAT_MOD_QCOM_COMPRESSED` (`0x0500000000000001`). A linear handle wins over
a request. Refused or unverifiable UBWC retries linear with `CPU_READ_RARELY`
without mapping pixels. Elsewhere use `GraphicBufferMapper::getPixelFormatModifier`
when available, then linear. See [linear fallback](#xnuhost-to-gpu-host).

A negotiated AB30 ring carries SDR and tagged HDR. The direct window rejects
Android PQ, HLG and extended-range dataspaces. [HDR](../../docs/hdr.md) uses a
per-frame transfer supplied by the renderer.

## One-shot screen snapshot

Use `oneios-tool phone screenshot --out PATH`. On Android direct scanout, a root
connection (`SO_PEERCRED`) to the abstract Unix **stream** `oneios-screen-snapshot`
requests one awake, upright SDR frame. A [worker](src/snapshot.rs) reads the
compositor output after color processing and before panel calibration, tint and
brightness. It closes after one result or without a header on failure. Socket write
timeout is five seconds.

The 24-byte header contains `OSSP` and five little-endian `u32` values in order.
Width and height are each at most 8192, format is 2 (BGRA8), transfer is 0
(full-range sRGB) and payload length is at most 64 MiB. Rows run top to bottom
with four bytes per pixel and no padding. The CLI saves an opaque sRGB PNG.

<a id="the-socket"></a>
## Socket type and descriptor transfer

Use `AF_UNIX`, `SOCK_SEQPACKET`, one 64-byte message and at most one `SCM_RIGHTS` fd
per packet. xnuhost accepts one GPU host and immediately closes extra connections.
`--scanout SOCKET` takes a filesystem path, an abstract address (default
`@oneios-scanout`) or `fd:N`, a connected socketpair end inherited across `exec`.
The last needs no listener and cannot reconnect.

Either peer can close. The GPU host reclaims outstanding frames and retries on a
subsequent present at most once per 500 ms. xnuhost removes imported framebuffers
once offscreen and closes their dma-bufs. Reset registration and HDR validation
on every connection.

<a id="the-packet"></a>
## Packet layout

Version 1 uses packed little-endian fields. Zero unused fields and ignore them on
receipt. Close the link and received descriptors on wrong size, version, message
kind, ordering or fd count.

| Offset | Size | Field | Meaning |
|---|---|---|---|
| 0 | 4 | `magic` | the message kind (below) |
| 4 | 4 | `version` | `1` |
| 8 | 8 | `buffer` | the buffer's id (gralloc's 64-bit buffer id), unique for the life of the GPU host |
| 16 | 4 | `seq` | the frame's sequence number (1, 2, 3, ... per GPU host, skipping 0) |
| 20 | 4 | `flags` | as the message kind says |
| 24 | 4 | `width` | pixels |
| 28 | 4 | `height` | pixels |
| 32 | 4 | `stride` | bytes per row |
| 36 | 4 | `offset` | bytes |
| 40 | 4 | `fourcc` | DRM format |
| 44 | 4 | `refresh_mhz` | the refresh the GPU host paces to, in millihertz (120000), 0 unknown |
| 48 | 8 | `modifier` | DRM format modifier |
| 56 | 8 | `time_ns` | `CLOCK_MONOTONIC` nanoseconds, as the message kind says, 0 unknown |

## GPU host to xnuhost

### `HELLO`: `magic = 0x4c48534f` ("OSHL")

First packet only. Send `width`, `height`, `fourcc` and `refresh_mhz`. No fd.
[HELLO](src/scanout.rs) always advertises AB24 (`DRM_FORMAT_ABGR8888`).
Use `BUFFER.fourcc` for the actual layout.

### `BUFFER`: `magic = 0x4642534f` ("OSBF")

Before the first `FRAME` for each id send `buffer`, dimensions, `stride`, `offset`,
`fourcc` and `modifier` with one owned dma-buf duplicate. Ordinarily `flags=0`.

1. Import with `DRM_IOCTL_PRIME_FD_TO_HANDLE` and `DRM_IOCTL_MODE_ADDFB2`.
   Set `handles[0]`, `pitches[0]=stride`, `offsets[0]=offset` and fourcc. For
   non-linear layouts add `DRM_MODE_FB_MODIFIERS` and `modifier[0]`.
2. Cache by id. Log failed imports once per id and release their frames without flipping.

**HDR preflight** precedes registration when `READY` advertises transfers. Send
a disposable AB30 `BUFFER` with nonzero id and `flags=2`. Import, run atomic
`TEST_ONLY` for SDR and candidate transfers, destroy and reply `READY` with the
id and passing bits. Wait at most 250 ms. No ring entry or `RELEASED` results.
A retained swapchain may retest the first real AB30 buffer on reconnect.
HDR requires an AB30 buffer and a transfer that passed [the KMS test](../xnuhost/src/ikernel_host/scanout_link.rs).
An advertised transfer alone is insufficient.

### `FRAME`: `magic = 0x5246534f` ("OSFR")

Send `buffer`, nonzero `seq` and compositor SwapEnd `time_ns`. Bit 0
(`ACQUIRE_FENCE`) requires one sync_file. Otherwise the frame is ready.
Bits 1 and 2 are mutually exclusive full-range BT.2020 RGB PQ and HLG.
Neither means SDR. Reject other bits. Release unqualified HDR without display.

Commit primary `FB_ID`, plane `IN_FENCE_FD` (or −1), the output fence request and
any connector color change atomically. Let KMS wait on the GPU. Close the
acquire fd after success. On `EBUSY` keep the pending frame, transfer and fence.
A newer frame can replace it. Any other HDR commit failure withdraws that
transfer via `READY`.

### `FORGET`: `magic = 0x4746534f` ("OSFG")

Retire `buffer` permanently on this connection, without an fd. Destroy the
framebuffer and close its dma-buf only once pending and displayed uses finish.

## xnuhost to GPU host

### `READY`: `magic = 0x4452534f` ("OSRD")

Reply to `HELLO` and report changes with panel `refresh_mhz` and no fd.

| Bit | Action |
| --- | --- |
| 0, `SHOWING` | Send frames only while set. Otherwise immediately return images to the queue and count drops (One UI, screen off or modeset). |
| 1, 2 | Advertise PQ and HLG, narrowed by AB30 preflight. Legacy peers leave both clear for SDR. |
| 3, `REQUIRE_LINEAR` | On unsupported non-linear KMS import, request linear buffers. The direct window recreates slots once and forgets old ids. |

### `RELEASED`: `magic = 0x4c52534f` ("OSRL")

Return each `seq` and `buffer` exactly once on a live link. Bit 0 (`RELEASE_FENCE`)
requires one sync_file. Pass it to the GPU queue before reuse. `time_ns` records
the original successful software commit, zero for a skipped frame.

| Case | Fence returned |
| --- | --- |
| Replaced frame, standard DRM | Replacing commit's `OUT_FENCE_PTR` or no fd after completed flip. |
| Replaced frame, Qualcomm SDE self-release | Previous frame's own `output_fence` when available. Keep the new fence for busy retries and blanking. |
| Skipped, failed or blanked before commit | Frame's own acquire fence if present. |
| Last displayed frame on blank or stop | Restoration fence when available. |

<a id="order-and-ownership-in-short"></a>
## Link lifecycle and descriptor ownership

`HELLO` → `READY(SHOWING)` → optional HDR test → `BUFFER` → `FRAME`.
The replacing commit releases the previous frame. A four-image ring can hold
one displayed, one queued, one drawing and one free. Before return send
`READY` without `SHOWING`, restore the framebuffer and release all holds.
Resume with a fresh `SHOWING` indication. The recipient owns each received fd
until it closes or transfers it.

<a id="the-gpu-hosts-switches-for-it"></a>
## GPU host arguments and frame timing

[The host argument parser](src/main.rs) accepts the following scanout options.

```text
ikernel-gpuhost [-v] --scanout SOCKET [--mode WxH] [--scanout-mode WxH]
                [--scanout-turn 0|90|270] [--scanout-images N]
                [--scanout-modifier HEX] GPU-SOCKET
```

`--mode` sets the guest display. `--scanout-turn` rotates clockwise. With no
`--scanout-mode`, 90° and 270° exchange width and height. See the [Fold5 measurement](../../docs/foldables.md).
Independent scanout size avoids physical pipe
scaling on macOS. `--display RELAY` selects the mutually exclusive iDroid app link.

[Scanout counters](src/scanout.rs) report on the first successful send
after at least one second of activity. Interpret the two parts separately.

- `the scanout: N frames to the panel in T s` counts frames sent to xnuhost.
  The parentheses give presents asked, released, dropped, waits for release
  and frames still held.
- `commits:` uses `RELEASED.time_ns` while `SHOWING`. A zero timestamp
  increments `unshown`. Increasing timestamps supply intervals, elapsed ns,
  counts above 12.5 and 20 ms and the longest gap rounded up to µs. Carry
  the last timestamp across reports and reset it on a `SHOWING` transition.

In `the scanout: KMS us 1000000 +8333,8334`, monotonic commit times
are 1000000, 1008333 and 1016667 µs. A single timestamp has no suffix. Keep gaps
between batches. Flush after one second of commits, 128 stamps, a backward
timestamp, a panel transition or disconnect. Allow a replacement frame and another batch after the
sample. Idle can leave a partial batch pending. Use embedded times, separate
from log delivery, GPU completion and optical latency.

[Verify the wire](../../docs/port-handoff/gpu-patches.md#replay-and-verify)
against the exact patched Reims headers. The test also checks the optional
present-wait offset, no-generation flag, event id, value, timeout and flags.

### Optional surface retirement

On the [guest link](src/gpulink.rs), `SURFACE_RAM` returns size in `out[0]` and
may set polling bit 0 of `out[1]`. Otherwise `SURFACE_GONE` stays synchronous.

- `SURFACE_POLL` (18) takes up to 16 IOSurface ids after final release.
  Bit *i* of `out[0]` requires no host block for input *i*, including blocks
  under creation, release or quarantine.
- `SURFACE_CLIENT_GONE` (19) echoes one issued client id in `out[0]` after
  disconnect and context cleanup, zero while live.

Never reuse pages on failed or malformed queries.
