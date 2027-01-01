# Hosted job policy and resource costs

[Patch index](README.md) · [Series order](series) · [Original November 2026 traces and comparisons](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/kernel/patches/oneios-hosted/notes-overhead.md)

## Which launchd jobs run

[Seed policy](../../../userland/config/daemons.toml) selects jobs for new stores. Hosted patches
also update `/private/var/db/com.apple.xpc.launchd/disabled.plist` before launchd on existing
stores. Changes there persist. Removing a boot argument alone need not undo an earlier edit.

1. **Enable (0044, 0083, 0092).** The built-in list restores older disabled groups `base`,
   `extra` and `signin`, plus `analyticsd`, `navd`, `duetexpertd`, `email.maild` and `fairplayd.H2`.
   0093 excludes telemetry to avoid writing the same labels twice per boot. An explicit
   `oneios-enable-jobs=LABEL,…` replaces the base list (`-` for none). The buffer is 4,096 bytes.
2. **Telemetry (0093, 0094, 0096).** By default both `osanalyticshelper` jobs and 16 other
   analytics, diagnostics and upload jobs stay disabled. ReportCrash still writes local
   `.ips` files under `/private/var/mobile/Library/Logs/CrashReporter`. The optional
   `oneios-telemetry-jobs=1` enables processing and uploads. It appends the group even to
   an explicit enable list and removes it from the default disable list. A cut list logs a
   warning. Keep the default unless the change and its privacy implications are authorized.
3. **Camera (0133).** To repair stores left by older S24 runtimes, append
   `com.apple.cameracaptured` to a nonempty enable list if space permits. Skip an exact match
   already in that list or in either explicit disable list.
4. **Disable (0053, 0125).** This pass runs last. Defaults cover telemetry and three known
   loops (`axassetsd`, `aonsensed`, `prngseedd`). `oneios-disable-jobs=` replaces that list.
   To add a label without losing other exclusions use `oneios-disable-jobs-add=LABEL,…`.
   See [0125](notes-later.md) for buffer and profile behavior.

Check `oneios-jobs:` for changes and the enable summary. A repeat boot on the same store
should report already-correct labels. The number depends on profile and overrides.
[Root-tweak tests](../../../tools/oneios-tool/crates/oneios-tweaks/tests/roottweak.rs)
compare both built-in lists with policy, including exclusions, overlaps and size bounds.

### Why these exceptions matter

| S24 Ultra evidence on 24A446 | Cause and consequence |
|---|---|
| PosterBoard waited indefinitely for a wallpaper gallery | `ATXFaceSuggestionClient` received “No such process” for `com.apple.proactive.FaceSuggestions.xpc` and never retried. Keep `duetexpertd`. Other failed lookups included `kvsd` (50), `replicatorservices` (30), Mail (27), info suggestions (10) and NFC (127). |
| After Wi-Fi joined with 0092, `osanalyticshelper` used 55–103% of a CPU for minutes | Host CPU reached 700–735% of 800%. One interval had 95,384 traps, including 70,895 faults. Local crash writing can run independently of submission. |
| With 0093, the helper still used 15–49% CPU | The same binary has a `server-init` job for Mach services and an `.agent` job using `agent-init`. A Trial namespace update (`STEEL_ROSE_CHECK_IN_COHORT`) starts the second through notifyd. 0094 covers both. |
| With both labels disabled (`e79886d9`), the helper still consumed 31–77% CPU after a crash | It crossed its 15 MB watermark and restarted at 54–85%. The sealed jetsam plist prevented launchd from honoring either entry. |

### Jetsam policy overlay (0098)

