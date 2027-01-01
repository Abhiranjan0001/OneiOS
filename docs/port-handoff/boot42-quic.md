# WebKit socket registration and HTTP/3

[The native socket bridge](../../runtime/ikernel/src/bsd_net.rs) separates NECP registration and assignment,
following 24B156 `necp_client_register_socket_inner`, `necp_client_assign_from_socket`
and `necp_client_fillout_flow_tlvs`. Network.framework needs assigned
endpoints to avoid repeated QUIC migration attempts.

## Socket contract

1. Register `SO_NECP_CLIENTUUID` against an owned `ADD_FLOW` or an
   owned legacy client without registrations. Linux `SO_COOKIE` follows
   duplicates and fileports until last close. Descriptor reuse cannot
   inherit the attachment. TCP and UDP accept AF_INET and AF_INET6,
   including mapped IPv4.
2. Assign only a connected tuple from `getsockname` and `getpeername`.
   The nested result includes flow ID, flags, interface and two 28-byte
   Darwin endpoints. Wake the monitor on changes. Recheck viability
   on source or link changes. Keep lookups off packet loops.
3. TCP permits registration before or after connect. `SO_ERROR`,
   `IP_OUT_IF` or an NECP query can refresh a nonblocking stream.
   Require a matching cookie, peer and verified route. NECP leaves the
   guest socket error intact. A zero error alone cannot prove connection.
4. WebKit Networking IPv4 UDP/443 `connectx` needs a live local monitor,
   registered datagram socket and eligible Wi-Fi or tunnel interface.
   Reject loopback, conflicting scopes or an unverified connected source
   with `ENETUNREACH` before writing initial vectors. Preserve TCP fallback.

## S24 Ultra native 24B156 evidence

[PR 275](https://github.com/akshaynexus/OneiOS/pull/275) began with IPv4 UDP on Wi-Fi, then added IPv4 TCP. Current
IPv6 and tunnel support exceed those tests. The [original Rust bridge](https://github.com/akshaynexus/OneiOS/commit/9338df5d)
and references `2340844` and `3bf3777` rejected WebKit IPv4 UDP/443 before
Linux connect. The same fallback on the [Boot 40 transfer](boot39-throughput.md) and Boot 42
cannot explain the reported 490 versus 30 Mbps.

| Capture | Result |
| --- | --- |
| [Boot 42](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/boot42-quic.md#boot-42-failure) | All 31 QUIC initializations failed idle and destroyed their paths. Count one failure per three `connectx` reports. A satisfied IPv4 route followed failed socket registration. |
| [Boot 43, PID 247](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/boot42-quic.md#boot-43-phone-evidence) | 10 initializations, six validated en0 paths, 31 HTTP/3 summaries, 168,936 body bytes including a 27,808-byte 200. No unreachable or `quic_conn_handle_error_inner` errors. |
| Boot 43 after 10:06 UTC | HTTP/1, 2 and 3 summaries numbered 207, two and four. All nine responses >100 KiB used HTTP/1 (83,640,320 bytes). First large GET received bytes in 14 ms, 17,514,496 bytes in 16.255 s. A complete 25 MiB took 13.530 s. |
| [Boot 43 TCP](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/boot42-quic.md#tcp-endpoint-follow-up) | 31 primary UUID failures plus 31 duplicates and 209 missing endpoints. The bridge rejected TCP. Throughput cost unknown. |
| [Boot 44](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/boot42-quic.md#boot-44-navigation-and-tcp) | Cache navigation finished in 586 ms without a large download. Zero UUID errors, two TLS/HTTP/1 setups, nine HTTP/3 200s. Two missing endpoints followed empty status-zero cancellations. |

A `quic` start line cannot identify the transfer protocol. Read transaction
summaries. Concealed URLs prevent server attribution.

## DNS loss recovery

Boot 43's first six lookups took 1.300–1.811 s, then `NoSuchRecord` at
2.418 and 2.420 s. Boot 44 repeated it at 2.430, 2.422 and 2.423 s,
followed by nine 5–13 ms negatives and WebKit `-1003`. Without packets,
two deadlines, slow replies and genuine negatives remain possible.

The [resolver](native-dns.md) retries silence on the same socket with
identical source port, ID and question. Dropping a query and returning
NXDOMAIN from the wrong port previously forced failover at 1.21 s.
The original peer now replies at 0.30 s. Preserve valid negatives and
[exhaustion semantics](boot42-dns.md).

## Boot 45

Use only [the complete capture](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/boot42-quic.md#boot-45-phone-evidence),
`boot45/yt-logs/ioslog.txt` PID 206 on 14 December 2026. Earlier exports
overlap. All 64 HTTP/1 GETs >100 KiB returned 200 (1,361,035,194 bytes).
Compare [radio measurements](boot43-awdl.md) separately.

| UTC | Large responses | Body bytes | Safari display |
| --- | ---: | ---: | ---: |
| 10:41–10:42 | 36 | 763,756,530 | 440 Mbps |
| 10:44–10:45 | 28 | 597,278,664 | 440 Mbps |

Of 80 `resolver:receive_dns` events, 69 finished under 300 ms, maximum
1.245 s. No `NoSuchRecord`, `-1003` or UUID errors appeared. Retry use
is unknown. All 67 missing endpoints followed same-connection cancellation
within 18 lines (66 HTTP/1 200s, one empty HTTP/2 status zero). Endpoint
lifetime during teardown remains open.

During local YouTube Music playback in Safari at 10:50–10:52 UTC,
WebKit recorded the following totals. No receiver participated.

| Protocol | Summaries | Nonempty 200s | Body bytes |
| --- | ---: | ---: | ---: |
| HTTP/1 | 3 | 3 | 1,164,943 |
| HTTP/2 | 17 | 17 | 252,750 |
| HTTP/3 | 62 | 27 | 2,704,395 |

Of 21 QUIC starts, seven reached distinct IPv4 destinations. All 14 idle
failures (42 reports) shared one destination tag across six hostname
tags. TCP fallback to it was refused in 1–12 ms, plus 16 TCP-only refusals.
None reached ready or reported missing endpoints. A filtered or local
address could explain the pattern. The trace reveals neither the address
nor which UDP eligibility check failed.

## Host validation

Use Linux with unprivileged user and network namespaces, `unshare` and
`ip`. Rename only the isolated loopback interface.

```sh
cd runtime/ikernel
cargo test --locked --offline dns_lost_request -- --test-threads=1
cargo test --locked --offline necp -- --test-threads=1
unshare --user --map-root-user --net -- sh -ec '
  ip link set lo name wlan0
  ip link set wlan0 up
  ip addr add 192.0.2.1/32 dev wlan0
  cargo test --locked --offline necp_webkit_quic -- --ignored --test-threads=1
'
```

The isolated peer received one byte only with valid registration, none
before registration, under conflicting rules or after removal. Fixtures
cover short results, wildcard updates, foreign clients, alias lifetime,
source loss, nonblocking TCP, late registration, preserved `ECONNREFUSED`
and DNS silence or negatives. Historical full runs passed 323 with four
ignored. After Boot 45 eight NECP, ten DNS and the isolated fixture passed.
Roaming and TCP fallback after Wi-Fi loss still require hardware.
