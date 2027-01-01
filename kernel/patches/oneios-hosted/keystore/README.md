# Hosted AppleKeyStore

**The default software service provides compatibility only.** All installations share
publicly derivable class keys. Anyone with the Data store can unwrap legacy items.
Guest APFS does not encrypt the files. Protection at rest depends on One UI's
file-based encryption of `data/data.img`. The hosted service has no passcode, lock,
Secure Enclave, attestation, asymmetric reference keys or backup, escrow or per-user
bags. See [native passcodes](../../../../docs/native-storage.md#native-iphone-passcode-state)
for the separate iKernel implementation.

The optional [KeyMint backend](../../../../docs/keystore-tee.md) wraps new items
through Android Keystore. The guest checks class and both buffer lengths before
each call. Authenticated unwrap errors propagate without a software retry.
Legacy software reads remain available. File protection and guest lock state stay
unchanged.

## Registration and provenance

Keep `com.apple.driver.AppleSEPKeyStore` out of the [prelink roots](../../../../tools/oneios-tool/crates/oneios-prelink/src/roots.rs).
It needs a SEP and would occupy the `AppleKeyStore` class name. The hosted
`IOService` on IOResources and `AppleKeyStoreUserClient` subclass XNU classes
directly, so they need no kernelcache address bindings or original kext exports.

- [0022](../0022-keystore.patch) calls the weak `oneios_keystore_start` from
  `oneios_board_late_start` after GPU startup. Without the archive or with
  `oneios-keystore=0` the service is absent and `MKB_INIT` can fail.
- The [hosted build](../../../../tools/oneios-tool/crates/oneios-kernel/src/hosted_build.rs)
  uses [AKS_COMMIT](../../../pins.sh) `25b0619fcd700be9e3d0289c7a6b7404a6f69df5`
  from [UniXNU/AppleKeyStoreState](https://github.com/UniXNU/AppleKeyStoreState)
  (BSD-2-Clause-Patent). [The generator](../../../../tools/oneios-tool/crates/oneios-kernel/src/build_oneios_keystore.rs)
  stages `NativeKeyStoreEvents.cpp` with its crypto, keybag, keybag file, passcode
  policy, reference key and identity file headers. See `objects.json` for provenance.
  `oneios-tool kernel gen keystore` produces `build/oneios-keystore/liboneioskeystore.a`.
  The build force-loads the archive and runs its initializer inside a module load.
- [OneiOSKeyStore.cpp](OneiOSKeyStore.cpp) follows Droid-VM's `KeyStoreProbe.cpp`
  and `KeyStoreWrap.inc`. [Extended selectors](OneiOSKeyStoreSelectors.inc) derive
  from brunostjohn/ios-on-switch-lmao `9f681c3358` and `fdf962b832`
  (`AKSSelectors.h` and `NativeKeyStoreEvents.cpp`, BSD-2-Clause-Patent).

## Selector contract

Check the generator's staged edits alongside the component. Active hosted routes
can differ from both upstream defaults and standalone selector tests.

| Selectors | Hosted result |
| --- | --- |
| 14, 7, 17, 35 | System bag handle 0, loaded and unlocked since boot. No `systembag.kb` required. Device state DER reports `sls=3` (no passcode). `oneios-aks-sls=N` accepts 0–7. |
| 0, 4, 5, 12, 13, 26, 27, 55, 101, 160 | Component success without output. 9 succeeds with keybag and soft lock off. |
| 8, 32, 107 | With keybag and soft lock disabled, staged dispatch returns success without output for lock requests. Recovery-mode SE support (107) requires no scalar input and exactly one output, zero. |
| 10, 11 | OneiOS class wrap and unwrap preserve existing keychain compatibility. Scalars in are handle and class. Key data uses structures. Wrap also returns the class scalar. |
| 23 | Stable 16-byte RFC 9562 v8 bag UUID for handle 0. Other handles return `kAksNotFound` (`0xe00002f0`). |
| 31, 40, 43 | Component configuration DER (`gp=0`, `guuid` and `uuuid` from device identity), generation and software symmetric reference keys for ctkd. |
| 34, 93 | [Migration](OneiOSKeyStoreMigration.inc) replaces stash creation. Handle plus flags returns one zero scalar (no stash loaded). Handle with optional 18-byte key ID returns no SEP metadata, including for out-of-line output. |
| 100, 115, 102, 103, 139 | Bookkeeping succeeds without output. 102 sets the first-unlock latch, 103 reads it. Memento state returns `kAksNotFound`. |

`native_aks_device_id` derives 32 bytes from a domain label and the Data node's
`oneios,volume-uuid` and `oneios,sha256` with a `kRoot` fallback. The bag UUID
also includes its handle. Strong hooks enable reference keys, disable keybag,
passcode reset, soft screen lock and both per-user modes, and ignore call-detail
reports. Component fallbacks `aks-keybag`, `passcode-reset`, `aks-refkey`,
`aks-per-user` and `aks-screen-lock` cannot override these hooks.

Software wrapping uses RFC 5649 via kernel AES with a 256-bit key per class
(low five bits, A–D = 1–4, keychain = 6–12). Inputs span 1–512 bytes. Round
the length up to eight bytes and add eight for the wrapped size. A changed byte
or wrong class fails with `0xe00002bc`. The startup self-test must pass.
The `com.unixnu.dataprotect-class` extended attribute records protection class,
default D. `owner-dataprotect=0` disables emulation. See [0127 and 0129](../notes-later.md)
for VFS compatibility and mount flags.

On successful asynchronous calls with a non-null wake port, release the transferred
send right with `releaseAsyncReference64`. Unknown methods return `0xe00002c7`.
`oneios-keystore:` logs each selector's first success, error and unsupported reply.
Unsupported diagnostics include bounded scalar values and structure lengths only.
Selectors ≥256 share an eight-message budget.

## Verification

- [Host checks](tests/selectors.cpp) run under `kernel/tests/host.sh`. The
  component upgrade has generator, golden and C++ host coverage. A separate
  OpenSSL comparison matched all 1–512-byte wrap lengths and rejected changes.
- [11 November 2026 QEMU evidence](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/kernel/patches/oneios-hosted/keystore/README.md#tested) showed `DONE MKB_INIT` and working
  keybagd, powerd, backboardd and securityd calls. Selector 107 was unsupported
  in that build. Neither a keychain read across restart nor file-class persistence
  was verified there.
- [S24 Ultra upgrade, 4 December 2026](../../../../docs/migration-24b156-2026-12-04.md)
  showed successful 34/93 replies to datamigrator on 24B156 and `Keybag loaded successfully`.
  This predates the component upgrade.
