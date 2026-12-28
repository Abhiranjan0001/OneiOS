# REDMAGIC 11 Pro+ (NX809J)

The [community report for #642](https://github.com/akshaynexus/OneiOS/issues/642)
records iOS 27.3 (`24C69`) on Android 17 with runtime 0.1.123. The **automatic
profile** reached the Home Screen. The reporter confirmed display, touch,
hardware acceleration, SMS and return to Android. The GPU log shows
`reims-vgpu: hardware Metal via Vulkan on Turnip Adreno (TM) 840`.
The named profile is host-tested only and keeps the untested takeover warning.

## Profile and playback

Leave `host-device=auto` enabled. The runtime selects `redmagic-11-pro-plus`
when both model and device are `NX809J`, the board is `canoe`, the SoC is
`SM8850` and its manufacturer is `QTI`. It requires iKernel takeover and
hardware Metal. It keeps the reported Treble bridges and haptics, backend
fallback, 20 Hz sensors and 2048 MiB return reserve. The panel fallback
is 1216×2688. Refresh stays automatic even though Android reported 144 Hz.

All four sessions logged `the server took no frames in 300 ms` on exclusive
MMAP output before reopening the speaker on a shared mixer. The profile
sets `ONEIOS_AUDIO_MMAP=off` so playback starts on the mixer. An explicit
`ONEIOS_AUDIO_MMAP=exclusive` restores the previous first attempt.

With native cellular enabled, the phone uses Android audio policy for calls
without sending Samsung vendor parameters. A delayed call list from a second
VOICE client on the same SIM no longer overrides a newer call notification.
Host tests cover both reply orders and independent SIMs.

## What still needs a phone test

- After staging the new runtime, check for `host: redmagic-11-pro-plus`,
  `gpu-host: hardware Metal ready` and a first speaker open with
  `sharing shared, mmap 0`. Verify sound, touch and return to Android.
- The reporter saw stalled pages over cellular and the logs recorded
  `primary=cellular nameservers=0`. The [native data handoff](https://github.com/akshaynexus/OneiOS/commit/39d2a9517)
  still requires `native-cellular=1` and matching physical hardware.
  Check for a live [data connection](cellular.md#native-packet-data-on-s25-ultra-and-s26-ultra),
  nonzero nameservers, a page load with Wi-Fi off and working Android data after return.
- Incoming calls failed, outgoing calls stayed on “Calling” without two-way
  audio, and the reporter suspected microphone failure. Verify incoming and
  outgoing calls, speech in both directions and a separate microphone recording
  after the [call notification and routing changes](https://github.com/akshaynexus/OneiOS/commit/813bc206a).
