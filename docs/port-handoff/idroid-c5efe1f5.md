# Native IPC compatibility through iDroid c5efe1f5

Against [OneiOS 0d770207](https://github.com/akshaynexus/OneiOS/commit/0d7702078db000a93301b1d206256d936cbe0dc7), the [new reference range](https://github.com/tiann/iDroid/compare/3bf37771725bf09e4e95c1e4a2e5e5575ac6e889...c5efe1f58703263a01c37bf9b2a7309d6f10f957) covered 377 commits
(152 kernel), including 193 since the [previous review](idroid-60c27551.md)
(71 kernel). The [follow-up](idroid-next.md) implements the
[original findings](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/idroid-c5efe1f5.md#original-findings-before-the-second-pass)
on queues, VM, signals, workgroups, sockets, IOSurface and GPU lifetime.

## IPC regressions

- [POSIX semaphore count, #478](https://github.com/tiann/iDroid/commit/49602c173388570a60310478a40a4c4e57d09cc8). `do_sem_op` and `wake_all` incremented
  twice. A post permits one wait, then try-wait returns EAGAIN. Mach
  semaphores use a separate path.
- [Mach handle lifetime, #1748](https://github.com/tiann/iDroid/commit/7731da3ad16d33f261a9700720ea02739d32dcfb). `handle_object` now retires final work
  interval and audit session rights. Host tests exercised 65,536 releases
  per kind, duplicates, negative reference changes and copies surviving
  producer exit.

Preserve [thread-port identity](https://github.com/akshaynexus/OneiOS/commit/bb59cd9749858692e7768553bca56c49ea263873)
across recycled semaphore names ([#1986](https://github.com/tiann/iDroid/pull/1986)). Retest
[signals on destruction](https://github.com/akshaynexus/OneiOS/commit/4110c6cc589c92114892d85702ee05514af05af9),
[TCP half-close](https://github.com/akshaynexus/OneiOS/commit/1bc9838fa98e5df5f58b29bf903d63b01ef35aca) and
[IOSurface ownership](https://github.com/akshaynexus/OneiOS/commit/4fb8741ce2a70341ebc55c8472a1b4947eb46dfb)
independently. Cover registry node 40,000 beyond the original 8,192
`io_object_id` slots and trap 5 racing lookup and teardown.

The earlier S24 Ultra 24B156 capture reached `guest ready` after 12.9 s,
then 1 Hz AOD, with 16,293 successful presents and zero failures.
[Wallpaper tests](wallpaper-guest.md) did not reproduce the jetsam burst.
[Safari and Camera failures](safari-boot47.md) involved Mach semaphores and
socket registration. These logs do not identify either IPC fix as the cause.

## Phone verification

On December 15, 2026 a stopped SM-S928B iPhone18,2 24B156 root ran the same
signed [ipccheck](../../runtime/ikernel/tests/ipccheck.c) with only
`runtime/bin/ikernel` changed.

| Binary | Result |
|---|---|
| 0.1.92 `a8cd550ab3d3` | Extra permit, retained work interval and audit session names |
| `3844aab4fda0` | One permit, both names retired, clockcheck and aiocheck passed |

The subsequent boot also changed [V54 audio and camera](idroid-guest-c5efe1f5.md).
First frame took 11.2 s. All 2,564 presents succeeded. During 600 moves in
5 s, three complete scanout windows averaged 83.55 FPS with zero drops or
release waits. The longest KMS interval was 265.6 ms. Heavy samples at 95.7
and 95.0 °C SoC returned to nominal on the next sample. The mixed change
cannot establish a performance gain.

`oneios-tool phone return` restored enforcing One UI. Restoring the three
originals and reapplying the installed V54 kit reproduced all phone sums
and 22 backup hashes. Status showed `session none returned` and `ready 1`.

[Host results and device evidence](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/idroid-c5efe1f5.md#phone-verification) record
807 passes, ten ignored and six native targets built. The [xtool build](idroid-next.md)
restored four skipped shaders. C++ and Go comparisons stayed on the host.
Strict tool Clippy still had warnings at this revision.
