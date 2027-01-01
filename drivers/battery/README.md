# Hosted iOS power source

[OneiOSBattery.cpp](OneiOSBattery.cpp) follows UniXNU-droidvm's `DroidVMBattery.cpp`.
It publishes an `IOPMPowerSource` on an IOResources nub. See the [host reader](../../runtime/bridges/battery/README.md)
and [property mapping](../../docs/hardware-power.md#7c-battery-battery-bridge-2026-11-11).

## Start

1. After the backlight, `oneios_drivers_start()` calls `oneios_battery_start()`
   from `bsd_init`. Skip the service for `oneios_battery=0`, no advertised
   `OB_CH_BATTERY` or no `OB_BATTERY_QUERY` response within 1 s. Check `ONEIOS BATTERY: off:`.
2. Attach the service and call `publishWithoutMessage()` **before** `registerService()`.
   `powerd` matches `IOServiceMatching("IOPMPowerSource")` and immediately reads
   `BatteryInstalled`, `CurrentCapacity`, `MaxCapacity` and the initial charger state.
   Registering a default first can simulate a plug event.
3. Serialize later reports under one lock. [oba_publish](oneios_battery_props.h)
   retains unknown optional values and suppresses identical updates. For a change,
   set properties then call `updateStatus()` to send `kIOPMMessageBatteryStatusHasChanged`.

Off power, `AtWarnLevel` starts at ≤10% and `AtCriticalLevel` at ≤2%. Guest shutdown
at critical charge is unconfirmed. `AdapterDetails`, `Location` and `AmperageRemaining`
are absent. Without `AppleSmartBatteryPack` there is no per-cell or battery health UI.
`drivers/tests/host.sh` exercises [publication order and changes](test_battery_props.c).

## The charging chime

On 24A446, `powerd` uses `ExternalConnected` to publish AC state and `Play Charging Chime`.
A battery case or wireless adapter can also request a chime. `AppleRawExternalConnected`
feeds the raw state and charging UI. A state change posts
`com.apple.system.powersources.timeremaining`.

SpringBoard's `SBChargingController` marks each connected power source ID once,
unmarks disconnected sources and clears marks when chimes are disabled. A startup
overlay or dark startup silently marks connected sources during
`_finalizeStartupAfterScenesDidConnect:`. Otherwise an unmarked request can sound
once the restart manager starts and chimes are enabled. `ACPowerChanged` only wakes
the screen.

To diagnose an early sound, run `oneios-tool ioslog show SOURCE --boot last --proc SpringBoard`
on saved logs. Compare `Should chime: 1` with these events.

| Evidence | Interpretation |
| --- | --- |
| No preceding `isChimeDisabled:` | Check the startup overlay via `BKSDisplayRenderOverlay` and backboardd's BootUI assertion. |
| `isChimeDisabled: 0, isOnAC: 1` | Check `ONEIOS BATTERY:`, `Found battery`, `Created new power source id` and the `powerd` PID for late connection or restart. Search by PID if the name is missing. Also check chime re-enablement. |

On the S24 Ultra (2026-11-12 and [c1223f8](https://github.com/akshaynexus/OneiOS/commit/c1223f8)),
the phone was full on USB before startup. The logo remained visible, but the BootUI
assertion expired at 37 s before SpringBoard checked the overlay. A forced stop may
also leave no saved overlay. The effect of [graceful return](../../docs/booter-options.md#shutdown-and-exit-codes)
on the sound remains unverified. A host replay registered at 3 s with `ExternalConnected true`
and no change event, but SpringBoard never finalized during 900 s.
Check a silent connected boot, one chime for a later plug, and an icon change within
one sample of unplugging. Rule out another registered power source first.
[Original timing and selector trace](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/drivers/battery/README.md#the-charging-chime).
