# GPU host reconnects during return

Four 0.1.86–0.1.88 sessions reached first frame, then pipeline and allocation
failures. After scanout peer closure, clients logged 51, 565, 27 and 22
refusals. The longest burst lasted 1.29 s. GPU host signal 9 led to exit 4.
Two volume-chord returns exited 0 without a burst. This retry fix addresses
work after loss. See [Worker startup](https://github.com/akshaynexus/OneiOS/pull/303) and [render compilation under pressure](https://github.com/akshaynexus/OneiOS/pull/304)
for earlier failures.

## Shared deadline

After handshake, [iKernel](../../runtime/ikernel/src/gpu.rs) shares one
100 ms deadline across forked clients, display, events and IOSurface.
New sockets receiving ECONNREFUSED start the interval. Return unavailable
immediately during it. One caller retries at expiry. Its reservation expires
even after process death. Success or another error releases only its own
reservation. Pooled sockets bypass the check. Healthy opens remain parallel
without clock reads.

## Validation

[Host regressions](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/gpu-host-reconnect.md#validation) use an abstract Unix seqpacket
socket, controlled time, concurrent refusals, stalled retries and local
fd exhaustion. Run [serial tests](host-tests.md) with
`runtime/ikernel/test-host.sh -- --test-threads=1` under SCHED_OTHER.
Android ARM64 built. Device verification requires first frame, continued
scanout and volume-chord exit 0.

If host loss recurs, compare `errno 111` and `refusals so far` after
peer close. Current logs record counts 1, 2, 4, 8… to protect the 64 KiB
crash tail. After in-flight calls settle expect at most one retry per
100 ms, then `returning to One UI` and exit 4. Clean return alone cannot
verify loss handling.
