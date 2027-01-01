# Hosted XNU FairPlay pager

[Patch 0138](../0138-fairplay-pager.patch) supplies a weak initializer and calls it
from `oneios_board_late_start`. The [hosted generator](../../../../tools/oneios-tool/crates/oneios-kernel/src/build_oneios_fairplay.rs)
compiles [FairPlayPager.c](FairPlayPager.c) into `liboneiosfairplay.a` alongside
the [IOKit service](../fairplay/README.md) and requires the strong
`_oneios_fairplay_pager_init` symbol. The two components have independent gates.

`oneios-fp-pager=1` is the default. Setting 0 disables the `text_crypter_create`
hook while keeping the control device and read-only statistics available.
Registration then returns `ENXIO` so `RW_FPDEC_BACKEND_AUTO` can detect an inactive
pager. Require an S24 Ultra A/B boot before shipping a default change.

## Invariants

- For registered `cryptid=1` Mach-O pages, `apple_protect_pager` operates on page-in.
  On-disk ciphertext, `LC_ENCRYPTION_INFO_64`, CMS chain, CodeDirectory, entitlements
  and TeamIdentifier stay intact.
- `/dev/oneios_fp` is root-only (0600, UID 0). Require readiness for all ioctls
  and `FWRITE` for `REGISTER`, `UNREGISTER` and `FLUSH_ALL`. `GET_STATS` and
  `kern.oneios_fp_stats` expose only non-secret counters. Keep `copyin` of the
  variable 32-byte-per-page record array outside the registry lock. Wipe temporary
  buffers and `work16` keys before release.
- Attach uses `vnode_lookup`, `vnode_getattr` and immediate `vnode_put`.
  `ci->crypt_ops` holds an opaque generation-stamped handle. Retain no vnode.
- Each 4 KiB page uses a 224-byte stack snapshot under a short shared lock.
  After unlocking, the integer-only path (`FP_ARITH=0`) performs no allocation
  or logging and wipes stack key material. [Patch 0139](../0139-vm-apple-protect-decrypt-err.patch)
  propagates fatal `KERN_MEMORY_ERROR` as SIGBUS to avoid endless `KERN_ABORTED` retries.

## Provenance

[UniXNU/AppleAuthStore](https://github.com/UniXNU/AppleAuthStore) `ceacc01`,
`kernel-pager/FairPlayPager.c` and `FairPlayPagerCore.h`, with follow-ups
`6721554` and `5f35c8e`. OneiOS adapts naming and the default. Preserve the MIT
SPDX headers, [credits](../../../../CREDITS.md) and release NOTICE.
