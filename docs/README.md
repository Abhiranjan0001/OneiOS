# OneiOS documentation

Check the [device and chipset](../README.md#devices) and [installed engine](architecture.md#engine-selection)
first. A normal boot preserves the engine, image and data. Contributors and agents share
[one set of instructions](../CLAUDE.md) via [AGENTS.md](../AGENTS.md).

## Start here

| Goal | Read first | Details |
| --- | --- | --- |
| Install a release | [On-device setup](../README.md#using-a-release-on-device) | [Known issues](../README.md#known-issues) |
| Boot an existing installation | [Inspect and start](build/phone.md#boot-an-installed-system) | [Return to One UI](../oneos/recovery.md) |
| Update one component | [Scope and backups](../CLAUDE.md#existing-phone-installations) | [Hosted kernel or sidecar](phone-staging-flow.md) or [native guest files](build/v54.md#choose-the-component) |
| Upgrade native firmware | [Stage 27.3](build/v54.md#stage-a-native-273-upgrade) | [Select or roll back](build/v54.md#select-and-verify) |
| Build from source | [Host requirements](building.md#0-prerequisites) | [Build one component](building.md#build-from-one-cli) |
| Investigate a failure | [Collect logs](agent-workflows.md#phone-diagnostics) | [Host log analysis](../tools/oneios-tool/README.md#log) |
| Change a setting | [Runtime settings](switches.md) | [Check a draft](booter-options.md#check-settings) |
| Port a device | [Device checklist](porting.md) | [Hardware](hardware.md) and [forks](forks.md) |
| Submit changes | [Contributing](../CONTRIBUTING.md) | [Model attribution](../CLAUDE.md#commit-and-pr-attribution) and [documentation checklist](agent-workflows.md#documentation) |
| Publish a release | [Release checklist](agent-workflows.md#releases) | [Package requirements](releases.md#what-a-release-is) |

## Find the implementation

- For runtime changes, start with [architecture](architecture.md) and the [Rust crate map](../runtime/RUST.md).
  Follow [native iKernel](native-runtime.md), [hosted XNU](booter.md) or [Gunyah](gunyah.md)
  according to the session.
- For a hosted image, follow the [kernel build](../kernel/README.md), [hosted patches](../kernel/patches/oneios-hosted/README.md),
  [prelink](../kernel/prelink/README.md), [image format](image-format.md) and [userland](userland.md).
- For hardware, pair [guest drivers](../drivers/README.md) with [host bridges](../runtime/bridges/README.md).
  For graphics, see [GPU](gpu.md), [native GPU protocol](../runtime/ikernel-gpuhost/PROTOCOL.md)
  and [display](../runtime/display/README.md).
- For tooling, use the [command index](agent-workflows.md#command-index), [CLI reference](../tools/oneios-tool/README.md),
  [desktop GUI](../tools/oneios-gui/README.md) or [app interface](../oneos/interface.md).

## Look up a symptom

| Symptom | Start with |
| --- | --- |
| No first frame | [Session checks](booter.md) and [graphics](gpu.md) |
| No touch, pen or backlight | [Input and panel](hardware-input.md) |
| Stutter or heat | [Frame pacing](gpu-pacing.md) and [power](hardware-power.md) |
| Camera or video problems | [Camera](hardware-camera.md) and [video](hardware-video.md) |
| Audio or microphone problems | [Output](hardware-audio.md) and [capture](hardware-audio-capture.md) |
| Wi-Fi, Bluetooth or cellular | [Wi-Fi](hardware-wifi.md), [Bluetooth](hardware-bluetooth.md) and [cellular](cellular.md) |
| App launch or guest startup | [Guest apps](guest-apps.md), [startup](guest-startup.md) and [native supervision](native-supervision.md) |
| Store or account failure | [Log interpretation and privacy](guest-store.md) |
| Return to One UI fails | [Recovery contract](../oneos/recovery.md) |

## Evidence and history

Use the [reference directory](directory.md) for device reports, component notes and earlier investigations.

[Release notes](changelogs/) describe shipped changes. [Port records](port-handoff/README.md)
and [research notes](directory.md#app-and-service-records) capture individual experiments. Check each record's date,
build and device before using it as evidence. For current work see [TODO](TODO.md) and
[open issues](https://github.com/akshaynexus/OneiOS/issues).
