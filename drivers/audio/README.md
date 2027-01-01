# Audio driver contracts

[Speaker transport and recovery](../../docs/hardware-audio.md) · [Volume and recording diagnostics](../../docs/hardware-audio-capture.md) · [Actuator](../../docs/hardware-haptics.md)

## Hosted XNU

The hosted build runs `oneios-tool kernel gen audio` to produce
`liboneiosaudio.a`. The [builder](../../tools/oneios-tool/crates/oneios-kernel/src/build_oneios_audio.rs)
uses `build/oneios-audio` in the kernel tree unless `ONEIOS_AUDIO_OUT` selects another directory.
It stages UniXNU-droidvm `f9121cd` (BSD-2-Clause-Patent)
`package/DroidVMAudio.cpp` with [OneiOS edits](../../tools/oneios-tool/crates/oneios-kernel/src/staged/audio.rs)
and builds `DroidVMVirtioSnd.c` with `DROIDVM_DEVICE_DYNAMIC=1`.
`oneios_drivers_start` calls [oneios_audio_start](../../kernel/patches/oneios-hosted/audio/OneiOSAudio.c).
VirtualAudio sees three IOAudio2 devices.

| Device | Stream | Control |
|---|---|---|
| Speaker | Stream 0, stereo output | `levl/vlme`, `outp`, element 0, steps 0–128. Accept scalar and list requests. |
| Mic | Stream 1, mono input | Flat `dsrc` and `vlme` dictionaries on `inpt/0`. Keep both on republish. |
| Actuator | Speaker engine to `oneios_haptic_actuator_play`, outside virtio-snd | `OH_EV_*` records open/close, selectors, rejected formats, requested channels/rate and mappings. |

[virtio-snd](../../runtime/bridges/devices/virtio_snd.rs) at
`/arm-io/virtio-snd` (`droidvm,virtio-snd`) carries 48 kHz S16 in 240-frame
periods (5 ms). Control handles `PCM_INFO`, `SET_PARAMS`, `PREPARE`,
`START`, `STOP` and `RELEASE`. Output enters the backend during notify.
A capture thread fills posted receive buffers.

### Boot arguments

| Argument | Value and effect |
|---|---|
| `droidvm-snd=0`, `droidvm-audio=0` | Disable transport or audio devices respectively. |
| `oneios-audio-out-uid`, `oneios-audio-in-uid` | `Speaker` and `Mic`. Input `none` omits Mic. |
| `oneios-audio-ring`, `oneios-audio-mic-ring` | Each defaults to 12,000 frames (250 ms), clamped to 960–16,384. |
| `oneios-audio-safety`, `oneios-audio-mic-safety` | Both offsets default to 480 frames (10 ms), clamped to 240–4,096. |
| `oneios-audio-latency` | Output frames. Explicit value overrides the helper measurement. Fallback 720 frames (15 ms). |
| `oneios-audio-rt` | 1 requests guest time constraints. 0 restores kernel priority 81 and `clock_delay_until`. |
| `oneios-audio-curve`, `oneios-audio-zero-step` | Speaker curve 1 by default. Steps 0 through the threshold (0–127, default 0) are silent on either curve. |
| `oneios-audio-report=0` | Suppress the 30 s report. |
| `oneios-audio-selftest` | For an authorized isolated speaker test only. 1–10 s of 1 kHz at −30 dBFS via transport, starting 3 s after attach. **Never use the full-scale `droidvm-snd-selftest` on speakers.** |

### Timing and controls

- CoreAudio caps I/O at `min(3 × smallest device ring / 8, 4096)`.
  Clients can still request 256 or 1024 frames. Speaker hands off each
  period at its start. A bounce buffer handles wrap for all devices.
  The old 8192-frame ring crossed its end by 208 frames every 171 ms and
  updated the zero timestamp only every 245760 frames. At each wrap
  `oneiosPublishZeroStamp` now stores sampleTime/hostTime together with
  ARM64 `stp` between barriers to avoid a preemption between stores.
