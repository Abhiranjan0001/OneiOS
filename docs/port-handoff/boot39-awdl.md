# Boot 39 native AWDL and Wi-Fi on SM-S928B

Two [Boot 39 captures](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/boot39-awdl.md#phone-evidence-before-the-change)
started Wonder on station channel 44 (5220 MHz) with one wildcard
`catspolicy` registration. Neither sent data, received action or data
frames, or recorded retune errors.

| Session | Duration | Action frames sent | Retunes |
| --- | ---: | ---: | ---: |
| First | 269.644 s | 7,164 | 1,403 |
| During download | 25.671 s | 680 | 131 |

The download sample had −23 dBm and RX PHY 866 Mbps. [Socket counters](boot39-throughput.md)
cannot attribute browser throughput to sharing the radio.

## Split wildcard search

The [native adapter](https://github.com/akshaynexus/OneiOS/commit/fabac5f3bc7583e5e4fe43fdf309f94e64327da2) uses the [shared scheduler](../../drivers/net/awdl/awdl_schedule.c). The initial
`0 of 16 slots away from infra` counts only the home pass. With all
social channels legal, subsequent passes visit 149 and 6. Each contains
two 16-slot cycles of 1.048576 s. Repeating the same four away slots in
both cycles requested about 5.09 changes/s including returns home.

[PR 275](https://github.com/akshaynexus/OneiOS/pull/275) split native peerless wildcard discovery on legal home 44 or
149. Align to the slot boundary. Visit slots 0 and 8, then 4 and 12,
rotating one slot per channel sweep. This covers every phase in the
same time with one chance per phase. The first peer frame ends the
split even without usable timing. Preserve service, peer, queued-data,
explicit, fixed, channel 6, unassociated and hosted schedules.

Process expired deadlines before choosing a listening channel.
Slot-by-slot fallback supplies the remaining dwell to Wonder and selects
the transmit channel before send. See [whole-sequence scheduling](boot44-wonder.md)
and [current passive release](boot43-awdl.md).

## Validation

[Host simulation](boot42-awdl.md#host-validation) measured 64 retunes per
25.165824 s split sweep versus 128 on explicit activation. Boot 40 ran the
[updated native scheduler](https://github.com/akshaynexus/OneiOS/commit/3dfb2b51) with renderer support and found both Bonjour
receivers. The [Safari result](boot39-throughput.md#boot-40-on-the-s24-ultra)
covers the combined build. Verify first-frame discovery in noisy conditions,
where losing duplicate visits matters.
