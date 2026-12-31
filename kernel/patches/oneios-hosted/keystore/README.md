# kernel/patches/oneios-hosted/keystore: the AppleKeyStore service in software

Owner: q5-keystore (job Q5 of the board's queue of 2026-11-11). With `0022-keystore.patch`.

**The default software backend is not a security boundary.** Its class keys are derived from a constant in
`OneiOSKeyStore.cpp`. Whoever can read the Data store (`data/data.img`) can unwrap keys it wrapped, and no file on the Data volume
is encrypted by the guest. The store is protected by what One UI gives the file (the phone's own file-based
encryption of `/data`), nothing more. There is no passcode, no lock and no Secure Enclave. It exists so that iOS's
daemons find the service they expect and the keychain can store items.

`OneiOSKeyStoreTEE.inc` adds opt-in new writes through an Android KeyMint key and can still read legacy software
wraps. The kernel validates the class and both buffer lengths before each call. An authenticated unwrap error is
returned to the caller. The guest's Data file protection still comes from One UI. See the
[KeyMint build and test notes](../../../../docs/keystore-tee.md) for the experimental prerequisites.

## Why

The S24 Ultra has no Secure Enclave, and the collection's `com.apple.driver.AppleSEPKeyStore` (the real
`AppleKeyStore` class, a SEP client) is left out of `kernel.kc` (`oneios-tool prelink roots`, `FORCE_OUT` in `tools/oneios-tool/crates/oneios-prelink/src/roots.rs`). Without a
service of that name, launchd logged `failed to find AppleKeyStore service` and its keybag boot task
`MKB_INIT: FATAL KEYBAG ERROR: failed to load system bag`.

**AppleSEPKeyStore must stay out of the roots.** This service registers a class named `AppleKeyStore`; with the
original in the collection the name is taken, `oneios_keystore_start` says so and starts nothing. Nothing in the
collection's closure links against the original kext (`kernel.kc.prelink.json` "closure"), so nothing else changes
in the prelink.

## What it is

| Piece | From | What |
|---|---|---|
| `AppleKeyStore` (IOService on IOResources) and `AppleKeyStoreUserClient` | UniXNU's **AppleKeyStoreState**, `NativeKeyStoreEvents.cpp` and its six headers, BSD-2-Clause-Patent, pinned at `AKS_COMMIT` 25b0619fcd700be9e3d0289c7a6b7404a6f69df5 (`kernel/pins.sh`; `external/Droid-VM-UniXNU/drivers/AppleKeyStoreState`), compiled with hosted dispatch and logging edits | The matching class MobileKeyBag's event registration looks for, and the answers to libaks's state queries |
| `OneiOSKeyStore.cpp` | here, after Droid-VM's `package/KeyStoreProbe.cpp` and `KeyStoreWrap.inc` | the start, the class keys, wrap and unwrap, migration replies, and selector logging |
| `oneios-tool kernel gen keystore` | `tools/oneios-tool/crates/oneios-kernel/src/build_oneios_keystore.rs` (was `build-oneios-keystore.py` here), after `kernel gen aes` | `build/oneios-keystore/liboneioskeystore.a` in the kernel build tree |
| `0022-keystore.patch` | here | `oneios_keystore_start()` called from `oneios_board_late_start` (`osfmk/arm64/oneios_host.c`); `owner-dataprotect` on by default (`bsd/vfs/kpi_vfs.c`) |

Unlike the software AES, the two classes subclass `IOService` and `IOUserClient` of the kernel itself: no binding to
an original class of the collection is generated, and nothing depends on the kernelcache's addresses.

What the guest gets:

- **A system keybag that is always loaded, with no passcode.** `aks_get_system` (selector 14) answers handle 0;
  keybagd needs no `systembag.kb`, and `/private/var/keybags` stays empty (`docs/userland.md`, tweak `keybag`).
  The lock state (selector 7) is "unlocked since boot"; the device state (17, 35) is the DER set libaks parses,
  with `sls` = 3 (MobileKeyBag's "no passcode set", Droid-VM's iPadOS 27 value; boot argument `oneios-aks-sls=N`
  for another). Selectors 0, 4, 5, 12, 13, 26, 27, 55, 101 and the component's 160 succeed with no output; 100 and 115
  are answered by OneiOS dispatch with no output; 9 succeeds (native, no keybag or soft lock).
