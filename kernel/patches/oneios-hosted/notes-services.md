# Hosted services and device integration

[Patch index](README.md) · [Series order](series) · [Original 24A446 investigations and build evidence](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/kernel/patches/oneios-hosted/notes-services.md)

## Keyboard stalls offline (0083)

On an unlocked device the keyboard dock queries `UIDictationController dictationIsFunctional`
even when dictation is disabled. Offline, `AFDictationConnection` derives a set of installed
languages from the `Offline Dictation Status` dictionary in `com.apple.assistant.support`.
The normal writer, `assistantd`, was disabled. A missing dictionary left the cache at offset
`0x20` nil. Every query refilled it and dispatched `_availabilityChanged`. UIKit posted
`UIKeyboardDictationAvailabilityDidChangeNotification`, and the dock queried availability again.

Symptoms on a fresh S24 Ultra store included a missing Spotlight keyboard, a stall after one
character in Notes and slow Wi-Fi password entry. Repeated microphone glyph lookups were a
symptom. `mic` aliases `microphone`, with 12 failed `faccessat` probes per lookup. Spotlight
made about 172,000 probes in 30 s. Settings looked up the glyph 277 times in 1.3 s and
HangTracer repeatedly reported one hang exceeding 389 s. InputUI disconnected Spotlight after
an assertion timeout (code 4099). Early `ioslog` decoding understated time by a factor of 52.

- [Seed preferences](../../../userland/config/prefs.toml) and 0083 supply an empty dictionary
  meaning no installed offline languages. The empty set caches correctly. Before launchd, 0083
  creates `/private/var/mobile/Library/Preferences/com.apple.assistant.support.plist` as XML
  (501:501, 0600), or inserts the missing key after the root `<dict>`. It keeps an existing key
  and leaves a binary plist without it untouched. In that last case `oneios-dictation:` warns
  that the loop may persist. `oneios-dictation-status=0` disables the repair.
- A separate loop made GeneralMapsWidget retry `com.apple.navigationService` about 28,000 times
  with no backoff. The widget used 54–103% CPU, `geod` 30–46%, launchd 13–24%. The
  [daemon policy](../../../userland/config/daemons.toml) keeps `com.apple.navd`. On older stores
  check `oneios-jobs:` for re-enablement alongside `analyticsd`. See [job policy](notes-overhead.md).

Same offline store on 22 November 2026, `oneios-tool ioslog keyboard` and `oneios-cpu:`.

| Spotlight | Before | With `7593e99e` |
|---|---:|---:|
| Key taps | 0 | 30 |
| Hangs / cumulative duration | 27 / 86.4 s | 9 / 3.8 s |
| Longest hang | 13.78 s | 0.50 s |
| CPU | Sustained 103–107% | 72%, then 55% while typing, then off the list |

The repair did not eliminate 21 `Keyboard screen not found for window (null)` warnings or
SpringBoard's 10 hangs (44.4 s total, longest 12.36 s).

## Shared-region protections and dyld (0080, 0082)

In phone session `8644ae9-b`, Preferences used 102–104% CPU while typing, backboardd 34–44%
and kbd 12–16%. A 30 s sample recorded 295,255 faults (216,049 to `vm_fault`), 295,247 user
maps and 281,109 unmaps. Objective-C protocol table lookups showed cache optimizations were
active. Address-to-image searches and `dlopen` image-list inserts were normal dyld work.

### Avoid unnecessary invalidation

`vm_map_protect` can unnest a 32 MiB block while acquiring the exclusive range lock, before
comparing protections. `vm_range_lock_pmap_unnest_and_clip` copies the constant submap's entries
into the task. Only blocks below the lowest writable mapping log an unnest. Other blocks,
including higher `__AUTH_CONST` and `__TPRO_CONST`, can still unnest silently.

A hosted pmap flush removes Linux mappings. Adding write permission asks the pmap for the new
protection minus write, often leaving entries unchanged. Flushing the entire range caused
later reads to refill and writes to fault. 0080 narrows this work.

| Control | Semantics |
|---|---|
| `oneios-protect-flush-all=0` | Flush only the span where page or `hosted_pte_prot` changed. 1 restores full-range flushing. |
| `oneios-sr-protect-noop=1` | Under a shared range lock, return success for an identical protection across an entire constant submap. Excludes maximum changes, `VM_PROT_COPY`, JIT and TPRO. 0 restores the exclusive path. |
| `oneios-protect-runs=1` | Experimental. Record up to eight ordered runs on the stack under the exclusive pmap lock and flush each after the PTE barrier. A ninth or out-of-order run falls back to the span. Default 0. |

