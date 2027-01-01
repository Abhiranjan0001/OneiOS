# Hosted Wi-Fi and AWDL

[Wi-Fi overview](../../../../docs/hardware-wifi.md) · [AirDrop](../../../../docs/airdrop.md) · [Station protocol](../../../../drivers/net/oneios_wifi_proto.h)

`wifid` uses Apple80211 requests and IEEE 802.11 events on `en0`. `configd` owns
IP configuration, DHCP and DNS. [OneiOSWifi.cpp](OneiOSWifi.cpp) implements
IO80211Interface, IO80211Controller and OneiOSWifiController above the original
Ethernet classes. Staged `DroidVMVirtioNet.c` sends frames and station messages
through `/arm-io/net` to the [virtio device](../../../../runtime/bridges/devices/virtio_net.rs)
and [host bridge](../../../../runtime/bridges/wifi), which uses wlan0, nl80211
and the vendor supplicant.

## Build and registration

The [hosted kernel builder](../../../README.md) links `liboneiosnet.a`.
`oneios_drivers_start` calls the strong implementation of `oneios_net_start`
over the weak default in [OneiOSBridge.c](../../../../drivers/bridge/OneiOSBridge.c).

1. Keep IONetworkingFamily in the collection. In the first 24A446 build, 25 of 130
   roots linked it, including Skywalk, IOUserEthernet and USB networking.
2. For another build, run `oneios-tool kernel layout net` with the matching
   `--kernelcache`, `--prelink-report` and `--out`. The [24A446 record](IONetworking-24A446-v54.json)
   covers IOEthernetController (0x118 bytes, 250 slots) and IOEthernetInterface
   (0x148 bytes, 221 slots). It stores addresses, discriminators and sizes only.
