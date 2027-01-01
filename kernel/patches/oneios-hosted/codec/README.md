# Hosted VideoToolbox encoder and decoder

[Host bridge](../../../../runtime/bridges/encoder/README.md) · [Video hardware](../../../../docs/hardware-video.md) · [Kernel build](../../../README.md)

Publishing `AppleVideoToolboxParavirtualizationDriver` enables the paravirtualized
VideoToolbox codecs in iOS 27. On 24A446, CMPhoto asks
`VTSelectAndCreateVideoEncoderInstance` for hardware HEVC. The guest reports
`UsingHardwareAcceleratedVideoEncoder` and sends HEIC tiles through this service.
An AVE2 client would require Apple's firmware ABI. A software codec bundle would
fail the hardware selection check.

## Archive and service

The [archive generator](../../../../tools/oneios-tool/crates/oneios-kernel/src/build_oneios_codec.rs)
stages [UniXNU-droidvm at f9121cd](https://github.com/Droid-VM/UniXNU-droidvm/tree/f9121cdc629d64cbd148980cdeef1f069c7f0068/package)
without modifying the checkout. `oneios-tool kernel gen codec` runs after audio
between kernel passes. Each replacement must match its source anchor exactly once.

| Source | Responsibility |
| --- | --- |
| [OneiOSCodec.c](OneiOSCodec.c) | `oneios_codec_start` calls `droidvm_media_start` and `droidvm_vt_paravirt_attach` and starts reporting. |
| [DroidVMVirtioMedia.c staging](../../../../tools/oneios-tool/crates/oneios-kernel/src/staged/codec_transport.rs) | Stateful V4L2 over virtio-mmio at `/arm-io/virtio-media-0`, `media-host-pool` and event interrupts |
| DroidVMVTHost.cpp [encode](../../../../tools/oneios-tool/crates/oneios-kernel/src/staged/codec.rs) and [decode](../../../../tools/oneios-tool/crates/oneios-kernel/src/staged/codec_decode.rs) | Guest-kernel sessions, IOSurface lookup, frame copies, codec headers, sample buffers and tile messages |
| [DroidVMVTParavirt.cpp staging](../../../../tools/oneios-tool/crates/oneios-kernel/src/staged/codec_paravirt.rs) | Service registration, user client, IODataQueue and sandbox grant |

Reuse the first pass's Mach compile record for C (`DROIDVM_DEVICE_DYNAMIC=1`
on the transport) and IOKit record for C++. The generator promotes
`__GLOBAL__sub_I_DroidVMVTParavirt.cpp` for late module load and rejects leftover
`__mod_init_func` in either C++ object. It checks entry points, session and media
symbols in the four-object `build/oneios-codec/liboneioscodec.a` and records source
digests in `objects.json`. `ONEIOS_CODEC_RECORDS` and `ONEIOS_CODEC_OUT` redirect
records and output when checking a finished build.

Before service registration the driver sets `NativeSandboxGrantProcess` to
`com.apple.WebKit*,videocodecd`. [0033](../0033-gpu-grant-decides.patch) checks the
service at both gates. The prefix covers WebKit's 32-character process names.
Other processes retain normal sandbox checks. A working `videocodecd` decoder can
coexist with a denied WebKit GPU open. Check for `failed MACF` on
`AppleVideoToolboxParavirtualizationUserClient` if Safari still decodes in software.

## Session options

The [runtime configuration](../../../../runtime/xnuhost/src/config.rs) takes explicit
`encoder` settings before image and device defaults. The base value is `off`.
[Device profiles](../../../../runtime/bridges/hw/host_device.rs) including the S24
Ultra select `auto`. Check the effective profile before diagnosing a missing codec.

| Setting | Effect |
| --- | --- |
| `encoder=auto` | Use the Android MediaCodec helper with session bridges. Without bridges the stand-in emits uncompressed I_PCM pictures. |
| `encoder=sim` | Force the stand-in. This tests transport only. |
| `decoder=auto` | Share the encoder device. `decoder-codecs` selects the subset of `h264,hevc,vp9,av1`. `decoder=off` leaves decoding to iOS. |
| `encoder-10bit=main10` | Prefer Main10 when available. `8bit` accepts P010 and converts it. `nv12` removes P010 from enumeration. |
| `encoder-warmup=0` | Skip the default helper warm-up. |
| `oneios-codec=0`, `droidvm-media=0` | Kernel arguments that stop archive startup or disable transport respectively |
| `droidvm-vt-paravirt=1` | Publish the service. xnuhost adds this when the device exists unless already specified. Without it, classes register at stage 1. |
| `oneios-codec-report=0` | Disable guest reports. |
| `oneios-codec-irq=0` | Restore guest event polling for an interrupt regression. |

