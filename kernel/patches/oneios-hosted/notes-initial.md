# Hosted application startup and trap costs

[Patch index](README.md) · [Application recovery](../../../docs/building.md#system-apps-after-an-ios-upgrade) · [Launch state](notes-startup.md)

## Missing apps, icons or input

An empty Dock or App Library can reflect four different states. Check the mounted view
before considering registration or cache changes. Preserve the installed Data store.

| Evidence | Interpretation |
| --- | --- |
| `oneios-apps:` stage 5 of 5, status 0 | [0035](0035-staged-apps-on.patch) overlays the OS volume's `/private/var/staged_system_apps` read-only on `/Applications` before Data hides the source. The seed marks migration complete and omits those 52 removable apps. `owner-staged-apps=0` disables the union. |
| `lsd's first-boot semaphore made (0)` | [0037](0037-lsd-first-boot.patch) creates `com.apple.lsd.firstboot` before launchd while the view is active. Otherwise `_LSServerCleanEphemeralMobileContainersForFirstBoot` can discard apps on non-system volumes. This follows Droid-VM's `mark_lsd_first_boot_done`. |
| `oneios-ls:` names K of M apps | [0043](0043-ls-store-keep.patch) checks each container's largest database for every `NAME.app` boundary, including names across 1 MiB chunks. `oneios-ls-keep=2` (default) keeps complete stores, 1 keeps all and 0 drops all. [0105](0105-ls-keep-plist.patch) adds 3 for 20F66, skipping bundles without `Info.plist`. [0123](notes-later.md) separately handles upgrades. |
| `oneios-icons:` generation changed | [0036](0036-icon-store-generation.patch) follows iOSPlus10's `icon_store_rule.h`. Icons drawn before GPU access or registration can remain blank because the cache keys only build and language. A mismatched `.oneios-generation-N` removes `*.isdata` from the IconsCache UUID directory and updates the stamp. A missing store stays absent. |

The kernel's `ONEIOS_ICON_GENERATION` is 1. A profile can supply `oneios-icons-generation=N`.
Change it only for a rendering change. Redrawing about 500 icons takes minutes. A registration
rebuild cost 6–11 min on the S24 Ultra. With `8eff915f`, lsd ran from +82 to +456 s and
chronod began at +466 s. SpringBoard waited for ChronoServices' synchronous extension
subscription instead of processing touch. With `1e297354` the database reported 52/52
and avoided rebuilding. An earlier Spotlight `processIdentity` assertion and missing
sealed apps were never conclusively attributed to the union.

## Launch policy and crash loops

- **App and SystemOS volumes (0032, 0047).** Neither is the root mount. The App
  cryptex daemons and `SafariConfigurationSubscriber.xpc` require a root or authenticated
  volume. The [prelink reference](../../prelink/README.md#amfi-and-launch-constraints)
  describes the narrow verified-volume check. In the 11 November 2026 S24 Ultra boot,
  `FSIOC_AUTH_FS` succeeded at +108 s and webinspectord and webbookmarksd started.
  `29bef797` later started the Safari subscriber.
- **Location (0048).** In one session locationd failed 17 times in
  `_dispatch_lane_serial_drain+0x118`. The dispatch item pointed into another worker's
  expired stack frame. A waiter leaving early is an inference. Following vphone-cli's
  `patch-locationd-cohorting` and Droid-VM's `Cohort:0` observation, the default
  `oneios-feature-off=CoreLocation/CLAutoCohort` keeps separate queues. The kernel
  writes the override before launchd under `/private/var/preferences/FeatureFlags/Domain`,
  preserving existing entries and binary plists. Check `oneios-features:` for
  `off (written)` or `named there already: kept`. New seeds carry it too. A comma-separated
  `DOMAIN/FLAG` list replaces the default and `-` requests no edits. With the override,
  locationd survived the 570 s `29bef797` session.
- **Speech extensions (0053).** axassetsd requested 84 starts of SiriAUSP, MacinTalkAUSP,
  MauiAUSP and KonaSynthesizer. launchd killed batches of four after 3–4 s, often in
  dyld, with `XPC_EXIT_REASON_EXTENSION_CHECK_IN_TIMEOUT` (namespace 7, code 3).
  Repeated every 8–10 s, these consumed the corpse limit and hid an unrelated
  Preferences watchdog report (`0x8BADF00D`). Disabling axassetsd costs downloadable
  voices, Sound Recognition, Magnifier, Back Tap and caption assets. Built-in voices
  remain. Spoken Content can still request the extensions.
- **Other jobs.** aonsensed exited without AON hardware and restarted as the
  `com.apple.proximity.launch` publisher every 10–20 s. prngseedd retried SEP reseeding
  about every 10 s (21 and 16 starts respectively on 22 November). Conversely,
  enabling analyticsd on old stores (0044) targeted a CoreAnalytics retry loop after
  brightness changes. backboardd reached 217% CPU. Even with analyticsd running at
  15–30%, the retry thread remained runnable. See [current job policy](notes-overhead.md)
  for the later defaults and existing-store rules.

## Kernel diagnostics

[0034](0034-syscall-failures.patch) leaves syscall results intact. Check each gate
**before** decoding arguments or touching user memory.

| Boot argument | Scope and limits |
| --- | --- |
| `oneios-sysfail=NAME[,NAME...]` | Off by default. `*` selects all processes. Report failed paths, `__mac_syscall` policy and call (`?` on copy error), and csops operation and size to distinguish the first short-buffer query. `oneios-sysfail-enoent=1` includes ENOENT. `oneios-sysfail-max` defaults to 800 shared lines. |
| `oneios-errno-summary=1` | Off by default. From YMGPwcca/OneiOS `3b2406bf` and `43676bb5`. Count every BSD failure by PID, call and errno in 1,024 slots with eight probes. No allocations or user reads. Log the first ENOSYS and powers of two from 64, up to 512 lines per boot. Report table overflow at powers of two. 0114 adds window totals with CPU diagnostics and perf enabled. |
| `oneios-iobusy` (0042) | Reports busy IOKit leaves at 30, 60, 120, 240 and 480 s from `bsd_init`. Set 0 to disable. `StartIOKitMatching` held the platform root until driverkitd supplied dext personalities. Unknown interfaces could wait four minutes for quiet. [Reserving en0](net/README.md) avoids that wait. |
| `oneios-perf=SECONDS` (0041, 0051) | Default 30, 0 disables. Counts user entries, BSD/Mach/platform calls, fills, VM faults, refills, interrupts, twins, maps, unmaps, copyio and lock time. Trap time runs to the next user entry or idle, excluding the blocked wait. `kernel_task` reports kernel threads by name or unslid continuation, including idle IRQs. User-trap work belongs to the user thread. |

The top 12 BSD calls and eight Mach traps use `NUMBER CALLS xMEAN_US`. Resolve
positive numbers in `bsd/kern/syscalls.master` and negative ones in
`osfmk/kern/syscall_sw.c`. Compare with xnuhost's [host costs](../../../docs/booter-measurements.md).
See [later per-CPU timing](notes-startup.md) before comparing older windows.

## TLB ordering and fault-around

- **0040** omits `platform_cache_idle_enter` under `XNU_HOSTED`. Sleeping Linux threads
  leave cache coherence to Linux. At about 600 idle entries/s, trapping `dc cisw`
  (`0xd5087e42`), CLIDR, CSSELR and CCSIDR incurred six signals per entry with
  `setway-skip` or 1,024 without. They disappeared from the phone's idle trace.
- **0045** orders fills, copies and invalidations with a `hosted_tlb_word` per user
  pmap. The kernel retains the global word. Before mapping, mark touched 32 MiB
  nested blocks under the same word (512 bits, last includes overflow). A flush checks
  the bits after changing the entry and can skip untouched tasks. Full flush clears
  them. `pmaps_lock` protects list lifetime. See [0101](notes-overhead.md) for the
  finer tracking and fan-out. ARM strips `PMAP_OPTIONS_NOFLUSH` and completes each
  page's `sync_tlb_flush`, so blindly joining madvise unmaps across pages is unsafe.
- **0046 and 0050** map valid, referenced RAM neighbors with their own permissions
  in an aligned `oneios-fault-around=N` window (powers of two through 16, kernel
  default off). Compare `filled from the tables`, `fault-around maps` and `windows done
  already`. Sixteen slots per pmap suppress repeat work until collision or overlapping
  unmap. A newly valid neighbor then faults individually. The host's separate `qlock`
  permits queueing during a prior release. Taking a queue still requires both locks.

### S24 Ultra measurements, 12 November 2026

The [original samples](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/kernel/patches/oneios-hosted/notes-initial.md) used hosted XNU and 30 s windows. Early fill times
include preemption and can exceed elapsed time when summed across threads.

| Kernel collection | Observation |
| --- | --- |
| `1e297354`, runtime 0.1.10-dev | 150–240k calls and 180–520k faults, about half table fills. BSD 75 (madvise) took about 120 µs × 35–45k. BSD 220 (getattrlist) took 250–350 µs. Mach −47 (mach_msg2_trap) took about 90 µs and −12 (mach_vm_deallocate) 100–130 µs. |
| Global lock | 0.3–1.9 million takes and 140–500k user unmaps. First window held 38% and waited 14% of one vCPU, with 27,605 fills in 77 ms (2.8 µs each). Wait grew to 41–47 s and summed fills to 44–572 s. Each remote unmap cost about 30 µs under lock. |
| `29bef797`, per-pmap locks and window 8 | Wait fell to 1.7–6.7 s across 0.7–1.1 million takes. 234,435 local unmaps and 4,400 from 49 shared flushes skipped 2,432 task visits. Repeated windows still produced 500–930k maps and 26,576 fills in 56 s (2.1 ms each versus 77 µs for a VM fault). Queue contention during 100–130 µs releases motivated 0050. |

A trap/release and an unnecessary neighbor mapping each cost roughly 40 µs.
The original estimate after 0050 was 3–5 µs for the walk and queue add, about 10 µs
for eight adds, plus deferred mapping costs. These estimates exclude hardware validation.

## Build and graphics dependencies

[0038](0038-proc-pid-declared.patch) declares `proc_pid` for RELEASE reference builds.
`vm_protos.h` declares it only in DEVELOPMENT or DEBUG. Xcode 27.2 rejected the
implicit declaration that Linux's warning suppression hid.

[0039](0039-gpu-client-list-and-texts.patch) writes `NativeAdrenoMetal.clients` at
boot from [OneiOSAdreno.cpp](gpu/OneiOSAdreno.cpp). `oneios-gpu-plugin-clients`
overrides the plug-in list only. Otherwise it follows `droidvm-gpu-clients`.
Non-backboardd clients still need the accelerator grant or sandbox permission.
Check `oneios-gpu-list:` for written, unchanged or errno. A build without the Metal
archive skips the file. No Data seed replacement is needed.

`hosted_gpu_open_note` groups plug-in markers `0x41477fff` and `0x41477ffe`
(row start) and `0x414770cc` (character) into `oneios-gpu-text:` lines for eight
processes at once. Flush at the next marker, 63 characters or one second idle.
Telemetry from `0x41478000` is excluded. Text has a separate 2,000-row budget from
the 400 open lines.
