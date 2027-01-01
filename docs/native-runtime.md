# Native iKernel runtime

[Check the selected engine](architecture.md#engine-selection). In native sessions,
xnuhost supervises iKernel and the GPU host. iKernel runs iOS processes on Linux.
Hosted XNU uses a separate kernel collection.

## Check the current session

With an authorized phone and matching CLI, run `oneios-tool phone status` and
`oneios-tool phone ikernel status`. For a failure, read the [native trace](agent-workflows.md#phone-commands)
from that device and build. Identify the last successful stage, then check the
first frame, input and return independently.

For an existing installation [update only the requested component](../CLAUDE.md#existing-phone-installations).
Keep the root, settings, Data and rollback files. See [builds](build/ikernel.md)
and [upstream comparisons](port-handoff/README.md).

## Find a reference

| Topic | Start here |
| --- | --- |
| Processes, pins, licensing and timers | [Implementation](native-implementation.md) |
| Capacity, passcode and software updates | [Storage](native-storage.md) |
| First switch, loader and Android integration | [Startup](native-startup.md) |
| Scheduling, display and teardown | [Supervision](native-supervision.md) |
| Backports and device results | [Validation](native-validation.md) |
| Process identity, Bluetooth and networking | [Services](native-services.md) |

## Section links

- <a id="always-on-display-on-existing-v54-and-v68-registries"></a>[Always-On Display on existing V54 and V68 registries](native-supervision.md#always-on-display-on-existing-v54-and-v68-registries)
- <a id="android-boot-and-selinux-labels"></a>[Android boot and SELinux labels](native-startup.md#android-boot-and-selinux-labels)
- <a id="call-services-and-backboard-startup"></a>[Call services and BackBoard startup](native-supervision.md#call-services-and-backboard-startup)
- <a id="chrono-startup-on-native-iphones"></a>[Chrono startup on native iPhones](native-supervision.md#chrono-startup-on-native-iphones)
- <a id="executable-uuids-in-native-process-queries"></a>[Executable UUIDs in native process queries](native-services.md#executable-uuids-in-native-process-queries)
- <a id="first-switch-and-loader-check"></a>[First switch and loader check](native-startup.md#first-switch-and-loader-check)
- <a id="idroid-backports"></a>[iDroid backports](native-validation.md#idroid-backports)
- <a id="lock-screen-frame-info-on-24b156"></a>[Lock-screen frame info on 24B156](native-supervision.md#lock-screen-frame-info-on-24b156)
- <a id="native-iphone-passcode-state"></a>[Native iPhone passcode state](native-storage.md#native-iphone-passcode-state)
- <a id="native-iphone-software-update"></a>[Native iPhone Software Update](native-storage.md#native-iphone-software-update)
- <a id="native-iphone-storage-reporting"></a>[Native iPhone storage reporting](native-storage.md#native-iphone-storage-reporting)
- <a id="s25-fe-springboard-startup"></a>[S25 FE SpringBoard startup](native-supervision.md#s25-fe-springboard-startup)
- <a id="settings-and-bluetooth-power-changes-on-24c69"></a>[Settings and Bluetooth power changes on 24C69](native-services.md#settings-and-bluetooth-power-changes-on-24c69)
- <a id="staged-native-273-upgrade"></a>[Staged native 27.3 upgrade](native-storage.md#staged-native-273-upgrade)
- <a id="timer-and-message-costs"></a>[Timer and message costs](native-implementation.md#timer-and-message-costs)
