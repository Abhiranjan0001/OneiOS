# Native Wi-Fi routability after Boot 40

[S24 Ultra 24B156 Boot 40](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/boot40-routability.md#why-the-guest-left-a-working-network)
showed six associations followed by wifid leave request 22 at
60.115–60.213 s. Supplicant disconnect came afterward. The first two joins
already had 86,400 s leases with renewal at 43,200 and rebinding at 75,600 s.

| Guest symptom | Evidence |
| --- | --- |
| Independent DHCP | 72 `bpf_fd() failed` / INIT transmit failures and no address |
| CoreWiFi | 27 null address/router updates despite IPv4 primary, seven unroutable errors and disassociation reason `<1:1005:1005>` |
| DNS | Seven probe cancellations citing link down. Ten `-1003` reports within six seconds of three routability failures. Causation remains open. |

## Lease publication

24B156 wifid checks the Setup service’s `Interface/DeviceName` before
saving `Addresses` and `Router` from State. Private `dev.idroid.en0`
lacked matching Setup. The [seeded en0 network service](../../tools/oneios-tool/crates/oneios-fwprep/src/data.rs) already has
it, but existing roots can have different UUIDs.

- The [guest builder](../../tools/oneios-tool/crates/oneios-tool/src/build_ikernel_guest.rs) selects en0 then pdp_ip0 address, subnet mask
  and matching Darwin IPv4 default gateway. Skip unspecified, loopback,
  link-local and multicast addresses. A direct link stays routerless.
- The [publisher](../../userland/ikernel-dns/lease.inc) uses a single configured en0 DHCP service. It tags
  owned entries, retires stale ones and protects Setup, manual or ambiguous
  services, user DNS and foreign values. Before Setup or on cellular use
  private State only. See [primary ranking](boot47-wifi.md) and
  [resolver policy](native-dns.md).
- Interface, Setup and NECP changes refresh state. A ten-second fallback
  handles missed events, route-only updates and configd recovery. Skip
  unchanged records. Preserve the lease after failed snapshots and
  withdraw after confirmed offline. Respect explicit leave and power.
- [Entitlements](../../userland/ikernel-dns/entitlements.plist) allow
  private and UUID IPv4/DNS State writes and global proxy State.
  Proxy failure leaves DNS publication independent. `--fwprep-ref`
  uses upstream code and entitlements.

## Boot 41 on the S24 Ultra

With the [PR 275](https://github.com/akshaynexus/OneiOS/pull/275) helper, DHCP followed association by 663 ms. The
136.33 s capture showed no guest leave or disconnect, five IPv4 callbacks,
a gateway, nine routable reports and no routability or `-1003` errors.
`-1009` and `-1001` preceded join. After ten failed guest DHCP attempts
at about 69.6 s, configd cleared the service. The same IPv4 state returned
within about 30 ms and primary settled after two brief transitions within
81 ms. Long renewals, failover and lossless traffic remain unverified.

## Current network during association

CoreWiFi picked channel 44 at −39 dBm. The old current record defaulted
to channel 36 and −50 dBm before a 2.4 GHz association. [Guest Wi-Fi](../../runtime/ikernel/src/wifi.rs)
now keeps scan channel and signal until each station measurement arrives
when both SSID and nonzero BSSID match. The 656-byte request has a forced
BSSID at byte 52. Compare the first record to the scan and [actual
station](boot41-bssid.md) separately. This correction has host coverage.

## Verification

Run the [lease fixture](../../userland/ikernel-dns/test_lease.c)
with Swift CoreFoundation and Clang on Linux or macOS. It covers roaming,
gateway changes, direct links, cellular, ownership and withdrawal.
After authorized [migration](airplay-resolver.md) check `{IP+} IPV4 State change`,
`{IP*} IP Address` and `{IP*} Default Gateway IP Address`. Require ≥120 s
of continuous traffic without repeated leave. Test disconnect, rejoin,
hostname lookup, Bonjour and sustained AirPlay separately.