- **Additional iOS 27 selectors, native component answers and async wake-port leak fix** (`OneiOSKeyStoreSelectors.inc`,
  ported from `brunostjohn/ios-on-switch-lmao` `AKSSelectors.h` / `NativeKeyStoreEvents.cpp`, `BSD-2-Clause-Patent`,
  commit `9f681c3358`; plus AppleKeyStoreState 25b0619 native paths):
  `aks_get_bag_uuid` (23) still uses OneiOS's stable 16-byte per-device RFC 9562 v8 UUID for handle 0 (SHA-256 of
  `/arm-io/data-store`'s `oneios,volume-uuid` + `oneios,sha256`, falling back to `kRoot`) and `0xe00002f0`
  (`kAksNotFound`) for other handles; the component's native `bagUuid` is bypassed so existing UUIDs do not change.
  Native AppleKeyStoreState now answers selectors 8/32 (lock state; `native_aks_soft_screen_lock()` is 0, so they
  return `kIOReturnUnsupported` when the keybag is off), 31 (configuration DER with `gp=0` and `guuid`/`uuuid` from
  `native_aks_device_id()`, superseding the old NotFound), 40 (generation) and 107 (SE support in RM, Unsupported with
  keybag off). OneiOS still answers `aks_memento_get_state` (139) with `0xe00002f0`, `aks_notify_state_set` (102) /
  `aks_notify_state_is_set` (103) with the first-unlock latch, and the bookkeeping selectors 100/115. On any
  successful async call (`rc == kIOReturnSuccess && args->asyncWakePort != MACH_PORT_NULL`), the staged user client
  calls `releaseAsyncReference64(args->asyncReference)` so the transferred wake-port send right is not leaked. Host
  unit test: `keystore/tests/selectors.cpp` (run by `kernel/tests/host.sh`; host-tested only, not phone-booted).
- **Component hooks** (`OneiOSKeyStore.cpp`): strong `native_aks_device_id()` (SHA-256 of a domain label and the Data
  store's `oneios,volume-uuid` + `oneios,sha256`, or the `kRoot` fallback, 32 bytes) feeds AppleKeyStoreState's
  software `deviceKey()` used by selector 43/31 UUIDs and native software wrap; `native_aks_ref_key_enabled()` returns 1
  so ctkd's selector 43 symmetric ref keys work through the software device key; `native_aks_keybag_enabled()` and
  `native_aks_passcode_reset()` return 0 (keybag off, OneiOS class-key wraps); `native_aks_soft_screen_lock()` returns 0;
  `native_aks_per_user_not_found()` and `native_aks_per_user_enabled()` return 0; `native_aks_call_detail()` is a no-op.
  Boot arguments read by the component when a hook is absent no longer drive these paths (hooks are strong):
  `aks-keybag`, `passcode-reset`, `aks-refkey`, `aks-per-user`, `aks-screen-lock`. `oneios-aks-sls=N` still works.
- **Class keys and wrap routing.** Selectors 10/11 are routed back to OneiOS rather than the component's native
  software wrap, so existing on-device keychain items keep unwrapping with the RFC 5649 per-class keys after the
  upgrade. One 256-bit key per protection class (a class is the low five bits of the number libaks passes:
  A to D are 1 to 4, the keychain's classes 6 to 12), made at start as AES-256 of a label and the class number under
  the constant root key. The same on every boot and every phone: keys wrapped on one start unwrap on the next.
- **Wrap and unwrap** (`aks_wrap_key` selector 10, `aks_unwrap_key` selector 11; scalars in: keybag handle and
  class; the key in and out as structures; for 10 the class as the scalar out). AES key wrap with padding
  (RFC 5649) under the class's key, in software through the kernel's `libkern/crypto/aes.h` (corecrypto). Keys of
  1 to 512 bytes; a wrapped key is the key rounded up to 8 bytes plus 8, the size a real one has (40 bytes for a
  32-byte key). Unwrapping with another class, or changed bytes, fails with `0xe00002bc`. The start runs a test
  (wrap, unwrap, wrong class, changed byte, three lengths) and starts nothing if it fails.
- **Data migration queries** (24B156). Both 34 and 93 are still routed to OneiOS (`aks_stash_load` 34, native
  `kSelStashCreate`, is replaced by the migration reply so the hosted system bag still reports no separate stash).
  `aks_stash_load` (34) takes two scalars (bag handle and flags) and
  returns one scalar, zero. Libaks converts that scalar to a boolean for whether a stash was loaded. The
  hosted system bag is already available and there is no stash. `aks_get_internal_info_for_key` (93) takes
  one bag-handle scalar and an optional 18-byte key identifier. It returns zero bytes, including when the
  caller supplies an out-of-line output buffer. The software service has no SEP key metadata.
- **The Data volume's protection classes** (UniXNU's `owner-dataprotect`, `ipados27-bringup.patch`, already in the
  board series): the Data volume is an unencrypted APFS volume, where APFS keeps no class. The class a caller sets
  on a file or folder is kept in the extended attribute `com.unixnu.dataprotect-class`, and a file without one reads
  as class D. `0022` turns this on without a boot argument (`owner-dataprotect=0` turns it off).
- Every other selector not answered by the component fails with `0xe00002c7`, as UniXNU's does. The log records each selector's first success, first error, and first unsupported reply with the
  calling process (`oneios-keystore: selector N from NAME: 0x...`). The first unsupported reply also logs
  scalar input count and values, structure input size, scalar output count and structure output size.
  Selectors 256 and higher share the existing rate limit.

Boot arguments: `oneios-keystore=0` (no service: the old failure), `oneios-aks-sls=N`, `owner-dataprotect=0`.
AppleKeyStoreState's own `aks-keybag`, `passcode-reset`, `aks-refkey`, `aks-per-user` and `aks-screen-lock` are
effective only through the component when the matching hook returns -1; OneiOS's strong hooks currently return fixed
values (see above). None is needed; xnuhost's default boot arguments are unchanged.

Not provided: keybags other than the system one (backup, escrow, per-user; `native_aks_keybag_enabled()` is 0),
passcode change, Secure Enclave-backed attestation/asymmetric ref keys (selector 43 answers software symmetric keys
once `native_aks_ref_key_enabled()` returns 1), per-file keys in the kernel (the Data volume is unencrypted, APFS asks
for none), any in-kernel caller of the original kext's exported functions (none is in the collection's closure).
The component's headers `NativeKeyStoreCrypto.h`, `NativeKeyStoreKeybag.h`, `NativeKeyStoreKeybagFile.h`,
`NativeKeyStorePasscodePolicy.h`, `NativeKeyStoreRefKey.h` and `NativeKeyStoreIdentityFile.h` are staged beside the
staged `NativeKeyStoreEvents.cpp` and listed in `objects.json` provenance.

