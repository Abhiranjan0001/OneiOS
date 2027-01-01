# Native AirDrop on the S24 Ultra, Boot 47

[Boot 47](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/airdrop-boot47.md#evidence-from-the-phone) showed Wonder, `awdl0`
TAP and VMM=0 for wifip2pd. On 24B156 unhandled set 419 means
`APPLE80211_IOC_LTE_RESTRICTED_CHANNELS`. AWDL service and peer
traffic requests use 120 and 164. Five Wonder closes reported 2,239
action and three data frames sent, 243 retunes and zero frames received.
Wildcard `catspolicy` and `airplay` registrations cannot establish a
discoverable peer. The event defect below occurs after radio reception.

## Driver comparison

The [Switch Apple80211 facade](https://github.com/brunostjohn/ios-on-switch-lmao/blob/ba7e0fb06767c24f1c5a6ea8a648b6cad55d60b3/drivers/SwitchWLAN/awdl/awdl_apple80211.c) and [peer handling](https://github.com/brunostjohn/ios-on-switch-lmao/blob/ba7e0fb06767c24f1c5a6ea8a648b6cad55d60b3/drivers/SwitchWLAN/SwitchWLANAwdl.cpp) use the IO80211
ring. OneiOS reuses [portable protocol code](../../drivers/net/awdl)
with Samsung Wonder replacing the Switch-specific Broadcom transport.

| Hosted work | Native boundary |
| --- | --- |
| [Wonder and AWDL](https://github.com/akshaynexus/OneiOS/commit/9c872361eb85077b45152435e3b0d72eadbf84f8), [NECP and completion fixes](https://github.com/akshaynexus/OneiOS/commit/c84c41591be9792168bc06380dfad7590a1ed0f4) | Share radio and TX token. Hosted NECP evaluator has no direct iKernel equivalent. |
| [Channel scheduling](https://github.com/akshaynexus/OneiOS/commit/ff463128), [IPv6 and TSF](https://github.com/akshaynexus/OneiOS/commit/6ff8d7e8), [link-local translation](https://github.com/akshaynexus/OneiOS/commit/0cc96d48) | The [adapter](../../runtime/xnuhost/src/ikernel_host/awdl_core.c) maps radio time and translates TAP and air addresses. |
| [MTU and burst handling](https://github.com/akshaynexus/OneiOS/commit/dc80698f), [Bluetooth coexistence and service priority](https://github.com/akshaynexus/OneiOS/commit/472ebe45) | MTU 1560 fits a 1600-byte MPDU. Share scheduling and Bluetooth policy. [Passive survey release](boot43-awdl.md) still applies. |

## Keeping AirLink subscribers connected

The [hosted implementation](../../kernel/patches/oneios-hosted/net/OneiOSAwdl.cpp) retries publication. Native [host](../../runtime/xnuhost/src/ikernel_host/awdl_link.rs) events
reach the [guest ring producer](../../runtime/ikernel/src/iokit/awdl.rs) over a local sequenced-packet socket.
Closing on a full send buffer terminated the guest reader permanently.
Defer up to 64 events per subscriber, monitor write readiness only while
pending and keep delivery nonblocking. Coalesce sync events, cancel
unseen arrivals and services on departure and prefer fresh service
frames under pressure. Remove closed clients.

## Enumerating IPv6-only interfaces

Boot 47 reported a missing hardware address before successfully creating
CoreWiFi’s `awdl0` object. `CWFSCNetworkInterface` uses `SCNetworkInterfaceCopyAll`
and `SCNetworkInterfaceGetHardwareAddressString`. The [hosted service](../../kernel/patches/oneios-hosted/net/OneiOSAwdl.cpp#L1028)
and [native registry](../../runtime/ikernel/src/iokit.rs#L1607) publish
virtual Apple80211. The warning alone cannot diagnose transfer failure.

[Native BSD](../../runtime/ikernel/src/bsd_if.rs) previously omitted
IPv6-only interfaces from `SIOCGIFCONF`. Now share the routing roster,
link and scoped IPv6 addresses. Per [XNU ifconf](https://github.com/apple-oss-distributions/xnu/blob/main/bsd/net/if.c#L5168-L5285), advance by name plus
full sockaddr and never split a record. [Darwin link address allocation](https://github.com/apple-oss-distributions/xnu/blob/main/bsd/net/dlil_subr.c#L228-L248)
rounds to four bytes with a [20-byte minimum](https://github.com/apple-oss-distributions/xnu/blob/main/bsd/net/if_dl.h#L97-L104). The awdl0 entry needs
36 bytes including name. Routing padding is unchanged. The [link address ioctl](https://github.com/apple-oss-distributions/xnu/blob/main/bsd/net/if.c#L4177-L4195)
(`SIOCGIFLLADDR`) writes length and six TAP MAC bytes into `ifreq`.
Remove the interface with the TAP. Never create IPv4 or default routes for it.

## Validation

[Host tests](boot42-awdl.md#host-validation) with a constrained Linux
`SOCK_SEQPACKET` now deliver ACK, sync, 32 ordered peers and departure
on one connection. Overload checks action eviction. Guest ioctl fixtures
cover AF_LINK, loopback EADDRNOTAVAIL, scoped IPv6 attachment/removal
and 35/36-byte capacities. Use `bash runtime/ikernel/test-host.sh bsd_if::tests::`.

[Boot 48](../airdrop.md) included the changes and joined 5 GHz. Discovery
and transfer remain unverified. With a discoverable Mac and Wi-Fi and
Bluetooth on, check rising Wonder RX and `AWDL: peer` while the sheet is open.
Verify discovery and, with permission, both transfer directions. For an
Android peer first confirm [Quick Share support for AirDrop](https://support.google.com/android/answer/9286773?hl=en). Repeat the
5 GHz LAN test and verify passive release.
