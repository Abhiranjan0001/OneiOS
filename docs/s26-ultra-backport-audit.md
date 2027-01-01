# Galaxy S26 Ultra backport audit

Use the [S26 device guide](s26.md) for current profiles and iKernel results on
24B156. This comparison covers [OneiOS 95e3fca5](https://github.com/akshaynexus/OneiOS/commit/95e3fca50b35332550bdd197b71399c5b8d75376),
OneOS 0.5.144 and YMGPwcca's forks (16 runtime and 34 app branch heads,
51 runtime and 13 companion commits). The [fork's test records](https://github.com/YMGPwcca/OneiOS/blob/c5746a1c08f58b33f2f02c24171d27a156f7f895/deploy/sm8850-upstream/README.md)
and [pins](https://github.com/YMGPwcca/OneiOS/blob/c5746a1c08f58b33f2f02c24171d27a156f7f895/docs/sm8850-upstream-integration.md)
cover one SM-S948B on S948BXXS4BZIG and 24A446.

## What is proved

The fork ran native 1440×3120 with hardware graphics, 60 Hz guest pacing,
a 120 Hz panel and in-place return to One UI.

| Trial | Result |
|---|---|
| Late DRM windows | 27.1, 24.4 and 22.0 confirmed completions/s |
| Stock clocks | CPU sensor reached 91.1 °C and the independent guard returned to Android |
| 80% of stock CPU ceiling | Normal return after 155.4 s. Insufficient evidence for a default |
| Streaming key reader | 4.388 CPU seconds in 4.972 s on the fastest two cores, about 88% of one core |

The [S24 Ultra comparison](gpu-pacing.md#s24-ultra-frame-pacing-during-the-24b156-upgrade-2026-12-04)
peaked at 1,177 KMS completions in about 10 s of setup. Interactive stalls
and thermal limits make that peak unsuitable as a sustained target.

## Current source

- [Ultra defaults](s26.md#native-resolution-gpu-defaults) combine [60 Hz and One UI ceilings](https://github.com/akshaynexus/OneiOS/pull/143)
  with deadline GPU policy, refresh budgeting and prepared blobs
  ([design](https://github.com/YMGPwcca/OneiOS/commit/7ba075a6),
  [follow-up](https://github.com/YMGPwcca/OneiOS/commit/6d5abc9f),
  [integration](https://github.com/YMGPwcca/OneiOS/commit/828a16ca)).
  Upstream also includes Oryon placement, [wake/timer fixes](https://github.com/akshaynexus/OneiOS/commit/1700e0ef),
  [task changes](https://github.com/akshaynexus/OneiOS/commit/06ce786f) and [idle boost release](https://github.com/akshaynexus/OneiOS/commit/184908ec).
- The [switch](../runtime/scripts/oneios_switch.sh) monitors `getevent` device identity
  and session lifetime. Independent [key-state sampling](../runtime/xnuhost/src/volume_hold.rs)
  uses verified `xnuhost --volume-hold` with shell fallback. Keep both volume
  keys ungrabbed, the three-second chord and the return watcher. OneOS
  [0.5.144 synchronized the runtime script](https://github.com/akshaynexus/OneOS/blob/f1c0f7e7529663bb9776e6c61b98b13832922f67/app-android/app/src/full/assets/root/oneios_root.sh#L445-L466).
- [CPU capture](../tools/oneios-tool/crates/oneios-phone/src/cpu.rs) rejects
  failed, empty and incomplete traces ([fork comparison](https://github.com/YMGPwcca/OneiOS/commit/769c2d8d)).
  [DRM](../runtime/xnuhost/src/display.rs) separates [submits and completions](https://github.com/akshaynexus/OneiOS/pull/159)
  and handles [failed fences and invalid descriptors](https://github.com/YMGPwcca/OneiOS/commit/21eb973e).

## Open questions

1. The switch still truncates the state file before writing `running`. An empty
   read can end CPU cap enforcement. Test [atomic publication](https://github.com/YMGPwcca/OneOS/commit/a895fc21)
   independently of the 80% trial, including concurrent reads, startup return
   and recovery after a failed write.
2. In a OneOS 0.5.144 fixture, check whether a kernel update leaves a separate
   manifest entry for the hashes file stale. Preserve verification and atomic
   rollback when evaluating the [receipt fix](https://github.com/YMGPwcca/OneOS/commit/5c7d3478).
   This packaging concern does not explain a live freeze.
3. Compare shorter holds individually against 1,200 ms GPU, 250 ms CPU and
   `thermal-cap-uclamp-max=448`. Keep [junction and battery guards](s26.md#s26-ultra-junction-caps-2026-12-16).
   A [debug heartbeat](https://github.com/YMGPwcca/OneOS/commit/0fcf0bad)
   must respect [tighter vendor limits and restoration](https://github.com/YMGPwcca/OneOS/commit/35768809).
   Base S26 uses 400/100 ms. Earlier mode 0/2 trials had different starting
   temperatures and workloads, quota stalls and no support for a fixed 70 °C target.
4. Isolate guest submission, GPU fences, KMS and panel wake before considering
   [panel helpers](https://github.com/YMGPwcca/OneiOS/commit/65b3a811)
   or [AHB](https://github.com/YMGPwcca/OneiOS/commit/9aae6892).
   Compare [allocation contention](https://github.com/YMGPwcca/OneiOS/commit/1836bcb2),
   [refresh policy](https://github.com/YMGPwcca/OneiOS/commit/94cdd51e)
   and [A8xx depth handling](https://github.com/YMGPwcca/OneiOS/commit/240e549e)
   against current Rust and pinned Mesa. Keep native resolution and verify
   rebuilt guest hashes for renderer changes.

## Qualification and release gates

1. Reproduce [#153](https://github.com/akshaynexus/OneiOS/issues/153) on its original image. Alternate control and candidate
   on the same SM-S948B, firmware, app, engine, guest, kernel and GPU bundle.
   Match starting temperature, warm-up and native 60 Hz workload.
2. [Mark active windows](https://github.com/YMGPwcca/OneiOS/commit/6440c521).
   Count unique successful presentations per elapsed second, p95/p99 gaps,
   touch latency, guest cadence, scheduler and cap activity, GPU queues/fences
   and separate battery, case and junction slopes.
3. Verify touch, normal return, recovery chord and healthy Android on the same
   boot. Record identity, terminal reason and receipt. [Distinguish panic,
   pending return, recovery and missing samples](https://github.com/YMGPwcca/OneiOS/commit/f9d67b41).
   Emergency restarts and timeouts fail normal return.
4. Stop on safety warnings. Require repeatable bounded trials and a longer
   supervised run before testing native 120 Hz with thermal headroom.
   Keep private traces and fork harnesses out of [release packaging](https://github.com/akshaynexus/OneiOS/pull/161).
   Host checks alone cannot qualify display or thermal defaults.
