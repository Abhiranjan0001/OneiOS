# AirDrop transport and AWDL

[Hardware bridges](hardware.md) · [Native discovery and transfer tests](airdrop.md) · [Bluetooth](hardware-bluetooth.md)

## 4a. AirDrop and AWDL

Both engines use the [portable AWDL core](../drivers/net/awdl/) with
[Wonder](../runtime/bridges/wifi/awdl.rs) for raw 802.11. The core runs in
the hosted guest kernel or in xnuhost for [native iKernel](#native-ikernel-awdl).
iOS owns sharingd, Bonjour and HTTPS. Require peer discovery and a completed
transfer in each direction before claiming AirDrop support.

On 24A446, `sharingd` at `0x1001ccac4` checked Wi-Fi, Bluetooth, receiving
enabled, no CarPlay, multicast advertisements enabled and one unlogged flag.
The VM field was diagnostic there. `SFDeviceIsVirtualMachine` required an
Apple-internal build. **wifip2pd** checks VM state separately. An early
powered-off `APPLE_VIRTUAL` controller could explain the inactive Control
Center toggle, but no tap log survived. Check [Bluetooth power](hardware-bluetooth.md#4-bluetooth)
before Wi-Fi. BLE type `0x05` supports discovery. LE advertisements alone
cannot identify a reachable peer.

### Radio inventory and receive test

Use an authorized rooted device with staged `wifictl`. Keep saved output
private because records can include network and peer addresses.

1. `oneios-tool phone wifi p2p` reads all radios and interfaces without
   creating one. `--station IFACE` selects the station for verdicts (default
   `wlan0`). Compare `--save p2p-idle.txt` with `--save p2p-share.txt`
   during an authorized Quick Share discovery in One UI. The split
   `GET_WIPHY` dump groups interleaved records by index. `GET_INTERFACE`
   includes interfaces without a netdev.
2. Find `p2p: Wonder: wiphy`, subcommands, occupancy and any `wondertap*`
   vdev. [Detection](../runtime/bridges/wifi/p2p.rs) prefers a `wonder...`
   name, else Google OUI `00:1a:11` commands, monitor capability and no AP
   mode. The OUI alone also matches Broadcom station radios. Check combinations,
   action frames, off-channel TX, remain-on-channel, NAN and P2P separately.
   Module, `physical_name`, platform, `wonder.ko` and `mosey_server` paths
   are evidence of installation only.
3. For an authorized **active radio test**, use One UI with the station
   associated, no iOS session or Quick Share holder, and a nearby consenting
   Apple peer temporarily discoverable. Run
   `oneios-tool phone wifi wonder --seconds 30 --freq 5745` where permitted.
   Accepted channels are 6 (2437 MHz, default), 44 (5220) and 149 (5745).
   Duration is 1–600 s, default 30. `--save FILE` records the stream.
   Provider init sets the regulatory domain. Use `--country CC` only for
   a verified local country when lookup fails. A conflicting value is refused.
4. Expect `wonder0` up, a vdev address, PSF or MIF counts and peer entries.
   Missing radiotap TSFT can prevent synchronization. Zero total frames
   narrows the fault to receive or filtering. Other frames without AWDL
   can mean no peer on that channel. An occupied radio requires the other
   user to release it. Retry `-EBUSY` only after connection or roam completes.
5. Require `wonder0 removed`, station restored or an identified roam, and
   final `ok`. On error, Ctrl-C, TERM or HUP the helper closes the socket,
   lowers the monitor (provider deinit closes the vdev) and deletes it.
   Ignoring SIGPIPE protects teardown after adb loss. A subsequent test
   removes a stale monitor. A previously associated station still down
   after ten one-second checks reports `-ENOLINK`. Recheck One UI
   connectivity before another attempt.

### Wonder contract

Wonder owns a mac80211 wiphy. Its monitor uses radiotap over `AF_PACKET`,
with `rx_handler` and `dev_queue_xmit` on qcacld's `QDF_PASSTHRU_MODE`
vdev (`wondertap%d`) beside the station. This differs from whole-driver
monitor mode (`con_mode=4`). The policy manager counts PASSTHRU as a
session. A shared band can require multi-channel concurrency (MCC).

| Google vendor subcommand | Meaning |
|---|---|
| 1, 2, 3 | `SET_FREQUENCY` in MHz with bandwidth, `SET_FILTER` by BSSID or frame type, `SET_FIXED_TX_RATE` |
| 4, 5 | `SET_REGULATORY` and `GET_IF_MAC_ADDR`. Wonder 1.4/1.5 offers 1–5 without schedule support. |
| 6, 7, 8 | `SET_CHANNEL_SCHEDULE_REQ`, `GET_MAC_TSF`, `GET_CAP` on newer builds |
| 9, 10, 11, 15 | Channel status, station info, `SET_FEATURES` and TX rate test where advertised |

1. Require commands 1, 4 and 5, the station and an idle Wonder radio.
   Create `wonder0` on Wonder's wiphy. Samsung requires the netdev before
   commands and cached settings **before** interface up.
2. Set the station country, frequency (20 MHz), optional HT MCS 0 rate
   (one stream, 0.8 µs) and optional BSSID filter `00:25:00:ff:94:73`.
   Unlike the diagnostic, the [session bridge](../runtime/bridges/wifi/awdl.rs)
   tries per-radio then global `GET_REG` and logs a US fallback if unknown.
   Verify the domain before relying on it.
3. Read optional capabilities and enable `CH_HOPPING` (feature 0, value 1)
   when command 11 exists. Bring up the monitor, then read the randomized
   vdev MAC. On `-EINVAL` the bridge tries the station frequency if social,
   then 2437, 5220 and 5745 MHz, skipping duplicates and the failed choice.
4. Parse TSFT, signal, frequency, FCS and frame type. Drop bad FCS,
   non-AWDL and echoes of both radio and guest addresses. Strip valid FCS.
   The [standalone counter](../runtime/bridges/wifi/wonder.rs) waits up to
   500 ms per receive and tracks up to 16 peers with best signal.

[Batch 9a on SM-S928B](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/hardware-airdrop.md#L366-L379) had `wlan0` at 5220 MHz and failed
5745 MHz enable with `-22` after 2.5–3.15 s. Wonder 1.6.4 defaulted hopping
off. `qca_cld3_kiwi_v2` rejected same-band MCC without feature bit 3
(six 400 ms retries). Batch 10b enabled hopping and received 208 action
frames and incoming Mac TCP SYNs. That was radio reception only.

### AWDL frames and coexistence

[AWDL](https://ar5iv.labs.arxiv.org/html/1808.03156) uses vendor action frames
(category 127, OUI `00:17:f2`, type 8, PSF 0 or MIF 3). Sync, election,
channel sequence, service parameters, data-path state, host, version and HT
TLVs coordinate peers. A 16 TU availability window lasts 16.384 ms.
Use master TSF, received TSFT, sequence and TX delay to schedule overlapping
windows. Data uses the AWDL BSSID with no DS bits, Apple LLC/SNAP, the AWDL
header and EtherType. The core handles A-MSDU and RFC 1042 frames, IPv6
link-local addresses and multicast Bonjour.

- [Scheduling](../drivers/net/awdl/awdl_schedule.c) activates data after two
  burst marks and extends the hold to four seconds with each flowing mark.
  Earlier four-mark, two-second behavior switched active/idle every ~2.2 s
  mid-transfer, falling from 4/16 to 2/16 slots and losing peers. A zero-MAC
  wildcard (`catspolicy`) does not earn the peer traffic slot mask.
- Service packing prioritizes AirDrop (`0xc0 07/08/09`), then `_asquic`,
  then other records, ordering PTR/SRV/TXT within each tier. Bounded
  packing retains completed records. Firmware offload supports role,
  peer, FIFO and three `TX_UNACKED` retries with Retry bit `0x08`.
  Election logs only root/follower changes. `SWITCH_AWDL_TCP_TRACE` is off.
- [BLE coexistence](../drivers/bluetooth/oneios_bt_coex.h) shapes legacy
  `0x200b` and multi-PHY `0x2041` scan parameters. Preserve lower duty
  cycles proportionally and cap shaped windows at 16 slots (10 ms).
  On 2412–2484 MHz, `ONEIOS_COEX_LE_CLAMP_2G` (2) allows 10% passive or 20%
  active. On other bands or unassociated, active AWDL selects
  `ONEIOS_COEX_LE_CLAMP_AWDL_5G` (1) for 25% passive or 33% active.
  Otherwise `ONEIOS_COEX_LE_CLAMP_NONE` (0) leaves requests unchanged. See [duplicate filtering](hardware-bluetooth.md).

### Hosted XNU transport

[OneiOSWifi](../kernel/patches/oneios-hosted/net/OneiOSWifi.cpp) sends
`OW_HELLO` on `en0`. A read-only `OW_AWDL_CAPS` reply with `capable=1`
enables Apple80211 capability bit 32. Only `OW_AWDL_ENABLE` opens Wonder.
`oneios-awdl=0` leaves a down-only interface. Virtual create, delete and
state use 94, 95 and 503. On 24A446 use `_convertApple80211IOCTLToString`
(607 pointers at `0x2d01b32f8`), since string order differs by up to 11.
The [original request inventory](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/hardware-airdrop.md#L509-L533) groups 82 AWDL names.
Other station requests include parent 97 and userspace P2P 389.
Presence in the cache does not establish support.

[OneiOSAwdl](../kernel/patches/oneios-hosted/net/OneiOSAwdl.cpp) uses
built-in IOService and IOUserClient classes to preserve `OneiOSWifi.late.o`
bindings. The AirLink client permits `wifip2pd,wifid` via
[`ONEIOS_A80211_AWDL_CLIENT_PROCESS`](../drivers/net/awdl/awdl_apple80211.h), selectors 0–5 and 7,
a 64 KiB read-only event ring (type 1), a 4 KiB writable state page
(type 2) and async wake. `IFEF_AWDL` and ND6ALT support neighbor publication
via `ifnet_notice_node_presence` with `nd6_lookup` verification.

| [OW wire](../drivers/net/oneios_wifi_proto.h) | Contract |
|---|---|
| Guest → host | `ENABLE` 6, `CHANNEL` 7, `TX` 8 on EtherType `0x88b5` |
| Host → guest | `CAPS` 21, `STATE` 22, `RX` 23, `TX_DONE` 24 with last radio TSF |
| Sizes | MTU 1560 + 40 B encapsulation = 1600 B MPDU. Older 1476 B capability uses MTU 1420. Control payload 1616 B, frame 1638 B within 2036 usable bytes of 2048 DMA. Ordinary Ethernet stays ≤1514 B. |
| Unicast | Match little-endian token at bytes 34–35. Block further sends to that peer until completion or 1.2 s after window close. Successful host sends report ACKED. `EAGAIN`, `ENOBUFS`, `EBUSY` or `ETIMEDOUT` report EXPIRED for requeue. Other errors report FAILED. |

The dedicated `oneios-awdl` worker waits on a wake pipe and radio socket,
independent of scans. A validated disable can follow 128 queued commands.
Quit takes priority. Duplicate capabilities refresh channels without
resetting the core. Explicit off clears pending start and host error.
Infra frequency and AWDL active state use lock-free reads for Bluetooth,
including before lock creation. Disable, deletion and drop close Wonder.

[Batch 10b](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/hardware-airdrop.md#L379-L404) exposed timing and IPv6 failures after reception.
Check hosted local-network policy separately.

| Symptom | Cause and correction |
|---|---|
| All 208 actions expired | Mapping WCN7851 TSFT directly moved the ~103,131 s guest clock backward by hours, exceeding the five-second stale check. [Map epochs](../drivers/net/awdl/awdl_radio.c) with a modular offset, rebase jumps over 50 ms and use current TSF for completion, then notify TX ready and rearm. |
| Nine TCP SYNs to port 8770 dropped | Adopting the vdev MAC left stale IPv6. Purge old addresses, reattach non-tentative EUI-64, post `RTM_NEWADDR` and `KEV_INET6_NEW_LL_ADDR`, update `IOMACAddress`, flush stale input and refresh the facade. |
| Local-network DROP on older XNU | [Hosted 0113](../kernel/patches/oneios-hosted/0113-necp-signing-identifier-retry.patch) evaluates standalone signing identifiers outside APP_ID. In XNU 12377.121.6 a matching DROP with flag `0x08` restores the session snapshot and retries with `check_signing_id=true`. |

### Native iKernel AWDL

With Wonder and TAP support, xnuhost creates `awdl0` before guest launch,
serves `awdl.sock` and maps the TAP MAC and scoped IPv6 address to the
radio. The AirLink ring carries sync, presence and action events with Mach
notifications. Without a usable TAP or Wonder, the capability stays hidden.
Power-off releases Wonder. Session exit also closes the TAP.
[Native routing and discovery](airdrop.md#peer-discovery) cover neighbor
ownership, split sweeps, passive release and acceptance on a second device.

### Provenance and interoperability

OneiOS uses the clean-room BSD-2-Clause-Patent C11 port from
[brunostjohn/ios-on-switch-lmao](https://github.com/brunostjohn/ios-on-switch-lmao/tree/fdf962b832)
through `fdf962b832` ([audited patches](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/hardware-airdrop.md#L267-L280)). Per-file checks
excluded GPL-2.0-only code. [Network generation](../tools/oneios-tool/crates/oneios-kernel/src/build_oneios_net.rs)
builds `liboneiosnet.a` with `ONEIOS_AWDL_IOS27=1` and omits Broadcom-only
hooks. [OWL](https://github.com/seemoo-lab/owl) (GPL-3.0) and
[OpenDrop](https://github.com/seemoo-lab/opendrop) are protocol references.

- [Google Wonder](https://android.googlesource.com/kernel/common-modules/wonder)
  and `include/wondertap.h` are GPL-2.0. [Samsung SM-S928B](https://github.com/samsung-sm8650/opensource/tree/6be2ff6f6c27)
  S928BXXU5DZDP includes Wonder 1.5, ISC qcacld provider 1.4.1 and
  `CONFIG_DRIVER_PASSTHRU_MODE=y`. S928BXXS5CZB2 and earlier lacked this
  directory. The platform driver `google,wonder-drv-v1` uses the
  `wondertap-provider` phandle and cnss2's `qcom,cnss-vendor-wlan-wonder`
  via `pld_set_vendor_wonder_priv_data`. Newer 3.x uses the auxiliary bus.
  The [provider inventory](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/hardware-airdrop.md#L59-L86) includes Broadcom, Intel and MediaTek.
- Google's Quick Share app and `com.google.android.mosey` use Binder
  `IMoseyService` → `mosey_server` → `libmosey_daemon_ffi.so`. That engine,
  signed apps and [kiwi firmware](https://github.com/samsung-sm8650/proprietary_vendor_samsung_e3q)
  are proprietary. [Nearby](https://github.com/google/nearby) (Apache-2.0)
  delegates AWDL to Apple's Network.framework on Apple hosts.
- [Xiaomi 14 PixelOS](https://github.com/YoWenhow/Xiaomi14-PixelOS-Airdrop)
  (GPL-2.0) reported two-way iOS 27.0.1 transfers with SM8650, modified
  qcacld, a cnss2 bridge and S24 Ultra firmware with Wi-Fi stopped.
  [houji](https://github.com/ha0xin/houji-airdrop) identifies
  S928BXXS6DZF2 `amss20.bin` and channel 6 HT20, one stream,
  `pt_exclusive=1`. It reports the vendor symbol on S928BXXU6EZIF.
- [Xiaomi 17 Ultra](https://github.com/midori01/XiaomiGlobalAirDrop)
  reports 5745 MHz alongside a station, Mosey's TSFT requirement and
  same-band disconnects. [S23 Ultra](https://github.com/uamind/quickshare_airdrop)
  lacked Mosey and returned `-EBUSY` on ordinary monitor retune.
  [Other provider reports](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/hardware-airdrop.md#L87-L125) do not establish OneiOS support.

### Host coverage

From the repository root, `sh drivers/net/awdl/test/run_tests.sh` covers
C11 framing, OWL/iOS capture interoperability, election, timing, services,
offload and backpressure, with sanitizers when available. Use
`drivers/tests/host.sh` for Bluetooth and `kernel/tests/host.sh` for hosted
invariants. Rust wire, radio and staging checks include the following.

```sh
cargo test --locked --manifest-path runtime/Cargo.toml -p onebridges -p xnuhost-abi
cargo test --locked --manifest-path tools/oneios-tool/Cargo.toml -p oneios-kernel net_transport
```

Use matching hosted `kernel.kc` (0113, `liboneiosnet.a` and `liboneiosdrivers.a`)
and `xnuhost` for authorized device validation. Check `ONEIOS AWDL: available`,
`awdl0 created`, `Wonder active` and `Wonder wonder0 closed` on return.
Check `sharingd` and `wifip2pd` for NECP failures and perform the
[peer tests](airdrop.md#peer-discovery).
