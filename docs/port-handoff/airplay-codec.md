# Native VideoToolbox streaming for AirPlay

S24 Ultra Boot 36 showed a 96×96 HEVC warm-up and VMM 0 for `airplayd`,
without a mirror-sized session. [Batch 12](https://github.com/akshaynexus/OneiOS/commit/0cc96d48) added MediaCodec controls.
[PR 275](https://github.com/akshaynexus/OneiOS/pull/275) connected the native OCDC v1 transport to them. For later
device results see [route verification](../airplay-todo.md).

## Encoder contract

The [native VideoToolbox driver](../../runtime/ikernel/src/codec.rs) follows [hosted edit 13](https://github.com/akshaynexus/OneiOS/blob/778b3a5a/kernel/patches/oneios-hosted/codec/OneiOSCodecProps.h) and
[24B156 message handling](https://github.com/akshaynexus/OneiOS/blob/b7b7d65e/tools/oneios-tool/crates/oneios-kernel/src/staged/codec_props.rs). See Reims [wire names](https://github.com/steelbrain/reims-vgpu/blob/3c238910546502c46dae06ccaaacdd9289b8034b/crates/reims-vgpu-video/src/paravirt/names.rs) and [encoder](https://github.com/steelbrain/reims-vgpu/blob/3c238910546502c46dae06ccaaacdd9289b8034b/crates/reims-vgpu-video/src/paravirt/encoder.rs).

| Message | Behavior |
| --- | --- |
| `esup` | List supported properties |
| `eset`, `emul` | Read `,key` and `,val` or a `,pro` dictionary |
| `ecop` | Return stored value or default |
| `esta` | Send `Epba`. Ordinary sessions open on first surface with its actual depth and current properties. Cache refusal until restart. |
| `efrm` | Read `EncoderForceKeyframe` from `,fpr`. Request sync for first feed, explicit requests and recovery. |
| `ecfr` | Preserve order and allow 128 ms for output before draining within the two-second deadline. Tiles and all-intra drain immediately. Wait for EOS or report failure. |

The [ftvc display encoder](idroid-1a7bdada.md#camera-and-playback)
opens eagerly for hardware fallback before pixel callbacks. It has
a separate low-latency AVC profile. HEIC tiles keep independent intra
frames. Both Main 10 and the helper's 10-to-8 fallback consume P010.

- Prefer constant over average bitrate. Apply the tightest positive
  byte/time pair in `DataRateLimits`. Send changed positive bitrates
  before the next frame. Mode, fps and ordinary GOP apply at open.
- Round fps to the nearest integer and cap at 240. Use the smaller positive frame or
  duration interval, converting seconds at 30 fps if unset. Disabling
  temporal compression forces all-intra. MediaCodec rounds intervals
  to whole seconds and can fall back to vendor defaults.
- Profile, entropy, speed, power and real-time values are hints. Read
  reordering as false. A rejected format returns its error without
  a sample. Backend malfunction returns `-12912`. Only coded output
  determines sync status. Vendor acceptance cannot be inferred from
  the request.

## S24 Ultra on 24C69, 16 December 2026

[Original measurements](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/airplay-codec.md#s24-ultra-on-24c69-2026-12-16)
distinguish encoder delivery from receiver progress. An empty
[TCP queue](media-waits.md#airplay-tcp-queues) cannot establish video quality.

| Stage | Encoder evidence | Receiver evidence |
| --- | --- | --- |
| Per-picture completion forced fresh sync | 324 requests at 498×1080 and 414 at 1920×886, one per picture | 23,378 bytes in second window, then 24/24 and 25/25 drops with zero bytes. GPU host exited later. |
| Grace before drain | 498×1080 at 8 Mbit/s and 60 fps. 3,108 delivered, three IDRs and three sync requests, zero failed acknowledgments | Frozen. In 19 s `fvdp_statsReport` recorded 565 drops in 567 encodes, bytes only in first window, no sink or queue drops. |
| AVC reference tracking | 128 pictures before writes stalled. One later interval dropped 25 of 50 encodes. | Reconnect showed Control Center with severe block corruption. |
| IDR recovery | 805 delivered, 450 IDRs, 448 restores, zero failed submissions | Clear image with severe lag, encoder drops and separate sink overflows |

### AVC reference tracking and pacing

The 24C69 legacy H.264 completion handler can discard successive
identical `DecodedPictureBuffer` snapshots. The [AVC parser](../../runtime/ikernel/src/codec/avc.rs) reads
parameter sets and the first slice of each low-delay picture. Track
short and long references, frame-number wrap and marking. Attach the
current picture, prior references and timestamps without inventing
surface IDs or decoding pixels. Omit unsupported or incomplete state
until valid IDR. Decode time equals presentation time. Keep the format
until parameter sets change.

A lost reference can corrupt later predicted pictures. For valid AVC
`SetDPB` dictionaries request IDR because MediaCodec cannot import
old references. Apply per-frame `AverageBitRate` within session limits.

Repeated large IDRs can consume the frame budget. For `airplayd`
`avc1` average-rate streams, request CBR with optional vendor VBR
fallback. Three restores within 24–120 pictures reduce the current
limit by 25%, bounded below by one quarter of guest target or 64 kbit/s,
never exceeding the target. Each clean 120-picture window regains
1/16 of target. Honor lower guest limits immediately. Exclude explicit
CBR, all-intra, HEVC and other senders. The adaptive build ran Safari.
Receiver latency remains unmeasured.

### Receiver reports of missing slices

In [iDroid's mirroring change](https://github.com/tiann/iDroid/commit/2ec513e1971d42efa8d1fbec820fa7d23a3f06e1), `avconferenced` reports retained
first macroblocks via `EncoderFirstMbInRecvSlices`. Even an empty
list requests recovery. Request a whole independent picture, coalesce
until output and retry predicted output. HEVC accepts CRA while AVC
reference restoration needs IDR. Set `DependsOnOthers` and `NotSync`
from the packet itself. Earlier recordings omit sender options.

### Negotiated HEVC frames

As described in [iDroid's receiver notes](https://github.com/tiann/iDroid/blob/2ec513e1971d42efa8d1fbec820fa7d23a3f06e1/guest/airplay/README.md), a negotiated receiver
strips the last byte as flags. Omitting it truncates the picture.
When HEVC is available advertise
`com.apple.videotoolbox.videoencoder.hevc` to `/usr/libexec/avconferenced`.
A nonempty `NegotiationDetails` feature list enables one zero byte
(no extra fields). Empty string, `FLS` alone or non-string clears it.

Snapshot this state at submission. Append only to the last NAL and
include it in NAL and sample lengths. Keep ReplayKit, HEIC tiles,
AVC and other clients' framing unchanged.

### Screen rate and keyframes

Match the [iDroid screen sender](https://github.com/tiann/iDroid/blob/2ec513e1971d42efa8d1fbec820fa7d23a3f06e1/guest/camera/encoder.m) defaults of 60 fps and 10 Mbit/s.
Previously zero readback triggered helper defaults of 30 fps and
two-second keyframes. Preserve the last usable rate on invalid input.
Respect explicit bitrate changes and caps.

As in the [Android encoder](https://github.com/tiann/iDroid/blob/2ec513e1971d42efa8d1fbec820fa7d23a3f06e1/app/src/dev/idroid/panel/VideoEncoderLink.java), request CBR and no B frames. For
video-range NV12 and HD BGRA converted to NV12, request BT.709 SDR,
zero latency, real-time priority and a [negative keyframe interval](https://developer.android.com/reference/android/media/MediaFormat#KEY_I_FRAME_INTERVAL).
Count positive guest intervals in submitted frames, including live
updates. All-intra at open, P010, full-range input and SD BGRA retain
their original interval and color treatment. Retry refused CBR with
VBR at the same settings before ordinary streaming fallback.

### HEVC format descriptions

An x265 Main 10 fixture exposed `f8 f8` at `hvcC` offsets 17–18
instead of `fa fa`. Read coded chroma format, both depths, temporal
layers and nesting from the SPS, including vendor 8-bit output from
P010. AVC and HEVC share a bounded reader skipping emulation prevention
bytes. Reject incomplete headers and sets exceeding their length field.

## Host validation

Use the [runtime prerequisites](../build/runtime.md).

```sh
bash runtime/ikernel/test-host.sh codec:: -- --test-threads=4
(cd runtime && cargo test --locked -p xnuhost --lib ikernel_host::codec_link)
(cd runtime && cargo test --locked -p oneencoder)
```

- Initial suites passed 259 iKernel, 11 link and 60 encoder tests.
  Later AVC timing, reference and dictionary coverage passed 450 with
  five ignored. `mirror_rate_backs_off_on_repeated_restores_and_recovers_gradually`
  checks pacing.
- Mock HEVC covers padded red luma/chroma, loss, ignored request,
  successful retry, inter frames, two slices, negotiation, live rate
  and interval changes. Later fixtures used nine AVConference and six
  ReplayKit pictures, both OPEN messages and vendor fallback. AVC
  covers BGRA, format changes and completion.
- Compare complete descriptions with [FFmpeg](https://ffmpeg.org/doxygen/trunk/hevc_8c_source.html) for 128×128 Main and
  96×96 Main 10. Two 192×108 streams added cropping. All 24 decoded
  frames across four rebuilt MP4s preserved pixel hashes. No vendor
  encoder or receiver participated in these fixtures.

## Phone verification

1. For authorized runtime changes [back up and update matching components](../build/v54.md#update-a-stopped-native-v54-root)
   (iKernel, xnuhost, oneios-encoder). Restore the saved versions together
   on regression. Keep image and guest data.
2. Mirror unprotected content to an authorized receiver. Collect
   [matching host and guest logs](native-pull-log.md). Verify
   `codec: session N open: encode` at negotiated dimensions. Zero
   rates or `None` select defaults. `gop=Some(4294967294)` identifies
   sender-timed HEVC.
3. Compare fed, coded, sync requests and bitrate changes with delivered,
   IDR and failed counts. Session summaries use the reserved log
   descriptor even with redirected stderr. Coded includes parameter sets.
   Require sustained acknowledged samples, at least one H.264 type 5
   or HEVC type 19/20 IDR and zero failures.
4. Verify motion, recovery, stop, reconnect and return to One UI.
   Separately record moving red and blue regions in ReplayKit. Check
   color, duration, motion and audio in Photos with microphone input
   enabled and disabled.
