# Safari playback across a native AirPlay route change

## Boot 45

On S24 Ultra 24B156 a new track stalled after receiver connection.
[Private capture references](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/boot45-playback.md#boot-45) distinguish two waits
on 14 December 2026 UTC. Neither identifies the blocking syscall.

- **11:08:09–15** Pair verification, route activation, NTP, TimeSync
  discovery and buffered audio succeeded. Safari moved from local
  MediaSource to a URL asset. Two HTTP 206 requests completed with
  expected lengths but the first disk-backed block never reached ready
  or WebKit `HaveMetadata`. Finalization and cache abort began at
  11:09:05. Later property requests queued.
- **11:13:02–11:14:42** WebKit GPU requested a sample-buffer audio
  renderer. Sub-renderers started but discovery stopped on a property
  change before central renderer completion, unlike local 11:07:10.
  Safari reported an unresponsive GPU at 11:13:42. The renderer watchdog
  ended the service. Its replacement succeeded.

## Native changes

[PR 275](https://github.com/akshaynexus/OneiOS/pull/275) left the watchdog and receiver clock negotiation intact.

- [File I/O](../../runtime/ikernel/src/bsd_aio.rs) supports 80-byte Darwin control blocks for regular files
  with `SIGEV_NONE`. Each task has eight outstanding slots and a lazy
  worker for ordered positional reads, writes and synchronization.
  It parks when idle. List waits accept null entries and share one
  monotonic deadline. Reap completed results after status checks.
  Cancellation can stop queued requests. Running transfers retain their
  buffer through completion. Signals and list submission remain unsupported.
- [Mach IPC](../../runtime/ikernel/src/ipc.rs) retains concurrent receive watches on a port, detaching
  prior receivers when rights move. The [event queue](../../runtime/ikernel/src/kevent.rs) rechecks registration
  generation after unlocking so old deletions and late callbacks cannot
  affect replacements or recycled knotes.

## Test and rollback

1. Compare [stopped-root tests](../build/v54.md#compare-stopped-root-tests)
   `aiocheck` and `clockcheck` before and after an authorized
   [iKernel-only update](../build/v54.md#update-a-stopped-native-v54-root).
   Use that guide for backup and rollback.
2. In a separate authorized session use [process snapshots](media-waits.md) and
   [native log collection](native-pull-log.md). Match daemon start times. The first
   worker read/write logs count and error only.
3. With low local volume run `oneios-tool phone media-sample` and open
   the printed URL in Safari. The [server](../../tools/oneios-tool/crates/oneios-phone/src/media_sample.rs)
   uses a temporary ADB reverse to loopback and verifies removal.
   Require contiguous coverage of 7,680,044 generated stereo WAV bytes.
   Play to 40 s, then replay and seek after shutdown.
4. With permission for the receiver, listen for sustained remote audio
   after a new track and route change. Connection, HTTP and local PCM
   progress alone cannot establish this.

The [unlinked-file fixture](../../runtime/ikernel/tests/aiocheck.c)
failed first write with Darwin 78 before replacement. Afterward both
16 KiB ranges, gap and guard bytes matched (two writes, two reads,
two reuses, 10 ms wait). Clock wait measured 10,081 µs with two local
clocks and stable session ID. Host tests passed 330 with four ignored,
including both watch deletion orders and slot reuse.

## Boot 46 on the S24 Ultra

Two [local tracks](boot46-pcm.md) used the same renderer service despite
the [missing routing job](media-routing.md). Safari wrote 65,536 bytes,
buffered without error and reached 40.000 s. Replay after listener
closure read 65,536 cached bytes and reached 22 s after a 10 s seek.

## Boot 47 on the S24 Ultra

File checks passed and clock wait measured 10,075 µs. The stock listener
started on demand. One process rendered a 30 s song interval, a 120 s
ad and 13 s of a 230 s track after Skip. The stationary next-track
timer coincided with the ad. The direct URL covered all bytes and
40.000 s. A 65,536-byte cached read succeeded after reverse removal.
These checks established local playback.

[Scanout windows](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/boot45-playback.md#boot-47-on-the-s24-ultra) covered 458.5 s
with 50,442 commits for as many requests, zero drops or release waits
and two 50 ms warnings. Busy compositor throughput reached 35,871
commits in 303.5 s (118.19/s). Case and SoC peaked at 39.1 °C and 93.9 °C.
Physical refresh was unmeasured.