- Each engine requests a guest 5 ms period and constraint, 2.5 ms computation
  and `TIMEOUT_URGENCY_SYS_CRITICAL` with zero leeway. A refusal leaves
  kernel priority. Guest spill rules (0089) and the one-second failsafe
  still apply. This grants no host helper realtime priority.
- IOAudio2 volume ID 1 uses `SetControlValue` (selector 2, ID/value in,
  accepted value out). A range map carries SInt32 start, Fixed64 starting
  dB, UInt32 steps and Fixed64 dB per step. Engines apply Q16 gains before
  transport or after capture, starting at unity (128). Mic uses linear
  −64 to 0 dB. See [speaker curve](../../docs/hardware-audio-capture.md#speaker-volume).
- Input source ID 2 is a `slct/dsrc` multi-selector (`ssrc` query).
  Selectors 2 and 8 accept sources `mc01`–`mc04` (Bottom, Front, Back,
  Bottom 2). All refer to one mono stream.

## Native iKernel recording on the S24 and S26 Ultra

The [native driver patch](../../tools/oneios-tool/crates/oneios-tool/src/build_ikernel_guest.rs)
adapts iDroid's `guest/audio/idroid_audio.c` (including Float32 output
to PCM16 at pin `225b97ce`). `DigitalMic` publishes only when both private
[FIFOs](../../docs/hardware-audio-capture.md#native-microphone) open at
initialization. It accepts source lists, reports the selection and notifies
the HAL. Input volume spans −64 to 0 dB (default 0).

Following [iDroid MicLink](https://github.com/tiann/iDroid/blob/2ec513e1971d42efa8d1fbec820fa7d23a3f06e1/app/src/dev/idroid/panel/MicLink.java),
the helper requests one shared `VOICE_RECOGNITION` AudioRecord, 48 kHz
mono PCM16, `PERFORMANCE_MODE_NONE` and capacity 3840 frames through
[AudioStreamRecord](https://android.googlesource.com/platform/frameworks/av/+/refs/heads/main/media/libaaudio/src/legacy/AudioStreamRecord.cpp).
Native input skips MMAP, alternative presets and channel negotiation.

1. [AU_PREPARE_INPUT](../../runtime/bridges/audio/proto.rs) (17) opens a
   stopped stream on a worker. Only demand starts capture. Canceled opens
   cannot start later. Android [discards buffered input on start](https://android.googlesource.com/platform/frameworks/av/+/master/media/libaudioclient/AudioRecord.cpp).
2. Native START, PCM and STATE share a nonzero recording number in the
   reserved header byte to reject stale packets.
3. **STOP ends delivery but can leave the microphone running.** During
   `ONEIOS_AUDIO_MIC_LINGER_S` (60 s, range 0–600) the reader discards
   periods. A new recording number resumes delivery without `requestStart`.
   This also applies when start completes after STOP. Set 0 in the helper
   environment to stop and park immediately.
4. On expiry, stop and reuse only after confirmed stop. Disconnect during
   linger closes the stream. Active disconnect reopens the same source.
   Return releases the handle. See [recording checks](../../docs/hardware-audio-capture.md#check-a-recording)
   for first-start latency and privacy validation.

## Host tests

From the repository root run the following for staged controls, microphone
lifecycle, speaker buffering and recovery.

```sh
cargo test --manifest-path tools/oneios-tool/Cargo.toml -p oneios-kernel staged::audio
cargo test --manifest-path runtime/Cargo.toml --locked -p onebridges --lib -- audio:: devices::virtio_snd
cargo test --manifest-path runtime/Cargo.toml --locked -p xnuhost --lib -- ikernel_host::mic_link audio
```

These tests use simulated endpoints. Verify audible playback, saved
recordings and One UI volume restoration on the affected device.
