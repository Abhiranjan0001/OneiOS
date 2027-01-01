# S24 Ultra Wi-Fi association after boot 41

[Boots 40 and 41](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/boot41-bssid.md#phone-evidence) joined the same WPA2 network
at 5220 and 2422 MHz respectively on SM-S928B 24B156. Compare actual
bands before interpreting Safari results. The bridge once used the
requested BSSID to look up security information but omitted it from
supplicant selection. The logs cannot identify the requested AP.

## Selection and roaming

1. For native `join_selected`, prefer a recent explicit unicast AP on
   any band. For wildcard personal security, prefer the strongest fresh
   5 GHz AP at −65 dBm or better matching the strongest result’s parsed
   security. Leave fresh 6 GHz, weak, open, enterprise, ambiguous and
   invalid cases to the supplicant. See [PMK and transition-network
   handling](../hardware-wifi.md#native-wi-fi-join-results). Hosted join is separate.
2. Set the transient network BSSID immediately before selection. The S24
   Ultra [frozen v2 network interface](https://android.googlesource.com/platform/hardware/interfaces/+/refs/heads/main/wifi/supplicant/aidl/aidl_api/android.hardware.wifi.supplicant/2/android/hardware/wifi/supplicant/ISupplicantStaNetwork.aidl) ([version hash](https://android.googlesource.com/platform/hardware/interfaces/+/refs/heads/main/wifi/supplicant/aidl/aidl_api/android.hardware.wifi.supplicant/2/.hash)) and [v3](https://android.googlesource.com/platform/hardware/interfaces/+/refs/heads/main/wifi/supplicant/aidl/aidl_api/android.hardware.wifi.supplicant/3/android/hardware/wifi/supplicant/ISupplicantStaNetwork.aidl)
   use transaction 53 for `setBssid(in byte[] bssid)` with no hint method.
   The [StaNetwork implementation](https://android.googlesource.com/platform/external/wpa_supplicant_8/+/refs/heads/main/wpa_supplicant/aidl/vendor/sta_network.cpp) requires six bytes. Zeros release
   the restriction. Missing method keeps automatic selection.
3. Release before DHCP so roaming can proceed. Cancel, leave and errors
   clear the pin before removal. Binder callbacks only update state and
   emit events.
4. After six seconds without authentication, `try_unpin_and_reselect`
   can clear and reselect the same network once within the original
   deadline. Preserve security without copying credentials. Authentication,
   rejection, completion or failed clearing stops fallback.

## Boot 42 validation

On S24 Ultra automatic join chose 5220 MHz at −32 dBm. Logs showed
selection, completion, release, then lease. RX/TX PHY rose from 520/866
to 866/866 Mbps. Both receivers appeared in AirPlay browse. A physical
roam and timeout fallback remain unverified. Use `oneios-tool phone wifi throughput`
to check actual frequency. Keep names and AP addresses private.

[PR 275](https://github.com/akshaynexus/OneiOS/pull/275) tested Binder parcels, callbacks, security plans, release,
fallback and errors with a stand-in sender. Run
`cargo test --locked --manifest-path runtime/Cargo.toml -p onebridges --lib wifi::`.
Restore the previous runtime to roll back without changing guest Wi-Fi settings.
