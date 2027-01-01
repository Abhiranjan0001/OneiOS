# Hosted iOS thermal service

After the battery, `oneios_drivers_start()` starts [OneiOSThermal](OneiOSThermal.cpp).
It requests `OB_THERMAL_QUERY` and waits up to 1 s. A missing channel or
`oneios_thermal=0` produces `ONEIOS THERMAL: off:`. The [host bridge](../../runtime/bridges/thermal/README.md)
owns sensing and pressure thresholds independently of the guest.

## Registry and notifications

Check `ONEIOS THERMAL: on:` and `IOService:/IOResources/oneios-thermal/OneiOSThermal`.

| Property | Meaning |
| --- | --- |
| `ThermalPressureLevel`, `ThermalPressureLevelName` | 0 nominal, 10 light, 20 moderate, 30 heavy, 40 trapping, 50 sleeping |
| `ThermalReason` | Space-separated `case`, `SoC` or `battery`, including ties |
| `HostStep` | CPU affinity step (protocol 0–3) |
| `Temperatures` | Available `Case`, `SoC`, `CPU`, `GPU`, `DDR`, `XO`, `Board`, `Battery` in hundredths of °C |

Refresh on each host state. Log and send `kIOMessageServicePropertyChange` to
clients on a subsequent level or step change.

On 24A446, `thermalmonitord` expects the V54AP SMC (`usesSMCSensorExchange`,
`zETM`), named HID sensors (`Tarc`, `TN0n`, NAND and camera) and a 90 °C
`DieTempHS` target. The battery supplies `TG0B-IOPMPowerSource`, but the missing
hardware can leave pressure nominal. Keep the daemon enabled.

When installed and running as root, [oneios-thermal](../../userland/helpers/oneios-thermal.c)
reads the service every 5 s and updates the `com.apple.system.thermalpressurelevel`
notify state. It reports the first overwrite and reapplies changes.
Check `ONEIOS-GUEST thermal` separately. Registry publication alone cannot prove
that `ProcessInfo.thermalState`, frame rate or the cooldown UI follow it.
The helper leaves `com.apple.system.thermalstatus` and `com.apple.system.thermalmitigation.*`
alone. Host fixtures exercise the helper, not the device UI.
