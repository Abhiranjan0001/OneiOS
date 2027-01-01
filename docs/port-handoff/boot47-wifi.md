# Native Wi-Fi primary interface loss during guest DHCP retries

In [Boot 47 on S24 Ultra 24B156](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/boot47-wifi.md#what-the-phone-recorded),
the host stayed associated at 5220 MHz with an 86,400 s lease. Guest
DHCP logged 50 `bpf_fd() failed` / INIT transmit pairs. After `no server`,
the captive controller reported `WiFi is unavailable`. All eight en0
primary losses fell within 150 ms of a failure and lasted 34–99 ms.

Each row counts one decoded log and all transitions to null within
250 ms **after** a failure, including repeats. Use timestamps across
interleaved processes. This correlation cannot explain every slow load
or [upstream DNS failure](boot42-dns.md).

| Boot | Capture | DHCP failures | Primary losses |
| --- | --- | ---: | ---: |
| 42 | loading | 4 | 5 |
| 43 | yt-live | 7 | 8 |
| 44 | rejoin | 5 | 7 |
| 45 | tv-end | 16 | 23 |
| 46 | range-playback | 5 | 8 |
| 47 | camera-native | 5 | 8 |

## Lease publication

The [previous publisher](https://github.com/akshaynexus/OneiOS/commit/1eda001d) moved the only records to the en0 UUID
[required by wifid](boot40-routability.md). A configd clear then left
IPMonitor without host-backed state until refresh.

The [publisher](../../userland/ikernel-dns/lease.inc) now keeps the routed lease and automatic DNS on the
private service too. Publish both pairs atomically. Only the configured
UUID has `PrimaryRank=Never` so IPMonitor can keep the private primary
while Settings and wifid see the lease. Routerless links, manual DNS,
ambiguous or manual Setup and foreign IPv4 or DNS values prevent
mirroring. Cellular uses private State only. Withdraw both on confirmed
disconnect. Keep Setup and guest DHCP independent.

## Verification

The [CoreFoundation fixture](../../userland/ikernel-dns/test_lease.c) removes UUID records before callback.
[PR 275](https://github.com/akshaynexus/OneiOS/pull/275) verified surviving route and resolver, recovery and no-op
refresh under ASan/UBSan. The signed arm64e helper passed 73 import
checks. Boot 48 joined at 5220 MHz. Repeated DHCP clearing and current
ranking still need device confirmation.

After an approved [DNS update and rollback preparation](airplay-resolver.md),
check IPMonitor’s primary, hostname resolution and traffic through at
least two `no server` events. The original test allowed 210 s after join.
Require continuous en0, no correlated advisory and
`WiFiDeviceIsInterfaceRoutable: interface is IPv4 routable`. Disconnect
explicitly to verify withdrawal, then rejoin and recheck DNS.
