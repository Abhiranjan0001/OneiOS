# Port OneiOS to a new Android phone

Start with the [device list](../README.md#devices), [fork results](forks.md)
and [public tracker](https://hackios.appaiproxy.com). Keep the installed engine,
image, data and explicit settings. A request to boot never authorizes staging,
restoring, flashing, wiping or changing engines.

## 1. Record the exact device and collect a baseline

1. Use an authorized rooted phone in Android with iOS stopped, a backup and a
   known recovery path. Use the [checkout's CLI](building.md#build-from-one-cli).
2. Run `adb devices -l` and export `ANDROID_SERIAL` for the intended device.
   [Native commands](../tools/oneios-tool/commands/native.md#phone) also check
   the model. Use a fresh, private directory under `out/` on the host.

```sh
mkdir -p out/port-baseline
oneios-tool phone status > out/port-baseline/status.txt
oneios-tool phone hw --out out/port-baseline/hw
oneios-tool phone cpu > out/port-baseline/cpu.txt
```

| Evidence | Check |
| --- | --- |
| `status.txt` | Host selection, model, codename, SoC, root and session. Separate Snapdragon and Exynos. |
| `hw.txt`, `props.txt`, `version.txt`, `cpuregs.txt`, `cpu.txt`, `kernel.config` if available | Firmware, board, CPU topology and frequency domains, kernel and memory. |
| `drm.txt`, `treble.txt` | Panel modes, GPU, sharing nodes and HALs. The DRM file checks only `card0-DSI-1`. A missing entry is inconclusive. |

[Hardware collection](../tools/oneios-tool/crates/oneios-phone/src/hw.rs)
reads named paths only. Never walk `/sys` or `/proc` recursively. Check missing
facts by exact property or path. The [S25 script](../tools/probe/s25-probe.sh)
can run GPU checks. It is optional and specific to that family.

For `automatic (untested)`, retain iKernel and hardware Metal. Inspect the
[runtime summary](../runtime/bridges/hw/host_device.rs) for `form-factor`,
`base`, `base-by`, `gpu-probe`, `udmabuf` and `panel`. Optional tokens include
RAM, ISA, panels, backlight, Wi-Fi and touch. Use the [device report](../CONTRIBUTING.md#report-a-device-test).

## 2. Add the smallest device profile

1. Match the stable name and settings in the [runtime table](../runtime/bridges/hw/host_device.rs)
   and [CLI mirror](../tools/oneios-tool/crates/oneios-phone/src/host.rs).
   Model prefixes or codenames can match independently. Enforce required combinations
   explicitly. Only incomplete identities fall through to SoC, platform or device tree.
2. Test the exact device, sibling models, alternate SoCs and unrelated phones on
   the same platform. Update the optional [shell gate](../scripts/port/verify-host.sh)
   and fixtures for supported tuples. The gate rejects unknown devices.
3. Record measurements, inferences and gaps in `profiles/host-<device>-<soc>.toml`
   and a [device page](s25.md). TOML records do not set runtime defaults.
   Mark untested takeover `false`. A panel fallback specifies a physical mode.
   `corner-radius` uses guest points (101 px at 3× rounds to 34 points).
4. Check the [manifest generator](../tools/oneios-tool/crates/oneios-phone/src/devices.rs)
   for build choices and status. Rebuild the CLI from this checkout and run
   `oneios-tool devices --json > out/devices.json`. Review the output before
   replacing [devices.json](../devices.json). Review app changes separately.

## 3. Bring up one layer at a time

1. On a prepared, supported hosted setup, establish first frame, Home Screen,
   touch and return before tuning refresh or acceleration. Use 2D only where
   supported and already selected or explicitly requested. For native profiles
   follow [native validation](building.md#native-phone-validation).
2. Reuse [Samsung and Treble bridges](hardware.md). Check input axes in both
   orientations, audio, brightness and case, cell and SoC readings separately.
   Test failure and fallback with fixtures. `phone qrtr` can check service discovery
   when installed. A lookup alone cannot confirm sensor streams.
3. Identify [render, synchronization and presentation](gpu.md) separately.
   Compare actual presents at equal resolution, refresh, brightness, workload
   and initial temperature. `gpu=auto` can fall back to 2D.
4. Validate takeover separately. Check display ownership, input, lock and wake,
   USB/ADB and restoration of brightness and thermal policy. Preserve the
   [return safeguards](../CLAUDE.md#protect-the-return-to-one-ui) and all other device defaults.

## 4. Test and submit evidence

From the repository root, run the relevant profile and bridge checks.

```sh
cargo test --locked --manifest-path tools/oneios-tool/Cargo.toml -p oneios-phone
cargo test --locked --manifest-path runtime/Cargo.toml -p onebridges --lib hw::
cargo test --locked --manifest-path runtime/Cargo.toml -p xnuhost --lib config::
sh scripts/port/test-verify-host.sh
git diff --check
```

For an authorized [boot and return](build/phone.md#boot-an-installed-system), follow
`oneios-tool phone log --follow --markers --save out/port-baseline/session.log`.
Check `phone log --display --gpu` and `phone log --hid`. Identify the first
failed stage from switch through launchd, backboardd, SpringBoard and display.
Check the panel and input directly. After return confirm responsive Android
and a fresh `inplace` result with `oneios-tool phone log --file outcome`.
For [guest logs](../tools/oneios-tool/commands/phone.md#export-one-boot), use
`oneios-tool phone pull-log DIR` on hosted XNU. Add `--native` for live iKernel
takeover or `--native --stopped` after exit, before the next switch.

Submit a focused PR to `main` with the exact builds, evidence, failures and
untested areas. Label profiles with only host results experimental. Keep raw
captures local. Redact serials, addresses, accounts and personal data.
Follow the [tracker policy](agent-workflows.md#public-device-tracker) for phone results.