Nested and commpage pmaps always use a span to avoid multiplying flushes to all tasks that
filled a block. The run tracker comes from `YMGPwcca/OneiOS` `a00b7af7` (0080 portion).
[Host tests](../../tests/protect-ranges.c) covered 20,000 random cases. Before enabling on
S24 Ultra, compare `oneios-top: pmap_protect flushes:`, maps/unmaps, faults and the required
`frame:`, `touch:` and `thermal:` evidence on the same workload.

Both the shortcut and `hosted_top_note_protect` must wait for `hosted_shared_region_ready`,
set only after `vm_shared_region_create` succeeds. The unguarded report halted even with the
shortcut disabled (exit 4 after VM bootstrap). With `f171b71e`, the S24 Ultra at 6,912 MiB
and `shmem_enabled=advise` completed `newfs_apfs`, verified 6,030 files and 14,816 folders,
showed content and reached `session/ready`. One period kept 48,376 unchanged mappings but
counted zero shared-region no-ops.

### Why large protects persisted

On a PC, Mach trap −14 (`mach_vm_protect`) reached 7,375 calls per 30 s at 151 µs each,
about 90 calls per launch. On the phone with runtime 0.1.15, `oneios-top: shared region:`
showed 1,278–16,835 protects and 133–1,916 unnests per 30 s, with zero shortcut hits.
The system logged 280–505 unnests per session, 102 for `xpcproxy` alone.

1. In dyld-27062, `Loader::adjustFunctionVariantsInDyldCache` writes seven initially zero
   per-process MTE variant sites in `__TPRO_CONST` (cache header `0x208`, kind 1, flag bit 2,
   `has_sec_transition`). Five belong to QuartzCore, one to libdispatch and one to AVConference.
2. Without hardware TPRO pagers, `DyldCacheDataConstLazyScopedWriter::makeWriteable` calls
   `ProcessConfig::DyldCache::makeDataConstWritable`. It covers the **other** six `CONST_DATA`
   mappings (three each of `__DATA_CONST` and `__AUTH_CONST`, about 367 MiB) with protection
   `0x13` (copy, read, write), then restores read. `VM_PROT_COPY` excludes the 0080 shortcut.
   The first logged unnest was the block containing `dyld_shared_cache_arm64e.25.dylddata`.
3. `lsl::MemoryManager::writeProtect` separately changes dyld's protected allocator because
   the host lacks per-thread hardware write protection. Its three small `__TPRO_CONST` ranges
   (`0x24000`, `0x4000`, `0x4000`) account for 12 calls per start and remain.

0082 sets `0x200000` in `dyld_flags` and `_COMM_PAGE_DYLD_FLAGS` (`0xfffffc160`) at
`STARTUP(LOCKDOWN)`, after commpage creation and before launchd. Setting only the commpage
loses the bit when the SystemOS mount code ORs 8 into the global and republishes it.
`sysctl_dyld_flags` restores the bit if launchd drops it. The on-disk and cached dyld
(`0x180482000`) use the same writer logic.

This disables `enableReadOnlyDataConst`. Each process gets writable copy-on-write cache data.
A stray write can alter a private page, weakening per-process protection. Other processes
retain the original contents. `oneios-dyld-rw-data-const=0` restores the old behavior.

The initial `17729490` build established host compatibility. To assess effectiveness, look for
both `oneios-dyld-flags:` messages retaining the bit, only the three small ranges, about six
fewer unnests per launch and fewer faults and fills. An absent console warning alone is weak
evidence. `oneios-srprot:` reports the first 24 shared protects with PC, LR and four return
addresses for `oneios-tool sym`. With `oneios-perf`, `oneios-top=N` (default 6, 0 off) ranks
processes by trap time and reports faults, fills, own unmaps, calls, protections, unnests and
last caller. CPU is the `TASK_POWER_INFO` delta, −1 on first listing.

## Interrupt delivery and RPC time (0081)

A synchronous XPC call wakes a server and then the replying client. Each wake may need an
IPI to an idle processor. In `8644ae9-b`, Preferences sampled in
`_xpc_connection_send_message_with_reply_sync` despite individual Mach traps averaging 37 µs.

- `cpu_signal_internal` uses `hosted_ipi_send(cpu_phys_id)` to send SGI 0, enabled on every
  core. This also handles deferred IPIs. ArmCpu's original path traps a GICD_ISPENDR store,
  emulates MMIO and recomputes every CPU line.
- In `sleh_irq`, `hosted_irq_dispatch` calls `irq_take`. It acknowledges the highest pending
  interrupt only for timer INTID 27 (`rtclock_intr(0)`), an SGI or IPI SPI
  (`cpu_signal_handler`). `irq_eoi` completes it. Device interrupts return
  `XH_INTID_UNTAKEN` and stay pending for ArmCpu's `ICC_IAR1_EL1` and `ICC_EOIR1_EL1` path.
  That path can take both kinds of IPI too.