`/System/Library/LaunchDaemons/com.apple.jetsamproperties.V54.plist` on 24A446 marks
19 jobs `DisableAllowed=false`. Six conflict with the seed policy, including both helper
jobs, `diagnosticextensionsd`, `symptomsd-diag`, `OTATaskingAgent` and `mobile.softwareupdated`.
The [original survey](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/kernel/patches/oneios-hosted/notes-overhead.md#0098-disable-allowedpatch-fixdisable-allowed-2026-11-24)
lists all 19. A `disabled.plist` entry alone cannot stop them.

Before the 0031 read-only LaunchDaemons union, 0098 copies the binary plist to
`/private/var/ngpu/daemons` when changed. It renames the 14-byte key `DisableAllowed`
(marker `0x5e`) to `OneiOSDisAllow` in place. Offsets, priorities and limits stay intact.
This lets launchd honor explicit disabling for **all** marked jobs. The overlay selects no
jobs by itself and leaves the sealed original intact.

- `oneios-disable-allowed=1` defaults to V54. A product name selects its plist. The enclosing
  `sheng-gpu-addon=0` path skips setup.
- Verify `oneios-disable-allowed:` reports 19 marks renamed and 19 visible on this build.
  A write result of −1 means unchanged. Stage 4/status 2 can be valid when sealed
  `com.apple.backboardd.plist` is visible but the 0031 `org.blu-sharky.adrenoprobed.plist`
  check finds no file.
- Confirm `JetsamProperties loaded from path` in the iOS log, no ignored disabled state, no
  helper after Wi-Fi joins and continued local crash records. **`JetsamProperties not loaded`
  risks losing priorities and limits.** `oneios-disable-allowed=0` removes the overlay copy
  during setup and restores iOS rules. Check the loaded path again.

[Host fixtures](tests/test_disable_allowed.c) cover binary marks, bare bytes, longer strings,
end boundaries and XML rejection. Comparing the real 129,739-byte plist showed 266 changed
bytes (19 × 14) with only the key renamed in decoded XML. This verifies the transformation,
not launchd acceptance on a phone.

## Find the source of repeated exits (0100)

Wallpaper extensions such as Mercury, Collections, Aegir, Rhizome, Weather and Unity2025
restarted every 7–22 s without touch input, each using 50–206% CPU. There was no matching
trap, jetsam kill or watermark. The original evidence did not identify the killer.

`oneios-kill:` in `kern_sig.c` reports the first 600 cross-process terminations per boot,
then a limit notice. `terminate_with_payload` (including `terminate_with_reason`) reports
caller, target, reason namespace, code, flags and up to 80 bytes of caller text. Single-target
`kill(2)` with SIGKILL reports sender and target. Self-termination is excluded. Treat text
as private. Decode `sys/reason.h` namespaces 15 (RunningBoard), 10 (SpringBoard), 7 (libxpc)
and 20 (watchdog) before attributing an exit. The initial 0098/0100 build passed host checks.

## Attribute kernel callout CPU (0095)

A `kernel_task` thread name identifies a group shared by Mach timers, BSD `timeout()`,
IOKit power management and kext callouts. On the phone `thread call high #2` consumed
26,553,870 µs in 30 s (88% of a vCPU). Other windows reached 14.73 and 27.75 CPU-s.

`thread_call_thread` samples CPU and wall time around each callout. The lock-free 256-slot
table uses open addressing keyed by unslid function address. `table full` indicates missed
attribution. The cost per callout includes two clock reads, two local interrupt masks and
four atomic adds. `oneios-perf: thread calls:` and continuation lines rank eight functions
by CPU, giving count, mean CPU, mean wall and maximum CPU. Excess wall time suggests blocking.

Use the matching kernel and collection. `ADDR` is already unslid.

```sh
oneios-tool sym kernel --kc kernel.kc --kernel xnu.macho --slide 0 ADDR
```

### Regression safeguards

| Failure | Required invariant |
|---|---|
| `72a3e56f` panicked in `recount.c:753` after 7 s on the phone and 1.8 s under emulation | `hosted_tc_cpu_now` masks interrupts, reads `recount_current_thread_time_mach` and restores the previous state. An intervening interrupt invalidates the thread-total/CPU-snapshot pair. |
| Mask-only `39bbcfb1` failed at `thread_call_thread+0x288` after 1.6 s on the PC | Convert via `ptrauth_nop_cast(void *, func)` before `ptrauth_strip`. On a typed pointer clang emitted authentication with discriminator `0x73d8` after stripping, causing an IA failure. |
| `863495f2` truncated 25 of 49 reports at byte 255 | The serial buffer is 256 bytes. Split the summary and remaining `thread calls, more:` items into bounded lines. Long 0051 `kernel_task:` names could still run into the next report. |

[Kernel host checks](../../tests/host.sh) guard current-thread recount reads and pointer
conversions. In 25 min of PC emulation `f4aa58e6` reached launchd at +186 s and SpringBoard
at +217 s. All 49 summaries and 94 continuation lines fit. `workq_add_new_threads_call` led
36 periods, followed by `IOTimerEventSource::timeoutAndRelease`, `delayed_event_delivery`
and `filt_timerexpire`. At most 2% CPU there leaves the phone's 88% unexplained.

## Wired memory and warning order (0097)

The S24 Ultra run with `b5f5378a` had 25 MiB free, 3,195 MiB wired out of 5,302 MiB and
7–17 CPU-s of pageout scanning per 30 s. GPU-owned pages remain prepared in the client
until release. Imported ranges are also wired. At two samples, 3,133 and 3,195 MiB wired
coincided with GPU-owned/imported totals of 2,172/370 and 2,044/629 MiB. Contributors included
backboardd (917 + 300 MiB), WebKit GPU (475 + 267), widgets (179), MapKit (115),
iconservicesagent (104), SpringBoard (93) and cameracaptured (88).

Available memory later read 816–875 MiB against a 795 MiB warning threshold. Eight
`long-idle-exit` kills showed it had crossed the threshold earlier. Standard pressure
notification starts with privileged listeners, then the least important bands, largest
within each band. At 250 ms per listener a round of 150–300 takes 40–75 s. A brief warning
can end before reaching large render clients that release pooled textures, metal2vulkan
spares (`release_spare`) or NativeMetal imports (`watchImportPressure`) on notification.

`oneios-pressure-big=512` prioritizes the largest unnotified footprint of at least 512 MiB
on a rise, after privileged listeners. Each process still receives one notification per
level. Timing, thresholds and remaining order stay unchanged. Value 0 restores XNU order.

| Report | How to read it |
|---|---|
| `oneios-wired:` | `vm_page_diagnose` accounts for kernelcache, boot reservations, zone use and ten largest sites by tag, kext or unslid address. Compressor pages are separate. `unnamed` is the unassigned remainder. GPU totals from `droidvm_virtgpu_live` overlap owners, including `IOKIT` for hosted drivers. Never add them twice. |
| `oneios-pressure:` | Current level, `memorystatus_level` and available memory against warning, return-to-normal (115% of warning) and critical thresholds. The next line gives rises/falls, notifications by level, `big first`, longest round and four recent name/PID, level, footprint and age records. |

`oneios-wired-log` defaults to 60 s (0 off), sampled with `oneios-mem:`. Each report uses a
temporary buffer of a few hundred KiB and a zone walk. In a 20 min PC run (`e79886d9`), 20
reports showed wired memory rising from 178 to 529 MiB, ending with 2,804 MiB available.
No KGSL blobs or pressure rises occurred. Phone validation needs a warning, large clients
notified early, plausible `IOKIT` totals and a prompt drop in `oneios-gpu-memory:`. Whether
footprints include those purgeable blobs remains a measurement question.

## Shared-region unmap fan-out (0101)

With `e79886d9` and xnuhost `35f74348`, phone takeover used 620–724% host CPU (243–387%
system) at 94–96 °C. Every 30 s, 843,359–970,500 user maps led to 11.14–12.35 million
unmaps. Some 37,017–42,548 shared-region or commpage flushes accounted for 10.32–11.86
million, versus 492,823–983,077 task-local unmaps. Pageout scanning consumed 14.7–18.1 CPU-s.
Another 408,000–550,000 faults took the `vm_fault` path (45–49 CPU-s across cores).

0045 marked whole 32 MiB blocks. Most of the 240–290 tasks touching a libsystem block lacked
the specific page. Each reference clear (`arm_force_fast_fault`) still queued an unmap under
every marked task's TLB word. Restoring access (`arm_fast_fault` → `arm_clear_fast_fault`)
could repeat that work. 0101 makes three independent changes.

| Default | Contract and rollback |
|---|---|
| `oneios-nested-exact=1` | `hosted_nested_prepare` allocates 8,192 bits (1 KiB) per touched block from a 511-pointer task table before fill locks. Set bits under the TLB word, send unmaps only for intersecting pages and clear bits after local and shared unmaps. Free on task exit. Allocation failure or value 0 keeps coarse block tracking. |
| `oneios-upgrade-flush=0` | Keep a host mapping on a strict upgrade. Both entries must be valid and map the same RAM page with no permission loss. Only access flag, access permissions and software write bits may differ. Execute, wired, memory type and other changes still flush. The kernel pmap always flushes. Value 1 restores upgrade flushes. |
| `oneios-fill-fast-fault=1` | `hosted_user_fill_trap` tries `arm_fast_fault` and immediate refill for a data access on the current pmap waiting for reference or modified status. Instruction fetch, another pmap or value 0 uses the exception path. |

Clearing reference still removes access in every task holding the page. Clearing modified
still revokes write. A host mapping that lacks newly allowed access faults and refills.

`oneios-perf: 0101:` pairs flushes with resulting task unmaps for remove, protect, page
protect, refmod, upgrade, enter, table operations (including nesting) and other. `kept mapped`
counts avoided invalidations. `fast fills` counts successful immediate fills, `not` those still
requiring the exception path. `nested exact` includes live table and bitmap KiB.

Hardening from `YMGPwcca/OneiOS` `9d0aa6ed` (0084 portion) tightened upgrade and current-pmap
checks and tied each per-vCPU cause to its originating thread. Interrupts are masked while
setting the cause. Another thread records `OTHER`. Each flush consumes its cause, so every
[0080 run](notes-services.md#avoid-unnecessary-invalidation) needs its own `HOSTED_WHY(PROTECT)`.
These counters cannot change flushing decisions.

### Historical PC comparison

Two partial 23 min runs of the earlier implementation reached SpringBoard without panic.
The control used the three rollback values and `timer-coalesce=0`. Timer changes therefore
cannot be attributed to 0101 alone.

| Counter | Control | Defaults |
|---|---:|---:|
| User maps / unmaps | 2,725,593 / 1,180,885 | 2,745,122 / 598,940 |
| Upgrade flushes / unmaps | 492,909 / 492,909 | 0 / 0 (485,134 kept) |
| Page-protect flushes / unmaps | 1,129 / 33,141 | 1,182 / 3,947 |
| Shared flushes / unmaps | 1,338 / 35,586 | 1,342 / 3,455 |
| Fill path / `vm_fault` | 1,487,701 / 1,235,340 | 1,970,826 / 772,566 (436,286 fast, 17 missed) |
| `timer_set` / `timer_settime` | 4,433,745 / 4,207,380 | 4,455,773 / 2,950,554 (1,271,656 kept, 338,051 rearmed) |
| Live bitmaps and tables | None | 25,383 KiB |

The phone generated roughly 30 times as many shared flushes. A 30–50 MiB estimate for
300–400 tasks remains speculative. On hardware compare shared unmaps per flush, total
unmaps per map, `vm_fault` CPU, refmod share and bitmap size against wired memory. The PC
results predate hardening and cannot establish device gains.
