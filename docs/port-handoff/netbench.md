# Native TCP receive benchmark

[PR 275](https://github.com/akshaynexus/OneiOS/pull/275) runs [netbench.c](../../runtime/ikernel/tests/netbench.c) on Android and in an arm64e iKernel
process on the same phone. For an authorized [stopped-root test](../build/v54.md#compare-stopped-root-tests)
with matching toolchains, build first and compare only with iOS stopped.

```sh
oneios-tool build ikernel guest --guest-parts netbench
oneios-tool phone ikernel netbench --from out/ikernel
```

## Binary contract

`netbench [16384|65536]` defaults to 16,384-byte receives. Each run sends
64 MiB of synthetic data on one nonblocking TCP connection to 127.0.0.1.
The kernel chooses the port. Close the listener after one accept and
verify the peer is the same program’s client. No address, file or payload
arguments are accepted.

One thread sends up to 64 KiB, then drains those bytes with single-vector
`recvmsg` before sending again. Both buffers are 64 KiB. Poll stalls
against one 15 s monotonic deadline including setup. Interruptions and
partial I/O never reset it.

Require exit 0 and `bytes=67108864`. Exit 1 reports operation and errno,
2 invalid arguments. `elapsed_ns` spans first send through last receive.
Decimal `mbps = bytes * 8000 / elapsed_ns`. `recv_size` caps each request.
`recv_calls` and `send_calls` include successful partial transfers.

## Comparing builds

Compare median guest/Android elapsed ratios across at least three paired
runs per size at similar temperatures. A larger 16 KiB gap with stable
send counts and Android baseline can indicate per-call cost. This includes
sender and local TCP. Measure Wi-Fi, WAN, TLS, QUIC and [Safari](boot39-throughput.md#boot-40-on-the-s24-ultra)
separately.

| S24 Ultra build | Read size | Android Mbps | Guest Mbps |
| --- | ---: | ---: | ---: |
| Boot 39 | 16 KiB | 5,433.6 | 5,682.0 |
| Boot 39 | 64 KiB | 5,391.8 | 5,148.7 |
| Boot 40 | 16 KiB | 4,516.2 | 3,706.9 |
| Boot 40 | 64 KiB | 4,475.6 | 4,919.4 |

Each cell is one [device transfer](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/netbench.md#validation). Linux GCC
and Clang ASan/UBSan tests covered both sizes, partial I/O, interruptions,
would-block, early EOF, poll timeout and deadline expiry.
