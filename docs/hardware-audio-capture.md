# Volume, underruns and microphone capture

[Speaker playback and latency](hardware-audio.md) · [Driver contracts and tests](../drivers/audio/README.md) · [Haptics](hardware-haptics.md)

Use a local [session log](../tools/oneios-tool/commands/ioslog.md) and
`xnuhost.log` to locate the first missing stage. Hardware validation requires
an authorized phone. Record only with consent and keep recordings private.

| Symptom | First check |
|---|---|
| No volume, speaker or haptics | In hosted XNU, check `oneios-tool ioslog health ioslog.txt` for `audio ... started 1` and `webcam 0`. A [camera model mismatch](hardware-camera.md) can stop VirtualAudio. |
| No guest PCM this interval | Check demand, VirtualAudio adoption, transport and [AAudio open failures](hardware-audio.md#when-aaudio-stalls). |
| `guest PCM peak 0/32768` with frames | The guest supplied silence. Check routing, mute, ringer and iOS volume. |
| Nonzero peak but no sound | Check `played`, Android media index, actual output route and [disconnect recovery](hardware-audio.md#recovering-a-disconnected-native-speaker). |
| Recording stops before `iOS started recording` | Check both private FIFOs, `DigitalMic` and [24C69 Voice Memos](#ikernel-voice-memos-stops-immediately-on-24c69). |

The peak covers both channels since the last report, including −32768.
Credit for the signal counter goes to Clysmic590/OneIOS-s25plus `224aba7d`.

Keep `audiomxd` and `mediaplaybackd` out of `owner-hide-vmm`. Hosted
[session setup](../runtime/xnuhost/src/session.rs) removes `audiomxd`.
Hiding the VM broke hapticd startup (552+ XPC timeouts) and led Safari
to choose buffered AirPlay over the local speaker. Keep `airplayd` for
discovery. Speaker `pspk` and Actuator `pact` publish without hiding the VM
from audiomxd. [Batch 12 evidence](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/hardware-audio-capture.md#L347-L357).

## iKernel takeover speaker handoff

On Android takeover, hosted and native [helpers](../runtime/bridges/audio/aaudio_helper.rs)
raise the **live speaker Media index to maximum**, including from mute.
Use a low iOS volume for initial checks. One UI's saved settings and
non-speaker indices stay untouched. A running system_server,
`ONEIOS_AUDIO_HOST_VOLUME=keep` or the native switch's root-only
`$STAGE/ikernel-speaker.keep` preserves the existing index.

1. `host_volume_full` saves `USAGE_MEDIA` on `DEVICE_OUT_SPEAKER` and
   uses AudioSystem's older three-argument setter or Android 16/17's
   muted variant. If maximum ≤0 after an audioserver restart, initialize
   stream volume first. Failed requests retry on the next open.
2. Native `AU_NATIVE_LEVEL_PCM` applies `IDVL` gain 0–1 once in the helper.
   Ordinary `AU_PCM` is already scaled in xnuhost and uses helper gain 1.
   On [S25 Ultra #463](https://github.com/akshaynexus/OneiOS/issues/463),
   Android 17's old per-step route left volume at 4/15. UI peaks were
   111–140 and video 10,274–25,719 out of 32,768. Check that normal levels
   work without pre-raising Media in One UI.
3. Normal socket close and handled SIGTERM, SIGINT or SIGHUP run
   `host_volume_restore` via the receive loop. Look for
   `put back to index N of M (status 0)`, including 0. SIGKILL cannot
   run cleanup. [Return](../runtime/scripts/oneios_return.sh) restarts
   audioserver before zygote and AudioService reload saved settings.
   Verify the original Media volume after return, especially after hard exit.

Media follows Android's selected route. Test wired and Bluetooth output
separately. Earpiece routing would need a communication stream or device
ID. Speaker success alone cannot establish call audio.

## Speaker volume

Hosted iOS 27's VirtualAudio speaker uses HardwareOnly volume. An empty
`controls` list gave dB range {0, 0} and 10–17 exceptions per boot.
Keys can reach backboardd, SpringBoard and MediaExperience while the
HUD and audible level stay fixed. `Volume button client session: None`
means no app claimed the keys. Verify a change at the
[IOAudio2 control](../drivers/audio/README.md#timing-and-controls) and
listen at several slider positions.

`oneios-audio-curve=1` reports −36 to 0 dB in 128 even 0.28125 dB steps.
The engine applies `−36 × (1 − step/128)²` dB, Q16 gain
`10^(dB/20)`. Applications reading the linear dB map can see a different
intermediate value. `oneios-audio-curve=0` restores the linear range.
Step 0 is silent. `oneios-audio-zero-step=12` also silences a route whose
slider stops at step 12. Default threshold is 0.

| Step | Applied default | Linear rollback |
|---|---|---|
| 43 | −15.9 dB | −42.5 dB |
| 64 | −9 dB | −32 dB |
| 70 | −7.4 dB | −29 dB |
| 100 | −1.7 dB | −14 dB |

Look for `DroidVMAudio: speaker volume` (first 16 changes, then each
64th), then the settled value in the 30 s `ONEIOS AUDIO` report.
The squared curve follows UniXNU-sheng `c8f92b2`,
`hal/ShengAudioPlugIn.c` (BSD-2-Clause-Patent). S26 Ultra scalar/list
support derives from [BlueOutside](https://github.com/BlueOutside/OneiOS-S26U/commit/2ac379c576fce337a533994906587161216c4ebe).
[Control fields and measured steps](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/hardware-audio-capture.md#L75-L156).

## Hosted underruns and crackles

Compare the same workload, engine, kernel and output mode. Watch
`ONEIOS AUDIO: late periods` (speaker over 1/5/20 ms, partial writes,
Actuator over 5 ms, realtime requests and refusals) alongside helper
underruns, xruns, slips, overflows and target. Earlier counters mixed
Actuator lateness into speaker/mic totals, even showing 77 late with zero
audio periods.

- **Late engine.** On `e79886d9` average delay was 1.36–1.62 ms, maximum
  98.149 ms, with 412 tight periods in 3,618. VM pageout used 14.7 CPU
  seconds in 30 s and vCPUs waited 22–31% for host CPUs. Kernel priority
  81 trails VM priority 91. Normal timer slack alone added ~0.6–1.2 ms.
  [Guest time constraints](../drivers/audio/README.md#timing-and-controls)
  remove slack but cannot eliminate host waits. Check refusals before
  attributing a 40–60 ms helper latency to the speaker.
- **Partial HAL writes.** An incomplete period means iOS's I/O thread
  missed its deadline. On S24 Ultra Boot 13 the old 1,920-frame ring
  limited Safari to 720. VirtualAudio rejected 4,096 (85.33 ms), left
  playback at 256 (5.33 ms) and logged 110 overloads, 99 deadline errors
  and 54 partial writes. Check for ring 12,000, safety 480, an accepted
  4,096-frame request and few partials. Three `TimeStampOutOfLine`
  re-anchors motivated the paired timestamp store.
- **Underruns without xruns.** Under 700–800% CPU load, 172 of 7,285
  periods arrived over 5 ms late (48 over 20 ms), causing six underruns.
  MMAP can raise target 5 ms before starvation for ≥4 ms lateness with
  ≤3 ms reserve, with 100 ms cooldown. The writer waits 1 ms near the
  threshold and suppresses proactive raises during starvation.
- **Clicks and runaway slips.** Boot 13's mixer pulled 960 frames per
  20 ms and saw four underruns, +200/−1547 slips, 7,680 silent frames
  cut and 80 ms ring spikes. Feed silence in 5 ms chunks to one chunk
  above the low mark, resuming real audio immediately. After a cut clamp
  level and average to actual margin and ring depth. Allow 80 ms for
  estimates to settle. A 64-frame (~1.33 ms) ramp at discontinuities
  avoids abrupt DC steps without altering steady playback.

[Original scheduler traces](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/hardware-audio-capture.md#L222-L283) · [Safari regressions](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/hardware-audio-capture.md#L311-L408) · [Host buffer rules](hardware-audio.md#buffering-and-drift)

## Hosted microphone

1. Check `VirtualAudio_Devices` for Mic alongside Speaker and Actuator.
   Missing `ssrc` can reject recording (`AURemoteIO -10851`, Safari
   `-66637`). A nested volume dictionary or missing `inpt/0` range
   causes `VolumeControl.cpp:79` and removal. Expect a flat
   [control list](../drivers/audio/README.md#timing-and-controls) and
   −64 to 0 dB input range.
2. The helper's `audio-reader` thread tries VOICE_RECOGNITION, GENERIC,
   UNPROCESSED and CAMCORDER, then stereo if mono fails (average L/R).
   START flushes stale packets and logs state errors. A generation check
   closes an open canceled by STOP. [Control packets](../runtime/bridges/audio/backend.rs)
   wait up to 50 ms for space and log losses. Speaker periods never wait.
3. AAudio and virtio accumulate short reads into whole 240-frame periods.
   Disconnect or three consecutive errors trigger a reopen, bounded to
   three retries without a read. Request stop before joining to avoid
   a 200 ms speaker stall. `EPIPE` ends capture. A spawn failure returns
   an I/O error and a later START can replace an exited worker.
4. During recording compare `mic PCM peak`, sent, lost, `rx periods` and
   `captured`. After STOP check `virtio-snd: microphone capture ended`
   for helper reads, no free buffers and guest delivery.

S24 Ultra Boot 15b exposed a five-second blocking open. The old helper
lost STOP and ran 4,500 s, with peaks up to 25,942 but 1,615 empty guest
receives and no delivered periods. Why none of 308 sent periods reached
iOS remains unproven. Check uid 0 recording policy separately if PCM
itself stays zero. [Trace and regression coverage](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/hardware-audio-capture.md#L451-L500).

## Native microphone

The [iKernel device opens](../runtime/ikernel/src/bsd.rs) and
[MicLink](../runtime/xnuhost/src/ikernel_host/mic_link.rs) are separate from
the hosted route. `ONEIOS_IKERNEL_MIC=0` omits input. **After native STOP,
hardware may keep reading and discarding samples for 60 s by default.**
See [AudioRecord lifecycle and opt-out](../drivers/audio/README.md#native-ikernel-recording-on-the-s24-and-s26-ultra).

- Start one link before iKernel. Its owner creates `mic-pcm.fifo` and
  `mic-demand.fifo` beside `ikernel-root`. Stop an old worker before
  replacement so its cleanup cannot unlink the new pair (#444).
- Only iPhone `/usr/libexec/audiomxd` can open the private, owner-only
  0600, single-link FIFOs. `/dev/idroid-mic-pcm` is read-only and
  `/dev/idroid-mic-demand` read/write, both nonblocking. Translate Darwin
  `O_NONBLOCK` (0x4) before Linux checks. Duplicate dispatch caused errno
  13 on [Fold5](https://github.com/akshaynexus/OneiOS/issues/453) and
  [S25 Ultra](https://github.com/akshaynexus/OneiOS/issues/460).
- One byte per input cycle signals demand. A separate helper prepares
  stopped input during boot. Start on demand and signal STOP after 200 ms
  idle. Duplicate mono to stereo S16LE, leaving 18 dB input headroom
  (`ONEIOS_IKERNEL_MIC_HEADROOM_DB`, 0–60), 10 ms silence and 1 ms fade-in.
  Limit queued audio to two observed cycles (10–100 ms). Drain oldest
  whole frames on delay. Inspect `read away` versus `frames to iOS`.

`DigitalMic` uses the same four logical sources as hosted Mic. The driver
accepts changed lists and reports `DigitalMic: N data source(s) selected`.
Source rejection and missing volume were hypotheses for
[#415](https://github.com/akshaynexus/OneiOS/issues/415). Runtime 0.1.99
still failed and upstream iDroid #609 recorded without the volume control.
For Siri and dictation check [on-demand services](../tools/oneios-tool/crates/oneios-fwprep/src/launchd.rs),
including `corespeechd` (iDroid #3001), `sirittsd`, `siriappintentsd`,
`siriknowledged`, `generativeexperiencesd`, `modelcatalogd` and
`modelmanagerd`. Policy upgrades retain later launchctl choices. `aned`
stays off without a Neural Engine.

### Check a recording

1. Check `audiomxd: pcm opened`, `audiomxd: demand opened`,
   `DigitalMic: published` and `shared AudioRecord prepared, capture stopped`.
   Use matching `bin/xnuhost` and `bin/oneios-audio`. FIFO flag fixes need
   `bin/ikernel`, while source controls require the updated signed driver.
2. With consent record two short Voice Memos or videos 10–40 s apart.
   Check `iOS started recording`, `opened and started in N ms`,
   `mic PCM peak` above zero and `frames to iOS` in the first second.
   Play both clips. Verify distinct sound, no carryover or missing start.
3. During linger no PCM should reach iOS. Expect a prompt second START,
   then `stopped and parked for reuse` on expiry. Return closes the helper.
   `ONEIOS_AUDIO_MIC_LINGER_S=0` disables linger in the environment.

Separate **open** from **start** latency. On 0.1.110, [S24 Ultra](https://github.com/akshaynexus/OneiOS/issues/467)
and [S26 Ultra](https://github.com/akshaynexus/OneiOS/issues/468) requests
ended before input opened. Five S24 recordings lasted 0.3–2.4 s versus
5,017–5,194 ms opens. A prepared host replay delivered 240 samples in
~5.5 ms. Fold5 and S26 Ultra on 0.1.114 (#483/#484) opened instantly but
`requestStart` took 5.0–5.2 s, losing 3.9 s and 1.5 s clips. Linger helps
subsequent attempts. Android's first-start delay remains unexplained.
[Device and host evidence](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/hardware-audio-capture.md#L738-L775).

### iKernel Voice Memos stops immediately on 24C69

On SM-S928B, `CaptureSessionRecorderError Code=5` occurred within a second.
Duplicated mono cannot supply four-channel first-order ambisonics. V54
preparation disables `cinematicAudioCaptureSupported` in
`V54/AVCaptureSession.plist` to avoid Audio Remix/SoundAnalysis/BNNS crashes
in `cameracaptured`. Stereo and firmware presets remain. Removing
`/product/supports-spatial-audio-capture` and refreshing MobileGestalt
alone still selected spatial capture.

Only for `/Applications/VoiceMemos.app/VoiceMemos` on iPhone18,2 24C69,
the [loader](../runtime/ikernel/src/loader.rs) checks the combined SHA-256
of both five-instruction sequences before making the two availability calls
(`0x8918c` and `0x89b58`) return false in the private mapping. This leaves
the installed executable, other apps and spatial playback unchanged.

`runtime/ikernel/test-host.sh --bin ikernel -- voice_memos_spatial_capture sanitize_audio_capture`
checks scope, truncation and changed sites, including a stock copy when
`ONEIOS_TEST_VOICEMEMOS_24C69` points to it. Device confirmation requires
`VoiceMemos spatial capture unavailable (24C69)`, positive delivery and
an audible saved memo. Fold5/S26 failures before demand and the S26
Magnifier crash need separate iOS logs. For rear video see
[camera routing](hardware-camera.md) and #537/#541.
