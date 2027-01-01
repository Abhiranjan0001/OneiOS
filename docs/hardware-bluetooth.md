# Bluetooth controller and pairing

[Hardware bridges](hardware.md) · [Device coverage](../README.md#devices) · [AirDrop](airdrop.md)

## 4. Bluetooth

Check the engine and OS build on the [existing installation](../CLAUDE.md#existing-phone-installations).
The vendor HAL owns power, UART and firmware. Finding the service, starting
the controller, discovering a device, pairing and playing media are separate
milestones. Keep Bluetooth addresses, peer identities and raw logs private.

### Native iKernel accessory pairing

1. On an authorized phone use `oneios-tool phone status` and `oneios-tool phone log`.
   Compare guest `bt: sk init ok` with host `bt: init ok`, the first 32
   forwarded commands and their responses. Check disconnect summaries for
   shorter sequences. Locally completed commands have a `*` in guest traces.
2. Check incoming LE reports, then use Settings → Bluetooth to pair a
   consenting test accessory. Record pairing, disconnect, reconnection and
   media routing independently. Test backgrounding and reopening Settings
   after a power change. Preserve the user's settings and pairing records.
3. For guest evidence, [pull logs](../tools/oneios-tool/commands/phone.md)
   with `oneios-tool phone pull-log DIR --native` on iKernel, or omit
   `--native` for hosted XNU. Search decoded text for `bluetoothd`,
   `StackManager`, `BlSt PoweredOn`, `fStackStarted:1` and restart reasons.
   For a local archive use `oneios-tool ioslog show SOURCE --boot last --proc bluetoothd`.
4. On [normal return](../oneos/recovery.md) verify Android regains the HAL,
   its previous power state and accessory connection. If startup fails,
   identify the last successful command before making a change.

S24 Ultra Boot 23 recorded advertisements only. It established neither
pairing nor audio. Current native iPhone [firmware policy](guest-services.md#native-discovery-and-system-services)
restores `cloudpaird` on demand for MagicPairing, AudioAccessoryServices and
HearingModeService. The separate `com.apple.accessibility.heard` daemon stays
disabled to avoid polling absent hearing-aid routes. Manual pairing, the
AirPods setup card and cloud synchronization have distinct prerequisites.

### Native Bluetooth H4 callback on 24C69

S24 Ultra [#646](https://github.com/akshaynexus/OneiOS/issues/646) recorded
17 null calls from `bluetoothd` with link register `0x100318218`.
[#645](https://github.com/akshaynexus/OneiOS/issues/645) showed the same
fault after controller startup. The [loader](../runtime/ikernel/src/loader.rs)
checks the selected slice's H4 table and exact dispatcher before skipping
the absent optional power-off callback. It preserves an implemented callback,
the normal close and all other traffic.

The local executable passed the host check. From `runtime/ikernel` with
the matching private slice, run
`ONEIOS_TEST_BLUETOOTHD_24C69=/path/to/bluetoothd cargo test --locked h4_callback`.
Check `bt: guarded absent H4 callback (24C69)`, Settings responsiveness,
discovery and absence of repeated HAL restarts on the phone.
[Interrupted initialization](native-services.md#settings-and-bluetooth-power-changes-on-24c69)
also cancels when the control disconnects.

### Native Bluetooth startup without host flow control

[S25 FE #621](https://github.com/akshaynexus/OneiOS/issues/621) showed
12 sessions ending after 22 commands through LE Set Default Subrate
(`0x207d`). iOS 27.3 checks Host Buffer Size next. The missing command mask
leaves the cause and any effect on SpringBoard unresolved.

Only when *both* host flow commands are absent, [iKernel](../runtime/ikernel/src/bt.rs)
handles valid Host Buffer Size (`0x0c33`, seven parameters) and flow-off
(`0x0c31`, zero) locally. Enabling returns Unsupported Feature (`0x11`).
Either advertised command keeps the controller path. Simulation covers the
fallback. Check `0c33*`, `0c31*`, discovery and progress past command 22.

### Native Bluetooth startup and Settings on SM-S918U1

In [#469](https://github.com/akshaynexus/OneiOS/issues/469) on 24C69, 41
sessions disconnected after 25 forwarded commands. Preferences later hit
a 105 s exit watchdog at a CoreBluetooth XPC barrier. The capture omits
the last reply and cannot link the failures conclusively.

If Write Default Erroneous Data Reporting (`0x0c5b`) is absent or rejects
a valid 0/1 with status `0x01`, `0x11` or `0x12`, retain the setting locally
for readback (`0x0c5a`). Other failures and malformed requests remain errors.
Host tests use a rejecting controller. Verify progress past command 25
without a Preferences `WatchdogEvent: process-exit`. Expect `0x0c5b rejected`
only on a rejecting controller.

### Spatial Audio and Smart Routing

The native [24C69 loader checks](../runtime/ikernel/src/loader.rs) require an
available Bluetooth bridge, the target executable, OS build and SHA-256
matches for the exact instruction sequences in its private mapping.

| Target | Compatibility behavior |
| --- | --- |
| `/usr/sbin/bluetoothd` | The six-instruction feature-1 check otherwise excludes `APPLE_VIRTUAL` (6000) outside [12, 2000), [3000, 4000) and [5000, 6000). Retain the phone check and allow the virtual chipset. The previous AirPods Max response was unsupported (108). |
| `/usr/libexec/audioaccessoryd` | For Phase 3 Smart Routing, both cloud-device count tests accept ≥1. Without hardware NAC, IDS may count only one even with a Mac and phone on the TiPi AACP link. Keep HSA2 and paired-device capability requirements. |

[Host and SM-S928B evidence](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/hardware-bluetooth.md#L610-L628) includes exact-match tests
against both executables. The S24 Ultra logged a fetched Spatial Profile
without error, global spatial mode `1,1`, head tracking `3` with `newHT:1`
and `smartRoutingCapable`. Confirm actual routing, personalized playback,
head tracking and Dolby Atmos separately. The built-in speaker's 16-channel
SpatializationManager path is independent.

## HAL selection and ownership

[`bluetooth=auto`](../runtime/bridges/bt/hci_hidl.rs) probes HIDL 1.1 then
1.0 on `/dev/hwbinder` (results 11, 10). Only if unavailable does it try
`android.hardware.bluetooth.IBluetoothHci/default` on `/dev/binder` (20).
`bluetooth=hidl` forces the HIDL path. `bluetooth=sim` supplies a test
controller. Never take the live HAL from Android's Bluetooth app for a
diagnostic check. [Bridge checks](../runtime/bridges/README.md) require
separate authorization.

| Hardware | Verified interface |
| --- | --- |
| S24 Ultra, WCN785x `hamilton` | `bt_kiwi` / `qcom,kiwi` with reset, SW control and five supplies (`e3q_eur_openx_w00_r09.dts`). [QTI service](https://github.com/samsung-sm8650/android_device_samsung_sm8650-common/blob/48c66f6543b31784fce4e7d23ea855897f18ce6e/proprietary-files.txt) `vendor.bluetooth-1-1-qti` registers `android.hardware.bluetooth@1.1::IBluetoothHci/default` and 1.0 beside Samsung `ISehBluetooth` 2.0. |
| A56 SM-A566E, Android 17, Exynos s5e8855 | Stable AIDL `android.hardware.bluetooth-service.default` beside Samsung `ISehBluetooth`. HIDL alone gave `Broken pipe`. See the [hosted iOS 16.5 case](#hosted-galaxy-a56-on-ios-165). This evidence confers no official A-series iKernel support. |

The address reader accepts six raw bytes or text terminated by EOF or
NUL. The S24 Ultra's `/mnt/vendor/efs/bluetooth/bt_addr` has 17 characters
and a trailing NUL (`system:bluetooth`, 0660, `bluetooth_efs_file`).
An unreadable or all-zero file uses a fallback address. An early
`marconi-bt` all-zero report refers to the first Apple-specific lookup.
Check the subsequent `bluetooth` node before diagnosing the address.

A static Binder client uses separate callback and ordered caller threads.
A 512-packet queue avoids blocking the guest while holding the bridge lock.
The callback can precede the send reply. Binder death or missing
`initializationComplete` after 15 s fails the controller. Check service
lookup permissions and callback `call`/`transfer` under SELinux enforcing.
Preserve policy. A later open can retry a failed controller.

- [HIDL](../runtime/bridges/bt/hidl_parcel.rs) uses `IServiceManager::get`,
  `initialize_1_1` or `initialize`, strong binders and scatter-gather
  `hidl_string`/`hidl_vec<uint8_t>` objects. Callbacks also answer
  `interfaceChain`, `interfaceDescriptor` and ping.
- [AIDL](../runtime/bridges/bt/aidl_parcel.rs) uses `getService` (1), checks
  descriptor and version, and places byte arrays inline (packet limit
  `0xffff`). Use VINTF stability `0x3f`. Answer descriptor, ping,
  `getInterfaceVersion` (`0x00ffffff`, 1) and `getInterfaceHash`
  (`0x00fffffe`, `f0eb2eb6d3b970cef8fb1b6e22c4ec39a4da5119`).
- On AIDL, close the previous session before initialization because the
  HAL can still be processing Android's client death. Try `SYST` then
  `VNDR` on `BAD_TYPE` or `PERMISSION_DENIED`. Retain the accepted header.
  Log unrelated close failures and still attempt initialization. Reply
  to an expected `ALREADY_INITIALIZED` (1) callback before queueing one
  close and retry. A second failure ends this open. Ignore late replies.

| Stable AIDL v1 direction | Transaction IDs in declaration order |
| --- | --- |
| Host → HAL | 1 close, 2 initialize, 3 ACL, 4 command, 5 ISO, 6 SCO |
| HAL → host | 1 ACL, 2 event, 3 initialization (0 success), 4 ISO, 5 SCO |

The AIDL port derives from Musicalista/OneiOS-A56 `26a2276` and ownership
handling from SuperManzDev/OneiOS `63272210`. [Binderfs tests](../runtime/bridges/tests/test_hidl_binder.rs)
cover HIDL and AIDL services, synchronous callbacks, nested buffers, RESET,
Read BD_ADDR, 8- and 5,000-byte ACL, SCO/ISO, token fallback, stale and busy
ownership, death, absent service and timeout. Confirm on the target HAL.
Test overrides are `ONEIOS_HWBINDER`, `ONEIOS_BINDER` and `ONEIOS_BT_INIT_TIMEOUT_MS`.

## H4 and Skywalk

iOS 27's `BM3UART` opens `/dev/btwake`, finds `com.apple.uart.sk.bluetooth`
via `CTLIOCGINFO` and connects. Set the channel specification
(`0x800c5414`, buffer size and TX/RX slot counts), read it (`0x400c5413`)
and obtain the channel UUID (`0x40105412`). The termios options are
`0x80487414` and `0x40487413`. Older clients can use `com.apple.uart.bluetooth`,
`/dev/uart.bluetooth` and `/dev/cu.bluetooth`.

The [native link](../runtime/xnuhost/src/ikernel_host/bt_link.rs) uses
`<scratch>/bt.sock`, a stream of H4 packets up to 4,096 bytes each.
Header sizes include the indicator. Commands (`01`) and SCO (`03`) have
four-byte headers, events (`04`) three, ACL (`02`) and ISO (`05`) five.
Lengths are one byte except ACL (16-bit little-endian) and ISO (low 14 bits).
SCO travels through the HAL. A2DP uses ACL. ISO requires HIDL 1.1 or AIDL.

1. Open the HAL on client connection and consume the internal Reset
   completion before forwarding. Allow 1.5 s for reset. On disconnect
   attempt reset within 250 ms, sharing a pending reset. Watch hangup while
   opening. Refused commands end the session so another client can reconnect.
   Stop wakes the worker, closes the HAL and unlinks `bt.sock` and `bt.mac`.
2. The [guest](../runtime/ikernel/src/bt.rs) implements Skywalk calls 510–514
   and schema 19 (XNU 12377, 24B156) with slot and UPP packet-pool layouts.
   A control owns its UUID independently of reused Android descriptors.
   Mark the channel inactive before waking readers, retain its mapping until
   close and reject a late open from a replaced owner.
3. Publish successful TX slots on partial failure. Retry at the failed
   slot. [iDroid's ring change](https://github.com/tiann/iDroid/commit/93ea84aa)
   has 20 host cases covering errors and order. When a direct mapped read
   empties the ring and queue, drain the stale wake byte under lock before
   rearming. Preserve EOF on disconnect.

### Reset and controller state

[Host HCI](../runtime/bridges/bt/hci.rs) tracks handles on successful
`0x03`, `0x05` and LE Meta `0x3e` subevents `0x01/0x0a/0x29`. Discard
diagnostic ACL on inactive handle zero. Native forwarding additionally
rejects ACL for any inactive handle. Retire links and transient LE state
only on successful Reset (`0x0c03`) Command Complete or close. Rejected
reset preserves handles, queued advertising changes and native guest
flow-control, reporting and duplicate-filter state. The hosted C shim
clears its separate `dup_bypass` flag on **submission**.
[Reset reference](https://github.com/brunostjohn/ios-on-switch-lmao/commit/ef11d78)

Apple/Broadcom commands (OGF `0x3f`) never reach Qualcomm hardware.
Opcodes `0xfc48`, `0xfc00` and `0xfc14` have chip-specific baud, firmware
and address meanings. In virtual mode respond locally with successful
Command Complete and no parameters. Keep `Simultaneous_LE_Host` zero on
`0x0c6d` and normalize the associated response and disallowed (`0x0c`)
`0x2007` response. Read the supported-command mask via `0x1002`.

### Native BLE duplicate-filter bypass in `APPLE_VIRTUAL` mode

With `kern.hv_vmm_present=1`, `bluetoothd` selects chipset 6000.
`addScanFilterByUUID` failures for `FE25`, `FEAA` or `FCA0` indicate
service UUIDs and missing vendor offload. The virtual profile uses software
filtering and issues no Broadcom `0xfce2` subcommand `0x1e` to evict
duplicate addresses.

- iKernel clears `Filter_Duplicates` on scan-enable `0x200c/0x2042` in
  virtual mode or with legacy `dup_bypass`. The hosted shim requires that
  legacy flag. Otherwise WCN785x can suppress changed payloads at one
  private address and advertising type. Check continuous AirDrop `0x05` and
  Find My `0x004c/0x12` reports across scan restarts and look for
  `Lost BLE device`. Test [AWDL discovery](hardware-airdrop.md) separately.
- Both native 512-frame RX queues discard advertising reports
  (`0x3e` subevents `0x02/0x0b/0x0d`) before command, link or data traffic.
  [Coexistence limits](../drivers/bluetooth/oneios_bt_coex.h) cap passive/active
  scan duty at 10/20% on 2.4 GHz and 25/33% with AWDL on other bands.
- If `0x2041` returns `0x01` or `0x11`, [legacy scan fallback](../runtime/bridges/bt/le_scan.rs)
  translates `0x2041/42` to `0x200b/0c` and maps replies back. Enable LE
  report bit 1 and convert legacy reports to extended subevent `0x0d`.
  Coded PHY and scan duration are unavailable. Remember controller refusal
  across close. This adapts iOSPlus10 laurel patch 9012.

### WCN785x advertising failures on 24B156

[S24 Ultra boots 10 and 11](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/hardware-bluetooth.md#L554-L566) recorded 1,092,652 log lines,
8,274 `STATUS 718` retries, 9–11% idle CPU, about 2,690 channel syncs per
30 s and 12,447 invalid handle-zero ACL messages. After the 978 s private
address timer, five of five advertising starts succeeded.

`bluetoothd` cached a random address for handle 0 before creating that set.
WCN785x rejected `0x2035` with `0x42`. Parameters `0x2036` with random
own-address type and data `0x2037` then reached enable `0x2039` without a
valid address, causing `0x12` (Bluetooth Core 7.8.52 and 7.8.56).
[`le_adv.rs`](../runtime/bridges/bt/le_adv.rs) tracks acceptance per handle.
After successful `0x2036` or v2 `0x207f` replay an unapplied address before
returning the parameters completion. Swallow the replay completion and
prepend `0x2035` at enable if still outstanding. Host tests cover ordering,
public addresses and rejected resets.

## Hosted XNU transport

The [driver](../drivers/bluetooth/oneios_bt.c) derives from iOSPlus10
`2600-laurel-bluetooth-wcn3990.patch`. [Skywalk](../drivers/bluetooth/oneios_bt_sk.c)
adapts [UniXNU/QcaBluetooth](https://github.com/UniXNU/QcaBluetooth)
`986d631`, `qbt_transport.c` (APSL-2.0, daimile2 and contributors).
The PID-bound kernel pipe defaults to 2,048-byte buffers and 16 slots each
way. Complete TX slots enter an 8 KiB FIFO. The pump wakes on demand and
checks every 20 ms only while bytes await the client, saving 50 idle wakes/s.

- The [loader](../runtime/loader/src/machine.rs) publishes `/bluetooth`.
  With the HAL, xnuhost supplies encoding 1, speed 3,000,000 and the address.
  [Hosted 0087](../kernel/patches/oneios-hosted/notes-services.md#bluetooth-power-and-transport-0087)
  selects encoding 10 for VM power init and `BT_HCI_TRANSPORT=H4:POSIX`
  for HCI on each `/usr/sbin/bluetoothd` exec. Preserve an existing value.
- Validate `oneios-bt-hci=TRANSPORT:DRIVER[:/dev/...]` against the
  [name tables](../drivers/bluetooth/oneios_bt_env.h). Invalid values fall
  back to H4/POSIX. `oneios-bt-hci=0` restores the original encoding and
  iOS 16 reply table. `oneios_bt=0` hides the nub and refuses connections.
- Check `transport up` after root mount, `oneios-bt: bluetoothd gets`,
  kernel control lookup, Skywalk connect, `OB_HCI_OPEN`, HAL initialization,
  `OB_HCI_STATE` ready and Reset status 0. `OB_CH_HCI` message type carries
  the H4 indicator. Disconnect frees the client and pipe and closes the HAL.
  [The transport](../drivers/bluetooth/oneios_bt_ios.c) leaves in-band
  sleep, rails, firmware and UART changes to the HAL.

### Interpret 24A446 failures

| Observed failure | Interpretation |
| --- | --- |
| [`c1223f8`](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/hardware-bluetooth.md#L308-L343), `PowerState:3 managerState:2`, `fStackStarted:0`, no `/dev/btwake` | In a VM chip init requires transport 10. H4 encoding 1 alone fails before opening the HAL. Power initialization may never be requested in simulation. |
| `9f6dc38`, 18 PIDs, 1,200 s launch throttle | Keep `bluetoothd` out of `owner-hide-vmm`. With VM hidden the iPhone18,2 product and H4 combination likely left the chip null (`SIGSEGV` at `0x350`). Its original tree specifies Apple PCIe encoding 9. |
| [`3233fed`](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/hardware-bluetooth.md#L345-L424), 128 sends, 116 events, exit 1 after 56 s | Encoding 10 without the HCI override invokes the in-process `BTVCHciManager` simulator over `_btvc._tcp`. “No completion function” means an optional block was absent. The exit cause remains unknown. Check fatal restart, filter accept list, policy and VSC messages. |
| [Simulated APFS stalls](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/hardware-bluetooth.md#L294-L307) | Three early boots blocked on `IOBSD` with busy `IOResources`. Starting the transport after mount reduced exposure but did not resolve the race. No equivalent phone failure recorded. |

Avoid `bt-transport-override`. The last matching word with a value below
13 wins, even if prefixed. A value other than 10 breaks VM power init.
[Transport choices and verification](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/hardware-bluetooth.md#L424-L517) include the 24A446
selector tables, older BlueTool behavior and prelink checks. For headset
failures also verify BTAudioHALPlugin loading and nonblocking iAP PTY
behavior against iOSPlus10 `docs/laurel_sprout/bluetooth.md`.

### Hosted Galaxy A56 on iOS 16.5

[Issue 73](https://github.com/akshaynexus/OneiOS/issues/73) on 20F66,
0.1.24 recorded 29 `bluetoothd` crashes about 10 s apart despite AIDL
availability. Unlike 24A446, its chip factory lacks the VM profile. A
missing `/product product-id` left MobileGestalt without a match and
caused a null read at `0x260`. [The iPhone X identity](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/hardware-bluetooth.md#L518-L553)
selects chip 15. Verify product lookup, no trap and a client open.
BlueTool `RunBuiltinScript` for Broadcom initialization may still fail.
Check its result before attributing a restart to the transport.

## S24 Ultra Boot 32 Bluetooth and idle load

A direct Skywalk read consumed packets without explicit RX sync. Level
triggering kept waking two `bluetoothd` threads on channel 14. The kqueue
counter on fd 17 exceeded four million despite sparse LE traffic.
[Boots 32 and 33](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/hardware-bluetooth.md#L630-L675) bracket the stale wake-byte fix.

| Measurement | Boot 32 | Boot 33 |
| --- | ---: | ---: |
| `bluetoothd` CPU in one second | 808.84 ms | 0.621 ms |
| Context switches in that sample | 20,607 | 6 |
| Guest and helper AOD CPU, excluding recovery watchers | 126.3% | 20.5% |
| Return to One UI | 72 s, enforcing | 69 s |

A two-second Boot 33 repeat used 1.125 ms with continued LE reports.
The AOD windows differed. Pairing and the physical return chord remained
unverified. Recovery watchers separately measured 63.5% of one core on
Boot 31 and 13.7% on Boot 32 with both volume devices active.

### S24 Ultra controller and subscription checks, Boot 33

See [panel, temperature and dimming evidence](hardware-power.md#s24-ultra-idle-measurements)
and [post-return SIM status](hardware-radio.md#identifying-the-mobile-data-slot).
