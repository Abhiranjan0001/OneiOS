# Hosted XNU machine and loader

[Boot guide](booter.md) · [Options](booter-options.md) · [Virtual devices](booter-devices.md) · [Native iKernel](booter-native.md)

Hosted XNU runs the kernel collection as native arm64 code inside `xnuhost`.
On the Galaxy S24 Ultra, Linux provides 39-bit user addresses, 4 KiB pages,
PAC and seccomp. The process layout separates kernel and task address spaces.

| Process | Responsibilities |
| --- | --- |
| `xnuhost` | Shared RAM, one thread per vCPU, signal and timer handling, host calls, task control, display, input and other bridges |
| `xnuhost-tasks` | Factory forked before threads start or RAM is mapped. Forks tasks without `exec` so each inherits the same PAC keys. |
| One Linux process per iOS task | Stub, service thread for mapping and thread orders, one Linux thread per iOS thread. Shared trap pages carry registers back to the host. |

## Loader

[`xnuloader`](../runtime/loader/src/) ports DarwinBoot without firmware.
[Board setup](../runtime/xnuhost/src/session/board.rs) assembles the request.

1. `macho.rs` checks offsets, segments and symbols for arm64/arm64e
   `MH_EXECUTE` and `MH_FILESET`, including the `com.apple.kernel` entry.
   XNU rebases and signs its chains after entry. The host passes the mapped
   `virt_base`, a multiple of 2 MiB from the kernel's link base.
2. `adt.rs` parses, edits and flattens the Apple device tree.
   `machine.rs` models the UniXNU-droidvm board. A shipped tree can replace
   top-level nodes and their immediate children. Keep the generated `cpus`,
   `arm-io`, `psci`, `pram` and `chosen`, adding only missing `chosen` properties.
3. `boot.rs` checks sidecars and lays out the kernel, `boot_args`, tree,
   packed `DBRDISK1` RAM disk, trust caches, GPU add-on and root policies in
   that order. It fills the memory map. The command line includes its NUL
   in 608 bytes (legacy), 1,024 bytes (Darwin 23+) or 4,096 bytes (hosted
   patch 0130, `_oneios_boot_line_length`). In the last layout, `bootFlags`
   starts at `0x1070`, `memSizeActual` at `0x1078` and the tree 8 KiB after
   the start of `boot_args`.

### Device tree and identity

