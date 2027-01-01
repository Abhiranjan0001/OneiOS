# Boot 44 Wonder channel programming

The [S24 Ultra pre-fix captures](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/boot44-wonder.md#what-the-s24-ultra-reported)
used 64 MiB [LAN downloads](boot42-lan.md) with Wi-Fi at both ends.

| State | Mbps | TCP retransmissions | Timeouts | Recovery |
| --- | ---: | ---: | ---: | ---: |
| One UI | 271.15 | 0 | 0 | 0 s |
| One UI repeat | 183.86 | 21 | 0 | 0 s |
| Native before Wonder | 122.85 | 6 | 0 | 0 s |
| Native with Wonder | 7.35 | 2,397 | 35 | 54.282 s |

Both opens targeted station frequency 5220 MHz. First close reported
2,941 transmitted actions, no receive, 170 retunes and zero retune
errors. This correlates with stalls without locating the RF channel.

## What 2437 MHz means

The [p2p reader](../../runtime/bridges/wifi/p2p.rs) got 5220 MHz station and 2437 MHz monitor from
`NL80211_ATTR_WIPHY_FREQ` in GET_INTERFACE. It listed vendor subcommand
9 without calling it. Linux [initializes the monitor channel](https://github.com/torvalds/linux/blob/v6.1/net/mac80211/main.c#L1000-L1020) from the
first enabled entry. The [mac80211 channel getter](https://github.com/torvalds/linux/blob/v6.1/net/mac80211/cfg.c#L3809-L3840) reads soft MAC state.
Samsung’s [published channel list](https://github.com/samsung-sm8650/opensource/blob/6be2ff6f6c27/vendor/qcom/opensource/wlan/wonder/band_config.c#L4-L10) starts at 2437 MHz. Its
[configuration callback](https://github.com/samsung-sm8650/opensource/blob/6be2ff6f6c27/vendor/qcom/opensource/wlan/wonder/mac80211.c#L622-L628) logs changes. [vendor SET_FREQUENCY](https://github.com/samsung-sm8650/opensource/blob/6be2ff6f6c27/vendor/qcom/opensource/wlan/wonder/nl80211_ven_cmd.c#L62-L88) instead
uses Wondertap.

That Samsung source predates this phone’s hopping module. Google’s
[Wonder schedule handler](https://android.googlesource.com/kernel/common-modules/wonder/+/refs/heads/android14-6.1/nl80211_ven_cmd.c#547) uses MAC TSF plus maximum switch time and
offset, so zero offset still permits delay. It drops provider return
status. The [provider interface](https://android.googlesource.com/kernel/common-modules/wonder/+/refs/heads/android14-6.1/include/wondertap.h#96) separately reports start/end times.
Neither `sched=1` nor last accepted `active_freq()` proves on-air tuning.

## Bridge contract

- With a feature setter, the [session](../../runtime/bridges/wifi/awdl.rs) falls back to direct frequency
  after failed SET_FEATURES. Reopen to renegotiate. Older providers keep
  their existing behavior.
- If both retunes fail, return the error without sending on the old
  channel. Busy unicast receives retryable completion. Re-enabling a
  running session reports its working channel since hosted state errors
  imply stopped radio.
- The [capability decoder](../../runtime/bridges/wifi/wonder.rs) reads attribute 5 as HBS per the [Wonder header](https://android.googlesource.com/kernel/common-modules/wonder/+/refs/heads/android14-6.1/wonder_ven_cmd.h#188).
  It carries no TX completion. The public ABI uses MHz, 20 MHz bandwidth,
  explicit channel role, zero-based next index and 1024 µs dwell units.

The [current adapter](../../runtime/xnuhost/src/ikernel_host/awdl_link.rs)
prefers legal startup channels 149, 44 then 6. [Whole-sequence programming](../airdrop.md)
requests 16 slots ahead of time where supported. Slot-by-slot tuning
remains the fallback.

## Validation

From `runtime/` run `cargo test --locked --offline -p onebridges --lib wifi:: -- --include-ignored`.
Before [PR 275](https://github.com/akshaynexus/OneiOS/pull/275) rejected features still sent two schedules and failed
retune reported success. Host regressions and Android checks passed.
Boot 45 included [passive radio release](boot43-awdl.md) and accepted
hopping without a reported retune error. Neither boot exercised the two
host rejection cases.