## Pool and session limits

The [loader](../../../../runtime/xnuhost/src/session/board.rs) reserves 48 MiB when
the encoder is enabled. [virtio-media](../../../../runtime/bridges/encoder/media_device.rs)
shares it across four encoder and decoder sessions with first-fit allocation.
A fifth OPEN fails until another session closes. Available space and layout decide
which resolutions fit.

- Encode uses up to four NV12 or P010 OUTPUT pictures and up to eight coded
  CAPTURE buffers (`width × height / 2 + 64 KiB` each). At least one coded
  buffer must fit. Tile sessions allocate for the coded tile, independent of
  the full image.
- Decode accepts dimensions from 96 to 4096, at most 4096×2304 pixels.
  Compressed OUTPUT buffers span 1–4 MiB. At least two input and two decoded
  CAPTURE buffers must fit. Simultaneous large streams can exhaust the pool.
- Encoder MediaCodec opens on the first OUTPUT `QBUF` after both queues stream.
  This includes bitrate, mode, frame rate and GOP controls received after
  `STREAMON`. Property-only sessions never open the backend. A refused session
  fails later pictures without retrying the same open. Decoder opens at OUTPUT
  `STREAMON`.

## Frame and tile messages

The 24A446 protocol uses version 6. A frame session uses `encs`, `+enc`, `esta`,
`efrm`, `Eemt` and `ecfr`. `efrm` returns `,err ,inf`. The JPEG capability query
`jcap` returns −12908 so iOS retains its own JPEG handling.

| Tile message | Fields | Response |
| --- | --- | --- |
| `ests` start | `,twh` (`=32s` width and height), `,esp` properties | `,err` |
| `TEsa` to guest | `,twh` and `,pba` pixel attributes requesting 420v | `,err` without waiting |
| `epti` prepare | `,ept` | `,err` |
| `etil` encode | `,til` signed 64-bit ID, `,tio` (`=32p` origin), `,tia` size, `,tip` options, `,uui` UUID and IOSurface | `,err ,efl` with 1 for asynchronous |
| `TEcd` to guest | `,cod ,wdt ,hgt ,ext` as for `Efds` | `,err` and `=fds` |
| `TEem` to guest | `,til ,err ,efl ,sbf ,uui` as for `Eemt` with tile ID replacing frame ID, pieces flagged `0x10` | `,err` |
| `ecti` complete | None | `,err` after every tile is handed over or dropped |

The optional `TEsr` requirements (`,cba ,ter`) are absent. `etil` looks up the
surface through IOCoreSurfaceRoot and queues the specified area without timestamps.
Each tile is a keyframe. Send `TEcd` on parameter-set changes and `TEem` per tile.
`ecti` drains like `ecfr`, dropping outstanding tiles after two seconds.

### Pixel and stream correctness

- Open a tile's guest device at its first picture. Frame sessions configure at
  `esta` and reconfigure for a 10-bit first frame. Keep this separate from the
  host backend's deferred open.
- [`oneios_yuv_copy_area` and `oneios_nv12_copy_area`](OneiOSCodecPicture.h) copy 420v and 420f to NV12, x420 and
  xf20 to P010 (the top ten bits of a 16-bit sample). If P010 is unavailable,
  take the high byte. For an 8-bit input on a P010 session, multiply by 257 and
  clear the low six bits. Capture's x422 is 4:2:2 and unsupported here.
- Pad HEVC to at least 96×96 by duplicating the last column and row. Android's
  API 36 codec store can require further alignment or a larger minimum.
  `oneios_hevc_sps_crop` restores tile size through the SPS conformance window.
  Compare the original SPS before cropping to avoid redundant `TEcd`.
- Remove emulation prevention bytes before copying the twelve profile, tier and
  level bytes into hvcC. Copying the escaped stream inserted `03` in flags and
  missed `general_level_idc`, producing level zero.

## Decode

`decs` enumerates device OUTPUT formats once with `VIDIOC_ENUM_FMT` and falls
back to upstream H.264 and HEVC if querying fails. The encoder-only device
advertises no decoders. `dcap` takes `,ver` 6 and `,cod` and returns `,cda` or
−12906 for an unsupported codec.

