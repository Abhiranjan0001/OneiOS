# tools/sapd

The App Store's storefront-signing service, in Rust (OneiOS's port of ipatool v2.7.0's SAP engine;
docs/sapd.md). On the iOS boot it listens on `127.0.0.1:8099` and signs the App Store / Weather chain's
requests so the catalog can be browsed without an Apple ID. The signer is **mandatory and on by default**
(no opt-in): it always starts, and a missing asset or engine *health-degrades* one engine (reported on
`/health`, 503 on that engine's sign) rather than taking the service silently off. It never grabs side
keys, reboots, or touches the way back to One UI.

Three engines run behind the one port:

- **SAP / Mescal** — Apple's x86-64 CoreFP under Unicorn x86-64. `POST /sign` -> the App Store
  `X-Apple-ActionSignature`. This is the original engine.
- **Absinthe / NAC** — Apple's OS X 10.9 **AOSKit** x86-64 slice or macOS 27.0.1 (`26A434`) arm64e
  **AppleAccount** slice under the same dual-arch Unicorn, driven by `src/nac.rs` (`corefp/absinthe_nac.c`
  and `corefp/nac_arm64.cpp`). It runs the live `setup.icloud.com/setup/qualify/{cert,session}` handshake
  and `POST /nac/sign` (aliases `/absinthe-sign`, `/absinthe`) returns the iCloud NAC signature AuthKit's
  Anisette v3 / GrandSlam validation-data flow needs. Health: `GET /nac/healthz`, `GET /nac/readyz`.
- **Paired macOS FairPlay runtime** — macOS 27.0.1 (`26A434`) `FairPlayIOKit_26A434` kext +
  `fairplayd_26A434` daemon under Unicorn ARM64 (`src/fairplay_rt.rs`, `corefp/nac_arm64.cpp`), staged by
  `oneios-tool sapd fairplay-fetch`. Serves `POST /fairplay/mach` (raw Mach or `"FPME"` complex OOL
  envelope), `POST /fairplay/iokit`, and `GET /fairplay/readyz`, bridged from the guest by
  `liboneios-fairplay.dylib` (`fairplay_serve.c`, rollback `ONEIOS_FP_FORCE_FASTFAIL=1`).

The unified `GET /health` JSON reports all three engines (`sap`, `nac`, `fairplay`).

Build and everything else: `docs/sapd.md`, `oneios-tool build guest sapd`, `scripts/sapd/host-test.sh`.
The legacy `scripts/sapd/build.sh` entry point only dispatches to the Rust build.

Subcommands:
- `sapd serve` — the HTTP service (default).
- `sapd assets fetch DIR` — verify/reuse the four pinned CoreFP files (the original default, unchanged).
- `sapd assets fetch --flavor macos DIR` — also fetch + verify the AOSKit x86-64 NAC slice into
  `DIR/fp-engines/AOSKit_x86_64.zlib` (byte-range download, SHA-256 pinned).
- `sapd assets fetch --flavor android DIR` — verify the staged arm64-v8a Apple Music SAP engines
  (`libCoreFP.so` + `libstoreapi.so`) under `DIR/fp-engines`. The download/extract of those ELFs from the
  Apple Music APK is the build's job (`oneios-tool build guest sapd --flavor android`, ported to Rust in
  `build_sapd_android.rs`); sapd verifies what is staged (ELF64 AArch64 + the five SAP exports).

**Engine flavors and `fp-engines`.** The CoreFP/NAC engines load from the first `fp-engines` directory that
exists: `$ONEIOS_FP_ENGINES`, then `<sapd-home>/fp-engines`, then the phone override
`/private/var/oneios/fp-engines`, then the shipped fallback `/usr/libexec/oneios-fp-engines`. The **macos**
flavor is the x86-64 CoreFP + AOSKit slice; the **android** flavor is Apple Music's arm64-v8a
`libCoreFP.so` + `libstoreapi.so`. `macos` stays the default behaviour.

### Native takeover DNS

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

**Boundary (docs/sapd.md): it signs, it does not decrypt or bypass.** Apple's servers decide what a
signature may buy; content/install/streaming stay server-gated.

The four Apple files (CoreFP, CommerceKit, CommerceCore, CoreFP.icxs) and the Unicorn build output are
**Apple's / GPL code and are never committed** — they live only in git-ignored `out/` and `inputs/`.
Everything in this directory is source, scripts and docs.

Credit: the engine is a clean Rust re-implementation of `github.com/majd/ipatool/v2@v2.7.0`
`internal/sap` (MIT); the iOS patch in `patches/` is ipatool's; the inject libraries it pairs with
(`inject_mescal.m`, `inject_store.c`) are `oosexgang/hakios-xnu-kernel`'s (MIT for its own work) and are
built from a pinned hakios commit by `oneios-tool build guest sapd --component inject` (docs/references.md).
