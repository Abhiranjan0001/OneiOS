# Hosted startup, memory and scheduling

[Hosted XNU patches](README.md) · [Series order](series) · [Original November 2026 measurements and traces](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/kernel/patches/oneios-hosted/notes-startup.md)

These records cover the 24A446 guest. The phone measurements used a Galaxy S24 Ultra. Historical
emulated PC runs help isolate causes but cannot establish phone performance or hardware behavior.

## LaunchServices and icons (0060)

A session can end during LaunchServices cleanup. On the next start a stale recovery marker can
trigger a full database rebuild, invalidating every icon even if the saved database passed 0043.

- `lsd` keeps `com.apple.LaunchServices-33554481-v2.csstore` in its container's `Library/Caches`.
  `SystemDataOnly-…` holds the system copy. `_LSDatabaseCreateFromPersistentStore` creates
  `com.apple.LaunchServices.error` before loading. It removes the marker after `_LSDatabaseClean`
  re-registers CoreTypes, extension points, canonical names and localized strings on every start.
- A pre-existing error marker forces an empty store unless `.syncInterrupted` indicates a reboot
  during save. `.dirty` marks unsaved work. A build mismatch or incomplete MobileInstallation
  results also force a rebuild.
- `ISMutableIconCache initWithURL:` checks `systemgroup.com.apple.lsd.iconscache/Library/Caches/com.apple.IconsCache/<UUID>/`.
  The folder must belong to `_iconservices` (UID 276), have no ACL and contain this build's
  `ProductBuildVersion` in `__cache_info__`. Parent ACLs are irrelevant. A cached icon's token must
  match the LaunchServices database UUID and sequence number or the agent redraws it.

Before launchd, after the app-name check (0043), icon generation check (0036) and first-boot
semaphore (0037), [0060](0060-ls-boot-state.patch) removes leftover `com.apple.LaunchServices.error`.
An in-session `lsd` crash still leaves a new marker for its next restart. `oneios-ls-recovery=0`
keeps the old marker. `oneios-store-report=0` disables both removal and reporting.

| Console prefix | Evidence |
|---|---|
| `oneios-ls:` | Saved database size, apps present versus expected and keep/drop decision |
| `oneios-ls-state:` | Size and age of `com.apple.LaunchServices*` and `SystemDataOnly-*`, including journals, protection store and markers. Check the removal status. |
| `oneios-icons-state:` | `.isdata` count, `store.index` size and age, `__cache_info__` size (−1 means missing) |

### Evidence for stale recovery

Two PC runs (8 vCPUs, 4 GiB) used copies of the same store with a stale marker. Both retained the
database with 52/52 apps. Different host loads preclude a timing comparison.

| Kernel | Observation in the guest log |
|---|---|
| Through 0058, run 10 | `found a recovery file`, empty store, seeding for UID 501. No save after 45 min, leaving another marker. |
| 0060, `22f8c09d`, run 11 | `removed (0)`, load `options: 7`, no seeding, successful save. Only 2 of 72 icon files changed. |

A separate full rebuild scanned 346 apps and 928 plug-ins in 1,454.5 guest seconds (1,439 for
system content). Even a valid load spent 26.8 guest seconds in cleanup, about five minutes on
that PC. In one interval 109 nominal 10 s CPU reports spanned 91 s of guest time. The guest
clock also jumped between boots. A valid icon store still consumed 160 CPU-s serving 72 icons.

In the busiest 30 s of a cold start the PC handled 154,027 traps (60,108 syscalls, 88,431 faults,
5,488 interrupts). Mean handoffs took 56.6 and 65.4 µs, median 10 µs each, about 19 s summed
across vCPUs. Bundle walks, metadata, localization and container queries dominated. Separate
confounders included 221,791 `rapportd` prune messages (`logd` at 30–80% CPU) and an old APFS
block-zero checkpoint with a missing object map that forced a reader fallback to apfs-fuse.

On the phone through 0058, `lsd` used 90–92% CPU at +40 and +58 s, `iconservicesagent` 115% at
+108 s. Syscall and fault p99 were 1.3 and 0.4 ms, with vCPU 0–1 in kernel code 40–45% of the time.
Per-start cleanup could explain `lsd` load. Metal pipeline cache misses are another possibility
if `_CS_DARWIN_USER_CACHE_DIR` falls back to temporary storage cleared by `dirs_cleaner`. Check
the recovery, seeding and cache evidence before attributing either symptom to a rebuild.

