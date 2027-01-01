# Native Mach fileports after Boot 41

During YouTube Music playback on S24 Ultra 24B156, [Boot 41](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/boot41-ports.md#phone-evidence)
logged five `ipc: out of ports` failures in 451 ms. Fileports occupied
44,741 of 65,535 usable slots (68%). Another 13,819 held ordinary receive
ports. Only five lacked both receiver and send rights. Three
`xpc_fd_create failed: Too many open files` messages accompanied five
status 134 exits including backboardd and a UI restart. The snapshot
cannot identify the creating clients.

## Ownership

- [Mach rights](../../runtime/ikernel/src/ipc.rs) once kept fileports alive like fixed task ports.
  Track copies, moves, queued descriptors, failed delivery and task exit.
  Final send release returns the port to the existing free queue.
- [File descriptions](../../runtime/ikernel/src/bsd_misc.rs) formerly occupied a 4,096-entry ring of creator
  PID/fd pairs that overwrote live entries without closing duplicates.
  Before the first guest fork a host thread now isolates its table with
  `close_range(CLOSE_RANGE_UNSHARE)`. An inherited high Unix socket
  transfers descriptions via `SCM_RIGHTS`. Key by Mach port ID and
  generation. Match reply serials to reject dead clients’ replies.
- Reclaim abandoned entries before returning `ENFILE`. Release the name
  after failed install. Keep [socket readiness](../../runtime/ikernel/src/kevent.rs) and [NECP](../../runtime/ikernel/src/bsd_net.rs) metadata
  local by generation. The creator’s watcher retires it on remote final
  release. Reused task slots get fresh generations. Never close foreign
  fd numbers. Send and clean up outside the global IPC lock.

## Validation

[PR 275](https://github.com/akshaynexus/OneiOS/pull/275) passed the [fileport tests](fileport-limits.md) after both
lifetime regressions failed on the old code. Cases include 65,536
allocations, Mach delivery and discard, a forked pipe surviving creator
exit, table exhaustion, stale replies, readiness and NECP aliases.

For an authorized [iKernel-only update](../build/v54.md#update-a-stopped-native-v54-root),
verify continued guest logs without `fileport keeper unavailable` or host
syscall rejection. Play past 21 minutes after Wi-Fi join. Check for
descriptor failures, exhaustion, backboardd exits and UI restarts.
The original fix had host and Android compile coverage only.
