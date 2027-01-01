# Check phone hardware

## Hardware checks

Start with [device identification](phone.md#boot-an-installed-system) on the authorized
rooted phone. Keep Android running and iOS stopped. Record the exact model, codename,
SoC, runtime and selected engine. No switch or new image is needed.

1. Run `oneios-tool phone status`. Compare the matched profile and defaults with
   [host selection](../../runtime/bridges/hw/host_device.rs). An automatic match is
   untested. An unknown phone lacks required facts. If you see
   `PREFLIGHT REFUSED: ONEIOS_GPU_UNSUPPORTED`, preserve the [graphics refusal](../gpu.md#automatic-profile-graphics).
   Rebuilding iOS cannot add Android Vulkan features.
2. For a new port, use a fresh private directory. `oneios-tool phone hw --out out/private/phone-hw`
   saves the device tree, memory map, CPUs, interrupts, panel, partitions and kernel
   configuration. Inspect `hw.txt` and individual files for missing information.
   See [porting](../porting.md) for the baseline and reporting rules.
3. For targeted checks, `oneios-tool phone wifi p2p` reports radio and Wonder
   capabilities. `oneios-tool phone qrtr --sensors` queries available sensors.
   An active Wonder capture creates a temporary monitor. A direct Wi-Fi join
   takes control from Android. Neither is needed for inventory.

### Use the Android manager

With an existing staged runtime, open **Hardware checks** for OneiOS. If a tool is
missing, record that result. Downloading or staging a runtime is a separate operation.

1. Close Camera. Record the initial settings, then turn off Bluetooth and adaptive
   brightness for their respective tests. Choose a safe sound level and camera scene.
2. Use **Run** for one check or review the effects before **Run all**. The
   [pinned manager](https://github.com/akshaynexus/OneOS/blob/f09d40318bc2d952a2df67ad896db61481661b51/app-android/core/model/src/main/kotlin/com/fahadali/oneos/core/model/OneiosChecks.kt)
   lists 12 standard checks. They include color bars, vibration, a 440 Hz tone,
   brightness changes and a photo. Cover the rear light sensor, then expose it
   to light. Two experimental direct HAL camera checks run separately.
3. Inspect each Pass, Fail or Skipped row. Check [tool results and cleanup](../../oneos/staging.md#hardware-check-interface).
   On timeout
   confirm the display layer is gone and backlight and sensor state were restored.
   Restore the user's Bluetooth, volume and brightness preferences.
4. Review logs and images for private information before sharing. A passed Android
   check covers only that tool. Verify guest behavior separately.

| Check | Timeout per check |
| --- | ---: |
| Haptic pulse, brightness info | 10 s |
| CPU layout, haptic pattern | 15 s |
| Audio | 20 s |
| Light sensor | 25 s |
| Display, brightness steps, camera list | 30 s |
| Bluetooth, camera capture | 45 s |
| GPU | 120 s |

### Additional port checks

- [verify-host.sh](../../scripts/port/verify-host.sh) checks a fixed list of identities
  and prints CPU, GPU and udmabuf facts. For a named device use
  `adb -s "$ANDROID_SERIAL" shell su -c sh < scripts/port/verify-host.sh`.
  Exit 2 means unsupported or inconsistent identity. Do not force a profile to pass.
  [SCG13](../s22.md) and [NX809J](../redmagic.md) require matching board names
  (`taro` and `canoe`) and hardware Metal. NX809J also needs a QTI manufacturer.
  `sh scripts/port/test-verify-host.sh` tests simulated identities on the host.
- The [S25 survey](../s25.md#what-the-probe-answers) can run a GPU submission and
  writes an archive in `/data/local/tmp`. For an authorized survey use
  `adb -s "$ANDROID_SERIAL" shell su -c sh < tools/probe/s25-probe.sh`.
  Its optional `s25-plus` argument changes output names only.
- [Bridge tools](../../runtime/bridges/README.md) expose narrower checks.
  `bridgectl host` shows profiles. `ONEIOS_HOST_DEVICE=none` selects generic tool
  defaults. For xnuhost `--host-device NAME` forces a row. Neither override validates
  hardware. See [GPU checks](../gpu.md) and [Xclipse](../a56-gpu.md) for specific backends.
