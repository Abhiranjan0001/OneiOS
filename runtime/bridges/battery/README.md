# Android battery reader

[Battery mapping](../../../docs/hardware-power.md#7c-battery-battery-bridge-2026-11-11) ·
[Hosted power source](../../../drivers/battery/README.md) · [Backend selection](../../../docs/treble.md)

`Battery::open` in [session.rs](session.rs) selects a read-only source, takes an initial
sample and starts one normal-priority worker. It never changes charging policy.
Check `hw: battery: backend` and `battery: on:` for the selected source and first reading.

## Sources

- **Samsung.** Read `/sys/class/power_supply/battery/capacity` in the session namespace.
  Other fields are optional. Check `online` for `usb,ac,wireless,pogo`. OTG draws power
  from the phone. Samsung's `battery/online` is a cable type.
- **Treble.** Look up `android.hardware.health.IHealth/default` on `/dev/binder`, check
  its descriptor and call `getHealthInfo()` (frozen AIDL transaction 12) once per sample.
  `HealthInfo::decode` reads through `batteryFullChargeDesignCapacityUah`, defaults missing
  trailing fields to zero and skips newer fields. `from_health` maps AC/USB/wireless/dock,
  tenths of °C, mV, µA and µAh. No callbacks or `update()`.
- **When the HAL fails to open or read initially**, try generic Treble power supplies even
  with `hw-backend-fallback=0`. [Discovery](../hw/treble.rs) recognizes named gauges such
  as `mtk-gauge` and `maxfg` or `type=Battery`. It excludes OTG, reverse, boost and DC
  sources. Only the Samsung fallback can use a literal `battery` node without `type`.
  If no source works the bridge stays off. A later failure logs once and keeps the
  last reading.

Set `hw-backend` or `hw-backend-battery` in the host. Tests can force `Options.backend`
and inspect `Battery::backend()`. For `batteryctl` use `ONEIOS_HW_BACKEND`,
`ONEIOS_HW_BACKEND_BATTERY` and `ONEIOS_HW_FALLBACK`. Node overrides include
`ONEIOS_BATTERY_SUPPLIES` (comma-separated, at most eight), `ONEIOS_BATTERY_MAH`
(rated capacity fallback) and `ONEIOS_BATTERY_CURRENT_UNIT=u|m`. A successful HAL
read fixes the unit at µA.

## Reporting and checks

The hosted device advertises `OB_CH_BATTERY`. `OB_BATTERY_QUERY` returns a fresh
`OB_BATTERY_STATE` and sets the comparison baseline. With a listener the worker
samples every 3 s. [Sample::changed](mod.rs) reports level, presence, connection,
charging or full transitions on the next sample. Other differences wait until 30 s
after the previous report. Identical samples produce no event. A reset removes
the listener.

Run on Linux from `runtime/`. `DIR` models the power supply class, including
`battery/capacity`. With `ONEIOS_BATTERY_DIR`, the utility takes the supply list
but uses default capacity and current options.

```sh
cargo test -p onebridges battery::
ONEIOS_BATTERY_DIR=DIR cargo run -p onebridges --bin batteryctl
cargo test -p onebridges --test hal_binder
```

Tests cover charger transitions, the base S25 gauge, short and malformed parcels,
binder failure and fallback. The last test needs binder support.
For a separately authorized hardware check, use the [runtime's tools](../README.md)
from its directory in a root Android shell. `bin/batteryctl` prints `sample:` and
`batteryctl: ok`. `bin/batteryctl watch 60` shows plug and unplug changes. Compare
the percentage with One UI and check `plugged` separately from `charging` at full charge.
Only an iOS session can confirm the lock screen level and charger icon.
