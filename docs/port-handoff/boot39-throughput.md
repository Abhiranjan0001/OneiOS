# Boot 39 native socket throughput

On S24 Ultra [Boot 39](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/boot39-throughput.md), Safari reportedly reached about 80 Mbps
on Fast.com versus Linux 400–500 Mbps. Post-transfer samples cannot
identify the active bottleneck.

- Power save off, TCP tuned and RTPM pinned. Seven AWDL schedule starts
  showed 0/16 slots away. Two samples had −42 dBm and TX/RX PHY 650/780 Mbps.
- Three connections each had about 25 MiB received, unchanged across
  snapshots. MSS 1,428 bytes, receive limits 4–16 MiB and smoothed RTT
  167/185/642 ms. Each socket last received data over a second earlier.
  Owners and overlap are unknown. `rcv_space` measures autotuning space,
  independent of the advertised window.
- [73817066](https://github.com/akshaynexus/OneiOS/commit/73817066) translates public `TCP_CONNECTION_INFO`. Private `TCP_INFO`
  can also request an interface. The then-current WebKit IPv4 UDP/443
  `connectx` path favored TCP. See [later QUIC work](boot42-quic.md).

## Socket changes

- Connected `recvmsg` skips unused address/control initialization and
  reads into validated guest vectors. Keep Linux TCP autotuning through
  16 MiB. Above that, skip explicit send/receive sizes if the kernel
  would clip and double the result below the TCP ceiling. Unknown limits
  preserve prior behavior. A 32 MiB host request once locked to 8 MiB
  under a 4 MiB explicit cap. The observed phone limits would not trigger this.
- Cache exact Wi-Fi/cellular metadata matches for ≤4 ms. Invalidate on
  network notification, skip destination-only lookups and keep bind,
  route and policy decisions live.
- Darwin `recvmsg_x` blocks only for the first datagram when requested.
  Translate each Linux `recvmsg` length and controls into separate vectors.
  Stop on truncation so the next datagram remains queued. Linux
  `recvmmsg` can consume it.

## Host comparison

[Rust tests](../../runtime/ikernel/src/bsd_net/throughput.rs) compared direct Linux and `net_call(B_recvmsg_nocancel)`
on x86-64 loopback, 25 MiB per flow and 16 KiB reads. Time first send
through last receive after connect. Data and ACKs shared a 400 Mbit/s
netem queue with no drops. Before the fix one 85 ms stream measured
88.2 Mbps direct and 88.1 translated at 256 KiB. Two later runs yielded
these aggregate Mbps ranges.

| Added delay each way | TCP connections | Linux default | Darwin 256 KiB | Darwin 32 MiB |
|---|---:|---:|---:|---:|
| 10 ms | 1 | 258.0–261.6 | 258.0–261.5 | 258.1–261.6 |
| 10 ms | 3 | 312.7–328.6 | 309.9–314.0 | 310.2–313.7 |
| 85 ms | 1 | 84.7–84.8 | 84.4–84.9 | 84.3–84.9 |
| 85 ms | 3 | 139.6–140.0 | 136.2–140.1 | 136.2–164.6 |

At 85 ms and one stream, `rb` reached 33,554,432 bytes at 32 MiB.
Unshaped cases exceeded 4 Gbps. Scheduling and congestion control vary.
These checks exclude guest traps, phone scheduling, Wi-Fi, TLS and WebKit.

| 8,192 operations, µs each | Before | After |
| --- | --- | --- |
| Interface lookup | 18.26 | 0.04–0.11 |
| UDP 1,200 bytes with IP_PKTINFO, translated | 29.28 | 0.99–1.22 |
| Same, Linux | 1.21 | 1.04–1.17 |
| Eight-packet batches | — | Darwin 0.91–1.29, Linux 0.90–1.22 |

## Reproduction

Use cached dependencies on Linux with user/network namespaces and netem.
These commands affect only disposable loopback links. Repeat the second
namespace with `10ms`. Check drops. No fixed rate is required.

```sh
cd runtime/ikernel
unshare --user --map-root-user --net -- sh -ec '
  ip link set lo up
  cargo test --release --locked --offline bsd_net::throughput::tcp_loopback -- --ignored --nocapture
'
unshare --user --map-root-user --net -- sh -ec '
  ip link set lo mtu 1480 up
  tc qdisc add dev lo root netem delay 85ms rate 400mbit limit 20000
  cargo test --release --locked --offline bsd_net::throughput::tcp_loopback -- --ignored --nocapture
  tc -s qdisc show dev lo
'
unshare --user --map-root-user --net -- sh -ec '
  ip link set lo name wlan0
  ip link set wlan0 up
  ip address add 192.0.2.2/32 dev wlan0
  cargo test --release --locked --offline bsd_net::throughput::tcp_interface_lookup -- --ignored --nocapture
  cargo test --release --locked --offline bsd_net::throughput::udp_loopback -- --ignored --nocapture
'
```

## Boot 40 on the S24 Ultra

Safari reportedly reached 490 Mbps after [socket changes](https://github.com/akshaynexus/OneiOS/commit/77763292),
[LAN connection fixes](https://github.com/akshaynexus/OneiOS/commit/73817066) and [AWDL scheduling changes](https://github.com/akshaynexus/OneiOS/commit/3dfb2b51) together in [PR 275](https://github.com/akshaynexus/OneiOS/pull/275).
5 GHz association and DHCP preceded injected input. Both receivers
appeared in Bonjour. The Wi-Fi counter reset, invalidating the byte-rate
sample. [Paired loopback results](netbench.md) exclude the browser.
Two [guest leaves](boot40-routability.md) followed about one minute apart.

Compare matched radio and thermal conditions with [only iKernel changed](../build/v54.md#update-a-stopped-native-v54-root).
During the transfer correlate byte deltas, elapsed time, overlapping flows,
buffers, retransmits, drops, RTT, WebKit CPU and thermal backoff. A growing
queue with busy WebKit suggests slow application draining. An empty queue
with high RTT warrants checking upstream delivery and loss.
