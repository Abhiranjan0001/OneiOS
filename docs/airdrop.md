# Native Wi-Fi, AirDrop and AirPlay

On iKernel, separate the infrastructure network (`en0`), AWDL peer link
(`awdl0`) and receiver playback. The [Wonder and hosted XNU reference](hardware-airdrop.md)
covers radio setup and protocol details. Use an authorized phone and
consenting peers. Keep names, captures and addresses private.

## Wi-Fi association and DHCP

Start with the [native join results](hardware-wifi.md#native-wi-fi-join-results).
On [S24 Ultra Boot 24](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/airdrop.md#L11-L34) the guest requested leave 111 s after
a 5 GHz association. The supplicant reported reason 3 and rejoined the
same AP six seconds later. The trace lacks lease timers and wifid's
reason. Check `guest leave` for the executable and Apple80211 request
(22 disassociate or 29 deauthenticate).

Verify continuous traffic through background scans, the 111 s point and
a DHCP renewal. [Boot 47](port-handoff/boot47-wifi.md) lost the guest
primary during DHCP retries despite a valid host lease. Boot 48 included
the lease and [peer event changes](port-handoff/airdrop-boot47.md)
and joined at 5220 MHz. Repeated lease clearing and AirDrop transfers
still need confirmation. Test disconnect, Forget Network and power-off
separately, only when authorized.

## Peer discovery

1. Enable Bluetooth and Wi-Fi. Use a discoverable stock Apple peer first.
   For reception select **Everyone for 10 Minutes** temporarily, then restore
   prior visibility. On Android confirm [Quick Share AirDrop support](https://support.google.com/googleplay/answer/9286773).
   Its QR flow tests a different path. See [Google's interoperability notes](https://blog.google/security/android-quick-share-support-for-airdrop-security/).
2. In `oneios-tool phone log` look for `awdl: Wonder wiphy`,
   `ikernel: native awdl: awdl0 TAP`, then `awdl: Wonder wonder0 up`.
   [Boot 23](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/hardware-airdrop.md#L11-L19)
   had Wi-Fi sockets, Skywalk and 128 LE reports. Boot 24 reached TAP
   creation and wifip2pd startup. Neither established an active peer.
3. With the share sheet open, check increasing `rx act` and `AWDL: peer`
   marked `reachable`. Confirm visibility on the other device. Accept a
   non-sensitive test file each way and compare checksums. Repeat after
   Wi-Fi reconnect and compare station throughput.
4. On `oneios-tool phone return` verify Wonder release, disappearance of
   the TAP and its IPv6 rule, and restored One UI station connectivity.

### AirLink ownership

The TAP predates AirLink, so Apple80211 controls work without another
create. Inline sets apply only to `awdl0`. The station forwards userspace
P2P options. AirLink can return all 32 advertisers. A failed neighbor
install retries at one-second deadlines while reachable. Publish presence
only after installation. Peer loss cancels pending work and removes even
an unacknowledged neighbor. [Backpressure](port-handoff/airdrop-boot47.md)
defers up to 64 events per subscriber without terminating the reader.

### Routing awdl0 under Android's rules

Linux puts TAP routes in `main`, skipped by netd's unmarked path to
`32000 unreachable`. Table 208 at priority 16015 covers the associated
station only. That left scoped TCP and unicast mDNS with `ENETUNREACH`
even after discovery. [AwdlTap](../runtime/xnuhost/src/ikernel_host/awdl_tap.rs)
installs `fe80::/64` and `ff00::/8` in table 209, selected only by
`16014: from all oif awdl0 lookup 209`. Inspect existing `ip -6 rule`
and `ip -6 route show table 209` output in the session namespace.
No IPv4 or default routes belong on this link. TAP removal drops routes.
Close deletes the rule and open removes a stale rule after a killed session.

Darwin sees the TAP MAC and scoped IPv6 even on an IPv6-only interface.
The native adapter translates TAP and radio link-local addresses and
accepts scoped incoming TCP peers. Hosted XNU uses its own stack.

### Wonder receive counters

Read the 60 s and close records. `frames` counts all socket frames, `own`
echoes and `other` non-AWDL traffic. If `frames=own` there is no external
traffic. Increasing `other` without `rx act` suggests no matching peer on
visited channels. Schedule success alone cannot establish a retune.

Boot 44 started on the station channel (5220 MHz) and heard nothing.
Hosted Batch 10b received 208 actions at 5745 MHz. The [native adapter](../runtime/xnuhost/src/ikernel_host/awdl_link.rs)
starts on allowed social channels in priority order 149, 44, 6 and
retains the [same-band fallbacks](hardware-airdrop.md#wonder-contract).

### Listening on the station channel

[Wonder](https://android.googlesource.com/kernel/common-modules/wonder/+/refs/heads/android14-6.1/nl80211_ven_cmd.c)
starts a schedule after the driver's maximum switch time. A related
[Qualcomm provider](https://github.com/LineageOS/android_kernel_qcom_sm8850-modules/blob/lineage-24.0/qcom/opensource/wlan/qcacld-3.0/core/hdd/src/wlan_hdd_wondertap.c)
reports 50 ms. Asking at a 65.536 ms slot boundary could lose most of
the slot. These are public relatives of the phone driver. [Report #415](https://github.com/akshaynexus/OneiOS/issues/415)
recorded three RX versus 1,586 TX in 60 s without an error.

- [`follow_sequence`](../runtime/bridges/wifi/awdl.rs) sends all 16 slots
  with radio roles and target TSF at least 60 ms ahead. Refresh on role
  or sequence change, phase drift over 3 ms or after 30 s. Without schedule
  support, readable TSF or a successful request, tune slot by slot.
  Look for `the radio follows the whole sequence` and actual reception.
- [#467](https://github.com/akshaynexus/OneiOS/issues/467) on channel 44
  had 658 actions sent, 22 successful schedule changes and zero RX.
  A fixed mask reserved slots 4–7 and 12–15 for the station on both passes.
  [Split discovery](../runtime/xnuhost/src/ikernel_host/awdl_core.c)
  alternates those roles to cover all 16 phases per social channel,
  keeping eight station slots per sequence. Peer timing stays unchanged.
- [Passive release](port-handoff/boot43-awdl.md) parks a wildcard survey on
  the shared S24 radio after 24 sequences (~25.17 s), sooner under load.
  A retained registration can therefore coexist with a closed radio.
  Verify the reopen and repeat [LAN measurements](port-handoff/boot44-wonder.md).

## AirPlay discovery

Confirm a receiver advertises `_airplay._tcp` or `_raop._tcp` on the
same LAN. After DHCP run `oneios-tool phone wifi bonjour` to count
memberships and wildcard UDP 5353 binds. In a live native session,
`oneios-tool phone wifi bonjour --browse --seconds 6` additionally asks
iOS to browse on `en0` and may send multicast questions. Follow the
[receiver and timeout checks](port-handoff/airplay-browse.md). Recheck
after reconnect and with cellular primary. Pair normally.

[Boot 36](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/airdrop.md#L136-L164) started airplayd 11 s before association and
26 s before DHCP. `kern.hv_vmm_present` was 0 for airplayd and wifip2pd
and 1 for bridged bluetoothd. [Native policy](../runtime/ikernel/src/bsd_sysctl.rs)
applies to named and numeric queries, rejects writes with `EPERM` and
supports OID size checks. [Hosted station setup](https://github.com/akshaynexus/OneiOS/commit/fc833875d06e0a200917fc0f9a73d9e91617626e)
adds the discovery daemons to `owner-hide-vmm`. Keep bluetoothd and
mediaplaybackd out. [audiomxd is removed](https://github.com/akshaynexus/OneiOS/commit/db553c0764bccc8f816ee14db190bdf133b40af4)
to protect haptics.

### Boot 38 and multicast membership

On [Boot 38](https://github.com/akshaynexus/OneiOS/commit/8c862337f9d17551b73a5ed56bf64c3a9783ff0d)
two leases, multicast routes, `allmulti=on` and both wildcard sockets
coexisted with no IGMP or IPv6 mDNS memberships. Two receivers visible
on hosted XNU were missing. Both browses lacked a status word and at
least 24 clients waited. Check these layers separately.

| Layer | Contract |
|---|---|
| NECP | Advertise multicast on `en0`. Infrastructure and bound browsers track join, address change and disconnect even with `pdp_ip0` primary. Scoped IPv6 waits for that interface's link-local address. |
| [Binding](https://github.com/apple-oss-distributions/xnu/blob/main/bsd/netinet/in_pcb.c#L3027) | `IP_BOUND_IF` and `IPV6_BOUND_IF` apply and read Linux socket state. Zero clears the binding. Propagate refusal. Translate indexed `IP_MULTICAST_IF` and retain the Darwin index for `IP_MULTICAST_IFINDEX`. |
| [Membership](../runtime/ikernel/src/bsd_net.rs) | Map Darwin 80/81 (`MCAST_JOIN_GROUP`/`MCAST_LEAVE_GROUP`) and 132-byte `group_req` to Linux on the requesting socket for both families. Reject unknown indexes and conflicting zones. Earlier joins returned `ENOPROTOOPT` (42). |
| [Daemon events](port-handoff/airplay-main.md) | The 24B156 callback held the mDNS lock during a 284-byte receive. Discard stale read readiness after another callback drains the queue and rearm. Only the stock mDNSResponder kernel-event subscription gets `EAGAIN` on an empty receive after delivery. |

## AirPlay mirroring

Boots 24 and 36 showed only the 96×96 HEVC warm-up. VP9 decode also
cannot demonstrate mirroring. Require a full-sized `ikernel: codec: encode session`
(`avc1` or `hvc1`), rising transmitted bytes and visible motion with sound.

The [native encoder](port-handoff/airplay-codec.md) uses video settings
for `esta` and intra tiles for `ests`. MediaCodec gets microsecond times,
using duration or 30 fps for missing or non-increasing input timestamps.
Parallel strips pack a reusable packet retained across partial writes.
Check the 32 MiB link limit before open, count queued frames as pending
and require guest acknowledgement. Late output must preserve frame ID
and original timing. See [receiver recovery](hardware-video.md#native-airplay-receiver-recovery).

On 24C69 the TV played YouTube Music. After the [clock fix](port-handoff/boot42-clock.md#native-24c69-clock-daemon)
a TV-first Safari run started buffered audio on unmute but decoded video
locally (`allowsExternalPlayback=0`). Test [Screen Mirroring, Safari and Music](airplay-todo.md)
separately. Check [media-service waits](port-handoff/airplay-workloop.md)
during route changes.

## Host checks

```sh
cargo test --locked --manifest-path runtime/Cargo.toml -p xnuhost --lib -- ikernel_host::net_uplink:: ikernel_host::awdl_
runtime/ikernel/test-host.sh bsd_if::tests::
runtime/ikernel/test-host.sh bsd_net::tests::
```

[Earlier host coverage](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/airdrop.md#L239-L285) includes route/rule and neighbor
ACKs, schedule roles, real loopback joins and leaves (including duplicates),
index translation, TTL-zero incoming interface checks, readiness races,
packed video and delayed replies. Check multicast in the phone namespace
and receiver playback independently.
