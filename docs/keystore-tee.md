# Android TEE wrapping for the hosted keystore

Experimental, disabled by default and awaiting phone validation. Use a
disposable Data store. Preserve the pre-experiment store for rollback.

[Hosted AppleKeyStore](../kernel/patches/oneios-hosted/keystore/OneiOSKeyStoreTEE.inc) can wrap new keys through Android
Keystore 2 at `TRUSTED_ENVIRONMENT`. KeyMint holds the AES-256 key and
performs AES-GCM. The helper holds a service handle and key ID. The guest
bag remains synthetic and unlocked. Selector 14 returns handle 0.

**Keep the alias, Android key and original phone with the store.** Losing
or replacing the key, factory reset or migration can make new entries
unreadable. A fresh alias cannot recover them. To roll back, return to the
previous store and settings together.

## Android identity and permissions

| Component | Evidence |
|---|---|
| `android.system.keystore2.IKeystoreService/default` | Android servicemanager instance registered by [AOSP Keystore 2](https://android.googlesource.com/platform/system/security/+/refs/heads/main/keystore2/src/keystore2_main.rs). OneiOS's [session plan](plan-ios-first-session.md) keeps `keystore2`, `vold`, KeyMint, gatekeeper and associated TEE services running. |
| `android.hardware.security.keymint.IKeyMintDevice/default` | The saved S24 Ultra Pineapple vendor snapshot under `out/firmware-s24u/hw-configs/` has `vintf/manifest_pineapple.xml` declaring AIDL KeyMint v3, `IKeyMintDevice/default` and `IRemotelyProvisionedComponent/default`. The corresponding `init/android.hardware.security.keymint-service.rc` declares `vendor.keymint-default`, running `/vendor/bin/hw/android.hardware.security.keymint-service` as user `system`, with groups `system drmrpc`. |
| Secure clock, shared secret and StrongBox | The same manifest declares `android.hardware.security.secureclock.ISecureClock/default` and `android.hardware.security.sharedsecret.ISharedSecret/default`. The snapshot's `init/android.hardware.security.keymint-service-spu-qti.rc` and VINTF fragment `vintf/manifest/android.hardware.security.keymint-service-spu-qti.xml` record `vendor.keymint-spu-qti`, `IKeyMintDevice/strongbox` and `ISharedSecret/strongbox` separately. The helper requests TEE only. |

These are firmware declarations. Verify live registration and permissions
on SM-S928B during takeover. Android selects the HAL through
[Keystore 2](https://android.googlesource.com/platform/system/security/+/refs/heads/main/keystore2/src/globals.rs). The [child process](../runtime/xnuhost/src/session/keystore.rs)
inherits the [session](../oneos/interface.md#4-how-the-switch-starts-xnuhost) UID, namespaces, cgroup and SELinux
context subject to executable transitions. Verify the actual domain. It uses `/dev/binder` like the
[Treble bridges](../runtime/bridges/hal/mod.rs). Keep the ordinary scheduling, input, OOM,
power and return safeguards.

Root alone does not grant access. `Domain::APP` binds keys to the calling UID.
Provision and serve under the same authorized identity. Verify Binder device
access, `keystore_service` lookup, Binder calls and transfers, and key
permissions for generation/rebinding, inspection and use. Keep SELinux
enforcing. Investigate denials against [service labels](https://android.googlesource.com/platform/system/sepolicy/+/refs/heads/main/private/service_contexts) and
[Keystore 2 policy](https://android.googlesource.com/platform/system/security/+/refs/heads/main/keystore2/src/permission.rs) before choosing a narrowly authorized domain.

## Build and inspect

This [standalone crate](../runtime/keystore-tee/Cargo.toml) is outside
the normal runtime package. From the repository root, use Cargo and the
Android NDK. Adjust the linker path for your installed NDK.

```sh
cargo test --locked --manifest-path runtime/keystore-tee/Cargo.toml --target-dir runtime/target/keystore-tee
CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$HOME/Android/Sdk/ndk/28.2.13676358/toolchains/llvm/prebuilt/linux-x86_64/bin/aarch64-linux-android30-clang" \
  cargo build --locked --target aarch64-linux-android --manifest-path runtime/keystore-tee/Cargo.toml --target-dir runtime/target/keystore-tee
```

For an **authorized read-only check** with One UI running and iOS stopped,
the Android binary must already be available at the path below. The phone CLI
lacks a Keystore probe. These commands inspect registration, process context
and denials. Keep output private.

```sh
adb shell 'su -c "id; id -Z; getenforce; getprop ro.product.model; getprop init.svc.keystore2; getprop init.svc.vendor.keymint-default; getprop init.svc.vendor.keymint-spu-qti; ps -AZ | grep -iE \"keystore2|keymint\"; ls -lZ /dev/binder; readlink /proc/self/ns/mnt; cat /proc/self/cgroup"'
adb shell 'su -c "service check android.system.keystore2.IKeystoreService/default; service check android.hardware.security.keymint.IKeyMintDevice/default; service check android.hardware.security.secureclock.ISecureClock/default; service check android.hardware.security.sharedsecret.ISharedSecret/default; /data/local/tmp/oneios-keystore-tee probe"'
adb shell 'su -c "dmesg | grep -iE \"avc: denied.*(binder|keystore|keymint)\" | tail -60"'
adb shell 'su -c "logcat -d -b all -t 2000 | grep -iE \"avc: denied|Keystore2|KeyMint\" | tail -100"'
```

`probe` resolves the TEE interface without generating a key. This establishes
access for that caller only. Check the actual takeover namespace and
per-key authorization separately.

## Opt-in configuration

1. In a separate test runtime, place `bin/oneios-keystore-tee` beside
   xnuhost and use a matching hosted kernel collection. Only explicit
   `oneios-keystore-tee provision` creates a key. The helper prints a random
   128-bit alias candidate before creation. Stop on lookup denial or collision.
   Creation has no atomic create-if-absent flag. Reserve the helper's prefix.
   After interruption inspect `oneios-keystore-tee check ALIAS` first.
2. Record the alias with the test store. In the separate session config set
   `keystore-tee-alias=ALIAS`, `bridges=1` and `vm-backend=xnuhost`.
   xnuhost adds `oneios-keystore-tee=1` and rejects conflicting disables.
   `serve ALIAS` verifies TEE metadata and pins the existing key ID.
   The helper offers no deletion, import, grant or caller-named generation.
3. Before writable Data opens, require `_oneios_keystore_tee_wrap` in the
   collection and the helper's `OKS\x01` readiness packet within 5 s.
   Stop on failure. Keep existing stores off this path until the live
   guest has completed a full write and readback.

## Transport and storage contract

| Layer | Contract |
| --- | --- |
| Guest | `oneios,bridge` virtio-mmio channel 7. HELLO advertises a live endpoint. Type 1 request, type 2 reply. Eight pending IDs, 750 ms absolute deadline. Check output capacity first. The caller sleeps while the vCPU can work. |
| [Host worker](../runtime/bridges/keystore.rs) | Private inherited `SOCK_SEQPACKET` fd 3. One active request plus seven queued. The 600 ms deadline includes queue time. Reject saturation, late or mismatched replies, resets and transport errors. Return or parent death terminates the helper. Reap the child on normal return. |
| [Wire](../runtime/keystore-tee/src/protocol.rs) | 16-byte little-endian header. Nonzero u64 ID, u16 operation or status, u8 class 0–31 or master 255, zero reserved byte, u32 body length ≤548. Readiness is separate. |
| Operations | 1 wrap, 2 unwrap. Reserve 3 and 4 for sealing and opening a future persistent master. Status 0 success, 1 invalid, 2 backend failure. Errors have no body. |
| [Binder](../runtime/keystore-tee/src/keymint.rs) | [Keystore 2 interfaces](https://android.googlesource.com/platform/system/hardware/interfaces/+/refs/heads/main/keystore2/aidl/aidl_api/android.system.keystore2/current/android/system/keystore2/) and [KeyMint types](https://android.googlesource.com/platform/hardware/interfaces/+/refs/heads/main/security/keymint/aidl/aidl_api/android.hardware.security.keymint/current/android/hardware/security/keymint/). Release operation references after `createOperation`, `updateAad` and `finish`. Reject other security levels and disconnect on framing errors. |
| Envelope | Eight authenticated bytes (`OKS\x01`, scope, zero, little-endian u16 plaintext length), 12-byte KeyMint nonce, ciphertext padded to eight bytes and 16-byte tag. No caller-supplied encryption nonce or user authentication requirement. |

The guest and host wipe working copies. Send replies directly to a posted
RX buffer. The [driver](../drivers/bridge/OneiOSBridge.c) clears TX on ownership return and
RX after dispatch before reposting. Never cache plaintext keys.

TEE lengths are 4 modulo 8. Legacy RFC 5649 lengths are multiples of 8.
Never fall back on authentication failure. Opted-in writes use the TEE.
Reads preserve legacy bytes. Record owners must replace each migrated blob
atomically. Legacy backups keep their original protection. The design lacks
rollback protection, guest passcode semantics and Apple hardware identity.
Guest APFS Data stays unencrypted at that layer. A compromised live host
can see plaintext and an authorized caller can still use the key.

## Validation limits

- Host fixtures cover 512 lengths, invalid class, tampering, master scope,
  backend errors, Binder parcels, framing, readiness, queues, timeouts,
  capacity and teardown. Confirm live Binder access and slot wiping separately.
- A 32-byte key now needs 68 bytes instead of 40. The 36-byte overhead
  can exceed fixed buffers. Earlier `securityd` selector 10/11 success
  covered only software. Verify caller capacity and persistent readback.
- No S24 timing was recorded. For 500 serial operations, 2 ms each adds
  1 s and 10 ms adds 5 s. Record queue and service p50/p95/p99 separately,
  counts, busy replies and timeouts. Compare `securityd`, keybag setup,
  first frame and return latency. Never block the Android return watcher.
