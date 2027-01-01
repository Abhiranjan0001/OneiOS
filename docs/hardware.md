# Hardware bridges

Check [device coverage](../README.md#devices) and [engine selection](architecture.md#engine-selection).
Hosted XNU uses [guest drivers](../drivers/README.md) with [host bridges](../runtime/bridges/README.md).
[iKernel](native-runtime.md) uses native adapters for the same phone hardware.

## Diagnose a device report

1. Record the model, chipset, [profile and backend](hardware-platform.md),
   engine, iOS build and runtime version.
2. Compare guest requests with host responses in [existing logs](agent-workflows.md#phone-diagnostics).
   For authorized inspection use `oneios-tool phone status` and, for a native
   session, `oneios-tool phone ikernel status`.
3. Follow the relevant symptom below. Keep the installation and settings
   intact unless the request includes a [specific update](../AGENTS.md#existing-phone-installations).
4. Separate host checks from device observations. For a device run include
   conditions, evidence, return to One UI and any unverified behavior.

## Find the failing component

| Symptom | Start here | Related checks |
| --- | --- | --- |
| Wrong profile or CPU topology | [Host detection](hardware-platform.md) | [Porting](porting.md) |
| Black screen or uneven frames | [GPU](gpu.md) | [Display](../runtime/display/README.md) |
| Failed join or packet loss | [Wi-Fi and DHCP](hardware-wifi.md) | [Startup and drop counters](hardware-wifi-history.md) |
| Pairing fails | [Bluetooth](hardware-bluetooth.md) | [H4 on 24C69](hardware-bluetooth.md#native-bluetooth-h4-callback-on-24c69) |
| Peers visible, transfer fails | [AirDrop and AirPlay](airdrop.md) | [AWDL](hardware-airdrop.md) |
| Missing mobile data or location | [Data slot and GNSS](hardware-radio.md) | [Modem](cellular.md) |
| Missing taps or keyboard feedback | [Haptics](hardware-haptics.md) | [Touch and S Pen](hardware-input.md) |
| Speaker or microphone failure | [Playback](hardware-audio.md) | [Volume and recording](hardware-audio-capture.md) |
| Preview works, capture fails | [Camera](hardware-camera.md) | [Per-lens results](camera-todo.md) |
| Video stalls | [Video codecs](hardware-video.md) | [MediaCodec bridge](../runtime/bridges/encoder/README.md) |
| Brightness or rotation errors | [Input](hardware-input.md) | [Sensors](../runtime/bridges/sensors/README.md) |
| Heat or display sleep failure | [Power](hardware-power.md) | [Return safeguards](../AGENTS.md#protect-the-return-to-one-ui) |
| USB pairing failure | [USB](usb.md) | [Host requirements](hardware-platform.md) |

## Reading the evidence

Measurements apply to the named build. Use [current commands](agent-workflows.md#command-index).
Older C paths predate the [Rust port](../runtime/RUST.md). Earlier notes
mark observations [F], inferences [I] and unverified claims [U].

## Section directory

### Device profiles and shared bridges

- <a id="0-state-at-a-glance"></a>[0. Driver and bridge inventory](hardware-platform.md#0-driver-and-bridge-inventory)
- <a id="1-cpu"></a>[1. CPU](hardware-platform.md#1-cpu)
- <a id="2-gpu"></a>[2. GPU](hardware-platform.md#2-gpu)
- <a id="7e-hardware-backends-samsung-the-default-treble-and-auto-hw-backend-2026-11-15-expanded-2026-11-29"></a>[7e. Samsung, Treble and automatic backends](hardware-platform.md#7e-samsung-treble-and-automatic-backends)
- <a id="7h-the-host-device-host-device-2026-11-21"></a>[7h. The host device](hardware-platform.md#7h-the-host-device)
- <a id="8-sources"></a>[8. Sources](hardware-platform.md#8-sources)
- <a id="galaxy-s25-sm-s931b-sm8750"></a>[Galaxy S25](hardware-platform.md#galaxy-s25-sm-s931b-sm8750)

### Wi-Fi and local networking

- <a id="3-wi-fi-and-network"></a>[3. Wi-Fi and network](hardware-wifi.md#3-wi-fi-and-network)
- <a id="native-wi-fi-join-results"></a>[Native Wi-Fi join results](hardware-wifi.md#native-wi-fi-join-results)

### Bluetooth controller and pairing

- <a id="4-bluetooth"></a>[4. Bluetooth](hardware-bluetooth.md#4-bluetooth)
- <a id="native-bluetooth-h4-callback-on-24c69"></a>[Native Bluetooth H4 callback on 24C69](hardware-bluetooth.md#native-bluetooth-h4-callback-on-24c69)
- <a id="native-bluetooth-startup-without-host-flow-control"></a>[Native Bluetooth startup without host flow control](hardware-bluetooth.md#native-bluetooth-startup-without-host-flow-control)
- <a id="native-bluetooth-startup-and-settings-on-sm-s918u1"></a>[Native Bluetooth startup and Settings on SM-S918U1](hardware-bluetooth.md#native-bluetooth-startup-and-settings-on-sm-s918u1)

### AirDrop transport and AWDL

- <a id="4a-airdrop-airdrop-2026-11-22-corrected-by-quick-share-airdrop-2026-11-23"></a>[4a. AirDrop and AWDL](hardware-airdrop.md#4a-airdrop-and-awdl)
- <a id="native-ikernel-awdl"></a>[Native iKernel AWDL](hardware-airdrop.md#native-ikernel-awdl)

### Vibration, haptics and button feedback

- <a id="5-vibration-and-haptics"></a>[5. Vibration and haptics](hardware-haptics.md#5-vibration-and-haptics)

### Speaker output and audio latency

- <a id="6-audio"></a>[6. Audio](hardware-audio.md#6-audio)
- <a id="recovering-a-disconnected-native-speaker"></a>[Recovering a disconnected native speaker](hardware-audio.md#recovering-a-disconnected-native-speaker)
- <a id="quiet-gaps-between-native-sounds"></a>[Quiet gaps between native sounds](hardware-audio.md#quiet-gaps-between-native-sounds)

- <a id="ikernel-takeover-speaker-handoff"></a>[iKernel takeover speaker handoff](hardware-audio-capture.md#ikernel-takeover-speaker-handoff)

### Camera preview, photos and recording

- <a id="7-camera-fable-camera-2026-11-11-camera-2026-11-12"></a>[7. Camera](hardware-camera.md#7-camera)
- <a id="v54-native-camera-routing-on-the-galaxy-s24-ultra"></a>[V54 native camera routing on the Galaxy S24 Ultra](hardware-camera.md#v54-native-camera-routing-on-the-galaxy-s24-ultra)
- <a id="ikernel-rear-video-and-43-capture"></a>[iKernel rear video and 4:3 capture](hardware-camera.md#ikernel-rear-video-and-43-capture)

### Touch, S Pen, brightness and motion

- <a id="7a-panel-backlight-and-ambient-light-fable-brightness-2026-11-11"></a>[7a. Panel backlight and ambient light](hardware-input.md#7a-panel-backlight-and-ambient-light)
- <a id="7b-touch-screen-and-buttons-fable-hid-2026-11-11"></a>[7b. Touch screen and buttons](hardware-input.md#7b-touch-screen-and-buttons-fable-hid-2026-11-11)
- <a id="7f-s-pen-spen-2026-11-15-off-by-default"></a>[7f. S Pen](hardware-input.md#7f-s-pen)
- <a id="7i-sensors-motion-front-light-barometer-and-proximity-from-the-sensor-hub-fixsensors-als-2026-11-25-extended-2026-12-06"></a>[7i. Motion, ambient light, pressure and proximity](hardware-input.md#7i-motion-ambient-light-pressure-and-proximity)
- <a id="native-motion-during-always-on-display"></a>[Native motion during Always On Display](hardware-input.md#native-motion-during-always-on-display)

### Battery, thermals and display power

- <a id="7c-battery-battery-bridge-2026-11-11"></a>[7c. Battery](hardware-power.md#7c-battery)
- <a id="7d-thermal-thermal-2026-11-12"></a>[7d. Thermal](hardware-power.md#7d-thermal)
- <a id="oled-lock-fades-and-always-on-display"></a>[OLED lock fades and Always On Display](hardware-power.md#oled-lock-fades-and-always-on-display)
- <a id="s24-ultra-panel-policy-boot-35"></a>[S24 Ultra panel policy, Boot 35](hardware-power.md#s24-ultra-panel-policy-boot-35)

### Video encode, decode and streaming

- <a id="7g-video-encoder-hevc-encoder-hevc-guest-2026-11-15-host-and-guest-built-booted-on-the-pc-on-main-and-built-on-the-mac-2026-11-22-on-the-phone-2026-11-22-no-frame-encoded-ios-27s-tile-session-added-booted-2026-11-22-widgets-render-encode-fail-0-no-tile-encoded-yet-2026-11-23-10-bit-tiles-p010-hevc-main10-and-the-helpers-binder-threads-not-yet-booted"></a>[7g. Video encoder](hardware-video.md#7g-video-encoder)
- <a id="galaxy-s25-ultra-av1-playback"></a>[Galaxy S25 Ultra AV1 playback](hardware-video.md#galaxy-s25-ultra-av1-playback)
- <a id="ikernel-video-bursts"></a>[iKernel video bursts](hardware-video.md#ikernel-video-bursts)

### Cellular data and positioning

- <a id="native-gnss-availability"></a>[Native GNSS availability](hardware-radio.md#native-gnss-availability)
- <a id="identifying-the-mobile-data-slot"></a>[Identifying the mobile data slot](hardware-radio.md#identifying-the-mobile-data-slot)
