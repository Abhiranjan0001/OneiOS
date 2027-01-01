# Apple Music, device attestation and YouTube on the S24 Ultra

The [original observations](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/apple-music-attestation-plan.md#L6-L22)
predate native AppleKeyStore changes. Recheck each failure independently.
Store sign-in, device attestation, catalog browsing and protected playback
have different acceptance criteria.

## Native AppleKeyStore

| Earlier symptom | Current implementation and validation |
| --- | --- |
| `ctkd`, `devicecheckd` and `identityservicesd` hit selector 43 error `0xe00002c7` (−536870201) on asymmetric key creation. | [The software keystore](../runtime/ikernel/src/aks_soft.rs) supports symmetric and asymmetric reference keys. Host tests cover P-256, P-384, agreement, signing, system public keys and ACL rejection. A software key does not establish Apple attestation. |
| `profiled` reported `kIOReturnNoSpace`, `0xe00002db` (−536870181). | [IOKit dispatch](../runtime/ikernel/src/iokit.rs) now uses the out-of-line descriptor capacity when present. A zero inline count is valid. Record the operation, key type, result and lengths only. |

Protect legacy symmetric records and reject unauthorized operations and
tampered blobs. Do not expose key or account data in logs. The
[experimental Android TEE](keystore-tee.md) applies to hosted XNU.

## Outstanding device checks

1. Compare `ICError -7403`, `AMSErrorDomain` 100 or 2 and
   `ASDServerErrorDomain` 3027 with [the sign-in record](sapd.md#native-app-store-sign-in).
   An empty HTTP 204 response did not establish a Store session.
2. Check the [Music subscription lookup](guest-services.md#apple-music-subscription-lookup-on-the-s24-ultra)
   separately from `SonicKit.FairPlay.Error Code=10` and
   `Failed to create WHA streamer`. The old H2 job description predates
   [current launchd policy](guest-services.md#native-iphone-storefront-jobs).
3. For YouTube, compare QUIC/TLS timing, player restarts and device
   service failures from the same session. C39–C43 showed roughly 2 s
   stalls. Coincident attestation errors do not establish causation.

[Host tests](../runtime/ikernel/test-host.sh) cover local behavior.
For an authorized device test, record the actual engine, OS build,
runtime, app result and return to One UI. Keep screenshots and logs private.
