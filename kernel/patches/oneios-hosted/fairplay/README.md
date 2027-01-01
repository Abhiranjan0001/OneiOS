# Hosted FairPlayIOKit compatibility service

[OneiOSFairPlay.cpp](OneiOSFairPlay.cpp) publishes a software IOKit service
for `fairplayd.H2` and `fairplaydeviceidentityd`. The [prelink roots](../../../../tools/oneios-tool/crates/oneios-prelink/src/roots.rs)
exclude `com.apple.driver.FairPlayIOKit`. Without a matching service, repeated
daemon exits can stall Store clients, Music, lockdownd and accountsd.

This service provides **no security boundary**. Its self-signed identity cannot
attest to Apple hardware. There is no Secure Enclave, Apple-issued device
certificate, purchase authorization, playback license or content key in its
software responses. A successful return can mean only a status word.
The [pager](../fairplay-pager/README.md) and storefront signature service
[`sapd`](../../../../docs/sapd.md) have separate responsibilities.

## Startup and identity

[Patch 0118](../0118-fairplayiokit.patch) calls `oneios_fairplay_start` before
the first user process. The [kernel generator](../../../../tools/oneios-tool/crates/oneios-kernel/src/build_oneios_fairplay.rs)
links `liboneiosfairplay.a`. `oneios-fairplay=0` disables the default-on bridge
before class allocation or identity work. Tagged changes to the S24 Ultra default
require A/B device validation.

| Stage | Meaning |
|---|---|
| `0x40` | Disabled |
| `0x81` | Existing class or failed registration |
| 1, `0x82` | Identity creation and self-test, or failure with state erased |
| 2, `0x83` | Model lookup and service attachment, or failure to create or attach |
| 3, `0x84` | Ready for opens before publication, or failure to start |

Both services inherit `FairPlayIOKit`. `com_apple_driver_FairPlayIOKit` matches
category `FairPlayIOKit` and opens `com_apple_driver_FairPlayIOKitUserClient`.
`AvpFairPlayDriver` opens `AvpFairPlayUserClient`. The registered
`com_apple_driver_TestIOKitUserClient` spelling also appears in [identity daemon entitlements](ABI-identityd-lockdownd.md).
The registry's `OneiOSFairPlayUserClients` lists all three.

The device root uses SHA-256 over a label and Data store identity
(`oneios,volume-uuid` and `oneios,sha256`). Look first under `/arm-io/data-store`
in the device tree, then for a registered `oneios,role=data` service. Early boots
found no registered node at late start. The constant fallback gives every such
installation the **same identity**. Cloning a store carries its identity. Replacing
it with a different store can change identity. No separate credential file persists.

- Check `OneiOSFairPlayRootStoreKeyed`, `OneiOSFairPlaySelfSigned`,
  `OneiOSFairPlayDeviceId` (64 hex digits), `OneiOSFairPlayDeviceType` and
  `OneiOSFairPlayDeviceTypeModel` (fallback `oneios-xnuhost`). Keep identifiers private.
- The kernel uses the [keystore](../keystore/README.md) label-and-slot derivation
  model. The public field is a digest. The kernel RSA interface supports public-key
  construction and verification only. HMAC-SHA-256 signs local records and only
  this service verifies them.
- Self-test covers RFC 4231 case 1, repeatability and separation by slot and label,
  tampering, wrong keys, undefined modes, distinct and empty scopes, empty request,
  and all 20 hardware kinds including magic, echo and zeroed reserved fields.

## Selector contract

Keep the [Rust selector table](../../../../tools/oneios-tool/crates/oneios-corefp/src/selectors.rs)
synchronized with the kernel. Numbers observed in [daemon calls](ABI-fairplayd.md)
and sizes seen in [AppleMediaServices](ABI-applemediaservices.md) constrain buffer
handling. Operation names, mode numbers, device type and record formats below are
OneiOS conventions. Handle shared input/output and report actual output size by reference.

| Selector | Input | Software result |
|---|---|---|
| 0–5 | Open/init | Success, no scalar output |
| 7 | Label up to 64 bytes, default `keyseed` | 32-byte label-specific keyseed |
| 8 | `OFP1` or `OFS1` | Verify local signature. Wrong size or signature returns `0xe00002c7` |
| 21 | Mode byte (0 basic, 1 full), optional scope length and label up to 64 bytes, then request. Maximum 552 bytes | 140-byte `OFS1` containing mode, ID, scope and request hashes and signature. Other shapes go to the relay |
| 22 | Empty query | 104-byte `OFP1` identity or 4-byte version/status (`version << 24` plus store-keyed bit) |
| 23 | Empty for kind 1 or a 4-byte kind in 1–20 | 24-byte `OHW1` record or 4-byte kind value. Kind 1 returns software type 1, kind 20 is reserved |
| 26 | Up to 16 bytes | Type 1 as `u32`. At least 16 output bytes also return a 12-byte model prefix |
| 100 | adid provisioning frame, up to 144 bytes | In-place identity response, short query returns version/status |
| Other, including 6, 9, 10 and 40 | Relay | On relay failure return a status word if space permits, otherwise success without writing |

Selectors 22, 23, 26 and 100 need at least four output bytes or return
`kIOReturnNoSpace`. The multiplexed 21 and 100 frames have three leading `u32`
words, 20 header bytes, a payload (512 or 104 bytes), `u32` payload length and
`i32` status. Preserve the first 32 bytes. For the in-place fallback the two
tail words report bytes written and status. Selector 100 treats inputs under
40 bytes as short queries. Its selector and frame size appear in
`OneiOSFairPlayProvisioningSelector` and `OneiOSFairPlayProvisioningFrame`.

