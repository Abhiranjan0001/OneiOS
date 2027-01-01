# Speaker output and audio latency

[Hardware bridges](hardware.md) · [Driver and boot arguments](../drivers/audio/README.md) · [Volume, crackles and microphone](hardware-audio-capture.md)

## 6. Audio

Identify the engine first. iKernel sends native PCM over the audio link.
Hosted XNU delivers virtio-snd periods on its own clock. Both use
[oneios-audio](../runtime/bridges/audio/aaudio_helper.rs) for Android output.
To diagnose silence, compare guest demand, `guest PCM peak`, `played` and
the [speaker volume handoff](hardware-audio-capture.md#ikernel-takeover-speaker-handoff)
before changing settings.

### Native iKernel PCM playback

`AU_START_PASSTHROUGH` waits for actual PCM. The helper retains interleaved
48 kHz stereo S16 packets, including partial chunks, and waits for Android's
first read before sending samples. A 72,000-frame ring targets 32 ms and
copies packets in at most two spans. Native playback preserves spacing,
without hosted drift correction or silence cuts. Sustained overrun can
still exhaust the ring. A [reopen](port-handoff/boot39-audio.md) reserves
up to 24,000 extra frames (500 ms) for carried samples without raising the
priming target. Boot 39 had a 401 ms tail after an MMAP stall.

| S24 Ultra evidence | Interpretation |
|---|---|
| Boot 36 | 37 underruns, 2,848 dropped frames. |
| Boot 37 | All 150,784 frames arrived, yet 71 overflows discarded 32,816 in 10 s. A 65,537-frame host burst displaced the first pair. The larger ring adds 192,000 bytes and preserves that burst through wrap. |
| [Boot 46](port-handoff/boot46-pcm.md) | 270 ms buffered and drained without loss. Host regressions also separated sender startup from the read-only index query and retained reconnect work across a second START. [Safari and AirPlay waits](port-handoff/boot45-playback.md) can occur upstream. |

For changes to the complete path, match `ikernel`, `xnuhost`,
`oneios-audio` and signed `iDroidAudio.driver`. The helper recovery changes
alone need only matching `bin/xnuhost` and `bin/oneios-audio`.
Host checks cover all 65,536 values at unity gain and simulated mixer,
MMAP, burst and stall recovery. On device check `PCM passthrough`,
`slips +0/-0`, no cuts or drops, and listen across pauses and route changes.

#### Recovering a disconnected native speaker

On [SM-S948B #623](https://github.com/akshaynexus/OneiOS/issues/623)
(Android 17, iKernel 24C69, runtime 0.1.121), PCM and speaker index 15/15
were valid. After two pauses the MMAP read position stalled for 300 ms.
Rewinding an apparent 75,776 frames lost 3,776. The mixer opened, the socket
broke, then xnuhost rejected 5,989,376 frames with `EPIPE`. The disconnect
cause remains unknown.

1. On fallback replay at most one accepted MMAP buffer (6,144 frames
   here), any unwritten suffix and queued PCM. A retryable initial mixer
   failure preserves the request and queued samples.
2. On a broken socket, xnuhost replaces the helper on demand and retries
   only the rejected packet at its original gain. Frames already accepted
   by the lost process cannot be recovered. Failures back off 0.5–30 s.
   Return retires the speaker before stopping other links.
3. To verify the host-tested fix, reproduce short sounds across pauses
   and YouTube playback on the same configuration (`s26-cellular=1` in
   the report). Expect `played` to advance, `replacement speaker helper accepted`
   after socket loss and no sustained rejections. Check mute, slider and
   One UI Media volume after return.

#### Accounting for native writes during recovery

On an S24 Ultra SM-S928B with iKernel 24C69 and runtime 0.1.128-dev the
3,072-frame MMAP endpoint stalled after an idle pause. The speaker reported one
overflow and 72,320 dropped frames at mixer fallback. The log does not show the
individual write positions. In a host replay with a full ring and 300 accepted
chunks of 240 frames at the same reported position, the old helper counted 72,000
dropped frames during recovery.

The writer counts the frames each write accepted to keep guest ranges distinct
when the reported position repeats or goes backwards. Helper silence uses endpoint
space but contributes no guest samples. Recovery uses the last valid MMAP capacity
and keeps the exact unwritten tail of the interrupted chunk separately. In the
full-ring replay the helper counts 3,072 drops.

On 2027-01-01 the same phone booted the updated `bin/oneios-audio` on 24C69. The
MMAP reader again stopped for 300 ms. At fallback the speaker reported 259,696
played frames, zero overflows and zero drops. The mixer's first 10 s window
overlapped a failed Music Library request and contained 485,440 silent guest
frames. The `oneios-tool phone media-sample` WAV then played to 00:40 in Safari.
Four speaker reports showed nonzero left and right peaks, 1,268,960 through
2,710,880 played frames, zero drops and zero xruns. This verifies output after
recovery. The underlying MMAP stall remains.

#### Quiet gaps between native sounds

S24 Ultra session 63 held received and played counts at 5,846,656 for 70 s.
S23 Ultra session 65 stayed at 1,778,560 for 60 s. The connection remained
open and AAudio kept receiving zeros. Energy cost was not measured.

Following [iDroid's adaptive hold](https://github.com/tiann/iDroid/commit/da4f736ebc0d18e68e463d761e6854774899435f),
the writer waits for the ring and Android to drain, holds 100 ms (up to
400 ms for bursts), then [pauses AAudio](https://developer.android.com/ndk/guides/audio/aaudio/aaudio).
[The hold](../runtime/bridges/audio/idle.rs) doubles on restart during the
hold or within 2 s of pausing, halves every 5 s of stable playback and
resets to 100 ms after longer pauses. In-packet silence still plays.
A refused pause keeps playback running. After a successful pause the
writer waits on the ring condition without a timer. New PCM resumes
after a fresh read. Failed restart keeps queued samples for reconnect.
`ONEIOS_AUDIO_NATIVE_IDLE=0` restores continuous output for comparison.

Host tests preserve the first stereo pair across failed restarts and DSP
or mixer stalls. On device play two short sounds a minute apart. Listen
for clipped ends or starts and compare `idle pauses`, played frames and
drops with `ikernel: audio link ended`.

### Android output and safe return

The S24 Ultra's `pineapple-mtp-snd-card` uses WCD939x, WSA884x on
SoundWire and LPASS RX/TX/VA/WSA/WSA2 macros. Its device tree also names
two Cirrus CS35L43 nodes. Samsung's `ISecAudioHal` sets up the AudioReach
graph through AGM and PAL. Opening ALSA directly would compete with
audioserver and skip that setup. [DT references and Android 17 policy](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/hardware-audio.md#L88-L99).

The static xnuhost process starts the dynamically linked helper over
`SOCK_SEQPACKET` in the same namespace and cgroup. Socket closure ends
the helper. Audioserver closes dead clients' tracks. State reports use
`MSG_DONTWAIT` so repeated speaker starts cannot block waiting for a
microphone reader.

- Use a blocking `AAudioStream_write` on `SCHED_OTHER` with
  `ONEIOS_AUDIO_UCLAMP` 512/1024 (0 disables). **Never use a realtime
  callback in the helper.** A guard demotes FIFO/RR threads at start
  and every 10 s. One UI tests saw policy 0 even with AudioTrack nice −16.
- Default `ONEIOS_AUDIO_MMAP=exclusive` requests LOW_LATENCY and direct
  DSP reads. Shared MMAP (`shared`) requires system_server because the
  endpoint registers for priority through `scheduling_policy`. Without it
  close a shared stream before start.
- [Snapdragon S22 Ultra](s22-ultra.md) and [REDMAGIC 11 Pro+](redmagic.md)
  select the mixer directly with `ONEIOS_AUDIO_MMAP=off`. REDMAGIC had
  [exclusive playback stalls](https://github.com/akshaynexus/OneiOS/issues/642).
  An explicit `exclusive` restores the previous playback choice. Input
  selection is independent.
- The legacy mixer refuses MMAP. AOSP removes FAST for synchronous native
  writers (`TRANSFER_SYNC`), though RAW may influence output choice.
  `ONEIOS_AUDIO_PERF=none` requests NONE. Check `speaker open` for actual
  mode, sharing, MMAP, burst, capacity and device. One UI's exact policy
  can differ from [AOSP behavior](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/hardware-audio.md#L441-L458).

### When AAudio stalls

The [log audit](https://github.com/akshaynexus/OneiOS/issues/551) found speaker opens taking
30 s to several minutes on Android 13–17. See the device reports for
[Nubia](https://github.com/akshaynexus/OneiOS/issues/517), [POCO X6 Pro](https://github.com/akshaynexus/OneiOS/issues/486),
[S24 Ultra](https://github.com/akshaynexus/OneiOS/issues/503) and [POCO F7](https://github.com/akshaynexus/OneiOS/issues/524).
Nubia report 91 saw
110,528 queued and 1,258,816 rejected frames in 134 s. The old synchronous
open blocked the receive loop and filled the socket (`EAGAIN`). Service
registration timing remains a hypothesis. [Report details](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/hardware-audio-capture.md#L639-L687).

| Symptom | Handling and verification |
|---|---|
| Slow open | `audio-open` runs separately. After `ONEIOS_AUDIO_OPEN_WAIT_MS` (500, range 0–5000) the loop keeps the newest 250 ms. START/STOP generations prevent adoption of obsolete opens. |
| `NO_SERVICE`, `DISCONNECTED` or `TIMEOUT` | Check `audio services:` at start and retry. Back off from 0.5 s, doubling to 30 s. Wait for `media.audio_flinger` and `media.audio_policy` (1 s checks). Missing `media.aaudio` skips MMAP. Unavailable `AServiceManager_checkService` yields unknown. STOP cancels retries. |
| `speaker packet rejected` or `no stream` | Check the first error, 10 s summaries and recovery totals. Expect `opening again` and advancing `played` when services register. |
| MMAP `requestStart` fails | Open the mixer immediately and skip MMAP for the rest of the run. [Fold5 #416](https://github.com/akshaynexus/OneiOS/issues/416) returned `AAUDIO_ERROR_DISCONNECTED`. |
| MMAP opens but never reads | S25 sessions 3–5 stalled in STARTING. Hosted fallback triggers after a 1.5 s probe without reads, three empty writes (~600 ms) or 1 s without progress on queued frames. Native budget is 300 ms. |
| Disconnect or three consecutive write errors | Reopen preserving guest state and adjusted target. Fall back on MMAP failure before first read or repeated disconnects without progress. |

### Hosted XNU timing

[session.rs](../runtime/xnuhost/src/session.rs) scales a 19.2 MHz counter to
the guest's expected 24 MHz. Earlier builds ran audio at 0.8×. At 19.2 MHz,
1,200,000 computation ticks cost 62.5 ms, above XNU's 50 ms limit. An
80 ms cycle (1,536,000 ticks, 3840 frames) could fail
`configure_thread_for_realtime` and time out after 3 s. A 1024-frame
preview played 52,224 frames. [Hosted 0052](../kernel/patches/oneios-hosted/0052-rt-computation-held.patch)
bounds computation when the constraint permits. Check for nonzero
`IO Stopped Context` frames and no `AQMEIO` timeout.

#### Buffering and drift

The writer wakes per 240-frame period. Level is ring plus unread AAudio
frames. `ONEIOS_AUDIO_TARGET_MS` overrides path defaults (2–150 ms).
AAudio's default buffer is one burst + target + one chunk, recomputed on
target changes. `ONEIOS_AUDIO_BURSTS` fixes it at 1–8 bursts.

- **Mixer.** Reserve 20 ms beyond the next pull. Before estimating pull
  timing, reserve one burst plus target. Merge read steps within 3 ms and
  use the median of 16. A reported 1600-frame burst can hide 960-frame
  pulls every 20 ms. Measure `the server pulls` before tuning.
- **MMAP.** Exclusive floor is 5 ms or one burst, whichever is larger.
  New streams normally start at 10 ms. Shared mode accounts for an
  extra burst. Prime AAudio before guest audio. Cap MMAP priming at
  buffer size minus one burst, mixer at buffer size. Hold excess in
  the ring. S24 Ultra once waited for a 3120-frame target in a 3072-frame
  endpoint, freezing playback over 90 s with 1,268 overflows.
- **Starvation.** Raise 5 ms once per period across underruns and xruns,
  normally to 80 ms maximum. One SM-S948B starvation reported 18 xruns
  in 0.3 ms. `ONEIOS_AUDIO_TARGET_DECAY_S` defaults to 20. Lower by 5 ms
  after a quiet window if worst active lateness leaves 3 ms slack. See
  [crackles](hardware-audio-capture.md#hosted-underruns-and-crackles).
- **Drift.** Estimate level over ~1 s. Interpolate 240 frames to 239/241
  around a 5 ms margin (adaptive MMAP deadband 1–5 ms), or 237 above
  10 ms excess (1.25%). Drop silent chunks (all samples within ±1)
  at that excess. An overflow beyond target + 60 ms discards oldest
  audio to target. Preserve the 500 ms ring during startup, then allow
  the remaining backlog + 40 ms as it shrinks.
- **STOP.** Drain queued sound, then keep the stream fed with silence
  for `ONEIOS_AUDIO_LINGER_S` (60 s, 0–600) to avoid a ~200 ms reopen
  stall. [Mic linger](../drivers/audio/README.md#native-ikernel-recording-on-the-s24-and-s26-ultra)
  is independent.

The S26 Ultra profile sets `ONEIOS_AUDIO_PROBE_PREFILL=1`. Only `AU_PROBE`
prefills with counted silence before start. An underfilled 480/576-frame
probe never advanced FramesRead. Prefill and xrun handling derive from
YMGPwcca/OneiOS `c4d9e318`, `7cf70ce7` and `4dd7242c`.

#### Measure latency

1. Compare `audio: speaker latency` with `DroidVMAudio: speaker`. Reported
   output latency controls A/V timestamps. It cannot make a tap play sooner.
2. The helper's `end-to-end` measures scheduled sample time to presentation.
   It adds arrival lateness (earliest arrival minus sample time over the
   last 1–2 s as reference) to queue depth from `AAudioStream_getTimestamp`
   and the ring. Old kernels handing off at period end understate it by 5 ms.
3. Add `ONEIOS AUDIO: speaker engine` average HAL lead (write end at
   `EngineStatus +0x20`) to estimate mix-to-speaker delay. `tight` means
   within one period of overwriting unread data. Check the ring and HAL
   write position. A missing write end prevents this estimate.
4. On an authorized test phone use the [bridge round-trip test](../runtime/bridges/README.md#measure-audio-round-trip)
   to bound output delay including air and microphone. With consent, record
   ten keyboard taps externally and measure glass-click to keyboard sound.
   For A/V record a flash/beep test. An early beep means reported latency
   is too large. A late beep means too small.

### Reference measurements

Earlier S24 Ultra tests beside One UI (SDK 37, Media 14/15) opened AAudio
as uid 0 without denial. A 12 s, −30 dBFS 440 Hz tone had 70 slips and
zero underruns, xruns or overflows after initial startup corrections.
The normal track (flags 0, 3200 frames) reported 133 ms. Measured latency
was 128–137 ms. A 2 s microphone test captured 92,400/96,000 frames,
RMS −52 dBFS, peak −41.5. Runtime 0.1.8-dev sent 53 periods (12,720 frames,
9 late) through virtio without drops but lost 5,760 at startup in the old
helper. Later `8644ae9` measured 105–123 ms host latency while reporting
135 ms. [Original phone data](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/hardware-audio.md#L246-L274).

The following are fake-mixer results against `3d0644f`, with 1600-frame
bursts, six phases and 60 markers each. Values are milliseconds.

| Scenario | Socket + ring | AAudio queue | Guest send to server read |
|---|---|---|---|
| 1600-frame pulls | 10.5 → 0.1–0.7 | 62.9 → 32.7–34.1 | 73.4 → 33.4–34.2 |
| 800-frame pulls | 6.4 → 0.1 | 55.9 → 25.6–27 | 62.4 → 25.7–27.2 |
| 200 ms stall and 1 s silence | 201.6 → 0.1–0.2 | 66.4 → 21.7–22 | 268 → 21.8–22.1 |

Hosted virtio notify averaged 0.7 µs, maximum 6 µs with no periods in
flight. Loaded fake-MMAP runs measured 16–42 ms end to end versus
17–77 ms on the fake mixer. Timing checks can skip under load. The
[host tests](../drivers/audio/README.md#host-tests) exercise ±2000 ppm
drift, 40 ms stalls every half second, recovery, policy selection and
probe reuse. [Harness data](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/hardware-audio.md#L312-L350) and [MMAP timing limitations](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/hardware-audio.md#L472-L512)
do not establish current device latency.