| Node | Contents and consumers |
| --- | --- |
| `/chosen` | 256 seed bytes, CHRP NVRAM proxy, DRAM, security properties, root matching, MAC addresses. `/chosen/xnuhost` describes the hosted vector and display. |
| `/cpus`, `/psci`, `/options`, `/buttons`, `/bluetooth` | CPU topology, startup, firmware settings and input identity |
| `/arm-io` | GICv3, `wlan`, `uart0` and [virtio windows](booter-devices.md#board-and-interrupts) named for the matching drivers |
| `/product` | Supplied identity without exclaves, or generated product. `artwork-scale-factor` follows the UI. `astc=0` removes APPLE2 and MTL2,2 from the graphics fallbacks. |
| `/defaults` | `kern.maxvnodes = dram_size / 65536 + 1024`, task limits and iPhone18,2 I/O throttling. Tier 1–3 periods are 5/15/20 ms and the tier 3 window is 100 ms. Hosted disks answer `DKIOCISSOLIDSTATE` 0, which otherwise selects 40/85/200 ms periods in 25/100/500 ms windows. |

An identity tree must contain `model`, `target-type` and `/product`.
A generated product includes the phone idiom, sRGB gamut, dynamic display
mode 0 and the APPLE10 feature set. The supplied identity defaults to P3.
Without one the loader supplies `target-type=V54` so RunningBoard finds
`com.apple.jetsamproperties.V54.plist`. A missing target previously left
the file's bands and limits unused.

- **20F66 (iOS 16.5).** `RAMDisk1` aliases `RAMDisk`. The generated product
  uses the iPhone X `product-id` (`fd079b29…`) and “OneiOS guest” description.
  The synthetic serial defaults to `ONEIOS16A56` (`ONEIOS16A55` on A55).
  `ios16-serial` overrides it. `IOS16_BOOT_ARGS` supplies absent
  `oneios-hid16=1`, `oneios-grant=configd:com.apple.networking.ionetworkstack.user-client`,
  `oneios-ls-keep=3` and `oneios-disable-jobs` words for patches 0103–0105
  and 0053. Existing images need no rebuild. The extra CoreImage fixup
  makes `+[CIContext internalGLContextWithOptions:]` return no context.
  `ios16-fixup=0` or an active `OneiOSRadeonGL.bundle` with the first
  `oneios-gpu-amd-gl=1` suppresses it. See [A56](a56.md).
- **Other builds without an identity tree.** `product-id=auto` supplies
  iPhone18,2's `198f2278…` for `MGIsDeviceOfType` and CoreMotion. `off` omits it.
  With motion enabled the host also omits it if the kernel advertises the
  old `{0xff0c, 3}` Wake Gesture collection (before `6cc8538f`, descriptor
  `06 0c ff 09 03 a1 01 c0`). Otherwise `CMWakeGestureManager` could abort
  SpringBoard three times and restart the guest.
- **Session identity.** `identity-serial` supersedes the iOS 16 serial.
  ARM's `IOPlatformExpertDevice::configureDefaults` expects 8–20 uppercase
  ASCII letters or digits, NUL-padded to 32 bytes in root `serial-number`.
  The Mac split layout exposed only the last three characters on ARM.
  `identity-mlb` and `identity-model` set root `mlb-serial-number` and
  `model-number`, `identity-imei` sets `/baseband device-imei` and
  `identity-udid-version` sets `/product udid-version`. `identity-ecid` overrides
  `DATA/unique-chip-id` without rewriting it. Keep identifiers private.
  `Config::identity_line` masks them. See [userland](userland.md).

The camera helper has up to three seconds to enumerate roles before the
tree freezes (170 ms in one trace). Without a usable list the loader adds
no camera nodes. For rear and front roles it sets the corresponding u32
`camera-rear` and `camera-front` flags to 1 on `/arm-io/isp`, with no driver
match properties. MobileGestalt derives `still-camera` from either flag,
which controls SpringBoard's Camera icon. Empty `/product/camera` advertises
video. See [camera and VM visibility](booter-devices.md#bridge-selection-and-restoration).

`camera-model` overrides `/product unique-model`, otherwise the identity or
`ONEIOSV54AP` wins. The same model reaches camera, analytics, audio,
power and test clients. CMCapture strips `AP` and reads `ONEIOSV54/`,
linked by hosted 0088 to sealed `V54/`. Literal `V54AP` made VirtualAudio
select a webcam subport without a DSP chain and prevented audio startup.

Hosted 0084 keeps the MobileGestalt cache while `/chosen oneios-identity`
stays constant and removes it once per change. `identity_hash` writes an
8-byte FNV-1a value after merging the tree. It covers root properties,
`/product`, `/arm-io`, `/buttons`, `/bluetooth`, optional `/baseband`,
stable `/chosen` properties and `/chosen/xnuhost display-*`. Exclude the
hash itself, seed, DRAM base and size, pools, memory map, ASLR-dependent
vector and RAM-dependent `/defaults`. Check the 16 hex digits in `identity:`.

`memory-class` controls CoreUI's `device-perf-memory-class`. A nonempty
`ONEIOS_MEMORY_CLASS` wins. `off` preserves the identity property or its
absence. `auto` selects the largest tier fitting the advertised view or
DRAM window. Both automatic and fixed values respect Apple's class by
size (identity or class 12). Preserve the property's width, default four
bytes. Values follow 24A446's `_gThemeMemoryPerformanceClasses`, from
YumikoHayamato/OneiOS `d851adef`. Class numbers need not equal GiB.

| MiB | 512 | 1024 | 1536 | 2048 | 3072 | 4096 | 6144 | 8192 | 9216 | 12288 | 16384 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Class | 0 | 1 | 15 | 2 | 4 | 3 | 6 | 8 | 9 | 12 | 16 |

## Memory

Keep guest RAM fixed and resident. Size it for the peak task load and
preserve the host's return path. A successful allocation alone does
not establish that Linux locked the pages.

### Address space

[`mem.rs`](../runtime/xnuhost/src/mem.rs) maps the guest's executable
window at `0x2000000000 + (link base mod 2 MiB)` or retries higher.
`boot_args.physBase == virtBase`. Kernel pointers, DMA addresses and
physical addresses agree inside the window. The backing file has 2 MiB
of extra space. `fd_phys` is the aligned boundary below the window,
typically 16 KiB lower. Use `address - fd_phys` for task and kernel
mappings, udmabufs and discard offsets.

| Range | Mapping rule |
| --- | --- |
| Guest RAM window | `boot_args.memSize`, `/chosen dram-size` and `xh_info.ram_size` exclude the boot framebuffer, 8 MiB GPU response pool when allocated and 48 MiB media pool when the encoder is enabled. GPU blobs use guest pages. |
| Framebuffer | `boot_args.Video` at the top of RAM. The host shows it until the first guest frame. Patch 0020 maps it with `kernel_map` for virtio presentation. |
| Kernel virtual addresses | Reserve from the next GiB boundary after RAM to `0x3c00000000` as `PROT_NONE` (`xh_info.kva_base/kva_size`). `kernel_map` maps physical pages and `kernel_unmap` restores faults. Zones and allocators share this space, about 102 GiB with 9.5 GiB RAM. |
| Board MMIO | `[0x08000000, 0x0b000000)` physical. Try the same virtual address, fall back to another `PROT_NONE` reservation. Use `io_map` or `xh_info.io_virt`. |
| Task | Below `xh_info.user_va_limit` (first choice `0x7e00000000`, 504 GiB, lower on conflict). Only the stub's own 1 GiB region survives startup unmapping. Shared region `0x180000000` and commpage `0xFFFFFC000` use ordinary `task_map`. |

XNU page tables remain authoritative. Linux mappings act as a software
TLB, filled on permitted faults and dropped on invalidation. Tasks map
`MAP_SHARED|MAP_FIXED`. A 4 KiB host can serve 4 or 16 KiB guest pages.
`xh_info.host_page_size` records the granularity. `--selftest` rejects
host pages over 16 KiB. Many small VMAs consume `vm.max_map_count`.
The host attempts to raise it to 1,048,576 and reports the result.

The usual backing is a shrink-sealed memfd. For A55's `ram-heap=1`,
`/dev/dma_heap/system` supplies unreclaimable 4 MiB dma-buf chunks.
The system heap walks the scatter-gather list from the start for each
map. A single buffer cost 3.9 µs near offset zero and 1.1 ms at 1 GiB.
Split both task and kernel maps at chunk boundaries. The stub reads the
descriptor list at `XS_RAM_FDS_OFF`. PFNMAP cannot be pinned by `mlock`.
This backing disables memfd prefault, lock, give-back, on-demand and THP.

### Size the window

[`ram_fit_auto`](../runtime/xnuhost/src/config.rs) takes the smallest
of 90% of `MemTotal`, total minus 1.5 GiB, 64 GiB and the fit below.
Round down to 256 MiB. Auto sizing fails below 1 GiB and falls back to
4 GiB if `MemTotal` is missing. An explicit `ram=SIZE` must be 256 MiB
to 64 GiB in 2 MiB multiples. An oversized manual value can prevent locking.

```text
tasks = awake × task_cost + (count − awake) × idle_cost
fit = (MemAvailable − session_reserve − gpu_reserve − tasks)
      / (1 + (hold_percent + pagetable_percent) / 100)
```

Defaults are estimates. [Device profiles](../runtime/bridges/hw/host_device.rs)
and explicit [settings](booter-options.md#memory-policy) can override them.

| Term | Generic value and rationale |
| --- | --- |
| `ram-session-reserve` | 1,536 MiB when locking is expected, 1,792 otherwise. S24 Ultra selects 2,048 MiB. Leave room for the watcher, compositor, helpers and host cache. |
| `ram-gpu-reserve` | 256 MiB for KGSL tables and helpers. Imported blobs already count against guest RAM. |
| `ram-tasks`, `ram-tasks-awake` | 400 processes, 150 awake. `ram-task-cost` 4 MiB active and `ram-task-idle-cost` 1 MiB trimmed total 850 MiB. Disabling trim counts all 400 at full cost (1,600 MiB). |
| `ram-hold-percent`, `ram-pagetable-percent` | 7% and 0%. Holding 5,632 MiB cost 333–409 MiB extra. Page tables track live processes more closely than RAM, so task cost includes them. |
| `ram-fit-terms=old` | Historical comparison with 768/1,024 MiB reserve, 8% tables, no hold or task terms. |

For example, 8,561 MiB available with generic locked defaults fits
5,376 MiB after rounding, versus 4,608 MiB without trim. These examples
exclude S24's reserve override. Locking is expected with `CAP_IPC_LOCK`
or unlimited `RLIMIT_MEMLOCK`. `ram_lock_fit` rounds the fit down to
256 MiB steps when a lock is expected, otherwise zero.

After display connection, Android may have reclaimed stopped services.
`refresh_ram_auto` re-reads `ram-meminfo` once before mapping.
A larger fit can grow the memfd with `ftruncate` in 256 MiB steps
([#100](https://github.com/akshaynexus/OneiOS/issues/100)).
This never shrinks RAM or changes a manual size.

### Lock and release

1. With `ram-giveback=0`, the host sets `XH_FEATURE_RAM_FIXED` and refuses
   `ram_discard` with `-EPERM`. Patch 0067 skips 0058's free-page reports
   and retains its recently freed pages first. Older kernels stop reporting
   after the first refusal.
2. With `ram-prefault=1 ram-lock=1` and a size within the measured fit,
   `xnuhost-ram` (nice 19, `SCHED_OTHER`) uses `mlock` in 16 MiB steps
   during boot. It checks `MemAvailable` before each step. A low reading,
   `EPERM` or `ENOMEM` stops prefaulting. Already locked pages stay locked.
   If the first step fails, the guest faults pages in as used. Explicit
   unlocked prefault reads each host page because `fallocate` alone does
   not make holes resident for `mincore`.
3. Once prefault ends, the main thread (nice 0) checks once a second.
   Below `ram-unlock-below` (256 MiB, floor 128 MiB) it unlocks once for
   the rest of the session so One UI can return. The reserve must exceed
   that level by at least 256 MiB. A nice-19 monitor could starve behind
   eight busy vCPUs. Unlocking or a partial lock allows host swap and
   requires investigation.
4. Exit releases the lock and the last mappings and descriptors across
   host, task factory and tasks. The stop path leaves cgroup limits and
   OOM adjustment alone. Under severe pressure Linux may kill `xnuhost`
   (large RSS, observed `oom_score_adj=500`). The watcher must still
   [restore Android](booter-takeover.md).

Check `memory: fixed RAM: held and locked`, `VmLck` against the requested
size, `oneios-mem: free pages given back to the host: no`, and the absence
of guest swap or emergency unlock. A complete lock avoids expensive
`mincore` scans. Otherwise scan only the unlocked range (4.8 ms for
2 GiB on a host). Check `stopping:` after a requested return.

**Experimental paths outside fixed-RAM policy.** `ram-giveback=1` disables
ordinary prefault and lock. Patch 0058 reports only XNU free-queue pages.
`ram_discard_fd` punches host-page-aligned holes within the window
(`FALLOC_FL_PUNCH_HOLE | FALLOC_FL_KEEP_SIZE`, `-EINVAL` on bad ranges).
All mappings read zeros until refilled. A task with a queued unmap cannot
run before it drains. The [header tests](../runtime/abi/tests/headers.rs)
check the shared `free_report.h` and Rust mirror.

`ram-ondemand=1` uses that path with `mlock2(MLOCK_ONFAULT)`, including
after a punched hole refaults. Untouched pages consume no memory. File
cache can fill the window rapidly (677 to 31 MiB free in 63 seconds in
a 4.3 GiB guest). The emergency unlock and host OOM risk remain.
`ram=auto` still respects fit. Neither mode is a way to enlarge a
production session.

### Pressure and task trimming

[MemoryWatch](../runtime/xnuhost/src/session/memory.rs) samples host
memory and swap counters every five seconds. Read the signals together.

| Log | Interpretation |
| --- | --- |
| `memory: the host at the start` and `at its lowest MemAvailable` | [Host breakdown](../runtime/xnuhost/src/hostmem.rs) groups processes by anonymous memory and swap, plus page cache, slab, stacks, page tables, shmem, zram, dma-buf pools, KGSL, zone watermarks and vendor keys. Refresh after each further 64 MiB drop, with process walks at most once a minute. |
| `memory: the host is short of memory` | Below reserve or at least 4 MiB/s of swap-ins. Includes ranked consumers, live-task tables, blobs and OOM scores. The event ends after 30 s at least 128 MiB above reserve with swap-ins below 1 MiB/s. Check `oneios-tool log summary LOG` for an unresolved shortage. |
| `memory: the host swaps iOS's RAM` | Guest held minus resident exceeds 64 MiB, then each further 256 MiB. `pswpin` and `pswpout` rates cover all host processes. Compare `host-mem-log`, KGSL, faults and `thermal:`. |
| `tasks: trim:` | First unmap's before/after `VmPTE` and elapsed time, pressure transitions and 60 s totals for live, awake, trimmed, failures, freed tables and unmap time. Peak awake count informs sizing. |

With `task-trim=1` the nice-10 worker checks at most five seconds apart.
Only trim once per idle spell with no running thread. Each release updates
`last_release` and clears `trimmed`. The normal idle interval is 30 s.
Below reserve use at most 10 s until 128 MiB above reserve. If the task
wakes within twice the base interval, back off re-trimming to 60/120/240 s
at the default, capped at 120 s under pressure. Four idle intervals reset it.

Recheck `running` and `last_release` after reading `VmPTE`. At or below
64 KiB mark the task trimmed without issuing an order. Otherwise serialize
one `XS_OP_UNMAP` over `[0, user_va_limit)` after earlier
[queued maps and unmaps](booter-measurements.md#map-and-unmap-ordering).
Keep the stub and its signal stacks. Native tables and nested-region bits
remain valid. A waking task refills from its pmap. Touching 300 pages at
30 µs per fault costs about 9 ms on the phone.

- **S24 Ultra.** With reliable Linux PSI samples 1–10 s apart, less than
  1% full and 10% partial stalls, under 4 MiB/s swap-ins and at most
  256 MiB below reserve, prefer large tables then longer idle. Limit a
  sweep to 12 orders, 32 MiB freed or 150 ms. Missing or reset PSI,
  higher pressure or `ONEIOS_TRIM_PACING=0` restores unpaced reclaim.
- **S25 Ultra.** Profile-gated `task-trim-pacing` budgets four unmaps
  or 32 ms with 8 ms pauses, 16 or 100 ms with 4 ms pauses under pressure.
  Touch can defer work up to 500 ms. Unknown memory or availability at
  or below the larger of 1,536 MiB and the active emergency threshold
  removes the budget.

### Huge pages

With fixed memfd RAM and `ram-huge=1`, [`huge_choose`](../runtime/xnuhost/src/ramfix.rs)
requests `MADV_HUGEPAGE` before first touch if `hpage_pmd_size` is 2 MiB
and `shmem_enabled` is `advise`, `always`, `within_size` or `force`.
If inherited `THP_enabled` is zero, `mem::map` tries to clear the process's
`PR_SET_THP_DISABLE`. It leaves global THP settings alone. `MFD_HUGETLB`
would require 2 MiB alignment even for 16 KiB task maps.

Alignment permits one entry per 2 MiB of the kernel window, 512 times
the TLB reach of 4 KiB mappings. The fragmented task maps still need
ordinary page tables. At 5,632 MiB the window's own tables cost about
11 MiB. On a 64 MiB host test, aligning address and memfd offset changed
`ShmemPmdMapped` from 0 to 65,536 KiB and `VmPTE` from 176 to 56 KiB.

Check `ShmemPmdMapped` in `smaps_rollup` at prefault completion and stop.
Advice alone proves little. Three S24 Ultra sessions reported `advise`
and zero huge pages over 5,632 MiB, with 1,448,977 minor faults in one
prefault. Inspect `THP_enabled`, `thp_file_alloc`, `thp_file_fallback`
and defrag state to distinguish no attempt from allocation failure.
An inherited disable was a hypothesis. QEMU user mode rejected this advice.

### Guest memory view and jetsam

`ram-view` defaults off. `auto` requests 12 GiB. The host ignores a view
no larger than the window. For a larger view it warns if the backing
exceeds the estimated lockable size or locks are disabled.

| Guest value | Source and effect |
| --- | --- |
| `hw.memsize` | `boot_args.memSize` → `max_mem`. Keep this at the real window. `vm_page_bootstrap` would put fictitious pages on free lists. |
| `hw.memsize_physical` | `memSizeActual` → `max_mem_actual`. The larger view influences task and thread scaling and boot-stolen accounting without adding free pages. |
| Task footprint | Without a view, `kern.max_task_pmem` is 3,376 MB. With one, scale that limit, `kern.entitled_max_task_pmem` (6,144 MB) and `kern.entitled_dev_max_task_pmem` (6,656 MB) by view / 12 GiB. Footprint includes compressed pages. |
| `kern.compressor_pool_multiplier` | Unless specified, a view requests ceil(view / window). XNU normally uses 1 above 2 GiB, 2 on smaller guests. At 98% of the compressor's page limit, `vm_compressor_low_on_space` can cause jetsam. |

In xnu-12377, `vm_pageout.c` mode 32 (`VM_PAGER_FREEZER_WITH_SWAP`)
enables the in-RAM compressor and freezer swap in guest `/private/var/vm`
(patch 0057). General guest swap stays off. Linux swapping a host memfd
is a separate failure. The pageout daemon runs below `vm_page_free_target`
(about 31 MiB with 4 KiB pages) and favors file pages above 2.5 times
jetsam's critical threshold. Below that or with fewer than half the file
pages inactive, it can compress anonymous pages. The freezer can also
feed the compressor. A large file cache can explain a zero reading.

`kern_memorystatus.c` compares free plus file-backed pages with thresholds
based on real `max_mem`. Above 6 GiB, critical is 4%, idle and soft are
2× and 3× critical, and reaper is 19/4×. Check `oneios-mem: compressor:`
for the measured ratio and `oneios-mem: jetsam:` for limits and kills.
A text search for “jetsam” also counts status and RunningBoard messages.

### Evidence behind the defaults

These [original traces and comparisons](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/booter-machine.md#22-memory)
explain the sizing model. They cover different firmware and host loads.

| Environment | Observation | Implication |
| --- | --- | --- |
| S24 Ultra `9f6dc38` | 9,472 MiB guest, 7,263 held, 2,126 swapped, 860 MiB host available, 575 MiB tables. Preferences hit `0x8BADF00D` despite 5,461 MiB available in iOS. Host swapped 12,190 pages in and 10,291 out in five seconds at 800% CPU. | Host swap can stall UI and heat the device while guest memory looks healthy. |
| S24 Ultra `3233fed` | 6,656 MiB guest, up to 604 MiB swapped. Swap started with 2,452 MiB host available. SoC rose from 59.4 to 83.8 °C. | Fitting the allocation cannot prevent shmem swap. |
| Two S24 Ultra 0.1.19 sessions | 5,632 MiB locked at 8,445/8,561 available. 342–353 tasks used 683–728 MiB in tables alone. Swap-ins reached 31–42 MB/s at 1,077–1,265 MiB available and stayed below 0.2 MB/s from 1,503 MiB. One abrupt exit was consistent with OOM, unconfirmed. | Reserve host memory per task. KGSL imported 1,640 MiB for 1,633 MiB of blobs, with 1.7 MiB of its own kernel memory. Avoid double-counting. |
| S24 Ultra with a 4,534 MiB window | Host swap-ins 16–27 KiB/s, guest free 1 MiB, wired 2,443–2,570 MiB, compressor 162–244 MiB holding 571–832 MiB. GPU buffers accounted for much of the wired pressure. | Reclaim idle mappings before further shrinking the guest. Early boot measured 1.56–1.70 million user maps per 30 s. |
| S24 Ultra v0.1.49 | Triggering trim 512 MiB above reserve with two-second idle eligibility caused 857–1,324 trims/min, 687k faults/30 s and SpringBoard hangs. | Use the reserve threshold, longer idle window and cooldown. |
| Host, 14,080 MiB | 0058 reduced held pages from 12,266 to 4,973 MiB after 16.5 min. SpringBoard ran with 24 GiB zones and 18 GiB ranges. | Historical free reporting could release idle pages. This host run gives no device guarantee. |
| Host, 4 GiB, no lock | Unlocked prefault swapped up to 841 MiB versus 6 MiB after demand fill. In a separate pair, fixed demand fill and give-back swapped 910 and 961 MiB at 900 s. Neither freed pages through reporting. | Stop prefaulting if locking fails. Concurrent load confounded boot times. Group TERM sometimes truncated logs, while direct TERM reached `stopping:`. |
| Host, 1,510 MiB window | A 2,688 MiB view changed physical reporting and limits to 738/1,344 MB. Compressor room stayed 2,973 MiB. Without a view, 383 jetsam matches represented zero kills. | Size reporting worked. No app retention or compression ratio was established under load. |

Host tests include `ram_fit_sessions_2026_11_23`, `ram_fit_with_the_trim`,
`host_pressure`, `ramfix` lock, valve and exit tests, and `task` trim
eligibility, backoff and budget tests. A test-kernel refault recovered
code and newly written data after trim. Historical display probe panics
in `~NativeLegacyDisplay` included a mismatched kernel/runtime pair.
Keep those separate from sizing results.

## Host calls and interrupts

[`hostcall.h`](../runtime/xnuhost/include/xnuhost/hostcall.h) defines ABI 1.
The [Rust mirror](../runtime/abi/src/hostcall.rs) and kernel share the
layout of `xh_cpu`, `xh_vector`, `xh_upcalls`, `xh_info`, frames and traps.
Header tests check constants, sizes and offsets. Append vector entries
and check `vector->size` before use. The current vector ends in `irq_take`
and contains 33 function pointers.

| Service | Contract |
| --- | --- |
| Entry | `x0` boot arguments, `x1` vector, `x2` vCPU 0, `sp` on a 256 KiB boot stack. `set_upcalls` supplies IRQ, exception and secondary CPU entry points. |
| Console and power | `console_write` or PL011, `ready`, `halt(reason, code)` or PSCI. See [exit codes](booter-options.md#shutdown-and-exit-codes). |
| CPU and time | `cpu_start`, `cpu_idle`, `timer_set` and `wall_time` in seconds since 1970. XNU saves its own stack and callee-saved state. `frame_resume` restores a whole frame. |
| I/O | `io_map`, `mmio_read`, `mmio_write` and `mmio_emulate`. [Instruction decoding](../runtime/core/src/insn.rs) handles register and immediate offsets, pre/post increments, pairs and sign extension. |
| Kernel abort | `upcalls->exception(cpu, frame)` can change `frame->pc`, including for copy I/O faults. |
| Task traps | `thread_run` returns an `xh_trap` and `xh_user_state` for XNU's synchronous exception path. |

[Assembly thunks](../runtime/xnuhost/src/arch.rs) swap the kernel's
`TPIDR_EL0` and `x18` for bionic's, switch to a per-CPU host stack, call
the [Rust host handler](../runtime/xnuhost/src/hostcalls.rs), then restore
kernel state. A signal thunk finds `xh_cpu` in the first word of the
1 MiB-aligned signal stack. The kernel keeps its current-thread pointer
in `TPIDR_EL0`, so prelink can redirect inlined `TPIDR_EL1` reads.

### IRQ delivery

1. Devices, SGIs and timers raise `irq_pending`. Wake idle vCPUs by futex,
   running ones with `SIGRTMIN+1`. `irq_masked` represents DAIF.I. Check
   pending work after unmasking. Inside a host call, defer IRQ delivery
   until the call returns.
2. For unmasked kernel code, copy integer and vector state to `xh_frame`
   on the interrupted kernel stack, mask interrupts and return from the
   signal into `upcalls->irq(cpu, frame)`. Freeing the signal stack lets
   XNU block or switch threads there.
3. `frame_resume` builds a Linux signal frame. `rt_sigreturn` restores the
   registers and signal mask together. A thread migrating during an upcall
   must resume on its new vCPU directly. Keep host calls masked because
   each call's return belongs to its original vCPU.

[`gic.rs`](../runtime/xnuhost/src/gic.rs) models GICv3 distributor and
redistributor MMIO and the `ICC_*` interface. `irq_ack` returns the highest
pending INTID or 1023. Patch 0081 uses `ipi`, `irq_take` and `irq_eoi` for
IPIs and the timer. Device IRQs marked `XH_INTID_UNTAKEN` (`0x80000000`)
remain pending for ArmCpu's `ICC_IAR1_EL1`. `irq_enable` controls delivery.

### Timer and virtual timebase

A per-vCPU `SIGEV_THREAD_ID` timer uses `SIGRTMIN+2` to raise level INTID
27. `CNTVCT_EL0` runs at `CNTFRQ_EL0`. SM8650's 19.2 MHz counter produced
a 0.8000 audio clock ratio and CoreAudio deadline and safety violations.
On non-24 MHz hosts, the runtime adds `droidvm-timebase-hz=24000000`
unless already specified. Zero opts out. HID timestamps and the stub use
the same reduced guest/host ratio as XNU (5/4 on SM8650).

For a booted task with a scaled timebase, the stub handles
`MACH_ARM_TRAP_ABSTIME` (−3) and `MACH_ARM_TRAP_CONTTIME` (−4) on
`SIGSYS` for `svc #0x80`. Hosted XNU never sleeps, so both return the
scaled counter. Compare `x16` as signed 32-bit because `movn w16`
zero-extends. The separate `non_pac_emu` gate applies to `SIGILL`.

`timer-coalesce=1` avoids programming a timer for each dispatch (495,092
host calls for 497,376 sets in one 30 s phone trace). An earlier deadline
arms immediately. A later deadline or cancellation can keep an earlier
arm. An early signal rechecks the deadline and rearms as needed without
raising an interrupt. With coalescing off, every change programs the timer.

[`timer_set`](../runtime/xnuhost/src/cpu.rs) serializes with same-thread
signals using `timer_programming`, `timer_signal_pending` and
`timer_drain_pending` (YMGPwcca/OneiOS `96372fd7`). Record `timer_host_at`
only on successful `SYS_timer_settime`. Even a repeated future deadline
needs a known arm to skip programming. Compare `perf: timer_set` counts
for host calls, retained arms and early signals.

### Trapped instructions

| Instruction | [Emulation](../runtime/xnuhost/src/sysreg.rs) |
| --- | --- |
| `mrs/msr TPIDR_EL1` | `cpu->tpidr_el1` |
| `daifset/daifclr`, `DAIF`, `CurrentEL` | Mask flag and EL1 |
| `CNTV_CTL_EL0`, `CNTV_CVAL_EL0`, `CNTV_TVAL_EL0` | Same vCPU timer as `timer_set` |
| `ICC_IAR1/EOIR1/PMR/IGRPEN1/SGI1R/SRE` | GIC model |
| `hvc #0`, `smc #0` | PSCI 1.0 `CPU_ON` at a physical entry, `CPU_OFF`, `SYSTEM_OFF` and `SYSTEM_RESET` |
| `wfi`, `wfe` | Idle until interrupt, or no operation for `wfe` |
| `tlbi`, `at`, EL1 `dc`/`ic` | No hardware effect. Set/way instructions can end a flush loop. |
| Other EL1/EL2 registers and `TPIDRRO_EL0` writes | Per-CPU shadow. Writes to page-table, vector and key registers have no hardware effect. |

Each emulation costs a signal round trip. On stop or `SIGQUIT`,
`emulated:` lists the twelve hottest instruction words and first PCs.
`setway-skip=1` sets the register of `dc isw/csw/cisw` to the final set
and way, reducing an L1 idle flush from 1,024 traps to one. S24 Ultra
idle lock-screen vCPU use fell from 310% to 233%. Zero restores full
iteration.

### Thermal response

The [thermal bridge](../runtime/bridges/thermal/README.md#xnuhosts-step)
samples every five seconds and reports on channel 6. Keep all cores
available in ordinary operation. Critical case or battery pressure can
reduce affinity or lower `uclamp.max`. The S24 Ultra profile sets 640 and
a 30 s dwell before relaxation. The independent Android takeover battery
safeguard requests return at 55 °C and holds a 60% or stricter CPU ceiling
until return.

A historical S24 Ultra fallback narrowed placement to mask `0x63`.
Preempted lock holders and delayed IPIs coincided with 51–59% waits
for a host CPU, 5.5–15.8k traps/s versus 35–47k normally, 17–25 s
between ten-second guest CPU reports, a 4.3 s display swap and 112
dropped touches. Compare `thermal: 30 s clocks`, `perf:` and
`oneios-cpu-sys`. A clock ceiling should reach every vCPU and each
iOS thread on release. Verify the applied count, including late vCPUs.

## Task lifetime and faults

[`task.rs`](../runtime/xnuhost/src/task.rs) controls the
[freestanding stub](../runtime/xnuhost/stub/src/main.rs) through the
[shared trap-page ABI](../runtime/abi/src/stub.rs). The build links a
position-independent `aarch64-unknown-none` blob at zero, without libc,
data or relocations. The stub installs signal handlers and a seccomp
filter, can drop UID, then runs the service loop.

1. `task_create` holds `CREATING` from table-slot selection through the
   factory reply. Waiting releases the table lock. Without the separate
   mutex, concurrent creations shared one handle and Linux address space.
2. `thread_create` assigns a trap slot. `thread_run` releases the thread
   via `rt_sigreturn` and waits for the next trap. If an IRQ arrives,
   signal the task thread and return `XH_TRAP_INTERRUPT`. `task_read` and
   `task_write` use `process_vm_readv/writev`, or XNU walks its pmap.
   Missing maps fault back in. `task_protect` is available alongside
   `task_map` and `task_unmap`.
3. `thread_destroy` keeps the slot until Linux clears its TID. For
   `task_destroy` one owner sends `M_KILL` and `SIGKILL`. Overlapping
   destroyers check generation so they cannot reap a replacement. Wait
   up to 20 s for factory confirmation. A timeout retains zombie slots
   until the exit report. An old waiter must never consume another
   thread's orders or registers.
4. Use monotonic deadlines because signals interrupt waits. Inspect
   `/proc` thread state and syscall diagnostics for unanswered orders
   or threads still present at 10 s. Kills taking at least 250 ms log
   the vCPU wait. Guest watchdogs include that time. WidgetKit's observed
   five-second constant is a possible contributor. The exact timer remains unconfirmed.

### System calls and thread registers

On the phone the filter traps calls originating outside the stub's text.
Inside, it allows 11 listed calls plus `mmap` only for RAM descriptors,
the trap memfd or anonymous memory. Heap descriptors must form one
contiguous run. The filter rejects non-AArch64 calls. Without seccomp
on a test host, `text_fixup` handles `svc #0x80` instead.

For ordinary `SIGSYS` the stub saves x0–x30 including XNU's syscall number
in x16, SP, PC, NZCV, v0–v31, FPSR, FPCR and thread register, wakes the
host and waits. Seccomp user notification lacks x16. Plain arm64 threads
use `thread_set_pac(thread, 0)`. Fork without exec preserves shared arm64e
keys, checked by `--selftest`.

Linux leaves `TPIDRRO_EL0` zero. The task keeps its TSD base in `TPIDR_EL0`
(`xh_user_state.tsd`). Patch 0025 requests `text_fixup` only on validated
file pages entering executable mappings. It redirects `TPIDRRO_EL0` reads,
records changed words and uses originals on revalidation. Never process
ordinary data or link-edit pages. Embedded data sharing an instruction
encoding and code writing `TPIDR_EL0` remain risks.

### Fault classification

`SIGSEGV`, `SIGBUS`, `SIGILL`, `SIGTRAP` and `SIGFPE` follow the same
transport. Preserve fault addresses and valid Linux ESR information.
Two distinctions prevent misleading guest diagnoses.

- **Breakpoint.** Linux `send_user_sigtrap` can leave a previous fault's
  syndrome in `esr_context`. Ignore it on `SIGTRAP`. The stub sends zero
  ESR and the instruction at PC. The kernel decodes `brk` for both
  `hosted_kernel_esr` and `hosted_trap_esr`. A stale data abort once turned
  a `tcp_input` UBSan signed multiplication trap in `compute_iaj_meat` into
  “Unexpected fault in kernel physical aperture”. Swift traps should reach
  `EXC_BREAKPOINT`.
- **Cache maintenance.** EL0 `dc cvau/cvac/civac/cvap` or `ic ivau` on an
  unmapped page can set both ISS.WnR and ISS.CM. The stub's `fault_access`
  and patch 0071 classify CM as a read. Keep both bits and report an
  access-flag fault. XNU treats WnR with CM as write on permission faults.
  Misclassification caused `KERN_PROTECTION_FAILURE` on WebKit's RX JIT
  alias in `sys_icache_invalidate` during `JSC::LLInt::createJSGateThunk`.
  A read/execute refill lets the retried instruction proceed. QEMU user
  mode treats those instructions as no-ops and cannot validate this case.
