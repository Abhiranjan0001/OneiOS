# GNSS state across guest fork

OneiOS uses guest GNSS device nodes. The entitlement cache for
`net.idroid.location` in [iDroid #4162](https://github.com/tiann/iDroid/pull/4162) does not apply.

The [fork and spawn path](../../runtime/ikernel/src/proc.rs) locks the
[GNSS](../../runtime/ikernel/src/gnss.rs) socket path before the descriptor
table. This prevents inheriting a vanished thread's lock or a partial
table. Release in reverse order in both processes and on failure.
Ordinary operations take one lock. Keep socket I/O, thread creation and
terminal settings copyout outside both locks.

Children inherit paths and descriptors. The parent's proxy thread stays
in the parent. Each open starts with empty fix and status in the child,
so `GNSS_IOC_GET_FIX` returns EAGAIN until a fresh reading.
The [CoreGPS subscription change](https://github.com/tiann/iDroid/commit/25262908) directs replies to requesters and
fixes to active clients. Normal and emergency subscriptions retire
independently without new permissions.

## Verification

Run `runtime/ikernel/test-host.sh gnss -- --test-threads=8`. A synthetic
socket pair and barrier overlap sibling updates with real guest fork.
Both sides have timeouts. The child sees complete terminal settings and
empty readings. Closing its descriptor leaves the parent registered with
its cached fix. Removing both guards reproduced the failure.

[Host checks](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/idroid-gnss-fork.md#verification) covered Android linking, a signed
arm64e helper, 11 GNSS, eight host-link and five CoreGPS tests. Sessions
63 and 65 previously showed `opened /dev/gnss` and `HAL closed`. Device
validation still needs concurrent launches during active GNSS, continued
opens and final HAL closure without stuck tasks.
