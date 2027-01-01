# Native XNU virtual machines on Android

Gunyah is experimental. [Cris](https://github.com/crisazas) demonstrated
native EL1 XNU on **one base Galaxy S25 (SM-S931B)** with 24A446.
The generic KVM path, packaged OneiOS runner and newer guest kits have
host coverage only. A first Gunyah launch can fail, freeze or restart the
phone. **Locked Samsung SM8650 firmware is blocked.**

Use the [existing installation workflow](../CLAUDE.md#existing-phone-installations)
for a normal boot. Keep the installed image, Data and selected engine.
Building, preparing a new guest, installing a boot module, changing engines
and resetting guest data are separate decisions. The [OneOS switch](../runtime/scripts/oneios_switch.sh)
requires explicit Gunyah selection. A completed stage or S25 profile alone
does not select it. Automatic profiles require iKernel.

**Return behavior differs by engine.** In a Gunyah session hold both
volume keys for **1.5 seconds**. The packaged [session](../runtime/scripts/oneios_gunyah.sh)
and [KernelSU defaults](../runtime/gunyah/ksu/oneios-gunyah-boot/settings.conf)
use `RETURN_MODE=reboot` after a successful VM boot. Expect a full Android
restart and possible loss of temporary root. The contributor's in-place
return was specific to that run. See [recovery and logs](#logs-in-a-report).

## 1. Execution paths compared

| Path | Requirements | Evidence |
|---|---|---|
| Hosted XNU | `xnuhost` runs an XNU build with `CONFIG_XNU_HOSTED=y` inside Linux | Established hosted path on S24 Ultra. No hardware hypervisor needed |
| Generic KVM | Read/write `/dev/kvm`, compatible crosvm and native EL1 kernel | Host-tested only. No Qualcomm modules required |
| Generic Gunyah | Accessible `/dev/gunyah`, firmware permission, compatible host modules and crosvm | Generic runner host-tested only |
| Galaxy S25 Gunyah | `engine=gunyah`, separate guest disk, KMS session, matching GKI modules | [Cris's original phone results](#8-verification-status) on SM-S931B |

[Hosted XNU](booter.md) relays iOS syscalls and Mach traps from Linux
tasks to vCPUs. Earlier round trips cost about 70 µs per syscall and
30 µs per page fault, roughly 20–30 times iPhone costs on those operations.
Native XNU handles exceptions in guest EL0/EL1 using hardware stage-1 and
stage-2 translation. Droid-VM supplies virtio-mmio GPU, block, input,
sound, network and media devices. This changes the cost model without
predicting whole-app performance.

## 2. Generic KVM and Project Treble

KVM requires kernel support and access in the session's security context.
An unlocked bootloader alone establishes neither. The generic runner uses
`hw-backend=auto` or `treble` for standard HAL, evdev and sysfs interfaces.
See [hardware bridges](hardware.md) for device-specific coverage.
The S25 session has its own KMS, input and hardware bridges.

## 3. Firmware refusals

The [SM-S928B survey](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/gunyah.md#L73-L88) on SM8650 GKI 6.1 found `/dev/gunyah`,
`gunyah_loader` and `gh_rm_drv`. Resource Manager refused the OEM QTVM
image (VMID 49, PAS ID 34, `VM_AUTH_IMAGE` `0x5600000a`, error 6).
Other VM starts failed. A memory-lend launch panicked and reset the phone.
The kernel also had allocation and SCM VMID defects. **Do not start a test
VM to determine eligibility.**

The session's `--check-device` reads properties and the prior start record
without starting a guest. It treats the SM-S931 family specially. Only the
B variant has the phone evidence described here.

| Exit | Meaning |
|---|---|
| 0 | No known block. First-start safety remains unknown |
| 3 | Samsung SM8650 or `pineapple` with locked or unknown lock state, including affected S24, Fold6 and Flip6 models. This refusal is unconditional |
| 4 | Boot identity changed after a recorded launch attempt and before evidence of guest life |
| 5 | Prior crosvm launch reported `GH_VM_START failed` |

On other models `.gunyah-start` records the attempt before module loading,
then `ran` after display or console activity, `refused` on rejection, or
clears after other failures. A forced restart during startup can count as
a reset. The record is firmware-specific. Leave `gunyah-force=0` in place.
Forcing a retry can repeat a reset and skip memory checks. It cannot
override the Samsung firmware block.

## 4. S25 preflight and memory limits

The switch verifies access to the device and the staged root-owned runtime
script before stopping One UI. The full `--check-stage` **can modify the phone**.
It can repair settings, install or load the hugepage module and attempt
live reservations. A quick status check skips that work.

1. Match the GKI branch (6.1, 6.6 or 6.12). Other kernels fail preflight.
   The [GPL-2.0 host modules](references.md) include `gunyah-host-share`,
   `gh-unmovable` and `udmabuf`. The 6.1 build also carries `gunyah-kvcalloc`.
   Only GKI 6.6 has a phone result. The runner also needs crosvm and
   `edk2-gunyah.fd` from `lib/gunyah`.
2. Verify `droidvm-disk.img`, `os.img`, `systemos.img`, `app.img` and
   `data.seed` under `/data/local/tmp/oneos-ios`. The session can create
   a missing `data.img` on first use. It refuses symlinked, non-file or
   empty existing data disks. Stop if unexpected files are missing. Recover
   the matching set from a verified backup before any further attempt.
3. Keep headroom for Android and return. The Stage-2 check needs at least
   144 free or CMA-backed 2 MiB pages (288 MiB). The script limits the 4 KiB
   tail to 1,408 MiB after an observed wall around 1,536 MiB. It budgets
   in 32 MiB steps and refuses less than 1,664 MiB usable guest memory.
   Passing the hugepage minimum alone cannot guarantee a boot.
4. The S25 script prefers `sec_touchscreen`, otherwise direct multitouch.
   It selects a single SDE plane on the base S25 and split planes on
   SM-S938 or panels at least 1,440 pixels wide. It requires battery
   temperature from a thermal zone or power supply. The [auto thermal profile](../runtime/gunyah/src/s25.rs)
   steps at 41.5, 44.5 and 46.5 °C and stops at 48.5 °C. Keep safeguards
   active and return immediately on warnings.

With temporary root, the module can load only after Android starts.
Fragmentation may leave too few pages even after bounded acquisition.
Preflight then refuses while One UI still runs. On persistent KernelSU the
optional boot module supports early reservation. Installation is a separate
persistent change, with automatic launch off by default. The [original
settings and recovery notes](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/gunyah.md#L479-L494) record the 512/2,048 page targets,
1,536 MiB CMA floor, 768 MiB system reserve and 3/3/25 acquisition settings.
The late-load path has host coverage only.

## 5. Building the native VM XNU kernel and Format 1 image set

Start with the [build prerequisites](building.md), a matching profile,
local firmware inputs and sufficient space on the build volume. Keep Apple
files, derived images, the prelinked kernel and owner keys outside Git and
releases. For the S25 stack use [the ordered build](#the-build-in-order).
Before a requested switch, check the [device and stage requirements](#4-s25-preflight-and-memory-limits).
A native kernel alone cannot establish that the VM can start.

The [native kernel script](../kernel/build-native-vm.sh) selects
`oneios_defconfig`, refuses `CONFIG_XNU_HOSTED=y` and isolates output in
`out/kernel-native-vm/`. Its `--check` checks tools, configuration and paths
without compiling or downloading. `--overlay-only` fetches and applies the
[Galaxy S25 patches](../kernel/native-vm/gunyah/README.md) in a disposable
worktree under `KERNEL_OUT/src`. It recreates that directory from HEAD.
Keep edits and rollback artifacts elsewhere.

The default `GUNYAH_OVERLAY=1` prepares the S25 tree, including board,
prelink pairs, storage, ArmCpu and UniXNU-droidvm patches. For plain KVM
the separate kernel build uses `GUNYAH_OVERLAY=0`. Both produce `xnu.macho`,
its build record and series under `builds/<id>` via `current`.
A separate **native** prelink is required to create `kernel.kc`.

For an existing, matching native KVM collection and fetched 24A446 inputs,
build a local [Format 1 image set](image-format.md) from the repository root.

```sh
oneios-tool build image 'profiles/ios-27.0.1-iPhone18,2.toml' --repo . --no-fetch \
  --vm-backend kvm --kernel-kc out/kernel-native-vm/24A446/kernel.kc \
  --out out/image-kvm/24A446
```

The [image builder](../tools/oneios-tool/crates/oneios-imagebuild/src/host.rs)
checks adjacent kernel and source build records, refuses known hosted
kernels and writes `vm-backend` plus `hw-backend=auto` to
`overlay/userland/xnuhost.conf` for KVM, Gunyah or auto. Existing unrelated
lines survive. The mutable `config/xnuhost.conf` takes precedence.
`--allow-hosted-kernel` is a test exception. It cannot convert a hosted
collection into a native one.

## 6. Switches

The image builder and [shared switch catalog](../runtime/switches/src/lib.rs)
default `vm-backend` to `xnuhost`. This describes the backend setting.
The app's `engine` choice and the standalone [native runner](../runtime/gunyah/src/config.rs)
are separate. These backend settings are omitted from the hosted `switches:` line.

| Setting | Standalone runner behavior |
|---|---|
| `vm-backend` | Defaults to `auto` inside the runner. Try accessible KVM, then eligible Gunyah. Refuse if neither is available. `xnuhost` also refuses here and directs the caller to the hosted runtime |
| `gunyah-mem-mib` | `0` or `auto` uses available KVM memory or Gunyah hugepages with `ram-session-reserve`. Explicit runner range 512–32,768 MiB. The shared catalog accepts a broader 0–65,536 range |
| `gunyah-vcpus` | `0` or `auto` uses host topology. Explicit range 1–8 |
| `gunyah-crosvm` | Empty or `auto` discovers the binary. Otherwise provide a validated path |
| `gunyah-force` | Default `0` respects preflight. See [firmware refusals](#3-firmware-refusals) |

## 7. Commands

The following are standalone runner checks for an authorized test environment
with the Android runtime installed. Set `IMAGE_DIR` to an existing native
Format 1 set and `SESSION_DIR` to a separate session directory. The runner
requires an image even for a plan. These commands do not launch a VM.

```sh
oneios-gunyah probe --json
oneios-gunyah check --image "$IMAGE_DIR" --vm-backend kvm
oneios-gunyah run --image "$IMAGE_DIR" --session "$SESSION_DIR" --vm-backend kvm --dry-run
```

`bridgectl gunyah` also lists devices, hugepages, modules and crosvm.
`--hypervisor` belongs to crosvm. Real runner sessions record the runtime
and chosen hypervisor at startup and shutdown. A dry run only prints a plan.
Retained telemetry classifies Gunyah separately and leaves KVM uncategorized.

### Runtime and package

With the [Android toolchain](building.md) installed, choose one build scope.

- `oneios-tool build runtime gunyah` builds the dynamic runner in
  `out/gunyah/bin/`. An optional output directory overrides that location.
  Dynamic linking allows the hardware bridge to load `libagm.so`.
- `oneios-tool build runtime --with-gunyah out/stage` builds the runtime
  and requires the runner. The normal runtime build includes it when the
  crate exists. `WITH_GUNYAH=1` also requires it.
- `oneios-tool build package --with-gunyah 0.1.0-dev` additionally requires
  the [host files](#the-build-in-order) under `out/gunyah/host` or
  `GUNYAH_HOST_DIR` and the usual [package inputs](releases.md).
  `GUNYAH_BIN` can supply a matching prebuilt arm64 runner. It cannot
  replace the host files. A staged executable gets mode `0755` and
  `gunyah_runner` in `runtime.json`. Without it that field is absent.

[Release CI](../.github/workflows/release.yml) builds and caches host files
and packages both engines. Local releases include Gunyah unless excluded
with `--no-gunyah`. `--gunyah-host-dir DIR` reuses host files. The optional
[guest kit](#on-phone-setup-with-the-guest-kit) is a separate package input.

## 8. Verification status

[Cris's Galaxy S25 record](s25.md) covers a locked SM-S931B, `pa1q`,
`S931BXXUCDZIF`, SM8750, GKI 6.6.127 and temporary root. No partition was
flashed. His December 13 native 24A446 run reached the Lock Screen, Home,
Settings and stock apps using Droid-VM/crosvm, eight Oryon cores with CLPC,
direct multitouch, Adreno 830 Metal at 2.5–4.5 ms/frame and fixed 120 Hz.
It used 6,528 MiB in 2 MiB hugepages, `gh_hugepage_reserve` v11 and
1,024 MiB parcels, then returned in place.

<p align="center">
  <img src="images/gunyah/lockscreen-s25-gunyah.jpg" alt="iOS 27 Lock Screen in native EL1 on a Galaxy S25" width="270" />
  &nbsp;&nbsp;
  <img src="images/gunyah/homescreen-s25-gunyah.jpg" alt="iOS 27 Home Screen in native EL1 on a Galaxy S25" width="270" />
</p>

[Other contributor measurements](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/gunyah.md#L358-L374) recorded 1179×2556 direct
KMS at 120 Hz, 1.5–4.2 ms Metal frames, 7.1–7.4 GiB guest RAM and 3–8% idle
CPU. Cris reported native `en0` Wi-Fi, AirDrop, Bluetooth, AirPods, BLE
AirTag discovery, audio, haptics, sensors and hardware codecs. Precision
Finding needs UWB, absent on this model. Small GPU allocations crossing
Gunyah and crosvm still stall heavy blur and modal animations in Photos
and Shortcuts.

These are contributor results. [Historical host checks](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/gunyah.md#L334-L354) and
[CI](../.github/workflows/gunyah.yml) cover overlay application, image and
runner validation, switch parsing, packaging and simulated preflight.
They establish no phone result for the packaged runner, KVM, newer guest
builds, the S25 Ultra or other phones.

## 9. The Galaxy S25 Gunyah runtime (by Cris)

The [original OneOS work](https://github.com/crisazas/OneOS/tree/ios) by
[Cris](https://github.com/crisazas) is Apache-2.0. See [credits](../CREDITS.md)
and [kernel patch provenance](../kernel/native-vm/gunyah/README.md) for
`f7d1d9a7`, OneiOS adaptations and upstream MIT, APSL-2.0 and
BSD-2-Clause-Patent terms. Host modules retain GPL-2.0.

### On-phone setup with the guest kit

Only prepare a guest for an explicitly requested setup with the session
stopped, a matching OneOS app and trusted runtime, sufficient storage,
network access or local IPSW, and a verified backup of existing guest data
and configuration. **Reset Gunyah setup** deletes the Gunyah stage,
including its Data disk, and the preparation directory. It leaves the
installed OneiOS image in place. Reset is unnecessary for ordinary startup.

1. Check the kit's `kernel-seed/manifest.json` and matching GPU add-on.
   The [supported seeds](../tools/oneios-tool/crates/oneios-tool/src/build_gunyah/ios_builds.rs)
   are 27.3 (24C69), 27.2.1 (24B156) and 27.0.1 (24A446).
   The app's **Prepare Gunyah guest** uses
   `oneios-tool build gunyah prepare --runtime /data/local/tmp/oneios/runtime`
   on the phone. It does not start a session.
2. [Preparation](../tools/oneios-tool/crates/oneios-tool/src/build_gunyah/prepare.rs)
   looks for `image/` beside the runtime or `--images DIR`. It hard-links
   the three system volumes and `data.seed` for a compatible set. It still
   needs the kernelcache, device tree and BuildManifest (about 24 MB) from
   the IPSW. `--source IPSW` supplies a local source. An unpacked iKernel
   root cannot replace a Format 1 set.
3. With no installed manifest or matching seed, setup can fetch and build
   the newest image supported by the kit. A damaged matching image fails
   validation. Confirm the intended build before allowing a fallback.
   The tool signs local root policies, prelinks the native kernel and
   assembles the boot disk. `.oneos-ios.prepare` holds resumable work
   and the owner's private key. Protect that key.
4. [Publication](../tools/oneios-tool/crates/oneios-tool/src/build_gunyah/stage.rs)
   reuses a complete stage with existing Data. Without Data it can replace
   an older system set. An incomplete stage gets all five guest files
   together, boot disk last, preserving `data.img` and unrelated files.
   Never mix an existing Data disk with a different iOS build. Stop on
   mismatch and use the matching backup.

Progress repeats every 30 s for unmetered steps. The original app stopped
after 30 minutes without output. Check for completed files before resuming
an interrupted setup. Guest reuse and the newer kernels have host coverage only.

### The build, in order

Use a Linux build host, [toolchain prerequisites](building.md) and a path
without spaces. See the [component reference](../tools/oneios-tool/commands/components.md)
and [Rust build definitions](../tools/oneios-tool/crates/oneios-tool/src/build_gunyah/mod.rs)
for exact pins, outputs and prerequisites.

- crosvm needs the Android NDK (`ANDROID_NDK_HOME`), Rust 1.85.1, Meson
  and libclang. EDK2 needs AArch64 GCC, NASM, iasl, UUID headers and Clang.
  Disk assembly needs dosfstools and mtools. Use `--jobs` or `JOBS` to
  bound parallel builds and firmware submodule checkout.
- Only `host-mods` and `hugepage` use DDK containers by default
  (android14-6.1, android15-6.6, android16-6.12). For native Linux builds,
  `oneios-tool build gunyah host --no-docker` uses [verified archives](https://github.com/akshaynexus/OneiOS/commit/f3cd12e1b)
  and [omits module BTF](https://github.com/akshaynexus/OneiOS/commit/5550624d8) when `pahole` is missing. Both changes adapt
  [NoNameBuilder's PR #561](https://github.com/akshaynexus/OneiOS/pull/561) ([`ec859354`](https://github.com/akshaynexus/OneiOS/commit/ec85935415f8b2c4ccacac9ef926560742f3f819) and [`130c5f39`](https://github.com/akshaynexus/OneiOS/commit/130c5f3925305ca42ceec13d5d8e6a4c555df012)).
  Budget about 3.2 GB for the first x86-64 download under `out/gunyah/ddk`.
  Arm64 hosts need native Clang and LLVM.
- The static `kapi_check` helper uses make, awk, AArch64 GCC, ar or llvm-ar,
  tar, xz and a private Debian sysroot. Without a compiler, unzip can
  extract the verified v12 helper only for matching source and ABI inputs.

**For the reusable kit**, `oneios-tool build gunyah guest-kit` builds
loaders and all seeds. Add `--build 24A446` to limit it to one build.
The [seed packager](../tools/oneios-tool/crates/oneios-tool/src/build_gunyah/seed.rs)
checks native build records, file hashes and permitted inputs. Each build
needs its own GPU add-on beside the session kernel or under
`lib/gunyah/addon/<BUILD>` via `GUNYAH_ADDON_DIR`. The kit excludes finished
boot disks and Apple files. The release option is
`oneios-tool release VERSION --skip-tests --gunyah-guest-kit`.

**For local 24A446 assembly without the kit**, keep all steps on the same
revision and build. The Gunyah builder otherwise defaults to 24C69.

1. Prepare kernel inputs, the image set and local root policies.

   ```sh
   B=24A446
   P='profiles/ios-27.0.1-iPhone18,2.toml'
   scripts/image/kernel-inputs.sh "$P"
   oneios-tool build image "$P" --repo . --vm-backend gunyah --no-kernel --out "out/image-gunyah/$B"
   oneios-tool build gunyah policies --build "$B"
   ```

2. Build the native kernel against `out/gunyah/verified-root/RootAnchor.c`.
   Use the overlay's native pairs and [native prelink](../tools/oneios-tool/crates/oneios-prelink/src/build.rs)
   to retain EL1 instructions. Stop on failed audit or mismatched inputs.

   ```sh
   ONEIOS_OS_PROFILE="ios-27.0.1-$B" kernel/build-native-vm.sh
   N=out/kernel-native-vm
   oneios-tool prelink build --native --kernel "$N/current/xnu.macho" \
     --kernelcache "out/kernel-inputs/$B/kernelcache.macho" \
     --profile "$N/src/kernel/unixnu/profiles/os/ios-27.0.1-$B/profile.toml" \
     --reviewed "kernel/prelink/reviewed-$B-v54.json" \
     --more-reviewed "kernel/prelink/lead/reviewed-lead-$B-v54.json" \
     --more-reviewed "kernel/prelink/user/reviewed-user-$B-v54.json" \
     --pairs "$N/src/kernel/prelink/pairs-$B.json" --stubs "kernel/prelink/stubs-$B.json" \
     --xnuprelink external/XnuPrelink --out "$N/$B" --repo .
   ```

3. Build the matching GPU add-on, loaders, device tree, trust cache and
   disk. Then build the host files and package with a local version.
   `build gunyah all` combines host, loaders, policies, ADT and disk only.

   ```sh
   oneios-tool build guest all --build "$B"
   oneios-tool build gunyah loaders adt disk --build "$B"
   oneios-tool build gunyah host
   oneios-tool build package --with-gunyah 0.1.0-dev
   ```

4. Stop here for a host build. For separately authorized deployment to a
   stopped test phone, verify the target, matching runtime, backups and
   free space. `oneios-tool build gunyah stage --build "$B" --serial "$SERIAL"`
   writes the guest files over ADB, skipping matching size and SHA-256.
   It creates a sparse Data disk if absent (16 GiB by default). It does
   not install the runtime or launch the VM. Verify the full matching set
   before any later switch.

## Logs in a report

Capture the actual model, firmware, runtime, guest build, selected engine,
termination reason, return mode and Android boot identity. Confirm working
One UI and restored services after return. The KMS sentinel holds
`/data/local/tmp/crosvm-kms.lock` until the chord or crosvm exit. If the
VM never booted, the script attempts recovery without a full reboot.
`soft-reboot` restarts Android userspace and `fast` attempts in-place
HAL, SurfaceFlinger and zygote restoration.

Use OneOS or `oneios-tool log bundle --stage DIR --out out/report.zip`
on a local copy. Set `DIR` to the OneiOS stage and retain the sibling
`oneos-ios/logs/` directory.
The [bundle](../tools/oneios-tool/crates/oneios-common/src/logs.rs)
includes `gunyah-session.log`, `gunyah-crosvm.log`, `gunyah-console.log`
and `gunyah-bridge.log` when present. Earlier [black-screen report #420](https://github.com/akshaynexus/OneiOS/issues/420)
had only `switch.log`. Review logs for private information before sharing.
