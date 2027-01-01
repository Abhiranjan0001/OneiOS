# Boot 42 station traffic and native AWDL

S24 Ultra used the [Boot 39 split schedule](boot39-awdl.md) for both [captures](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/boot42-awdl.md).
Safari reportedly reached [490 Mb/s on Boot 40](boot39-throughput.md#boot-40-on-the-s24-ultra) and 3–42 Mb/s on Boot 42.

| Capture | Station | Wonder |
| --- | --- | --- |
| Boot 40 | Ten scans, eight guest leaves | Unassociated enable failed with EBUSY, then rejoin. No active interval captured. |
| Boot 42 | Three scans, no guest leave | 71.548 s at 5220 MHz, 1,803 action frames sent, 178 retunes (2.49/s). After a scan, 2.300 s, 53 frames and two retunes. Third interval still open. |

Both closed wildcard intervals had no peer/service activation, received
frames, data sends or retune errors. Across three station snapshots
RX increased 43,501,407 bytes in 23.02 s (15.12 Mb/s), at −31 to
−26 dBm and 866 Mb/s RX PHY. TCP out-of-order count rose 2,196.
These totals include all station traffic.

## Load-aware discovery

At split-search boundaries (~1.049 s), [xnuhost](../../runtime/xnuhost/src/ikernel_host/awdl_link.rs) samples station
RX + TX via two reused sysfs descriptors. At ≥2 Mb/s, the [scheduler](../../drivers/net/awdl/awdl_schedule.c)
visits one of two slots eight apart and the other four rounds later.
Idle cycles restore both at the next boundary. Keep channel order and
2.097152 s passes. With three channels, a complete sweep can take
50.331648 s instead of 25.165824 s.

Unavailable or reset counters and intervals outside 0.5–2 s use ordinary
discovery. Clear history on roam or radio stop. The [native adapter](../../runtime/xnuhost/src/ikernel_host/awdl_core.c)
preserves explicit, peer and service priority without another timer.
[Later SM-S928 passive release](boot43-awdl.md) can suspend an eligible
search entirely.

## Host validation

The [native regression](../../drivers/net/awdl/test/test_native.c) in [PR 275](https://github.com/akshaynexus/OneiOS/pull/275) failed before the fix. With ASan,
UBSan, simulated Wonder and millisecond rounding, 384 MIFs over
25.165824 s yielded these results before passive release.

| Station | Search | Retunes | Away slots | Time away |
| --- | --- | ---: | ---: | ---: |
| 5220 or 5745 MHz | Idle wildcard | 64 | 32 | 2.089824 s |
| 5220 or 5745 MHz | Busy wildcard | 32 | 16 | 1.048000 s |
| 5220 MHz | Explicit while busy | 128 | 64 | 4.190824 s |

```sh
drivers/net/awdl/test/run_tests.sh
cargo test --locked --manifest-path runtime/Cargo.toml -p xnuhost -p onebridges --lib awdl
```

Fixtures cover legal masks, load changes, late wake, roaming, fixed
schedules, queued Bonjour, AirDrop browse, timed and untimed arrivals
and expiry. On an authorized device compare [LAN transfers](boot42-lan.md)
on one AP. Bracket with `oneios-tool phone wifi throughput --save before.json`
and `oneios-tool phone wifi throughput --since before.json`. Compare
discovery latency and station throughput. The 2.54 and 1.27 retunes/s
figures above describe the simulated slot schedule only.
