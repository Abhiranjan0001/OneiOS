# Vibration, haptics and button feedback

[Hardware bridges](hardware.md) · [Audio device contracts](../drivers/audio/README.md) · [Buttons and wake](hardware-input.md#7b-touch-screen-and-buttons-fable-hid-2026-11-11)

## 5. Vibration and haptics

Identify the route before testing. A direct vibrator effect proves the motor
path. Keyboard feedback also needs an iOS client, the haptic server, audio
routing and a waveform.

| Route | Source | Host |
|---|---|---|
| Native iKernel | `audiomxd` → `iDroidAudio.driver` → `/dev/idroid-haptic` | `haptic.sock`, waveform detector and router |
| Hosted closed-loop | Core Haptics and UIKit through VirtualAudio's Actuator | Bridge VIB/STOP or negotiated impacts |
| Hosted legacy | FigVibrator patterns through the `vibrator` service | VIB/STOP |
| ButtonResolver | AOP button asset service | Compatibility service only, no motor output |

### Check a missing effect

1. On an authorized session, use a long press on a Home Screen icon and
   a Settings toggle. For typing, check Settings → Sounds & Haptics →
   Keyboard Feedback → Haptic, off by default. Restore any setting changed
   for the test.
2. Use [log collection](agent-workflows.md#phone-diagnostics).
   Read `ioslog-haptics.txt` or run
   `oneios-tool ioslog haptics ioslog.txt` on the local text export.
   Keep logs private. Compare the same effect and app across layers.
3. Check the host's `haptics: on` or `ikernel: haptics: listening` and
   actual backend. Confirm the physical effect. A HAL success code alone
   can mask silence.

| First missing stage | Check |
|---|---|
| `feedback: ... core haptics` or `engine: ... events` | Audio-only and prewarm can both leave every sample silent. Verify the setting and a real event request. |
| `server: up` | Inspect `audiomxd` for preset failure, VM visibility and the full `AVHapticClient` transaction (method and NSError). |
| Hosted `Actuator=1`, `closed-loop = 1` | Check device, root plug-in and MobileGestalt prerequisites below. |
| `user client ... opened` or `I/O started by audiomxd` | Check `Creating Actuator Port`, `Found actuator port!`, the 8 s timeout, maps, selector refusals and requested channel count. |
| `ONEIOS HAPTIC: counters` | Compare periods, periods with samples, loud periods, peak, motor requests and bridge sends/failures. Counters print in two lines every 30 s on activity. |
| Host playback | Compare requests, replacements, impacts, stops, re-levels and `played` versus `failed`. The first eight effects and powers of two log details. Look for `haptics: 60 s` deltas. |

### Android backends

The [worker](../runtime/bridges/haptics/haptic.rs) serializes motor I/O.
The newest pending request wins so a vCPU never waits on I²C. Reset,
bridge shutdown or closing the owning evdev file stops the effect.
`haptics=auto` uses hardware, `off` disables it and `sim` counts requests
without moving a motor. The simulator can exercise hosted publication
even without physical bridges.

**S24 Ultra.** Samsung's `sec_vibrator_inputff` exposes the Cirrus CS40L26A
LRA at I²C `0x40` (F0 tracking and dynamic boost). Discover by EV_FF
capabilities, never by event number. The observed bitmap `124020000`
includes PERIODIC, SINE, CUSTOM and GAIN, without RUMBLE. Samsung's AIDL
service and IVibratorManager can keep the node open. Effects belong to
the uploader. The Qualcomm PMIC haptics and LDO nodes are unused.

- [Samsung driver](https://github.com/samsung-sm8650/android_kernel_samsung_sm8650/blob/809f7edaad95be2f60ce09f577fe5104d8940214/drivers/vibrator/cs/cs40l26/cs40l26.c)
  accepts `FF_PERIODIC`. Update one `FF_SINE` effect and play via
  `EV_FF`, value 0 to stop. Period is 1000/frequency clamped to 4–10 ms.
  With no frequency use 6 ms (~166 Hz, estimated until `f0_measured`).
  Duration caps at 10 s. Baseline VIB magnitude is
  `40 + 215 × intensity / 1000`, with `ONEIOS_HAPTIC_LEVEL_MAX` available
  to cap it. Samsung gain 10000 means 100%.
- `FF_CUSTOM` accepts bank/index (0 RAM, 1 ROM, 3 buzz) or longer
  composite/PWLE payloads. ROM clicks for short taps remain untested.
  Indices come from `cs40l26.wmfw`/`.bin` firmware. [DT, module and configuration references](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/hardware-haptics.md#L11-L30).

**Treble.** [IVibrator/default](../runtime/bridges/haptics/vibrator.rs)
uses `on(ms)`, then `setAmplitude(level/255)` if supported and `off()`
at stop. `pending_play` prevents changing an idle motor's amplitude
before a sustain starts. S26 and S26 Ultra use Treble by default.
On [SM-S948B #464](https://github.com/akshaynexus/OneiOS/issues/464),
IVibrator v3 (capabilities `0x3c`) accepted 51 LOW_TICK/LIGHT_TICK
compositions at scales 0.07–0.45 for 20 ms with no felt vibration.
`on` plus amplitude worked (`5ed9d822`). Composition requires
`ONEIOS_HAPTIC_COMPOSE=1`, minimum scale 0.20. Three errors restore
the ordinary path. Verify the revised router on each device.

### Native haptic router

[The detector](../runtime/xnuhost/src/ikernel_host/haptic.rs) receives
48 kHz mono S16 over `SOCK_SEQPACKET`. [The router](../runtime/bridges/haptics/router.rs)
maps intensity and inferred sharpness (log pitch 80–230 Hz) to 0–1.

- Transients have a 24 ms soft to 9 ms sharp base, scaled by
  `0.8 + 0.4 × intensity`. Sine periods run 8–5 ms (125–200 Hz).
  Positive level is `40 + 215 × intensity^0.65`. With composition enabled
  the HAL can choose a supported LOW_TICK, THUD, LIGHT_TICK or CLICK.
- Sustains start once. Change amplitude in place with `FF_GAIN` or
  `setAmplitude`. Restore full gain on the next upload. Rearm 3 s effects
  every 1.5 s and stop after 100 ms of silence. Look for increasing
  `re-levels` without repeated starts.
- `ONEIOS_HAPTIC_ROUTER=legacy` restores 18 ms taps and 1.2 s sustains
  restarted at each change. Hosted and Gunyah VIB requests retain their
  own mapping.

### Hosted requests

The guest port derives from iOSPlus10's
`patches/laurel/xnu/2700-laurel-pmi632-haptics.patch`. CS40L26A's DSP
handles LRA braking and protection. Laurel's bare-LDO ERM overdrive and
motor thread do not apply.

[OneiOSVibrator](../drivers/haptics/OneiOSVibrator.cpp) registers
`vibrator` with `oneios_vibrator_start`. FigVibrator uses
`IORegistryEntrySetCFProperties` with `hertz_millisecs` (16.16 intensity,
on duration, false, off duration, …) and `repeat`. A number 0 stops it.
Convert intensity to 0–1000. Limit unrefreshed repeats to 60 s because
iOS can request a 31-day loop without TotalDuration. The
`oneios_vibrator_key` stop hook still lacks a HID caller.

[oneios_haptic.c](../drivers/haptics/oneios_haptic.c) creates
`/dev/oneios-haptic` and `/dev/redwood-haptic` for ios-topaz's RedwoodAudio.
Writes use mono 48 kHz S16LE and 2 ms blocks. The separate Actuator
IOAudio2Device runs 240-frame periods with one-period latency and feeds
`oneios_haptic_actuator_play` outside virtio-snd. Default mono.
Check selector 5 format refusals before considering
`oneios-actuator-channels=2`. A stereo synth bus alone is insufficient.

[Period detection](../drivers/haptics/oneios_actuator.h) treats peak
above 256/32768 as loud. A tap requests 20 ms. Renew with under 12 ms left
or a level change over 100/1000, using 50 ms segments after 20 ms.
Estimate pitch from hysteretic zero crossings after 10 ms. Stop runs
≥30 ms after 10 ms silence and let shorter taps expire.

[Protocol](../drivers/bridge/oneios_bridge_proto.h) uses `OB_HAPTIC_VIB`
(1, on_ms, intensity, frequency_hz), `OB_HAPTIC_STOP` (2) and
`OB_HAPTIC_IMPACT` (3, kind 1–3). A length-extended v1 `OB_CTL_HELLO`
must advertise `OB_FEAT_HAPTIC_IMPACT`. An older 8-byte hello yields no
features. Drop malformed or unsupported impacts without converting to VIB.

- **Optional presets.** `haptics-native-impacts=1` requires `bridges=1`,
  `haptics=auto`, `hw-backend-haptics=treble` and
  `hw-backend-fallback=0`. xnuhost enables host presets and adds
  `oneios_native_impacts=1`. Conflicting or oversized boot arguments fail
  validation. Explicit 0 overrides `ONEIOS_HAPTIC_NATIVE_IMPACTS`.
  With TICK, CLICK and HEAVY_CLICK available, isolated runs under 30 ms
  followed by 10 ms quiet become LIGHT (≤250), MEDIUM (≤800) or HEAVY
  `perform` calls. A late STOP never cancels an expired effect. Adapted
  from the S26 Ultra fork `bec7efe`.
- **Intensity floor.** Hosted `haptic-min-intensity=N` accepts 0–1000
  (default 0). A nonempty `ONEIOS_HAPTIC_MIN_INTENSITY` overrides it.
  Weaker VIB requests count but leave the pending request intact without
  waking the worker. Stops always pass. YumikoHayamato/OneiOS `6b1b1976`
  used 150 to suppress ~12% selection ticks.

For a passive preset check beside One UI with an authorized rooted phone,
run [bridgectl](../runtime/bridges/tools/bridgectl.rs) on the phone.
Expect `native impact preflight PASS` without any actuation.

```sh
ONEIOS_HAPTIC_NATIVE_IMPACTS=1 ONEIOS_HW_BACKEND_HAPTICS=treble \
  ONEIOS_HW_FALLBACK=0 bridgectl haptic-native-inspect
```

### Closed-loop prerequisites

On 24A446 MobileGestalt reads `DeviceSupportsHaptics` from the existence
of `/product/haptics` and `DeviceSupportsClosedLoopHaptics` from
`closed-loop`. Never publish closed-loop without an Actuator route.
After root mount, wait up to 5 s for the archive's decision. Require the
device node, VirtualAudio.plugin and either the published Actuator or a
root HAL plug-in. Publish `closed-loop` and `supports-3rd-party-haptics`
as 1. Omit V54 `power-control-features=2` and `controller-coeff-cal`
(`syscfg/CLCL` unavailable). Whether ActuatorIV current/voltage sense or
thermal properties are needed remains open. [MobileGestalt IDs and V54 properties](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/hardware-haptics.md#L184-L219).

`oneios-actuator=0` omits the audio device. `oneios_haptic_ui=0` also
suppresses the closed-loop node. `oneios_haptic=0` disables the haptic
bridge driver and `oneios_haptic_report=0` suppresses counters.

### Server, preset and DSP failures

`audiomxd` publishes `com.apple.audio.hapticd` itself. VirtualAudio's
`Device_Actuator_Aspen` looks for UID `Actuator` and constructs `pact`.
A mapped device alone proves neither server startup nor active requests.

| Evidence | Diagnosis and current behavior |
|---|---|
| 24B156, runtime 0.1.59, 235 XPC client timeouts, no StartIO or vibrate in 5018 s | Hiding the VM from `audiomxd` skipped HapticServerManager. [Session setup](../runtime/xnuhost/src/session.rs) strips it from every `owner-hide-vmm` list, preserving unrelated names. Expect `audiomxd taken out` when applicable. |
| `8644ae9`, 180 Preferences and 42 SpringBoard timeouts, 38 Preferences hangs totaling 251 s | Missing `Haptics/hapticengineconfig.plist` stopped the synth while launchd retained the port. Each initial XPC call could block the typing thread even with feedback disabled. |
| 61,920 zero periods despite active players and 30 silent RTAID readings | Missing `d42_actuator_general` left no known stereo-to-mono DSP path. Check for `happ` (AUHapticsProtection, 2→1) and `voli` (AUVolumeForHaptics, 1→1). |
| `44d9c49`, 2,689 zero periods over 13.445 s, both DSP units present | This was SpringBoard prewarm. Zero engine events and SSID 1106 with `mShouldVibe 0` establish no requested waveform. |

[Hosted 0078](../kernel/patches/oneios-hosted/0078-audio-tunings-haptics.patch)
and [0086](../kernel/patches/oneios-hosted/0086-audio-tunings-actuator-chain.patch)
mount Data's `/private/var/oneios/addons/AudioTunings` read-only over
`/Library/Audio/Tunings` before launchd. Within `oneios,xnuhost`,
`Haptics` links to `../V54/Haptics` and `VAD/d42_actuator_general`
links to `../../AID8022/VAD/actuator_general` for both `.austrip` and
`.dspg`. Expect stage 5 status 0. Existing stores replace the old single
link without copying Apple files. `oneios-audio-tunings-vad=0` keeps only
the preset path. `oneios-audio-tunings=0` disables the mount.

Keep the board identity and avoid applying acoustic ID 8022 globally.
Other routes require iPhone speaker calibration or a three-microphone
array. If genuine requests remain silent, check RTAID Actuator-Output
above −120 dB and DSP setup for `vzzz`. Calibration and the missing
software volume command remain unresolved. [DSP properties and evidence](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/hardware-haptics.md#L427-L511).

### ButtonResolver and the power key

A button can reach HID without locking the panel (`9f6dc38` delivered
24 reports with no drops). Check the [input route](hardware-input.md#7b-touch-screen-and-buttons-fable-hid-2026-11-11)
and `BackBoard:Button` Power `0x0c/0x30` source and destinations. Hosted
`oneios-hid-buttons-builtin=1` is the HID default. It publishes built-in
Consumer Control `0x0c/1` on the service and interface while retaining
device match `1/6`. Setting 0 restores external-keyboard classification.

The 24A446 resolver creates `BRInterfaceAOP` for HomeButtonType 1 or
matching fast-haptic devices. Its device list remains undecoded. With
HomeButtonType 2, `BKButtonHapticsController` waits indefinitely on
`com.apple.backboardd.buttonHaptics` for resolver readiness. Synchronous
`_BKHIDXXPlayHaptic` can then block. Neither resolver nor asset loader
directly reads `/product/haptics`.

[OneiOSButtonHaptics](../drivers/haptics/OneiOSButtonHaptics.cpp)
implements the following stand-in. Bare kernel default is off. Galaxy S25
profiles supply `oneios-button-haptics=1`.

- Match `AppleSPUHapticsAudioDriver` (fast path, otherwise the resolver
  seeks `AppleSPUButtonDriver`) and numeric `Button Haptics Asset Interface=1`.
  Type 0 user clients map 128 KiB of type 0 memory.
- Selector 1 returns `oneios-button-haptics-slots` (default 8). The loader
  posts availability after mapping and querying slots. Asset updates use
  struct calls. Selector 2 takes three scalars for play. Other calls succeed
  with cleared outputs. Retain property writes without driving a motor.

Check `AOP service added`, `loaderReady` and `_BRController ready`.
Then trace `LockButton`, single-press recognition, `lockUIFromSource` and
framebuffer power. If lock arrives without blanking, check
[backlight power](../runtime/bridges/brightness/README.md). Brightness
zero alone can leave the panel lit. A historical host boot reached
ButtonHaptics ready in 0.73 s without opening the stand-in over the next
8 s. This does not settle the power-key cause. [Original evidence and controlled comparisons](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/hardware-haptics.md#L251-L342).

### Host checks

```sh
cargo test --manifest-path runtime/Cargo.toml -p onebridges --lib -- haptics::
cargo test --manifest-path runtime/Cargo.toml -p xnuhost --lib -- ikernel_host::haptic
drivers/tests/host.sh
```

These cover simulated motors, sustain re-leveling, composition fallback
and period extraction. Confirm tactile differences between ticks, heavy
impacts and continuous patterns on the target hardware.
