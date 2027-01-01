# Hosted XNU patches

[xnuhost](../../../runtime/RUST.md) enters XNU through the
[host-call ABI](../../../runtime/xnuhost/include/xnuhost/hostcall.h).
[iKernel](../../../docs/native-runtime.md) has a separate implementation.

1. Match the device, engine and iOS build. Keep each change in a separate numbered
   patch under `#if XNU_HOSTED`. Check the [application order](series) against the
   pinned base and gate diagnostic hooks before evaluating pointer arguments.
2. Run `kernel/tests/host.sh` and [build the collection](../../../docs/build/kernel.md).
3. For a separately authorized phone test, [back up the existing kernel pair](../../../CLAUDE.md#existing-phone-installations)
   and stage only verified replacements. Preserve Data and the installed image.

## How far it boots

See [device results](../../../README.md#devices) for current phone evidence.
Early QEMU and test-kernel traces describe specific experiments. Run QEMU only on
explicit request. The [original patch record](https://github.com/akshaynexus/OneiOS/blob/06aefb0ae31653b13d43756cb82443c01aa40c97/kernel/patches/oneios-hosted/README.md)
preserves historical section links and line numbers.

## Maintenance references

| Topic | Contracts and failure modes |
| --- | --- |
| [Machine layer](notes-boot.md) | [Return to user](0002-README.md), [root and Data](0004-README.md), [text fixups](0025-README.md) |
| [Application startup](notes-initial.md) | Icons, crash loops, TLB ordering and fault-around |
| [Interrupts and drivers](notes-drivers.md) | SMP, audio, freezer and free pages |
| [Scheduling](notes-startup.md) | LaunchServices, memory, accounting and CPU migration |
| [Services](notes-services.md) | Keyboard, shared regions, interrupts, cameras and Bluetooth |
| [Resource costs](notes-overhead.md) | Job policy, kernel callouts, wired memory and unmapping |
| [Device compatibility](notes-compatibility.md) | Galaxy A56, Mi A3, GPU, CPU frequency and storage |
| [Patches 0118–0139](notes-later.md) | Add-ons, upgrades, launch constraints and power transitions |

Driver contracts cover [HID](hid/README.md), [display](display/README.md),
[codec](codec/README.md), [network](net/README.md), [baseband](baseband/README.md),
[keystore](keystore/README.md), [FairPlay](fairplay/README.md) and the
[optional pager](fairplay-pager/README.md).
