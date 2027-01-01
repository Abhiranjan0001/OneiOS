# Hosted XNU drivers

The guest driver speaks to a [host bridge](../runtime/bridges/README.md) through a virtual
device. Android retains control of the physical hardware. For a symptom on a real phone,
start with [hardware diagnostics](../docs/hardware.md).

| Guest component | Responsibility | Host or test reference |
| --- | --- | --- |
| [Bridge](bridge/) | Channel protocol and message transport | [Host bridges](../runtime/bridges/README.md) |
| [Haptics](haptics/) | Actuator samples, vibration and button feedback | [Haptics](../docs/hardware-haptics.md) |
| [Bluetooth](bluetooth/) | Controller transport, framing and virtual devices | [Bluetooth](../docs/hardware-bluetooth.md) |
| [Brightness](brightness/README.md) | Backlight requests and ambient light reports | [Panel bridge](../runtime/bridges/brightness/README.md) |
| [Battery](battery/README.md) | Charge level and external power | [Power bridge](../runtime/bridges/battery/README.md) |
| [Camera](camera/README.md) | NV12 frames and camera control | [Camera bridge](../runtime/bridges/camera/README.md) |
| [Network](net/README.md) | Wi-Fi and AWDL | [Connectivity](../docs/hardware-wifi.md) |
| [Audio](audio/README.md) | Capture and speaker transport | [Audio](../docs/hardware-audio.md) |
| [CPU](cpu/README.md) and [GPU](gpu/README.md) | Execution and presentation | [Hardware platform](../docs/hardware-platform.md) |

For driver provenance and upstream patch names, see the [original source table](https://github.com/akshaynexus/OneiOS/blob/06aefb0ae31653b13d43756cb82443c01aa40c97/drivers/README.md).

## Build

Run these separately from the checkout root. The [builder](../tools/oneios-tool/crates/oneios-kernel/src/drivers_build.rs)
uses the newest XNU object records under `out/kernel/unixnu/oneios/`.
Pass `--records DIR` to choose the matching `ios-obj/<CONFIG>` explicitly.

```sh
oneios-tool kernel drivers --check
oneios-tool kernel drivers
```

`--check` compiles only. The full command writes `liboneiosdrivers.a` and
`objects.json` under `out/drivers/`. Check paths and source hashes against
[sources.txt](sources.txt). Each Mach, BSD or IOKit source uses its own
recorded command plus `-Wall -Wextra -Werror`. If a record is missing, check
the selected [kernel build](../kernel/README.md). Neither command deploys.

## Board integration

[Board generation](../tools/oneios-tool/crates/oneios-kernel/src/build_oneios_board.rs)
builds the drivers and a separate [cpufreq archive](cpu/README.md). Link
through `CONFIG_XNU_EXTRA_LD_ARCHIVES` with `-force_load`. The late board
probe calls `oneios_drivers_start()` once after IOKit bootstrap.
[Startup order](bridge/OneiOSBridge.c) keeps backlight ahead of HID so
the light sensor can subscribe. HID, network, audio, codec and baseband
provide separate implementations of weak hooks. ArmCpu supplies
`armcpu_spi_attach`. The vibrator registers directly without a
KernelConfigTables entry or a `conf/files` patch.

[The device tree](../runtime/loader/src/machine.rs) maps `/arm-io/bridge`
(`oneios,bridge`) with one coherent 4 KiB virtio-mmio window and SPI.
Check `ONEIOS BRIDGE` and the host channel mask before individual drivers.
Clear [channel 7 key buffers](../docs/keystore-tee.md) on TX return and
after RX dispatch before reposting. [Wi-Fi](net/README.md) and
[audio](audio/README.md) use `/arm-io/net` and `/arm-io/virtio-snd`.

### Boot arguments

| Subsystem | Controls |
|---|---|
| Channel and HID | `oneios-bridge=0` disables transport. `oneios-hid=0` removes touch, button and light devices. |
| [Haptics](../docs/hardware-haptics.md) | `oneios_haptic=0`, `oneios_haptic_ui=0`, `oneios_vib_cap=0`. `oneios_haptic_report=0` suppresses counters. `oneios-button-haptics=1` enables button feedback with `oneios-button-haptics-slots=N`. |
| [Bluetooth](../docs/hardware-bluetooth.md) | `oneios_bt=0` disables it. `oneios-bt-hci=0` keeps the published transport without `BT_HCI_TRANSPORT`. Otherwise use `TRANSPORT:DRIVER`, default `H4:POSIX` with encoding 10. |
| Panel and battery | `oneios_bl=0`, `oneios_bl_conform=0` and `oneios_battery=0`. |
