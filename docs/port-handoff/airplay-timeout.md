# AirPlay TCP retransmission timeout

On [S24 Ultra Boot 41](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/airplay-timeout.md#boot-41) setting a 60 s TCP timeout
returned Darwin ENOPROTOOPT (42) twice. In 24B156, CoreUtils
`__HTTPClientConnectHandler` calls `_SocketSetTCPTimeout`. It passes
the same signed four-byte seconds value to two IPPROTO_TCP setters
and returns only the second result.

| Option | [Native behavior](../../runtime/ikernel/src/bsd_net.rs) |
| --- | --- |
| `TCP_RXT_MINIMUM_TIMEOUT` (0x215) | ENOPROTOOPT. Linux lacks a drop-time floor. Substituting a deadline could shorten the connection. |
| `TCP_RXT_CONNDROPTIME` (0x80) | Convert to Linux `TCP_USER_TIMEOUT` milliseconds for unacknowledged data. Zero restores the default. Reject negative, short or overflowing input with EINVAL. |

Read the socket directly and copy whole seconds up to output capacity.
No per-descriptor cache, connect, send or receive timeout is involved.
Linux controls retransmission timing. For XNU semantics see
`tcp_ctloutput`, `tcp_timers`, `sooptcopyin` and `sooptcopyout` in the
[pinned source](../../kernel/pins.sh).

## Verification

Run `bash runtime/ikernel/test-host.sh airplay_tcp_drop_timeout`.
IPv4 and IPv6 loopback tests check 60,000 ms, short and full readback,
invalid input, reset, duplicate sockets and unchanged defaults after
0x215. [PR 275](https://github.com/akshaynexus/OneiOS/pull/275) passed 287 host tests with three ignored and Android
arm64 checks.

After an [authorized iKernel update](../build/v54.md#update-a-stopped-native-v54-root)
check private HTTPClientCore logs for progress without the 60 s setup
error. No phone result isolates this fix. Verify [PTP](airplay-ptp.md)
and playback separately.
