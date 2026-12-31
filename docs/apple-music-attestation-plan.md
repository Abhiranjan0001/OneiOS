# Apple Music, App Attestation and YouTube plan

This plan covers the work needed to make Apple Music streaming and browsing, DeviceCheck/App Attestation and YouTube
work on the S24 Ultra with OneiOS.

## Current evidence

- Native `AppleKeyStore` selector 43 only implements symmetric `kt=0` reference keys. `ctkd` requests P-256 keys
  (`oc`, `kt=4`) with an ACL containing `ock`, `odel`, `osgn`, `oa` and `okd`, and currently fails with
  `kIOReturnUnsupportedMode` (`0xe00002c7`, `-536870201`).
- `devicecheckd` and `identityservicesd` hit the same selector 43 failure when creating device attestation keys.
- `profiled` logs `Unexpected AppleKeyStore error: -536870181` (`0xe00002db`, `kIOReturnNoSpace`): `aks_selector`
  checked replies against the inline `structureOutputSize`, which `libaks` leaves at 0 when using an OOL
  `structureOutputDescriptor`. Selector 43 also lacked failure diagnostics.
- Apple Music after Apple ID sign-in fails with `ICError -7403`, `AMSErrorDomain 100` / `2`
  (`Password reuse not available`) and `ASDServerErrorDomain 3027`. `accountsd` store sign-in sends requests with the
  legacy iTunes user agent and receives empty `HTTP 204` responses instead of store session cookies.
- Music playback fails at `SonicKit.FairPlay.Error Code=10` and `Failed to create WHA streamer`, while local FairPlay
  support currently covers offline IPA decryption rather than FairPlay Streaming content keys. `fairplayd.H2` and
  `lskdd` are disabled in launchd.
- YouTube stalls and bot checks coincide with failed device attestation, but the saved logs also show network and
  player stalls (`C39-C43` about 2 s stalls and YouTube PID restarts), so both causes need verification.

## Phase 1: AppleKeyStore selector 43 asymmetric keys

1. Use RustCrypto crates (`p256`, `p384`, `rand_core`, `subtle`, `zeroize`) for P-256 and P-384 key generation,
   SEC1 public key encoding, ECDH and pre-hashed ECDSA. Keep the existing SHA-256 and AES/RFC 5649 code.
2. Extend `runtime/ikernel/src/aks_soft.rs` reference-key blobs with framework-visible fields:
   `bc`, `kt`, `kv`, `id`, `kid`, `pub` and `pd`. Keep the existing symmetric blob format working.
3. Implement selector 43 operations:
   - `oc` for P-256 `kt=4/5` and P-384 `kt=7/8` with real key generation, public key export and sealed private scalar.
   - `ock` ECDH returning a DER OCTET STRING with the raw shared x-coordinate.
   - `osgn` ECDSA over the supplied digest returning a DER OCTET STRING containing the DER signature.
   - `oskgp` returning deterministic device system public keys: UIK P-256 (65 bytes) for `skg=2,skt=2` and SIK P-384
     (97 bytes) for `skg=1,skt=1`.
   - `odel`, `ovk`, `oskc` and a basic `oska` response so callers can proceed; real Apple BAA certificate issuance still
     depends on Apple accepting the SEP attestation blob.
4. Extend ACL parsing to accept `ock`, `osgn`, `oa`, `okd`, `oke`, `ovk` and `oskc` entries, and check the requested
   operation's ACL entry.
5. Add host tests for P-256 and P-384 key generation, public key extraction, ECDH agreement, ECDSA verification, ACL
   enforcement, tamper rejection and legacy symmetric round trips.
6. Run `cargo fmt --all` and the focused iKernel host tests.

## Phase 2: AppleKeyStore selector coverage and attestation

1. Add a diagnostic line for selector 43 failures including operation, key type, result and blob length so the next
   phone boot shows exactly which operation fails.
2. Check `profiled`'s `-536870181` selector coverage and implement missing selectors used by profiles/keychain.
3. Rebuild the compat dylibs from the current worktree, including the `dt:1` Mac App Store fast sign-in path, GUID
   alignment and genuine storefront media JWT fallback.
4. For App Attest, evaluate whether `oska` needs software attestation fields or whether DeviceCheck/App Attest callers
   must be satisfied with key generation and signing plus the existing cached identity path.

## Phase 3: Apple Music sign-in and playback

1. Verify the current `OneiOSStoreSignIn.mm` / `OneiOSAppleID.mm` `dt:1` fast sign-in request and fix the `HTTP 204`
   empty response path (request body, headers, `X-Apple-AMD`, `mz_at_ssl` handling and SAP signatures).
2. Trace `AMSMediaTokenService` / FairPlay key delivery and check whether `fairplayd.H2` / `lskdd` must be enabled or
   bridged for FairPlay Streaming.
3. Add focused host tests for request/UA selection and media-token fallback.

## Phase 4: YouTube stalls

1. Compare saved YouTube logs for QUIC/TLS connection stalls, `devicecheckd` key failures and player decode restarts.
2. Fix the network/player cause separately from attestation if evidence shows both.
3. Validate on the phone with a fresh boot and direct GPU screenshot.

## Validation

- Host: `cargo fmt --all --check`, `runtime/ikernel/test-host.sh`, focused compat tests.
- Phone: stage `ikernel`, `xnuhost`, compat libraries and daemons, switch to iOS, check `ctkd`/`devicecheckd` key
  generation, Apple ID sign-in HTTP status/cookies, Apple Music browsing and playback, and YouTube, then return to One UI.
