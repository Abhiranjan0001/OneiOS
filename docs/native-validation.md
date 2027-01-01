# Native runtime validation records

[Native runtime](native-runtime.md) · [Engine selection](architecture.md#engine-selection) · [Current implementation](native-implementation.md)

These December 2026 records describe specific builds. A first frame, a KMS
mode and a short burst of flips answer different questions. For a change to
device defaults use a [matched comparison](native-startup.md#existing-phone-baseline)
including return after normal stop and failure.

## Validation status

[Early Linux and Android build checks](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/native-validation.md#L16-L35) covered the supervisor,
CPU affinity, realtime limits, child cleanup, device adapters, scanout protocol,
fence transfer, reconnects, packaging and firmware tools. Treat counts there as
historical. For current build commands see [iKernel](build/ikernel.md). Signed
[stopped-root checks](build/v54.md#compare-stopped-root-tests) run on the phone.

### December 13 baseline

The Galaxy S24 Ultra (SM-S928B, Adreno 750) ran native iPhone18,2 V54AP on
iOS 27.2.1 24B156 with iDroid inputs at `3bf37771`. The
[original component matrix](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/native-validation.md#L138-L166) records the Android ARM64 build,
the OneOS app branch, 32 kernel modules, six-buffer scanout, 15 GPU patches,
host suite counts and the outstanding checks at that time.

- **Boots 12–14.** Launchd, BackBoard, SpringBoard, Camera, MapKit, WebKit,
  widgets and posters ran on Turnip Vulkan with Reims, Metal2Vulkan and
  `DisplayLinks.inc`. Acquire fences and opaque XB24 fixed top-edge flashing.
  GPU completion delivery median and mean were 0 ms, GPU frames about 3.7 ms,
  CPU about 30.3% of one core and case 31–34 °C. No dropped frames or CPU
  `IDFB` fallbacks were logged. The observed ceiling was 53–59 FPS.
  AAudio MMAP exclusive, `IDVL` volume, CS40L26A haptics, touch, motion and
  return with SELinux enforcing worked.
- **Boot 17.** `guest ready: first frame` reached the watcher. Reims logged
  `120000 mHz source=kms-ready`, 0 ms p50 delivery and zero drops or `EBUSY`.
  Wi-Fi joined in 0.92 s (table 208, TCP tuned). Case measured 29.3–30.4 °C
  and SoC 37.1–45.9 °C. Sustained 110–120 FPS and 300–400 Mbps were targets.

### December 14 and later S24 Ultra boots

[Boots 21–23](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/native-validation.md#L36-L90) predate today's engine selection. Boot 21 recorded
Wi-Fi association and DHCP.

| Run | Evidence | Limits |
| --- | --- | --- |
| [22, app code 302](https://github.com/akshaynexus/OneiOS/commit/8f6154f2) | Temporary `ikernel-realtime=0`. First content at 11 s. A 20 s hold returned in place after 70 s with SELinux enforcing and `session: none`. Override removed. KMS 1440×3120 at 120 Hz, 65 DMA-BUF frames in 1.02 s, no drops or release waits. | Startup sample only. H.264 and HEVC encode advertised, empty decode list. No camera, clock, playback, input latency or sustained animation check. |
| 22, resources | Eight CPUs, 1,792 MiB return reserve, no session RAM cap or lock. No cgroup swap control. Swappiness went to 0 then back to 130. Over 30 s, zero swap-out, 26.4 °C case and 44.4 °C SoC. CPU7 averaged 1,318 of 3,398 MHz at 20%. | This interval cannot establish swap behavior under sustained pressure. |
| 22, longer run | Logo remained after first-frame marker. 91 flips without drops or busy commits. BackBoard and SpringBoard queues drained. One UI returned enforcing. | CommCenter hit a null PDP helper before QMUX. The connection to the stall remains unproven. |
| [23, iKernel only](https://github.com/akshaynexus/OneiOS/commit/9e268b6b) | AppleIPAppender opened its client. Modem connected after `PowerOnModem`. No CommCenter faults for 87 s. Two consecutive 10 s windows had 1,201 flips each without drops. The owner confirmed iOS, lock clock and OneiOS telemetry. | First window sample 70.2 °C SoC, 44.3 °C case, 415% CPU. Peaks 97.7 °C and 46.3 °C. Some presents exceeded 50 ms. Flashes, lock crash, cellular error and rear-camera regression remained. |

Boot 23 also captured BLE advertisements, speaker PCM, haptics, gyro and both
landscapes. S Pen registered without samples. Those logs cannot verify pressure,
hover, Bluetooth audio or iPhone AirDrop. See [AWDL](hardware-airdrop.md#native-ikernel-awdl)
and [peer discovery](airdrop.md).

### Boot 35 display startup verification

`chronod startup: BackBoard swaps ready` at 319894.127 preceded a successful
lock and wake without a Chrono abort. AOD was requested for 38.998 s. Both
locked samples showed unchanged retirement time and zero new frames. Active
display measured 119.8 FPS after wake. [Physical self-refresh remains unmeasured](native-supervision.md#always-on-display-on-existing-v54-and-v68-registries).

## iDroid backports

The active pin is `1a7bdada`. See the [compatibility audit](port-handoff/idroid-1a7bdada.md)
for coverage and exceptions. Earlier comparisons have different endpoints.

| Record | Coverage |
| --- | --- |
| [December 14](port-handoff/idroid-60c27551.md) | 215 commits including `73f15079`. Mach identity, IOKit registration, CoreVideo alignment and [socket and semaphore lifetimes](port-handoff/safari-boot47.md). |
| [December 15](port-handoff/idroid-c5efe1f5.md) | `c5efe1f5`. S24 Ultra named semaphores and Mach handles. See [guest changes](port-handoff/idroid-guest-c5efe1f5.md). |
| [Second pass](port-handoff/idroid-next.md) | kqueue teardown, readiness, VM accounting, semaphore and exit ordering, workgroups, initialization, IOSurface and GPU transport. The handoff includes stopped-root `backportcheck` results and rollback. |
| [December 18](port-handoff/idroid-ab9709aa.md) and [December 20](port-handoff/idroid-225b97ce.md) | `ab9709aa` and `60710777`. Eight and 30 kernel changes respectively. GPU rebases retained PCM16. Host evidence at review time. |

On SM-S928B Boot 48, semaphore changes reached a fenced 1440×3120 Vulkan flip
and a 256-byte CoreVideo default. Later event-right and workqueue changes had
host coverage only at that point. See [rear preview](userland.md#v54-rear-camera-on-boot-48).

The [comparison through 72f59f75](https://github.com/tiann/iDroid/compare/3bf37771725bf09e4e95c1e4a2e5e5575ac6e889...72f59f7502cefc6462147c0cd76b5abd9d09c43e)
also supplied wallpaper assets (#1048), negative DNS (#1051), linear surfaces
(#1050), threadgroup limits (#1132), frame threads (#1176), early context release
(#1188), padded texture sync (#1194), ten-bit YCbCr (#1310), recording listeners
(#1326) and parts of #1362 for socket units and static host info. These changes
had host tests or Android builds. SurfaceFlinger pacing does not apply to KMS.

## What ikernel uses on the S24 Ultra

[The design comparison](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/native-validation.md#L167-L207) describes earlier C++ and GSI paths.
The reference's 8 GiB arena and 96 GiB ceiling described virtual space.
A hosted sample held 5,120 MiB from 11,084 MiB total with a 2,048 MiB reserve.
Native iOS uses Linux threads, mappings, shared pages and sockets, with no
hosted vCPUs. See [live resource controls](native-supervision.md#full-resources-and-bounded-realtime)
and [current GPU choices](native-implementation.md#code-ownership-after-cutover).

<a id="maintainer-handoff"></a>
### Earlier standalone `runtime/native/` crates

[Bridge v1](../runtime/native/bridge/src/lib.rs) is a workspace member with
eight-byte `ONRT` lifecycle messages. [Memory](../runtime/native/memory/README.md)
models cgroup budgets, swap and return. [Display](../runtime/native/display/src/lib.rs)
models retirement after confirmed presentation. The latter two are standalone.
The live supervisor uses its [own adapters](native-supervision.md#hardware-adapters).

### Native clock and child notifications (2026-12-15)

[Commpage](../runtime/ikernel/src/commpage.rs) converts 19.2 and 38.4 MHz to
24 MHz by 5/4 and 5/8 with floor rounding. Tests compare wide arithmetic near
overflow. Other frequencies retain general conversion. Signal delivery and
`sigsuspend` read reap flags before exchange. Only a successful exchange claims
work. Empty paths avoid writes without changing `waitpid` semantics.

### errno across host signals (2026-12-25)

For Safari [#495](https://github.com/akshaynexus/OneiOS/issues/495) (tracker 79),
`posix_stat ... Resource temporarily unavailable` preceded a libc++ abort for a
missing LinguisticData bundle. Fault-handler futex waits could overwrite `ENOENT`
with `EAGAIN` or `ETIMEDOUT`. [Signal dispatch](../runtime/ikernel/src/signals.rs)
restores interrupted `errno`. `do_stat` saves it before device calls.
Host-only regressions cover a held write and missing path.

### Region lookups and Mach message storage (2026-12-15)

The earlier `/proc/self/maps` reader used binary search on complete chunks and
assembled split lines. A synthetic Linux comparison near the end of 4,096
alternating protections measured median 579 → 285 µs over nine pairs of
50 lookups. [Current region queries](../runtime/ikernel/src/memobj.rs) can use
`PROCMAP_QUERY` for point lookups or generation-tracked per-thread snapshots.
They skip `PROT_NONE` reservations and retain logical copy-on-write permissions.

[Mach messages](../runtime/ikernel/src/ipc.rs) fit up to 24 body bytes in a
128-byte block. A 256-byte block fits 25–128 bytes without descriptors or one
descriptor plus up to 64 bytes (60 for a 16-byte wire descriptor). This removes
one or two allocator trips per send and retirement but adds 64 queued bytes for
25–48-byte bodies without descriptors. Out-of-line data stays separate. Tests
cover short receives and successful delivery.

### Terminal settings

[Darwin terminal ioctls](../runtime/ikernel/src/bsd.rs) use Linux `TCGETS2` and
the `TCSETS2` family. Some older libc accessors collapsed two baud rates into
one. `termios2` preserves separate input and output rates, with input `B0`
inheriting the output rate.

### Media and swap pacing

[VideoToolbox](../runtime/ikernel/src/codec.rs) uses parallel workers for
visible BGRA to video-range NV12 and one dispatch for both decoded planes.
Packed strips use bulk copies. Padded rows retain stride. Host tests cover
H.264 round trips, odd heights, plane gaps and overlap rejection.
AirPlay mirroring needs a compatible receiver check.

With GPU host and staged driver active, `ikernel-swap-pacing=1` defaults on
including SM-S928 and SM-F946 (#444). [SwapBegin](../runtime/ikernel/src/iokit.rs)
waits only on unfenced queued surfaces. The worker wakes on empty-to-pending,
releases superseded surfaces outside the lock and keeps retire signals through
completion or timeout. Dequeue wakes producers before present. Power-off,
blank, unresolved and event-bearing records also break the wait. SwapEnd stays
asynchronous.

The normal deadline is two refreshes (16.67 ms at 120 Hz). After a longer
present allow three times that duration clamped to 100–250 ms. Two pending
frames allow 250 ms. Count paced calls and timeouts separately. Queue time
ends at dequeue. Present time covers the synchronous GPU host call.
Coalesced counts exclude power-off flushes. See [S24 Ultra measurements](gpu-measurements.md#s24-ultra-swap-pacing)
and the [original host results](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/native-validation.md#L216-L291).
