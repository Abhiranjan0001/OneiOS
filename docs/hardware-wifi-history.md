# Hosted Wi-Fi investigations

[Wi-Fi and local networking](hardware-wifi.md) · [Guest driver](../kernel/patches/oneios-hosted/net/README.md)

These S24 Ultra and simulated-radio observations concern hosted XNU on
24A446. Diagnose [native iKernel joins](hardware-wifi.md#native-wi-fi-join-results)
separately. Compare timestamps relative to driver startup within one boot.
Keep network identities, keys, location and raw logs private.

## Settings cannot find networks

The [initial phone sessions](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/hardware-wifi.md#L515-L593)
isolated each side of the control path. On Android 17 with SELinux enforcing,
root AIDL calls and nl80211 already worked beside One UI (53 networks in 6 s).

| Symptom | Cause and check |
| --- | --- |
| `924a0d9` registered callbacks and the guest driver. Only 41 requests in 20 min, first at +261 s, no scan. | Keep the IEEE 802.11 medium selected even while down. A successful `SIOCGIFMEDIA` returning `IFM_NONE` hides `en0`. |
| `bd7c1fb` saw 45 networks in 8 s, no request 11. | Match multicast ID and name within one nested nl80211 group. ID can precede name. The old reader selected `regulatory` instead of `scan`. Use kernel `kev_post_msg` for Apple events. `kev_msg_post` rejects `KEV_VENDOR_APPLE` with `EINVAL`. |
| `04ab894` listed 64 networks. Open association took 2.9 s, with 96 frames to iOS and 45 back, but Settings stayed at connecting. | Event 9 returned 40 (`EMSGSIZE`) on the 540-byte payload. [Hosted 0049](../kernel/patches/oneios-hosted/0049-wifi-association-event.patch) permits an mbuf cluster. Handback succeeded. Address acquisition was unrecorded. |
| `scan: no end from the host in 10000 ms` | A 65-frame control burst overflowed the original 64-entry ring. Check current [queue capacity and batching](hardware-wifi.md#hosted-radio-and-frame-path). A matching up state can also recover a missing join result within 2 s. |
| `sets 25 -> 102` | Expected `EOPNOTSUPP` for `HOST_AP_MODE`. Station setup continues. Check that event filter 564 succeeds. |

## Late interface or unresponsive switch

Measure naming, `IFF_UP`, power, first scan and association separately.
A radio ready on the host does not imply the guest has named the interface.

| S24 Ultra build | Time from driver start |
| --- | --- |
| `ea06d46` through patch 0058 | Host station at +0.1 s, guest enabled +130 s (+162 s on the preceding boot), join and DHCP in 2 s. |
| `c1223f8` after [unit reservation](https://github.com/akshaynexus/OneiOS/pull/8) | Named +111.079 s (89 s after launchd, IOKit busy 0), first request +129.3, enabled +131.1, first scan +200.8. Prior 0.1.8 enabled +128 s. |
| `9f6dc38` | Named +96.5 s, enabled +134.0, scan +248.1. |
| [`8644ae9`](https://github.com/akshaynexus/OneiOS/commit/8644ae9c3dbe97e26e7059947e2589258596dad3) | Named +125.535 s, enabled +174.342. Already 24 scans (5 fresh, 19 reused), 10 power reads on, first power write only at +376.703. A preferences lock lasted 6.427 s. |

[InterfaceNamer evidence](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/hardware-wifi-history.md#L112-L232) separates three delays.

1. **Matching.** `StartIOKitMatching` keeps the service root busy until
   driverkitd supplies dext personalities. New interfaces can wait up to
   240 s for quiet and 300 s for the stack. InterfaceNamer matches prefix
   and MAC in `NetworkInterfaces.plist` or a reserved unit. Random station
   MACs can invalidate the match. `oneios-wlan` reserves unit 0 like the
   iPhone's `centauri-alpha`. Another registry path can still occupy it.
   Busy 1 at naming shows it skipped quiet. The reservation worked in
   simulation but did not advance phone startup.
2. **Plugin loading.** In six simulated stack samples, two showed logd
   registration and four showed dyld loading configd bundles while a server
   thread waited on the Objective-C lock. These waits cannot apportion
   the phone's 89 s. Driverkitd used its cached list without LaunchServices.
3. **Administrative enable.** In `bootp-534.120.2` and `configd-1405.120.5`,
   `IFState_service_add` calls `inet_attach_interface` then `interface_set_flags`
   after plugin loads and IPConfiguration startup. InterfaceNamer publishes
   `*COMPLETE*` for previously known interfaces and `*QUIET*` at zero busy.
   PreferencesMonitor creates missing defaults on quiet or timeout.
   [Simulated naming-to-enable gaps](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/hardware-wifi-history.md#L237-L295) were 88 s on fresh Data
   and 124 s on retained Data. The [driver](../kernel/patches/oneios-hosted/net/README.md#bring-up-en0)
   now sets `IFF_UP` 50 ms after attachment. IP setup remains independent.

Compare [disk counters](booter-devices.md#disks) with stalled preferences.
`disk data: 30 s:` and final totals show flush count, duration and maximum.
[`blk.rs`](../runtime/xnuhost/src/blk.rs) reports the first 16 flushes ≥500 ms.
Each sync covers the whole image. Late flush uses a worker, otherwise
guest requests serialize behind `fdatasync`. A btrfs SSD took 40–350 ms for
20–200 MiB. Early `sync_file_range` did not improve that test. The phone's
plist lock has no confirmed connection to a flush.

## Channels and auto-join

Read the [iOS log](../tools/oneios-tool/commands/ioslog.md) from a private local
capture. Compare `AUTO-JOIN` and manual request 20 before changing anything.

```sh
oneios-tool ioslog show SOURCE --boot last --proc wifid --grep 'AUTO-JOIN|Filtering|CHANNELS_INFO|auto join|ASSOCIATE'
oneios-tool ioslog show SOURCE --boot last --proc wifid --type error,fault
```

1. **Check policy.** On `9f6dc38` there were 19 `DisabledByUser` aborts.
   Only trigger 0, a client XPC request, disabled user auto-join in the
   examined daemon. `Set user auto join enabled requested by` identifies
   the client. Control Center can do this, but the capture does not establish
   who did. `UserAutoJoinState`, `UserAutoJoinDisabledLoc` and
   `UserAutoJoinDisableTimestamp` persist across sessions. Triggers 1–8
   enable, including forced network (2), restart/first unlock (3), motion (4)
   and time (5). Also inspect location, `AJDeferralTimer` and first-unlock
   restrictions. With permission, re-enable via Control Center or select the
   network in Settings to test manual join independently.
2. **Check eligibility privately.** Compare scan names and channels against
   `/private/var/preferences/com.apple.wifi.known-networks.plist` in the
   matching Data store. Inspect security, `BSSList`, addition and system/user
   join dates, `Disabled`, `AutoJoinDisabled` and `__OSSpecific__`.
   An absent or disabled known network needs no driver retry.
3. **Find the filter.** On `c1223f8` two known networks produced 32
   all-filtered batches, 21 empty auto-joins, 12 empty cache results,
   13 request-207 errors (`-3903`) and 17 unread faults. The default store
   can omit `Filtering based on` reasons. In an authorized fix session,
   hosted 0070's `oneios-log-persist=com.apple.WiFiManager` writes a
   pre-launchd logging override. It is off by default. Restore the previous
   settings afterward. [CoreWiFi evidence](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/hardware-wifi-history.md#L299-L461) records the filter order.

CoreWiFi checks maximum age unless a minimum timestamp applies, then
timestamp, RSSI, channel and band, FILS, include list, background, hidden,
BSS type, SSID, short SSID, prefix, predicate, duplicates and merge policy.
Security, PHY and known-network state enter later candidate checks. The
age limit can include scan duration. Its exact runtime value remains unknown.

### Scan record checks

- Age in ms equals (`CLOCK_MONOTONIC_RAW` in ns − `TIMESTAMP`) / 1,000,000.
  A zero timestamp makes age equal uptime even if Settings shows results.
  Use guest continuous time minus host `age_ms` and recompute age when
  answering. The trace used 19.2 MHz. Current hosted guest time is 24 MHz.
- [`9f6dc38`](https://github.com/akshaynexus/OneiOS/commit/9f6dc3825f231985bfb0978a5397a58249f7c732)
  reported 2,328 ms on receipt and 3,951 ms after about 1.6 s. Channel 6,
  flags `0xa`, −65 dBm and `0x1431` indicated 20 MHz 2.4 GHz ESS.
  Twenty scans returned 7–25 networks without request 20. Neither fixing
  timestamps nor returning 63 channels ensured auto-join.
- Set PHY at `0x8e0` from band, rates and capabilities. Bits for 11a/b/g,
  HT, VHT and HE are `0x2/4/8`, `0x10`, `0x80` and `0x100` respectively.
  Simulation returned `0xc` for 2.4 GHz. A zero PHY was never confirmed
  as the rejection cause.

After `OW_HELLO`, `OW_CHANNELS` sends up to 128 enabled channels from a
split nl80211 `GET_WIPHY` dump (38 simulated). Honor indoor, passive,
radar and width restrictions. Supported channels mark DFS with `0x100`.
Before the host list, use the built-in list. Request 207 has a 10,016-byte
reply with a 16-bit count at `0x0c` and storage for 400 channels.

| Field for channel index i | Offset |
| --- | --- |
| Number, indoor-only, DFS, passive | `0x32e+i`, `0x4be+i`, `0x64e+i`, `0x7de+i` |
| 40 MHz, 80 MHz, bitmap (unused), 6 GHz | `0x96e+i`, `0xafe+i`, `0x12d0+4i`, `0x1aa0+i` |

Band number is 1 for 6 GHz, otherwise 0 below channel 15 and 3 above 14.
`wifid` retries busy, refused or `-3905` six times at 500 ms. The auto-join
channel limit changed from 3 to −1 (unlimited) with the full list.

## Slow pages after DHCP

[On runtime 0.1.18](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/hardware-wifi.md#L594-L658)
with hosted 0092, DISCOVER took 11 s after association and REQUEST 2.6 s
after OFFER. Guest CPU reached 800%, host 700–735% of 800%, with 7–13
frames/s per direction. The empty iOS log left DNS, captive checks and
retransmissions unresolved.

**Separate other clients' DHCP.** REQUEST has zero `yiaddr` and includes
option 54 only in SELECTING (RFC 2131 `4.3.2`). Broadcast INIT-REBOOT or
REBINDING can resemble `0.0.0.0 from 0.0.0.0`. RENEWING is unicast.
Compare `chaddr` with `en0` before alleging a retry. Count foreign requests,
log the first separately to preserve the 16-line budget and inspect the
10-second frame and DHCP totals. A changed station MAC can yield a new lease.

### Identify drops

[`cbf97ea`](https://github.com/akshaynexus/OneiOS/commit/cbf97ead071d25db919e6a9a8263147d92912463)
moved 421,751 frames (605.3 MiB) to iOS in a minute. Uplink losses were
70, 1,624 and 112 frames in successive samples (`EAGAIN`). There were
13 receive errors (`EINVAL`) in four minutes. Signal events reached 4
then 8. Compare `wifi: 60 s:` and final `wifi: closed` counters with
[the original trace](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/hardware-wifi-history.md#L9-L73) and current [switches](switches.md).

| Counter or symptom | Mechanism and reversal for controlled comparisons |
| --- | --- |
| Guest ring full | Wait on a guest kick up to 20 ms for data or 50 ms for control. A response produced on the guest's own TX never waits. `wifi-ring-wait=0` drops immediately. |
| Send buffer full | [Ordered queue](../runtime/bridges/wifi/uplink.rs) holds up to 256 frames for 20 ms. An eventfd wakes the worker for `POLLOUT`. The next TX can flush earlier. Compare waits, successful sends, longest wait, expiry and full-list drops. `wifi-send-wait=0` drops on `EAGAIN`. |
| `ENOBUFS` or repeated socket errors | Check the interface queue and actual socket sizes. [Current requests](../runtime/bridges/wifi/wlan.rs) are 8 MiB RX, 4 MiB TX, doubled by Linux subject to limits. `wifi-buffers=0` uses kernel defaults. Consume `POLLERR` even without `POLLIN` to avoid spinning. |
| Five-second stalls every 35 s | Scans took 5.2–5.4 s. Try low-span and priority `0x101`, priority `1`, then `0` on unsupported or invalid flags. The phone accepted only `0`. Default `wifi-joined-scan=cache` reuses the whole successful list up to 120 s without aging it backward. `low` bypasses cache, `plain` also clears flags. |
| Frozen bars | Check [event 39](../kernel/patches/oneios-hosted/net/README.md#station-requests-and-signal) and the `15+` bucket. CoreWiFi requires 592 bytes including CCA fields at `0x12/13`. `oneios-wifi-rssi=0` suppresses updates. |

### Aggregated UDP

The S24 Ultra's Linux 6.1 kernel under One UI could not describe UDP aggregation to
`AF_PACKET`. `EINVAL` loses the frame before userspace. Qualcomm FISA is
one possible source despite GRO being off. Linux 6.2+ can expose UDP_L4
(type 5 after masking ECN) up to 64 KiB. The [segmentation code](../runtime/bridges/wifi/frames.rs)
derives from YumikoHayamato/OneiOS `01a98305` after 15% loss in take17.

- Split even when two datagrams together fit the link. Each payload uses
  `gso_size` except a short tail. Recompute UDP length and pseudo-header
  checksum (zero becomes `0xffff`), IPv4 length, incrementing ID and checksum
  or IPv6 payload length. TCP retains its own segmentation path.
- Reject non-UDP, malformed IHL, fragments, IPv6 extensions and datagrams
  exceeding the MTU. A single short datagram can fit despite a larger
  `gso_size`. Count refused UDP/other aggregates separately from oversized
  UDP/IP/non-IP. The first eight refusals include GSO and protocol details.
- [Host cases](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/hardware-wifi-history.md#L75-L111) split 3,700 bytes into 1,252, 1,252 and 1,196,
  covering both families, zero checksum, ID wrap, VLAN and malformed frames.
  Real socket pairs exercised `EAGAIN` and ordered recovery. Verify
  `M of them UDP` and few `UDP aggregated not cut` on a capable device.

## Repeated scans and typing latency

[Simulated Wi-Fi](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/hardware-wifi-history.md#L463-L564) showed `locationd` initiated all 116 scans
while unassociated, even with `BigSwitch 0`. It lacked an offline fix and
asked for channels 1/6/11 then 2–13 about 100 ms later, every 6 s.
Eight-second guest reuse with a 20 ms delayed completion reduced 20 scans/min
to five fresh plus 15 reused, preserving 20 completions and 40 record reads.

- Only a client with a pending async scan reads through `EIO` on event 10.
  Other subscribers see the event without data. Hosted XNU keeps eight
  thread cursors with LRU eviction, released at `EIO` and reset on completion
  of a new scan. Invalidate reuse on timeout, failure or power-off.
- Merge pending requests, reject no-radio scans with `ENETDOWN` and send
  `POWER_CHANGED` and `OW_POWER` only on a real transition. Compare
  `scans asked`, `reused`, `refused`, per-process reads and power changes.
  Duplicate `__WiFiManagerClientAddDevice` errors can reflect overlapping
  attachment and reconnect lists for one interface.
- `3233fed` showed Preferences at 106–111%, backboardd at 30–50% and
  keyboard at 18%. All 706 HID events arrived, latency 0.4–0.7 ms.
  The 724 table signposts, 493 gestures, 17 duplicate attachments, eight
  Sharing replies and 63 scans did not establish a redraw loop.
  `8644ae9` still used 102–110% in every text field with reuse enabled.
  Check [Core Haptics startup](hardware-haptics.md#server-preset-and-dsp-failures)
  for the per-key stall.
