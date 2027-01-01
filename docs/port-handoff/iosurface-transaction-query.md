# Native IOSurface transaction queries

QuartzCore’s shared-event lookup uses IOSurfaceRoot [selector 58](https://github.com/akshaynexus/OneiOS/commit/3b818b87) on
24B156. [iKernel](../../runtime/ikernel/src/iosurface.rs) checks five
input and three output scalars, the guest range for 24-byte records and
the caller’s mapping. Append and prune traps remain unsupported.
Until producers and enumeration ship together, return three zeros without
touching the array or signalling an event.

On S24 Ultra the motion-p and motion-q logs had 68,101 and 65,121
`IOSurfaceQueryTransactionList got non-success return from kernel` errors,
including idle BackBoard traces. Two SM-S928B traces with the [published package](https://github.com/akshaynexus/OneiOS/releases/tag/v0.1.92)
had zero across 288,816 entries through Home and two Control Center cycles.
Different workloads preclude a [speed comparison](../gpu-measurements.md#s24-ultra-release-check-on-15-december-2026).

The [host suite](host-tests.md) covers malformed requests and queries
before and after local unmapping.
