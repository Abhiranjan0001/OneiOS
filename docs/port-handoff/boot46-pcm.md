# Native speaker timing and reopen checks

## S24 Ultra Boot 46

[The original log](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/boot46-pcm.md#what-the-phone-recorded) shows 48 kHz
stereo PCM, exclusive MMAP, 96-frame bursts, 1,920 prefill frames and a
32 ms target. Prefill to writer startup took 0.44–0.69 s including
`requestStart`, scheduling and policy lookup. By 10 s the ring had
peaked at 917 ms and drained.

`played` counts frames taken before blocking writes. The AAudio timestamp
estimates the hardware queue separately.

| Speaker time | Lines | Input frames in interval | Frames taken | Ring at end | AAudio queue at end | New underruns |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| 110–120 s | 1003–1045 | 479,744 | 474,176 | 116 ms | 42 ms | 0 |
| 140–150 s | 1144–1198 | 480,256 | 474,000 | 176 ms | 42 ms | 0 |
| 150–160 s | 1198–1244 | 480,256 | 477,120 | 242 ms | 42 ms | 0 |
| 160–170 s | 1244–1302 | 480,256 | 480,000 | 247 ms | 41 ms | 0 |

At 180 s the ring held 12,960 frames (270 ms). All 7,995,904 frames
drained by 220 s with five total underruns, zero xruns, overflows, drops,
slips or silence cuts and no reopen. These intervals cannot separate
AAudio waits from scheduling or explain sustained queue growth.

## Startup and recovery

The [original host regressions](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/boot46-pcm.md#verification) isolated two
failures. In `native_passthrough_while_volume_query_waits`, a blocked
read-only volume report held back all 512 stereo frames. Running it independently delivered every sample and allowed
shutdown before reply. [Current takeover policy](boot39-audio.md)
supersedes that report. Speaker open runs on a worker with bounded
receive-loop wait and retries for unavailable services.

Guest START on a lingering stream could also erase a reconnect or
mixer fallback after writer exit. Retain the request until teardown
joins the writer. `guest_start_cannot_cancel_a_pending_speaker_reopen`
covers both modes and normal START. The original host run passed 29 tests
and the Android ARM64 release build.

## Verification

[Boot 47](boot45-playback.md#boot-47-on-the-s24-ultra) played both local
tracks with distinct channel samples. All 8,636,928 frames drained,
six underruns, zero xruns, drops, slips or trims. The ring still reached
164 ms. No reconnect occurred.

After [helper validation](boot39-audio.md#verification), check first
sound, pause, switch routes and resume. Compare `speaker running` input
and played deltas, ring levels, AAudio queue, underruns and xruns.
After a real stall require a fresh open, renewed progress, unchanged
overflow and drop counts, no `speaker packet rejected`, zero slips and
silence cuts, then equal totals at drain. Listen for channel separation
and verify receiver output independently.