- `oneios-fast-irq=1` is the default. A short host vector without `irq_take` or value 0 uses
  ArmCpu. Value 2 alternates each performance period. Correlate `0081:` with remaining
  trapped IAR/EOIR opcodes (`0xd538cc..`, `0xd518cc..`) and device traffic.

| `oneios-perf:` line | Interpretation |
|---|---|
| `rpc:` | `mach_msg2_trap` −47 or `mach_msg_trap` −31/−32 with send and receive in x1. From trap to that thread's return to user mode, including server work, errors or timeouts. Mean, max and rate bands at 100 µs, 1 ms and 10 ms. |
| `wake:` | Runnable → IPI sent → taken → running. Separates scheduler, host futex/signal wake and idle-exit/switch costs. Other dispatches report mean wait. |
| `0081:` | Timer/IPI and ArmCpu dispatch counts and means including handlers, plus IPIs sent by each path. |
| `syscalls:` | Same-thread kernel work versus blocked calls measured to the vCPU's next user entry or idle, including the switch. |

`machine.hosted_rpc_at` reuses `machine_thread.reserved5` and clears with the twin, preserving
the kext-visible layout. See the [host benchmarks](../../../docs/booter-measurements.md).

## Memory pressure (0076)

The `3233fed` phone log had 486 jetsam lines while the compressor held zero pages. A line
count cannot distinguish idle exit from pressure. `hosted_fr_log` samples these XNU counters.

| `oneios-mem:` report | Meaning |
|---|---|
| `compressor:` | `c_segment_pages_compressed` versus `VM_PAGE_COMPRESSOR_COUNT` (RAM ratio includes overhead), `compressor_bytes_used`, limit from `vm_compressor_set_size` and `kern.compressor_pool_multiplier`, and `vm_compressor_low_on_space()` |
| `jetsam: available` | `memorystatus_available_pages` versus critical, idle, soft and reaper thresholds, task and entitled footprint limits from `/defaults` (`ram-view`), `max_mem` and `max_mem_actual` |
| `jetsam: kills` | `memorystatus_kill_counts` since boot, summed across bands by cause including idle exit |

`oneios-compress-sweep=SECONDS` is intrusive and off at 0. Once, on the first report after that
uptime, `vm_pageout_anonymous_pages` sends anonymous pages to the guest compressor. Check
the sweep result, later ratios and faults as pages return. Guest compression is independent
of the [fixed host RAM requirement](notes-startup.md).

## Hardware service contracts

### Wi-Fi association (0049)

The [Wi-Fi archive](net/README.md) publishes en0 using the collection's original Ethernet
classes. Hosted events reach `wifid` through kernel events because there is no IO80211Family
user client. A phone joined an open network in 3 s yet Settings remained connecting.
SSID, BSSID and link events arrived, but `kev_post_msg` returned `EMSGSIZE` (40) on
`ASSOC_DONE`. An empty event is unsafe on 24A446. Its 540 bytes contain ten 52-byte AP
records, result at `0x214` and validity at `0x218`.

0049 ports UniXNU-sheng's `sheng-wifi-association-event.patch` under `XNU_HOSTED`. Only
`KEV_VENDOR_APPLE` with `KEV_IEEE80211_CLASS` can exceed `MLEN`, up to `MCLBYTES` using
`m_getcl`. Other events keep the original bound.

### Display power (0069)

`IOMobileFramebufferRequestPowerChange` sends selector 12 with one scalar from backboardd.
The family can reply `kIOReturnUnsupported` without a platform subclass. After the method
returns, `is_io_connect_method` forwards that request on `IOMobileFramebufferUserClient` to
the weak `oneios_display_power_request` hook without altering arguments or result.
`oneios-display-power-hook=0` disables forwarding.

Check `ONEIOS BACKLIGHT:` for the caller, state and original result, then verify the
[brightness bridge](../../../runtime/bridges/brightness/README.md) received `OB_BRIGHT_POWER`
and restored touch and panel state on wake. A host build cannot prove backboardd sends this
at lock. For surface negotiation and color limits see the [display reference](display/README.md).

### Haptic server (0078)

`audiomxd` publishes `com.apple.audio.hapticd`. Missing
`/Library/Audio/Tunings/<hardware model>/Haptics/hapticengineconfig.plist` under the first
`compatible` value (`oneios,xnuhost` without identity data) aborted server startup. Launchd
still held the port. The phone logged 180 Preferences and 42 SpringBoard initial XPC timeouts,
102–110% Settings CPU and zero Actuator `StartIO` even with haptics off.

