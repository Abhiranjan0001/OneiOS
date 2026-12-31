## Anisette and FairPlay

- Includes the [FairPlay decryption stack](https://github.com/akshaynexus/OneiOS/pull/674) with zero-VM machine authorization, offline IPA decryption and the AKS `25b0619` engine.
- The on-device Anisette provider now links the [iOS platform ADI implementation](https://github.com/akshaynexus/OneiOS/commit/ce141f2b) and [invalidates stale static-library caches](https://github.com/akshaynexus/OneiOS/commit/0e81dd85), restoring iOS OTP and device-key derivation.
