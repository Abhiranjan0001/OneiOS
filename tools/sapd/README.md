# SAPD service

[Build and verify](../../docs/sapd.md#the-build) · [Guest policy](../../docs/guest-services.md#native-iphone-storefront-jobs) · [Dependencies](../../docs/references.md#account-and-store-sources)

[The Rust service](src/service.rs) listens on `127.0.0.1:8099`. Keep it on
loopback. `GET /healthz` checks the listener. `GET /health` reports the
three engines. An unavailable engine can return 503 while others work.

| Health field | Implementation and readiness |
| --- | --- |
| `sap` | [Storefront signer](src/signer.rs) and Mescal clients. `/readyz` reports signer readiness. |
| `nac` | [Account engine](src/nac.rs) with AOSKit x86-64 or AppleAccount arm64e. Check `/nac/healthz` and `/nac/readyz` independently. |
| `fairplay` | [Paired runtime](src/fairplay_rt.rs) uses matching macOS 26A434 components. `/fairplay/readyz` reports local readiness only. |

[Engine discovery](src/engines.rs) uses the first existing directory in
order, `ONEIOS_FP_ENGINES`, `<sapd-home>/fp-engines`,
`/private/var/oneios/fp-engines`, then `/usr/libexec/oneios-fp-engines`.
The default macOS flavor and the [Android flavor](src/android_sap.rs)
have different file and ABI checks. Keep all Apple files private.

## Native takeover DNS

On iOS, the native launchd job sets `SAPD_HOME=/private/var/oneios/native-sapd/sapd-home`.
With this exact setting, sapd skips the hosted mDNSResponder wait and requests IPv4 addresses
from iKernel through `net.idroid.resolve4` for each new connection. iKernel selects the DNS
servers using its live resolver configuration. An empty answer or lookup error fails that attempt.
The next warm-up retries without a cached answer or a second resolver in sapd. TLS still verifies
the original URL hostname. Hosted XNU and host builds keep the system resolver.

Build with `oneios-tool build guest sapd --component ios` and update the installed kit with the
signed `sapd-ios` using the [kit placement instructions](../../docs/sapd.md#native-ikernel).
The runtime package alone does not replace the installed daemon. To roll back, reinstall the
previous kit. On the next takeover, check `/private/var/tmp/oneios-sapd.log` for
`sapd: signer ready` and a successful signature after Wi-Fi connects, then check the catalog.

Offline host tests cover multiple IPv4 addresses, empty and malformed replies, lookup errors
and numeric addresses. The signed arm64 iOS build passed. Phone validation is pending.

## Provenance

OneiOS ports [ipatool](https://github.com/majd/ipatool) v2.7.0 `internal/sap`
(MIT) to Rust. The [iOS Unicorn patch](patches/unicorn-ios.patch) is
ipatool's. Unicorn 2.1.4 is GPL-2.0 for its own code. The pinned
oosexgang/hakios-xnu-kernel supplies `inject_mescal.m` and `inject_store.c`
(MIT for its own work). [DenialOfGravity/ios-redfin](https://github.com/DenialOfGravity/ios-redfin)
(MIT, copyright 2026 dipa-studio) supplied the `Xar::open_file_at` range
seek. It opens the bzip2 payload without downloading skipped bytes.
OneiOS retained its existing `SAP_HARDWARE_ID` for compatibility.
