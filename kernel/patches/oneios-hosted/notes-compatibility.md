# Hosted device and firmware compatibility

[Patch index](README.md) · [Series order](series) · [Original tests, reports and build IDs](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/kernel/patches/oneios-hosted/notes-compatibility.md)

A kernel tunable's fallback can differ from what a device actually boots. Check the
[host profiles](../../../tools/oneios-tool/crates/oneios-phone/src/host.rs), image arguments and
[xnuhost configuration](../../../runtime/xnuhost/src/config.rs) before interpreting a log.

## Galaxy A56 with iOS 16.5

This is the [hosted A56 port](../../../docs/a56.md) tracked in
[issue 73](https://github.com/akshaynexus/OneiOS/issues/73). The 20F66 iPhone X userland
uses a 24A446 kernel collection. These results do not establish iKernel support on Galaxy A
devices. Patches 0102–0106 derive from [Musicalista/OneiOS-A56](https://github.com/Musicalista/OneiOS-A56)
through `c83b9ca`. Evidence credited to the fork came from its phone.

| Here / upstream | Scope |
|---|---|
| 0102 / 0078 | Optional queue-head diagnostics. The fork's 0074, 0075 and 0077 debug patches were omitted. |
| 0103 / 0079 | Convert iOS 27 digitizer events to 20F66 layout. |
| 0104 / 0080 | Narrow entitlement compatibility for InterfaceNamer. |
| 0105 / 0043 change | Exclude non-iOS bundles from the LaunchServices completeness check. |
| 0106 / 0076 | Flush guest logs on a graceful return request. This behavior follows the return setting on any supported hosted profile. |

`IOS16_BOOT_ARGS` adds missing 20F66 arguments without replacing explicit or image values.
It includes the 0103–0105 settings and the fork's disable list (three crash loops and eight
idle jobs). Keep these compatibility exceptions scoped to the intended userland.

### Touch queue layout and bounds (0102, 0103, 0110)

IOHIDFamily can write event queues directly without `IOSharedDataQueue::enqueue`. An
empty-to-nonempty notification exposes the new head. `oneios-dq-head=N` is off by default,
capped at 2,000 entries of size `0x20`–`0x800`, displaying at most `0x200` bytes per entry
in 32-byte rows. These logs can contain input data. Keep them private.

With `oneios-hid16=1`, at notification the kernel validates each unread element before
rewriting. It accepts one to eight type-11 digitizer events from the same sender with zero
attribute size. The 28-byte header contains timestamp, sender, options, attribute size and
event count. iOS 27 repeats it before each child. 20F66 expects one header followed by
contiguous events (`IOHIDEventCreateWithBytes`, `IOHIDEventGetFloatValueWithOptions`).

| Field (byte offsets) | iOS 27, `0xa0` bytes | 20F66, `0x68` bytes |
|---|---|---|
| x, y, z | Doubles at 16, 24, 32 | IOFixed at 16, 20, 24 |
| Six words | 40–63 | 28–51 |
| Pressure, auxiliary pressure, twist | Doubles at 64–87 | Floats at 52–63 |
| Orientation type | 88 | 64 |
| Six orientation values | Doubles at 96–143 | Floats at 68–91 |
| Three words | 144–155 | 92–103 |

Conversion uses integer operations, saturating and truncating 16.16 values and truncating
float mantissas. The queue entry length stays fixed. Padding is zeroed. A second pass ignores
the smaller events. A write while the queue is nonempty may still be consumed before the next
notification and escape conversion. `oneios-hid16:` counts the first rewrite and each 1,000.
On `e831dec7` the fork reported touch and 371 frames versus about 10. The
[conversion fixture](tests/test_hid16.c) checks x 0.50002 → 32769, y 0.43588 → 28565,
finger ID 2, mask `0x804`, radius 5, repeat passes, sender/type mismatches and edges.

**Check gates before reading queue size.** On S24 Ultra v0.1.41 with `encoder=auto`, an
`encoderList` response from `AppleVideoToolboxParavirtualizationUserClient::sendToGuest`
panicked 2 s after the first frame (`IODataQueue::sendDataAvailableNotification+0x40`,
ESR `0x96000007`). A shared queue allocates only a 24-byte `mach_msg_header_t` for
`notifyMsg`. Reading `IODataQueueInternal.queueSize` ran four bytes beyond it at a page
boundary. 0110 checks `hosted_dq_tools_on()` before evaluating the size, casts only inside
the gate and uses `IOSharedDataQueue::getQueueSize()` via a subclass accessor. For device
validation check SpringBoard and Safari video playback without the data abort.

### Interface naming, database persistence and return

- **0104.** 20F66 `configd` lacks `com.apple.networking.ionetworkstack.user-client`.
  `IONetworkStackUserClient::initWithTask` failed with `0xe00002c2`, leaving en0 unnamed.
  `copyClientEntitlement` supplies true only when AMFI returned no value and an exact
  process-name/entitlement pair matches `oneios-grant`. The fork's `00d8b9cc` showed the
  grant, first naming and Apple80211 requests. It did not demonstrate scanning or joining.
- **0105.** `oneios-ls-keep=3` extends 0043's default mode 2 by ignoring application bundles
  without a top-level `Info.plist`. The macOS-style `DisplayCal.app/Contents/Info.plist`
  never registers on 20F66. Counting it dropped every database and left SpringBoard waiting
  about 66 s. Mode 3 still rejects incomplete databases, unlike the fork's unconditional 1.
- **0106.** The fork retained about 40 s of guest logs. On a graceful return, the bridge's
  `oneios_power_request` schedules a thread call to send SIGTERM to each `logd` so buffers
  reach Data. Launchd can restart it and iOS runs to the host deadline. Check `oneios-power:`
  for the count. A56, A55, A35 and Mi A3 profiles specify `return-graceful-ms=4000`.
  [Guest halt and restart](notes-later.md) follow a separate path.

### Mach compatibility and binary selection (0107, 0109)

On runtime 0.1.22/0.1.23 with `7d540ae9e518`, SpringBoard reached lock then died up to
46 times along with several daemons. Jetsam reported zero kills and 2.3 GiB available.
`EXC_GUARD AST`, fatal type `0xc` reason `0x17`, signal 9 and corpse exhaustion point to
two policy differences.

| Guard evidence across the two boots | Meaning |
|---|---|
| Flavor `0x42`, target `0x4010`, 20 + 5 occurrences | `kGUARD_EXC_INVALID_MPO_ENTITLEMENT`. iOS 16 provisional reply port `0x4000` plus `MPO_INSERT_SEND_RIGHT` is a weak reply port in iOS 27 with an entitlement requirement. |
| Flavor `0x6`, target `0x1`, subcode `0x22`, 4 + 22 occurrences | `kGUARD_EXC_EXCEPTION_BEHAVIOR_ENFORCE` in `set_exception_behavior_violation`, normally fatal via `thid_should_crash`. |

`oneios-ios16-port-policy` inherits `oneios-legacy-registered-ports` (0068). On 20F66,
0107 relaxes the weak-reply-port construct and exception-behavior checks for the guest.
iOS 27 retains its policies. Verify the startup line, no recurrence of either guard and
SpringBoard surviving past lock.

On runtime 0.1.24 with `16bd44f9d737`, `webbookmarksd` died 27 times at roughly 10 s intervals.
Its `check_np` reported an empty shared region, followed by signal 11 at `0x61f80001c0b0`
(an unresolved chained pointer). The A11 userland has arm64 dyld and cache only, while the
App cryptex includes a fat executable. The hosted arm64e kernel graded PAC00 arm64e 12 versus
arm64 9. The selected subtype got a separate region without a cache.

0109 defaults `oneios-arm64e-slices=0` under 0068 and 1 otherwise. For 20F66,
`grade_arm64e_binary` returns zero, selecting arm64 in fat binaries and refusing arm64e-only
executables. The original A56 seed omitted the iOS 27 arm64e helpers and used an arm64 Metal
plug-in. Check the slice log and absence of repeated `check_np` failures and crashes.

### Accelerator choice (0108)

Turnip needs an MSM context. A 3D offer alone could expose a Metal device that backboardd
could not use. [Accelerator selection](gpu/OneiOSGpuChoice.h) reads DRM capset 6 and checks
`context_type`. The normal kernel path sends no MSM commands before selection. The staged
`vgpu-selftest` also branches on context.

| Host and request | Published accelerator |
|---|---|
| `oneios-gpu-amd=1`, 3D state 3, AMDGPU context 2 | `AGXAccelerator` with `OneiOSRadeonMetal`, `OneiOSRadeonMetalDevice`, `OneiOSDrmContext=amdgpu`. Independent of `oneios-gpu-metal`. |
| AMD requested without matching 3D and context, or a known non-MSM context without AMD requested | None |
| MSM context 1 or unread context 0, AMD absent | `NativeAdrenoMetal` when 3D is available. `oneios-gpu-metal=0` suppresses it, 1 can force it for host tests. |

- Radeon permits virtgpu open `0x4149` and progress markers `0x4147xxxx` with nonzero low
  bits. It logs the first 32 DRM contexts. 0108 derives the 0039 clients filename from the
  selected plug-in name, reports alternate plug-in visibility under `/System/Library/Extensions`
  and includes `OneiOSRadeon*` in dyld tracing. S24 Ultra retains `NativeAdrenoMetal.clients`.
- `oneios-gpu-amd-cpu` follows Jesvi-iOS's core-renderer policy (`a13e406`), including
  backboardd and SpringBoard. Both `copyProperty` and `serializeProperties` hide all five
  discovery keys from listed processes. Matching supports `*` suffixes and truncated command
  aliases of at least 15 characters.
- With a compatible kernel and `OneiOSRadeonGL.bundle` in the add-on, xnuhost can add
  `oneios-gpu-amd-gl=1`. Then every process sees `IOGLESBundleName=OneiOSRadeonGL`. The
  four Metal-related keys stay hidden for the listed processes, allowing CoreAnimation's
  GLES renderer. Otherwise the stock bundle name is `AppleMetalGLRenderer`. See the
  [A56 GPU design](../../../docs/a56-gpu.md) and [choice tests](gpu/tests/test_choice.c).

The initial host build and staging tests covered selection. The candidate `f8def7dad866`
was never published. Historical collection `181d8bf2d60a` included 0108 and 0109, before
GL support. Use [current release pins](../../release-kernel.txt) for version selection.

## IOKit compatibility hooks (0111, 0112)

Both hooks default to zero in the kernel. **Gate every optional hook before evaluating
caller arguments, casts, metaclass/provider lookups or dereferences.** See
[host checks](../../tests/host.sh) and [invariants](../../../.github/scripts/check-invariants.sh).

- `oneios-gpu-role=1` is supplied by several profiles including S24 Ultra. RunningBoard's
  `RBXNUWrapper` opens the `IOGPU`-adopting `AGXAccelerator` with type `1 | options << 16`
  (options < `0x100`). The accelerator normally refuses it (`0xe00002c7`), leaving a nil
  device reference. For callers with `com.apple.private.set-gpu-role`, 0111 supplies
  `OneiOSGPURoleUserClient`, adopting `IOGPUDeviceUserClient` once. Selectors 0, 2 and 4
  accept no input and return exactly `0x40`, `0x218` and `0x20` zero bytes. Selector 33
  accepts two scalars (PID, role) without output. Invalid shapes return bad argument,
  unknown selectors unsupported. Success has no effect on GPU scheduling.
- `oneios-display-trim-layers=1` is experimental. `NativeLegacyDisplay` advertises
  `IOMFBNumLayers.MaxNumLayers=1`. QuartzCore sometimes marks null layers 1 and 2 updated
  and disabled, triggering two `SID: 0x0 … not found` lookups per swap. Before
  `callExternalMethod`, 0112 clears both masks for empty disabled layers beyond capacity
  that never held a surface this boot. It touches only the in-band `0x6e0`-byte swap.
  Reports occur on trims 1, 100, 10,000 and 1,000,000.

## NECP signing-identifier retry (0113)

Ported from `brunostjohn/ios-on-switch-lmao` `0150b66424`, `BSD-2-Clause-Patent`.
On 24A446/24B119, `networkd` pairs standalone `NECP_KERNEL_CONDITION_SIGNING_IDENTIFIER`
rules with DROP flag `0x08`. XNU 12377.121.6 checked signing identifiers only inside the
APP_ID branch, ignored them during policy deduplication and ignored the retry flag.
This dropped `sharingd` local-network connections over `awdl0`.

0113 defines user and kernel `DROP_FLAG_RETRY_SIGNING_IDENTIFIER` variants in `necp.h`,
adds null-safe identifier comparisons to `necp_kernel_socket_policy_is_unnecessary` and
evaluates identifiers independently of APP_ID. `necp_socket_check_policy` defers standalone
rules via `skipped_signing_id`. When a flagged DROP follows a deferral,
`necp_socket_find_policy_match_with_info_locked` restores the session snapshot and retries
with `check_signing_id=true`. Host checks alone cannot establish AirDrop interoperability.

## CPU and memory behavior

### Attribute traps (0114)

From `YMGPwcca/OneiOS` `81617086`, `43676bb5` and `964c36af` (0083 portions).
`oneios-cpu-diag=1` enables per-PID, selector and result counts. Each kind has 1,024 keys
and 16 probes, without allocation, user-memory reads or result changes.

| Kind | Selector and result |
|---|---|
| 1 | `madvise` advice, 0 or errno, `last_len` in bytes |
| 2, 3 | Failed Mach trap number and full 32-bit `kern_return_t`, direct (including argument-copy errors) or continuation |
| 4 | Out-of-range or `kern_invalid` trap preceding `EXC_SYSCALL`, result 0 |
| 5, 6 | Port-returning trap that returned `MACH_PORT_NULL`, direct or continuation, result 0 |

Logs start at 64 and double (also first occurrence for kinds 4–6), up to 384 per kind.
Send, receive and operation timeouts only increment counters. `oneios-perf` reports window
totals, continuation counts, missing slots, timeout classes and per-advice count, KiB and
failures. `oneios-errno-summary=1` separately controls 0034's failed BSD summary.

Check `hosted_diag_enabled()` before `current_proc()`, arguments or trap-number reads,
again before `mach_trap_table[]`, and `hosted_cpu_diag` before saved x16 on continuation.
The disabled path costs one load and branch.

### Mi A3 LaunchServices placement (0115)

On a 2.3 h Treble standalone run (24B156), `lsd` used 100–155% CPU, only 0–3% system.
Without a saved database it spent 4.5 min in cleanup then registered 347 apps and 495
extensions at about 6 s each. The [24A446 comparison](notes-startup.md) suggests roughly
three hours for full seeding. Ending before save repeats that work next boot.

The 843 `set_data_protection … UNSUPPORTED` entries concerned 843 different containers.
Registration continued under 0022 despite missing `MNT_CPROTECT` visibility in that build.
The 16 MB watermark diagnostic left PID 124 running. See [later Data patches](notes-later.md).

`perf: qos:` showed default-class work at 15–27% on each A53 (capacity 572) and 0–1% on
A73s (1,024), which were 34–77% idle. One busy thread could not saturate four E cores to
trigger 0085 spill. Both clusters already spent 100% of the window at top clock.

Before `droidvm_cpufreq_attach`, `oneios_board_late_start` applies
`oneios-cpufreq-classes=MASK` to preferred cluster and boost as `(MASK & 0x3f8) | 8`,
retaining realtime. A missing weak symbol logs no change. `0x3c8` adds default and
user-initiated classes to `0x188` (realtime, UI, above-UI). Mi A3, S24 Ultra and S23 use
`0x3c8` unless overridden. Confirm `oneios-cpufreq:`, the DroidVMCpufreq mask, default
work moving to CPU 4–7 and faster registrations. The Mi A3 report established the baseline.

### Advisory reclamation (0116, 0117)

A hosted refmod clear can synchronously unmap a page that libmalloc touches again next
frame. 0116 skips deactivation for eligible `MADV_FREE_REUSABLE` and `MADV_FREE` calls.
The map must be a nonkernel pmap with a ledger, the range nonempty and at most 4 MiB,
and available memory at least 1,024 MiB. For a finite positive jetsam limit, the settled
balance must be nonnegative and `balance + bytes < limit / 2`. Reusable ranges still pass
the shared range-lock check. Pageout can compress dirty pages later.

`oneios-madv-reusable-skip=1` is the default. Check `oneios-perf: 0116:` for separate
reusable/free skips. Value 0 restores normal refmod handling with
[0126](notes-later.md) off. If `oneios-reusable-keep=1`, reusable requests take 0126's
ledger-preserving path instead.

S24 Ultra 120 Hz Home Screen swipes, 2 December 2026. The baseline used 5,888 MiB locked
RAM, 2,250–2,660 MiB available and zero jetsam kills. In 30 s, 66,209 `madvise` calls
included 35,709 from backboardd (11.93 CPU-s). 144,636 refmod unmaps and 134,744 fast
fills accompanied 51.19 s of host maps on release and 7.38 s of synchronous unmap orders.

| Metric | Before | With 0116 |
|---|---:|---:|
| Mean `madvise` | 334 µs | 12–24 µs |
| backboardd fills / own unmaps | 84,843 / 89,359 | 1,404 / 2,198 |
| User TLB word wait | 18.94 s | 0.12–0.59 s |
| Swipe rate | 37.5 fps | 55.5–63.0 fps (median interval 10.5–12.6 ms) |

The second run skipped 79,455–107,816 reusable calls per 30 s, booted in 59.4 s and
recorded 45.5 °C idle SoC temperature. Skipping in the kernel still leaves syscall costs,
about 4 s per 58,000 backboardd calls at 70 µs each.

0117 comes from `DriftCore647/OneiOS-S25-Ultra` `2c07baaf`. For exact executable basenames
in `oneios-malloc-reclaim`, `exec_extract_strings` adds missing `MallocNanoZone=1`,
`MallocAllowInternalSecurity=1` and `MallocDeferredReclaim=1` for xzone batching in the
`vm_reclaim` ring. `oneios-malloc:` reports how many were added. The kernel list starts
empty. Several device profiles supply `backboardd,SpringBoard`. The table measures 0116
alone and does not quantify deferred reclamation.

## Storage timing and APFS startup

[Hosted disk](storage/OneiOSHostedDisk.cpp) adapts the disk counters from
`YumikoHayamato/OneiOS` `0432e7df`. xnuhost checks chunk hashes separately. The GPU report
thread calls weak `oneios_disk_report` every `oneios-gpu-report` seconds (default 10).
`oneios-disk:` includes elapsed span, requests, timeouts, KiB, device and gate times with
maxima, and flush count and time. Device time runs from notification to completion, including
late flushes serviced by xnuhost's flush thread. Gate time is caller contention.

Accounting uses two clock reads per request and two per gate acquisition. Reporting tries the
gate without blocking, so a busy disk reports next time over a longer span. Idle disks stay
silent. Requests normally have a 5 s deadline. A late flush may wait 60 s before reset.

**IOBSD lock ordering.** After `nx_mount`, `AppleAPFSContainer::start` could hold
`apfs_global_mtx` while waiting for IOBSD. On the IOResources config thread,
`com_apple_filesystems_apfs::start` needed that mutex to finish matching and deliver the
notification. Two checks close different windows.

1. [The disk personality](storage/OneiOSHostedStorage.cpp) requires `IOResourceMatch=IOBSD`
   so `startCandidate` waits for `bsd_autoconf()` to publish the resource.
2. Before `registerService()`, `waitForIOBSDMatched` checks `IOResources` with
   `gIOResourceMatchedKey=gIOBSDKey`. Publication precedes completion of `doServiceMatch`.
   A successful match is cached. A 30 s timeout logs a warning and startup continues.

The 24B156 build and host invariants checked this ordering. Device validation requires
observing successful APFS startup without the timeout or deadlock.
