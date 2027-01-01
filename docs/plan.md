# Why OneiOS first hosted XNU on Linux

The [10 November 2026 proposal](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/plan.md)
targeted iPhone18,2 userland (iOS 27.0.1, `24A446`) on one Galaxy S24 Ultra
(SM8650, Adreno 750, One UI on Android 17, locked bootloader, late-loaded
KernelSU 3.3.0, SELinux enforcing). The design preceded phone
testing. Development skipped the standalone probe phase.

Use [architecture](architecture.md) for current engine selection,
[device results](../README.md#devices) for compatibility and
[the build guide](building.md) for procedures. Native iKernel and hosted
XNU now share the Android supervisor. They implement Darwin differently.

## What carried over from OneOS

[Fahad Ali Javed's OneOS](https://github.com/fahadalijaved/OneOS) and
[WeWaffles' OneLineage](https://github.com/WeWaffles/OneLineage) showed how
to switch frameworks on one Linux boot. OneOS reported Infinity-X 4.1
on the SM-S928 with KernelSU. Its guest Android could use Linux, Binder
and vendor HALs directly. The iOS binaries expected roughly 560 BSD calls,
Mach traps, MIG services and interfaces from Apple's closed kernel extensions.

| OneOS precedent | Consequence for OneiOS |
| --- | --- |
| Size and SHA-256 checks on staged `system.raw` and framework files | Verify the [image set](image-format.md) and matching runtime before switching. Derive Apple files locally from the user's restore archive. |
| Guest mount namespace, separate data and protections for vold, keystore, Gatekeeper and Weaver | Keep the stage separate from One UI data. Constrain guest processes and expose hardware through specific bridges. |
| Stop the zygotes and Android framework while the kernel and essential vendor services stay up | Arm independent recovery before the stop. Preserve Android's storage, key, thermal and radio services. |
| In-place return against a saved baseline, reboot on failed recovery | Outside the guest, watch both volume keys for a three-second hold, restore services and verify Android. Reboot can lose temporary root. |

The proposed overlay would have run the guest in a full-screen app
with One UI active, costing an estimated 3–4 GB of guest memory. Current [session modes](booter-takeover.md#determine-the-active-session)
use the [Android manager ABI](../oneos/interface.md). The manager owns
the switch. Guest code must never grab the return keys.

## Alternatives considered

These [effort estimates](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/plan.md#3-the-approaches)
were for a single engineer in 2026. They measure neither implementation
time nor present-day performance.

| Approach | Estimated person-weeks | Original tradeoff |
| --- | ---: | --- |
| 1a. Translate Darwin calls in user space | 8–12 for a shell, 150–300+ for SpringBoard | Matching closed clients of Mach IPC, IOSurface, IOGPU, IOMobileFramebuffer, sandbox and APFS across releases looked costly. [Native iKernel](native-runtime.md) subsequently implemented a translation engine. |
| 1b. Host source-built XNU with original kexts | 45–80 including GPU and switch | Preserve XNU semantics. Replace privileged execution and pay Linux trap and fault overhead. This became hosted XNU. |
| 1c. Add a Darwin personality to Linux | 100+ | A Cycada-style kernel integration would couple Mach IPC and the Mach-O loader to each kernel build. KernelSU alone did not establish module compatibility. A fault could panic Android. |
| 2. Run native XNU in crosvm on Gunyah | 8–14 | Avoid hosted traps at the cost of firmware, memory and module dependencies. The target phone is now blocked. |

[Darling's arm64 port](https://github.com/darlinghq/darling/pull/1818)
ran Mach-O command-line programs using a rebuilt libSystem. Apple's
`libsystem_kernel` in the shared cache issues `svc #0x80` directly.
Both user-space options needed a trap layer. UniXNU and Droid-VM had
already reached SpringBoard with iPadOS 27.0.1, making their guest
kernel and drivers a starting point for 1b.

The locked bootloader ruled out a native Mu-Silicium/DarwinBoot reboot
switch. The proposed OnePlus 15, 11 and 10 ports fell outside the initial
scope. Apple's `vresearch101` kernel assumed SPTM/TXM and GXF/SPRR
facilities unavailable on the target Cortex cores. The existing vphone
VM remained a comparison for IORegistry, daemon calls and logs. Its
kernel and potentially sepOS-bound Data were unsuitable as a guest image.

## How hosted XNU meets the ABI

The design drew on gVisor systrap, User-Mode Linux SKAS and Darling's
`mldr`. One Linux process hosts the kernel and vCPU threads. Each guest
task has a Linux process, a freestanding stub and threads that run until a
trap, fault or preemption. The [hosted machine reference](booter-machine.md)
describes the current address map and lifecycle.

| Constraint | Implementation and reason |
| --- | --- |
| Darwin syscall number in x16, Linux number in x8 | [Seccomp](../runtime/xnuhost/src/task.rs) traps calls outside the stub. `SIGSYS` preserves the register frame. Shared memory and futexes connect the [stub](../runtime/xnuhost/stub/src/main.rs) to the host. |
| XNU controls fault resolution and protection | Guest page tables remain authoritative. A permitted fault maps RAM into the task with `MAP_SHARED\|MAP_FIXED`. Invalidation removes or reprotects the Linux mapping. Preserve 16 KiB userland fixups and signatures on 4 KiB pages. |
| EL1 operations and high kernel addresses | Relocate the collection into the host window. Adapt the machine layer and [emulate remaining privileged instructions](booter-machine.md#trapped-instructions). Check embedded pointer assumptions when changing kexts. |
| Shared-cache pointers across arm64e tasks | Fork without exec preserves Linux PAC keys. Plain arm64 threads use per-thread key controls. [iOSPlus10 and UniXNU](../kernel/profiles/iphone18-2-ios27.md#board-patch-selection) informed the shared-key design. |
| Linux leaves `TPIDRRO_EL0` zero | Redirect validated executable reads to `TPIDR_EL0` for thread-specific data. Avoid data and link-edit pages. Embedded literals can match instruction words. See [thread registers](booter-machine.md#system-calls-and-thread-registers). |

Keeping XNU supplied the semantics of ports, messages, vouchers,
kqueues, workloops, workqueues, ulocks, memory entries and the shared
region used by launchd and XPC. The [prelink](../kernel/prelink/README.md)
combines the source kernel with reviewed Apple components such as AMFI,
CoreTrust, sandbox, IOHIDFamily and APFS. Original trust caches and the
owner trust bundle cover different binaries. Keep all Apple files out
of Git and releases.

## Changes from iPadOS

The [24A446 iPhone profile](../kernel/profiles/iphone18-2-ios27.md)
records the move from iPad17,3 (J820AP) to iPhone18,2 (V54AP).
The XNU 12377.121.6 base carries Darwin 26 changes. Kernelcache hashes,
AMFI entry point, class addresses, fileset review, volume UUIDs and trust
data belong to the target build. A common Darwin release does not make
the two profiles interchangeable.

- **Identity and input.** MobileGestalt, the device tree and artwork
  must agree on a phone. Use phone panel geometry and scale, digitizer
  and side buttons. The iPad's trackpad, TopCase roots and pointer fixes
  were specific to that device. Check setup, SIM and biometric prompts,
  Dynamic Island and always-on layout separately.
- **Security and services.** Hosted AppleKeyStoreState and SoftwareAES
  stand in for some services without an Apple SEP. This design supplied
  no Face ID or Secure Element. See [KeyMint](keystore-tee.md) and
  [native passcode state](native-storage.md#native-iphone-passcode-state).
  The first profile had to tolerate an absent baseband and unimplemented
  hardware. [Cellular support](cellular.md) now depends on engine and device.
- **Devices.** The proposal called for dedicated host drivers. The
  [implemented board](booter-devices.md#board-and-interrupts) reuses
  virtio interfaces for block, display, HID, audio, networking and media.
  Linux keeps the hardware drivers. Earlier native SM8450 ports informed
  patch selection and userland policy without supplying the phone's UFS,
  Wi-Fi or Adreno drivers.

<a id="55-host-drivers-the-vendor-hal-side"></a>
## Host drivers and the graphics protocol

The original hosted graphics candidate combined NativeMetal,
metal2vulkan, Turnip, virtio-gpu native contexts and `drm2kgsl`.
QuartzCore and RenderBox hooks need per-cache review. Preserve IOSurface
wait ordering, buffer ownership and GPU sandbox grants. Check the
[installed graphics path](gpu-paths.md) before applying old measurements.

Reims implements the device protocol spoken by AppleParavirtGPU. The
Metal bundle's IOGPU user-client ABI ends inside that kext. Connecting
the two directly would miss a protocol layer. The proposed fallback
mixed kexts from different kernelcaches and required device emulation.
[Native iKernel's GPU host](gpu-native.md) has its own integration.
The [section 5.5 driver comparison](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/plan.md#55-host-drivers-the-vendor-hal-side)
also identifies the VideoToolbox contract and Droid-VM commits.

<a id="8-side-note-the-gunyah-vm-on-this-phone"></a>
## Gunyah on the S24 Ultra

The [section 8 proposal](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/plan.md#8-side-note-the-gunyah-vm-on-this-phone)
predated the Samsung firmware refusal. Droid-VM documented SM8650
allocation failures and a separate
[SCM VMID issue](https://github.com/Andy312432/android_kernel_samsung_sm8650_gunyah/commit/b2ffff284b1f8b6cd79c280fb746b27fb6f0cbae).
The 6.1 `gunyah_kvcalloc` module addressed only the allocation issue.
A later memory-lend attempt reset the S24 Ultra. **Do not test-launch a
VM on locked Samsung SM8650.** [Cris's S25 result and Gunyah requirements](gunyah.md)
apply separately. Never change engines to recover a failed boot.

## Original acceptance criteria

The [milestone estimates and sources](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/plan.md#7-milestones)
describe the initial design. These criteria explain what the benchmarks
were intended to establish. See [current validation requirements](../CLAUDE.md#verification).

| Milestone | Intended evidence |
| --- | --- |
| M0–M2, task and kernel bring-up | Trap and mapping correctness, shared PAC state, low-address kext compatibility, IOKit matching, PID 1 and IOSurface create/lock. The M0 probe phase was dropped. |
| M3, userland | launchd as PID 1, working launchctl and shell, correct system version and 30 minutes without a panic. |
| M4, presentation | Lock Screen, swipe to Home and open Settings. Compare boot time and frame rate separately. Earlier VM references were about one minute on four vCPUs and 3–10 fps under TCG. |
| M5, Adreno 750 | MetalCheck, gfxprobe, GFXBench and Home Screen paging at panel rate. See [driver and test provenance](references.md). |
| M6, services | Safari networking, video with sound and an installed IPA running. |
| M7, switch | Home Screen with Android framework stopped, recorded memory and recovery to unlocked One UI on the same boot ID. Check failure recovery separately. |

## Provenance

OneiOS's own code is [MIT licensed](../LICENSE). Keep upstream terms
with each component, including UniXNU's BSD-2-Clause-Patent, XNU's APSL,
DroidVM's GPL-3.0 and OneOS's Apache-2.0. OneLineage-derived scripts have
WeWaffles' separate terms. Reusing script text requires the applicable
permission. See [credits](../CREDITS.md), [kernel notices](../kernel/NOTICE.kernel)
and [component references](references.md).
