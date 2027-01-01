# Hosted XNU performance and test evidence

Use the [boot guide](booter.md) for current operations and
[device results](../README.md#devices) for support. Historical tests below
include the retired C host and the [Rust port](../runtime/RUST.md).
Compare identical workloads on the same architecture. Host measurements cannot
establish phone performance. Run QEMU boots only on explicit request.

## Read the counters

For one saved session, compare `oneios-tool log perf LOG` with
`oneios-tool log cpu LOG` and `oneios-tool log display LOG`. Match intervals,
including the foreground action and the thermal state. [Host counters](../runtime/xnuhost/src/perf.rs)
use four histogram buckets per power of two. `perf-log` defaults to 30 seconds.
Zero keeps only cumulative reports at stop and SIGQUIT.

| Report | Interpretation |
|---|---|
| `perf:` | Counts traps by kind, futex sleeps and wakes, carried or ordered maps, queued or ordered unmaps and timer requests reaching the host |
| `up` / `down` | Trap handler copy and handoff to vCPU / release to handler wake. A syscall or fault needs both |
| `kernel:` | Work after that trap to this vCPU's next user entry, excluding idle. A blocking syscall can include a switch to a different thread |
| `release:` | Placement, clamps and queued work before release, outside `down`. Counts requested affinity changes and cross-cluster requests |
| `queue:` | Merged operations, redundant raises skipped, direct kicks and clamp updates on vCPU and task threads |
| `cpuN:` | CPU time of the Linux vCPU thread versus wall time in kernel, `thread_run` (including handoffs) or idle. Last host CPU comes from `/proc/self/task/TID/stat` |
| `host_wait%` | Runnable wait from `schedstat`. A vCPU once reported 94% kernel wall time while consuming 44% of one core |
| `qos:` | Share of wall time in realtime, UI, default and background turns for each vCPU |
| `thermal: … clocks:` | Policy busy share from `/proc/stat`, residency from `time_in_state`, mean MHz and time at top or below half. Compare with thermal limits |

Correlate with the kernel's [trap accounting](../kernel/patches/oneios-hosted/notes-initial.md)
and [RPC and wake metrics](../kernel/patches/oneios-hosted/notes-services.md#interrupt-delivery-and-rpc-time-0081).
A vCPU's trap totals cannot identify an IPC sender. A runtime affinity request
cannot establish that Linux migrated a thread.

### Compare an authorized device run

1. Keep kernel, image, workload and thermal starting conditions comparable.
   Record `oneios-tool phone cpu` before and during the session. Check cpuset,
   allowed CPUs, actual vCPU threads, governor, boost and capped domains.
   On an eight-core S24 Ultra, `0-1` alone excludes the big cores.
2. Use the same 2 minutes at the lock screen, 60 seconds scrolling Settings
   and 60 seconds typing. During the same scroll, capture a bounded trace with
   `oneios-tool phone cpu --trace 30 --out scroll.pftrace`. The 32 MiB Perfetto
   ring can include process names. Keep it private. Compare wake-to-run delays,
   migrations, clocks and idle time where supported by the host kernel.
3. Match 30 s windows. Compare `oneios-perf: pmap:` and `0075:` fills with
   queue joins, host system CPU, skipped signals, clamp counts, temperature and
   clock residency. `oneios-cpu` totals should stay within 800% on eight cores.
   Check frame times, flushes and input response before crediting a CPU saving.
4. Verify [return and recovery](booter.md#boot-or-diagnose-an-existing-installation).
   Report device observations separately from synthetic benchmarks.

## What affects handoff cost

The [task protocol](booter-machine.md) uses a shared trap page. Each side sets
a sleeping flag before waiting. The peer wakes only a sleeper. Preserve the
barriers in [the stub ABI](../runtime/abi/src/stub.rs). A single-core pin makes
a handoff a local switch. Cross-core wake may require an IPI and idle exit.

- With `spin-host` and `spin-task` unset, a multi-core mask permits up to 16 µs
  of spin only after a hot turn of at most 100 µs. Single-core, idle and longer
  turns avoid it. Explicit 0 disables spin. On a shared core, adding 20 µs per
  side raised null-call p50 from 3.2 to 42 µs. Separate cores reached 1.8 µs.
- `copy_state` copies aligned x0–x30 and V0–V31 blocks with four scalar
  registers in 32-byte chunks, then 8-, 4- and 1-byte tails. The stub must
  avoid SIMD register clobber and an external `memcpy`. Boundary and
  `PROT_NONE` tests cover the changes from YMGPwcca/OneiOS `7a239ff7` and `e6457490`.
- A raised line needs one kick per release. [`thread_run`](../runtime/xnuhost/src/task.rs)
  publishes PID, TID and a unique release number shifted left one bit. The
  first raiser or vCPU timer to claim bit 0 sends the kick directly. A changed
  release or failed `tgkill` falls back to the vCPU signal, clearing a failed
  claim. A late kick waits behind the handler's signal mask and may produce a
  harmless interrupt at the next release.

### Map and unmap ordering

`map-defer=1` queues up to 256 operations per task. A release carries work in
`XS_OPS_OFF` or the next service-thread order drains it first. Reads and writes
also drain pending work. The queue lock stays independent from the order lock.
Blocking new maps on earlier releases once cost about 100 µs per fill while
holding the kernel TLB lock. Failed deferred maps log the address and protection.
The next access can fault and refill. `map-defer=0` orders each map and unmap.

1. Treat `task_unmap` as a TLB flush. Queue only while no task thread is
   released. A release increments `running` before reading `npending`. An
   unmap publishes its entry before reading `running`. Sequential consistency
   ensures one side observes the other. With a running thread, restore any
   previous merged entry and order immediately. A full queue also forces an order.
2. Hold the order lock and set `unmaps_out` until the carrier completes
   unmaps. Other releases and `task_read/write` must wait to avoid access to a
   freed or reassigned page. Map-only batches allow concurrent releases.
   In `a97687f`, omitting that wait exposed the old page in 40–60 of 200 rounds.
   The regression test uses two vCPUs, 128 maps and an unmap carried by a
   release or an order. Both loads must always fault.
3. `XsOp::queue_join` looks only at the last entry. Merge adjacent virtual and
   backing ranges in either direction with identical protection and checked
   arithmetic. Keep the larger compatible contained map. Merge adjacent or
   overlapping unmaps. For identical ranges the latest operation wins because
   `MAP_FIXED` replaces the old mapping. A joined unmap needs no second
   `npending` store. `MAP_POPULATE` avoids a second Linux fault on retry.
4. After `XS_HOST_OPS_ACK` reread `to_host` before another wait or signal.
   This catches traps published during retirement. Defer the TID load until
   a clamp change. Use 32-bit placement epochs so 256 thermal steps cannot
   alias the previous placement.

Queue and scheduling changes incorporate YMGPwcca/OneiOS `72a54f6b`,
`45e51953` and `5b764230`. See [hosted map accounting](../kernel/patches/oneios-hosted/notes-startup.md#cpu-gpu-and-performance-accounting-0075)
for the kernel side.

## Placement and clocks

[CpuPlan](../runtime/bridges/cpu/topology.rs) reads CPU 0–15 by name, including
capacity, frequency domains and tables, boost frequencies, caps, MIDR and caches.
The [session bridge](../runtime/xnuhost/src/session/bridges.rs) logs the host CPU
represented by each vCPU. An A720 needs its own clock table, even when the same
P cluster includes an X4. Check `cpufreq/boost` and `scaling_max_freq` before
assuming the advertised maximum is attainable. One early X4 table ended at
3,052,800 kHz and omitted boost entries.

The hosted BCM2837-based XNU build lacks `HAS_CLUSTER` and `HAS_MCORE`.
`ml_parse_cpu_topology` reads `cluster-type`, `reg` and L2/L3 sizes, but groups
by P versus other. `hw.nperflevels` exposes P as level 0 and E as level 1.
A third performance level would need kernel support. See
[cluster scheduling](../kernel/patches/oneios-hosted/notes-startup.md#cluster-scheduling-0085-0089-0091)
for completion, migration and pullback rules.

| SM8650 host CPUs | Cores | Guest class |
|---|---|---|
| 0–1 | A520, 2.27 GHz | E |
| 2–4 | A720, 3.15 GHz | P |
| 5–6 | A720, 2.96 GHz | P, keeps UI work from queueing on just four P cores |
| 7 | X4, 3.39 GHz | P |

- `cpu-pin=1` normally places the vCPU, released task and service-thread work
  on the same planned CPU. With insufficient cores after a thermal step, share
  the mask. Value 0 allows the cluster mask, 2 also pins without a CPU plan.
  For `EINVAL` due to isolation, retry the cluster mask, then all planned CPUs.
  A restrictive Android cpuset still wins. Keep any cpuset changes in the
  switcher. xnuhost must remain in its cgroup.
- `cpu-fast-first` orders P vCPUs by speed because XNU often fills low indices
  first. `cpu-pin-core-ctl` retains individual pins despite Qualcomm isolation.
  These settings override `ONEIOS_CPU_FAST_FIRST` and `ONEIOS_CPU_PIN_CORE_CTL`.
  Use 0 to opt out. [Host profiles](../runtime/bridges/hw/host_device.rs)
  include both on SM-S928B, fast-first alone on S26 Exynos and
  `ONEIOS_CPU_ALL_P=1` on S25 Ultra to prevent lending Oryon cores as E.
- On SM-S928B, boot 11 with both placement changes cut first frame from 79 to
  44 s, IRQ CPU from 47–64% to 12–25% and Wi-Fi ring-full drops from 4 to 0.
  Active scroll reached 45–49 fps, p50 10.5 ms, mean touch read 48–86 µs.

### Work-based clamps

In a runtime 0.1.19 session, all vCPUs received a 1024 boost for 470 of 651 s.
Host load reached 637–760% of 800% and SoC temperature reached 92–98 °C in
14 of 21 windows. Default-class daemons inherited boosts, idle vCPUs retained
them and GPU requests raced guest `SET_PERF`. Separately, a background maximum
of 512 slowed widget extensions ([#57](https://github.com/akshaynexus/OneiOS/issues/57)).

With `uclamp-rule=work`, [xnuhost](../runtime/xnuhost/src/cpu.rs) owns the
vCPU clamp. `SET_PERF` updates the request and drm2kgsl records the boost.
At release the vCPU and task receive the relevant floor under `SCHED_OTHER`.
Thermal ceilings still apply.

| Kernel hint | Base floor |
|---|---|
| None (before 0075) | Higher of request and boost |
| Utility, background, Darwin background | Zero, no QoS ceiling |
| UI, above-UI or realtime | 1024 |
| User-initiated | Higher of 768 and request |
| Default | Request |

For a valid hint, raise to the animation boost only when the base is positive.
Round nonzero minima up in 64-unit buckets within the thermal limit.
Skip unchanged affinity and clamp syscalls, including fresh 0–1024 defaults.
An active vCPU defers downward changes for 2 ms. Idle normally clears the floor,
subject to `cpu-ui-hold-ms`. The S25 Ultra can retain a floor across WFI without
restoring a previously lowered floor. A guest kernel thread can inherit the last
turn's clamp until idle, another release or a new request. `uclamp-rule=all`
restores the earlier policy.

Compare `perf: qos:` and per-policy clocks with governor and WALT startup lines.
On S24 Ultra check policies 2, 5 and 7 against busy share. xnuhost reads rate
limits, hispeed load/frequency, target loads, `pl`, boost, RTG boost frequency,
adaptive high frequency and `sched_boost` where available. Leave tunable changes
and restoration to the switcher.

## Historical benchmarks

The [original measurement record](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/booter-measurements.md) contains the exact build combinations,
per-window counts and older test limitations. Times below are in microseconds
unless stated. Parentheses give p50 for mean measurements.

### Trap costs on arm64

Early C host on eight-core M4, Linux 6.18, 24 MHz counter, one task thread
on vCPU 0. Two runs of 40,000 null calls, 10,000 faults and 4,000 interrupts
agreed within 5%.

| Trip | Before (`cpu-pin=0 map-defer=0`) | After (`cpu-pin=2 map-defer=1`) |
|---|---|---|
| Null call, kernel to kernel | 17.0 µs (15.7-16.9) | 1.9-2.0 µs (1.9) |
| SVC to kernel / release to user | 8.5 / 8.5 µs | 1.0 / 1.0 µs |
| User-visible fault filled by `task_map` | 36.0-36.6 µs (36.1) | 4.3-4.5 µs (3.8-3.9) |
| `task_map` host call | 17.0 µs | 0.01 µs (1.9 µs on release) |
| `task_unmap` (an order to the service thread) | 17.8-18.1 µs | 3.0-3.1 µs |
| Timer interrupt of a running thread, deadline to the kernel | 31.4-39.9 µs (31.2) | 5.8-7.0 µs (2.6) |

The S24 Ultra with kernel `1e297354` and runtime 0.1.10-dev had
17,000–22,600 traps/s and two to three faults per syscall. Each handoff cost
10–12 µs p50. Kernel work took 41 µs p50 (115–130 mean) for calls and
12–20 µs p50 (60 mean) for faults. Releases carrying maps took 50–70 µs and
ordered unmaps 29–32 µs. Fault volume and kernel time dominated.

### Deferred unmaps

C host under QEMU user mode 11.1.3, four x86-64 cores and `cpu-pin=2`.
Three alternating runs against `43df9dd`, with 20,000 calls, 5,000 faults and
2,000 interrupts.

| Trip | Before | After |
|---|---|---|
| Null call, kernel to kernel | 18.8-19.2 µs (18.0-19.0) | 19.2-19.6 µs (19.0) |
| User-visible fault filled by `task_map` | 35.1-35.3 µs (34.0) | 34.1-34.7 µs (32.0-36.0) |
| `task_map` host call | 0.94-1.10 µs (0.98) | 0.94-1.11 µs (0.98) |
| `task_unmap` host call | 17.0-17.9 µs (14.0), ordered | 1.0-1.2 µs (0.98), 5,505 queued and 1 ordered |
| Timer interrupt of a running thread | 66.4-71.3 µs (26.0-27.0) | 68.4-70.1 µs (26.0-27.0) |

Fault, fill and later unmap together fell from about 53 to 36 µs of vCPU time.
A queue-locked running count added about 1 µs to each null call. The lock-free
count avoided it. A separate phone sample saw 1.47 million pageout unmap
round trips per 30 s, roughly 1.5 vCPUs. The deferrable fraction was unknown.

### Rust versus C

On six pinned i9-12900H P cores under QEMU, six alternating rounds yielded
9.86 / 9.77 µs per null call for C / Rust before the copy change. Unpinned
runs varied 10–30%, enough to explain an apparent 7% regression. Both hosts
copied about 1.5 KiB per trap one volatile byte at a time (about 9,000 instructions).
Six more pinned rounds under higher load measured aligned 8-byte copies.

| Mean | C | Rust byte copy | Rust word copy |
|---|---|---|---|
| Null call | 9.95 | 10.63 | 6.48 |
| SVC to kernel | 4.88 | 5.22 | 3.14 |
| Release to user | 5.00 | 5.34 | 3.28 |
| Host `up` | 3.27 | 3.39 | 1.93 |
| Fault | 14.7 | 15.6 | 11.1 |
| Timer interrupt | 12.9 | 15.8 | 11.0 |
| One-vCPU RPC | 19.5 | 18.3 | 12.2 |

On the S24 Ultra, one boot each with kernel `988c2a7b` and the same image
compared C 0.1.16 (`e2c013ab`) with Rust `58a378e2` from `00c174d`.
First content appeared after 51.9 / 50.1 s. The host speedup did not carry
over. Most of the 7–10 µs handoff was futex sleep and wake. Each cell below
compares C / Rust, with mean and histogram p50 separated by a slash.

| Window | task traps/s C / Rust | `up` C / Rust | `down` C / Rust | kernel: syscall C / Rust | kernel: fault C / Rust |
| --- | --- | --- | --- | --- | --- |
| 2 | 56,644 / 59,802 | 7.39/6.14 / 7.37/5.12 | 8.53/7.17 / 8.43/6.14 | 66.4/12.3 / 60.9/12.3 | 46.5/3.6 / 32.4/3.6 |
| 3 | 87,085 / 81,814 | 7.43/6.14 / 7.70/6.14 | 8.50/7.17 / 8.95/7.17 | 51.3/14.3 / 52.5/14.3 | 23.0/4.1 / 23.6/5.1 |
| 4 | 69,787 / 71,963 | 8.59/7.17 / 8.87/6.14 | 9.99/8.19 / 10.28/8.19 | 51.0/14.3 / 53.6/14.3 | 29.4/5.1 / 27.4/5.1 |
| 5 | 48,847 / 65,049 | 9.31/7.17 / 8.42/7.17 | 10.29/8.19 / 10.06/8.19 | 58.5/16.4 / 51.5/16.4 | 24.7/6.1 / 21.1/5.1 |

### Interrupts and synchronous Mach RPC

A synchronous `mach_msg2` round trip typically needs two user turns, four
handoffs, two IPIs and two idle-vCPU wakes. `ipc_mqueue_post` wakes the
server via `thread_go` and `thread_setrun`. Mach messages lack the
`thread_handoff` used for semaphores and eventlinks. The original ArmCpu path
trapped five instructions per IPI and three per timer. One 2,400 s host boot
emulated 2,293,015 IAR and 1,171,059 EOIR reads or writes.

The 0081 comparison used 4,000 client/server round trips per mode on a loaded
x86-64 QEMU host (load 30–42). Two rounds per mode, times in µs except totals.

| Mode | round trip p50 | mean | IPI sent -> the idle vCPU out of `cpu_idle`, p50 | 4,000 round trips |
|---|---|---|---|---|
| 0, ArmCpu | 485 / 672 | 2,167 / 1,742 | 21.0 / 21.0 | 8.7 / 7.0 s |
| 1, host calls (0081) | 184 / 144 | 1,323 / 1,210 | 7.9 / 7.9 | 5.3 / 4.9 s |
| 2, one vCPU, no IPI | 52 / 52 | 485 / 569 | - | 2.0 / 2.3 s |

For 8,000 interrupts, mode 0 had 16,000 IAR and 8,000 EOIR traps and 8,000
each of pending-set and pending-clear stores. Mode 1 eliminated those traps.
Both slept almost every handoff and spent 1.2–2.0 µs before release. The same
host's null call p50 was 24 µs, split about 11 up and 12 down. A phone's
36–37 µs `oneios-perf:` syscall figure measures kernel work only.

The older indirect kick path on S24 Ultra took 136 µs mean, p99 3.7 ms over
24,419 kicks in 30 s. In three alternating QEMU runs against `44d9c49`,
means went from 115/591/1617 to 104/539/275 µs. Maxima varied from
444/2262/4954 to 337/3251/1489 µs under load 14–22. The Rust test delivered
20/20 SGIs directly (111 µs mean, 342 µs max). This is host evidence.

### Combined overhead and parallelism

At `3233fed`, a 30 s phone sample included 1,021,984 user turns,
684,514 syscalls, 330,746 faults, 331,008 maps and 414,758 unmaps.
Host CPU was 482% of 800%, including 212% system. Queue joins, targeted GIC
updates, fewer wakeups and timer calls address work between traps.

On four x86-64 cores under QEMU, two eight-vCPU, 4 GiB fresh-Data runs timed
out after 2,400 s (exit 124). Baseline `1b5fb9f` used kernel `4fb7be43`.
The comparison used `0b1dad07` with partial 0075. Host load varied from 5 to
20 and was roughly twice as high for the baseline. Counts show mechanisms,
but timing cannot isolate the effect of a change.

| Metric | Before | After |
|---|---|---|
| SpringBoard started (s after xnuhost's start) | 872 | 349 |
| user stays / system calls / faults | 1,679,239 / 612,881 / 985,102 | 4,348,990 / 1,948,793 / 2,224,827 |
| vCPU thread core-seconds | 4,021 | 3,687 |
| Time per user turn | 2.39 ms | 0.85 ms |
| pmap user maps + unmaps | 1,763,898 | 4,419,042 |
| Queue joins saving one host call each | - | 1,421,798 (32 %) |
| raises of another vCPU's line / signalled / skipped (already up) | not counted (all signalled) | 1,426,233 / 806,462 / 619,771 (43 % saved) |
| timer sets / to `timer_settime` | 4,822,253 / 4,822,253 | 6,090,227 / 5,898,001 (3 % saved) |
| Fill time per attempt | 398 µs | 54 µs (14,628 fills switched out, not timed) |
| kernel entries made again unchanged (no host map) | - | 0 |

Null call, fault and interrupt p50 stayed near 19, 37–38 and 27–29 µs.
The synthetic parallel test runs 1, 2, 4 and 8 threads of one task, one per
vCPU, each doing 100 rounds of 100,000 user iterations plus a syscall before
scaling. With scale 3, eight threads took 418–474 ms before and 357–573 ms
after, versus 92–270 ms for one. Speedups ranged 1.6–5.2× and 2.2–4.4×.
This test omits XNU scheduler and lock costs.

## Test coverage and limits

Use the [host test guide](build/runtime-tests.md) for current commands.
The [ARM64 harness](../runtime/xnuhost/check-arm64.sh) has `smoke`, `check`,
`bench`, `parallel`, `rpc` and `ab` modes. Historical counts below identify
what ran at the port, independent of current test totals. The harness accepts
`BENCH_SET`, `PAR_SET`, `RPC_SET` and corresponding scale values. For `ab`
supply `XNUHOST_B` and compare pinned, alternating runs. Its test Data is
disposable. Keep it separate from installed images.

- Rust 1.100 expands certain Android thread-local initializers into functions.
  Keep explicit `const` and the five Android-only `missing_const_for_thread_local`
  exceptions for image reads, refault tracking, encoder warm-up and network
  batching. Host Clippy still checks them.
- The C baseline passed 150 loader and 149 host ASan/UBSan checks and 98
  freestanding checks. It cross-built for `aarch64-linux-android30` with
  NDK 28.2 and warnings as errors. The Rust port carried 193 loader checks into 11 tests,
  matched two refused kernelcaches byte-for-byte including exit status and
  passed 73 xnuhost tests at `8c56fa5`. Some renderer and memory tests require
  virglrenderer or `/dev/udmabuf`. `xnuhost-abi` checks header constants,
  offsets and sizes for host calls and free reports.
- [The test kernel](../runtime/xnuhost/testkernel) is `no_std` for
  `aarch64-unknown-none`, wrapped with `mkkernel` at `0xfffffff007004000`.
  It exercises loader placement, tree and arguments, timer wake and preemption
  with register preservation, virtual timer registers, CPU start and SGI,
  PSCI, RAM mappings and discard, GIC, virtqueue sector reads, text fixup,
  fault retry, breakpoints, deferred queue overflow and cross-vCPU unmaps.
- Five historical checks covered three vCPUs with 256 MiB, automatic RAM
  with 1,024 MiB held, exit 3 after nine starts, fatal SIGUSR1 status 138
  and trim/refill after 4 s idle with data preserved.
- `test_jit` checks shared-page visibility through writable and executable
  aliases. `test_jit_icache` repeats cache maintenance on previously mapped
  and untouched RX aliases. A cache-maintenance fault must classify as a read
  regardless of WnR. See [0071](../kernel/patches/oneios-hosted/notes-startup.md#jit-cache-maintenance-0071).
  QEMU user mode 11.1.3 treated `dc cvau`, `dc civac` and `ic ivau` as no-ops.
  Only real ARM64 hardware exercises the first-access maintenance fault.
  A phone log reporting a failed deferred map with `prot 7` warrants checking
  SELinux and shared executable mappings.
- The original QEMU setup skipped real seccomp traps and process-VM writes.
  A filter interpreter does not validate KMS, evdev, UID isolation or SELinux.
  Task mappings share the guest RAM backing. Treat the stub as part of the
  trusted host implementation and the guest as one trust domain.
- An unchanged EL1 kernel once reached the MMU switch, then faulted at
  `0xfffffff00719c028`. The hosted machine, [prelink](../kernel/prelink/README.md),
  [storage](../kernel/patches/oneios-hosted/0004-README.md),
  [display](booter-devices.md) and [graphics](gpu-host.md) guides cover the
  implemented paths that replaced the early bring-up checklist.

## Design and provenance

The board emulates existing UniXNU devices. Physical addresses equal mapped
host virtual addresses for startup and DMA. A factory forks tasks and a
service thread handles changes even for nonfaulting threads. Interrupted
kernel frames stay on the kernel stack for thread switches. Darling's server
requires modified libsystem_kernel calls, whereas iOS issues `svc`. Direct
virtio-gpu DRM native contexts replaced the planned KGSL proxy after upstream
measured roughly half speed. See [references](references.md).

| Source (commit) | Licence | What | Where |
| --- | --- | --- | --- |
| [DarwinBoot](https://github.com/UniXNU/DarwinBoot) `8544957`: `DarwinBoot.c`, `BootArgs.h`, `PackedRamdisk.h`, `Test/make-fixtures.py` | BSD-2-Clause-Patent | Mach-O and fileset parser, `boot_args`, trust-cache and packed-RAM-disk checks, placement order, the fixture shape | `runtime/loader/src/macho.rs`, `boot.rs`, `fixture.rs` (their heads keep the notice) |
| [UniXNU-droidvm](https://github.com/Droid-VM/UniXNU-droidvm) `f9121cd`: `ipados27/scripts/make-droidvm-adt.py` | BSD-2-Clause-Patent | the device tree that boots iPadOS 27.0.1: nodes, properties and the reasons recorded for them | `runtime/loader/src/machine.rs` |
| [ArmDTPlatform](https://github.com/UniXNU/ArmDTPlatform) `e8bd8d5`, [ArmCpu](https://github.com/UniXNU/ArmCpu) `1604083` | BSD-2-Clause-Patent | Interface requirements only. The tree satisfies `configure()`. The host emulates ArmCpu GIC registers, timer INTID 27, SGIs and PSCI `CPU_ON` | `runtime/xnuhost/src/gic.rs`, `sysreg.rs`, `cpu.rs` |
| [VirtioMmioBlock](https://github.com/UniXNU/VirtioMmioBlock) `4e1013e` | BSD-2-Clause-Patent | Interface requirements only. The register sequence of `NativeVirtioBlock::configureQueue` is the device model's test (in the test kernel and the unit tests) | `runtime/core/src/virtio.rs`, `src/virtio_blk.rs` |
| [RamBlock](https://github.com/UniXNU/RamBlock) `60a54ce` | BSD-2-Clause-Patent | Sparse seed and persistent store. The loader accepts packed `DBRDISK1` images | `src/blk.rs`, `runtime/loader/src/boot.rs` |
| iOSPlus10 `b2ffcac`: `external/slop/shim/loader.c`, `external/slop/tools/adt.py`, `docs/ios26-port-status.md` section 7 | No licence in slop. No code copied. | 608-byte `boot_args`, `xnuloader-inspect adt` behavior and global PAC key model | `runtime/loader/src/boot.rs`, `runtime/loader/src/bin/xnuloader-inspect.rs`, [task model](booter-machine.md) |
| gVisor systrap, User-Mode Linux skas | design only | the stub, trap pages, service thread | `runtime/xnuhost/stub/`, `src/task.rs` |
