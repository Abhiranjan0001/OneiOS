# Architecture

OneiOS runs an iOS session on an Android device. The Android manager selects a runtime
and prepares the return path. The engine handles iOS system calls. The hardware backend
connects the guest to the phone. Diagnose those choices separately.

[Choose an engine](#engine-selection) · [Find a component](#the-parts) ·
[Follow a session](#a-session-step-by-step) · [Check a device](porting.md)

## Engine selection

The [session switch](../runtime/scripts/oneios_switch.sh) uses the app's explicit engine,
then the last `engine=` across [configuration files](booter-options.md#check-settings).
Preserve the selected engine and data on an existing installation.

| Configuration | Engine |
| --- | --- |
| Automatic device profile | Requires iKernel and hardware Metal. An incompatible selection stops startup. |
| Explicit choice on a named profile | Use the selected engine. Gunyah requires explicit selection. |
| No choice, image `20F66` or no executable `bin/ikernel` | Hosted XNU |
| Other profiles with an executable `bin/ikernel` and no choice | Native iKernel |

[Automatic detection](porting.md) describes a trial. It grants no support guarantee.
[Galaxy A-series iKernel reports](agent-workflows.md#issues) remain unsupported.

Hosted XNU routes guest calls to XNU running in a Linux process. Native iKernel translates
Darwin calls in Linux processes. Both use the [Rust host](../runtime/RUST.md) for session management.

## The parts

| Responsibility | Implementation | Read next |
| --- | --- | --- |
| Select a profile and prepare a session | Android manager and `runtime/scripts/` | [Session contract](../oneos/interface.md) |
| Supervise guest processes | `runtime/xnuhost/` | [Boot guide](booter.md) |
| Translate native system calls | `runtime/ikernel/` | [Native runtime](native-runtime.md) |
| Build and load hosted XNU | `kernel/`, `kernel/prelink/`, `runtime/loader/` | [Hosted kernel](../kernel/README.md) |
| Prepare guest files and services | `profiles/`, `userland/` | [Image format](image-format.md) and [guest services](userland.md) |
| Present frames | `runtime/ikernel-gpuhost/` or the hosted GPU path | [Graphics](gpu.md) and [display](../runtime/display/README.md) |
| Exchange input, audio and sensor data | `runtime/bridges/`, `drivers/` | [Hardware](hardware.md) |
| Connect cellular services | `runtime/bridges/baseband/` and native guest services | [Cellular](cellular.md) |
| Build and package artifacts | `tools/oneios-tool/` | [CLI](../tools/oneios-tool/README.md) and [releases](releases.md) |

## The runtime's code

The [Rust workspace](../runtime/RUST.md) contains the host, loader and bridges. The
[hosted machine model](booter-machine.md) supplies virtual CPUs, timers, interrupts and
virtio devices to XNU. Native iKernel instead uses [process supervision](native-supervision.md).

The native build comes from the selected root's SystemVersion. The hosted manifest
identifies the hosted image only. Check [storage and passcode state](native-storage.md)
for a native root. For app install policy see [optional setup](jailbreak.md) and the
[installer inbox](guest-apps.md#install-user-apps). External receiver input follows the
[CarPlay touch path](carplay.md#receiver-touch).

## Device profiles and bridge selection

[Host detection](../runtime/bridges/hw/host_device.rs) matches Android product model,
device, board platform and SoC properties. It can also read `soc0/machine` and the
device tree's `compatible`. The [CLI mirror](../tools/oneios-tool/crates/oneios-phone/src/host.rs)
has a parity test. Compare `oneios-tool phone status`, `host:` logs and
`xnuhost --host-info`. The switch warns on untested takeover before stopping services.

- A named row supplies defaults below explicit settings. Use `host-device=NAME` to request
  a matching profile or `none` to disable lookup. See [device profiles](hardware.md#device-profiles-and-shared-bridges).
- A complete, unlisted model and codename can produce a temporary profile from panel
  and GPU probes. This creates no host row or ROM profile. Only incomplete identities
  use chipset fallback.
- [Bridge selection](../runtime/bridges/hw/hw_backend.rs) runs before opening devices.
  `hw-backend` defaults to `samsung` unless overridden. `auto` resolves to Samsung for
  known or Samsung hosts and [Treble](treble.md) for other compatible hosts. Use
  `hw-backend-BRIDGE` per interface. Check `hw:` for the selected source and reason.
  Missing interfaces stay off unless [fallback](booter-options.md#profiles-and-bridges)
  applies. Both paths identify evdev capabilities and protect the return keys.

## Session mode and display ownership

`session-mode` controls Android services and display ownership. Hosted XNU supports
hosted and takeover sessions. Native iKernel requires takeover and DRM. The optional
[Gunyah VM](gunyah.md) manages its own session and normally reboots on return.
Its stage preflight can load a module and reserve memory.

## Native session supervision

The MIT [Rust supervisor](../runtime/RUST.md) manages separate GPL iKernel and GPU host
processes. iKernel inherits all online CPUs and allocates Linux memory on demand.
There is no hosted vCPU, virtio, locked RAM block or `memory.max`. Preserve
`ram-session-reserve` for return and the [takeover safeguards](hardware-power.md#takeover-clock-and-return-policy).

- The [realtime band](native-supervision.md#full-resources-and-bounded-realtime) applies to
  eligible guest threads only. The GPU host stays on the fair scheduler.
- [Hardware adapters](native-supervision.md#hardware-adapters) connect panel power,
  fallback frames, input, sensors, battery, torch and audio. The [camera socket](booter.md#native-camera-stream-changes)
  carries preview, stills and control feedback. A single rear source follows lens switches.
  [RAW16 processing](userland.md#native-sensor-still-processing) preserves Bayer data in memory.
- On [DMA-BUF scanout](../runtime/ikernel-gpuhost/PROTOCOL.md), `xnuhost` imports
  gralloc buffers once per ID and flips them without CPU pixel copies. Standard DRM
  releases the previous buffer with the replacing commit's fence. Qualcomm SDE
  self-release can use the previous frame's own `output_fence`.
- An enabled [native SAPD kit](sapd.md#native-ikernel) uses read-only session mounts
  for its payload and launchd cache. Guest launchd supervises the service.
- [Teardown](native-supervision.md#process-supervision-and-teardown) releases scanout,
  restores the framebuffer, stops bridges, reaps descendants and drops DRM master.

## A session, step by step

1. **Verify the installation.** A normal boot uses the selected runtime and guest data.
   [Staging](../oneos/staging.md) is a separate step for installation or an explicit update.
2. **Arm recovery.** The watcher, volume-key readers and wakelock start before Android services stop.
3. **Hand over the hardware.** The switch applies the selected session policy. The Linux
   kernel continues running. The [USB watcher](../oneos/recovery.md#6a-usb-and-adb-during-a-session)
   handles ADB while Android services are unavailable.
4. **Launch the guest.** The supervisor runs in a private mount namespace and cgroup.
   Hosted XNU loads `kernel.kc` into locked memory. Native sessions start the GPU host and
   iKernel. Verify launch, first frame and responsive input separately.
5. **Return to Android.** Hold both volume keys for three seconds or request a return.
   The supervisor shuts down and restores the display, framework and USB state.
   A failed recovery check can restart the phone. See [return checks](../oneos/recovery.md#6-stop-and-return).

## Hosted execution costs

On the S24 Ultra, guest instructions run on the phone's CPU. Hosted XNU incurs a round trip
for each trapped syscall or Mach call. The hosted kernel also adapts 16 KiB code signatures
to 4 KiB pages during startup. See the [measured costs](booter-measurements.md) before
comparing results from different engines.

## Platform limits

One UI protects the data store. Default software keys are publicly derivable.
[KeyMint](keystore-tee.md) can wrap new keys in Android's TEE while preserving
legacy reads. Check [native passcode behavior](native-storage.md#native-iphone-passcode-state)
separately. Build XNU from open source. Apple's kexts and userland come from the
owner's IPSW and must never be redistributed.

## Native memory and CPU accounting

[iKernel](../runtime/ikernel/src/regions.rs) tracks private anonymous read-write memory
in **two 64-entry rings per process**. BSD `mmap` and out-of-line IPC mappings supply
`mach_vm_region`. Mach allocations supply `VM_SHARE` without evicting those mappings.
Replacement, protection changes, fork and exec invalidate notes. Overlap with a tracked
memory entry or a miss uses [host regions](../runtime/ikernel/src/memobj.rs) via
`PROCMAP_QUERY` or a generation-checked map snapshot. The original rendering optimization
was host-tested ([iDroid #3738](https://github.com/tiann/iDroid/pull/3738),
[#3773](https://github.com/tiann/iDroid/pull/3773)).

[Processor reporting](../runtime/ikernel/src/mig/processor.rs) answers `host_processor_info`
with per-CPU information and load ticks. It prefers `/proc/stat`. The per-thread cpuidle
fallback resets after fork and credits low-frequency idle intervals until Linux accounts
for sleep on wake. It leaves affinity unchanged.
