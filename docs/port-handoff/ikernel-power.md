# Native iKernel interactive power controls

[xnuhost](../../runtime/xnuhost/src/ikernel_host/kgsl_boost.rs) raises
the KGSL minimum and selected UI threads’ `uclamp.min` during active
interaction. The governor, kernel limits, CPU availability and return
path remain independent. There is no new iOS Low Power Mode protocol.
See [efficiency measurements](ikernel-thermal-efficiency.md).

## Boost and release

- Display input, accepted wake and animations can arm a hold. An
  `IDPW` transition discards pending busy requests. Skip pre-first-frame
  panel wake. [AOD contacts](boot38-pacing.md) still reach iOS without
  arming holds. Isolated ticks over 250 ms apart cannot start one.
- `gpu-anim-hold-ms=0` selects 2,500 ms. Account for scheduler time.
  Aggregate KGSL load ≥10% (`BUSY_KEEP_PCT`) can extend a demanding scene once. Further
  renewals require new input or frames. After two seconds of unattended
  fast flips, require 20% to continue or 70% to reenter. A gap over
  250 ms since the last fast flip ends steady state. GPU-only renewals
  leave UI minima alone. Cool touch restores them.
- Apply or release the thermally bounded floor before scanning threads.
  Release the sysfs lock before `/proc` walks. Retry failed KGSL restoration
  at the next watchdog event or shutdown.
- Reevaluate active `SCHED_OTHER` threads on level changes and every 5 s.
  Honor guest QoS demotion over names. Interactive poster work can qualify
  at nice +4. Exclude shader compilers and GPU host housekeeping.
  Bound requested minima by `util_max`. Restore only unchanged writes.
- Unsupported UI clamps (EPERM, E2BIG, EOPNOTSUPP, ENOSYS) disable that
  path. EINVAL can be a concurrent ceiling change. [Background backoff](../../runtime/xnuhost/src/ikernel_host/thermal_link.rs)
  instead disables on EPERM, E2BIG, EOPNOTSUPP or EINVAL.

## Thermal thresholds

Use the hottest applicable tier. Case and battery thresholds act immediately
with 2 °C recovery hysteresis. SoC-only changes require 5 s dwell and 6 °C
hysteresis. Respect kernel `thermal_pwrlevel`. The boost only changes the
minimum, never `max_gpuclk`.

| Tier | Case °C | Battery °C | SoC °C | GPU target | UI / app minimum |
|---|---:|---:|---:|---|---:|
| Full | <43 | <46 | <86 | Interactive floor | 768 / 512 |
| Warm | 43 | 46 | 86 | 84% | 640 / 448 |
| Hot | 46 | 49 | 92 | 68% | 512 / 320 |
| Critical | 49 | 52 | 97 | Saved floor | Restore both |

`WARM_TARGET_PCT` and `HOT_TARGET_PCT` choose the nearest supported
frequency to each target (about 834 MHz and 680 MHz on Adreno 750).
Without clock data use one-third and two-thirds of the index span.

`gpu-level=governor` skips KGSL boosting. CPU-only boosting still checks
temperature. `IKERNEL_UI_UCLAMP=0` in the host environment skips UI boosting.
Neither disables the [battery safeguard](../../runtime/scripts/oneios_switch.sh).
At ≥55 °C battery, request One UI return and latch a 60% or stricter CPU
ceiling until return.

## Regression evidence

| Device | Before the fixes |
|---|---|
| Galaxy S25 Ultra 0.1.90, [issue 314](https://github.com/akshaynexus/OneiOS/issues/314) | 384–3532 and 1017–4473 MHz policies spent 46%/29% then 99%/95% at top in two 30 s windows. System CPU reached 486% of 800%. At 49.5 °C case, GPU returned to index 14 but CPU minima remained 768 on 53 threads and 512 on 131. |
| Galaxy S24 Ultra 0.1.89 | Policy 0 rose from 865/2265 MHz (0% at top) to 2263 MHz (98% busy, 100% at top). At 46.5 °C case the GPU chose Hot index 8. Load varied. This does not isolate boost cost or explain GPU exit. |
| Galaxy S24 Ultra, [Report 467](https://github.com/akshaynexus/OneiOS/issues/467) | During 120 Hz redraws a 29.081 ms gap restarted boosts. Host replay now tolerates six recorded gaps, missing busy data and new animation after quiet ticks. |

## Validation

From `runtime/`, use the [host checks](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/ikernel-power.md#validation).

```sh
cargo test --locked --offline -p xnuhost --lib -- --test-threads=1
cargo check --release --locked --offline -p xnuhost --target aarch64-linux-android
cargo clippy --locked --offline -p xnuhost --lib --tests --no-deps
cargo fmt --all --check
```

Three regressions failed before the fix. The repaired host run passed
640 tests (three ignored), including 22 KGSL/UI cases. For authorized
device comparison change only `bin/xnuhost`. At comparable case temperature,
compare several untouched 4 s redraws, touch under load and
`oneios-tool phone ikernel bench --seconds 30`, then idle, lock, AOD and
wake. Check `gpu boost: hold released`, `thermal: 30 s clocks`,
`ui uclamp: burst`, drops, release waits and late presents. On naturally
occurring critical heat compare the actual minima with pre-burst values.
Rate-limited log silence cannot prove release. Verify restored clocks
after return.
