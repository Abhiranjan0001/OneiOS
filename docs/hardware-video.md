# Video encode, decode and streaming

[Hardware bridges](hardware.md) · [Camera capture](hardware-camera.md) · [Codec helper](../runtime/bridges/encoder/README.md)

## 7g. Video encoder

Both engines expose `AppleVideoToolboxParavirtualizationDriver` and use
`bin/oneios-encoder` for Android MediaCodec. CMPhoto's HEIC path requires
a hardware encoder. On 24A446 `_CMPhotoSupportsHEVCHWEncode` asks
`VTSelectAndCreateVideoEncoderInstance` for one. The paravirtualized
encoder reports `UsingHardwareAcceleratedVideoEncoder`. A software bundle
cannot supply that contract. Emulating AppleAVE2 would require the t8150
firmware ABI. Keep real HEVC for widgets and photos.

| Engine | VideoToolbox path | Evidence of use |
|---|---|---|
| Hosted XNU | [UniXNU-droidvm codec archive](../kernel/patches/oneios-hosted/codec/README.md) → `droidvm,virtio-media` → [stateful V4L2](../runtime/bridges/encoder/README.md#hosted-v4l2-device) | `ONEIOS CODEC` stage 2 proves registration. Check actual input and output counts. |
| iKernel | [Per-process codec](../runtime/ikernel/src/codec.rs) → [OCDC v1 on codec.sock](../runtime/xnuhost/src/ikernel_host/codec_link.rs) | Compare `codec: listening` capabilities with session opens, delivered pictures and drops. |

A [direct codec check](../runtime/bridges/encoder/README.md#test-mediacodec-on-android)
only validates Android. Test capture, file playback and receiver behavior
separately. [Existing installations](../CLAUDE.md#existing-phone-installations)
keep their engine, image and settings for a boot.

### Hosted HEIC and tile sessions

On iOS 27, VideoToolbox 3350.77.1.6 and ParavirtualizationSupport 71.0.14
expose the virtual codec to CMPhoto 488.22.4. Start with the first missing
signal in existing logs.

1. Check `encoder: on: mediacodec-helper backend`, `ONEIOS CODEC: 1 virtio-media
   device(s), 1 up` and stage 2. A stand-in can pass registration and enumeration
   without exercising hardware. The [original build records](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/hardware-video.md#L133-L158)
   cover Linux startup and [PR #59](https://github.com/akshaynexus/OneiOS/pull/59).
2. Trace `ests` (StartTileSession), `epti`, `etil` (EncodeTile) and `ecti`
   (CompleteTiles). Each tile becomes a keyframe. Check `TEsa`, `TEcd` and
   `TEem` and a completion reply equivalent to `ecfr`. Unsupported JPEG
   `jcap` returns −12908. For the measured Qualcomm minimum, code 84×84 at
   96×96 and crop via the SPS conformance window. FFmpeg reproduced the
   top-left 84×84 from both x265 and VideoToolbox streams. Strip emulation
   prevention bytes before reading hvcC profile, tier and level.
3. The first tile selects P010 for `x420`/`xf20`. Compare guest
   `ONEIOS CODEC: pictures` copies and the helper's Main10 versus 8-bit
   counts. Actual encoded depth can differ from input.
4. Require increasing `frames in` and `out`, no new unknown messages and zero
   errors. Check [iOS logs](../tools/oneios-tool/commands/ioslog.md) for
   `StartTileSession failed`, `CMPhotoCompressionSessionAddImage` with `hvc1`,
   and WidgetRenderer `Content load failed`. Verify a rendered widget.
   An empty failure count without any coded tile is inconclusive.

| Historical failure | Diagnostic value |
|---|---|
| [8644ae9](https://github.com/akshaynexus/OneiOS/commit/8644ae9) | 58 unsupported HEIC writes and 50 WidgetRenderer errors accompanied white Weather, Calendar, News and Maps widgets. |
| [203a9e7](https://github.com/akshaynexus/OneiOS/commit/203a9e7) | Direct HEVC and H.264 passed. Unsupported `ests` produced −12900, 469 messages (117 unknown), 116 sessions and zero frames at about three attempts/s. |
| [Runtime 0.1.18](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/hardware-video.md#L211-L252) | Six stage 101 failures with `2019963440` (`xf20`), plus six 96×96 refusals. Two helper opens timed out in `futex_wait_queue` despite a successful direct 96×96 encode. Check format and helper liveness independently. |

### Native AirPlay receiver recovery

[AVConference](port-handoff/airplay-codec.md#receiver-reports-of-missing-slices)
can request a sync picture on the existing session even when a receiver
kept no slices. Only [negotiated HEVC](port-handoff/airplay-codec.md#negotiated-hevc-frames)
gets the final flags byte. [Screen timing](port-handoff/airplay-codec.md#screen-rate-and-keyframes)
defaults to 60 fps and 10 Mbit/s when unspecified. [Format descriptions](port-handoff/airplay-codec.md#hevc-format-descriptions)
follow the SPS bit depths and temporal layers, including 8-bit fallback.
Host tests cover recovery, dependency flags, bitrate changes and both NV12
planes. Validate [motion on the TV](airplay-todo.md) and local screen
recording playback separately.

## Decode paths

On an early 24A446 Safari run, `decs` was empty. Software decoding coincided
with WebKit at 91–142% CPU, `videocodecd` 15–26% and `mediaplaybackd` 58%.
A separate native regression on Boot 23 passed the server's empty default
mask. Check [decoder configuration](../runtime/bridges/encoder/README.md#switches-2026-11-23-docsswitchesmd)
and the actual codec on each engine.

- **Hosted.** `vtLoadParavirtualizedVideoDecoders` registers `decs` entries.
  Hardware checks still depend on process VP9 policy. `dcap` returns
  `,cda` with `VTSupportedProfiles` and `VTPerProfileSupport` (numeric
  profiles keyed by string, acceleration and maximum decode/playback levels).
  `dcan` returns `,can` for `,fds`. The [staged decoder](../tools/oneios-tool/crates/oneios-kernel/src/staged/codec_decode.rs)
  retains the surface mapping instead of remapping about 3 MB per 1080p
  frame, handles SOURCE_CHANGE and adds 8-bit 4:2:0 VP9 and AV1 to AVC/HEVC.
  `dsts`, `dtil` and `dtfi` tile decode stay in software.
- **Native.** `decs` includes `VTDecoderCapabilities`. `dcap` returns
  `,ver=6` and `VTIsHDRAllowedOnDevice=false`. AVC accepts profiles 66, 77
  and 100, plus in-band `avc3`. HEVC accepts 4:2:0 through 10-bit in `hvcC`.
  VP9 accepts `vpcC` v0 from eight bytes or v1. WebM VP9 and AV1 may omit
  `vpcC`/`av1C`. Supplied records require compatible profile 0, 8-bit 4:2:0.
  Watch for `decode refused` and `dsta` failures.
- Native display dimensions 96–4096 can be odd. Round coded dimensions up
  to even for MediaCodec (Find My 1125×1100 → 1126×1100), preserve display
  size in `Dpba` and session state and copy `2 × ceil(width/2)` bytes per
  NV12 chroma row. These format and capability changes have host tests only.

During playback verify `codec: listening ... decode [...]`, `session N open:
decode`, layout, increasing outputs and successful drains. Hosted reports
include per-codec `ONEIOS CODEC: decoded` and `dfrm` to `Demt` latency
every 30 s when active. Compare the [helper's 60 s counts](../runtime/bridges/encoder/README.md#diagnose-playback)
for the same interval. Confirm the app chose hardware, started playback and
sustained the requested cadence.

### Galaxy S25 Ultra AV1 playback

[Issue #666](https://github.com/akshaynexus/OneiOS/issues/666), SM-S938B,
runtime 0.1.125, iKernel 24C69. Qualcomm opened successfully. All 56 sessions
with adjacent sequence headers produced zero pictures from 130 inputs.
Eight sessions with a temporal delimiter between headers produced all
3,146 pictures. The log did not map sessions to apps.

The guest prepends container `av1C` on the first sample. With
`decoder-av1-seq=1`, the helper retains the stream's last leading header and
any delimiter. After a drain it inserts the cached header after the delimiter
if missing. The S25 Ultra profile selects this for both engines. Explicit
settings win. No image update is needed.

Host FFmpeg replay matched 144 frame comparisons. From `runtime/`,
`cargo test --locked -p xnuhost --lib s25_ultra_av1` checks selection and
rollback. `cargo test --locked -p oneencoder` checks input and restart order.
On the phone verify `only the last kept (decoder-av1-seq=1)` followed by
nonzero `pictures` in `codec: session N closed: decode AV1`.

### iKernel video bursts

The same report showed H.264 `fed 2017, pictures 1573, dropped 444`. The
counts alone cannot attribute every drop to a full pool. Returning a host
CAPTURE buffer immediately let another picture arrive while iKernel still
held all eight destinations.

Each CAPTURE buffer now reserves client space until `MSG_RELEASE`. A late
release across a format change frees the old client slot without queuing a
buffer in the new layout. Other sessions can progress independently.
`cargo test --locked -p xnuhost --lib a_decode_burst` checks the last
picture precedes EOS. Its 720×1280 case improved from eight pictures and one
drop to nine and zero. A two-stream synthetic replay delivered all 4,272
pictures at 720×1280 and 1920×1080. Verify drained H.264 counts on a phone.
