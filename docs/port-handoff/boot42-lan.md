# Measure local Wi-Fi download speed

Compare Safari with 64 MiB of zeros over local TCP on the same association.
Use an authorized root-enabled phone selected through ADB and a PC on the
same private IPv4 subnet. Prefer wired Ethernet to avoid sharing airtime
twice. Match band and competing traffic. This test includes Android,
the PC and LAN. It excludes the guest stack, Internet and AirPlay playback.

1. Run `oneios-tool phone wifi lan`. The PC listens on one ephemeral
   port and accepts only the phone within eight seconds.
2. If the firewall blocks that direction, run `oneios-tool phone wifi lan --phone-listen`.
   The PC connects once. Data still travels PC to phone. VPN or client
   isolation can block either mode. Keep firewall and routing intact.
3. Require exact receipt, valid timing and receiver cleanup. Compare
   decimal Mbps. Fast LAN with slow Safari warrants checking the guest,
   browser, route and service separately.

## Privacy and limits

The [sender](../../tools/oneios-tool/crates/oneios-phone/src/wifi/lan.rs) takes no target argument. Require one private unicast
IPv4 on `wlan0` and an active broadcast-capable PC interface. Each
address must be on-link for the other. A UDP route lookup selects the
PC source without sending data. Android verifies `wlan0`, source and
absence of a gateway. ADB carries control and numeric results. Traffic
is unencrypted. The test saves no payload, address list or capture and
leaves radio and guest settings unchanged.

In phone-listen mode foreground Toybox `nc` binds the selected address
and a random high port without detaching or executing a command. Android
rechecks address, route and listener. Both sides verify the peer and
independent single-use 128-bit markers from ADB. Setup allows 8 s. The
shell stops and reaps its listener on setup failure or control loss.
`nc` permits 8 s idle and 205 s after marker EOF. Both modes impose
a 200 s transfer deadline (about 179 s needed at 3 Mbps).

## Timing

Android counts one byte, samples `/proc/uptime`, counts through EOF
with `wc -c` and samples again. Allow 10 ms resolution and counting
overhead. The wider receiver interval must contain PC writes, and PC
time through receipt must contain timed payload, with 20 ms rounding
tolerance. After `shutdown(Write)` the PC waits for the report.

| Field | Interpretation |
| --- | --- |
| `setup_to_first_ms` | Phone client start or acceptance announcement to first byte |
| `enqueue_us` | PC payload start to last socket write, including queued data |
| `max_write_us` | Longest blocking write, ≤128 KiB per call, sensitive to scheduling and partial writes |
| `enqueue_to_report_us` | Upper bound on remaining delivery time including EOF and ADB latency |

On Linux glibc or musl the [TCP_INFO helper](../../tools/oneios-tool/crates/oneios-phone/src/wifi/lan/tcp.rs) samples before payload,
after writes and at receipt. It omits unavailable fields. Other hosts
report timings only.

| Counters | Interpretation |
| --- | --- |
| `retrans`, `reord_seen`, `rehash`, `timeouts`, `rto_recovery_ms` | Final totals include setup. Load balancing can cause rehashes. |
| `rtt_us`, `min_rtt_us`, `cwnd_segs`, `rto_us` | Final smoothed and minimum RTT, congestion window and timeout |
| `max_sample_rto_us` | Maximum observed timeout. A blocked write can hide a peak. |
| `app_limited` | Last delivery-rate sample |
| `busy_us`, `rwnd_limited_us`, `sndbuf_limited_us` | Increases since setup in busy, peer-window-limited and sender-buffer-limited time |
| `drain_busy_us` | TCP busy after last write, excluding idle ADB time |
| `queued_notsent_bytes`, `queued_unacked_segs` | Compare with `final_notsent_bytes` and `final_unacked_segs` at receipt. A delayed ACK can remain. |

## Validation

From `tools/oneios-tool` run `cargo test --locked --offline -p oneios-phone wifi::lan::`.
On Linux with Bash, mksh, ip and Ncat append `-- --include-ignored`.
[PR 275](https://github.com/akshaynexus/OneiOS/pull/275) passed 12 ordinary and four shell tests in parallel and serial.
They cover route, peer, marker, deadlines, report and counter checks,
both transfer modes and early port release. The fixture waits on a private
pipe for Ncat to bind. On mksh R59, SIGCHLD interrupted a final timed
read. Waiting for `nc` directly preserves its exit status.

S24 Ultra Boot 42 timed out behind a PC firewall. With the shell fix
and phone listening, locked idle at 5220 MHz, 4.13 s yielded 129.99 Mbps.
The mismatched-route guard has host evidence only.

## Boot 43 on the S24 Ultra

[Original logs and timing windows](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/boot42-lan.md#boot-43-on-the-s24-ultra)
recorded 11.14 Mbps during browser upload and 16.35 Mbps in 32.84 s
afterward under the old clock. `lan-clock.log` measured 70 ms setup,
then 37.02 s (14.50 Mbps). At 34.120 s enqueue left 1,986,512 bytes
unsent and 195 segments unacknowledged. Both reached zero by receipt
2.963 s later. Longest write was 4.221 s.

There were 1,755 retransmissions, no reordering, 17 timeouts and 11.324 s
in recovery. Peak sampled RTO was 6.334 s, final smoothed/minimum RTT
17.956 ms / 4.340 ms, both limiting times zero and last sample application-limited.
This demonstrates TCP recovery. [Radio evidence](boot43-awdl.md)
is needed to locate loss. `drain_busy_us` has loopback evidence only.
