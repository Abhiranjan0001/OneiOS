# fairplay-pager/ — in-kernel FairPlay apple_protect_pager driver (hosted XNU)

Vendored from **UniXNU/AppleAuthStore@`ceacc01`** (`kernel-pager/FairPlayPager.c` +
`FairPlayPagerCore.h`), **MIT** (SPDX headers kept intact). The only OneiOS adaptation is the
`unixnu` -> `oneios` rename and the OneiOS default (**ON**); the decryption engine, the 32-byte
per-page record ABI, and the hard invariants are unchanged.

Wired by [`../0138-fairplay-pager.patch`](../0138-fairplay-pager.patch) and paired with
[`../0139-vm-apple-protect-decrypt-err.patch`](../0139-vm-apple-protect-decrypt-err.patch).

## What it does

Hooks `text_crypter_create` so XNU's `apple_protect_pager` decrypts registered `cryptid=1` pages
**per page, on page-in**, letting unmodified Apple App Store Mach-O executables and Frameworks execute
directly from RAM while the on-disk ciphertext, `LC_ENCRYPTION_INFO_64.cryptid=1`, the Apple CMS
certificate chain, the CodeDirectory, entitlements and TeamIdentifier all stay 100% intact.

- **Hot path** (`oneios_fp_page_decrypt`): a brief shared rwlock copies a 224-byte stack snapshot, then
  a completely lock-free, zero-allocation, zero-`printf`, pure-integer (`FP_ARITH=0`) AES-128 + MD5 +
  AES-128-CBC 4 KiB page decrypt, wiping stack key material. Returns `KERN_MEMORY_ERROR` on a fatal
  mismatch (0139 turns that into a clean SIGBUS instead of an infinite `KERN_ABORTED` retry).
- **Attach path** (`oneios_fp_text_crypter_create`): resolves `cd->filename` via a short-lived
  `vnode_lookup` -> `vnode_getattr` -> immediate `vnode_put` (no `vnode_t` retained), and returns an
  opaque generation-stamped handle in `ci->crypt_ops`.
- **Control plane**: root-only (`0600`, `uid==0`) character device **`/dev/oneios_fp`** accepting
  `ONEIOS_FP_IOC_{REGISTER,UNREGISTER,FLUSH_ALL,GET_STATS}`. `copyin()` of the variable-length 32-byte
  per-page records happens strictly **outside** the registry rwlock; temporary buffers and `work16`
  keys are securely wiped before release.
- **Telemetry**: read-only `sysctl kern.oneios_fp_stats` (non-secret counters only).

## Switch and default (owner decision: on by default, off switch kept)

`oneios-fp-pager` boot-arg, **default `1` (ON)**. `oneios-fp-pager=0` disables the
`text_crypter_create` hook; the control device and the sysctl stay available either way (so
`RW_FPDEC_BACKEND_AUTO` can detect the inactive pager via `ENXIO` on `REGISTER` and fall back to the
offline `fpdec` path instead of leaving an unlaunchable `cryptid=1` binary). Changing this default is
an S24 Ultra hardware default, so no tagged release before an A/B phone boot.

The gate (`oneios_fp_pager`) is read, and every device/ioctl privilege check (`uid==0`, `FWRITE`,
`g_fp_ready`) is evaluated, **before** any registry or crypto work — see
`oneios_fairplay_pager_init()` and `oneios_fp_dev_ioctl()`.

## Build wiring (orchestrator, outside kernel/patches/oneios-hosted/)

This directory is a kernel source archive like `fairplay/`. 0138 only provides the weak
`oneios_fairplay_pager_init()` stub and the `oneios_board_late_start` call; the strong symbol comes
from compiling `FairPlayPager.c` here into the kernel link. The one-line registration the orchestrator
must add (new `fairplay-pager` archive: Rust builder, `board.toml` archive entry, hosted defconfig
force-load, and the `kernel/build-hosted.sh` / `kernel/tests/host.sh` archive-list + count) is
recorded in [`../../../docs/research/stream-D-notes.md`](../../../docs/research/stream-D-notes.md).

## Licensing

MIT (file-level SPDX headers preserved). Credit `UniXNU/AppleAuthStore@ceacc01` in `CREDITS.md` and the
release NOTICE (orchestrator-merged).
