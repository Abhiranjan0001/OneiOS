# Native AirPlay sender clock

[Boot 41](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/airplay-ptp.md#phone-evidence-before-the-change) on S24 Ultra
24B156 reached sender clock setup after the [pairing service change](airplay-services.md).
Count activations by mobile `airplayd` once across overlapping logs.
Times use the guest clock.

| Log | Receiver | PTP selected | Pair verification success | Clock failure |
| --- | --- | --- | --- | --- |
| `ht-try1/ioslog.txt` | Home theater | 13:53:11.783 | No success line in this attempt | 13:53:22.148 |
| `tv-try1/ioslog.txt` | TV | 13:54:56.341 | 13:55:03.517 | 13:55:12.521 |
| `tv-try1/ioslog.txt` | TV | 13:55:24.147 | 13:55:24.512 | 13:55:33.518 |

Each activation selected PTP without forced NTP. Nine
`IOTimeSyncClockManager matchedCount 0` lookups and failed
`TimeSyncAddgPTPServicesSync(1000)` calls cost about nine seconds.
`CM8021ASClockEnsureTimeSyncServices` counted failures 0–8.

In 24B156 `APSTimeSyncNetworkClock.setupClock` asks CoreMedia for
`CM8021ASClockCreate`. Without the kernel clock, initialization returns
nil even with a running daemon. `ptpClock_start:1888` maps this to
`-6728 kNoMemoryErr` through `ptpClock_StartForClient:1817` and
`apsession_ensureSenderNetworkClockStarted:7783`. Check clock
availability before diagnosing memory pressure.

## Sender preference

`endpoint_ensureSharedContextCreated` and
`endpointAggregate_copyActivationOptionsToStorage` read
`forceAirPlay2NTP` via `APSSettingsGetInt64`. `APSSettingsCopyValueEx`
uses `CFPreferencesCopyAppValue` in lowercase `com.apple.airplay`.
Nonzero selects `PreferredNetworkClockType = NetworkClockType_NTP`,
including for PTP-capable receivers. Zero keeps automatic selection.

[Native iPhone defaults](../../tools/oneios-tool/crates/oneios-fwprep/src/data.rs)
seed integer 1 in `/private/var/mobile/Library/Preferences/com.apple.airplay.plist`.
An authorized [stopped-root sync](../build/v54.md#refresh-guest-policy-and-helpers)
preserves explicit values and unrelated preferences. No trust, pairing
or receiver change is needed.

## Activation versus playback

After [PR 275](https://github.com/akshaynexus/OneiOS/pull/275), Boot 42 completed verification and logged
`Activation succeeded over Infra` in 1,855 ms. Buffered playback in
`mediaplaybackd` still stalled after nine independent lookups and
fallback. [Local clock support](boot42-clock.md) cannot discipline
an 802.1AS peer. Verify [audible receiver playback and return](../airplay-todo.md)
separately.
