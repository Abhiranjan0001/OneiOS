# Control Center and Settings Wi-Fi state

Control Center can leave a network while keeping the station powered.
Settings can turn the radio off. [Session 63 on S24 Ultra and the shared
S23 Ultra recording in 65/66](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/wifi-control-center.md#evidence) showed a local reason 3
disconnect. Neither identified the client or a three-toggle sequence.

## Shared radio state

A second socket retained a current network after leave (Apple80211
request 103). A visible AP outlived association and the reader’s 250 ms
cache outlived writer invalidation. A separate stale off state survived
another client’s power-on indefinitely.

- [Apple80211 ioctl and IO80211 selector 0](../../runtime/ikernel/src/wifi.rs)
  refresh power, state, SSID, BSSID, association result and current network.
  Other requests can share a stable snapshot. Serialize publication with
  local leave invalidation. Fall back to last known power without control.
- Only a live association supplies current identity. Disassociation and
  deauthentication preserve scans and reconnect beacon data. Any observed
  power-off retires all local cursors.
- The 104-byte `GET_STATE` response counts power-offs at offset 100.
  If it changes, invalidate [scan generations](../../runtime/ikernel/PORTING.md#wi-fi-scan-generations)
  even across an unseen off/on. Disconnect and ordinary scans preserve
  the count. Older hosts return zero.

## Interface media

`SIOCGIFMEDIA` and `SIOCGIFXMEDIA` use association before DHCP as in the
[hosted driver](../../kernel/patches/oneios-hosted/net/OneiOSWifi.cpp#L551). Without control, retain the IPv4 fallback. Linux may
still have the old address after leave. Use the same association for flags,
link quality, addresses and routes. No packet-path control query is needed.

| en0 | Result |
| --- | --- |
| Associated | Valid and active (3) even before the lease |
| Idle | Valid IEEE 802.11 (1), `IFF_UP` retained (`0x8823`) instead of stale running flags (`0x8863`) |
| Powered off | Clear `IFF_UP` (`0x8822`) |

Both disconnected states retain name, MAC and MTU but hide old IPv4,
IPv6 aliases and Wi-Fi routes. Preserve cellular and AWDL records.

## Verification

[Host checks](wifi-autojoin.md#validation) passed 48 runs of 30 cases.
Another 64 real-socket simulations covered blocked DHCP, password rejection
and retry, one-tap disconnect and two power cycles. Before the fix a reader
missing both edges could return the previous third AP.

On a separately authorized boot with matching iKernel and xnuhost, join
in Settings, then tap Wi-Fi once in Control Center. Check `wifi: guest leave req=`
and `wifi control: leave`, immediate checkmark removal, continued scanning
and switch on. Rejoin and verify `completed: joined`, lease and traffic.
Settings off must hide scans. Quick off/on should restore them in one tap.
The phone behavior remains unverified.
