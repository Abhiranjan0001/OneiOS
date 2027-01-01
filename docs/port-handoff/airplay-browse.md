# Native AirPlay discovery

## Check memberships

On an authorized rooted phone run `oneios-tool phone wifi bonjour`.
This passive check returns only counts over ADB.

| Source under `/proc/net` | Count |
| --- | --- |
| `igmp`, `igmp6` | Active wlan0 rows for 224.0.0.251 (`FB0000E0`) and ff02::fb |
| `udp`, `udp6` | Wildcard UDP 5353 binds in the phone network namespace |

Zero means no matching rows. Missing, unreadable or malformed tables
report `unavailable`. All four unavailable fails the check. Counts
identify neither the owner nor a discovered service.

## Ask iOS to browse

Use a live native session on the default root with Toybox `timeout`
and `nc -U`. Normal multicast queries may leave iOS. The host performs
no LAN scan.

```sh
oneios-tool phone wifi bonjour --browse --seconds 6
oneios-tool phone wifi bonjour --browse --seconds 6 --receiver "Example speaker" --receiver "Example TV"
```

The [CLI](../../tools/oneios-tool/crates/oneios-phone/src/wifi/bonjour.rs)
runs both services concurrently for 1–30 s (default 5). `active=N`
counts distinct instances after removals. With filters, `receiver[1]=yes`
denotes the first exact name on guest en0, ignoring ASCII case and
a RAOP prefix of 12 hex digits followed by `@`. No matches across
both services fails a filtered check. Cached results can confirm
discovery without live reachability.

Names stay in host arguments and may appear in history or process
listings. Replies cross ADB to memory only. The CLI prints no names
or identifiers, saves nothing and leaves pairing and settings intact.

## Transport and failures

`Address::read_local` resolves the guest socket at
`/data/local/tmp/oneios/ikernel-root/private/var/run/mDNSResponder`.
Keep stdin open on each binary ADB stream to avoid cancellation on
EOF. Send a standalone [DNS-SD v1 header](https://github.com/apple-oss-distributions/mDNSResponder/blob/main/mDNSShared/dnssd_ipc.h) and [browse request](https://github.com/apple-oss-distributions/mDNSResponder/blob/main/mDNSShared/dnssd_clientstub.c)
per service (`_airplay._tcp` and `_raop._tcp`, domain `local.`,
interface 4). Require four-byte success before [browse callbacks](https://github.com/apple-oss-distributions/mDNSResponder/blob/main/mDNSShared/uds_daemon.c).

Silence, early exit, DNS-SD errors, incomplete frames or >128 KiB
per stream fail the browse. The other result remains visible.
Only acknowledged empty runs report `active=0`.

[Boot 38](airplay-main.md#boot-38-evidence) preceded the [multicast fix](https://github.com/akshaynexus/OneiOS/commit/e542ab034efb97d484ffb3275e5705d36678b415).
[Boot 40](airplay-connect.md) found both receivers. For host coverage
run `cargo test --locked -p oneios-phone --lib bonjour` in `tools/oneios-tool`.
Fixtures cover wide interface names without colon padding, request bytes,
status, add/remove, filter privacy, frame limits and CLI arguments.
