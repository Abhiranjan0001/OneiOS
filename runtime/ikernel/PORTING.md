# Native iKernel porting reference

The Rust port began with tiann/iDroid `kernel/` at `2340844`
(GPL-3.0-or-later). Compare the [reference checkout](../../docs/references.md#native-runtime-reference-pin) at
`external/ikernel-oneios/kernel` with the
[compatibility audit](../../docs/port-handoff/idroid-1a7bdada.md).
Changing the reference pin does not update Rust.

## Conventions

- Map each C++ file pair and namespace to a Rust module, for example
  `kernel/foo.cpp` and `foo.h` to `src/foo.rs`. Preserve snake_case
  functions, `kConstant` and `g_global`. The crate permits those names.
- Preserve log bytes. `logf!`, `ilog!` and `fatal!` take printf formats and
  C-typed arguments through [snprintf](src/log.rs).
- Use `global::Global<T>` for aggregates with the original initialization
  or locking rules. Use relaxed atomics for independent scalar globals and
  `.init_array` for dynamic pre-main initialization. Preserve stronger
  ordering where synchronization requires it.
- Use [crate::sys](src/sys.rs) for Linux ARM64 ABI details including
  `ucontext_t`, signal records, HWCAP, errno and missing Android bindings
  (`dup3`, private futex operations, `FUTEX_WAITERS`, `FUTEX_TID_MASK`
  and `SCHED_OTHER`). Explain why each unsafe block is sound.
- Implement functions completely. Record missing behavior in the
  [subsystem notes](../../docs/port-handoff/README.md#parts). Never stub
  success. The original `todo_port!` marker is retired.
- [build.rs](build.rs) generates trap and MIG names for `src/gen.rs` from
  copied `kernel/gen/*.inc` tables and assembles [entry.S](src/entry.S)
  with NDK Clang, including the [RCpc2 guest memory helpers](../../docs/port-handoff/idroid-rcpc2.md).

## Build and test

From the repository root with [native prerequisites](../../docs/build/ikernel.md),
use the following commands. `main` is enabled by default.
[Cargo](.cargo/config.toml) uses [ndk-cc](../ndk-cc) for static ARM64 API 30
linking. Building `bin/ikernel` does not install it.

```sh
cargo fmt --manifest-path runtime/ikernel/Cargo.toml --all --check
runtime/ikernel/test-host.sh -- --test-threads=8
(cd runtime/ikernel && cargo check --locked --target aarch64-linux-android --all-targets)
oneios-tool build ikernel rust
```

Run focused checks with `runtime/ikernel/test-host.sh -- FILTER...`.
[Original validation records](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/runtime/ikernel/PORTING.md) distinguish host regressions and
Android linking from phone runs. Unless a device is named, behavior below
describes implementation and host contracts.

## Dispatch worker reuse

A workqueue request reserves distinct idle workers under the worker list lock.
The requesting thread drops the lock before waking them. An early worker that
finishes and parks again cannot consume several slots in that request.
When a stack returns, the IPC table clears the worker's voucher and restores
its stable thread port in one critical section. The wake still validates the
port before the next upcall. A failed host priority change leaves the cached
priority unknown so that the worker can retry it. These changes do not set
the thread count of an application or override Android thermal limits.

## Explicit phone layouts

`--phone-display WxH@SCALE` accepts heights up to 22.5:9 rounded to even
points, including `720x1800@2` and `1080x2700@3`. Device profiles and the
Ultra canvas stay separate.

`--device-model iPhone18,2` changes the iOS label and cache key for one boot.
Use iPhone, iPad or iPod followed by two comma-separated integers 1–99
without leading zeros. Omit it to restore the installed label. The root
still defines board, panel, firmware and provisioning identity.

## Registry-backed boot UUID

The registry caches [`kern.bootuuid`](https://github.com/tiann/iDroid/commit/6e739b2a)
under the loader lock. It identifies the Mac System volume and returns
ENOENT without it. `kern.bootsessionuuid` is per boot. Filters
`iokit::tests::bootuuid bsd_sysctl::tests` cover both results, NUL and bounds.

## System V shared memory

[Darwin shared memory](https://github.com/tiann/iDroid/commit/7bc3e7b9) uses per-boot `.ikernel-shm` files and the guest
VM allocator. `shmget`, `shmat`, `shmdt` and `shmctl` share 128 segments
(up to 256 MiB each) and 2,048 attachments. `IPC_RMID` unlinks immediately.
Only fork inherits mappings. Detach, exec or exit retires them. Tests
`sysv_shm:: sysv_sem::` cover permissions, generations, Darwin layouts,
read-only aliases, fixed-address failure and fork counts.

## Mach ports and receive

| Contract | Behavior |
|---|---|
| [New receive rights](https://github.com/tiann/iDroid/commit/14f86cca) | Depth five lets CoreMedia add ten slots under the 1,024 maximum. Honor explicit limits and `port-limit`. Inline and OOL names share [the 16,383 port descriptor boundary](https://github.com/tiann/iDroid/commit/d426a125). |
| [port or name exhaustion](https://github.com/tiann/iDroid/commit/4b6fe7cf) | New thread, semaphore and timer ports return `MACH_PORT_NULL`. Failed thread restoration retains the owner's port. Handle-backed objects release once. |
| [Kernel-generated IPC](https://github.com/tiann/iDroid/commit/f740fb17) | XNU security token `{0, 1}` and zero audit token. Task sends snapshot sender identity at send time. Preserve receive context through peek, delivery and no-senders notifications. |
| [Mach receive copyout](https://github.com/tiann/iDroid/commit/bfb3e0a5) | Return `MACH_RCV_INVALID_DATA` for header, descriptor, body, trailer or auxiliary faults after ordinary ARM64 CoW and remote mapping retries. Undo only newly inserted rights and OOL mappings. `MACH_RCV_LARGE` retains oversize messages. Keep two common rights on stack and avoid Android syscalls per descriptor. |

`ipc::tests` and `mach::tests::msg2` cover exhaustion, restored owners,
queue growth, protected pages, merged rights, send-once and timeout or
send-only vectors without writes. The Android fault landing path still
needs device execution. The thread policy test
`a_policy_reaches_the_thread_its_port_names` owns its task and protects
the shared table until worker exit.

## IOSurface attachment publication

[Bulk-only metadata](https://github.com/tiann/iDroid/commit/8624d14f) publishes an eight-byte dictionary at seed three.
Selector 27 holds the local mapping and the keyed selectors' shared lock.
`iosurface::tests::bulk_attachments` checks exact bytes, partial and missing
input, the next keyed seed and preservation of keyed data. See
[selectors 9–11](../../docs/port-handoff/idroid-next.md).

## Kqueue readiness

The nonblocking eventfd tracks [the first and last ready knote](https://github.com/tiann/iDroid/commit/393d2876).
`EV_CLEAR` gets one edge per drain/refill. Partial batches stay readable.
Disabling or deleting the last ready entry clears readiness across aliases.
`kevent::tests bsd::tests` cover poll, select, nesting, blocked close and
guest flag changes.

## Thread control and timing

[Self-suspend](https://github.com/tiann/iDroid/commit/5f3f8bc5) increments the count and parks at guest return. [Signal zero](https://github.com/tiann/iDroid/commit/c94e63f3)
checks the caller's task even after pthread exit. Report [Unsupported state requests](https://github.com/tiann/iDroid/commit/ed132c9c)
once per flavor/count in a bounded table cleared at fork. Interrupted waits
return [`KERN_ABORTED`](https://github.com/tiann/iDroid/commit/9bfeddca).
Wide timespec arithmetic handles the [64-bit nanosecond boundary](https://github.com/tiann/iDroid/commit/8891c7c2).
Use `signals::tests mach::tests commpage::clock_tests`.

## Atomic pselect

[iDroid #3777](https://github.com/tiann/iDroid/commit/de68fdd8) shares pending checks between `sigsuspend` and masked
`pselect`. Block deliverable host signals before checking. Use `ppoll`
for temporary masks and restore the host mask on every exit. Guest handlers
run under the temporary guest mask until sigreturn. Tests cover real
blocked SIGUSR1, queued signals, readable sockets, zero fds, timeout and EFAULT.

## Guest pipe EOF at image replacement

[iDroid #3776](https://github.com/tiann/iDroid/commit/6235e64d) tracks anonymous pipes marked through `pipe2`, `fcntl`,
`FIOCLEX`, fd guards and `dup3`. After spawn actions or exec, close only
matching inodes still marked CLOEXEC. Fileports stay in the
[keeper](../../docs/port-handoff/fileport-limits.md). Release the AIO
queue before slow replacement while the slot lock protects submissions.
Fork snapshots and rechecks pending destinations in the child. Test EOF
before exit, reused slots, FSEvents and fork races. `abi-exec_pipe` and
`openlock` still need guest execution.

## Host VM statistics

[iDroid #3994](https://github.com/tiann/iDroid/commit/91e82e74) supplies 12/14/15-word legacy and 24/38/40-word wide
replies. Count 16 KiB pages from one Linux meminfo sample. Missing occupancy
or short buffers give KERN_FAILURE. Unsupported events stay zero. Reporting
preserves reserve and pressure policy. Test wire layouts with synthetic
samples and initialize an IPC task before isolated remap checks.

[iDroid #3887](https://github.com/tiann/iDroid/commit/9521395b) returns five `VM_REGION_TOP_INFO` words. Count a guest
page once if any constituent host page is resident. Both recurse forms
return a depth-zero leaf. Limit full scans to 64 MiB and queries to the
calling task. Regressions use guarded private and shared mappings including
two writes in one guest page.

## Memory pressure after a restart

Capture 0.1.110 showed 35 jetsam kills, four of MercuryPosterExtension,
the last two 20.69 s apart at levels 10 and 11. [iDroid #3856](https://github.com/tiann/iDroid/commit/b4fb2650) doubles
successful per-path kill intervals from 20 to 640 s. Reset after two quiet
intervals. Severe pressure uses 20 s. Reserve fallback can use that floor
after other candidates in the tier.

Keep 12% and 6% thresholds, 8/16 process limits, camera and daemon
exclusions, WebKit rules and return reserve. Apply [S23 Ultra priority rules](https://github.com/akshaynexus/OneiOS/commit/8bfd9dbc)
within each pass. Recheck the process before delivery. Skip promotion or
exec without consuming budget or recording the old path. On Mac protect
attached wallpapers and interactive panes until severe pressure or final
reserve fallback ([#3982](https://github.com/tiann/iDroid/commit/1410b2f9) [#4027](https://github.com/tiann/iDroid/commit/861e890d)). Compare `ikernel: jetsam:` intervals,
levels and return logs together. Device impact remains unmeasured.

## Guest memory priority queries

[`memorystatus_control` command 1](src/proc/memory.rs) requires guest root
or the existing entitlement. Query size or copy effective priority, user
data, footprint limit and state per the [XNU 12377.121.6 ABI](https://github.com/apple-oss-distributions/xnu/blob/xnu-12377.121.6/bsd/kern/kern_memorystatus.c#L6992-L7156).

| Request | Output |
|---|---|
| List | 24-byte entries in priority-band order, excluding launchd and exited processes |
| PID | Includes unreaped processes. The 128-byte form adds priority start time. Return size remains 24. |

The [S22 Exynos report](https://github.com/akshaynexus/OneiOS/issues/677#issuecomment-8197240270)
showed a warning before a JETSAM exit. The stub had returned zero bytes.
The source of errno 78, exit and sign-in failure remains unverified.
On S24 Ultra SM-S928B iOS 27.2.1, launchd got `result 24 errno 0` even
for an unreaped PID after `sender -1`. Settings still returned generic
verification failure for a deliberately wrong password.

For an authorized retest, temporarily set `ikernel-log=memorystatus`.
Match `ikernel: memorystatus_control` and `ikernel: jetsam exit` with guest
PIDs and `ikernel: jetsam:` memory readings. Negative sender means iKernel's
reaper, positive means the requesting guest PID. Restore the prior setting.

## Process identity and file metadata

| Interface | Required behavior |
|---|---|
| TIOCPTYGRANT ([iDroid #3836](https://github.com/tiann/iDroid/commit/af98ebaa)) | Record the granting task's real UID and tty group 4 in shared guest state for all observers. A new master clears a recycled number. Preserve host node and mode. |
| Installer links ([iDroid #4007](https://github.com/tiann/iDroid/commit/37b7b0a2), [iDroid #4100](https://github.com/tiann/iDroid/commit/3e42983f), [#3215](https://github.com/tiann/iDroid/commit/d5a2e021)) | Inherit parent ownership where symlinks lack xattrs. Apply no-follow to lookup and attribute operations. Quarantine removal on links and O_PATH returns ENOATTR, bad descriptors EBADF. Keep fstat/lstat identity and allow mkbom to enumerate O_SYMLINK directories. |
| Package data ([iDroid #4101](https://github.com/tiann/iDroid/commit/40aed298)) | Reject `com.apple.decmpfs` sets by path or descriptor with ENOTSUP. Without a transparent decompressor AppleFSCompression must retain the data fork and BOM bytes. |
| Finder ([iDroid #3215](https://github.com/tiann/iDroid/commit/d5a2e021)) | Default Applications to root/admin (80), unmarked children to root/wheel and home to 501/staff (20). Preserve explicit root/wheel. Metadata reads require no write. Check supplementary groups and virtual mode on the opened inode before truncating. |
| Sealed System ([iDroid #3798](https://github.com/tiann/iDroid/commit/fe8bd7f1)) | Return whole seconds for Mac stat, fstat, getattrlist, process vnode and clone sources. Preserve underlying precision and Data nanoseconds. |
| Audit syscall 350 ([iDroid #3807](https://github.com/tiann/iDroid/commit/c580108d)) | Without a guest trail, Mac shutdown can pass `au_close`. Check effective root before the 32,767-byte limit. Never read payload or contact Android audit or power services. Guest restart remains unverified. |

[iDroid #3838](https://github.com/tiann/iDroid/commit/d6b1fdd0) supports `ps` and `pkill -f`. Record wall time at process
creation. Fork and spawn get new times, exec preserves birth. Return identical
seconds and microseconds through `kinfo_proc` and `PROC_PIDTBSDINFO`.
Publish path, UUID and up to 1 KiB of complete initial arguments together
on exec. Fork copies them. `KERN_PROCARGS2` is read-only for root or
matching effective UID, excludes exited processes and omits the environment.
Test eight-byte path padding, size queries, short reads and replacement.
`abi-psinfo` still needs guest execution.

## Mac casefold volumes

[iDroid #3633](https://github.com/tiann/iDroid/commit/e9e8c479) checks `FS_IOC_GETFLAGS` on the directory or file's parent
for `_PC_CASE_SENSITIVE` and `VOL_CAP_FMT_CASE_SENSITIVE`. Unknown filesystems
remain case-sensitive. `--casefold-volume PATH` assigns a distinct fsid
to one existing casefold directory under `/Users/darwin/` without changing
host flags. Reject links, ambiguous components and folding or unknown
parents. Renaming the mount or ancestors returns busy. Cross-volume links
or moves return EXDEV. Tests injected the flagged inode. A real casefold
volume and Mac boot remain unverified.

## Sealed linker scans and VM reset

[iDroid #3890](https://github.com/tiann/iDroid/commit/bdfd9def) indexes up to 16,384 candidate offsets per sealed Mac dyld
segment. Key by device, inode, size, mtime, ctime, slice offset and length.
Fully scan other segments, mutable files and oversized indexes. Use fresh
writable mappings, checked instructions and current-slide branches.

On exec clear allocator bits only through the highest touched range
outside the permanent commpage. Rebuild the bound from retained read-only
cache. Test both address-space halves, retained range and changed file
identity. No device speedup was measured.

## Mac directory descriptors

[iDroid #3895](https://github.com/tiann/iDroid/commit/f60582e2) reuses sealed in-root descriptors for `fchdir`,
`__pthread_fchdir` and `getattrlistbulk`. Reject truncated paths. Walk
deleted or mutable paths including `/usr/local`, `/System/Volumes` and
`/System/Library/Caches`. Read an immutable parent's inode once per bulk
call requesting it. Thread-local relative lookup rechecks device and inode.

## Optional direct Mac lookup

Standalone `--direct-lookup` defaults off. Use only where host filters
permit `openat2`. Validate every absolute path beneath `/Applications`,
`/Users`, `/Library` or `/private/var`. Never follow links directly. Dot
components, trailing slashes, failures and descriptor or fork contention
fall back to the guest walker. Reuse stat for directory changes. Regressions
cover symlink replacement, cwd checks and fork/dup gates.

## Guest platform categories

For either iOS bundle-directory spelling, teamless migrated system apps
require a `com.apple.` signing identifier for the guest platform bit
([iDroid #3961](https://github.com/tiann/iDroid/commit/b52b9ca3)). Share the decision across status and validation while
preserving entitlement flags. Non-platform ad hoc and IDROIDAPPS builds
report development, others category 4. This classification performs no CMS
verification and grants no host permissions.

## Mac profile vaults

After entering a profile, even guest root receives EPERM for directory open
or either listing call on storage classes ending in `sandbox_profile`
([iDroid #3992](https://github.com/tiann/iDroid/commit/eb82bd14)). Check descriptors opened before entry. Keep Quick Look
cache and other classes available. Pair with the [Mac agent refresh](../../docs/port-handoff/fwprep.md#mac-shortcuts).

## Guest container identity and temporary exceptions

[iDroid #3996](https://github.com/tiann/iDroid/commit/6325c3eb) and [#4021](https://github.com/tiann/iDroid/commit/d17ee410) implement guest `sandbox_check` queries.

- The first matching targeted token can set the process's own container.
  Later offers cover their complete subject (≤1,023 bytes) until release
  or exec. Reject other processes' private handle queries.
- Read-only and read-write XML absolute paths match whole components,
  survive fork and cannot be revoked as handles. Even root path grants
  exclude keychain and keybag directories.
- Enforce guest mode checks and profile vaults for actual access. There is
  no general SBPL evaluator or host permission grant. Test issue, consume,
  query, release, exec, truncation and XML byte limits. Mac widgets and
  device file access remain unverified.

## ARMv8 signal-frame compatibility

[iDroid #3808](https://github.com/tiann/iDroid/commit/22bd755c) covers WebContent SIGILL at `frint32z d31, d0`.
Without FRINTTS emulate scalar FRINT32/64 Z and X on saved bits, preserving
FPCR, exception traps and sticky FPSR flags. Substitute a full barrier for
missing SB. Missing DIT reads clear and ignores writes with no timing
guarantee. The commpage advertises hardware capabilities only.
Tests cover both precisions, widths, rounding modes, random encodings,
edges and full frames. Verify Safari on an older CPU separately.

## Mach matching notifications for hotplug services

[iDroid #4217](https://github.com/tiann/iDroid/commit/b9405663) assigns a tagged wake port to each live matching iterator.
Message 53 carries the iterator right and 72-byte header. General interest
still carries a provider descriptor. Registration copyout activates both.
Last-right release withdraws unread callbacks. Check registry slot and
generation together. Test coalescing, kernel and guest sizes, replacement,
modem and battery consumers.

## External CarPlay digitizer

Behind the iPhone CarPlay gate, [IOHIDResource](src/iokit/car_touch.rs)
accepts validated receivers only from `/usr/libexec/airplayd`. Keep the
109-byte two-finger descriptor and 12-byte reports. [OEM HID](https://github.com/tiann/iDroid/commit/c1d26048) supports
packed or split reports with five contacts and a separate service for
keys, dials, hats and joystick directions.

[Report ID and range hardening](https://github.com/tiann/iDroid/commit/1a612fa1) binds all six touch fields to one Report
ID while allowing unrelated vendor inputs. Use 64-bit range, axis, selector
and coordinate arithmetic. Parse descriptors in the producer. Send bounded
monotonic snapshots across fork. A shared futex wakes backboardd. The reader
owns HID mapping, generation and contacts. Phone touches stay separate.
Use `iokit::car_touch::` and [receiver checks](../../docs/carplay.md#receiver-touch).

## Wireless CarPlay networking (`bsd_if`, `bsd_net`)

[bsd_if.rs](src/bsd_if.rs) reads `wifi_ifname=` from `uplink.state` to
select the live `en0` station alongside a cellular default. Match gateway,
MTU and metadata to that station ([iDroid `d0697505`](https://github.com/tiann/iDroid/commit/d0697505)).
[bsd_net.rs](src/bsd_net.rs) translates per-datagram Darwin `IP_TTL`
(1–255), reconciles embedded `IPV6_PKTINFO` zones via `link_local_zone`
and scopes
unbound `224.0.0.251:5353` NECP traffic to Wi-Fi. Preserve explicit binds
and `utun` ([iDroid `64dd7a24`](https://github.com/tiann/iDroid/commit/64dd7a24)).

Takeover cannot reuse Android panel `WifiNetworkSpecifier`,
`Network.bindSocket()` or `IDWF` links, auxiliary mDNS senders or
media-daemon scoping. Host checks passed 18 interface and 74 network tests,
with four network-namespace cases ignored.

## Wi-Fi scan generations

On 24B156 and 24C69, IO80211 sends both `SSID_STR` and `SCAN_SSID_LIST`
through `SCAN_REQ` (10). Decode v1 as follows.

| Offset | Field |
|---|---|
| 16 | Inline SSID length followed by 32 name bytes |
| 4,884 | For zero inline length in a 5,528-byte request, count up to ten rows |
| 4,888 | Each 56-byte row contains version, byte length, 32 name bytes and 16 security bytes |

Forward the inline or first usable list name byte-for-byte as a directed
probe alongside the wildcard. Otherwise wildcard reuse can miss the
target. Short SSID hashes and request 86 remain wildcard.

[First scan delivery](https://github.com/tiann/iDroid/commit/ea2d3cec) uses per-subscriber `SCAN_DONE` on real and reused
completion. `CURRENT_NETWORK` has a separate record. Each of eight
Apple80211 readers pins its own list through final EIO. Control Center
disconnect preserves cursors. Local or observed radio-off clears them.
A changed power-cycle counter at `GET_STATE` offset 100 also invalidates
views after unnoticed off/on cycles.

If `SCAN_RESULT` sees cached off, recheck before EIO in case another client
powered on. Share the powered snapshot for subsequent records. Discard
mixed generations and retry once. `wifi::tests` covers interleaving, empty
cache, two rollovers and external power-on. BSD replay sends wildcard,
GET 29, a directed 5 GHz WPA2 scan and a 656-byte simulated association.

S24 Ultra [#643](https://github.com/akshaynexus/OneiOS/issues/643), [#645](https://github.com/akshaynexus/OneiOS/issues/645) and [#646](https://github.com/akshaynexus/OneiOS/issues/646) showed scans without JOIN. Requested fields
and the reason wifid stopped remain unknown.

## Wi-Fi guest buffers and events (`wifi.rs`)

- [wifi.rs](src/wifi.rs) uses `vm::range_in_guest` to check whole spans before field reads,
  truncation or cursor changes. Null `req_data` with nonzero `req_len` on
  scan or associate gives EFAULT ([iDroid `3ff985c3`](https://github.com/tiann/iDroid/commit/3ff985c3)).
- Stream checked 4 KiB zero tails for fixed-size `supported_channels()`
  replies. Serialize `kev_ioctl`, `open_event_socket` and `fd_closed` with
  `KEV_FILTERS`, acquire/release tracking and nonblocking `CTL_OP_FILTER`
  sends ([iDroid `ffb5af58`](https://github.com/tiann/iDroid/commit/ffb5af58)).
- In decode and `apply_guest_power`, clear BSSID, frequency, SSID, RSSI,
  tx rate and security when off or below `LINK_AUTH`. Preserve `assoc_result`
  and associated zero-BSSID sentinels. xnuhost gates KEV on `LINK_UP`
  ([iDroid `703ba772`](https://github.com/tiann/iDroid/commit/703ba772)).

Host checks passed 23 Wi-Fi and 42 uplink tests. Run the latter with
`cargo test --manifest-path runtime/Cargo.toml --locked -p xnuhost --lib -- net_uplink::`.

## AirPlay display encoder (`ftvc`)

[iDroid #4521](https://github.com/tiann/iDroid/commit/9960640c) registers hardware-rated `ftvc` for iPhone airplayd when
the host advertises hardware AVC. This is independent of `--carplay`
and wireless CarPlay networking. [OCDC v1](src/codec.rs) eagerly opens
hardware so refusal permits software fallback. Pack full-range `420f`
and video-range `420v` NV12 with `StripPool::parallel_rows`.
[AVC](src/codec/avc.rs) and [bitstream](src/codec/bits.rs) helpers inject
missing variable-rate VUI timing and return `avc1` descriptions.

[Mode 11 low-latency AVC](https://github.com/tiann/iDroid/commit/0406b499) uses `AIRPLAY_DISPLAY_AVC_GOP`
(`u32::MAX - 2`) in OCDC and helper open messages.
[Display controls](src/codec/display.rs) request BT.709 limited-range SDR,
2.5–5.5 Mbps CBR with VBR fallback, 30 fps operating rate, 5 s fallback
IDR and zero B-frames. Clamp real-time PTS steps to 1–250 ms in microseconds
for MediaCodec. Preserve guest `CMTime`. Check `avgFps`, `avgKbps` and `idr`
at close. Host coverage includes `codec::`, `oneencoder` and `codec_link`.

## Mac panel motion

The [iDroid pointer pacer](https://github.com/tiann/iDroid/commit/8487278c) runs in the Mac panel reader. `IDPT` carries
five button bits, an absolute flag and two floats. `IDTP` and Mac `IDTC`
feed the trackpad. Replace only button-free absolute hover. Preserve drag
and trackpad order and times in groups of eight. Wait for bytes or refresh
deadline. Flush on transition, source change or disconnect.

Button changes include HID children. Disconnect releases only that source.
Untimed taps use nanoseconds for the 300 ms drag threshold. iPhone digitizer
input stays unpaced. Host tests passed 67 cases including disconnect and
multi-source ownership. Cursor image and tick comparisons require an image
channel and WindowServer sample clock, both absent.

## IPC checks

The [signed IPC check](tests/ipccheck.c) verifies one permit per POSIX
post (wake without increment, [iDroid #478](https://github.com/tiann/iDroid/pull/478)) and work interval and audit
session retirement on last send right ([iDroid #1748](https://github.com/tiann/iDroid/pull/1748)).
The [backport suite](tests/backportcheck.c) covers handoff rights, VM
alignment, headroom, UDP and 6,000 queue cycles after alias use.
`oneios-tool phone ikernel backportcheck` adds workgroup, once, kqclear
and exitquiet. See the [stopped-root procedure and results](../../docs/port-handoff/idroid-next.md#s24-ultra-verification).

## Native media I/O

- For [AirPlay HEVC](../../docs/port-handoff/airplay-mirroring.md), [the loader](src/loader/airplay.rs) applies
  [phone-11](https://github.com/tiann/iDroid/commit/2ec513e1) rate control only to the verified AVConference sender.
  Private cache writes force remap on next exec. Camera, ReplayKit and
  on-disk firmware stay unchanged.
- [Datagram controls and watermarks](../../docs/port-handoff/airplay-mirroring.md#video-datagrams) follow XNU. Cache kinds per descriptor,
  keep TCP autotuning and UDP buffer floor. [NECP delegation](src/bsd_net/delegation.rs) retains
  policy bytes and unread results. Cross-process offers use one bounded
  shared arena slot.
- The [file worker](src/bsd_aio.rs) supports positional regular-file I/O with
  `SIGEV_NONE`. Keep buffers until completion. Drain on close, replacement
  and exec. Fork starts empty. Carry registration generation through Mach
  IPC watches to exclude stale knotes. See [playback validation](../../docs/port-handoff/boot45-playback.md).

## GNSS at fork

[Guest GNSS](../../docs/port-handoff/idroid-gnss-fork.md) locks socket
path then descriptor table across fork and spawn. Children keep descriptors
and clear per-open fix and status. See [iDroid #4162](https://github.com/tiann/iDroid/pull/4162).
