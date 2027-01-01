# Add eSIM acceptance on native V54

**Blocked.** The [native bridge](../cellular.md#native-ikernel-euicc-boundary-takeover) has no independent provisioning
endpoint. Keep Android’s eUICC, profiles and provisioning client outside
iKernel. Use `oneios-tool phone sim esim` for read-only host inventory
beside One UI or guest transport evidence during an existing takeover.

## Reading the result

A successful run only produces a report. Require the complete final
[`esim-check:` line](../../tools/oneios-tool/crates/oneios-phone/src/sim/readiness.rs).
All four host fields are `unknown` during takeover.

| Field | Evidence |
| --- | --- |
| `host_slots` | `absent` requires every expected slot explicitly ABSENT. Otherwise `ready`, `locked`, `error` or `unknown`. |
| `host_subscriptions` | `active` or `none` requires both One UI lists. Stored records alone are insufficient. |
| `host_euicc_feature` | Android declaration `advertised` or `undeclared`, independent of hardware responsiveness. |
| `host_euicc_manager` | Android `enabled` or `disabled`. Conflicts yield `unknown`. |
| `guest_qmux` | `bidirectional` requires native QRTR/QMUX, private NAS, live QMI, open and separate TX, RX and delivery on one interface. Totals span interfaces. Incomplete evidence is `unverified`. Reset, link loss, power down or shutdown give `interrupted`. A missing or mismatched PID header in 256 filtered records yields `unknown`. |
| `ios_endpoint` | `unavailable` until a usable isolated eUICC exists |
| `settings_add_esim` | `unverified` without an enabled action in Settings |
| `add_esim` | `blocked` without both endpoint and action |

## Stock 24B156 checks

Cellular `com.apple.CommCenter.plist` owns `com.apple.CellularPlanDaemon.xpc`
and requires the baseband DeviceTree node. The noncellular job excludes it.
The [native launchd policy](../../tools/oneios-tool/crates/oneios-fwprep/src/launchd.rs) can restore missing jobs from stock when cellular
is enabled. Startup does not prove XPC replies.

`PSUICellularController setUpAddPlanGroup:` (`0x2ab247e8c`) checks dual
SIM, activation-code flow and `PSSimStatusCache isESIMUnavailable`
(`0x2ab1f31d4`). Dynamic configurations query the eUICC slot via
`isEuiccActiveWithError:`. Separately, `shouldShowNoSIMsOrActivatePlansUI`
(`0x2ab249ffc`) considers embedded-only mode, plans and subscriptions.
No SIM alone cannot establish Add eSIM.

## Transport evidence

The [host replay](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/esim-settings.md#host-verification-on-2026-12-14) used S24
Ultra session headers and a stand-in adb. Boots 36 and 37 returned
`interrupted`. Boot 38 had two absent slots, no active subscriptions and
six stored embedded records ([inventory correction](https://github.com/akshaynexus/OneiOS/commit/e3cc07a866329667e5243df5e31224b95b2f5dc7)). NAS 2 (searching),
live QMI and both opens gave `unverified`. Interface 4 TX, RX and delivery
through 512 yielded `bidirectional` without a recorded reset. All replays
kept Add eSIM blocked.