## Build

`kernel/build-hosted.sh` adds `oneios-tool kernel gen keystore` to the board's archives of the build's device
repository, before the GPU's, and adds `-Wl,-force_load,{tree}/build/oneios-keystore/liboneioskeystore.a` to the
hosted defconfig's `CONFIG_XNU_EXTRA_LD_ARCHIVES`. `kernel/lib/stage.sh` and `hosted_build.rs` check out the component
submodule and fetch/verify `AKS_COMMIT` (25b0619) from `https://github.com/UniXNU/AppleKeyStoreState.git`. The
component's static initializer is taken out of `__mod_init_func` and run by `oneios_keystore_start` inside a module
load, as for NativeAES. `oneios_keystore_start` is weak in `oneios_host.c`: a kernel linked without the archive
starts none.

## Tested

The 25b0619 component upgrade is host-tested only (generators, golden tests, keystore C++ host tests); not built into
a kernel or phone-booted yet. The original bridge was tested on the PC on 2026-11-11. The 2026-12-04 phone baseline shows it starting and
refusing datamigrator selectors 93 and 34. The added replies pass `kernel/tests/host.sh` on the build laptop
(scalar and structure arguments, inline and out-of-line empty replies, malformed requests). The changed
archive and 24B156 kernel built with `HOSTED_OUT=airfix ONEIOS_CRYPTO=original kernel/build-hosted.sh`.
On the 2026-12-04 S24 Ultra upgrade boot, both replies returned success to datamigrator and iOS
reported `Keybag loaded successfully`. See the [migration timings and proof lines](../../../../docs/migration-24b156-2026-12-04.md).

- The key wrap, on the host once (not a committed test): `wrapKey` and `unwrapKey` as they are in
  `OneiOSKeyStore.cpp`, compiled against OpenSSL's AES, give the bytes of OpenSSL's `aes-256-wrap-pad` for every
  key length from 1 to 512, unwrap them, and refuse a changed byte.
- In the guest (`qemu-aarch64 -cpu cortex-a710`, 8 vCPUs, 4 GiB, `docs/building.md` section 5): the service
  starts, its start test passes, launchd finds it and the keybag boot task ends with `DONE MKB_INIT`. Called and
  answered: 0 and 14 (keybagd), 7 and 35 (powerd), 17 (backboardd), 10 and 11 (securityd wraps and unwraps).
  Called and **not answered**: 107 (keybagd). Not checked: a keychain item read back after a restart, the
  protection-class attribute on a file. The log lines and the boots: `kernel/patches/oneios-hosted/README.md`,
  "0022-keystore".
