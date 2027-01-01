# Thermal bridge

[Policy and measurements](../../../docs/hardware-power.md) ·
[Hosted guest driver](../../../drivers/thermal/README.md) ·
[Android takeover safeguards](../../../docs/hardware-power.md#takeover-clock-and-return-policy)

`onebridges::thermal` measures temperatures, reports pressure to iOS and selects a
hosted vCPU cap. It never writes charging controls, thermal trips,
cpufreq, devfreq or `/sys/power`. During takeover, stopping `system_server` removes
Samsung's SSRM case policy. Kernel junction limits, LMh, BCL, KGSL and charger
limits remain active alongside the switch's independent CPU safeguards.

## Sensors (read only)

[session.rs](session.rs) selects `hw-backend-thermal` over `hw-backend`. Check
`hw: thermal: backend` and `thermal: on:`. Tests can force `thermal::Options.backend`
and read `Thermal::backend()`. The Samsung backend reads these sources.

| Reading | Node | Note |
|---|---|---|
| CPU | Hottest `cpu-*`, `cpuss-*` or Exynos `CPUCL0`, `CPUCL1`, `CPUCL2` in `/sys/class/thermal` | Millidegrees. Skip off sensors (−273 °C) and `cpu-hw-trip-*` pseudo-zones. |
| GPU | Hottest `gpuss-*` | Junction temperature |
| DDR, XO | `ddr` (Exynos `MIF`), `xo-therm` | Separate readings |
| SoC | Hottest CPU, GPU or DDR | Includes the zone name |
| Board | `/sys/class/sec/sec-ap-thermistor/temperature` | Tenths of °C, near SoC |
| Battery | `/sys/class/power_supply/battery/temp` | Tenths of °C |
| Case | `/sys/class/power_supply/battery/lrp`, else board | Tenths of °C. The S24 Ultra charger uses this proxy at 37–39 °C with the screen on and again at 46 °C (`battery,temp_table_LRP_NORMAL` and `battery,mix_v2_lrp_cond`). |

[The Treble backend](../../../docs/treble.md) asks
`android.hardware.thermal.IThermal/default` for `getTemperatures()` (AIDL code 3).
`from_hal` takes the hottest CPU, GPU and SKIN by type, the battery reading and
the hottest of CPU/GPU/SOC for the SoC. It rejects values outside −40 to 200 °C.
Missing case or battery values can come from files. DDR, XO, AP and LRP may be
unknown. A failed HAL read logs once and leaves readings unknown until recovery.

If the HAL fails at open, generic `TrebleZones` discovery can use classified zones
and a battery supply **even with `hw-backend-fallback=0`**. With fallback enabled
and Samsung-specific sensors available, prefer Samsung files. If neither path
can read temperatures, the bridge stays off.

## Levels

[decide](mod.rs) uses the highest rule and sets a reason bit for each tied
nonzero rule. A missing reading preserves its previous level. To clear a level,
the reading must fall below its threshold minus hysteresis. The thresholds below
are OneiOS defaults in °C. Case limits approximate the Samsung range.

| Rule | Light 10 | Moderate 20 | Heavy 30 | Trapping 40 | Sleeping 50 | Hysteresis | Override |
| --- | --- | --- | --- | --- | --- | --- | --- |
| Case | 39 | 42 | 44 | 46 | 50 | 2 | `ONEIOS_THERMAL_SKIN=39,42,44,46,50` |
| SoC | — | — | 95 | 105 | — | 5 | `ONEIOS_THERMAL_SOC=95,105` |
| Battery | — | — | 45 | 50 | — | 2 | `ONEIOS_THERMAL_BATTERY=45,50` |

Nominal is 0. The worker runs from open, normally every 5 s, even without a
listener. A hosted `OB_THERMAL_QUERY` on channel 6 returns `OB_THERMAL_STATE`
(`ob_thermal_state` / `ObThermalState`, level, reason, step and eight temperatures
in tenths of °C). Send on level, step or enclosure-level change and every 30 s
otherwise. Reset stops guest reports while sampling continues. Listeners run
outside the thermal lock.

### SoC trips and sampling

- File backends read each CPU/GPU/DDR zone's lowest passive trip at 60–129.9 °C
  and lowest hot/critical trip at 60–149.9 °C. Take the median of each across
  zones. This excludes Qualcomm's 135 °C passive placeholder.
- `ONEIOS_THERMAL_SOC_TRIPS=1` needs a valid passive trip. Heavy is passive + 10 °C.
  For trapping, use hot − 5 °C only if it exceeds passive + 10 °C. Otherwise use
  passive + 15 °C. Apply floors of 95 and 105 °C respectively. If trapping is
  still no higher than heavy, use heavy + 5 °C. Passive 105 and hot 125 give
  115 and 120 °C. `ONEIOS_THERMAL_SOC` takes precedence.
- `ONEIOS_THERMAL_SOC_SAMPLES=1` through `4` selects the lowest of up to that
  many recent readings. Missing samples preserve the window. Check
  `thermal: the SoC rule:` for effective limits.
- The [host table](../hw/host_device.rs) requests trips and three samples for
  the S25, S25+, S25 Ultra and base Snapdragon S26. The S25 and S25 Ultra
  also request a 47 °C sleeping threshold, `thermal-cap-uclamp-max=320` and
  60/120 s dwell respectively. Check the selected engine and overrides.

The policy comes from [YumikoHayamato/OneiOS, 876419b](https://github.com/YumikoHayamato/OneiOS/commit/876419b).
On the S25 Ultra, 68 → 104 → 68 °C swings produced 20 pressure changes in 8 min
including five trapping events at 37–46 °C case temperature. In the 33-reading
session replay, the default rule changed at least ten times and the trip-based
three-sample rule never changed. Sessions 3–7 registered case pressure only.

## xnuhost's step

[thermal_step](../../xnuhost/src/session/bridges.rs) keeps all assigned cores
with a configured `thermal-cap-uclamp-max` ceiling (1–1023). The [S24 Ultra
profile](../hw/host_device.rs) sets 640 and a 30 s dwell.

Without a ceiling, the fallback narrows vCPU affinity and increments
`task::PLACE_EPOCH`. Task threads move on their next run.
[Topology](../cpu/topology.rs) computes device masks. With `cpu-pin` on,
the S24 Ultra fallback keeps E vCPUs on CPUs 0–1 throughout.

| Condition | Step | P vCPUs |
| --- | --- | --- |
| Below both critical rules, including SoC-only pressure | 0 | CPUs 2–7, one per core |
| Case sleeping or battery trapping (both 50 °C by default) | 2, `CAP_CRITICAL` | CPUs 0–1 and 5–6, mask `0x63`, including the 2.96 GHz P cluster |

`CpuPlan::cap` keeps accessible cores of either kind. `pin_mask` shares the full
mask when vCPUs outnumber cores. The old `0x60` mask put six P vCPUs on two
cores. A lock holder could be preempted while others spun. In the 2026-11-13
stall, interrupts reached 953 ms, syscalls 639 ms and faults 399 ms with ten
frames in 30 s. Competing guest and memory loads also contributed. Steps 1
and 3 remain representable. Applying them at ordinary pressure formerly removed
the X4 for whole sessions and crowded all eight vCPUs onto two E cores.

`thermal-cap-dwell-ms` (0–600000, default 0, environment
`ONEIOS_THERMAL_CAP_DWELL_MS`) delays only a reduction in the cap until the
previous step has stood for that interval. Increases and iOS pressure changes
stay immediate. `thermal-cap=0` or `ONEIOS_THERMAL_CAP=0` disables this hosted
step. The Android battery safeguard remains mandatory.

With `thermal-cap-uclamp-max=448`, S24 Ultra boot 11 capped only one of eight vCPUs
at 50.2 °C. Linux rejects a maximum below the current minimum with `EINVAL`.
Lower both in one `sched_setattr`, rounding the minimum down to a 64-unit bucket
within the ceiling. Clamp UI holds, CPU frequency requests and late vCPU placement
to `THERMAL_UCLAMP_MAX`. Lift the maximum before restoring 1024. For that setting check
`uclamp.max 448 on 8 vCPU threads` and investigate partial `(of N)` counts.
The fix has host coverage. [Earlier CPU and GPU policy evidence](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/runtime/bridges/thermal/README.md#xnuhosts-step)
includes the widget regression under a general background ceiling of 512.

## Read load and clock reports

Run `oneios-tool log thermal LOG` against a saved `xnuhost.log`. Compare
`thermal: step` with `thermal: 30 s: host CPU` and `thermal: 30 s clocks`.

| Source | Meaning |
| --- | --- |
| [load.rs](load.rs), `/proc/stat` | Busy excludes idle and iowait. User includes nice, IRQ includes softirq. Eight busy cores count as 800%. |
| `/proc/self/stat` | xnuhost utime + stime excludes child processes. A gap to total load may include helpers, kernel workers or compression. |
| `/proc/vmstat` | `pswpin`/`pswpout` converted to KiB/s are system-wide. High swap with high system time warrants a RAM check. |
| Battery | Net mA on USB cannot measure device draw. Check charging heat separately. Uses the [battery unit rule](../battery/README.md). |
| [clocks.rs](clocks.rs) | Per policy 0–15, `related_cpus` and `/proc/stat` give busy share. `stats/time_in_state` includes idle. Mean MHz and shares ≥95% and ≤50% use the larger of `cpuinfo_max_freq` and highest listed frequency. |
| `thermal: sample-ms` | Monotonic case and SoC samples at most once per 5 s. `-` means missing. Short spikes can disappear between samples. |

### S25 Ultra load accounting

Environment-backed sessions on SM-S938 or `pa3q` use PID plus start time to track
CPU deltas across renames. SM8750 alone cannot select this path. `processes:`
separates xnuhost, hosted task-factory descendants, helpers, kernel workers and
other host programs. Native sessions lack hosted task PIDs. `busy threads:`
samples busy processes. `ceiling now N MHz` means the combined policy limit fell
below 95% of its maximum. It cannot identify the governor. Host fixtures cover
missing files and grouping. Native load attribution needs device confirmation.

### Native S25 Ultra background work

[thermal_link.rs](../../xnuhost/src/ikernel_host/thermal_link.rs) disables the
hosted affinity step. It mirrors pressure into `thermal.level` in scratch and,
if configured, the guest run directory. The fast path can run on any native
profile with background backoff enabled and no `ONEIOS_THERMAL_SOC`,
`ONEIOS_THERMAL_SOC_TRIPS` or `ONEIOS_THERMAL_SOC_SAMPLES` override. It samples
each second and uses `on_sample` so a steady pressure level still reaches new
background processes. Otherwise use the ordinary report cadence.
`ONEIOS_THERMAL_BG_CAP=0` disables background backoff.

SM-S938 or `pa3q` uses a 1 s sustained heavy SoC threshold, immediate trapping
and 5 s cooldown for `uclamp.max=192`. The worker combines this with proactive
pacing, keeping the stricter ceiling. Refreshes can run every 2 s during the
28 s boot window, every 5 s for active pressure or every 10 s for proactive
background pacing alone. Post-boot proactive transitions require 4 s rising or
6 s falling. `thermal-bg` coalesces requests before scanning descendants. If
thread creation fails it runs inline.

Keep foreground UI, media and camera threads out of ordinary background limits,
including `MediaRemoteUI`, `mediaremoted`, `WidgetRenderer_`, `chronod`, `MobileSafari`,
`com.apple.WebKi`, `cameracaptured`, `Camera`, `coreaudiod` and `avconferenced`.
Keep tighter existing limits and restore the previous ceiling after cooldown.
External changes become the new baseline. See [native reporting](../../../docs/booter.md#native-thermal-and-network-reporting).

### Native S24 Ultra enclosure warning

On SM-S928, native iKernel reports heavy pressure when the SoC alone
reaches the trapping level and both case and battery sensors are readable.
A case or battery trapping event is reported immediately, even if the SoC
already raised the host level. Missing readings or an explicit
`ONEIOS_THERMAL_SOC` retain the aggregate level. The raw log, background
backoff, emergency cap and kernel thermal controls are unchanged.

Host tests cover the warning transitions. Boot 48 ran this build on SM-S928B.
Its initial heavy report at a 42.3 °C case and 95.0 °C SoC did not exercise
the SoC-only trapping threshold.

## Verify the bridge

On Linux from `runtime/` run `cargo test -p onebridges thermal::` and
`cargo test -p xnuhost --lib session::bridges::tests::thermal_ceiling_uclamp_helpers`.
Fixtures cover limits, hysteresis, placement, guest ABI values, missing readings,
trips, clocks, load and the base S25's five thermistors (NoNameBuilder/OneiOS).
Replace fixture files atomically to prevent transient empty sensor reads.
`cargo test -p onebridges --test hal_binder` exercises HAL discovery and loss.

For authorized diagnosis from the installed runtime's root Android shell,
`bin/thermalctl` shows sensors, pressures and masks. It reads `ONEIOS_HW_BACKEND`,
`ONEIOS_HW_BACKEND_THERMAL` and `ONEIOS_HW_FALLBACK`. `bin/thermalctl watch -i 10 -n 90`
samples for 15 min. Compare phone load, xnuhost and all processes in its
mount namespace. In a running session, `bin/thermalctl top -i 10` identifies
busy threads and processes. These tools only read state.