## Diagnostic contracts (0061, 0062, 0070, 0073)

Use these with a fix. Restore session settings afterward. [Boot options](../../../docs/booter-options.md)
describe configuration. Guest log preferences can outlive a session.

| Control | Behavior and limits |
|---|---|
| `oneios-ubt=NAME,…` | `oneios-ubt-at` and `oneios-ubt-every` are seconds from late `bsd_init` and between reports. `oneios-ubt-count=N` stops after N reports (0, default, unlimited). Symbolize addresses with `oneios-tool sym`. |
| `oneios-iokit=NAME,…` | Matches short names. Default `bluetoothd,BlueTool`, `-` disables tracing. Logs distinct requests, changed answers and repeats at 16, 64, 256, … up to 800 lines per boot. |
| `oneios-log-persist=SUBSYSTEM,…` | Default empty. Before launchd creates missing `/private/var/preferences/Logging/Subsystems/SUBSYSTEM.plist` files on Data as root, mode 0644. Sets `DEFAULT-OPTIONS` → `Level` → `Enable` and `Persist` to `Info`. Leaves existing files alone. |
| `oneios-mac-exec:` | 0073, from Musicalista-OneiOS-A56, names executable, policy and error on credential refusal in `mac_cred_label_update_execve`. The 200-line budget counts repeated errors too. |

- **Delayed network setup.** In `c1223f8`, `configd` named en0 89 s after launchd with IOKit quiet.
  A PC check of 0061 produced exactly six reports from +850 through +1,075 s at 45 s intervals.
  For Wi-Fi, `com.apple.WiFiManager` records `_CWFFilteredScanResults` exclusions including
  `maxAge` at Info. The PC simulation (`552d08f1`) logged 14 Info entries after `oneios-logpersist:`
  confirmed the write. Removing the argument leaves the plist. With authorization, remove only
  the override created for the test. Treat collected logs as private.
- **Missing transports.** 0062 traces matching dictionaries and notifications, registry paths,
  recursive property reads and planes, client class/type/open results and `CTLIOCGINFO` names
  such as `com.apple.uart.sk.bluetooth`. Check `hosted_iokit_traced()` before formatting or
  evaluating any IOKit cast or pointer. The wrappers call the original `hosted_impl_*` routines.
  `kern.hv_vmm_present` reads also report the effect of `owner-hide-vmm` (long `proc_best_name`).
  MobileGestalt's cached `IsVirtualDevice` and device-tree `/defaults/vmm-present` are separate.
- **Failed exec.** A security-policy exit in `xpcproxy` can leave a client waiting indefinitely.
  The optional `oneios-mac-exec-skip` exception is off by default. A listed executable with a
  Sandbox refusal runs unsandboxed. Other policies remain enforced. Leave the exception off
  for normal diagnosis.

## Fixed RAM and the historical give-back experiment (0066–0067)

Keep `ram-giveback=0`. xnuhost prefaults and locks RAM and sets `XH_FEATURE_RAM_FIXED`
(bit 3 of `xh_info.features`). In `3233fed` an apparently viable 6,656 MiB allocation without
the lock still accumulated 138 → 604 MiB of swap, peaking at 37.9 MB/s despite 1.9 GB of other
page cache. Sizing alone cannot prevent Samsung's host from swapping guest RAM.

0067 reads the bit once in `hosted_free_report_start`. The reporting loop stays off, 0058's
freed-first queue order and `oneios-mem:` remain, and “given back” includes untouched pages
released at startup. Expect `free pages given back to the host: no` and zero `ram_discard` calls.
Even if an older kernel or `oneios-free-report-giveback=1` requests discard, the fixed host
returns `-EPERM`. The guest restores the batch at the queue head and stops discarding for the
boot. `oneios-free-report-giveback=0` suppresses requests independently. Two 960 s PC runs with
`e128c27b` confirmed the feature handshake with and without give-back.

### How the experimental path batches pages

