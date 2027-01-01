# 0004 — Hosted disks, root mount and Data initialization

[Patch 0004](0004-root-mount-launchd.patch) connects the [host's image set](../../../docs/image-format.md)
to UniXNU's owner-root path. These rules apply to hosted XNU. Native iKernel has a
[separate store](../../../docs/native-storage.md).

> [!WARNING]
> Booting a hosted image against the wrong Data store can erase it. If the store appears
> damaged or the seed changed unexpectedly, stop before boot. Preserve the original store,
> image and manifest. Confirm the matching set before proceeding. A kernel or add-on update
> must leave `data.seed` alone. Reformatting and reseeding require explicit authorization.

## Storage and trust

- [OneiOSHostedStorage.cpp](storage/OneiOSHostedStorage.cpp) starts after IOKit bootstrap in
  `bsd_init`. It loads IOStorageFamily and APFS, registers the source-built `IOBlockStorageDevice`
  beneath the original class, then the driver and personality. A standalone kernel lacks
  the collection's kexts and cannot supply disks. `oneios-tool kernel gen storage` builds
  `liboneioshostedstorage.a` with the IOStorageFamily class from `7edb88f`, replacement
  registration and late initializers. The [hosted defconfig](../../device/configs/oneios_hosted_defconfig#L38-L49)
  enables `CONFIG_XNU_SOURCE_STORAGE`, owner audit, trust, cache, manifest, Data,
  union and board launch policy. Its `CONFIG_XNU_OWNER_ROOT_VOLUME_UUID` is all zeros.
- [OneiOSHostedDisk.cpp](storage/OneiOSHostedDisk.cpp) adapts UniXNU NativeVirtioBlock.
  Each `virtio-mmio-N` or `data-store` node has a block device with a 1 MiB bounce buffer.
  `hosted_blk.c` masks interrupts for MMIO host calls such as
  `oneios_hosted_mmio_read32`. The host usually
  completes I/O during notify. With `VIRTIO_BLK_F_LATE_FLUSH` (private bit 23), a host
  thread runs `fdatasync` while the driver yields with `IOSleep(1)`. A timeout resets the
  device after 60 s for late flush or 5 s otherwise. An invalid reply fails that I/O.
- [xnuhost](../../../runtime/xnuhost/src/imageset.rs) verifies each chunk of `os.img`,
  `systemos.img` and `app.img` on first read (normally 1 MiB). `oneios,verified` carries
  the chunk list's SHA-256. `native_verified_block_root_authorized` requires a live
  read-only backing disk with this property. Hosted XNU uses this policy in place of
  UniXNU VerifiedRoot's signed block hashes. The boot manifest uses SHA-384 over the
  digest and volume UUID. Use the image UUID at runtime.

## Mount order

1. `/chosen/root-matching` selects the OS UUID on disk 0. After root verification,
   `native_owner_cache_prepare` mounts SystemOS by UUID as a read-only union over `/`
   and publishes the boot manifest.
2. `native_owner_data_prepare` selects the APFS volume by the `data` disk role regardless
   of UUID. It mounts the volume at `/private/var` and runs the seed checks below.
3. Before launchd, `native_board_launch_policy` overlays `/private/var/oneios/preboot`
   on `/private/preboot` with bindfs. It binds `/System` and `/usr` below `Cryptexes/OS`
   and mounts the verified App volume read-only at `Cryptexes/App` by UUID.
4. The policy can spawn `/private/var/oneios/bin/oneios-init`. A timer assigns its
   bootstrap port after a launchd job has one. Its absence is nonfatal.
   `load_init_program_at_path` starts `/sbin/launchd`. See [service updates](notes-later.md)
   for existing installations and [job policy](notes-overhead.md) for `disabled.plist`.

## First start and seed checks

`oneios_hosted_data_device` checks the first 4 KiB for `NXSB` at byte 32. A read error
stops startup. **If the signature is absent, the kernel treats the disk as blank** and
spawns the guest's `newfs_apfs -e -x -v Data` with the whole disk. It waits up to 300 s
per attempt and retries without `-x` only on exit 64 (20F66, wait status `0x4000`,
[issue 73](https://github.com/akshaynexus/OneiOS/issues/73)). The disk and APFS volume
can take up to 10 s and 30 s respectively to appear.

| `/private/var/.oneios-seed` | Action by `oneios_hosted_data_seed` |
| --- | --- |
| Matches the seed's `oneios,sha256`, or present with no verified seed hash | Keep Data unchanged. |
| Absent or cannot open | Require the seed disk and unpack the archive. Write the marker last. |
| Differs from a supplied 64-character hash | Zero the first 64 MiB of the Data disk, then request `XH_HALT_RESTART` (normally a [host re-exec](../../../runtime/xnuhost/src/session.rs)). The next start reformats it. Erase failure returns `EIO`. |

The kernel reads `oneios,bytes` of pax tar, preserves numeric owners, modes, symlinks and
`LIBARCHIVE.xattr.*`, and rejects absolute paths, `..`, traversal through symlinks and
unsupported entry types. `oneios_kern_mkdir/symlink/unlink` wrap kernel-path VFS calls.
A SHA-256 mismatch returns `EAUTH` and leaves the volume unmarked. With no hash, the
marker reads `unverified`. The [user-space helper](../../../userland/helpers/oneios-seed.c)
is a reference for extraction, outside the boot path.

The [original host test](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/kernel/patches/oneios-hosted/0004-README.md#tested) matched contents, types, modes and link targets
for 6,024 files, 14,813 folders and one link. It lacked ownership and xattr coverage.
See [early boot evidence](notes-boot.md) for the subsequent collection test.
