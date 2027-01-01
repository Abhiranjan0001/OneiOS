# Cellular data and positioning

[Hardware bridges](hardware.md) · [Cellular services](cellular.md) · [Device coverage](../README.md#devices)

## Identifying the mobile data slot

Start in One UI with `oneios-tool phone sim`. A route through a modem interface
doesn't identify its SIM. The [snapshot parser](../runtime/bridges/cell/parse/src/lib.rs)
and the clients use different criteria.

| Consumer | How it selects a line |
|---|---|
| `wifi=cell` verdict | One connected slot in the registry, or exactly one ready SIM when the registry is absent. Otherwise the data SIM is unconfirmed. |
| Android IRadio client | `ONEIOS_CELL_SLOT=1` or `2`, else first ready card, first present card, then slot 1. This hint selects which HAL to open. |
| [Native WDS bearer](cellular.md#native-packet-data-on-s25-ultra-and-s26-ultra) | A verified subscription on the selected slot, or a single unambiguous ready card. No default-SIM retry. |

A SIM can register without a data call. For `primary=none` and `data calls 0` on a
base S26, check [IRadio data setup](cellular.md#base-galaxy-s26-mobile-data-in-ikernel-takeover).
For `primary=cellular nameservers=0` on NX809J, check the WDS bearer and DNS
handoff. For missing guest QMUX traffic, check [modem startup](cellular.md#host-managed-modem-startup).
[Shared eUICC inventory](cellular.md#native-ikernel-euicc-boundary-takeover) cannot authorize provisioning.

After [S24 Ultra Boot 33](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/hardware-bluetooth.md#L667-L670),
`oneios-tool phone sim status` showed the radio on, both slots absent,
no active subscriptions and data off. Stored profiles alone do not
establish an active line. This check changed no settings.

## Native GNSS availability

The [iKernel GPS daemon](guest-recovery.md#native-gps-daemon-selection) can answer
CoreGPS before the Android HAL starts. Discovery checks `gnss.sock`. If
`/dev/gnss` fails to open, the daemon returns `COREGPS_RESULT_UNAVAILABLE`.
A later `START` can retry. It never fabricates a location.

The [subscription lifecycle](port-handoff/idroid-gnss-fork.md) ties cached
fixes to an open descriptor. Only active clients receive fixes. The last
disconnect or HAL death retires pending callbacks.
[Accuracy hints](https://github.com/tiann/iDroid/commit/d9030f39) combine
the strongest active requirement and shortest interval. Accuracy of 100 m
or coarser may allow low power. Precise, emergency, unknown or unobservable
demand keeps the best setting. Check `position mode interval=... low_power=...`,
first PVTM and `HAL closed` on the phone. Vendors may ignore the hint.

## Satellite service

`oneios-tool phone hw --out logs/phone-hw` lists Binder, HIDL and telephony
features in One UI. On SM-S928B the [One UI inventory](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/hardware-radio.md#L98-L110) showed
two IRadioNetwork slots and `android.hardware.telephony.satellite`.
`android.telephony.satellite.SatelliteService` resolved to
`com.android.phone/com.android.internal.telephony.SamsungSatelliteService`.
That phone process is absent in Takeover. No standalone endpoint was found.

After Boot 31, `SUPPORT_SATELLITE` and `SUPPORT_SATELLITE_WRITE_MESSAGE`
were false for both slots with no active subscriptions. GNSS fixes and
service declarations alone cannot establish NTN transport or carrier support.

## Native call routing on REDMAGIC

In [#642](https://github.com/akshaynexus/OneiOS/issues/642), AudioRecord
was prepared with capture stopped. Verify mic samples and two-way speech
separately from [VOICE notifications and routing](../runtime/bridges/baseband/README.md#native-call-notifications).
Exclusive MMAP playback logged `the server took no frames in 300 ms` in all
four sessions. The [NX809J profile](redmagic.md) starts on the shared mixer
that recovered playback. The [au S22](s22.md) instead matches model and
device SCG13 on taro / SM8450 and uses Samsung bridges with Treble haptics.
Both profiles require iKernel and hardware Metal.
