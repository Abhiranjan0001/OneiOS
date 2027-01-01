# Wi-Fi and local networking

[Hardware bridges](hardware.md) · [Device coverage](../README.md#devices) · [Hosted investigations](hardware-wifi-history.md)

## 3. Wi-Fi and network

Identify the engine and uplink in the [existing installation](../CLAUDE.md#existing-phone-installations)
before diagnosing a connection. Both engines let iOS choose networks and use
the vendor supplicant for authentication. Their IP paths differ.

| Session | Station and address owner | Data path |
| --- | --- | --- |
| Native iKernel takeover | `wifid` controls `wifi.sock`. The native host acquires the lease. | Linux sockets and policy routes |
| Hosted XNU, `wifi=auto` with bridges | `OneiOSWifi.cpp` controls the station. Guest `configd` owns DHCP, ARP, IPv6 and DNS. | Guest `en0` ↔ virtio-net ↔ `AF_PACKET` on the real station, without NAT |
| Hosted `wifi=tap` or `wifi=cell` | The tap bridge supplies guest DHCP. | Private subnet and NAT via the host uplink |

### Check a connection

1. On an authorized phone, run `oneios-tool phone status` and inspect
   `oneios-tool phone log`. For native takeover also run `oneios-tool phone ikernel status`.
   Keep logs, network names, keys, hardware addresses and screenshots private.
2. Find the last successful phase. Scan results alone establish discovery.
   For native Settings, look for `first JOIN request`, `wifi: supplicant: completed: joined`,
   `wifi control: join done: associated`, then `DHCP lease`. For hosted XNU check
   [guest startup](../kernel/patches/oneios-hosted/net/README.md#diagnose-startup),
   `join done (status 0, code 0)`, DISCOVER, OFFER, REQUEST and ACK.
3. Check the active IP, gateway, DNS and traffic before testing
   [Bonjour or AirDrop](airdrop.md). Verify that a failed password followed
   by a correct retry succeeds on a controlled network.
4. After normal [return](../oneos/recovery.md), check Android can rejoin and
   reach the network. A forced stop may leave [host settings](#hosted-radio-and-frame-path)
   pending restoration. Preserve existing configuration and failure evidence.

### Measure throughput

Use the same phone, boot, session, interface, AP band and workload. A
foreground transfer between samples separates traffic from idle time.

```sh
oneios-tool phone wifi throughput --save before.json
# Run the transfer and allow at least 100 ms between readings.
oneios-tool phone wifi throughput --since before.json --save during.json
```

- For a controlled 64 MiB transfer on a trusted LAN, use
  [`oneios-tool phone wifi lan --phone-listen`](port-handoff/boot42-lan.md).
  The phone temporarily accepts a connection from the PC.
- For an authorized Internet test, open Fast.com in Safari manually, run
  `oneios-tool phone wifi speed OUT --seconds 45 --no-open --no-screenshot`
  and, for an awake, upright SDR iKernel guest only, capture the result with
  `oneios-tool phone screenshot --out OUT/fast.png`.
  Keep `--no-screenshot` to avoid the Photos gesture. Automated Safari taps
  (`--safari 38 92` in percent) use an uncalibrated keyboard map.
  [`speed.rs`](../tools/oneios-tool/crates/oneios-phone/src/speed.rs)
  samples `wlan0` RX/TX each second for 5–300 s. Compare `speed.tsv`,
  `summary.txt` (peak and mean over samples above 10% of peak) and `wifi.log`.
- Compare [native performance](port-handoff/boot39-throughput.md#boot-40-on-the-s24-ultra)
  and [background AWDL visits](port-handoff/boot43-awdl.md) separately.
  [Hosted drop counters](hardware-wifi-history.md) measure a different path.

## Native iKernel

[NetUplink](../runtime/xnuhost/src/ikernel_host/net_uplink.rs) brings up
`wlan0` unassociated, removes stale Android IPv4 state and clears leftover
AIDL networks. It never imports Android saved networks. At start and stop it
unlinks legacy scratch copies of `WifiConfigStore.xml`, `WifiConfigStore-legacy.xml`,
`wpa_supplicant.conf` and `host-wifi-snapshot` without reading them.

- Install rule 16015 for table 208. Prefer Wi-Fi at metric 100. Cellular
  (`rmnet_data*`) uses 200 on standby and 100 as primary when Wi-Fi is
  unavailable. Leave Android `netd` rules intact.
  Publish scratch `uplink.state` and `resolv.conf` and the root parent's
  `network-v4` atomically. Each IPv4 record contains address, mask, gateway
  and default-route indicator as four network-order 32-bit words.
- Disable 802.11 power save with bounded retries and pin WLAN PCIe runtime
  power management on. Request at least 16 MiB socket/TCP ceilings, 1 MiB
  defaults and `netdev_max_backlog` of 4,096 to cover high bandwidth-delay
  products. `stop`/`Drop` releases session routes and handles and restores
  prior power and buffer settings.
- Use [takeover DNS](port-handoff/native-dns.md) before Android's resolver.
  Respect negative answers and empty or missing selected resolver files.
  A gateway alone supplies no DNS address. For a stable host lease but
  intermittent guest `en0` loss, check [lease publication](port-handoff/boot47-wifi.md). Outside takeover a connected
  Android resolver's negative answer is final.

### Native Wi-Fi join results

Match [guest Apple80211](../runtime/ikernel/src/wifi.rs) and host builds.
The following contracts have host replay coverage. Device evidence is
listed separately below.

1. **Scan.** Request 10 v1 forwards an inline SSID or the first usable entry
   in its list (5,528-byte request, up to ten 56-byte entries). Invalid
   targets and request 86 use wildcard discovery. Preserve all 32 SSID bytes,
   including non-UTF-8 values, through AP selection and DHCP. Recheck a cached
   off state after another client powers on.
2. **Complete the requested scan.** Keep the latest directed probe even during
   a queued, active or cached wildcard scan. Merge identical probes and wait
   for a scan covering the target before completion. Cache clear forces
   a new scan. Ordinary reuse lasts 8 s, joined wildcard reuse in cache mode
   120 s. Delay reused completion by 20 ms so IO80211 can mark it pending.
   [Each reader retains its generation](../runtime/ikernel/PORTING.md#wi-fi-scan-generations)
   through the terminal `EIO`. Request 390 can finish an empty background
   batch without consuming live results.
3. **Read results.** Use beacon elements if probe elements lack an SSID.
   Preserve [whole elements](../runtime/abi/src/wifi.rs) up to 2,048 bytes
   in 2,280-byte scan and current-network records. Request 12 supports
   zero-length capability queries and reports 12 bytes. Map 5935 MHz to
   6 GHz channel 2. Compare `scan done:` band and security counts and
   [guest scan aging](port-handoff/wifi-autojoin.md).
4. **Choose a compatible AP.** Accept a 32-byte PMK, 64 ASCII hex digits
   decoded to that key, or a passphrase. Wipe temporary key buffers. The
   first eight rejection logs contain only lengths, version, flags and
   cipher. If the strongest same-name AP is SAE-only but iOS supplies a
   WPA2 key, look for fresh RSN PSK with CCMP or GCMP. Exclude WPA1, TKIP,
   enterprise and OWE from that fallback. Retain explicit AP requests and
   SAE credentials. Pass the original key once.
5. **Select and authenticate.** [Native selection](port-handoff/boot41-bssid.md)
   can prefer a matching 5 GHz AP at −65 dBm or better. Release a temporary
   BSSID before DHCP for roaming. After 6 s without authentication, allow one
   unpinned retry within the original 20 s deadline. Tag callbacks by selection
   and check again at result publication. A stale rejection (21), success,
   different network ID or duplicate completion must never affect a retry.
6. **Publish association.** On `COMPLETED` send link and `ASSOC_DONE` with
   the selected AP and band, before DHCP. Event and command sockets are
   independent. Read `ASSOCIATE_RESULT` fresh via ioctl and IO80211 selector 0.
   The 250 ms cache is only for stable state. Never replay a join, leave or
   power change after a lost reply.
7. **Configure IP.** Allow up to 6 s for DHCP. After failure retry on the
   same association after 500 ms, doubling to 15 s. Publish
   `KEV_INET_NEW_ADDR` only after configuration. Require a server ID and
   lifetime in the ACK. Honor valid T1/T2 or default to 1/2 and 7/8 of
   the lease. `0xffffffff` is permanent. Renew by unicast, rebind by
   broadcast, retain unchanged routes on renewal and reacquire on NAK or
   expiry. A new selection or matching disconnect cancels in-flight DHCP.

### Control Center and Wi-Fi Settings

[Control Center disconnects from the current network](https://support.apple.com/en-us/102412).
Before acknowledging, clear the AP, address, gateway, DNS and success
result. Send one link-down sequence to subscribers. Keep the radio and
scan list. Even before Linux drops the address, guest queries show idle
`en0` without routes to that AP. Keep cellular and AWDL addressing separate.

Settings power-off also cancels pending scans and joins, discards cached
results and releases Wonder. A power-cycle counter invalidates unfinished
reads even when a client sees only the final on state. Check that one tap
removes the checkmark and that a second client sees the next association.

| State query | Contract |
| --- | --- |
| [Current BSS](port-handoff/wifi-control-center.md), `wifi.sock` operation 19 | One scan entry matching the live SSID and BSSID, including AP security. Independent of later discovery. |
| DEAUTH read, request 29, operation 20 | Versioned guest record from a little-endian 32-bit reason and six-byte former peer. Zero until involuntary loss, cleared on power-off or new join. No disconnect or scan advancement. |

### Evidence and open failures

| Device and build | Observed result |
| --- | --- |
| S24 Ultra, Boot 36 | App Store started during a 15.12 s gap before a lease. Recheck failed-first-attempt latency with bounded retry. |
| S24 Ultra session 63, S23 Ultra sessions 65–66 (one recording) | WPA2 completion preceded host association by 1.790 s and 2.887 s respectively. DHCP followed 1.550 s later on the S24. Both connected. Neither recording captures the reported failed manual join. |
| S24 Ultra, 0.1.123, [24B156](https://github.com/akshaynexus/OneiOS/issues/643) and [24C69](https://github.com/akshaynexus/OneiOS/issues/645) | 13 and 7 successful scans respectively, 2,280-byte results, no join or rejection. Both and [#646](https://github.com/akshaynexus/OneiOS/issues/646) logged unhandled request 29. The reason the guest stopped remains unknown. |
| [S26 Ultra, 24C69](port-handoff/wifi-autojoin.md#s26-ultra-on-24c69) | Background batch before live scan. Confirm association on hardware after the scan fixes. |

[Host regressions](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/hardware-wifi.md#L41-L197) distinguish a delayed lease from association,
two 32-byte names differing by one non-UTF-8 byte, rejected-key retries and
cross-client disconnects. All 24 network-control tests passed in 48 runs
using separate control and event sockets. These tests cannot identify
the missing guest decision in the captures.

### Local discovery and streaming

Bonjour maps `IP_BOUND_IF` and `IPV6_BOUND_IF` through Linux sockets.
Read the binding back, clear it with interface zero after a network
change and propagate errors for unknown interfaces. Host coverage uses
UDP and loopback in both families. See [XNU interface binding](https://github.com/apple-oss-distributions/xnu/blob/main/bsd/netinet/in_pcb.c#L3027),
[AWDL scheduling](port-handoff/boot42-awdl.md), [Wonder setup](port-handoff/boot44-wonder.md)
and [test isolation](port-handoff/awdl-test-isolation.md).

S24 Ultra Boot 40 joined before input, discovered both receivers and
reached a reported 490 Mbps in Safari. Two later leave requests remain
unexplained. Boot 42 joined at 5220 MHz. Verify [receiver connection](port-handoff/airplay-connect.md),
audio and reconnection separately. Safari YouTube Music playback on 24C69
had a [startup delay](port-handoff/boot42-clock.md#native-24c69-clock-daemon).

[Mirroring](port-handoff/airplay-mirroring.md) reached 498×1080 and 1920×886
H.264 on 24C69. The first image froze, a [later run](port-handoff/airplay-codec.md)
moved with corruption and the next cleared it but remained slow. Verify
first-picture parameter sets and Android 16 NV12 fallback in the
[MediaCodec helper](../runtime/bridges/encoder/README.md), plus full
[ReplayKit playback](guest-apps.md#screen-recording). The opt-in
[CarPlay receiver](carplay.md#receiver-touch) has its own five-contact
digitizer and controls. Physical receiver validation remains open.

## Vendor Wi-Fi stack

The S24 Ultra (Android 17 SDK 37) uses WCN785x/FastConnect 7800,
`qcom,cnss-kiwi` ID `0x1107` in `samsung/e3q_eur_openx_w00_r09.dts`,
`qca_cld3_kiwi_v2` and `cnss2` (`cnss_pci`) with
[`vendor/firmware/kiwi/`](https://github.com/samsung-sm8650/android_device_samsung_e3q/blob/fb2ba3010d59c0f38ddf81aef7fd9c78e2172860/proprietary-files.txt).
The measured `wlan0` had ifindex 44, MTU 1500, adjustable GRO, fixed TSO,
TX scatter-gather and RX checksum on, LRO off. Unassociated One UI left
IPv6 disabled, no IP and a randomized MAC that changed across returns.

1. If Wi-Fi was off, the [chip HAL](../runtime/bridges/wifi/chip.rs)
   can start `IWifi/default` (AIDL V1, `hal_wifi_default`), wait up to 8 s,
   create a missing STA interface and allow 3 s for registration. Stop
   only a chip started here, including on setup failure.
2. [Supplicant](../runtime/bridges/wifi/supplicant.rs) uses AIDL via
   `/dev/binder`. The S24 Ultra's lazy `ISupplicant/default` reports frozen
   V2 hash `5e5c6d9e5565999f73fa7f797f5b94616174745b`. Wait up to 8 s, get or
   add the station, register callbacks, disconnect and clear stale networks.
   Remove the interface only if added. Samsung also exposes `ISehWifi` and
   `IWifiVendorNan`. Scan with nl80211 like `wificond`. AIDL and nl80211
   worked as root with SELinux enforcing. `wpa_cli` timed out after 10 s
   despite correct socket ownership, possibly due to `ksu` domain policy.
3. On repeated `ENOENT` at 1 s or the lookup deadline, try vendor HIDL (callback 1.4
   down to 1.0). HIDL removes its own network only. The 1.0 setters support
   open and WPA/WPA2 personal. SAE and OWE need newer setters. On
   [S23 FE SM-S711B](https://github.com/akshaynexus/OneiOS/issues/641),
   four lookup misses followed successful scans. Check `vendor HIDL station ready`,
   join, DHCP and Android recovery there. [Snapdragon S22 Ultra](s22-ultra.md)
   uses HIDL 1.4 callbacks.

### Security selection

`plan_join` uses the latest WPA and RSN elements before `select`.
The supplicant handles key exchange, PMF, rekeys and roaming within an ESS.

| AP and credential | Station configuration |
| --- | --- |
| Open, no key | `NONE` |
| OWE only, no key | `OWE`, RSN, mandatory PMF |
| PSK or transition, passphrase | `WPA_PSK` and `WPA_PSK_SHA256` with `setPskPassphrase` |
| PSK, 32-byte PMK | Same modes with `setPsk` |
| SAE only or explicit SAE | `setSaePassword`, mandatory PMF, optional H2E. Reject a raw PMK before selection. |
| Unseen SSID | Directed `setScanSsid(true)`, open or PSK by key |

PSK honors advertised mandatory PMF and permits WPA/TKIP only if advertised
or unseen. Enterprise (802.1X), WEP and Personal Hotspot are unsupported.
On a non-timeout rejection return the AP status. Authentication
timeout or disconnect during the keyed four-way handshake indicates key
failure. Two network-not-found callbacks indicate absence. Remove a failed
or disconnected network so iOS controls retries.

## Hosted radio and frame path

With `wifi=auto` the [host bridge](../runtime/bridges/wifi) discovers the
station. `wifi=off` omits networking and boot argument `oneios-wifi=0` omits
the guest driver. `wifi=sim` offers `OneiOS open` and `OneiOS WPA2`
(passphrase `password`) for simulation with no external traffic.

- **Control.** The vCPU queues messages. Separate threads handle commands,
  frames and nl80211 events. Trigger a wildcard scan, then `GET_SCAN` on
  `NEW_SCAN_RESULTS` or after 8 s. Accept ongoing results on `EBUSY`.
  Sample `GET_STATION` and `GET_INTERFACE` every 2 s. The host join timeout
  is 25 s, the guest timeout 30 s.
- **Frames.** Use `AF_PACKET/SOCK_RAW/ETH_P_ALL` with `PACKET_IGNORE_OUTGOING`,
  `PACKET_VNET_HDR` and TX `PACKET_QDISC_BYPASS`. Use the station MAC at
  handoff. Refuse guest MAC changes and foreign sources. Admit local,
  broadcast and multicast destinations (`PACKET_MR_ALLMULTI` for IPv6 and
  mDNS). Reserve EAPOL `0x888e` for the supplicant. Flush Linux IPv4, disable
  IPv6 and request GRO, hardware GRO and LRO off. Leave `ip_forward` and
  `arp_ignore` untouched. A stranded `arp_ignore=8` would break Android ARP.
- **Throughput.** Drain at most eight `recvmmsg` batches of 64 per poll,
  checking stop and flushing queued sends between batches. Retry `EINVAL`.
  `RxBatch` interrupts once per batch or before waiting on a full ring.
  [Staged transport](../tools/oneios-tool/crates/oneios-kernel/src/staged/net_transport.rs)
  accepts multicast and larger control frames. Both queues have 256 entries
  in 8,192-byte rings (descriptors 0, available 4,096, used 5,120).
  Refill and flush every 32 frames. Suppress interrupts while draining,
  then re-arm and recheck at normal worker priority.
- **Return.** Disconnect, remove owned resources, close Binder and restore
  saved offload and IPv6 settings. Check `wifi: closed` and `wlan0 given back`.
  One UI repopulates networks and runs IpClient. After SIGKILL the return
  script does not restore `wifi.state` automatically. Confirm no active
  session and inspect current settings before [separate repair](../runtime/bridges/README.md#restore-wi-fi-after-a-forced-stop).
  Restoration consumes the file. Verify connectivity afterward.

### Hosted station protocol

The [guest driver](../kernel/patches/oneios-hosted/net/README.md#build-and-registration)
uses [station messages](../drivers/net/oneios_wifi_proto.h) at EtherType
`0x88b5`, MAC `02:4f:57:49:46:49`. Keep these frames off the radio and out
of the guest IP stack. `OW_SCAN` returns `OW_BSS` records then `OW_SCAN_DONE`.
`OW_JOIN` receives `OW_STATE` with the network before `OW_JOIN_RESULT`.
`OW_LEAVE` disconnects. `OW_STATE` includes rate, signal and the country
from the strongest scan entry with a Country element (`XX` initially).

[Driver startup](../kernel/patches/oneios-hosted/net/README.md#bring-up-en0)
requires `IO80211Controller`, Ethernet with Wi-Fi subfamily, `IOInterfaceName`
and `/arm-io/wlan` for launchd and MobileGestalt. On 24A446
`__getIfListCopy` accepts `(ifm_current & 0xe0) == 0x80`. It checks
`SIOCGIFTYPE` only on `SIOCGIFMEDIA` failure. IO80211 tries type-0
`IOServiceOpen` and `IOConnectCallStructMethod` before falling back to
`SIOCGA80211`/`SIOCSA80211`.

| Apple80211 requests | Fields and behavior on hosted XNU |
| --- | --- |
| Identity and status | 1 SSID, 2 auth, 4 channel, 5 power save, 8 rate, 9 BSSID, 12 capabilities, 13 state, 14 PHY, 15 operation, 16 RSSI, 17 noise, 19 power, 106 RSSI bounds |
| Scan | 10 and 86 start, 11 reads through `EIO`, 103 current network, 27/254 supported channels, 51 country, [207 channel info](hardware-wifi-history.md#channels-and-auto-join) |
| 11 and 103 | 1,164-byte legacy or 2,280-byte modern record. Channel flags `0x0c`, RSSI `0x16`, capability `0x1a`, rate count `0x22`, SSID length/data `0x60/61`, age `0x84`, flags `0x88`, element length/data `0x8a/8c`. Hosted limits elements to 1,024 bytes. |
| Modern tail | Continuous timestamp in ns at `0x8d0`, PHY at `0x8e0`. Preserve unclassified reads at `0x8d8`, `0x8dc` and `0x8e4–6`. |
| 20 associate | 656 bytes on 24A446, v1, mode, 32-bit lower and upper auth, network at `0x10`. Legacy 592 uses 16-bit auth and offset `0x0c`. Reject other lengths. Network contains SSID, BSSID, key length, cipher and key. Cipher 6 is PMK, 10 passphrase. |
| 21 result, 22 leave | 0 pending, 1 success, 2 failure, 9 timeout, 21 bad key. Leave during join posts failed completion. |
| Notifications | Accept 365 display state, 383 property, 560 protocol cleanup and 564 event filter. Reject unsupported alternatives via `kRefusedSets` to allow ordinary requests. [AWDL](../kernel/patches/oneios-hosted/net/README.md#awdl) has separate virtual interface support. |

Use kernel event class 6, subclass 1 with a 16-byte interface name.
Events 1 and 10 report power change and scan completion. On successful
join publish the IOKit link for DHCP, then event 9 (association), 2 (SSID),
3 (BSSID), 4 (32-byte link change including RSSI, SNR, noise and reason)
and [39 (592-byte signal)](../kernel/patches/oneios-hosted/net/README.md#station-requests-and-signal).
Event 9 on 24A446 requires 540 bytes with ten 52-byte AP slots, result
at `0x214` and validity at `0x218`. An empty event is unsafe.

[ABI evidence](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/hardware-wifi.md#L413-L473) combines IO80211.framework on 24A446 with
UniXNU-droidvm `DroidVMWifi.inc` (`f9121cd`), UniXNU-sheng `WifiNet.cpp`
(`6bc0ce1`) and the older iOSPlus10 20H392 trace. Recheck older-only
assumptions on the target build.

### Hosted private subnet

[`wifi=cell`](cellular.md#hosted-uplink-over-mobile-data) and `wifi=tap`
use [`oneios0`](../runtime/bridges/net/net.rs), guest `192.168.77.2/24`,
IPv4/L4 checksum repair and `net: 60 s:` counters. The optional DNS relay
can query the uplink gateway first on this path. [Policy rules](../runtime/bridges/net/oneios-net.sh)
16010 and 16020 leave `netd` priority 16000 alone. `ONEIOS_NET_UPLINK`
selects the uplink. `follow` tracks changes every minute. Automatic cell
fallback (`wifi-cell-if-no-wifi=1`) is off by default on S24 Ultra.