0078 creates a read-only `MNT_UNION` bindfs view over the sealed V54 preset and absolute
waveform paths, including for existing Data stores. `oneios-audio-tunings=0` disables setup,
`=NAME` selects the source board. Stages 1–2 identify lookup and mount failures, 3–4 missing
source or linked preset, 5/status 0 success. [0086](notes-startup.md#silent-haptics-0086)
replaces the original single link with separate preset and actuator links. Server startup
alone cannot prove samples reached the motor.

### Bluetooth power and transport (0087)

On 24A446 `bluetoothd` skipped chip initialization with `PowerState:3` despite a working HAL
1.1 connection. VM power initialization requires transport encoding 10, which normally picks
a simulated BTVC controller. HCI selection checks `BT_HCI_TRANSPORT` first.

When the host serves a controller, [the driver](../../../drivers/bluetooth/oneios_bt.c) sets
the nub encoding to 10, answers vendor commands as BTVC does and fills a 64-byte environment
buffer with `BT_HCI_TRANSPORT=H4:POSIX`. This keeps HCI on `com.apple.uart.sk.bluetooth`.
`exec_extract_strings` adds the string and pointer only to `/usr/sbin/bluetoothd`, charging
`NCARGS` and preserving any existing value. Check `oneios-bt:` for the chosen or retained
transport. Bluetooth off, `oneios_bt=0` or `oneios-bt-hci=0` prevents addition. The original
driver and host tests verified environment selection only.

## Camera identity and updates

### Cache invalidation (0084)

MobileGestalt normally rebuilds its cache on an OS build change. Dropping it on every start
caused 144 processes in 8 s to report a missing `com.apple.MobileGestalt.plist` on the phone.
The file lives in `systemgroup.com.apple.mobilegestaltcache/Library/Caches` on Data.

[`identity_hash`](../../../runtime/loader/src/machine.rs) uses FNV-1a 64 over stable properties
in tree order, including names, lengths, values and presence markers. It covers root properties,
`/product`, `/arm-io`, `/buttons`, `/bluetooth`, optional `/baseband`, `/chosen` properties and
`/chosen/xnuhost` display settings. It excludes random seed, memory map, host vector, changing
RAM/pools, `/defaults` and the identity itself.

Before launchd, `oneios-mg-cache=1` compares the eight-byte `/chosen oneios-identity` to the
16 hex digits in `/private/var/oneios/mobilegestalt-identity`. A missing or different marker
drops the cache and records the new value. Expect `cache removed (0)` or `(2)` if absent,
then `cache kept` at the next unchanged boot. An older host without identity drops it every
boot. Mode 2 forces removal, 0 prevents it.

### Capture tables without a webcam DSP (0088)

Setting `/product unique-model` to `V54AP` in v0.1.16 let CMCapture find its tables but
matched AVGestalt's 41-model iPhone table. VirtualAudio tried to configure a webcam with no
recording DSP list and failed (`VA Init Status: 1`). Sound, volume and haptics all stopped.

The loader default `camera-model=ONEIOSV54AP` avoids the AVGestalt match and preserves the
V54 suffix parsed by CommCenter. After removing `AP`, 0088 uses the alphanumeric model as
a directory name. When `CMCapture.framework/ONEIOSV54/AVCaptureSession.plist` is absent it
creates `ONEIOSV54 -> V54` under `/private/var/oneios/addons/CMCapture` and overlays the
framework read-only. It keeps existing entries. The step skips the mount if the model is missing
or the tables are already visible.

`oneios-cmcapture-model=NAME` selects a different target, 0 disables the step. Stage 4
checks the sealed source, stage 5 status 0 checks visibility through the model alias.
Verify audio as well as camera behavior after an identity change.

### Capture plug-in updates (0090)

A camera-only update can use a boot add-on on an existing Data store. Replacing the seed
risks resetting Data. For an authorized update, follow the
[backup and staging procedure](../../../docs/build/session.md) and use
[`ios addon --merge … --camera … --replace`](../../../tools/oneios-tool/commands/ios.md)
to retain unrelated components. A new sidecar replaces the whole staged sidecar.

`native_gpu_addon_install` installs changed files or modes from `kernel.kc.gpuaddon`
(`NGPUADD2`) into `/private/var/ngpu`. 0090 counts installed and already-equal files by
prefix. `camera/` selects `camera/MediaCapture` for 0056. `addons/` selects the 0031 extension
overlay. Without that prefix each falls back independently to the seed under
`/private/var/oneios/addons`. `oneios-camera-plugin=0` disables the capture mount.

Check `oneios-camera-addon:` for counts (−1 means absent) and source, stage 5 and status 0
for visible `H9ISP.mediacapture`. A camera-only sidecar must leave the seed's Extensions
source in `oneios-gpu-addon:`. The plug-in's CDHash must appear in `overlay/userland/owner-trust.json`.
Restore the backed-up sidecar **and** trust file for rollback. `phone addon --remove` leaves
prior Data writes and trust entries in place.
