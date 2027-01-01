# Host video codecs

[VideoToolbox and CMPhoto](../../../docs/hardware-video.md) use `oneencoder` for
H.264/HEVC encode and H.264/HEVC/VP9/AV1 decode. xnuhost links the device
statically. Only the Android executables `bin/oneios-encoder` and `bin/encctl`
link `libmediandk`. Both Samsung and Treble use the same backend.
[PR #291](https://github.com/akshaynexus/OneiOS/pull/291) records the original
device results.

<a id="switches-2026-11-23-docsswitchesmd"></a>

## Configure a session

Check `oneios-tool phone conf show`, the [device profile](../hw/host_device.rs)
and the [xnuhost parser](../../xnuhost/src/config.rs). For an authorized
hosted override, stop iOS, record the previous setting and use
`oneios-tool phone conf set encoder=auto`. Restore the previous value after
testing or run `oneios-tool phone conf unset encoder` if it was absent.
Configuration changes require no image, kernel or manifest update.

| Setting | Behavior |
|---|---|
| `encoder=off` | Base hosted default. Omits the media pool, device and decoder. |
| `encoder=auto` | Selected on the S24 Ultra, S25, S25+, S25 Ultra, S26 and S26 Ultra profiles. Hosted phone sessions require `bin/oneios-encoder` (0755) and a device slot. With bridges disabled the host uses the stand-in. |
| `encoder=sim` | Use the stand-in even on Android. A successful open then says nothing about MediaCodec. |
| `encoder-10bit=main10` | Prefer Main10 for P010 HEVC. `8bit` accepts P010 and codes the high bytes. `nv12` removes P010 from hosted enumeration and rejects it at S_FMT. |
| `encoder-warmup=1` | Prepare the helper on the first hosted virtio OPEN and warm HEVC on a separate thread. `0` delays startup and skips warm-up. Binder threads still start. |
| `decoder=auto` | Advertise the allowed `decoder-codecs=h264,hevc,vp9,av1`. `off` disables decode. |
| `decoder-av1-seq=1` | [S25 Ultra only by default](../../../docs/hardware-video.md#galaxy-s25-ultra-av1-playback), both engines. An explicit override wins. |

**iKernel** starts `codec.sock` separately when the runtime bin and socket
paths are set. Hosted `encoder=off` does not disable that server.
`encoder=sim` or `ONEIOS_IKERNEL_CODEC_SIM=1` selects the stand-in.

## Hosted V4L2 device

[Board setup](../../xnuhost/src/session/board.rs) reserves 48 MiB after the
GPU pool within the hosted kernel's 64 MiB mapping limit. xnuhost publishes
`/arm-io/virtio-media-0` with `media-host-pool` and adds
`droidvm-vt-paravirt=1`. [Wire types](proto.rs) match
`DroidVMVirtioMedia.c` and `DroidVMVTHost.cpp`. The [guest codec](../../../kernel/patches/oneios-hosted/codec/README.md)
uses OPEN/CLOSE/IOCTL/MMAP on commandq and DQBUF/EVENT on eventq.

[The device](media_device.rs) shares four sessions and a first-fit allocator
between directions. A full device can cause guest `stage 1 failed: 12`.
MMAP returns an offset from the pool base. A guest adding that base to an
absolute GPA fails at step 11. Process CLOSE even without a reply buffer,
terminate ENUM_FMT with EINVAL and drop an oversized unit once so it cannot
block the output ring.

| Queue | Encode | Decode |
|---|---|---|
| OUTPUT (up to four) | Packed NV12 or P010. P010 uses `2W` bytes per line and `3WH` bytes per picture. | H264, HEVC, VP90 or AV01. Sides 96–4096, area ≤4096×2304. Coded buffers 1–4 MiB. |
| CAPTURE | HEVC or AVC Annex B, typically `W×H/2 + 64 KiB` each. Allocate as many as fit from one to eight. | NV12 at decoder stride. SOURCE_CHANGE precedes G_FMT, G_CTRL (minimum two) and REQBUFS (normally four). |

Four 3840×2160 NV12 buffers alone consume 49,766,400 bytes. The 48 MiB pool
leaves just 565,248 bytes, insufficient for one 4,212,736-byte coded buffer.
Check negotiated counts, ENOMEM and guest −12904 before assuming 4K support.
The [earlier 56 MiB configuration](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/runtime/bridges/encoder/README.md#L632-L661)
and a 4K-capable decoder do not establish 4K recording on this branch.

### Controls and interrupts

- The encoder opens on the first OUTPUT QBUF. This admits controls after
  STREAMON and skips sessions used only for discovery or reopened for P010.
  Two such Instagram opens cost 45–90 ms each in zm187. Cache a refusal for
  that session and return EINVAL on subsequent frames.
- S/G_CTRL and S/G/TRY_EXT_CTRLS accept bitrate, mode, GOP size or
  H264_I_PERIOD, repeat headers and force keyframe. Profile, level, B-frame
  and header-mode acknowledgments do not establish hardware support.
  S/G_PARM maps `timeperframe` to fps. Check the actual `bitrate=`, `gop=`,
  `fps=` and `mode=` on open before assuming a guest forwarded app properties.
- `timestamp.tv_sec` holds a frame ID. Multiply by `frame_step_us` (33,333 at
  30 fps, 16,666 at 60) for MediaCodec and convert back on CAPTURE DQBUF.
  Treating each ID as a second defeats rate control.
- With `VIRTQ_AVAIL_F_NO_INTERRUPT` on commandq, only events raise the SPI.
  Acknowledgment lowers it. Legacy guests or `oneios-codec-irq=0` suppress
  both lines and poll.
- The worker retains a wake received while busy. Commands, kicks and
  `DecodeSink` wake it. `Session::wakes` signals after the helper releases
  its state lock on coded output, EOS or exit. The stand-in finishes
  synchronously. Only an encoder or an event awaiting buffers needs the
  50 ms guard. Only a backend lacking wakeups (direct `encctl`) needs 1 ms
  checks during the 2 s busy window.
- Compare `media: 30 s:` worker wakes with `oneios-cpu` and `oneios-perf`.
  Expect `1 ms looks 0` with the helper. [The wake test](tests/wakes.rs)
  delivered 30 fps for 2 s with 4 ms output delay, 280–320 data wakes and
  no timeouts. The non-waking backend required over 1,000 timed checks.

## Native socket and helper protocol

[OCDC v1 framing](../../xnuhost/src/ikernel_host/codec_link.rs) uses a 16-byte
little-endian header (magic, kind, flags, session, length). The mode-0600
socket checks matching UID via SO_PEERCRED. A `poll`/`eventfd` server
supports 64 clients, eight sessions, 32 MiB payload and transmit limits and
8 MiB coded units. Keep the private 192 MiB host pool isolated. Each client
receives its own read-only sparse pool over SCM_RIGHTS.

Decode copies across parallel strips. [Buffer release](../../../docs/hardware-video.md#ikernel-video-bursts)
returns one host CAPTURE slot per `MSG_RELEASE`. Across format changes,
quarantine old host slices until the first new picture, EOS or close proves
the helper processed `DEC_MSG_RESET`. Preserve held client indices. Native
encode packs cropped BGRA surfaces into NV12 in parallel, respecting
visible offset and stride.

Both engines multiplex [helper sessions](backend_helper.rs) over the
[length-framed UNIX stream](link.rs). Never reuse session IDs. Keep writes
and receive state under separate locks to avoid bidirectional backpressure
deadlocks. Set close-on-exec and discard traffic from a killed helper.

1. Require HELLO version 3. Fields `b` and `c` identify registered and
   checked services. Send `ENC_MSG_POOL` with the pool memfd via SCM_RIGHTS
   when present, file offset in `pts` and low/high size words in `a/b`.
2. Encode OPEN carries FourCC, width and height. Its 24-byte payload is six
   little-endian u32s (input FourCC, bit/s, GOP frames, fps, mode, prepend
   headers). Header values are 0 auto, 1 no, 2 yes. A four-byte input-only
   payload uses default controls. OPEN_REPLY `b` reports actual coding.
3. Send raw NV12/P010 with PTS in microseconds, receive Annex B access units
   with key and EOS in bits 0 and 1. `ENC_MSG_SET_BITRATE` changes bit/s
   midstream. Decode sends compressed frames with their IDs and receives
   `DEC_MSG_FRAME` metadata including decode, buffer wait and copy times in
   microseconds. The helper writes decoded pixels into the mapped pool.
4. Drain, close and reset release codec resources. Keep workers at ordinary
   priority. On return close the socket and stop the helper without waiting,
   even if Android is blocked. Never kill a reaped PID or count a stop as a
   hang. The helper needs no access to One UI user data.

### Diagnose a stalled open

[Helper startup](helper.rs) clears the blocked `SIGRTMIN` through `+3` mask
before exec and starts Binder and HIDL threads. During takeover keep
`mediametrics` alive. Only absent `package_native` and
`vendor.samsung.frameworks.codecsolution.ISehCodecSolution/default` get
temporary Binder stubs. Missing services previously caused 149 s configure
or start waits. Android executables flush and call `_exit` to avoid a
Samsung Android 16 Scudo fault destroying `AMediaCodecInfo` vectors at exit.

The watchdog names the MediaCodec call after 1 and 2 s. Warm-up has its own
state. Limit HELLO and writes to 1 s and an open reply to 2.5 s. Kill an
unresponsive helper, permit a fresh helper on the next open and stop trying
after two hangs in one session. Check the wait channel and HELLO service
bits for `media.resource_manager`, `media.player`, `media.metrics` and the
software Codec2 component store. Missing services alone cannot prove cause.

[Issue #551](https://github.com/akshaynexus/OneiOS/issues/551) involved
96×96 P010 HEVC opens on POCO F7 and RMX5070. Repeated requests produced
137 lines in 5.6 s and 110 in 30 s. The native link caches up to 64 refused
codec/input/size combinations and summarizes repeated attempts every 60 s
and on shutdown. `Config` returns −12912, `Hung` returns −12908 and `Off`
rejects all subsequent opens with −12908. `Busy` is transient while slots
are full or a helper exits. A Binder wait remains a hypothesis.
See the [earlier startup evidence](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/runtime/bridges/encoder/README.md#L199-L273).

## Encoding policy

[The NDK backend](backend_ndk.rs) uses ByteBuffers. Honor `stride` and
`slice-height`, extending the last row and column as needed. For HEVC P010
(format 54, Main10 profile 2), try the supported size and profile, then
bitrate mode if CQ fails. Cache unsupported sizes and fall back to NV12
(format 21) from the high bytes. Check the session coding and the 60 s
8-bit, Main10 and converted counts.

| Request | Parameters |
|---|---|
| HEVC still or tile | CQ 90, all intra. Explicit CQ or GOP ≤1 selects intra. |
| H.264, streaming controls or HEVC recording size in either orientation | VBR or requested CBR, low latency, no B frames, repeat parameter sets at IDR by default. Key interval defaults to 2 s or ceiling of GOP/fps. |
| Recording sizes | 1280×720, 1920×1080, 3840×2160, 1440×1080 and 1920×1440. Keep other uncontrolled HEVC sizes on the still path. |
| Frame rate and bitrate | Default 30 fps, maximum 240. Scale `W×H×4×fps/30` bit/s (factor 5 for HEVC recordings) to 0.5–25 Mbit/s, up to 100 at 4K. Explicit rates clamp to 0.064–200 Mbit/s. |

Verify 1080p240 throughput and file `hvc1` parameter sets separately. On
Android 16, resolve [codec-store support](https://github.com/tiann/iDroid/commit/2ec513e1)
dynamically to keep API 30 linkage. At NV12 stream open check hardware
input, size, rate and bitrate. Keep a matching encoder or try a supported
canonical name before falling back to the original path. Omit zero
dimensions in `encctl caps`.

Before queueing a forced keyframe send `request-sync=1`. Use `video-bitrate`
for live updates. On format change copy only bounded complete Annex B sets
before releasing the format. [AVC](https://github.com/tiann/iDroid/commit/89f12b6e)
uses `csd-0` and `csd-1` or packed `csd-0`. HEVC uses three sets in `csd-0`.
Prefer in-band configuration. Otherwise prefix the first picture without
adding a timestamp, packet or keyframe.

### AirPlay profiles

The default GOP word is `u32::MAX`. These native OCDC and helper exceptions
have host tests. See [receiver validation](../../../docs/airplay-todo.md).

- `MAX−1` selects [HEVC screen video](../../../docs/port-handoff/airplay-codec.md#screen-rate-and-keyframes).
  AVConference schedules refreshes by frame. Use sender bitrate, BT.709
  limited-range SDR, zero B frames and no periodic IDRs. Retry CBR as VBR
  before relaxing optional settings.
- `MAX−2` selects `airplayd` H.264 display (`ftvc`), registered whenever AVC
  encode is available independently of `ikernel-carplay`. Pack `420f`/`420v`
  NV12 in parallel, supply missing SPS VUI timing and return `avc1`. Use
  CBR 2.5–5.5 Mbit/s, preserving 5 s IDR, 30 fps operating rate, BT.709
  limited range and zero B frames on VBR retry. Bound real-time MediaCodec
  PTS increments to 1–250 ms and preserve guest `CMTime`. Check `avgFps`,
  `avgKbps` and `idr` at close. See [iDroid #4521](https://github.com/tiann/iDroid/commit/9960640c)
  and [#4735](https://github.com/tiann/iDroid/commit/0406b499).

### Diagnose recorded movies

Check `encoder: session N: 10 s:`, subsequent moving windows and close.
Compare fed, coded, keyframe, byte, bitrate, error and outstanding counts.
A refused open or decoder has no such line. A 16×16 Y/Cb/Cr grid samples
512 values per picture (P010 high bytes). `black-bordered` requires mean
luma above 24 and all 16 points on an edge's outer 1/64 at or below 24.

| Symptom | Cause and check |
|---|---|
| No video track, no `efrm` (S25 Ultra zm38) | Inspect stabilization upstream. In zm73/74 the green HEIC tiles and thumbnail had zero Y, Cb and Cr. Check `all-zero` before changing codec settings. The cause of empty input remains open. |
| Second movie stalls (zm110) | A 143.2 s session left eight outstanding and up to 1,801 preview drops. After STOP queues EOS, flush the synchronous codec before the next feed or drain. Request a keyframe after flush. No `start` is needed. Check `flushed after its drain`. |
| 1080p30 HEVC at 101 Mbit/s (zm149, 246,469 KiB in 19.5 s) | Verify frame-ID conversion. At 10 s zm152 coded 297 of 298 inputs at 10.2 Mbit/s for 10.4 requested. The 13.7 s file was 18.6 MB at 10.7 Mbit/s with AAC. |
| Nine inputs, no output, 301 preview drops (zm153) | VideoToolbox held the capture graph's buffers while the helper waited for another feed. While pictures remain outstanding, check output after 2 ms without input, doubling to 64 ms on misses. Drain resets the count. |
| One extra packet (S24 Ultra AirPlay, 324/325 and 414/415) | Forward standalone `BUFFER_FLAG_CODEC_CONFIG` without completing a picture. A keyframe with headers does complete one. Delivering 3,108 pictures still required [AVC reference recovery](../../../docs/port-handoff/airplay-codec.md) for TV motion. |

[The zm154 retest](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/runtime/bridges/encoder/README.md#L745-L779)
recorded three S25 Ultra 1080p movies with 1× → 4× → 1× zoom, 430/456/454
inputs and 431/457/455 coded packets, none outstanding. First windows
measured 9.9–10.3 Mbit/s. The 15.1 s file had 454 frames, 10.6 Mbit/s,
full-frame 4× from 3–8 s and AAC peak −24 dB.

## Diagnose playback

1. Check OUTPUT STREAMON. Synchronous refusal is EIO and guest `dsta` can
   fall back to software. Each queued CAPTURE buffer returns with its frame
   ID or `V4L2_BUF_FLAG_ERROR`. STOP drains to EOS. START resumes.
2. On Qualcomm compare the first `dfrm` and `Demt`. Safari waits for a
   single preroll IDR before leaving HaveMetadata. In [S24 Ultra batch 12](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/runtime/bridges/encoder/README.md#L470-L491)
   low latency alone kept Iris 3.3 in display order (`LOWLATENCY_MODE=0x39`).
   No-reorder streams took 23–104 ms. B-frame `avc1.4D401E` held frame 0
   for 3.5–40.2 s until EOS.
3. [The decoder](decode_ndk.rs) tries `c2.qti.*.decoder.low_latency` with
   `low-latency=1` and AVC/HEVC `vendor.qti-ext-dec-picture-order.enable=1`
   (display delay zero, decode order). FigVideoQueue reorders by PTS using
   the opaque `,frm` ID. Retry without priority 1, then without picture
   order, then by type with low latency and finally defaults.
4. ALooper callbacks must only enqueue `AsyncInbox` events, read supplied
   format keys and wake `dec-worker`. Re-entering MediaCodec on its own
   response thread deadlocks, including `stop`. The worker owns codec calls
   and discards pre-flush indices by generation.
5. [Core](decoder.rs) places NV12 at the advertised stride, adjusting crop
   and taking P010 high bytes. `OutLayout::place_split` uses the caller
   plus a persistent worker and joins both planes before release. The guest
   still copies into an IOSurface. Direct Surface output would require
   importing guest dma-bufs.
6. Hold zero-byte EOS until `Core.ready` empties. Early EOS lost 8–11 of
   15 pictures. Async restart requires flush then start, a keyframe and
   cached AVC SPS/PPS, HEVC VPS/SPS/PPS or AV1 sequence header.
7. Compare 60 s totals by codec against frames fed. Decode time includes
   reordering. Split drops by drain, close, placement and refusal. Check
   full sessions and how often the guest held all CAPTURE buffers.

### Development controls

[Internal setters](switches.rs) and helper arguments are distinct from the
xnuhost settings above. Do not put these experiments in `xnuhost.conf`.

- Async open serializes work on `media-open` outside the device lock.
  Instagram previously blocked a vCPU for 56 AV1 opens of 20–33 ms each.
  Queue CAPTURE first, then pending OUTPUT and commands in order. Close
  discards pending frames. A delayed refusal marks frames erroneous, ends
  a pending drain and returns EIO later without software fallback.
- A decoder CAPTURE override up to 12 reports N−2 minimum and limits extra
  allocation to a third of the pool. `place-threads=N` accepts 2–8 workers.
  Values 0 and 1 select the legacy serial path.
- Optional fallback tracks fed, out, empty and stride at drain. Log the
  first three empty drains and each hundredth. After two consecutive
  pictureless drains with input skip that attempt on the next open, never
  the last one. Software candidates are `c2.android.{avc,hevc,vp9}.decoder`
  and `c2.android.av1-dav1d.decoder` then `c2.android.av1.decoder`.
- The opt-in helper `dump` can retain private media. It writes up to 12 IVF
  files under `/data/local/tmp/oneios/decdump`, each containing up to 120
  unfiltered VP9 or AV1 frames. Keep files private and remove test captures
  when finished.
- Replay using `encctl decode FILE`. AV1 options `--strip-td` and `--av1-td`
  remove delimiters to simulate MP4 or insert `12 00` before headers.
  `--av1-sizes` supplies a missing final OBU length. Delimiters alone did
  not fix competing sequence headers. Compare `--av1-seq` separately.

## Host checks

Run `cargo test --locked -p oneencoder` from `runtime/`. The host tests
exercise transport through a memory guest, helper and in-process paths.
They do not run the arm64 guest MMIO code or Android MediaCodec.

- [Stand-in streams](tests/standin.rs) cover 16 cases from 64×64 to
  1440×3120, padding, crop and constrained buffers. HEVC Main IDR uses
  16×16 I_PCM blocks, CABAC part and termination bins (first bytes `86 80`),
  ordered dithering and the largest fitting luma/chroma depth among 8+8,
  4+4, 3+2, 2+2, 2+1 and 1+1. H.264 Constrained Baseline CAVLC uses I_PCM
  or grey Intra 16×16 DC when space runs out. [FFmpeg comparison](tests/decode.sh)
  checks reconstructed 4:2:0 samples. It skips without FFmpeg.
- [Encoder](tests/encoder.rs) and [decoder](tests/decoder.rs) check control
  timing, MMAP, P010 and NV12, headers across drains, disabled codecs,
  refusal and pool return. [Async open](tests/decoder_async.rs),
  [interrupts](tests/interrupt.rs) and [NDK layout](tests/headers.rs) have
  separate tests. The last requires NDK Clang and qemu-aarch64.
- [Hung helper](tests/hung_helper.rs) injects `ONEIOS_ENCODER_STUB_HANG_OPEN`
  and `ONEIOS_ENCODER_STUB_SERVICES` to test timeouts, refusal reasons and
  teardown. [Late output](tests/late_output.rs) delays three frames by
  150 ms each (`ONEIOS_ENCODER_STUB_LATE_MS`). All must arrive in order
  within 1.5 s without more input.

## Test MediaCodec on Android

Use an authorized rooted phone in One UI with iOS stopped, `ANDROID_SERIAL`
set and the runtime already installed. `oneios-tool` has no `encctl` wrapper.
These tests use synthetic frames and an in-process guest. They bypass
xnuhost and the helper process. Use unused file names and enough space for
raw NV12 output (about 374 MB for 120 1080p frames).

```sh
adb -s "$ANDROID_SERIAL" shell "su -c '/data/local/tmp/oneios/runtime/bin/encctl caps'"
adb -s "$ANDROID_SERIAL" shell "su -c '/data/local/tmp/oneios/runtime/bin/encctl hevc10 96 96'"
adb -s "$ANDROID_SERIAL" shell "su -c '/data/local/tmp/oneios/runtime/bin/encctl hevc 96 96'"
adb -s "$ANDROID_SERIAL" shell "su -c '/data/local/tmp/oneios/runtime/bin/encctl h264 640 480'"
```

Check `ok`, the actual bit depth, HEVC NALs 32/33/34 and IDR 19 or 20, or
AVC 7/8 and IDR 5. `encctl hevc WIDTH HEIGHT FILE` saves Annex B. Decode
with `ffmpeg -i FILE -frames:v 1 out.png` and check grey diagonal bands.
For playback, generate test files with an FFmpeg build supporting the
specified encoders.

```sh
ffmpeg -f lavfi -i testsrc2=s=1920x1080:r=30 -t 4 -c:v libvpx-vp9 -b:v 4M t-vp9.ivf
ffmpeg -f lavfi -i testsrc2=s=1920x1080:r=30 -t 4 -c:v libaom-av1 -cpu-used 8 -b:v 3M t-av1.ivf
ffmpeg -f lavfi -i testsrc2=s=1920x1080:r=30 -t 4 -c:v libx264 -bsf:v h264_mp4toannexb t.h264
adb -s "$ANDROID_SERIAL" push t-vp9.ivf t-av1.ivf t.h264 /data/local/tmp/
adb -s "$ANDROID_SERIAL" shell "su -c '/data/local/tmp/oneios/runtime/bin/encctl decode /data/local/tmp/t-vp9.ivf'"
adb -s "$ANDROID_SERIAL" shell "su -c '/data/local/tmp/oneios/runtime/bin/encctl decode /data/local/tmp/t-av1.ivf'"
adb -s "$ANDROID_SERIAL" shell "su -c '/data/local/tmp/oneios/runtime/bin/encctl decode /data/local/tmp/t.h264 1920 1080 /data/local/tmp/t.nv12'"
adb -s "$ANDROID_SERIAL" pull /data/local/tmp/t.nv12 && ffmpeg -f rawvideo -pix_fmt nv12 -s 1920x1080 -i t.nv12 -frames:v 1 t.png
```

Look for the expected decoder, output format and stride, 120/120 pictures
and zero drops. On failure save the first error, check `caps` and retry
the affected codec independently. If NV12 returns no keyframe, compare a
larger size with the 96×96 minimum observed on Qualcomm. Remove only the
files made for this test.

On the Galaxy S24 Ultra (SM8650), the original short Qualcomm runs all
decoded 15/15 to NV12 (`0x15`) without drops. These rates measure short
direct replays, independent of iOS playback.

| Codec | Picture and stride | Open (ms) | Mean decode (ms) | Frames/s |
|---|---|---:|---:|---:|
| AVC | 426×240, 512 | 69 | 34.2 | 329 |
| HEVC | 426×240, 512 | 88 | 70.0 | 185 |
| VP9 | 640×360, 640 | 94 | 61.9 | 210 |
| AV1 | 640×360, 640 | 83 | 63.1 | 201 |