| Entry | V4L2 | Advertised profiles | Level |
| --- | --- | --- | --- |
| `avc1` | H264 | 66, 77, 100 | 51 |
| `hvc1` | HEVC | 1, 2 | 153 |
| `vp09` | VP90 | 0 | 51 |
| `av01` | AV01 | 0 | 13 (5.1) |

`VTSupportedProfiles` lists profile numbers. `VTPerProfileSupport` keys them as
strings and records `VTIsHardwareAccelerated`, `VTMaxDecodeLevel` and
`VTMaxPlaybackLevel`. A reported capability does not prove WebCore chose the codec.
VP9 also depends on `VTIsVP9DecodeEnabledForCurrentProcess`.

- `dsta` requires VP9 profile 0 with an 8-bit 4:2:0 `vpcC` or AV1 Main 8-bit
  4:2:0 `av1C` for those formats. A rejected format (−12910) can fall back to
  software. Both send samples without NAL length prefixes. AV1 prefixes the first
  frame with configOBUs.
- `dcan` reads `,fds`. A supported update of the same codec and dimensions returns
  `,can` 1 and sends new parameters before the next frame. Otherwise zero requests
  a new session. `SOURCE_CHANGE` during CAPTURE uses `G_FMT` if mapped buffers fit.
- Cache up to 16 IOSurface kernel mappings by ID and base for the session.
  Map additional surfaces for one picture. Call `complete()` immediately after
  mapping so freeing a surface does not wait for teardown.
- Count decoded and dropped frames per codec at `Demt`. The `dfrm` to `Demt`
  average and maximum include codec reordering.

## Interrupt and locking contract

The media device advertises a level SPI through `droidvm,intid` with fallbacks
to `interrupts` or `gic-spi`. `armcpu_spi_attach` installs the handler. It
acknowledges status at offsets 0x60 and 0x64, counts and wakes the event worker
without taking a mutex or calling the sink.

1. Keep `NO_INTERRUPT` on the command queue because xnuhost answers in the notify.
   Clear it for events. The [virtio transport](../../../../runtime/core/src/virtio.rs)
   honors the flag on queues the device marks in `quiet_queues`. Older guests
   suppress both interrupts. Older hosts may interrupt on every command.
2. Arm the worker wait before checking `media_pending` so an early interrupt cannot
   disappear. Reap all devices on wake. Copy events and return buffers under the
   device lock, then release it before entering the session table and session
   locks. Commands must never reap events under that lock.
3. Use [guard timeouts](OneiOSCodecWait.h) of 25 ms while streaming and 1 s idle.
   A missing SPI, exhausted ArmCpu slots or `oneios-codec-irq=0` selects 1 ms
   streaming and 50 ms idle polling. An unnecessary interrupt once cost 140–290 µs
   in trapped ArmCpu registers.
4. The host worker wakes on commands, kicks, decoded pictures and coded units.
   Its guard is 50 ms with an encoder open or an event awaiting a buffer.
   A backend unable to wake it can trigger 1 ms checks for two seconds.
   MediaCodec should show `1 ms looks 0`.

## Diagnose a session

Start with existing logs. [Phone log collection](../../../../docs/booter.md)
requires separate device authorization. Distinguish transport registration, guest
requests, completed pictures and application output.

| Evidence | Interpretation |
| --- | --- |
| `ONEIOS CODEC` stage 2, device up and formats listed | Registration succeeded. The startup query opens and closes a session without encoding a picture. |
| `counters` and `session` | Every 30 seconds of changed activity, inspect refused and unknown messages, last type (`droidvm_vthost_last_unknown`), session sizes, surface lookups, frames in/out, errors and timeouts. |
| `pictures` and host `encoder` counts | Compare `oneios_codec_pictures` (8-bit, P010 and 10-bit-as-8-bit copies) with host Main10, 8-bit and refused opens. Host totals cover 60 seconds. Each open encoder also reports at 10 seconds and close. |
| `transport` | Expect interrupt wakes, few timer wakes with events, and zero commands waited. A busy polling stream can wake 30,000 times per 30 seconds. Rising timer completions suggest missed interrupts. |
| `decoded` | Check `decs`, `dcap`, `+dec`, `dsta`, `dfrm`, `dfin` and `dcan` from the actual client. Compare guest and host frame totals, drops and latency. For 30 fps aim below 33 ms host decode time. |
| iOS health and checks | Verify `encode-fail` and `heic` counts, widget loading and absence of `StartTileSession failed`. Confirm actual frames reach the application. |

