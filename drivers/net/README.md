# Wi-Fi and AirDrop interfaces

## Hosted XNU

[The Wi-Fi archive](../../kernel/patches/oneios-hosted/net/README.md)
builds `en0` and `awdl0` against the kernel collection's IOEthernet classes,
outside `liboneiosdrivers.a`. UniXNU-droidvm's `DroidVMVirtioNet.c` reads
`droidvm,intid` from `/arm-io/net` (`droidvm,net`).

[Control frames](oneios_wifi_proto.h) use EtherType `0x88b5` and address
`02:4f:57:49:46:49`. Keep them out of both the radio and guest IP stack.
[virtio-net](../../runtime/bridges/devices/virtio_net.rs) carries station
requests, results and state alongside `OW_AWDL_*` capabilities, enable,
channel, state, RX, TX and TX_DONE (1600-byte MPDU limit).

Both engines share the [C11 AWDL core](awdl/) from
`brunostjohn/ios-on-switch-lmao` (BSD-2-Clause-Patent). It implements
election, sync, scheduling, A-MSDU/LLC framing, Bonjour D2D, backpressure,
Apple80211 and the event ring. Run [host tests](awdl/test/run_tests.sh)
with ASan and UBSan. See [Wonder and AWDL](../../docs/hardware-airdrop.md).

## Native iKernel

[The Wi-Fi ABI](../../runtime/abi/src/wifi.rs) limits scans to whole
information elements that fit. Both Apple80211 paths end an empty
background batch with Darwin EIO. Foreground readers keep independent
[cursors](../../docs/port-handoff/wifi-autojoin.md#s26-ultra-on-24c69).

[Linux sockets](../../runtime/ikernel/src/bsd_net.rs) translate multicast
and link-local IPv6 scopes like IPV6_PKTINFO and membership. Unknown
outgoing scopes return EADDRNOTAVAIL. Unknown incoming scopes map to zero.
[Native AWDL](../../docs/hardware-airdrop.md#native-ikernel-awdl) connects
the `awdl0` TAP and Apple80211 requests to Wonder through
[the core adapter](../../runtime/xnuhost/src/ikernel_host/awdl_core.c).
See [Boot 39](../../docs/port-handoff/boot39-awdl.md) for reduced idle
channel visits and outstanding radio checks.
