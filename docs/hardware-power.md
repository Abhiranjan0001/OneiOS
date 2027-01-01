# Battery, thermals and display power

[Hardware bridges](hardware.md) · [Return safeguards](../CLAUDE.md#protect-the-return-to-one-ui) · [Device coverage](../README.md#devices)

Start with `oneios-tool log thermal LOG` on a saved session. Compare battery, case
and SoC separately. A guest pressure warning, a host CPU cap and a return request
have different triggers.

<a id="7c-battery-battery-bridge-2026-11-11"></a>

## 7c. Battery

The [battery reader](../runtime/bridges/battery/README.md) samples sysfs or Treble
health data. Hosted XNU uses `OB_CH_BATTERY` and the [power source driver](../drivers/battery/README.md).
Native iKernel receives a 40-byte [IDBT report](../runtime/xnuhost/src/ikernel_host/wire.rs)
over `battery.sock`. It waits up to 2 s for the first reading before launchd.

| Android source | Hosted iOS property | Mapping |
| --- | --- | --- |
| `battery/capacity` | `CurrentCapacity`, `MaxCapacity` | Clamp to 0–100%, maximum 100. Use percentage even if a charge counter exists. |
| `battery/status` | `IsCharging`, `FullyCharged` | Charging sets the first. Full or plugged in at 100% with “Not charging” sets the second. |
| USB, AC, wireless or pogo `online` > 0, or Charging/Full | `ExternalConnected`, `ExternalChargeCapable`, `AppleRawExternalConnected` | Exclude OTG. |
| `battery/present` | `BatteryInstalled` | Assume present with readable capacity if missing. |
| `battery/temp` | `Temperature` | Tenths of °C × 10. Ignore outside −40 to 150 °C. |
| `battery/voltage_now` | `Voltage` | Convert ≥100000 µV to mV. Smaller values are mV. |
| `battery/current_now` | `Amperage`, `InstantAmperage` | Treat as mA until magnitude ≥20000 indicates µA for the rest of the session. Charging is positive, discharging negative. Otherwise retain sign. |
| `charge_full`, `charge_full_design` | `NominalChargeCapacity`, `AppleRawMaxCapacity`, `DesignCapacity` | Convert ≥100000 µAh to mAh. Either can supply the other. Default 5000 mAh if both missing. |
| Full mAh × percent / 100 | `AppleRawCurrentCapacity` | Integer mAh |
| `cycle_count`, else Samsung `battery_cycle` | `CycleCount` | Default 0 |
| 60 × needed or remaining mAh / absolute mA | `TimeRemaining` | Requires a present battery. Charging at ≥50 mA gives minutes to full, discharging at ≤−25 mA gives minutes to empty. Unknown or over seven days maps to `0xFFFF`. |

The [wire format](../drivers/bridge/oneios_bridge_proto.h) uses `INT32_MIN`
for unknown temperature, current and thermal readings, zero for unknown
voltage and cycle count, and −1 for unknown minutes.

The S24 Ultra on USB (2026-11-11) reported Full, 100%, 38.9 °C, 4294000 µV,
5000000 µAh full and design, and `battery_cycle=1103`. `current_now=74` alone
could not establish the unit. `usb/online=1` identified the charger.
`battery/online=19` was a cable type. A session confirmed access to the nodes.
See [charging chime diagnosis](../drivers/battery/README.md#the-charging-chime)
for the early sound observed before the lock screen.

<a id="7d-thermal-thermal-2026-11-12"></a>

## 7d. Thermal

- The [thermal bridge](../runtime/bridges/thermal/README.md) computes pressure.
  Hosted XNU can limit vCPU placement for a critical case or cell.
  [OneiOSThermal](../drivers/thermal/README.md) publishes iOS properties.
- On native SM-S928, [enclosure reporting](../runtime/bridges/thermal/README.md#native-s24-ultra-enclosure-warning)
  can lower the guest's SoC-only warning to heavy while the host keeps the full
  decision. Native [interactive boosts](port-handoff/ikernel-power.md) reduce
  minimum targets under load and release CPU and GPU floors at critical heat.
  Kernel protections stay active.

### Takeover clock and return policy

In Android takeover [oneios_switch.sh](../runtime/scripts/oneios_switch.sh)
runs `--cpu-cap` outside xnuhost. Check `control/cpu-cap.log`, `control/cpu-cap.level`
and `session/return.request`. Percentages apply to each policy's session maximum
in `control/base/clocks`, bounded by `cpuinfo_min_freq`. The strictest active
limit wins, including any boot pacing limit.

| Sensor or profile | Thresholds (°C) | Limits |
| --- | --- | --- |
| Battery, every device | 50 / 52 / **55** | 80% / 60% / **request return and hold ≤60% until return** |
| Case, Samsung `lrp` or fallback board sensor | 45 / 47 / 50 | 80% / 65% / 50% |
| SM-S931B case | 45 / 47 | Off unless `s25-case-cpu-cap=1` with `pa1q`, SM8750 and `lrp`. Then 80% / 60%. |
| SM-S948B iKernel with S26 SoC policy and `lrp` | 42 / 44 / 46 | 80% / 65% / 50% |
| SM-S948B SoC policy, CPU/GPU junctions | 70 / 78 / 85 | CPU and GPU at 80% / 60% / 50%. Fewer than 27 valid sensors also select 50%. |

Case temperature alone cannot request a thermal return. The switch samples
case and cell every 2 s. Below the holding threshold minus 2 °C for three
consecutive readings, release one level. A missing reading preserves the level.
**Battery level 3 never releases during the session**, even after cooling or with
a stricter cap active. The S26 junction policy recovers independently after
24 quarter-second readings at or below 83, 76 or 68 °C. It excludes
`cpu-hw-trip-*` threshold nodes. Three failed GPU cap writes or readbacks
under this policy request return. The [native safeguard](../runtime/xnuhost/src/ikernel_host/thermal_link.rs)
also requests return at 55 °C and latches `uclamp.max=614` or lower across session
threads. If the battery sample is unknown, it tries the Treble temperature
file. At the trip point a failed or missing return callback (including standalone
GSI) sends `SIGTERM` to the supervisor itself for clean shutdown. Keep both
safeguards enabled.

The switch saves CPU floors, ceilings and GPU limits before stopping services.
Samsung's `cpufreq_max_limit` holds a separate QoS request that can block a
`scaling_max_freq` increase. Release it first when the target is `-1`.
After a camera-induced latch, the watcher may restore `-1` only with that saved
target, no active cap and no dependency on the global fallback.
[Return](../runtime/scripts/oneios_return.sh) stops the watcher before zygote,
releases floors to `cpuinfo_min_freq` and `cpufreq_min_limit=-1`, then restores
saved ceilings for `clocks-top=oneui` or releases marked hardware ceilings
(`control/base/clocks-release`). An unresolved takeover CPU cap can trigger
[recovery](../oneos/recovery.md). Leave thermal zones untouched. Only the external
[switch](../runtime/scripts/oneios_switch.sh) and return scripts acquire and release
`oneios_session` and `oneios_return` via `/sys/power/wake_lock` and `wake_unlock`.
Never let xnuhost or its helpers write there.

**Why release floors?** On SM-S918B (One UI 9, 2026-12-29), restoring transient
limits pinned policy 0/3/7 minima and maxima at 1555200/1286400/1593600 kHz
of 2016000/2803200/3360000. The phone confirmed floor release. Restoring from
a throttled ceiling still needs device evidence. [Host fixtures](../runtime/scripts/test-cpu-cap.sh)
exercise the clock and cap logic.

### S24 Ultra thermal measurements

Hosted XNU, 2026-11-12, runtime 0.1.7-dev, `kernel.kc` 9476a867. USB power,
10 s samples before the thermal bridge. The 81 thermal zones stayed active,
including X4 and DDR trips at 90 °C, GPU at 95 °C, core pause at 108–110 °C
and XO at 78/80 °C. There was no dedicated skin zone.

| | One UI, screen on, between sessions | session 3, boot to lock screen (08:43-08:48) | session 4, lock screen after boot (08:52-08:56) |
|---|---|---|---|
| CPU zones (hottest) | 33-46 C | 55-82 C | 60-77 C (boot: 94.6 C) |
| GPU zones | 30-35 C | 46-56 C | 50-60 C |
| board (`sec-ap-thermistor`) | 29-35 C | 44-50 C | 48-55 C |
| case (`lrp`) | 29-33 C | 37-39 C | 40.7-43.2 C, still rising at 4 min |
| battery | 26-30 C | 33 C | 36-37 C |
| GPU clock | 231 MHz | 231-1000 MHz (1000 most of the time) | 231-1000 MHz |
| CPU in use (800 = all cores) | 30-240 | 360-530 | 300-500 |
| xnuhost / the whole session | - | 235-410 / 300-480 | 240-420 / 300-500 |

On a still lock screen, vCPU threads consumed 281% versus guest processes at
80%. CPU 2 emulated 104 million trapped instructions in 400 s. A trace on
0.1.7-thermal identified 115 million `dc cisw` traps in about 3 min. XNU's
`cpu_idle` → `platform_cache_idle_enter` → `FlushPoU_Dcache` traversed 256 sets
× 4 ways per idle entry. The host process needs no physical cache flush.
`setway-skip=1` advances to the last operand on the first trap.

| Lock screen, after the first frame | One UI, screen off (09:13-09:18) | A: one trap per line (09:22-09:24) | B: setway-skip (09:31-09:35) |
|---|---|---|---|
| CPU in use, the phone (800 = all cores) | 40 | 480 | 334 |
| xnuhost / the whole session | - | 334 / 409 | 197 / 264 |
| vCPU threads (`thermalctl top`, 30 s) | - | 310% (`xnu-cpu2` 62, `cpu3` 54, `cpu0` 54, `cpu1` 54, `cpu4` 40, `cpu5` 24, `cpu6` 14, `cpu7` 8) | 233% (`cpu0` 56, `cpu1` 56, `cpu2` 38, `cpu3` 32, `cpu4` 22, `cpu5` 14, `cpu6` 9, `cpu7` 5) |
| `dc cisw` traps per flush | - | 1024 | 1 (192,940 flushes in 4 min) |
| CPU zones (mean) | 38.3 C | 50.1 C | 44.4 C |
| GPU zones | 36.2 C | 42.6 C | 38.9 C |
| board thermistor | 35.5 C | 40.5 C | 37.8 C |
| case (`lrp`) | 34.3 C (cooling from bringup's session) | 35.3 C | 34.4 C |
| GPU clock (mean of samples) | 231 MHz | 441 MHz | 417 MHz |
| battery current | about 0 mA: on USB and full, so not the phone's draw | same | same |

Both short runs inherited 1689600/2035200/2035200/2035200 kHz CPU ceilings
and a 500 MHz GPU ceiling. They measure CPU costs, not steady case heat or
unplugged drain. Six traps per idle entry remained, plus about 2900 interrupts/s.
E vCPUs handled 1.5 million task traps each versus 0.3 million on a P vCPU.
[Initial measurements and clock evidence](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/hardware-power.md#L205-L289).

### Diagnose sustained load

1. Compare `thermal: 30 s` host system time with swap and charger current.
   [9f6dc38](https://github.com/akshaynexus/OneiOS/commit/9f6dc38) recorded
   +12190/+10291 swap pages in/out in 5 s at +6060 s, 226% system, 167% user,
   xnuhost 148–155%, cell 40.3 °C and charging. Hosted RAM must stay locked.
2. Compare `oneios-cpu` and `oneios-cpu-sys`. High backboardd system time can
   include faults, IOKit and swap calls. Check `oneios-display:` for BGRA versus
   half-float `RGhA`. The historical 1440×3120 CPU conversion followed
   `waitForGpuWork` (100 µs intervals, 200 ms limit). Check `display:` copy timing.
   High user time points instead to Core Animation, translation or command
   construction. Symbolicate existing samples with `oneios-tool sym`.
3. Distinguish the Spotlight app from `com.apple.searchd` and
   `com.apple.spotlight.IndexAgent`. Persistent launchd changes affect future
   boots and indexing. See the [original hypotheses](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/hardware-power.md#L91-L123).

Six S24 Ultra sessions on 0.1.57 (2026-12-02 to 03) reached 700–745% host CPU
(340% system), 290–390% xnuhost, 94–96 °C junctions and 37 → 50 °C case.
Across 901 CPU windows backboardd averaged 90% of one vCPU. cameracaptured
averaged 68% over 205 windows. `kernel_task` peaked at 307–794%. One 10 s
window spent 1052033 µs on 17139 faults. Swap usually stayed below 300 KiB/s
with a 6.4 MB/s burst. Logs recorded 50 nominal-to-heavy transitions and
15 sleeping entries versus 12 exits at 60–90 s intervals.

An experimental comparison could evaluate trip-based SoC thresholds with
two or three samples and a 120–180 s dwell. Compare `bounce:`, host steps,
heavy duration, case slope and peak at equal throughput. Keep S24 Ultra
defaults until [device A/B validation](../CLAUDE.md#verification).
[Regressions and trial criteria](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/hardware-power.md#L164-L206).

## OLED lock fades and Always On Display

The [native framebuffer](native-runtime.md#always-on-display-on-existing-v54-and-v68-registries)
keeps the last surface and accepts clock frames while locked. Guest VSync drops
to 1 Hz, clock updates skip interactive hints and [idle motion streams pause](hardware-input.md#native-motion-during-always-on-display).
The [brightness bridge](../runtime/bridges/brightness/README.md) retains a lit
wake target through late fade events. It leaves the panel's LTPO policy alone.

On SM-S928B (24B156, runtime 0.1.110), linear 232 followed the power-key press by 1.041 s,
then AOD started at +3.178 s for 48.349 s. No log established final luminance.

| Host replay | Expected result |
| --- | --- |
| S24 Ultra 1–12750 and S23 Ultra 1–612 | On S24 Ultra, default 4096 slider limit gives 51. Linear 232 maps to 46. Late zero or rounded 1 preserves the dim value. Off sets 1. |
| Short OLED 1–127 | When the default would round to the floor, use the first distinct step if ≤1% of range. Dim to 2. Honor explicit limits including a temporary cap of 0. |
| UTF-8 or unknown model | Skip incomplete characters safely and detect `vrr_lfd`. `SAMSUNG_PLS_LCD_1080P` must stay LCD while `Samsung_AMS643YE01` matches OLED. |
| LCD or `ONEIOS_AOD=0` | Ignore late clock updates. Restore the saved wake value (25500 in the replay) instead of 91. |

These cases have host coverage. On device check a readable clock across the
minute boundary, wake by tap and power key, brightness restoration and
blanking when Settings disables AOD.

### S24 Ultra idle measurements

On [Boot 33](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/hardware-bluetooth.md#L651-L675),
`oneios-tool phone ikernel diag` reported SDE at 119.7 FPS active and
119.9 on wake. Dimming lasted 30.234 s. Two one-second AOD samples each
showed no new frames and the same last retirement timestamp. VRR `120 1`,
ALPM 0, normal LFD range 1–120 Hz and a lowest 1440p KMS mode of 10 Hz
do not measure internal panel refresh. Pre-lock SoC samples were 59.4,
52.1 and 49.8 °C. After 75 s of AOD, `cpuss-0` measured 39.3 °C and
case 35.6 °C. Workload and sensors varied. See [idle CPU](hardware-bluetooth.md#s24-ultra-boot-32-bluetooth-and-idle-load).

Boot 34 requested linear levels 19148 and 1575 within 1 ms. The
[brightness worker](../runtime/bridges/brightness/README.md) coalesces
eligible levels within 8 ms while applying power and thermal caps
immediately. The paired-update regression expects one panel write.

### S24 Ultra panel policy, Boot 35

On 2026-12-14 the SM-S928B requested dimmed AOD at 319946.659 and woke at
319985.657. The SDE one-second samples showed zero new frames while locked,
119.8 FPS after wake and zero again during the second lock. The GPU log
recorded one present in 48.03 seconds at 320184.455. All three snapshots
showed `vrr=120 1`, `alpm=0` and normal LFD limits of 1–120 Hz. **Physical
1 Hz remains unverified.**

The loaded Samsung `msm_drm.ko` matched the local firmware module by GNU
build ID `cb7b050b2ffb62f3adbe083ca58312ef9f0fab44`. Its `vrr_show` reports
the configured mode. `vrr_lfd_show` calls `ss_get_lfd_div` to calculate limits
for normal, LPM and HMD separately. The full client dump showed an empty
`disp` block and `aod` requesting `scalability=6` in normal scope. There was
no display-client cap to clear. The store parses `min=` and `max=` and has
no parser for the legacy divider keys. The runtime leaves this interface and ALPM
alone. `te_check` samples a GPIO and exposes no panel data-refresh counter.

For physical confirmation, use a documented panel counter that counts pixel
data refreshes during self-refresh, or a calibrated external measurement.
For an optical test, record a static lit patch with a fast photodiode and
oscilloscope across active display, settled AOD and wake. First validate a
refresh-specific signal against known rates on the same panel, separating
it from PWM and skip-frame emission. Require repeated approximately one-second
intervals during a stretch with no host presents. If the signal cannot
distinguish refresh from emission, the result is inconclusive. See the
[LTPO refresh and skip-frame measurements](https://www.nature.com/articles/s41598-025-96847-1).

Boot 35 delivered one transition twice through IDPW and `brightness.sock`,
in both orders. Coalesce AOD entry, compare wake limits in panel units and
keep repeated On events for touch. Host tests cover the change. Check one
`brightness: iOS's display aod` per lock and a 120 Hz request on wake.

### Related device evidence

- On [Boot 38](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/hardware-power.md#L389-L405), compare [modem lifetime](cellular.md), [the rear camera group](port-handoff/boot38-camera.md)
  and [AirPlay multicast](airdrop.md#boot-38-and-multicast-membership) separately.
- S24 Ultra `oneios-tool phone ikernel transitions` uses `sec_touchscreen` axes
  0–4095 and slot-zero tracking IDs 31000–31063. Compare accepted monotonic
  touch timestamps and indices with the existing thermal samples.
- [Fold5 #444](https://github.com/akshaynexus/OneiOS/issues/444), SM-F946B
  `q5q` on 24B156, report 48. Host-tested fixes include the camera provider
  retry, microphone FIFO lifetime, Skywalk user pipes for pairing, Qualcomm
  DSPP PCC V5/V4/V3 fallback after CTM (S3.15, reset blob to 0 before
  `DROP_MASTER`), `ikernel-swap-pacing=1` (`0` rolls back), global clock
  latch recovery and profile visibility. Verify `galaxy-fold5` selection,
  front/rear and torch after open, one mic start, no pairing crash, PCC
  identity on return, nonzero `paced` without 20–380 ms ramps, and `-1`
  after camera use when cool. [Exact repair and verification record](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/hardware-power.md#L414-L453).