[The reporter](OneiOSCodec.c#L89-L108) takes interval deltas from
`oneios_decode_frames`, `oneios_decode_dropped` and `oneios_decode_us_sum`.
Use the count of timed frames for the mean.

For a video regression, compare equal playback and brightness. Check `oneios-perf`
timer and ArmCpu costs, `oneios-cpu` for WebKit, Safari, kernel_task,
videocodecd and mediaplaybackd, and `thermal`. If interrupt delivery stalls,
compare the polling fallback on an authorized test and remove the override afterward.

### Guest failure stages

| Stage | Check |
| --- | --- |
| 10–12 | QUERYBUF, MMAP and mapping |
| 20 | Message length |
| 40–42, 97 | IOSurface lookup |
| 57–58 | Decoder geometry or insufficient mapped buffers |
| 80–81 | Format description |
| 84–86 | Picture copy, QBUF or unexpected coded frame |
| 90–96 | OPEN, S_FMT, REQBUFS and STREAMON in queue order |
| 98 | Full 64-entry frame queue |
| 100 | Missing tile parameters or oversized tile |
| 101 | Unsupported tile surface format. Decode the value as a FourCC. |
| 102 | SPS crop failed, preventing format description and tile delivery |

For slow opens, distinguish helper timeout from a rejected format. The
[helper backend](../../../../runtime/bridges/encoder/backend_helper.rs) allows
2,500 ms for OPEN and 1,000 ms for HELLO and writes. Two hung helpers stop
further starts in that session. Check binder startup, warm-up, advertised sizes,
alignment and Main10 availability before interpreting a refusal.

## Validation and regression evidence

From the repository root, run these host checks for a codec change.

```sh
kernel/tests/host.sh
(cd tools/oneios-tool && cargo test -p oneios-kernel --test golden)
(cd runtime && cargo test -p xh-core)
(cd runtime && cargo test -p oneencoder --test interrupt)
```

The [picture tests](tests/test_picture.c) cover boundaries, sample conversions,
SPS windows and sublayers. [Crop tests](tests/crop.sh) checked 96×96 to 84×84 and
128×96 to 120×90 with libx265 and, on Mac, VideoToolbox. [Wait tests](tests/test_wait.c)
cover both modes. The [interrupt test](../../../../runtime/bridges/encoder/tests/interrupt.rs)
checks quiet commands, SOURCE_CHANGE, acknowledgment and older guests. Verify
kernel wait primitives, ArmCpu dispatch, vendor codec behavior and thermals separately
on hardware.

| Evidence | Finding |
| --- | --- |
| [24A446 before tile support](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/kernel/patches/oneios-hosted/codec/README.md#L75-L107) | Unsupported `ests` returned −12900. About three sessions per second produced zero frames and 116 chronod HEIC failures. |
| [November 22–23 phone sessions](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/kernel/patches/oneios-hosted/codec/README.md#L419-L473) | Tile dispatch reduced 116 failures to zero with widgets rendering, but no tile reached the encoder in that boot. A later run produced six stage-101 `xf20` failures (`2019963440`) and six 96×96 refusals after helper hangs. The size worked independently. |
| [Safari playback](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/kernel/patches/oneios-hosted/codec/README.md#L354-L382) | WebKit GPU access failed even though videocodecd decoded 144 frames. WebContent reached 120% CPU, WebKit GPU 102% and MobileSafari 97% during software playback. |
| [Interrupt build](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/kernel/patches/oneios-hosted/codec/README.md#L277-L302) | Hosted 24A446 audit passed 2,711 bindings with 93 stub functions, nine unpaired data and 666 good adapters. [Decoder](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/kernel/patches/oneios-hosted/codec/README.md#L605-L629) and [10-bit](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/kernel/patches/oneios-hosted/codec/README.md#L515-L542) checks were also host evidence. |
| [S25 Ultra zm152 and zm154](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/runtime/bridges/encoder/README.md#L769-L779) | A 1080p HEVC movie measured 10.7 Mbit/s versus 123 previously. Three consecutive zoom recordings then delivered 9.9–10.3 Mbit/s in their first 10 seconds with no uncoded frames. |

Movie recording, HEIC tile encoding, Main10 and hardware VP9 or AV1 playback need
separate evidence for each device and build.
