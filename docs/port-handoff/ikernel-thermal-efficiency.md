# Native runtime efficiency measurements

[PR #508](https://github.com/akshaynexus/OneiOS/pull/508) compared Linux
release builds and tested Galaxy S24 Ultra SM-S928B. S23, S25 and S26
had host coverage only for these changes. See [current interactive power
control](ikernel-power.md) before interpreting the experimental thresholds.

## Baseline

Of 996 tracker sessions, 957 included SoC data. Of 749 raw-die sessions,
531 (70.9%) reached 90 °C. Treble filters S25 readings, so compare that
model separately. The [survey](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/ikernel-thermal-efficiency.md) reported these medians.

| Device | SoC max / average °C | Case / battery °C | Draw mA |
|---|---|---|---|
| S23 / Ultra, SM8550 | 89.9–90.0 / 69.7–73.3 | 42.7–43.0 / — | 991–1048 |
| S24 Ultra, SM8650 | 95.7 / 72.7 | 45.0 / 38.8 | 1265 |
| S25 Ultra / S26 / S26 Ultra U/U1, SM8750/SM8850 | 104.4–105.6 / 77.1–83.1 | — | 1419–2077 |
| S26 Ultra SM-S948B, `S26_SOC_POLICY=1` | 69.1 / 51.8 | 41.9 / — | 885 |
| S25 SM-S931*, Treble | 69.3 / — | 47.0 / 44.2 | 1301 |

SM-S948B recorded 35 °C lower peak and 57% lower draw than SM-S948U/U1 in this
sample. Sessions of 1–3 minutes averaged 1556 mA (~6.2 W) and 77.5 °C SoC.
Local boot/home captures used 710–791% of 800% CPU (231–371% system).
At 120 Hz drag xnuhost rose from 1–2% to 10.6%, 89% system.

## Changes and later revisions

The [original implementation notes](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/ikernel-thermal-efficiency.md#2-root-causes-fixed-preserving-full-120-hz-resolution-and-features)
map upstream iDroid changes and measurements to source.

- [Shared memory](../../runtime/ikernel/src/shm.rs) uses 16 aligned class
  locks, four-block batches through 1,024 B and MADV_DONTDUMP on the
  sparse 8 GiB arena. After [latency testing](https://github.com/akshaynexus/OneiOS/commit/874e348e28c2a62e45d6be341af2f838e0ba8c8f)
  only blocks above 1 MiB discard tail pages. Keeping smaller IPC blocks
  warm avoids TLB shootdowns and page faults. Locks spin up to 64 times
  before `FUTEX_WAIT_PRIVATE` and `FUTEX_WAKE_PRIVATE`. This replaces
  spinlocks on `g_local_lock` and `g_completed_lock` and yield loops in
  `g_rw_lock`, `g_retired_lock` and `g_sigact_lock`.
- Stop on intermediate ENOENT, reuse stat and invalidate the 1,024-slot
  immutable-prefix cache at root change, fork and mutation. Separate mmap
  and OOL notes from allocator churn. Use PROCMAP_QUERY and per-thread
  generation-checked MapsSnap.
- Use `g_ever_tracked_fd` to skip untracked closes and `g_nwaiting_atomic`
  to skip socket scans without waiters. Batch ready hooks,
  return `out_more` under one lock, queue ready port-set members FIFO, scan
  active knotes only and precompute `OID_TABLE`.
- Share one boot `io_main` port. Shrink `g_vm_read_buf` and
  `PROPERTY_REPLY` above 256 KiB, expire
  idle KGSL load after 1 s and read single properties without cloning nodes.
  Map fixed priority,
  `THREAD_PRECEDENCE_POLICY` and `PTHREAD_START_SETSCHED` to nice −5. Initialize main
  QoS at exec and spare PhotosPosterProvider from early shedding.
- GPU compilers use nice +4 without P-core pinning. Rank fresh non-queue
  vGPU workers above sleeping queues within the 31-thread ADPF limit.
  Distinguish numeric `rvg-views-` workers, `reims-vgpu.rt-h`, page and
  import workers from `rvg-views-age` and `rvg-views-let-g` library threads.
  Check the three-P-core hardware threshold before intersecting allowed CPUs.
- Index by `display_obj`, skip locks for ready events, check closed clients
  before 200 ms waits and bound trace maps. `DisplayPace` delays release
  when live panel period exceeds guest period by over 12.5%. Enable the
  Mesa disk cache with a selected driver while preserving overrides.
- Use atomic thermal readings and a 1 s sysfs cache. Gate IMU streams on
  `IDSR` and coalesce excess physical samples. Orientation-only uses
  `interval_us=1`. Reuse control thermal data and log fd, poll idle every
  15 s and write only changed telemetry and log data.
- Release orphaned DRM framebuffers, DMA-BUF descriptors and strip workers.
  Correct brightness and GNSS poll indices. Bound uplink clients at 64,
  codec TX at 32 MiB and cache camera `host_read`.
- [Launchd v32](fwprep.md#screen-service-repair) removed fileindexerd
  (20+ crashes), lskdd (1 s loop), fairplayd A2/T2, seven intelligence
  services and four auxiliary symptomsd jobs. Retain core symptomsd,
  Storefront, PassKit, Siri, wallpaper, camera, AirDrop and PerfPowerServices.
  Deduplicate same-second thermal transitions and integrate 5 s samples
  trapezoidally for `soc_avg_c`. Preserve exact maxima.

## Linux x86-64 release benchmarks

The [baseline](https://github.com/akshaynexus/OneiOS/commit/3a000d4c5bcfcc4c252181972dbfea16c7ed4e40)
predates the initial PR. The 200 KiB RSS result used experimental ≥64 KiB
tail reclaim and does **not** represent the final allocator.

| Workload | Before | Initial PR |
|---|---|---|
| 320k alloc/free, 8 threads, 64 B–4 KiB | 106.88 ms (2.99 M/s) | 57.54 ms (5.56 M/s) |
| Retained RSS, 128 × 200 KiB freed | 26,112 KiB | 512 KiB |
| 20k deep misses | 86.16 ms (4.31 µs/op) | 17.88 ms (0.89 µs/op) |
| 20k immutable System hits | 49.59 ms (2.48 µs/op) | 19.19 ms (0.96 µs/op) |
| OOL/mmap hits during VM churn | 0%, ~124 KiB maps reads | 100%, 14 ns/op |
| 500k untracked closes | 9.40 ms (18.8 ns/op) | 0.66 ms (1.33 ns/op) |
| Boost PMIC reads in 2 s at 120 Hz | 40 | 0 |
| Compilers at minimum 512 | 4/4 | 0/4 |
| Orientation datagrams/s, accel/gyro/mag | 100/100/50 | 20/0/0 |
| Idle control wakes, duplicate scans, writes per minute | 30/30/60 | 4/0/0 |
| Eager or leaked strip workers | 6/6 | 0/0 |

## Galaxy S24 Ultra takeover

SM-S928B ran V54 24B156, 1440×3120 at 120 Hz. The 287 s baseline was
interactive and discharging, initially 38.6/35.7 °C case/battery.
[0.1.114-pr508](https://github.com/akshaynexus/OneiOS/commit/8b7c8c4d9916fd510c365df666f74579d7982f3e)
started at 26.4/23.3 °C on USB at full charge and used a structured
567.6 s run. The different workloads and temperatures preclude attributing
the entire delta to code. First frame improved from 15.8 to 13.6 s.
All windows showed zero drops.

| Phase, seconds | SoC avg/max °C | Case/battery max °C | FPS median/max | Host / xnuhost CPU |
|---|---|---|---|---|
| 0.1.114, 30–287 | 70.0/92.6 | 45.3/39.7 | 86.0/119.7 | 285.9% / 8.1% (13% peak) |
| PR, 30–567 | 47.5/71.2 | 37.1/31.3 | 113.3/120.0 | 261.4% / 4.5% (6% peak) |
| Boot, 0–30 | 65.3/95.3 | 30.1/24.2 | 13.8/13.8 | 525% / 3% |
| Settle, 30–110 | 42.1/48.6 | 31.7/26.0 | 119.7/120.0 | 268% / 5% |
| Idle, 110–255 | 36.9/39.1 | 30.9/26.1 | 119.6/120.0 | 201% / 5.2% |
| Lock/wake, 255–330 | 53.9/63.3 | 33.9/28.2 | 82.5/85.8 | 281% / 4% |
| Continuous transitions, 330–525 | 55.4/71.2 | 37.1/30.9 | 105.3/114.1 | 298% / 4% |

At +21.8 s KGSL reduced the floor at 89.9 then 95.3 °C under the early
66/74/80 °C policy. Heavy backoff affected 2,570 threads. SoC reached
48.6 °C at 30 s and Full resumed at 48 s (44.4 °C), without capping GPU
maximum. [Later tuning](https://github.com/akshaynexus/OneiOS/commit/febbf518e24a13ca90cbfb419edf3bfb3f180b51)
replaced that policy and the 25% busy threshold. Fresh touch wakes the GMU
from IFPC and avoids dropping 19–22% animations to 231 MHz.

## Boot pacing and latency

[Spawn pacing](https://github.com/akshaynexus/OneiOS/commit/c09404c8e0ce0dfb027d8e97d347323b045618dd)
starts at `uclamp.max=480` for 28 s. The ordinary iKernel boot CPU ceiling
is 62% for 40 s outside the S26 SoC policy. Restore the configured ceiling
afterward. Honor `clocks-top=oneui` on matching profiles such as S25 and
S25 Ultra. S24 Ultra defaults to hardware. `ONEIOS_BOOT_CPU_CAP=0` and
`ONEIOS_BOOT_UCLAMP_MAX=0` opt out of the respective startup limits.
Always retain thermal and 55 °C battery return safeguards.

Post-boot proactive backoff uses 75/83/90 °C, 4/6 s rise/fall dwell and
10 s refresh. Restrict it to unboosted nice ≥5 background work and GPU
housekeeping. Protect foreground, posters and shader compilation.

| Metric | 0.1.114 | pr508d | pr508f |
|---|---|---|---|
| 5 s samples, first 45 s peak | 95.0 °C | 58.3 °C (1 s peak 81.1 °C at 27 s) | 54.0 °C |
| Heavy trips | 2 | 0 | 0 |
| First frame | 15.8 s | 14.4 s | 13.4 s |
| Policies 2/5/7 at top in first 30 s | 67/58/50% | 6/5/0% | 0/0/0% |
| Maximum queue/present ms | 20.2/25.0 | — | 2.47/8.04 (one paced, no timeout) |
| Idle MHz and case/SoC °C | [Partial reading](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/ikernel-thermal-efficiency.md#L139) | 231 and 32.3/35.9 | 231 (index 13) and 29.0/32.0 |

pr508e recorded 12.9 s first frame, 24.1/46.4 ms maximum queue/present
and restored all four policies to 2265/3148/2956/3398 MHz. Earlier idle
samples included 69.7 °C median and 42.1 °C without a complete GPU tuple.

Static 120 FPS still used 201–214% CPU (backboardd ~57%, GPU host ~54%).
`CA_DISABLE_APT=1` fixes display pacing. Idle downclocking remains untested.
Use the [host regression commands](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/ikernel-thermal-efficiency.md#5-verification-commands) and
[device comparison](ikernel-power.md#validation). Compare first minute and
minutes 2–5, `thermal: 30 s`, scanout and `oneios-tool phone cpu`.
Check orientation-only gyro/magnetometer inactivity and pruned processes.
