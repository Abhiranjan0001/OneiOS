# Native AirPlay connections after discovery

On S24 Ultra 24B156 both [Boot 39](airplay-resolver.md) receivers
reported “Unable to Connect”. [Recovered logs](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/airplay-connect.md#evidence)
show two IPv6 port 7000 attempts. CoreUtils reported
`SocketGetInterfaceInfo interface not found` then `-6727`
(`kNotFoundErr`). Enumeration exposed only link-local IPv6.

Earlier Network.framework records showed “Protocol not available”
for `TCP_CONNECTION_INFO` and `IP_DONTFRAG`. Host tests reproduced
Darwin 42 for both and 45 before a loopback connection with initial
vectors. The [earlier iDroid source](https://github.com/tiann/iDroid/blob/3bf37771725bf09e4e95c1e4a2e5e5575ac6e889/kernel/bsd_net.cpp#L1508-L1549)
also rejected vectors. These errors cannot be attributed to specific
receiver attempts.

## Native socket contract

- [Wi-Fi enumeration](../../runtime/ikernel/src/bsd_if.rs) includes
  scoped link-local, stable and temporary IPv6 unicast addresses and
  masks for the selected interface. Keep allocations off the packet
  path. IPv6 address and mask ioctls expose link-local. Translate the
  embedded Darwin zone, rejecting conflicting explicit zones.
- Leave final `local` labels to [stock mDNSResponder](airplay-resolver.md).
  Unscoped local-subnet IPv4 and mapped IPv4 can use en0 with cellular
  primary. Honor explicit scopes and [NECP policy](boot42-quic.md).
- [`connectx`](../../runtime/ikernel/src/bsd_net.rs) validates source,
  destination and vectors before binding. Reuse verified bindings.
  A failed scope cannot switch uplinks. On synchronous success send
  once and report accepted bytes. On EINPROGRESS report zero and
  leave writing to the caller. No Fast Open or deferred replay.
- `TCP_CONNECTION_INFO` has a 112-byte public Darwin arm64 layout.
  `TCP_INFO` is private. `TCP_NOPUSH` uses Linux corking, `IP_DONTFRAG`
  selects path MTU discovery and `IPV6_DONTFRAG` passes through.

[Earlier code](https://github.com/akshaynexus/OneiOS/commit/6fc91bac)
counted every index above 1 as Wi-Fi, then [reported 2](https://github.com/akshaynexus/OneiOS/commit/8f6154f2)
for all non-loopback TCP connections. [The fix](https://github.com/akshaynexus/OneiOS/commit/36f83a85)
uses `connected_out_if` for `TCP_INFO.last_outif` and `IP_OUT_IF`.
`SIOCGCONNINFO64` shares the connected tuple lookup. Use source IPv4 (including mapped), IPv6 scope,
binding or primary route. Listeners have no connected path.
[`translate_tcp_info`](../../runtime/ikernel/src/carplay.rs) counts
Wi-Fi only for en0 (4) and awdl0 (6), preserving totals on lo0 (1)
and pdp_ip0 (5). This is a snapshot without packet history.

## Verification

[PR 275](https://github.com/akshaynexus/OneiOS/pull/275) passed 281 native tests in parallel and serial, plus Android
target checks. Both route-list fixtures went from one to all four
expected addresses. Boot 40 exposed two Wi-Fi unicast IPv6 addresses
and found both receivers via Bonjour.

Run `bash runtime/ikernel/test-host.sh airplay`. For an authorized
socket-only update run `oneios-tool build ikernel rust` and follow the
[stopped-root iKernel procedure](../build/v54.md#update-a-stopped-native-v54-root).
No root refresh is needed. Verify en0 connection and
[receiver behavior](airplay-main.md#receiver-checks) separately.
