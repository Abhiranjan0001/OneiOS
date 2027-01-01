# Project Treble and GSI

[CLI reference](../README.md)

For a normal [boot beside One UI](phone.md), leave slots and partitions alone.
This reference covers native iKernel iOS 27.3 (`24C69`) on unmodified `/vendor` HALs,
with direct CPU, RAM and GPU access and no Gunyah VM.

## Project Treble iKernel GSI builder & flasher (`build gsi`, `phone gsi`)

### Host artifacts

| After `oneios-tool build gsi` | Effect |
| --- | --- |
| `assets --out DIR` | Renders `oneios-treble.rc` and `oneios-treble-init` for inspection. |
| `transform ROOTFS_DIR` | **Modifies the tree in place.** Use a disposable copy. Removes Android UI, `lmkd.rc` and `com.android.virt`, edits `init.rc` and `build.prop` idempotently and installs FBE-aware startup files. |
| `image --base BASE.img --out OUT.img` | On Linux without root, converts sparse or raw ext4 or EROFS to ext4. Use `fakeroot` and `e2fsdroid` for ownership and labels. `--size-mib N` sets size. `--stage-runtime DIR` embeds a package checked for Apple files. |

Check `OUT.img.sha256` and `OUT.img.json`. Output is sparse with `img2simg`,
raw with `--raw` or without the converter.

### Installed state and partitions

**Get explicit authorization for each replacement, partition write, slot change or reboot.**
Record the original slot and preserve recovery files. `switch-android` only selects A.
It cannot recover overwritten partitions. These commands after `oneios-tool phone gsi` are alternatives.

| Command | Effect and limits |
| --- | --- |
| `probe` | Inspects adb or Fastboot/Fastbootd state. Output can include slots, dynamic `super`, FBE, GPU, DRM, VINTF HALs and root readiness. Supports `--json`. |
| `stage --runtime DIR` | Requires root and stopped iOS. Updates runtime and `runtime.sha256` **before** root preparation. Keeps the existing root without firmware or image arguments. `--config FILE` pushes settings. Otherwise fills missing `engine=ikernel`, `hw-backend=auto` and `hw-backend-fallback=1`. |
| `export-img OUT.img` | Copies `system_b` to the host. `--raw` skips sparse conversion. |
| `flash --image IMG --slot b --dry-run` | Queries Fastboot and prints the plan. Skips file existence checks. Without `--dry-run`, writes system and activates the A/B target even without `--reboot`. Dynamic partitions may require a reboot into Fastbootd. |
| `install-slot-b` | Legacy static A/B with A running. Overwrites B from A, transforms B and activates it without marking it successful. Read [write order](#partition-write-order) first. |
| `switch-ios`, `switch-android` | Select B or A through bootctl or Fastboot. These and both installation commands accept `--reboot`. |
| `mark-good` | Marks the current slot successful, clearing rollback attempts. Verify boot and recovery first. |
| `standalone start` | Stops Android and HWC for a live adb launch without flashing. Uses `--conf FILE` on the phone or the stage config. Only the legacy `--engine xnu` test path consumes `--cpus` and `--ram`. |

For authorized first setup, `stage --firmware DIR` with the required runtime prepares
`ikernel-root` and `disks/disk0s1` directly, without a hosted image or `24B156` root.
Adjacent regular `.key` files transfer privately. Keep them out of Git and the GSI.
`--image DIR` stages a **whole image** first. The [stage code](../crates/oneios-phone/src/gsi.rs)
targets `24C69` even with a different `--profile` and ignores `--skip-root-check`.
If `ikernel --check-root` reports `incomplete iKernel root` during preparation,
preserve the root and [check repair prerequisites](native.md#preparation) before retrying.

For a live launch, preserve `logs/xnuhost.log` before `standalone start`
clears it. `standalone stop` can force termination after 12 s or signal
xnuhost processes by name if the PID is missing. It attempts to restore
brightness, HWC, SurfaceFlinger and Android. Confirm `standalone status`
and functional Android UI. The flashed service has separate recovery controls.

### Partition write order

`install-slot-b` first recreates `/data/local/tmp/oneios-gsi-work`.
It requires static partitions, root and an accepted source AVB state.
The [installer](../crates/oneios-phone/src/gsi.rs) mirrors boot, vendor,
dtbo and vbmeta **before** checking whether `system_b` is mounted.
A refusal there leaves those four writes in place. It then copies and
modifies system, including removal of Android UI files. `bootctl` selects B.
`--ios-build` sets the advertised build (default `24C69`). `--seclabel auto`
resolves to the init label on this path because no policy tree is supplied.

The [flash plan](../crates/oneios-gsi/src/flash.rs) defaults to B, also accepts `a` or `current`
and rejects a reported locked bootloader. `current` falls back to B on A/B when the
current slot is empty. A or single-slot `system` requires `--allow-slot-a`.
`--delete-product` removes a logical partition. `--vbmeta IMG` writes AVB metadata.
`--disable-verity` also passes `--disable-verification` to Fastboot and requires
`--vbmeta`. AVB writes precede any Fastbootd transition. Failure can leave partial changes.

### Service recovery

1. On a booted GSI, `service status` shows init state, slot, uptime and boot reasons.
   `service start` and `service stop` request asynchronous changes to `oneios_treble`
   without changing the slot or successful flag. Check status again.
2. For recovery, `oneios-tool phone -s SERIAL gsi recover --slot b` waits once for root adb,
   checks the expected slot and service definition (including init rc during early boot),
   then requests a stop. `--pstore FILE` saves up to 4 MiB in a new private host file.
3. After `GSI held after TZ-xpu-uio reset`, collect `oneios-tool phone pull-log OUT --native --stopped`
   before restarting. Missing or inconsistent launch records block collection.

`stacks HOST_PID` reports waits and signals launchd or its direct guest child for a private
`xnuhost.log` dump after checking session, executable, parent, start ticks and caught SIGPWR.

Mi A3 defaults to uncompressed Turnip and a conventional notch. Roll back with
`ikernel-turnip-uncompressed=0` or `ikernel-dynamic-island=1`. For one stopped Mi A3 slot B
start with matching runtime, staged Turnip and no explicit `TU_DEBUG`, choose one
`service start` option. Verify `sysmem,noubwc` for `--turnip-sysmem-once` or
`noubwc` for `--turnip-auto-once` in the GPU host log.