[0058](notes-drivers.md) issued 52,602 single-page calls for 205 MiB over 822 batches on the
phone. xnuhost spent 570 ms in them. The guest's 131,425 ms included queue lock waits,
interrupts and descheduling between calls, excluding only the inter-round sleep.

1. 0066 takes cold pages with contiguous neighbors, ahead then behind, via constant-time
   `vm_page_find_canonical`. Only host-held regular free pages above the color's keep target
   qualify. `HAS_MTE` excludes this optimization because tagged classes share the free state.
2. `oneios-free-report-run` defaults to 256 pages (1 MiB), 1 disables neighbor selection.
   `oneios-free-report-batch` allows 1,024 pages (4 MiB) subject to excess over keep. Take
   and return at most 128 pages per lock hold. Taking in spin mode prevents guest preemption
   but cannot keep the host vCPU scheduled.
3. `xh_fr_sorted_runs` heap-sorts and joins the pages, one call per run. The shared
   [run helpers](../../../runtime/xnuhost/include/xnuhost/free_report_runs.h) cover sorting,
   duplicates, batch sizing and neighbors. `oneios-mem: give-back time` splits lock wait,
   take/longest hold, host calls and return. Even `recount` CPU time includes host descheduling.

PC stress comparison (8 vCPUs, 4 GiB, fresh stores, 960 s each, `oneios-free-report-stress=1`,
`oneios-free-report-hysteresis=1`). Both reached SpringBoard. Host swap reached 1,058 and
2,181 MiB respectively, so elapsed times cannot predict phone behavior.

| Metric | 0058-style `5b823f11` (run 1, batch 64, nonspin) | 0066 `62245ded` |
|---|---:|---:|
| MiB / batches | 950 / 3,894 | 1,093 / 423 |
| Runs / mean pages / longest | 233,969 / 1.04 / 8 | 134,392 / 2.08 / 615 |
| Host call time, ms/MiB | 1.03 | 0.61 |
| Guest CPU, µs/MiB | 1,649 | 1,129 |
| Guest elapsed, ms | 49,144 | 45,497 |
| Host stretch / take / return / lock waits, ms | 41,622 / 2,982 / 4,528 / 2 | 35,348 / 3,013 / 7,131 / 1 |
| Longest hold, ms | 772 | 711 |

Per MiB, guest CPU fell 32% and host time 41%. Both runs spent about 97% of elapsed time off
CPU. Long holds remained consistent with a descheduled vCPU or swapped `vm_page` entries.

## JIT cache maintenance (0071)

WebContent in `9f6dc38` hit `KERN_PROTECTION_FAILURE` in `sys_icache_invalidate` while
`JSC::LLInt::createJSGateThunk` used a read-execute alias. A faulting `dc cvau` or `ic ivau`
reports ESR EC 0x24 with **both** CM and WnR. Using WnR alone turned the access into a write.

- `hosted_trap_access` checks CM first, even if an older stub reported `XH_PROT_WRITE`.
  `hosted_trap_fault_esr` keeps CM and WnR but reports a level-3 access-flag fault.
  `inspect_data_abort` treats CM as a read except on permission faults. `arm_fast_fault`
  still precedes `vm_fault`. Ordinary loads and stores retain permission-fault semantics.
- The kernel also runs at host EL0, so `hosted_exception_upcall` uses read access for CM.
  [The stub](../../../runtime/abi/src/stub.rs) classifies this independently.
- `fault_access_of_syndromes` and the hosted self-test cover synthetic syndromes. The PC
  passed 29 checks and reached SpringBoard in the 1,500 s run. It ran no WebContent, and
  emulation cannot trigger the hardware fault. `test_jit_icache` needs arm64 hardware for that.

## CPU, GPU and performance accounting (0075)

The staged `DroidVMVirtioGpu3D.cpp` hooks creation, deferred close and release.
`gpu/OneiOSAdreno.cpp` tracks up to 24,576 live blobs. `oneios-gpu-kinds:` and
`oneios-gpu-ages:` separate per-client/task and kernel ownership, mappable and wired
mappings by VM tag, small allocations, age and closed blobs still held.

`oneios-cpu:` divides by the actual report span. `hosted_processors_idle_mach` subtracts idle
time from aggregate capacity and `gpu/cpu_window.h` caps each process at measured busy time.
`recount` can attribute a long run entirely to the window where a thread switched out. This
previously let totals exceed 800% on eight CPUs. `oneios-cpu-sys:` reports kernel time for the
same processes. CPU reports continue on a host without 3D, where no GPU hooks fire.

