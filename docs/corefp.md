# CoreFP files in a hosted image

The Android Apple Music `libCoreFP.so` set is an audit artifact.
The guest does not load Android ELF files at boot. Keep the APK and libraries
private and out of Git and releases. The [hosted software service](guest-store.md#fairplay-service-boundaries)
and [SAPD](sapd.md#hosted-xnu) have separate jobs.

## Choose the operation

- **Inspect an existing log.** Use `oneios-tool corefp boot LOG`. Look for
  `oneios-fairplay: FairPlayIOKit started in software` and selector calls.
  Check for `fairplayd` error 3 or lockdownd and accountsd stalls. A software
  reply cannot establish purchase, attestation or streaming support.
- **Prepare local output.** The [CLI reference](../tools/oneios-tool/commands/corefp.md#placement-and-sapd)
  distinguishes `image fairplay-patch`, which edits a set in place, from
  `image corefp-place`, which writes to a separate empty directory.
- **Update only the staged kit.** Use the manager's CoreFP action only
  for an approved change on a stopped installation. Keep the original
  overlay, manifest and verification lists together. A normal boot or
  kernel update does not require this action.

## What the manager changes

1. [The writer](../tools/oneios-tool/crates/oneios-corefp/src/place.rs)
   reads the staged manifest and local package inputs, including split APKs.
   It prepares `overlay/userland/corefp/lib/arm64-v8a/`, `corefp.json`,
   `STAGED.txt` and a revised `manifest.json`. Repeated entries replace
   their predecessors.
2. [The pinned manager](https://github.com/akshaynexus/OneOS/blob/f09d40318bc2d952a2df67ad896db61481661b51/app-android/app/src/full/assets/root/oneios_root.sh#L1367-L1509)
   validates every `@@COREFP file:` record, count, byte length, digest,
   manifest and kernel reference. Unexpected files fail the update.
   A readable package without the library returns `none` (0). Corrupt
   input or failed writes return `error` (1).
3. The manager moves files individually, then replaces the manifest,
   `image.ids` and `image.sha256`. Interruption can leave a partial update.
   Leave the kernel pair, `kernel.prev/`, runtime and Data unchanged.

Verify `oneios-tool phone image-check` before switching. On a local copy,
`oneios-tool image patches --stage DIR` reports `corefp-kit`,
`kernel-fairplay` and `shim-fairplay` independently. Stop on any mismatch.
Inspect completed writes and restore the saved matching files or retry
the authorized kit update after correcting the cause. Reinstalling the
image requires separate approval.

[Host fixtures](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/corefp.md#L68-L78)
covered 25 libraries from Apple Music 7.1.0-beta, manifest replacement,
invalid hashes, stray files, old tools and missing libraries. The eight
placement checks and [ELF measurements](../tools/oneios-tool/commands/corefp.md#recorded-checks)
do not validate a manager update on a phone.
