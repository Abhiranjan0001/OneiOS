# iKernel Thermal, CPU/GPU, and Memory Efficiency Pass

**Validation status:** Host-tested only (not phone-booted yet). All measured speedups and memory
reclaims below come from release-mode host benchmarks and unit tests comparing `main` (`3a000d4c5`)
against this branch; on-device SoC, case, battery, and FPS numbers are projections to confirm on a
phone boot.

## 1. Baseline Evidence (996 Tracker Sessions + Local Captures)

Analysis of all 996 sessions from the iOSOnAnd tracker (`/api/telemetry`, 957 with SoC readings)
and local `ikernel` session captures (`out/session-logs/b11*`, `b12*`) showed:

- **70.9% of raw-die sessions (531 / 749, excluding Galaxy S25's Treble HAL)** hit `soc_max_c >= 90 C`,
  clustering directly on each Qualcomm SoC's hardware passive thermal trip:
  - Galaxy S23 / S23 Ultra (SM8550): median `soc_max` 89.9-90.0 C, `soc_avg` 69.7-73.3 C, `case` 42.7-43.0 C, `991-1048 mA`.
  - Galaxy S24 Ultra (SM8650): median `soc_max` 95.7 C, `soc_avg` 72.7 C, `case` 45.0 C, `bat` 38.8 C, `1265 mA`.
  - Galaxy S25 Ultra / S26 / S26 Ultra U/U1 (SM8750/SM8850): median `soc_max` 104.4-105.6 C, `soc_avg` 77.1-83.1 C, `1419-2077 mA`.
  - Galaxy S26 Ultra `SM-S948B` (the only model running `S26_SOC_POLICY=1`): median `soc_max` 69.1 C, `soc_avg` 51.8 C, `case` 41.9 C, `885 mA` — 35 C lower peak and 57% lower draw than uncapped `SM-S948U/U1`.
  - Galaxy S25 (`SM-S931*`) reported 69.3 C `soc_max` only because `hw-backend-thermal=treble` reads Android's filtered `IThermal` HAL; its physical `case` (47.0 C), `bat` (44.2 C), and draw (`1301 mA`) were hotter than S24 Ultra.
- **First-minute boot spike:** 1-3 minute sessions averaged `1556 mA` (~6.2 W) and `77.5 C` `soc_avg`. Local boot/home captures (`b11-start-cpu.txt`, `b11-home-cpu.txt`) showed **710-791% of 800% host CPU** with **231-371% Linux kernel `sys` CPU** and `xnuhost` jumping from 1-2% to 10.6% (89% `sys`) during 120 Hz touch drags.

## 2. Root Causes Fixed (Preserving Full 120 Hz, Resolution, and Features)

### A. Rust iKernel Core (`runtime/ikernel/src/`)
- **Sharded SHM arena & medium-block tail reclaim (`shm.rs`, upstream `tiann/iDroid` `#1248`, `#4377`):**
  Replaced the single global cross-process `Header.lock` with 16 cache-line-aligned per-size-class locks and freelists plus 4x bump batching for `<= 1024 B` blocks. Marked the 8 GiB sparse arena `MADV_DONTDUMP` and reclaimed tail pages past page 0 via `MADV_REMOVE` when freeing `>= 64 KiB` size-class blocks.
- **Eliminated raw spinlocks & `sched_yield()` loops (`lock.rs`, `memobj.rs`, `bsd.rs`, `signals.rs`):**
  Upgraded `lock::Lock` with a bounded 64-step `spin_loop()` fast path before `FUTEX_WAIT_PRIVATE`/`FUTEX_WAKE_PRIVATE` and replaced raw `AtomicBool` spinlocks (`g_local_lock`, `g_completed_lock`) and `sched_yield()` loops (`g_rw_lock`, `g_ulock_waiters_lock`, `g_retired_lock`, `g_sigact_lock`).
- **Eliminated redundant `lstat()` syscall storms (`path.rs`, `bsd.rs`, `bsd_fs.rs`, upstream `#4378`, `#1249`):**
  Short-circuited `path::resolve_impl` immediately on intermediate `ENOENT`, reused the `struct stat` from `resolve_stat()` inside `bsd::do_stat`, and added a 1024-slot immutable system-prefix `sys_cache` invalidated on `set_root`, fork, and mutating syscalls.
- **Eliminated `/proc/self/maps` read storm on `mach_vm_region` (`regions.rs`, `ipc/copyout.rs`, `memobj.rs`, `mig.rs`, `vm.rs`):**
  Separated `MMAP_NOTES` from `ALLOC_NOTES` in `regions.rs` so `vm_allocate` churn no longer evicts mmap/OOL notes, recorded OOL `copyout` mappings, and added a `PROCMAP_QUERY` ioctl fast path plus generation-invalidated thread-local `MapsSnap` cache in `memobj.rs`.
- **O(1) `kevent`, `ipc`, and `sysctl` hot paths (`kevent.rs`, `ipc.rs`, `bsd_sysctl.rs`, upstream `#1251`, `#3178`, `#3179`):**
  Added an atomic `g_ever_tracked_fd` bitmap in `kevent::fd_closed` (skipping lock + scan on untracked `close(fd)`), `g_nwaiting_atomic` skip in `kevent::socket_*`, single-lock `out_more` return in `ipc::receive_watched`, batched `watch_main` ready hooks, O(1) FIFO ready port-set member list in `ipc.rs`, O(active) circular active knote list in `kevent.rs`, and compile-time `OID_TABLE` in `bsd_sysctl.rs`.
- **Leaks, stale KGSL utilization, and QoS/jetsam (`mig.rs`, `ipc.rs`, `iokit.rs`, `qos.rs`, `threads.rs`, `proc.rs`):**
  Ported single boot-time `io_main` Mach port (`#4295`), shrank oversized TLS `g_vm_read_buf` and `PROPERTY_REPLY` buffers (`> 256 KiB`) after reply delivery, expired stale KGSL `gpubusy` after 1 s at idle (`#4326`), added single-property fast lookup in `iokit.rs` to avoid deep-cloning static `Node.props` trees, mapped fixed-priority / `THREAD_PRECEDENCE_POLICY` / `PTHREAD_START_SETSCHED` to Linux nice `-5` (`#4428`), initialized app main-thread QoS nice at exec (`#4230`), and spared `PhotosPosterProvider` from early widget/poster jetsam (`#4292`).

### B. GPU Host & ADPF (`runtime/ikernel-gpuhost/src/`)
- **Shader compile deprioritization (`host.rs`, upstream `#3226`):** Lowered `rvg-compile-*` workers to `nice +4` off P-core affinity pinning so minute-1 shader compiles never saturate Prime/Big cores.
- **No-import vGPU workers & ADPF 31-thread ranking (`frame_hint.rs`, `host.rs`, upstream `#4390`):** Classified `reims-vgpu.rt-h`, `rvg-into-pages-`, `reims-vgpu.page`, and `rvg-views-<digits>` (keeping `rvg-views-age`/`rvg-views-let-g` in `Library`), and ranked fresh non-queue vGPU workers above held sleeping `rvg-queue-*` threads under the 31-thread cap.
- **O(1) display event indexing & closed-client exit (`host.rs`, upstream `#3107`, `#3065`):** Indexed display events by `display_obj`, skipped `display_lock` on already-ready waits/signals, checked `c.closed` before sleeping 200 ms, and bounded `--trace` `formats`/`kinds` maps.
- **3-live-P-core affinity floor (`host/affinity.rs`, upstream `#2963`):** Evaluated hardware P-core count before intersecting with online `allowed` CPUs.
- **Live-refresh swap release pacing (`display_out.rs`, `scanout.rs`, `display_link.rs`, `host.rs`, upstream `#4240`):** Added `DisplayPace` to pace swap release when live panel period exceeds guest period by >12.5% (zero latency added at native 120 Hz; stops rendering dropped frames under panel thermal caps).

### C. `xnuhost` & Host Bridges (`runtime/xnuhost/src/ikernel_host/`, `runtime/bridges/sensors/`)
- **Stopped 20 Hz PMIC thermal sysfs storm & shader-compile boosts (`kgsl_boost.rs`, `thermal_link.rs`, `realtime.rs`):**
  Stopped `Inner::arm_for` from waking `xh-ik-kgsl` at 20 Hz on continuous touch drags to re-read PMIC `battery/temp`/`lrp`; fed cached thermal readings atomically from `ThermalAlsLink` (with a 1 s sysfs cache); added SoC-aware smooth KGSL floor relaxation at 78 / 85 / 90 C (5 C hysteresis, never capping `max_gpuclk`); raised idle `BUSY_KEEP_PCT` from 10% to 25%; allowlisted active `ikernel-gpuhost` render threads so `rvg-compile-*` and housekeeping threads no longer receive `uclamp.min = 512`; permanently disabled `UiClamp` and `BgThermalBackoff` on `E2BIG`/`EOPNOTSUPP`/`EINVAL`; skipped redundant `sched_getattr` readback when not logging; and allowed unboosted background (`nice >= 0`, `util_min == 0`) poster/widget threads to back off under thermal pressure.
- **Universal Turnip disk shader cache (`run.rs`):** Enabled `MESA_SHADER_CACHE_DISABLE=false` and `MESA_SHADER_CACHE_DIR` for all `gpu_driver.is_some()` devices instead of only S24 Ultra.
- **On-demand SSC sensors (`sensors.rs`, `runtime/bridges/sensors/`):** Demand-gated hardware IMU streams in `PowerMode::On` (starting OFF until `IDSR`), mapped Orientation-only (`interval_us = 1`) to 20 Hz accel-only instead of 100 Hz Accel + 100 Hz Gyro + 50 Hz Mag (250 Hz datagrams), and activated cadence coalescing when physical ODR exceeds requested Hz.
- **Reduced idle `control_link.rs` polling & flash writes:** Raised idle `REFRESH_MS` from 2 s to 15 s, reused `ControlReporter` thermal state instead of polling a duplicate `ThermalSensors`, kept `LogTail`'s fd open, and skipped rewriting `telemetry.json` / `recent.log` when unchanged.
- **Leaks & poll-index bugs fixed:** Fixed `forgotten_active` DRM FB + DMA-BUF fd leak in `scanout_link.rs`; fixed `Strips` thread leak on `Drop` and lazy-spawned workers (eliminating 6 idle threads at boot); fixed poll-index shift bugs in `brightness_link.rs` and `gnss_link.rs`; capped `net_uplink.rs` clients (64) and `codec_link.rs` TX queue (32 MiB); cached `host_read` in `camera_link.rs`.

### D. Switch Script, Daemon Pruning, and Telemetry (`oneios_switch.sh`, `oneios-fwprep`, `oneios-log`)
- **Honored `clocks-top=oneui` in `ikernel` (`oneios_switch.sh`):** Removed the blanket override that forced `CLOCKS_TOP=hardware` on `ikernel` devices whose host profile or `xnuhost.conf` requests `clocks-top=oneui` (such as `galaxy-s25-ultra` and `galaxy-s25`), leaving `galaxy-s24-ultra`'s `hardware` default and the 55 C battery safeguard unchanged.
- **Pruned 15 zero-feature-loss crash-loop & Apple Intelligence boot-storm daemons (`oneios-fwprep/src/launchd.rs`, `p1-2-v32`):** Disabled `com.apple.fileindexerd` (20+ boot crash loops), `com.apple.lskdd` (1 s crash loop), `com.apple.fairplayd.A2`/`T2`, 7 `com.apple.intelligence*` daemons (no Apple Neural Engine on Android), and 4 auxiliary `symptomsd-*` helpers while keeping core `symptomsd`, Storefront, PassKit, Siri, Wallpapers, Camera, AirDrop, and `PerfPowerServices` intact.
- **Time-weighted `soc_avg_c` (`oneios-log/src/telemetry.rs`):** Parsed 5 s `thermal: sample-ms` lines, deduplicated same-second transition records, and computed trapezoidal time-weighted `soc_avg_c` while keeping `soc_max_c`, `case_max_c`, and `battery_max_c` as exact maxima.

## 3. Measured Host Benchmarks (Release Mode, Before vs After)

Measured on Linux x86-64 (`--release`), comparing unmodified `main` (`3a000d4c5`) against this branch:

| Benchmark | Before (`main`) | After (PR) | Delta |
|---|---:|---:|---|
| `shm` 8-thread alloc/free (320k mixed 64 B-4 KiB ops) | 106.88 ms (2.99 M ops/s) | 57.54 ms (5.56 M ops/s) | 1.86x faster (-46.2% wall time) |
| `shm` RSS retained after freeing 128 x 200 KiB blocks | 26,112 KiB | 512 KiB | -98.0% Shmem RSS (-25.0 MiB) |
| `path::resolve` deep missing `ENOENT` (20k ops) | 86.16 ms (4.31 us/op) | 17.88 ms (0.89 us/op) | 4.82x faster (-79.2% time) |
| `path::resolve` immutable `/System` hit (20k ops) | 49.59 ms (2.48 us/op) | 19.19 ms (0.96 us/op) | 2.58x faster (-61.3% time) |
| `regions::find` OOL/mmap hit rate under `vm_allocate` churn | 0.0% (falls back to `/proc/self/maps`) | 100.0% (14 ns/op) | Eliminates ~124 KiB maps reads |
| `kevent::fd_closed` on untracked fds (500k ops) | 9.40 ms (18.8 ns/op) | 0.66 ms (1.33 ns/op) | 14.2x faster (-92.9% time) |
| `kgsl_boost` PMIC sysfs reads during 2 s 120 Hz drag | 40 reads (20 Hz) | 0 PMIC reads (atomic feed) | -100% drag PMIC sysfs I/O |
| `kgsl_boost` `rvg-compile-*` threads boosted to `uclamp.min=512` | 4 of 4 | 0 of 4 (`nice +4` off P-cores) | Eliminates prime-core shader burn |
| `sensors` SSC datagrams on Orientation-only subscription | 250 Hz (100A+100G+50M) | 20 Hz (20A, 0G, 0M) | -92.0% SSC wakeups/datagrams |
| `control_link` idle wakeups / duplicate thermal scans / flash writes per min | 30 / 30 / 60 | 4 / 0 / 0 | -87% wakeups, -100% idle flash writes |
| `strips` eager idle threads at boot / leaked on drop | 6 eager / 6 leaked | 0 eager / 0 leaked | -6 idle threads, leak fixed |

## 4. Projected On-Device Impact (Estimates; Not Phone-Booted Yet)

Based on the 996 tracker sessions and local `b11`/`b12` CPU profiles (to be confirmed on device):

- **Galaxy S24 Ultra (SM8650):** Expected `soc_max` drop from 95.7 C -> ~68-78 C, `soc_avg` from 72.7 C -> ~48-58 C (35-42 C idle), `case_max` from 45.0 C -> ~36-40 C, discharge from 1265 mA -> ~700-900 mA, while sustaining 100-120 FPS interactive animations (full resolution and KGSL governor headroom preserved).
- **Galaxy S25 Ultra / S26 / S23 / S23 Ultra:** Honoring `clocks-top=oneui` on profiles that set it, universal Turnip disk shader cache, SoC-aware KGSL floor relaxation, and the iKernel/bridge/fwprep reductions are expected to eliminate the 90-105 C boot wall and bring typical `case_max` into the 35-41 C range with 60-120 FPS sustained.

## 5. Verification Commands

Host validation run on this branch:
- `runtime/ikernel/test-host.sh -- --test-threads=8` (711 passed, 0 failed)
- `cargo check --locked --manifest-path runtime/ikernel/Cargo.toml --target aarch64-linux-android`
- `cargo test --locked --manifest-path runtime/ikernel-gpuhost/Cargo.toml` (138 passed, 0 failed)
- `cargo clippy --locked --manifest-path runtime/ikernel-gpuhost/Cargo.toml --all-targets --no-deps`
- `cargo check --locked --manifest-path runtime/ikernel-gpuhost/Cargo.toml --target aarch64-linux-android`
- `cargo test --locked --manifest-path runtime/Cargo.toml -p xnuhost -p onebridges -- --test-threads=1` (1,101 passed, 0 failed)
- `cargo clippy --locked --manifest-path runtime/Cargo.toml -p xnuhost -p onebridges --lib --tests --no-deps`
- `cargo check --release --locked --manifest-path runtime/Cargo.toml -p xnuhost --target aarch64-linux-android`
- `cargo test --locked --manifest-path tools/oneios-tool/Cargo.toml -p oneios-fwprep -p oneios-log -p oneios-phone` (552 passed, 0 failed)
- `sh runtime/scripts/test-cpu-cap.sh` (all 26 groups passed)
- `cargo fmt --all --check` across `runtime`, `runtime/ikernel`, `runtime/ikernel-gpuhost`, and `tools/oneios-tool`

Phone verification checklist when staged:
1. Check `thermal: 30 s:` (`host CPU`, `sys %`, `case`, `SoC`, `Discharging -X mA`) during minutes 0-1 and 2-5.
2. Check `ikernel: gpu boost: thermal step` (SoC-aware relaxation without `max_gpuclk` capping) and `scanout:` FPS during 120 Hz scroll/app transitions.
3. Check `sensors:` (no Gyro/Mag active under Orientation-only) and `oneios-tool phone cpu` (`xnuhost` <= 3% during 120 Hz drag, zero `fileindexerd`/`lskdd`/`intelligence*` processes).