In 30 s on `3233fed` the phone recorded 1,021,984 user stays, 684,514 syscalls and 330,746
faults. Read `oneios-perf: 0075:` with these corrections in mind.

- `hosted_user_stats`, audit ticks and per-call counters use 128-byte-aligned per-vCPU storage
  summed on report. This avoids shared cache-line traffic at roughly 34,000 stays/s.
- The 11.4 s of “fill” time included unsuccessful attempts preceding 281,312 `vm_fault` calls
  (22 µs each) as well as 49,701 table hits. If `thread->c_switch` changes during a fill,
  `fills switched out` counts it separately and excludes the interval from timing.
- `pmap_enter_options_addr` skips `kernel_map` for an identical valid kernel leaf before and
  after enter. The existing mapping survives, including immediate remap on flush. This avoids
  taking Linux `mmap_lock` for writing during other vCPUs' faults. A 2,400 s PC run skipped
  zero of 2,900,519 maps, so redundant entries did not explain that workload.

The reserved `xh_cpu.perf_hint` word carries thread class and utilization floor before
`thread_run` without changing the ABI. Realtime, UI and above-UI request 1,024, user-initiated
768, utility and background no floor. RunningBoard clamps and Darwin background policy feed
the hint. A former 512 background ceiling delayed `chronod` extensions and was removed.
`perf hints` counts changes.

GPU callers use `oneios_clpc_thread_role` for effective `TASK_POLICY_ROLE`, overriding Darwin
background with `TASK_DARWINBG_APPLICATION` and mapping unclassified realtime work to
`TASK_GRAPHICS_SERVER`. `oneios_clpc_frame_deadline` reads `wi_hosted_deadline` from the last
`kern_work_interval_notify`, or zero outside a work interval.

## Cluster scheduling (0085, 0089, 0091)

In `23561aa`, SpringBoard logged 90 hangs totaling 214.9 s (29 over 1 s, worst 21.08 s).
`chronod` recorded 126 widget watchdog kills. During animations, GPU work took 1.4–5.6 ms
and display posts 10–13 ms, yet frame intervals reached 43–82 ms (200–320 frames per 10 s).
The A520s (vCPU 0–1) saturated while most performance cores (2–7) were 85–99% idle.

With `droidvm-amp`, DroidVMCpufreq's original `0x188` assigns only UI, above-UI and realtime
classes to P. E had no default spill to P. Even the default-class metal2vulkan submission
worker ran on E while the render thread waited in `CA::OGL::MetalContext::flush` →
`dispatch_group_wait`. See [0115](notes-compatibility.md) for profile-specific changes.

### Complete SMP initialization (0089)

This BCM2837 board configuration omits AppleARMSMP. ArmCpu registers vCPUs and
`ml_processor_register` boots them, but ArmCpu calls `ml_cpu_init_completed` only with
`armcpu-edge=1`. Early spill setup ran before completion. Moving it to the completion hook
alone did nothing because the hook never ran.

1. `hosted_cpu_booted` counts `processor_boot` calls. After the last, if topology `num_cpus`
   equals `machine_info.logical_cpu_max`, a `MAXPRI_KERNEL` thread calls `ml_cpu_init_completed`.
   The registrar must first finish setting IOCPU state. The separate thread can wait for
   `processor_up` without blocking registration.
2. `hosted_cpu_init_completed_first` admits one caller and logs duplicates, avoiding a
   second-completion panic. `cpu_boot_timeout_secs` defaults to 10 per vCPU instead of 1
   because PSCI CPU_ON creates a Linux thread competing with One UI. Timeout still panics.
3. XNU initializes Edge defaults, processor-set parallel core/cluster limits, realtime spill
   and the powered-cores thread. All CPUs must be online and no further `processor_boot` may
   follow. Without AppleARMSMP, `ml_cpu_can_exit` is false, so every CPU stays required.
   Edge verification is advisory on this board. Sleep may now override available cores and
   recommendations use the full powerdown mask.

`oneios-smp-complete=0` restores the previous initialization path. On `988c2a7b` the phone
reported all eight CPUs booted, six E → P edges and `pcs_init_completed 1` in 10 ms.

