# Patch a hosted installation

Use these procedures only for an approved component update on a stopped, matching
hosted installation. [Identify the target and inspect it](build/phone.md#boot-an-installed-system)
before writing. A boot request alone needs none of these steps.

Use new directories under a private, ignored parent. Keep checksum notes outside patch
and backup directories. **Stop on any error, warning or unexpected change.** Staging
writes files individually. Determine which writes completed before retrying.

## Replace the kernel pair

The CLI patch leaves `kernel.prev` and `image.conf` untouched. The manager’s build ID
and kernel SHA can be stale. Verify the actual pair and keep a separate backup.
[Restore kernel](../oneos/protocol.md) can undo unrelated changes.

1. Check `oneios-tool phone sums` and `oneios-tool phone image-check`. Record the build,
   kernel and hash-list digests, manifest and `data.seed` line. Save the verified pair
   with `oneios-tool phone pull-kernel BACKUP_DIR`.
2. Put only the matching `kernel.kc` and `kernel.kc.hashes` in `PATCH_DIR`.
   Preview `oneios-tool phone manifest PATCH_DIR`. Check that only the intended entries
   change. Keep images, manifests, seeds, configuration and unrelated files out of this
   directory. A matching OS manifest can also change build and volume metadata.
3. Run `oneios-tool phone manifest PATCH_DIR --stage`. Check both files again.

   ```sh
   oneios-tool phone pull-kernel READBACK_DIR &&
     cmp PATCH_DIR/kernel.kc READBACK_DIR/kernel.kc &&
     cmp PATCH_DIR/kernel.kc.hashes READBACK_DIR/kernel.kc.hashes
   ```

4. Run [the final checks](#verify-or-roll-back). To roll back with iOS stopped, run
   `oneios-tool phone manifest BACKUP_DIR --stage` and repeat the readback into a new
   directory against `BACKUP_DIR`.

## Replace a hosted add-on

1. Back up the existing `kernel.kc.gpuaddon` and `overlay/userland/owner-trust.json` with
   `oneios-tool phone addon --backup ADDON_BACKUP`. A first installation has no sidecar
   to save. Plan its rollback separately.
2. Check that the replacement retains every unrelated payload. `addon FILE` replaces the
   **whole sidecar**. Stop if a single requested change cannot preserve the others.
   Use the matching trusted `FILE.cdhashes` or `--cdhashes LIST`. The CLI checks the
   list's syntax without proving it belongs to the blob.
3. Run `oneios-tool phone addon FILE`. Repeat `addon --backup` into a new directory.
   Compare the sidecar to `FILE` and verify the expected CDHash additions to owner trust.
4. For rollback, check for intervening trust changes before restoring both files with
   `oneios-tool phone manifest ADDON_BACKUP --stage`. Recheck both originals.
   `addon --remove` leaves trust entries and prior writes to guest Data in place.

`oneios-tool phone refresh-addons --sapd-kit DIR` is a **combined update**. It requires
a consistent hosted image, existing SAPD install and matching trusted unpacked kit and
runtime. [The updater](../tools/oneios-tool/crates/oneios-phone/src/refresh_addons.rs)
replaces the runtime add-on, places SAPD and replaces 12 public kit files in separate
steps. Back up all affected components. A sidecar backup alone cannot restore the kit.

## Verify or roll back

Run `oneios-tool phone image-check`, `oneios-tool phone sums` and `oneios-tool phone preflight`.
Compare with the saved state. `image-check` compares manifest entries against `image.sha256`.
It excludes mutable configuration and cannot verify an unlisted sidecar. `sums` prints
recorded runtime hashes. Full preflight hashes the runtime, checks image identities and
normally rehashes image files under 64 MiB. Use the readbacks above to verify actual bytes.

If verification fails, leave iOS stopped. Preserve originals and receipts, diagnose
the mismatch and limit rollback to the affected files. A verified patch does not start
iOS. [Boot separately](build/phone.md#boot-an-installed-system) only when requested.

## Why both files matter

On the S24 Ultra (24B156, runtime 0.1.49, OneOS 0.5.100), `xnu.macho` changed without
a new build ID. Prelink took 7 seconds with 666 good stubs and no audit failures, yet
`ready 1` hid a stale `kernel.kc.hashes` manifest entry. `image-check` caught it.
A live checkpoint also returned an empty guest log, which cannot prove zero failures.
Use [log collection](agent-workflows.md#phone-diagnostics) and `log summary` rather
than counting every occurrence of `panic`.
[Original staging evidence](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/phone-staging-flow.md)
records the six input pins, shader checks, update receipt and reversible `kernel.prev` swap.
