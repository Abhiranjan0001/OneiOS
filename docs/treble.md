# Treble hardware discovery and GSI operation

[Hardware profiles](hardware-platform.md#7e-samsung-treble-and-automatic-backends) · [Porting](porting.md) · [GSI command reference](../tools/oneios-tool/commands/gsi.md)

Treble lets OneiOS use vendor interfaces on a stock Android kernel.
Selecting a Treble bridge changes how that component finds hardware.
Installing a Generic System Image (GSI) replaces a system partition.
**An ordinary boot or hardware diagnosis requires no partition changes.**
Keep the installed engine, firmware, image and settings for a boot.

## Inspecting a new Treble phone (read-only)

Use an authorized device. Keep the hardware capture private. It can
contain boot arguments, identifiers, physical addresses and device trees.

1. Run `oneios-tool phone gsi probe` for adb or Fastboot/Fastbootd state.
   Record slot layout, dynamic partitions, encryption and available recovery.
2. With iOS stopped and root adb available, run
   `oneios-tool phone hw --out out/private/treble`. Use an unused directory.
   [The collector](../tools/oneios-tool/crates/oneios-phone/src/hw.rs)
   writes `hw.txt` and `treble.txt` on the host. It reads named files only.
   A recursive sysfs or proc walk previously panicked an S24 Ultra.
3. For the full classification use `bridgectl treble` in a rooted Android
   shell with the runtime binaries on PATH. To replay an existing private
   getprop dump and filesystem fixture offline, run this from `runtime/`.
   The smaller `phone hw` report alone cannot reproduce all probes.

   ```sh
   ONEIOS_HOST_PROPS=phone.props ONEIOS_HOST_ROOT=/path/to/snapshot \
     cargo run --locked -p onebridges --bin bridgectl -- treble
   ```

4. Check `treble: recommended hw-backend`, CPU ISA, `power/dvfs`, `input`
   and `treble host-hal: ready|degraded|missing`. Resolve each reason.
   `ok` means inspection completed. Verify actual calls, first visible
   frame, input and safe return separately.

For a specifically authorized component test, save `oneios-tool phone conf show`
privately and change only the relevant setting while iOS is stopped.
For example, `oneios-tool phone conf set hw-backend-backlight=treble`
overrides the global choice. Check the `hw: backlight:` reason, actual
brightness node and restoration on return. Restore the previous setting or
run `oneios-tool phone conf unset hw-backend-backlight` if originally absent.
Keep the S24 Ultra's Samsung defaults. See [fallback rules](hardware-platform.md#7e-samsung-treble-and-automatic-backends).

## Interpret the inventory

[Discovery](../runtime/bridges/hw/treble.rs) reads `manifest.xml` and
`manifest/*.xml` under both `/vendor/etc/vintf` and `/odm/etc/vintf`,
up to 512 KiB per file and 128 fragments per directory. Each HAL declares
its transport, name, version and instances through `fqname` or interface
and instance elements. A declaration can outlive a service.

- Stable AIDL uses `/dev/binder`, servicemanager handle 0 and VINTF
  stability `0x3f`. [Hal::open](../runtime/bridges/hal/mod.rs) requests
  a named service, checks `_NTF` and reads its version (zero if unavailable).
  Keep transaction order aligned with frozen AIDL. Static Rust bridges
  use their own connections and ordinary Binder loopers.
- HIDL uses `/dev/hwbinder` and hwservicemanager. Check the actual vendor
  partition. A newer framework alone cannot supply a missing AIDL HAL.
- [The readiness matrix](../runtime/bridges/hw/treble_hal.rs) combines
  VINTF, Binder availability, device nodes, libraries and input. It covers
  the following five groups.

| Group | What to verify |
|---|---|
| Graphics and display | Composer, allocator, mapper, Vulkan ICD, render node and SurfaceFlinger or DRM/KMS. Look for `gpu: treble probe:` and the selected card. |
| Camera | [AIDL or HIDL provider](../runtime/bridges/camera/README.md). Compare `hal: using camera provider` with manifest instances. `ONEIOS_CAMERA_PROVIDER` accepts `legacy/0` or a qualified instance. |
| Audio and media | Audio or audio.core, `libaaudio.so`, Codec2 IComponentStore and `libmediandk.so`. Test [playback](hardware-audio.md) and [codec](hardware-video.md) independently. |
| Connectivity | IWifi, ISupplicant, IHostapd, IBluetoothHci and IRadio. Check `wifi: treble: discovered primary STA interface` and the live controller. |
| Sensors and haptics | ISensors, IVibrator, evdev force feedback. A sensors declaration cannot substitute for [SSC service 400](../runtime/bridges/sensors/README.md). Generic ISensors FMQ delivery remains open. |

### Device lookup and safety

- [Input inventory](../runtime/bridges/hw/treble_input.rs) reads event0–63
  sysfs properties and 32/64-bit EV, ABS and KEY masks without opening
  event devices. Classify by capabilities. Any power or volume key sets
  `never_grab`. Mi A3's `fts_ts` event2 also advertises KEY_POWER for wake
  and remains a direct touchscreen. The measured scan-to-iOS delay was
  103–408 µs. Never grab return keys or write `/sys/power`.
- [Power discovery](../runtime/bridges/hw/treble_power.rs) classifies
  cpufreq policies 0–15 (related CPUs, min/max and governors), GPU
  devfreq and cooling devices 0–31 (type, current and maximum state).
  [ADPF sessions](../runtime/bridges/hal/power.rs) need IPower v2, thread
  replacement v4 and extended work duration v5. Never call setMode or
  setBoost. A 128-byte vendor field fits a count and at most 31 distinct
  live session threads. Reject empty, foreign, stale or oversized lists.
  A 45-ID request caused a kernel failure upstream.
- [Thermal](../runtime/bridges/thermal/README.md) and
  [battery](../runtime/bridges/battery/README.md) readers use IThermal
  and IHealth. Check the actual SKIN and BATTERY sources if absent in
  the HAL. Exclude trip pseudo-zones and reverse/OTG supplies. Keep
  [the 55 °C battery return and 60% or stricter CPU ceiling](hardware-power.md)
  active in takeover, including standalone GSI.
- [Backlight lookup](../runtime/bridges/brightness/README.md) includes
  named panel and LED nodes. Verify sensor availability independently.
  Station discovery checks `wlan0`, `swlan0`, `mlan0`, `wifi0` and `wlp1s0`
  for wireless evidence. Exclude P2P and AP interfaces.

From `runtime/` run `cargo test --locked -p onebridges treble` and
`cargo test --locked -p xnuhost --lib hw_backend`. [Discovery tests](../runtime/bridges/hw/test_treble.rs)
and [subsystem tests](../runtime/bridges/hw/test_treble_subsystems.rs)
cover mixed AIDL/HIDL, missing vendors, Qualcomm, Tensor, MediaTek,
older KGSL, bitmask widths, key protection and Samsung defaults.
[Binder tests](../runtime/bridges/tests/hal_binder.rs) use simulated
services. Confirm actual vendor transactions on each target.

## Native iKernel GSI on iOS 27.3

For existing installations follow [service recovery](#service-recovery).
The following operations require separate authorization. Record the
original slot and preserve Android, existing runtime, root, settings and
recovery media before any replacement.

### Host build

Use a Linux host with [image tools](build/tools.md), a compatible base GSI
and [iKernel prerequisites](build/ikernel.md). The first command builds
components under `out/ikernel`. The second creates a separate system image.
Neither installs software on a phone.

```sh
oneios-tool build ikernel rust gpu guest
oneios-tool build gsi image --base inputs/treble-base-gsi.img \
  --out out/treble/oneios-ikernel-27.3-gsi.img
```

Check the image's `.sha256` and `.json` sidecars, ownership, labels and
available partition space. Keep Apple files and private keys out of the
GSI, Git and releases. [The transformation](../tools/oneios-tool/crates/oneios-gsi/src/transform.rs)
removes the Android UI, `lmkd.rc` and `com.android.virt`. [Init triggers](../scripts/treble/oneios-treble.rc)
handle encrypted and unencrypted data. [The launcher](../scripts/treble/oneios-treble-init.sh)
keeps root adb reachable through configfs including non-`g1/b.1` gadgets,
stops HIDL and AIDL composers to free DRM master and starts iKernel.
Use a trusted USB connection.

### First setup and installation choices

For an authorized fresh setup with root adb and stopped iOS, supply an
unpacked, [complete runtime package](build/ikernel.md) with `runtime.sha256`
as `RUNTIME_DIR` and private verified 24C69 firmware as `FIRMWARE_DIR`.

```sh
oneios-tool phone gsi stage --runtime "$RUNTIME_DIR" --profile 24C69 \
  --firmware "$FIRMWARE_DIR"
```

[Staging](../tools/oneios-tool/crates/oneios-phone/src/gsi.rs) updates
the runtime first, prepares a fresh root and fills missing Treble settings.
A later failure can leave the new runtime installed. Confirm the staged
binaries and root identity with `oneios-tool phone gsi probe` before launch.
Omitting firmware and image preserves the root but still updates the
runtime and configuration. `--image` replaces a whole image set.

Choose **one** route from the [GSI reference](../tools/oneios-tool/commands/gsi.md).

- **Live test.** `oneios-tool phone gsi standalone start` stops Android
  and HWC without writing a partition. It can unblank the panel and raise
  a backlight below 25% to half brightness. Check `standalone status`.
  `oneios-tool phone gsi standalone stop` can force termination after 12 s.
  It restarts HWC and Android and restores only a saved nonzero brightness.
  Verify the framework and panel, especially if the display was dark.
- **Fastboot.** For Android on A and a replaceable B, inspect
  `oneios-tool phone gsi flash --image out/treble/oneios-ikernel-27.3-gsi.img --slot b --dry-run`.
  Confirm the image separately. Removing `--dry-run` writes B and selects
  it even without `--reboot`. Dynamic layouts can require Fastbootd.
  Partition deletion, AVB changes and overwriting Android are distinct
  destructive operations.
- **Legacy static A/B.** With A active, `oneios-tool phone gsi install-slot-b`
  overwrites B from A, transforms B and selects it. It does not install the
  host-built image.

Keep bootloader fallback available. Verify startup, sustained input,
display, thermal readings and recovery before separately authorizing
`oneios-tool phone gsi mark-good`. It marks the **running** slot successful.
`oneios-tool phone gsi switch-android` selects A for a subsequent boot.
It cannot reconstruct a damaged partition.

### Service recovery

1. On a flashed GSI read `oneios-tool phone gsi service status` and
   `oneios-tool phone log --follow`. An Android splash can remain while
   stopped. After `TZ-xpu-uio` the runtime can hold the first automatic
   start. Preserve [previous logs and pstore](build/diagnostics.md)
   before retrying.
2. For authorized control use `oneios-tool phone gsi service stop` or
   `oneios-tool phone gsi service start`. Confirm status after the
   asynchronous request. A service restart leaves slot retries intact.
3. Verify `os_version=27.3 os_build=24C69`, launchd, runningboardd,
   `scanout: first flip committed` and actual interaction. Use
   [Mi A3 recovery](laurel-sprout.md) for reboot loops and one-launch
   Turnip comparisons.

## Compatibility limits

On older ARMv8 hosts [shared-cache preparation](../tools/oneios-tool/crates/oneios-fwprep/src/cache.rs)
handles missing PAC, RCpc and LSE2 (`objc_msgSend`). iKernel uses
[first-trap rewriting](../runtime/ikernel/src/plain_forms.rs) for PAC, BTI,
LDAPR and eligible FP16 moves. [PACGA stubs](../runtime/ikernel/src/loader.rs)
cover shared caches and standalone Mach-O. [ISA compatibility](../runtime/ikernel/src/isa_compat.rs)
covers FP16, SHA3, LSE, RCpc2, SB, DIT and DC CVAP. Linux before 5.9
has a `close_range` fallback. Native startup needs no hosted A64T sidecar.

[GPU startup](../runtime/xnuhost/src/ikernel_host/run.rs) selects staged
Turnip on KGSL or allows PanVK without KGSL. A custom driver defaults to
`TU_DEBUG=nocb` unless the environment or a [Mi A3 preset](laurel-sprout.md)
overrides it. `ikernel-gpu-adapt=1` passes `--adapt` (`IDROID_VULKAN_ADAPT=1`)
for the optional Vulkan 1.1/1.2 adapter.

[KMS](../runtime/ikernel-gpuhost/PROTOCOL.md) uses a connected internal
connector on card0–7 in Treble mode with card0 fallback. Non-S24 Ultra
hosts or drivers missing modifier support default to linear scanout
(`IKERNEL_SCANOUT_UBWC=0`). Preserve the S24 Ultra KGSL/Turnip UBWC path when
supported. [The scanout window](../runtime/ikernel-gpuhost/src/scanout_window.rs)
can query GraphicBufferMapper for a modifier and retry linear allocation.
Legacy Flip waits on the input fence before page flip. DRM physical
dimensions allow automatic PPI. A GPU node alone cannot qualify an
[automatic profile](gpu-paths.md#automatic-profile-graphics).

[Xiaomi Mi A3](laurel-sprout.md) reached 720×1560 scanout and runningboardd
on encrypted 24C69. A 60 Hz mode says little about actual frame pacing.
Earlier hosted 24B156 resets persisted 218–352 s after power-on even after
GPU page faults disappeared. [The original comparisons](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/treble.md#L159-L201)
also recorded a 256 MiB SVM slice per client, roughly 18 GB scanned per
10 s with little change, IB1-only BO lists and no soft-dirty tracking
on Linux 4.14. Preserve GPU memory headroom and a killable host. The
separate `libmemevents.so` startup abort restarted lmkd every 5 s.

## Design references

[TrebleDroid](https://github.com/TrebleDroid) informed VINTF and vendor
fallbacks. [Open Mapple](https://github.com/open-mapple) separates common,
SoC and device support across MT6781, SM7150 and Pixel 4a ports.
OneiOS keeps generic discovery separate from GPU classifiers and device
quirks. See [OneOS and Droid-VM](references.md) and [community ports](forks.md)
for transport and board provenance.
