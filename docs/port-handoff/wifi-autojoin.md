# Native Wi-Fi auto-join

iOS controls association. The bridge starts disconnected, imports no
Android networks and respects disconnect, forget, power and Auto-Join.
A completed radio scan alone cannot establish what CoreWiFi accepted.

## S26 Ultra on 24C69

In [#623](https://github.com/akshaynexus/OneiOS/issues/623), SM-S948B on Android 17 and 0.1.121 reported unsupported
Apple80211 request 390 before 17 scans of 7–10 networks with no join.
The report lacks raw records and wifid’s decision.

- End the empty background batch (390) with Darwin `EIO` (5) like
  [iDroid](https://github.com/tiann/iDroid/commit/d0164e724a70c95b6572281a09f2d697e2cabe48). The old replay returned `EOPNOTSUPP` (102).
  Leave the [foreground reader](../../runtime/ikernel/PORTING.md#wi-fi-scan-generations)
  intact and avoid rebuilding en0 interfaces and routes per live result.
- 24C69 allocates 2,280 bytes including up to 2,048 bytes of information
  elements at offset 140. Both 1,024-byte limits cut a test RSN element
  starting at 1,018. Keep complete elements only. A malformed tail or short
  buffer stops at the last boundary. A short header cannot advance the cursor.

## Scan age

[CoreWiFi](../hardware-wifi.md) subtracts TIMESTAMP (`0x8d0`) from
Darwin continuous nanoseconds. A host socket fixture used
`CLOCK_MONOTONIC_RAW` uptime of 304,131 s with a one-second-old guest,
placing the record in the future.

- [xnuhost](../../runtime/xnuhost/src/ikernel_host/net_uplink.rs) adds time since dump on every GET_SCAN page. Reuse advances
  generation without resetting stored ages. The ordinary window is 8 s,
  extending to 120 s for joined wildcard scans in cache mode. A missing
  nl80211 age starts at dump. Saturate at `u32::MAX - 1` and reserve
  `u32::MAX` for unknown.
- [iKernel](../../runtime/ikernel/src/wifi.rs) samples [guest absolute time](../../runtime/ikernel/src/commpage.rs) on receipt (24 MHz,
  125/3 ns per tick, zero continuous offset). Subtract wire age once,
  flooring TIMESTAMP at boot. AGE (`0x84`) carries the full millisecond
  age plus time since receipt, saturating at field width. Unknown legacy
  age starts at receipt. CURRENT_NETWORK has age zero.

## Validation

[S24 Ultra Boot 35](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/wifi-autojoin.md#evidence-before-the-fix) had eight scans
without join. Boot 36 had four before joining and received DHCP about
15 s later. Neither log shows what triggered selection.

```sh
bash runtime/ikernel/test-host.sh -- wifi::tests bsd_if::tests
cargo test --locked --manifest-path runtime/Cargo.toml -p xnuhost --lib ikernel_host::net_uplink::tests
```

Host tests cover paging, event sockets, both BSD sizes, foreground results
between empty batches, simulated 27.3 association, reuse delay and saturation.
A 59 ms startup exposed the need to subtract the fixture’s 125 ms from both
guest bounds with a floor of zero. Device impact remains unverified.

For an approved [paired update](../build/v54.md#choose-the-component),
keep iOS Data and a known Auto-Join network in range. Leave Settings and
Control Center untouched. Check `first SCAN_RESULT delivered`, wifid’s
`Found matching network` if available, `first JOIN request`,
`join done: associated` and `DHCP lease`. Repeat after return with
cellular enabled. Test [manual controls](wifi-control-center.md)
separately. Keep network identifiers private.
