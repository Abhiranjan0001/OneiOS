# Safari during AirPlay, Boots 45 and 47

[Boot 45](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/safari-boot47.md#evidence) recorded Safari terminating an unresponsive
GPU process. Three web processes observed it and one hung again after
29.7 s. Boot 47 lacked that exit. Across the guest, 57 and 44 libdispatch
`EVFILT_SOCK` delete errors respectively indicate absent registrations
at deletion. Neither capture shows `unknown worker` or identifies what
blocked WebKit. Regressions need no guest URLs or media data.

## Socket events

[kevent.rs](../../runtime/ikernel/src/kevent.rs) adapts [tiann/iDroid #1350, 21b3c049](https://github.com/tiann/iDroid/commit/21b3c049ec4dbfe36d23a17a5cd62badad89d46e). Rust already locks
the queue on dup and close, so omit the C++ lock-elision bitmap.

- Distinguish peer FIN with unread bytes from full disconnect. Preserve
  reverse writes, pending errors and reset state including both closed halves.
- Deliver requested levels on change or new subscription. Stop requesting
  persistent Linux half-close after delivery.
- Start watches on accepted descriptors and all waiting aliases at connect.
  Later duplicates inherit pending connection state.

## Semaphore lifetime

[Boot 47](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/safari-boot47.md#semaphore-lifetime) showed eight Camera capture daemon
and one MobileSafari breakpoint at the same assertion.
`x16=-38` (`semaphore_timedwait_trap`) returned `x0=37` (`KERN_TERMINATED`).
The 24B156 Safari worker reached `_dispatch_semaphore_wait_slow` and
`_dispatch_sema4_wait.cold.3`. Two separate CoreMedia renderer creation
timeouts returned nil to WebKit.

[ipc.rs](../../runtime/ikernel/src/ipc.rs) adapts [tiann/iDroid #1584, 0a9ac172](https://github.com/tiann/iDroid/commit/0a9ac1728093f2bf2a3702acdec129d6523fa307). Hold the original port
slot and generation. Check issued signals or broadcasts before destruction
or interruption. With two waiters, one signal then destroy used to return
37 twice. Now one succeeds and one returns 37. Broadcast wakes both.
Name or slot reuse cannot consume another semaphore’s signal.

## Verification

```sh
bash runtime/ikernel/test-host.sh -- kevent::tests::sock_ ipc::tests::semaphore_
```

Four socket and three semaphore regressions failed before these changes
and passed afterward. The trace lacks signal order. For a separately
approved [iKernel update](../build/v54.md#update-a-stopped-native-v54-root)
compare link, tap and back navigation with local playback and, when requested,
AirPlay. Match input to page progress and exits. Check Safari and Camera
assertions separately from renderer timeouts. The GPU stall remains open.