3. [Archive generation](../../../../tools/oneios-tool/crates/oneios-kernel/src/build_oneios_net.rs)
   fetches [IONetworkingFamily-188](https://github.com/apple-oss-distributions/IONetworkingFamily/tree/bb910e2b458939f6b1f53c0fa6907f258b431ea4)
   headers (APSL 2.0) with `__PRIVATE_SPI__` for private layout. Probe subclasses
   must match every slot's discriminator, target family and count. Preserve the
   size assertions in [OneiOSWifiLayout.cpp](OneiOSWifiLayout.cpp).
4. Calls use [adapter branches](../../../prelink/README.md#board-drivers-and-original-classes)
   for virtual slots, constructors and base destructors (159 functions originally).
   Unbound nonvirtual calls fail the build. Use metaclass allocation, virtual `init`
   and `publishMediumDictionary` for media. The layout helper performs the subtype
   store. Avoid dynamic casts to family classes.
5. Register classes on the late-start thread to serialize kext loading. Check the
   live metaclass addresses and sizes, run static initialization and fix superclass
   links before `postModLoad` releases the lock. The transport worker then starts
   the controller. A collection mismatch leaves Wi-Fi off.

## Bring up en0

- Set `kIOMediumIEEE80211Auto` at startup and on every `setLinkStatus`, including
  link-down. IO80211.framework filters `SIOCGIFMEDIA` results by medium type.
  Without it, `wifid` sees no interface and never asks for a scan.
- The built-in `oneios-wlan` nub reserves `network-interface-unit-en = <0>` as
  24A446's centauri-alpha node does. InterfaceNamer matches a known prefix and
  hardware address or a reserved unit. An unassociated wlan0 may change MAC
  between sessions. A conflicting registry path in `NetworkInterfaces.plist`
  can still force a wait for driverkitd and IOKit quiet.
- The reservation alone did not speed up the phone. On `c1223f8`, naming took
  89 seconds after launchd, `IFF_UP` another 20 and the first scan another 70.
  On `8644ae9`, configd took 49 seconds from naming to `IFF_UP`. The driver now
  sets `IFF_UP` and calls `SIOCSIFFLAGS` 50 ms after attachment. IP configuration
  still runs independently. `oneios-wifi-up=0` returns this step to configd.

## Station requests and signal

| Event or field | Contract |
| --- | --- |
| Power | Post `POWER_CHANGED` only on change. `oneios-wifi=0` omits Wi-Fi. |
| Scan | Refuse with `ENETDOWN` without a radio. Merge pending requests and reuse good results for 8 seconds with a 20 ms delay. Keep a cursor per reading thread, reset after each scan. Limit to 64 networks and a 10-second timeout. |
| 24A446 scan record | 2,280 bytes. Update age at `0x84`, timestamp in ns at `0x8d0` and PHY mode from band, rates and HT/VHT/HE elements at `0x8e0`. A zero timestamp made CoreWiFi discard results. |
| Channels | Populate request 207 and supported channels from `OW_CHANNELS`. The phone reported 63 channels, but timestamp and channel fixes alone did not ensure auto-join. |
| Association | Request length selects the layout (656 bytes on 24A446). Timeout is 30 seconds. Events 10, 9 and 4 mean scan done, association done and link changed. |
| Signal | `wifid` reads request 16 at join, then follows event 39. Post after the link event and when a two-second `OW_STATE` sample moves at least 3 dB or 25% in transmit rate. Reset on leave. `oneios-wifi-rssi=0` suppresses these records. |

CoreWiFi rejects short signal records. Keep the 16-byte event header and 592-byte
payload. RSSI has validity at `0x00` and signed 32-bit dBm at `0x04`. Noise uses
`0x0e` and signed 16-bit `0x10`. Both rate fields (`0x90`, `0x98`) receive the
known transmit rate in kb/s. [0049](../0049-wifi-association-event.patch) permits
an mbuf cluster. With simulated Wi-Fi, scan reuse cut radio scans from 20 to five
per minute while keeping 20 completions.

## AWDL

[OneiOSAwdl.cpp](OneiOSAwdl.cpp) and its neighbor, presence and input helpers
derive from [brunostjohn/ios-on-switch-lmao](https://github.com/brunostjohn/ios-on-switch-lmao/tree/fdf962b832)
under BSD-2-Clause-Patent. The [portable C11 engine](../../../../drivers/net/awdl)
builds with `ONEIOS_AWDL_IOS27=1`.

- Wonder 1.5/1.6 capability enables `en0` bit 32 and virtual interface creation,
  deletion and state requests. `oneios-awdl=0` or absent support yields a down-only
  `awdl0` without IO80211 service. Wonder starts on enable and stops on disable or
  deletion.
- The `IFEF_AWDL` interface uses ND6ALT and role `AirLink`. Sandbox grants cover
  `wifip2pd,wifid`. User client selectors 0–5 and 7 use a 64 KiB read-only event
  ring (type 1), a 4 KiB read-write state page (type 2) and asynchronous wakeup.
- A host frame limit of 1,600 bytes allows MTU 1,560 after 40 bytes of encapsulation.
  Older 1,476-byte hosts use MTU 1,420. `OW_AWDL_TX` accepts up to 1,616 bytes
  including its header and uses `OW_AWDL_TX_DONE` for completion.
- `oneios_awdl_tsf_map_sample` maps radiotap TSFT to the guest clock.
  `oneios_awdl_nat_tx` and `oneios_awdl_nat_rx` translate MAC and EUI-64 link-local
  addresses between `awdl0` and Wonder's vdev to avoid IPv6 resets. Lock-free
  `oneios_awdl_active` and `oneios_awdl_infra_freq` inform Bluetooth coexistence.

## Diagnose startup

Follow `ONEIOS WIFI` through class registration, radio handoff, naming, enable,
power, scan and join. The first-event lines record caller, elapsed time and IOKit
busy count. Busy 1 at naming means it skipped the quiet wait. Compare busy 0 with
`driverkitd is active`. An `off` line names the failed prerequisite.

`oneios_wifi_stage` is 1 after family load, 2 after binding checks, 3 after
registration and 4 after controller start. Compare request, refusal, RX, TX and
drop counters with the 60-second activity summary. Signal events share bucket
`15+`. The first six signal records have individual lines. [AWDL](OneiOSAwdl.cpp) reports `awdl_core_stats` every 60 seconds and
at stop. `oneios-awdl-probe=1` adds TCP and data diagnostics. Keep hardware
addresses and network details private.
[Original diagnostic fields and test evidence](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/kernel/patches/oneios-hosted/net/README.md#L84-L175) include the logging limits.