Avoid using `0xe00002bd` for ordinary selector failures. A lockdownd wrapper
reopens on that value. [IOKit codes](../../../../userland/metal-amd/tests/fake-iokit/IOKit/IOKitLib.h)
assign it to `kIOReturnNoMemory`, which can still occur on allocation failure.
`kIOReturnUnsupported` is `0xe00002c7`, also the bridge's `kFairPlayUnsupported`.

## Relay and daemon lifetime

[The companion](../../../../tools/sapd/fairplay_serve.c) in `fairplayd.H2`
uses open type `0x4f4e45` on the existing user-client class. The S24 Ultra
24B156 sandbox rejected a separate relay class. Require
`com.apple.private.FairPlayIOKitUserClient.access` at open and registration,
including the IOKit entitlement property. A process name cannot authorize access.

| Relay selector | Contract |
|---|---|
| 0 register | No arguments. Reject missing entitlement (`NotPermitted`) or another owner (`Busy`) |
| 1 next | `u32 id, selector, length` then bytes. Wait up to 1 s. `NoSpace` leaves the request queued |
| 2 answer | `u32 id, status, length` then bytes. `NotFound` for a late answer |

Only the registered connection can receive, answer or release ownership on close
or stop. Others get `NotAttached`. Copy buffers under the relay lock. Up to
four requests can wait, with `NoResources` on overflow. A caller sleeps on its
request for up to 5 s. The companion can forward to sapd. Failure or timeout
selects the software fallback.

When either service exists the companion lets the daemon run and starts the relay.
If IOKit is unreachable it allows startup without the relay. Both paths arm a
15 s startup-exit guard through `atexit`, a destructor and exit interposition.
A return from `main` can miss interposition. Early exit, even clean exit, or
a reachable registry with neither service starts the fast-fail MIG responder.
On 24C69, instances exited in 0–22 ms, leaving callers waiting through launchd's
10 s respawn delay.

## Evidence and diagnosis

Use `oneios-tool corefp boot LOG` on a saved boot log. Check daemon policy,
`FairPlayIOKit started in software` and the reported root source before
interpreting client opens, selector sizes, result codes and relay responses.
Below selector 48 the kernel logs first success and first failure separately.
High selectors share a 64-line budget. Look for repeated PIDs, `error = 3`
and lockdownd/accountsd hangs. Absence of a log after suppression proves little.

| [Historical observation](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/kernel/patches/oneios-hosted/fairplay/README.md) | Interpretation |
|---|---|
| Before the bridge, 22 fairplayd PIDs in about 7 minutes and 18% CPU (17% system) | Repeated dyld unnest of the same range indicated repeated startup. The host log alone could not explain exits |
| Initial software bridge, 132 clean exits 0.2–1 s after container lookup, no selectors | Registering only the base class missed the concrete service names |
| S24 Ultra 24B156 boot 12, main user client opened | 22 and 23 requested 4 bytes and previously hit `NoSpace`. 21 used 552 bytes. Identityd's 96-byte request to 26 failed, 16 bytes succeeded. Its 32-byte selector 40 repeated about 35 times |
| [PR #217](https://github.com/akshaynexus/OneiOS/pull/217), 21 began with mode 2 | A multiplexed frame could not use the original scoped-only path |
| S24 Ultra adid, selector 100 refused, `ADIProvisioningEnd` failed −43004 | Working Store and Weather did not establish Apple ID sign-in |

`kernel/tests/host.sh` checks wiring, gate order, constants, user-client spellings
and self-test presence. From `tools/oneios-tool/`, `cargo test -p oneios-corefp`
checks selector reporting. `tests/corefp/run.sh` includes a synthetic boot.
Historical arm64e compile and OpenSSL parity checks (including the 108-byte
`OFS1` prefix) cover local implementation only.

## Android client reference

The [Apple Music 7.1.0-beta inventory](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/kernel/patches/oneios-hosted/fairplay/README.md#what-apple-music-does-on-android-the-client-side-map-710-beta)
records symbols, JNI signatures, dependencies and callbacks. No server protocol
or acceptance policy follows from those names.

- `libAMSKit.so` exposes `IFairPlayDeviceIdentityProvider.sign(DataBufferView,
  IBag, BundleInfoWrapper, byte)` returning `DataBufferTask` and
  `IFairPlayCoreProvider.getDeviceType()` returning `ExpectedInteger`.
  Mescal's sign method lacks the mode byte. `ams.fairplay` binds providers in
  `SessionBuilder`. The native provider loads `libFPDIFor3P.so` dynamically.
- `libstoreapi.so` links FPDI, CoreFP, CoreADI and CoreLSKD. Its JavaCPP
  interface covers context, setup, signing, attestation, prime mode, privacy,
  stashing, platform ID, hardware info and the separate DRM license callback.
  FPDI itself imports only standard libraries. The numeric modes, type codes
  and internal representation remain unknown.
- `fpdi-config` includes order, hash algorithm, session duration and signed
  actions. `X-Apple-FPDISignature` carries identity. The FairPlay CA roots in
  `libCoreFP.so` and `libandroidappmusic.so` are trust anchors. The latter's
  `verifyFairPlayCanProcessCKC` concerns playback.
