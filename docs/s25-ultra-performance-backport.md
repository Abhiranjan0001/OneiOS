# Galaxy S25 Ultra performance backport

The [emiliauh fork](https://github.com/emiliauh/OneiOS/commit/f1508a665fcb279fe7c9f3b97e514711423453cd)
reported an [8.4 ms median frame interval](https://github.com/emiliauh/OneiOS/commit/00dee3deaa331edd9390035f3ffe7cff4c80e6a5)
during active native scrolling on SM-S938U (Boot 7). This result belongs to the fork.

## Use the right artifacts

The [Ultra profile](../runtime/bridges/hw/host_device.rs) uses a 1179×2556
guest at 3× and 60 Hz with a 1440×3120 at 120 Hz panel fallback.
On a matching SM-S938, [runtime settings](../runtime/xnuhost/src/config.rs)
enable `gpu-frame-offload` for hosted 3D KGSL and `task-trim-pacing` for
reclaim and idle clamps. Explicit settings take precedence.

Keep runtime and guest tests separate. Host tests cover runtime logic.
The [guest build](../tools/oneios-tool/crates/oneios-tool/src/build_guest.rs)
defaults to NativeMetal. For a **24B156 Turnip** comparison, follow the
[build prerequisites](building.md) and use
`oneios-tool build guest metal --build 24B156 --metal-rt`.
Verify the guest binary hash, image, kernel, runtime and manifests together.
A runtime update alone cannot exercise rebuilt guest code.

## Phone A/B

Use an authorized SM-S938U with working recovery. Save existing settings and
rollback artifacts before a separate update. Keep firmware, image, Data,
engine and workload fixed. Return immediately on thermal or safety warnings.

1. Match the fork's **1440×3120 panel and guest** on both runs. Start at 60 Hz.
   Compare 120 Hz only after stable use and a verified physical return chord.
2. Record cold and warm GPU creation, first submission and retirement. Repeat
   scrolls, animations and rotation. Include video and compute for guest changes.
3. Report confirmed presentations, median/p95 intervals, late frames, fence
   timeouts, fallback copies, memory, trims, scheduler calls and case/battery
   temperatures. Verify lock, unlock, restart and in-place return.
4. Test [base and Plus](s25.md) separately with their own layouts.

## Rollback

For the previous presentation lock or trim policy, set `gpu-frame-offload=0`
or `task-trim-pacing=0` respectively in `config/xnuhost.conf` for the next
session. Restore prior settings after comparison. Roll back a changed plug-in
separately with its matching manifest while stopped.

## Other fork changes to evaluate separately

- [DRM properties](https://github.com/emiliauh/OneiOS/commit/a8bce218a70ea87ed0096e62a2c7e705b0f30c3b) need bounded, read-only handling of binary and malformed data.
- [Playback prefill](https://github.com/emiliauh/OneiOS/commit/fa97c5b764a2542d7a90be0e709e0274acb3e959) needs first-play and route-change latency and underrun measurements beyond the initial latency check.
- [Motion and brightness](https://github.com/emiliauh/OneiOS/commit/8ccbca2470fb9780dff68e26fdfc31cce74f10a3) need rotation, client transitions, idle CPU, slider and restoration checks.
- [GNSS](https://github.com/emiliauh/OneiOS/blob/f1508a665fcb279fe7c9f3b97e514711423453cd/docs/sensors-gnss.md) needs authorized start/stop and fixes reaching a guest consumer.
- [WebGPU](https://github.com/emiliauh/OneiOS/commit/59110b1f3811068d7dda1d9f68882fde3894a523) needs translator support and a Safari test before advertising features.
