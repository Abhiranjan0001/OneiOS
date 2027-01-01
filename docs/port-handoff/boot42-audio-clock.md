# Native speaker and actuator clocks

[Boot 42 on S24 Ultra](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/boot42-audio-clock.md#s24-ultra-evidence) recorded 18 speaker
and seven actuator runs with final stops. The host drained 704,512
48 kHz S16 stereo frames with five underruns, zero drops, slips or xruns.
Decoded guest dates predated capture. The logs reveal no clock seeds
or per-sample timing.

## Clock lifecycle

[PR 275](https://github.com/akshaynexus/OneiOS/pull/275) corrected the [earlier driver](https://github.com/tiann/iDroid/blob/3bf37771725bf09e4e95c1e4a2e5e5575ac6e889/guest/audio/idroid_audio.c#L510-L556).
The speaker used its Mach anchor as seed while the actuator always
returned 1. Both advanced after final stop. The [guest builder](../../tools/oneios-tool/crates/oneios-tool/src/build_ikernel_guest.rs)
patches the [current pin](../build/ikernel.md), following the
[hosted driver](../../drivers/audio/README.md) lifecycle.

1. Under the device lock the first client starts at sample zero,
   anchors `mach_absolute_time()` and increments an independent seed.
   Other clients share that generation.
2. Count complete 4,800-frame periods since start for host and sample
   positions. At 48 kHz and [iKernel timebase](../../runtime/ikernel/src/commpage.rs) 125/3 ns, one frame
   takes 500 ticks and one period 2,400,000 ticks (100 ms). Late reads
   catch up irrespective of `WriteMix` packet length.
3. Record final stop time once. Idle reads return the last complete
   period at stop, including periods since the previous query.

The [native transport](../native-runtime.md) carries no per-block playout timestamps.
Measure physical latency and remote clock synchronization separately.

## Validation and installation

Use the [iOS build toolchain](../build/ikernel.md).

```sh
oneios-tool build ikernel guest --guest-parts audio --out out/ikernel
DRIVER=out/ikernel/guest/Library/Audio/Plug-Ins/HAL/iDroidAudio.driver
oneios-tool ios codesign --verify "$DRIVER/iDroidAudio"
oneios-tool ios macho-check "$DRIVER/iDroidAudio"
```

The original arm64e bundle passed 39 symbol checks. All 13 builder
tests and `sync_v54_cli_and_extra_items_stage_audio_and_camera_provider`
passed. ASan/UBSan replay at 24 MHz, 19.2 MHz and
1 ns/tick stopped the actuator just after period eight. After 15 idle
periods it stayed at eight and changed seed on restart. Previously
it reached 23 with unchanged seed. The active speaker reached 23 in
both. Tests included multiple clients, rounding, skipped periods and
same-tick restarts.

For an authorized [stopped-root sync](../build/v54.md#refresh-guest-policy-and-helpers)
include `--audio-driver "$DRIVER"` to stage binary and plist together.
Back up all affected files before the broader sync. Restore the previous
bundle as a pair. This fix needs no host or kernel change. Verify
concurrent short runs, restarts after zero clients, a sustained stream,
[drain counters](boot46-pcm.md) and return to One UI. Clock evidence
remains host-only.
