# Native speaker volume and MMAP recovery

## Current playback contract

[The speaker bridge](../../runtime/xnuhost/src/ikernel_host/devices.rs)
uses passthrough for 48 kHz S16 stereo. Duplicate only mono. Apply IDVL
gain once, either in `pump_pcm` or via `AU_NATIVE_LEVEL_PCM` in
[the AAudio helper](../../runtime/bridges/audio/aaudio_helper.rs).
The latter requires `ONEIOS_AUDIO_HOST_VOLUME=ios` and
`ONEIOS_IKERNEL_SPEAKER`.

During Android takeover the helper sets the live media index to maximum
to avoid double attenuation, including when One UI was muted. It restores
the original index on normal or handled-signal exit. A freshly restarted
audio policy without a range may need `initStreamVolume` first. There is
no saved index in that case. One UI restores settings on return after
namespace termination. Failed queries or sets retry at next open.
`ONEIOS_AUDIO_HOST_VOLUME=keep` or running `system_server` leaves the
host setting alone. **Start with low iOS volume.**

On native reopen join the old writer and reserve room for 72,000 new
frames plus up to 24,000 carried frames (2 s total). Initial capacity is
1,500 ms. Default target stays 32 ms. Preserving audio can prolong drain.
The switch can still leave a gap and sustained excess input can overflow.

## S24 Ultra evidence

[Boot 39](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/boot39-audio.md#what-the-phone-showed) used exclusive MMAP on
device 3 with 96-frame bursts. The helper raised One UI from 10/15 to
15/15. The peak fell from 31,655 at 790.2 s to 23,741 at 810.2 and
820.2 s with gain 0.75. Android reported front left/right and master mono off. These
values show neither saturation nor physical channel separation.

From 790.2–840.2 s underruns stayed at 15 with no slips, cuts, overflows
or xruns. At 841.5 s MMAP stalled for 300 ms with 401 ms buffered. Cause
unknown. [The backlog](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/boot39-audio.md#reproducing-the-loss-across-the-reopen)
reproduced in `native_passthrough_boot39_mixer_backlog` without
explaining the earlier sound quality.

| Measurement | Result |
| --- | --- |
| Stop | 3,919,936 in − 3,900,672 played = 19,264 carried, leaving room for 52,736 |
| Old mixer after drain | 4,213,888 in, 4,205,056 played, 19 overflows, 8,832 frames (184 ms) displaced |
| Host replay | Add 61,568 before first 960-frame mixer pull. Same loss before fix, 80,832 peak (1,684 ms) and exact stereo delivery afterward. |

In [PR 275](https://github.com/akshaynexus/OneiOS/pull/275), Boot 40 tested the [volume and stereo changes](https://github.com/akshaynexus/OneiOS/commit/cff6b152) and
[MMAP recovery fix](https://github.com/akshaynexus/OneiOS/commit/5648e027). Its earlier read-only volume policy kept 10/15.
At 520 s all 246,784 frames drained with two underruns, zero drops, slips
or cuts. No MMAP fallback occurred.

## Verification

From `runtime` run the audio and transport fixtures.

```sh
cargo test --locked -p onebridges --lib audio:: -- --test-threads=1
cargo test --locked -p xnuhost --lib ikernel_host::devices::tests
cargo test --locked -p xnuhost --lib ikernel_host::wire::tests::audio_volume_battery_and_torch_records
```

Original filters passed 27, six and one tests including odd splits,
all S16 values, channel order, wrapped tails and repeated reopens. Current
[policy tests](../../runtime/bridges/audio/test_audio_helper.rs)
check takeover and restoration separately.

For an authorized test run `oneios-tool build runtime out/audio` and
[update only the matching helper](../build/v54.md#choose-the-component)
with `--runtime-file bin/oneios-audio=out/audio/bin/oneios-audio`.
Play alternating channels and check mute, lower gain and One UI volume
on return. Inspect L/R peaks, unequal/active frames, max `|L-R|` and
−32,768/+32,767 counts. Identical active samples suggest dual mono.
An isolated endpoint can be valid. Verify [reopen counters](boot46-pcm.md)
separately (1,901 ms capacity for the recorded tail).
