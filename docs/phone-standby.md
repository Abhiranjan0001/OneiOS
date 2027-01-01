# Measure screen-off power on the Galaxy S24 Ultra

[Standby sampling](../tools/oneios-tool/crates/oneios-phone/src/standby.rs) reads
case, battery, CPU and suspend counters. It leaves the lock and panel state unchanged.

1. Use wireless ADB with USB unplugged. Match firmware, radios, brightness, temperature
   and charge. Keep sensors, notifications and thermal controls enabled.
2. Lock each system before its run. Sample first without activity, then repeat both
   with the same speaker audio. Measure Always-On Display (AOD) separately.

   ```sh
   oneios-tool phone --serial SERIAL standby oneui-locked 60 > oneui.tsv
   oneios-tool phone --serial SERIAL standby ios-locked 60 > oneios.tsv
   ```

3. Compare only discharging intervals with the intended guest and panel state.
   The tool waits five seconds between reads (2–120 samples). A guest-state change
   or missing case reading stops the run, as does a case outside 15–40 °C.
   Discard interrupted comparisons and cool the phone before repeating.

Use UTC epoch times and within-run counter deltas. Verify raw current sign and units,
USB status and battery state. Compare charge counters over long intervals to reduce
quantization error. ADB wakes the device. Match cadence and confirm draw externally.

## Qualify OLED low-power display

[Hosted XNU](../kernel/patches/oneios-hosted/display/README.md#accepted-swaps-but-no-frames)
lacks platform support for framebuffer selector 12. The hosted power path treats
nonzero requests as on. [Native iKernel](native-supervision.md#always-on-display-on-existing-v54-and-v68-registries)
can supply missing `oled-display` and `supports-burnin-mitigation` properties and
request dimmed AOD. Neither a capability flag nor a black frame proves savings.

[Qualcomm SDE](https://android.googlesource.com/kernel/msm-extra/display-drivers/+/e7ab2aa8bd2f6f27b311ccada3722d20dee4bcef/msm/sde/sde_connector.c)
defines `ON`, `LP1` and `LP2`. [DRM startup](../runtime/xnuhost/src/display.rs)
discovers actual `lp` enum values. On a bound connector in LP1 it tests and commits
atomic ON. Other states or rejection use legacy recovery. This wake path does not
enter doze or set brightness.

1. Compare the same connector, mode and `lp` while One UI is awake, in AOD and off.
2. Record guest requests, raw selectors and rendering through dim, wake and off.
   Guest values and Qualcomm enums are independent. `TEST_ONLY` cannot prove scanout.
3. Verify low-frequency updates, wake, return, sensors, thermal behavior and lower
   unplugged draw than awake. Keep AOD off for LCD, unknown panels or unsupported
   low-power presentation. See [measured behavior](hardware-power.md#oled-lock-fades-and-always-on-display).