### Spill and return policies

| Boot argument | Behavior |
|---|---|
| `oneios-edge-spill=2` (default, 0085) | After completion, allow E → P migration and stealing. Compare average scheduling latency in µs at weight 0 for fixed, foreground, user-initiated and default, 64 for utility, 1,000 for background. Prefer a free core on the preferred cluster. |
| `oneios-edge-spill=1` or `0` | 1 keeps background on E. 0 restores stock edges. P → E and realtime edges stay unchanged. |
| `oneios-edge-pullback=0` (default, 0091) | Idle E skips the rebalance IPI and can steal at the P → E weight of 64 µs. E-preferring work on P avoids compaction and running-rebalance preemption until it blocks or exhausts its quantum. |
| `oneios-edge-pullback=1` | Restore stock immediate pullback. Both modes still return P-preferring work to idle P and respect bindings, revoked edges, shared resources, realtime and stir-the-pot policies. |

On `988c2a7b`, **before 0091**, P idle time fell to 22–38%. Moving E work to P increased
power and heat. Repeated pullback from P required a signal to a busy vCPU plus
`sched_setaffinity` on each move. The host ran at 567–711% of 800%, the SoC reached 95 °C
and thermal state stayed heavy for 85 s. Keep thermal masks and battery safeguards active.

| Metric | Spill inactive | Spill active |
|---|---:|---:|
| RPC round trip | 55,786 µs | 645 µs |
| Wake-to-IPI wait | 345 ms | 4.2 ms |
| Traps/s | 17–18k | 48.8k |
| Affinity moves / 30 s | ~15,000 | 70,200 in ~131,000 dispatches |
| Kicks / 30 s | ~950 | 24,419 (136 µs mean, 3.7 ms p99) |
| vCPU futex sleeps / 30 s | ~130,000 | 1.33 million |

The 0091 build (`ca1606e5`) established host compatibility only. For a phone A/B, compare
identical screens. `oneios-perf: 0091:` counts avoided and sent pullbacks and scheduler IPIs
to idle/busy CPUs by event (bound, preempt, SMT rebalance, spill, rebalance, realtime).
Compare `release:`, `kick`, `perf:   queue:`, per-vCPU activity, frame intervals, hangs and
`thermal:`. Fewer moves are useful only if P cores still carry work.

### Fitness launch on the same phone

The dark first screen had a ready scene and no deactivation reason. Onboarding waited for
`fitcored` workout-plan, queue and subscription queries (82.3, 80.4 and 93.3 s). Wi-Fi had
no association and AppleMediaServices reported no storefront (code 205). Missing
`amsengagementd`, in-app messaging and `fairplayd` returned error 3 immediately under that
daemon policy. Onboarding appeared after the queries. Scheduling changes cannot resolve
the offline dependency.

## Silent haptics (0086)

With 0078, the Actuator ran for 61,920 periods (309.6 s) with zero samples and −120 dB RMS.
VirtualAudio could not find `oneios,xnuhost/VAD/d42_actuator_general`. The V54 acoustic ID
AID8022 supplies the stereo → `AUHapticsProtection` → mono → `AUVolumeForHaptics` chain.

Before launchd, 0086 replaces 0078's single link in
`/private/var/oneios/addons/AudioTunings/oneios,xnuhost` with a directory in the read-only
union over `/Library/Audio/Tunings`. It references sealed files without copying them.

| Entry | Target |
|---|---|
| `Haptics` | `../V54/Haptics` by default |
| `VAD/d42_actuator_general.austrip` | `../../AID8022/VAD/actuator_general.austrip` |
| `VAD/d42_actuator_general.dspg` | `../../AID8022/VAD/actuator_general.dspg` |

`oneios-audio-tunings-vad=0` skips VAD creation and leaves existing links in place.
If removing 0078's link fails, it remains usable. Later failures can leave a partial directory.
A migrated store normally creates five entries once, then zero. The original `a50202ea`
build passed host checks. Phone evidence requires `oneios-audio-tunings:` stage 5, status 0
and strip visible, no missing-strip error, Actuator-Output above −120 dB during playback,
and positive sample, motor-request and `haptics: … played` counts.
