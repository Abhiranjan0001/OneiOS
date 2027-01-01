# Boot and session guide

<a id="1-use"></a>

## Boot or diagnose an existing installation

Follow [Boot an installed system](build/phone.md#boot-an-installed-system)
for the exact checks on an authorized phone. Preserve the installed
[engine](architecture.md#engine-selection), build, settings, image and Data.
**A boot request never authorizes a restore, wipe, reinstall, component
update or engine change.** For a requested patch use the
[component and rollback table](../CLAUDE.md#existing-phone-installations).

1. Identify the device with `adb devices -l`, export its `ANDROID_SERIAL`
   and run `oneios-tool phone status`. Confirm the profile and inspect any
   open session. For [Gunyah](../oneos/startup.md#4c-gunyah-readiness)
   read the separate procedure before preflight, which can change modules
   and reserve RAM.
2. With iOS stopped, run all applicable
   [hosted and native checks](../tools/oneios-tool/commands/phone.md#boot-and-return).
   Stop for missing or suspect Data, a [seed mismatch](../kernel/patches/oneios-hosted/0004-README.md),
   a partial install or unexpected preparation, even with `PREFLIGHT OK`.
3. Only for a confirmed boot, run `oneios-tool phone switch`. Acceptance
   confirms startup began. Check the first frame, input and requested
   behavior separately. On failure [save logs](agent-workflows.md#phone-diagnostics)
   and identify the [last completed stage](booter-takeover.md) before retrying.
4. For hosted XNU or iKernel, run `oneios-tool phone return` or hold both
   volume keys for three seconds. Verify a fresh [return to One UI](../oneos/recovery.md)
   and responsive Android. An old `return.outcome` cannot confirm this return.

## Native restart

After the first frame, [restart native iOS](build/phone.md#restart-native-ios-while-one-ui-stays-stopped)
with `oneios-tool phone restart-ios` on a compatible session. One UI stays
stopped. Return requests take priority. The [watcher](../oneos/protocol.md#native-ios-restart-and-preflight)
checks the new supervisor before adoption. Verify the PID change and a new
first frame. Session-only patches disappear on return. The companion skips
incomplete leading log lines after bursts or rotation.

<a id="2-architecture"></a>

## Architecture

The [Rust host](../runtime/RUST.md) runs hosted XNU with vCPUs and virtual
devices or supervises native iKernel as a child. Protect the
[return path](../CLAUDE.md#protect-the-return-to-one-ui) in both cases.

- **Hosted XNU.** See [inputs and exit codes](booter-options.md),
  [loader and memory](booter-machine.md), [devices](booter-devices.md)
  and [execution costs](booter-measurements.md).
- <a id="210-ikernel-mode-engineikernel---mode-ikernel"></a>**Native iKernel.**
  Check [session settings and reserve](booter-native.md#session-model),
  [supervision](native-supervision.md) and [native services](native-runtime.md).
- <a id="native-camera-stream-changes"></a>[Camera stream changes](booter-native.md#native-camera-stream-changes)
- <a id="native-thermal-and-network-reporting"></a>[Thermal and network reports](booter-native.md#native-thermal-and-network-reporting)
- <a id="native-direct-scanout-on-sm-s928"></a>[Direct scanout on SM-S928](booter-native.md#native-direct-scanout-on-sm-s928)
- <a id="idroid-features"></a>[iDroid feature switches](booter-native.md#idroid-features)
- <a id="opt-in-ikernel-pipeline-warmup"></a>[Experimental pipeline warmup](booter-native.md#opt-in-ikernel-pipeline-warmup)

<a id="6-tests-and-what-they-prove"></a>

## Tests and what they prove

From the repository root, run the relevant [host checks](build/runtime.md).

```sh
(cd runtime && cargo test --locked -p xnuloader -p xnuhost)
runtime/host-tests.sh
```

The first checks loader and host logic. The suite adds simulated takeover
and recovery tests. Neither establishes device boot, display, thermal safety
or recovery. Report untested phone changes as **not booted**. Check
[device results](../README.md#devices) for supported configurations.
