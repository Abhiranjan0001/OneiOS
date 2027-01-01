# Native IPv4 DNS

[S24 Ultra Boot 36](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/native-dns.md#evidence) reported `primary=none` with
public resolvers before a Wi-Fi join and DHCP about 15 s later. The
trace lacks individual queries. [The iKernel resolver](../../runtime/ikernel/src/bsd_net.rs) now avoids
adding external servers to `net.idroid.resolve4`, including [native SAPD](../../tools/sapd/README.md#native-takeover-dns).

## Resolver selection

1. Use nonblank `IDROID_RESOLV_CONF` even if missing. Otherwise prefer
   an existing `resolv.conf` in explicit scratch space. Reread the selected
   file on every lookup. [xnuhost](../../runtime/xnuhost/src/ikernel_host/net_uplink.rs) replaces it atomically on link changes
   and publishes no servers offline. Empty or unreadable configuration
   [fails the lookup](boot42-dns.md) without fallback.
2. Without a selected file, defer to Android `dnsproxyd` including negative
   responses. Only socket creation or connection failure allows direct DNS.
3. In that case, if `<root>/../network-dns` exists, require the live
   publisher lock. Respect empty lists and reject stale data. Without
   that file try the first usable list from `<root>/../resolv.conf`,
   then `/etc/resolv.conf`.
4. Direct DNS uses up to four distinct unicast servers in order from
   one source. Retry silence once after 300 ms on the same socket,
   within the original 1.2 s budget per server. Truncation, timeouts,
   invalid or transient replies can advance to the next. NXDOMAIN and
   NOERROR without A records are final. Leave .local to [Bonjour](airplay-resolver.md).

## Lease notifications

The read-only `net.idroid.dns4` sysctl exposes up to four host IPv4
addresses in network order. The [publisher](../../userland/ikernel-dns/lease.inc)
places up to two before 127.0.0.1 within BSD MAXNS of three. VPN and
interface agents can exceed the old 128-byte NECP result. Use 64 KiB.
Cancel the source on copy failure to avoid a readable-fd spin while
[periodic lease refresh](boot40-routability.md) continues.

## Verification

Host tests cover configuration replacement, Android negatives, order
and oversized loopback datagrams. With matching iKernel and xnuhost,
check `primary=none` and zero nameservers before Wi-Fi association.
Compare scratch resolvers with the active link after `wifi control: DHCP lease`.
Verify a lookup, `sapd: signer ready` and signing separately. Use a
controlled network to confirm timeouts reach only selected servers.
These checks still need device evidence.
