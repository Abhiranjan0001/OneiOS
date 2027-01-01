# sapd: the App Store's action signature, made on the phone (Rust)

## Native iKernel

Native iPhone takeovers start SAPD automatically when the owner has staged an enabled kit.
Update `bin/xnuhost`, `bin/ikernel` and `bin/oneios-tool` together. An existing OneOS SAPD
installation needs no new Data seed. The runtime package contains the startup code. The signer,
Mescal client and Apple assets remain local to the installed image or its add-on.

1. Before launchd, xnuhost runs `oneios-tool sapd native --runtime /data/runtime` in the switch namespace. The image's
   `kernel.kc.gpuaddon` takes precedence when it contains SAPD service files or policy. A GPU add-on
   carrying only compatibility libraries and `addons/oneios-anisetted` leaves service selection unchanged.
   The local `overlay/userland/sapd` kit, the owner-staged `/data/sapd-kit` directory (mounted read-only
   by `oneios_switch.sh`) or the matching runtime can still supply services. A disabled SAPD sidecar prevents
   fallback. An overlay containing the service configuration without its enable marker also blocks
   a separately staged kit, preserving `--disable-sapd` across runtime updates. The tool checks the
   enabled marker, service configuration, iOS Mach-O types, sidecar CDHashes
   against the manifest-listed owner trust file or overlay file digests against the manifest (and rejects
   symlinks in `sapd-kit`), and all four Apple asset sizes and SHA-256 pins. Preparation is offline. When
   SAPD is disabled by boot-args or no service is available, xnuhost logs an explicit `ikernel: sapd: off (...)`
   line instead of skipping silently.
   Both `sapd-kit-<version>.tar.zst` (where `oneios-anisetted` is required) and `oneios-runtime`'s
   `kernel/{,24A446/,24C69/}gpuaddon` archives (checked by `check-release-addons`) carry
   `oneios-anisetted` (`addons/oneios-anisetted`) and `oneios-fairplayd` (`addons/oneios-fairplayd`, loopback
   `127.0.0.1:6968`) alongside all four Apple ID / FairPlay compat shims.
   `oneios-tool sapd kit-fetch` also extracts and SHA-256 verifies Apple's `AOSKit_x86_64` NAC whitebox slice
   from the same `OSXUpd10.9.pkg` into `sapd-home/fp-engines/AOSKit_x86_64` for iCloud qualification (`/nac/sign`),
   then the arm64 `AppleAccount_26A434` beside it (as `sapd nac-fetch` does, about 55 MB of ranged reads) and the
   paired macOS 27.0.1 (`26A434`) `fairplayd_26A434` + `FairPlayIOKit_26A434` binaries (as `sapd fairplay-fetch`
   does) into `sapd-home/fp-engines/`. sapd prefers `AppleAccount_26A434` for NAC and boots the paired FairPlay
   Unicorn runtime in the background when both FairPlay files are staged; when optional assets cannot be fetched
   the command warns and keeps the kit usable.
   `oneios-tool sapd native --runtime` stages all verified `fp-engines` slices alongside CoreFP (up to 32 MiB per
   asset) and prefers `/data/sapd-kit` over an older image add-on or overlay whenever the kit supplies
   `oneios-anisetted`, `oneios-fairplayd`, NAC slices, or the paired FairPlay assets that the image lacks.
   The runtime can supply missing compatibility libraries and start `oneios-anisetted` even before a kit is
   installed, unless disabled. If an existing phone's staged `sapd-kit` or
   image add-on predates `oneios-anisetted` (or has no `sapd-kit` yet, unless explicitly disabled),
   `oneios-tool sapd native --runtime` automatically extracts and verifies `oneios-anisetted`,
   `oneios-fairplayd` and compat shims from the staged runtime's `gpuaddon` so Apple ID works on the
   first boot after a runtime update without rebuilding the image. `oneios-tool image patches`
   flags any stale `sapd-kit`, `image/kernel.kc.gpuaddon` or `image/overlay/userland/sapd` lacking
   `oneios-anisetted`, `oneios-fairplayd` or a NAC slice as `missing` so the OneOS app automatically
   refreshes it via `sapd-kit <dir> replace` (and recognizes `sapd-kit` once staged).
   Native `ikernel` injects `liboneios-appleid.dylib` across the full hosted `0124` + `0136` auth, iCloud,
   StoreKit, and `installd` daemon allowlist (host-tested only, #574).
2. After verifying the selected kit, sidecar or overlay, the tool refreshes all runtime-shipped
   compatibility shims (`liboneios-appleid.dylib`, `liboneios-activation.dylib`,
   `liboneios-location.dylib`, `liboneios-fairplay.dylib`) and daemons (`oneios-anisetted`,
   `oneios-fairplayd`) from the matching installed runtime even when the source already has every
   optional file.
   It uses the native root's `ProductBuildVersion` (the image manifest build if absent), preferring
   `kernel/<build>/gpuaddon` over `kernel/gpuaddon`. The default must identify the build through
   its kernel profile or a bundle `oneios-target` to replace a binary. Any conflicting target leaves
   the source in place. The runtime archive must match its SHA-256
   in `runtime.json` to replace a binary, and each replacement must be a signed arm64 or arm64e
   iOS Mach-O executable or dylib as expected. Invalid inputs fail preparation. Older runtimes without
   a member keep the checked source copy. Owner assets (`sapd-ios`, Mescal, CoreFP and NAC slices) stay
   with the selected source.
   The tool writes the session payload and a copy of the current launchd cache under
   `<ikernel-scratch>/native-sapd`. Only those mounts are presented read-only to the guest at
   `/private/var/oneios/native-sapd` and `/System/Library/xpc/launchd.plist`.
   The session cache adds the `org.oneios.sapd` job as `mobile` with `SAPD_HOME`, launchd's bootstrap
   port, keepalive and a 30-second restart throttle. The original cache and its backup stay intact.
3. After both mounts succeed, iKernel supplies `libhakios-mescal.dylib` to the specific
   App Store, Weather (`Weather`, `WeatherWidget`, `WeatherFace`, `weatherd`,
   `com.apple.weatherkit.authservice`), Stocks, Music and related framework executables listed in
   `runtime/ikernel/src/proc.rs` (`mescal_client`). Existing library entries are preserved. `fwprep`
   (`p1-2-v30`, ported from iDroid `#2592`) also preserves `com.apple.weatherd`'s firmware `LaunchEvents`
   on iOS (both fresh roots and upgraded existing roots) so `weatherd` can wake before Weather opens.
   The runtime leaves account credentials, activation, purchases, entitlements and protected playback
   to Apple's services.
4. Session teardown removes the mounts. The next boot revalidates the source before reusing scratch
   files. Watch, macOS, custom initial programs, an existing or explicitly disabled `org.oneios.sapd`
   job, and invalid service inputs prevent automatic SAPD startup. `oneios-tool image patches` recognizes
   `image/overlay/userland/sapd`, `sapd-kit`, and native `ikernel: sapd: sapd-native: ready (` session log evidence
   alongside hosted add-ons. For rollback, set `oneios-service-addon=0` in the effective boot arguments
   and restart. Native startup also honors `oneios-sapd-inject=0`, `sheng-gpu-addon=0` and a kit staged
   with `--disable-sapd`. The `oneios-appleid-compat=0` switch still disables Apple ID injection.
   (2026-12-21, issue #464: `weatherd` `LaunchEvents` preservation, `/data/sapd-kit` fallback, non-silent
   `ikernel: sapd: off` logging, `WeatherFace` Mescal client, and `image patches` iKernel recognition are
   host-tested only, not yet phone-booted.)

The runtime refresh is host-tested only. On a fresh phone session, look for
`ikernel: sapd: sapd-native: ready (` and `ikernel: sapd-compat: injecting 1 shim(s) into`
for `AuthKit.framework/akd`.
To verify the exact revision, compare the SHA-256 of
`<ikernel-scratch>/native-sapd/payload/lib/liboneios-appleid.dylib` with the Apple ID library
from the selected runtime add-on. Mount and injection logs alone cannot identify the library revision
or establish successful sign-in.

### Native App Store sign-in

The [S26 Ultra report](https://github.com/akshaynexus/OneiOS/issues/623) on SM-S948B,
OneOS 0.5.243, runtime 0.1.121 and native iOS 27.3 (24C69) describes a working catalog
and a failed sign-in. The session shows the staged kit mounted and injection requested for
`akd` and `accountsd`. It contains no sign-in error chain. The cause on that phone is unconfirmed.

On 2026-12-26 (SM-S928B, iOS 27.3 `24C69`), an earlier `/auth/v1/native/fast/` attempt (with a trailing slash and
without `AMS/1 (dt:1)`) was dropped by Apple's front door with empty 301, 204, 429 and 503 answers, while
`Configurator/2.21` on `/auth/v1/native` signed in to App Store but minted an MDM `,34` session rejected by Apple Music
and entitlements (`apple-tk: false` / `3027`). 0.1.129 then sent every sign-in to `/auth/v1/native/fast` (no trailing
slash) as `MacAppStore/3.0 ... AMS/1 (dt:1)` and only the purchases as `Configurator/2.21`. On SM-S918B (iOS 27.3
`24C69`, 2026-12-31) that sign-in was accepted, but each `buyProduct` after it answered `failureType=2002`
(`MZCommerce.BadPasswordToken`), and iOS asked to sign out and in again.

The App Store is therefore Configurator throughout, and Music stays MacAppStore (`oneios_store_request_use_fast_c`):

| Program | Client |
|---|---|
| `AppStore`, `appstored`, `itunesstored`, `amsaccountsd`, `StoreKitUIService` | `Configurator/2.21`, `/auth/v1/native` |
| `accountsd`, a sign-in Music asked for (by its own user agent) | `MacAppStore/3.0 ... AMS/1 (dt:1)`, `/auth/v1/native/fast` |
| `accountsd`, any other sign-in | `Configurator/2.21`, `/auth/v1/native` |
| `Music`, `itunescloudd` and the others | `MacAppStore/3.0 ... AMS/1 (dt:1)`, purchases `Configurator/2.21` |

Phone-booted on the same phone and day with `ONEIOS_STORE_AUTH_FAST=0` in `accountsd`, `appstored`, `itunesstored`,
`amsaccountsd` and `AppStore`: sign-in `status=0`, `buyProduct` `status=0`, `volumeStoreDownloadProduct` with `songList`,
and the app was installed. The choice by program, Music's sign-in and
the account review page as Configurator (it was completed as MacAppStore, with a MacAppStore sign-in) are host-tested
only; the proof line
`store sign-in: sent to ... as ... for ...` ends with the program that asked. iOS keeps one store session
for the account, so after Music signed in the App Store may ask for the password once more, and the other way round.
`ONEIOS_STORE_AUTH_FAST=0` or `ONEIOS_STORE_AUTH_MODE=configurator` makes every program Configurator, `=1` or
`=macappstore` every program MacAppStore. The Apple ID shim's list below has the details.

### Account lookups after a Store request

Host tests reproduced two transport problems in 0.1.121. A Store lookup returning HTTP 503
could block an account lookup in the same process. The shim now tracks the 2–16 second cooldown
separately for the account and Store endpoints. A read timeout could also replay an already
sent request. Only a transient connection failure before sending can trigger a second attempt.
Both attempts share the 12-second background budget. The main thread keeps its single 250 ms budget.

The regression checks passed in `kernel/tests/host.sh`. The arm64e shim passed
`oneios-tool build guest compat` and `oneios-tool ios macho-check` against iOS 27 stubs.
The fix has not been booted on a phone. During a fresh native session, run
`oneios-tool phone pull-log DIR --native` after sign-in and check the `sign-in` and
`store-account` steps in `DIR/ioslog-appleid.txt`. Keep the logs private and share only
redacted error domains and codes.

### Native session evidence

During the [S26 Ultra report](https://github.com/akshaynexus/OneiOS/issues/468), both 24C69
sessions recorded `ikernel: sapd: off (no staged SAPD kit ...)`. On a host fixture the runtime's
GPU-only add-on left `sapd-service` and `sapd-mescal` missing and `sapd-assets` unknown.
An image with no add-on had all three unknown and `addon missing`. The verified sibling kit
made all three applied and offline preparation reported `ready (staged kit)`. The existing
`conf` row now flags `sheng-gpu-addon=0` and disabled service sidecars and overlays so that
an automatic update can preserve those choices. Host-tested only. Check the ready line
and a current forecast on the phone. A ready service alone does not prove Weather loaded.

The [S23 Ultra report](https://github.com/akshaynexus/OneiOS/issues/469)
on runtime 0.1.110 and OneOS 0.5.214 has the same missing-kit line and a
separate [widget startup crash](native-runtime.md#chrono-startup-on-native-iphones).
Install [OneOS 0.5.217 or later](https://github.com/akshaynexus/OneOS/pull/38)
before staging the runtime so eligible phone-built images get the kit check.
A host replay of the 24C69 GPU-only layout went from off to all three
items applied and `ready (staged kit)`. The disabled overlay stayed off.
The replay verified setup only. Check the forecast and widget on a phone.

**Validation on 2026-12-14.** Host checks covered both kit sources, missing and damaged inputs,
directory permissions, preservation of the stock cache, client selection and read-only mount teardown.
The local 0.1.81 kit and the S24 Ultra's installed image fixture both passed staging. On S24 Ultra
24B156 Boot 26, the switch log recorded `org.oneios.sapd and Mescal client mounted read-only`
and `oneios-tool phone ikernel status` reached the listener while the signer was warming up.
On Boot 27 the owner reported SAP working. The session recorded Mescal requests from
Weather, weatherd and App Store. The last independent listener check occurred before
those requests. Apple ID sign-in and protected playback were not verified.
Check for `native SAPD: listener responded, signer ready` and
`ikernel: sapd: Mescal client requested for` in the status and session log respectively.
Guest stderr goes to `/private/var/tmp/oneios-sapd.log`. Look for a successful signature there
and verify the requested catalog or forecast in the app. A mount or a listener alone proves neither.

**Stocks on 24B156.** On S24 Ultra Boot 39 the signer reported ready, but the stock Stocks
app did not receive the catalog client. In the same process the log records twelve
`StocksKitAuthService` Mescal failures with `AMSErrorDomain` 12 (hardware information
unavailable) followed by failed quote fetches. Native iKernel now includes exactly
`/Applications/Stocks.app/Stocks` and the existing OS Cryptex aliases when the session kit
is enabled. No extension, account service, login or trust policy changed. Host tests
cover the stock path, opt-out, alternate roots and lookalikes. The fix still requires a
phone check. Rebuild `bin/ikernel`, launch Stocks and check for a Mescal client request
from that executable, successful quote refresh and no recurring code 12.

**S24 Ultra Boot 36.** All three kit entries were applied. The saved listener tail had five DNS
errors, two deferred requests and four failures with zero successful signatures. The last reported
failure was a warm-up timeout. App Store started before Wi-Fi received a usable address. Use
`oneios-tool phone ikernel status` to distinguish the live listener reply from those saved events.
The tool counts only the last 64 KiB, starting at the last listener banner when present. A partial
tail can omit earlier events. A refreshed native kit uses iKernel resolution at the native SAPD
home and skips the hosted mDNS wait. Verify the updated kit with a live ready reply, successful
signature counts and visible catalog results.

**S24 Ultra v24, 2026-12-16.** The live listener reported ready. Its log tail
contained one warm-up warning, zero successful signatures, zero failed requests
and zero DNS errors. App Store began loading its network configuration. Both
HTTPS refusals with `NSURLErrorDomain` −1004 in the captured launches were
reported by `ADSearchAdsSettings`. They do not establish a failure of the
local listener or explain the catalog stall. A ready reply alone does not
verify a completed request.

**S24 Ultra v26, 2026-12-16.** With the same kernel and SAPD kit as v25
and the earlier H2 service policy, the owner confirmed visible catalog
results. The live log tail reported eight successes, zero deferred requests,
zero failures, one warm-up warning and zero DNS errors. The App Store
configuration request completed. The search ads refusal remained.

Native iPhone preparation and `phone ikernel sync-v54` now retain or restore the stock
`appleaccountd`, `appleidsetupd`, `akd`, [`adid`](userland.md#native-iphone-storefront-jobs),
`ctkd`, `amsaccountsd`, `amsengagementd`, `jetpackassetd`, `apsd`, `followupd`, `appstored` and `itunesstored`
Mach services on demand. Existing roots need the original launchd cache for missing definitions.
The [native Store and Music policy](userland.md#native-app-store-and-music-service-audit)
also restores shared Identity Services and CloudKit on request. The v26 native
policy omits the H2 job that repeatedly exited on the S24 Ultra. Hardware-backed
operations remain unverified. Watch policy is unchanged.
These stock jobs are independent of SAPD. Native catalog loading, Weather, authentication and
protected media still need independent verification. The hosted XNU results below apply only to
that engine.

## Hosted XNU

`tools/sapd` is a small storefront-signing service, written in Rust by OneiOS as a clean port of
[ipatool](https://github.com/majd/ipatool) v2.7.0's SAP (Mescal) engine. On the iOS boot it listens on
`127.0.0.1:8099` and answers `POST /sign` from the App Store / Weather chain, producing the
`X-Apple-ActionSignature` that Apple's storefront-token, catalog and Today/Weather requests must carry.
The App Store / Weather catalog can then be browsed — **without an Apple ID and without signing in**.

It runs **beside** the FairPlayIOKit kernel bridge of PR #110
(`kernel/patches/oneios-hosted/fairplay`, series 0118, `oneios-fairplay=1`): the kernel bridge keeps
fairplayd's IOKit channel complete (a working FairPlay channel — device identity, keyseed, verify, device
type), and sapd makes the *signature* the storefront chain needs. The two are different layers of the same
chain and both run.

## The honest boundary

**sapd signs; it does not decrypt or bypass.** The signature comes from Apple's own software — the macOS
CoreFP binary, run under the Unicorn emulator — so it has no Secure Enclave and no Apple-issued per-device
key. Apple's servers still decide what a given signature may buy. Specifically:

- **Works**: storefront / catalog / Today / Weather browse as content (the reference manifest is hakios's
  "App Store catalog", checked on Darwin 27). The `X-Apple-ActionSignature` header is present and
  authorised.
- **Not attempted in sapd**: app download/install, Apple Music content streaming, playback licenses, any
  purchase bypass. Those stay **gated by Apple's server-side device recognition** — the same honest line:
  Apple's servers accept or refuse the signature. This is the design, not a secret.

**The DRM boundary now that fpdec and the kernel pager exist.** sapd still only *signs* — both the SAP
(Mescal) engine and the Absinthe (NAC) engine produce the signatures/validation data Apple's software
would produce on a recognized device. FairPlay *decryption* is a separate concern and lives elsewhere:
the offline `fpdec` decryptor (in `oneios-anisetted`), the standalone `oneios-fairplayd` daemon
(`userland/fairplay/`, below) and the in-kernel `apple_protect_pager` FairPlay driver (hosted XNU
`/dev/oneios_fp`; native iKernel emulates the same device). sapd does not decrypt content and does not
call those paths; keeping the signer and the decryptor apart is deliberate so each stays auditable.

### Offline FairPlay decryption (`oneios-fairplayd` and the install hooks)

`oneios-fairplayd` (`oneios-tool build guest fairplayd`, `userland/fairplay/oneios_fairplayd.mm`, ported
from `tiann/iauth`'s `idroid_fairplayd`; GPL-3.0-or-later, built against the MIT iOSStore
FairPlay engine submodule `userland/fairplay/iOSStore`) runs on loopback `127.0.0.1:6968` with state under `/private/var/oneios/fairplay` and log
`/private/var/tmp/oneios-fairplayd.log`. On hosted XNU it is a root service; native iKernel stages it into
the runtime add-on and starts `com.oneios.fairplayd`. It accepts a `.fpauth` authorization (`IPATFPA1`) or a
16-byte iPhone credential through `/v1/fairplay/import` (or mirrors the zero-VM `.cred` files
`oneios-anisetted` writes), serves decrypted IPAs to `appstored` as Range assets
(`/v1/fairplay/asset`), and keeps a 15-minute verified Mach-O SHA-256 registry (`/v1/fairplay/verified`).

`oneios-anisetted` (`:6969`, above) also runs zero-VM FairPlay machine authorization
(`userland/anisette/AppleAuthStore/anisetted/redwood_fp_enroll.*`, the AppleAuthStore submodule at PR #12, GPL-3.0-or-later;
tables from hyperion-cs/appleseum). `POST /v1/fairplay/auto_enroll` takes the account's DSID and
`X-Token`, posts `commerce/machine/authorize` with the daemon's own store GUID and GSA/AMD headers,
unwraps the keybag and writes 16-byte `.cred` credentials into `/private/var/oneios/fairplay`.
`GET /v1/fairplay/enroll_status` reports the state. `oneios-anisetted` (apple-auth v0.1.6) also
provisions the GSA profile for the iPhone ADI platform by default (`/reprovision?platform=mac|iphone`
switches it) and serves `GET /login_code` for the self-2FA hook in `akd`
(`+[AKAppleIDCodeGenerator generateLoginCode:]` returns that code). With no external export, this is how the first
credential appears: `OneiOSFairPlayCompat.mm` observes `appstored`'s Store buy-host requests and
asks `oneios-anisetted` to enroll once per DSID when `.fpdec_armed` is absent. `oneios-fairplayd`
mirrors those `.cred` files into its own `credentials/` layout.

The injected `liboneios-appleid.dylib` (`tools/sapd/compat/OneiOSFairPlayCompat.mm`, GPL-3.0-or-later, a
separate translation unit calling the BSD shim's bridges) hooks `appstored`'s `AppInstallDownloadTask` and
`AppInstallInstallTask` to redirect a Store download to the decrypted asset and inject SINF, and hooks
`installd`'s `+[MICodeSigningVerifier _validateSignatureAndCopyInfoForURL:withOptions:error:]` to accept a
binary whose SHA-256 the daemon reported as verified when its own signature check fails. The `installd`
role is new (`kOneiOSAppleIDRoleInstall`), so the shim does nothing else in that process. When the daemon
has no credential or authorization yet, the hooks leave the old path unchanged.

The SINFs a purchase answers with (`songList`, the package's `sinf`/`sinfs`) are kept in memory and written to
`/private/var/oneios/fairplay/sinf/oneios-fairplay-sinf-ITEM.bin`, which survives a reboot. They used to go to
`/private/var/tmp`, which iOS empties at every boot (`dirs_cleaner`). A download that `appstored` resumed after a
reboot then had no SINF: `oneios-fairplayd` logged `decrypt: SINF manifest source is missing` and the App Store
installed the encrypted binary, which the loader refuses (`FairPlay-encrypted (cryptid=1)`, exit 127; HITMAN World
of Assassination on the Tab S9, 2027-01-01). A SINF in the old folder is still read.

On native iKernel, `fpdec` (`oneios-anisetted`, `RW_FPDEC_BACKEND_AUTO`) registers per-page keys through the
emulated `/dev/oneios_fp` ioctls (`runtime/ikernel/src/fairplay_keys.rs`, matching
`FairPlayPagerCore.h`), and the loader decrypts a `cryptid=1` Mach-O in RAM when a registered key set matches
its `(dev, ino, file_size, slice_offset, cpu_type/subtype)` and crypt range; without keys it still logs and
fails with `ENOEXEC`. `FairPlayIOKit` selector 40 (`fairplaydeviceidentityd`, 32-byte in/out) now answers a
stable per-device derived value instead of `0xe00002c7`. Host-tested only; not booted.

Signing happens on the phone's own Wi-Fi (sapd does the small SAP setup handshake with Apple once, then
signs from then on; the NAC engine does the iCloud qualify handshake and re-establishes its session every
nine minutes). Nothing runs on a host computer.

## What it is

The reference engine (`ipatool/internal/sap`, MIT) runs Apple's **x86-64 CoreFP** from a macOS 10.9
update in the **Unicorn emulator** (which translates x86-64 to arm64 while it runs), and does SAP's setup
handshake with Apple once, then signs whatever it is given. This is the `tools/sapd` Rust crate — a
byte-compatible port of that state machine: the same phases (assets → machine open → initialize →
certificate → exchange → sign), the same numbers, the same boundary. The port is a from-scratch Rust
implementation of the protocol (not a copy of the Go code), verified against the reference's own image
data on this host.

The crate is one source tree that builds for two targets (`oneios-tool build guest sapd`):

| Target | Use |
|---|---|
| Host (linux/macOS) | the build-time asset fetch and the host tests (`scripts/sapd/host-test.sh`) |
| `aarch64-apple-ios` | the phone binary `sapd-ios`, ldid-signed with `tools/sapd/sapd-ent.plist` |

Modules (`tools/sapd/src`): `assets` (the four pinned Apple files, fetched by byte range from Apple's
update package and verified by size + SHA-256), `xar` + `cpio` (the container readers), `machimage`
(Apple's x86-64 Mach-O: fat slice, segments, symbol table, export trie, dyld rebase/bind opcodes —
verified to match go-macho's lists exactly for CoreFP/CommerceKit/CommerceCore), `unicorn` (the Unicorn C
API FFI), `machine` + `shims` (the SAP guest: memory regions, scratch, SysV calls, the entry points, and
the shim services the Apple binaries import), `protocol` (the SAP setup certificate GET + exchange POST),
`signer`, `service` (the HTTP `/sign` + `/healthz` surface on the loopback, plus the NAC routes and the
unified `/health`), `nac` (the Absinthe/NAC signer and iCloud handshake over the vendored
`corefp/absinthe_nac.c`), and `engines` (the engine flavors, the `fp-engines` directory resolution, the
AOSKit fetch and the Android-engine ELF verification).

One port from [DenialOfGravity/ios-redfin](https://github.com/DenialOfGravity/ios-redfin) (MIT, (c) 2026
dipa-studio), which builds its own store chain on this crate: `Xar::open_file_at` opens the payload's
bzip2 stream with a direct mid-payload seek (one ranged request) where read-and-discard would pull every
skipped byte through the reader. Their hardware-ID override patch is **not** taken: OneiOS's compiled-in
`SAP_HARDWARE_ID` marker is the identity the working auth chain is bound to.

## Mandatory, on by default

The signer is **mandatory and on by default** — there is no opt-in flag any more. `sapd serve` always
binds `127.0.0.1:8099` and logs `sapd: mandatory signer active (SAP/Mescal + Absinthe/NAC)`. A missing or
invalid asset does **not** take the service silently off; it *health-degrades* the affected engine:

- `GET /health` returns one JSON object for both engines, e.g.
  `{"mandatory":true,"sap":{"ready":true},"nac":{"ready":false,"available":false,"reason":"…"}}`.
  `available:false` means the engine's asset/engine is missing or invalid (a latched, non-recoverable
  state for this boot); `ready:false,available:true` means it is still warming (network/handshake).
- The affected engine's sign returns `503` with the reason; the other engine keeps working.
- The hosted and native launchd jobs start sapd unconditionally (Stream A's `oneios-fwprep`); the way back
  to One UI is never affected (no side-key grab, no reboot, no realtime, bind mounts always torn down).

## Absinthe / NAC engine and the engine flavors

A second engine runs behind the same port: the **Absinthe / NAC** signer (`src/nac.rs`), the iCloud
validation-data counterpart of the SAP signer. It runs Apple's **OS X 10.9 AOSKit x86-64** slice (the
"whitebox NAC") inside the same Unicorn x86-64, driven by the vendored, platform-neutral C engine
`tools/sapd/corefp/absinthe_nac.c` (MPL-2.0, vendored from UniXNU/AppleAuthStore@ceacc01) through the
OneiOS Unicorn vtable shim `tools/sapd/corefp/nac_uc_api.c`. The handshake is live against
`setup.icloud.com/setup/qualify/{cert,session}` (NACInit → base64 request in `X-MMe-Nas-Session` →
`session-info` → NACKeyEstablishment), with the session re-established every nine minutes. The x86-64 engine's
handshake names its machine in `X-MMe-Client-Info` (`NAC_CLIENT_INFO`, a MacBookPro13,3); the arm64 engine's sends
no such header, as in `tiann/iauth`, because its session request already carries a Mac14,2.

HTTP surface added for it (loopback only): `POST /nac/sign` (aliases `/absinthe-sign`, `/absinthe`),
`GET /nac/healthz`, `GET /nac/readyz`, and the unified `GET /health`. `GET /identity` answers
`{"serial":...,"store_guid":...}`: the serial of the provisioned machine the engine signs for and the provider's store
GUID (404 before provisioning), so that the sign-in shims describe the same machine (docs/userland.md 4e). The engine is
rebuilt before a signature when the provider has provisioned another machine since. `POST /note` writes the body to
sapd's log as one `note: ...` line (printable ASCII, 600 characters at most); the sign-in shims record Apple's answers
with it.

**Engine flavors.** Two flavors of the Apple FairPlay/SAP engine are supported, selected by what is staged
in the `fp-engines` directory:

| Flavor | Engine files | Arch | NAC whitebox |
|---|---|---|---|
| **macos** (default) | `CoreFP` + `CommerceKit` + `CommerceCore` + `CoreFP.icxs` (OS X 10.9) | x86-64 | `AOSKit_x86_64.zlib` |
| **android** | `libCoreFP.so` + `libstoreapi.so` (Apple Music APK, arm64-v8a) | aarch64 | (n/a) |

`macos` is the default behaviour and is unchanged for the four CoreFP files. `fp-engines` is resolved from
the first directory that exists: `$ONEIOS_FP_ENGINES`, then `<sapd-home>/fp-engines`, then the phone
override `/private/var/oneios/fp-engines`, then the shipped fallback `/usr/libexec/oneios-fp-engines`.

**Fetching the engine assets (no Python).** The AOSKit slice is fetched by sapd's own verified byte-range +
XAR/cpio/bzip2 readers; the Apple Music arm64-v8a ELFs are fetched + extracted + verified by the Rust build
module `tools/oneios-tool/crates/oneios-tool/src/build_sapd_android.rs` (the replacement for the retired
`fetch-fp-engines.py` / `extract-fp-engines.py` / `fetch-aoskit.py`). Neither the APK nor any Apple file is
committed. Commands:

```sh
sapd assets fetch DIR                    # the four CoreFP files only (original default, unchanged)
sapd assets fetch --flavor macos DIR     # + the AOSKit x86-64 NAC slice (DIR/fp-engines/AOSKit_x86_64.zlib)
sapd assets fetch --flavor android DIR   # verify the staged arm64-v8a engines (ELF64 AArch64 + 5 SAP exports)
oneios-tool build guest sapd --flavor android   # download + extract + stage the arm64-v8a engines
```

The AOSKit slice is SHA-256-pinned (`src/nac.rs` `AOSKIT_SHA256`); `libstoreapi.so` must export the five
required SAP symbols (`src/engines.rs` `REQUIRED_SAP_SYMBOLS`); both ELFs must be ELF64 little-endian
AArch64. sapd verifies whatever it loads before mapping it.

### Per-device NAC identity

The NAC engine presents a Mac identity to Apple. By default it is the engine's built-in (MacBookPro13,3)
identity. When oneios-anisetted has provisioned (`/private/var/oneios/adi/state.json`, or
`$ONEIOS_ADI_DIR`), `NacSigner::new` binds a **per-device** identity derived from that state
(`src/nac.rs` `NacIdentity::derive`, matching the AppleAuthStore/iauth `SyntheticIdentity` derivation): the
provisioned `device_id` becomes `IOPlatformUUID` (== `X-Mme-Device-Id`), and `hw_hex` seeds a deterministic
per-device 10-char serial, 17-char MLB and locally-administered Wi-Fi MAC. The fields are handed to the C
engine through `oneios_nac_engine_create_id` (`corefp/nac_uc_api.c`); a field the loader cannot derive keeps
the engine default. A no-provisioning build still constructs (identity falls back to the default). The log
line `sapd[nac]: per-device identity bound (uuid=… serial=…)` records it.

### The no-Mac arm64 AppleAccount source (`src/ipsw.rs`, `nac_fetch.rs`, `corefp/nac_arm64.cpp`)

`tiann/iauth`'s standalone `idroid-nacd` proves iCloud NAC can be signed on the phone with **zero Mac and no
tethered relay** by running the *arm64* `AppleAccount` (macOS 27.0.1 `26A434`) under Unicorn ARM64, with the
arm64 `AppleAccount` extracted directly from Apple's public restore IPSW over HTTP Range (no Apple file ever
committed, CLAUDE.md). OneiOS implements both halves natively:

- **Extraction (`oneios-tool sapd nac-fetch --out DIR [--ipsw URL|FILE] [--key-cache DIR]`):** lives in
  `tools/oneios-tool/crates/oneios-sapd/src/nac_fetch.rs` and reuses `oneios-image`'s HTTP Range ZIP64,
  WKMS FCS HPKE P-256 AEA key unwrap, APFS, and LZBITMAP primitives plus dyld shared cache v5 slide decoding
  and `__LINKEDIT` export (ported from `WindySha/iOSStore@9883225`, MIT). It verifies the exported Mach-O
  against its exact pinned size (`4,771,992` B) and SHA-256 (`3ce4f8ab…`) and atomically installs
  `DIR/AppleAccount_26A434` (mode `0600`).
- **Execution (`tools/sapd/corefp/nac_arm64.{h,cpp}`, `src/nac.rs`):** portable C++17 port of
  `tiann/iauth@88c16e9`'s `Arm64NacEngine` + `NacExtraShims` (GPL-3.0-or-later) and `WindySha/iOSStore`'s
  arm64e Mach-O loader / PAC stripper / prelinked trampolines (MIT) running inside dual-arch Unicorn
  (`-DUNICORN_ARCH=x86;aarch64`), bound to the per-device `NacIdentity` (`boot_uuid`, `ecid_le`,
  `unique_device_id`). `NacSigner::new` selects `AppleAccount_26A434` automatically when staged and falls
  back cleanly to the x86-64 `AOSKit` engine when absent. `sapd nac-image fetch` delegates live extraction to
  `oneios-tool sapd nac-fetch`.
- **Android CoreFP runtime (`tools/sapd/corefp/android_sap_arm64.{h,cpp}`, `src/android_sap.rs`):** portable
  C++17 port of `UniXNU/AppleAuthStore@ceacc01`'s Unicorn ARM64 ELF64 loader + bionic stub dispatcher (MIT),
  driving Apple Music's `libCoreFP.so` + `libstoreapi.so` (`N8jdR29h`, `cp2g1b9ro`, `Mib5yocT`, `Fc3vhtJDvr`,
  `IPaI1oem5iL`) for `--flavor android` / `SAPD_FLAVOR=android` (and automatic fallback when macOS CoreFP
  assets are absent). `/health` reports the active SAP flavor in `"sap":{"flavor":"macos"|"android"}`.
  Host-tested offline only; phone-boot validation pending.

- **Paired macOS FairPlay runtime (`tools/sapd/corefp/nac_arm64.{h,cpp}`, `src/fairplay_rt.rs`, `fairplay_fetch.rs`):**
  runs the pinned macOS 27.0.1 (`26A434`) `FairPlayIOKit` kext (`0x700000000510`, kernel base `0xfffffe0007004000`,
  with `DYLD_CHAINED_PTR_64_KERNEL_CACHE` relocation, selectors 21/22/23 (`_UeFdbi`, `_V2F1SYee`, `_QIWEiU`), and
  software `IOAESAccelerator` AES-128-CBC including slots `0x899..0x89c`) paired with `fairplayd` (`0x600000000000`,
  paused at `CFRunLoopRun`) under Unicorn ARM64 (design adapted from `londek/ipadecrypt` /
  `brunostjohn/ios-on-switch-lmao`'s `ModernADI`).
  `oneios-tool sapd fairplay-fetch --out DIR [--ipsw URL|FILE] [--key-cache DIR]` extracts and verifies
  `fairplayd_26A434` (`17,389,744` B, SHA-256 `1e58d37e…`) from the IPSW SystemOS APFS volume and exports
  `FairPlayIOKit_26A434` from `kernelcache.release.mac13j` (`IM4P` -> LZFSE -> `MH_FILESET` -> standalone Mach-O
  with resolved kernel symbols).
  When both files are staged in `fp-engines/`, `sapd` boots the pair in the background, reports its state under
  `"fairplay"` in `GET /health` and `GET /fairplay/readyz`, and serves:
  - `POST /fairplay/mach`: accepts raw Mach messages or `"FPME"` complex OOL envelopes, rewriting non-session
    `msgh_local_port` to Unicorn bootstrap port `1` so primary `172B id=1202` and session MIG (`1200..1204`) calls
    dispatch cleanly.
  - `POST /fairplay/xpc`: accepts `"FPXE"` XPC dictionaries from `com.apple.fairplayd.xpc`, forwards synthetic
    caller metadata (`__oneios_fp_client`, `__oneios_fp_pid`, `__oneios_fp_euid`, and `__oneios_fp_ent_mask` for
    `com.apple.private.fpsd.client`, `FairPlay-CoreML-Client`, and `FairPlay-Classic-Client`) into the guest
    `SecTask` entitlement shim (returning a `CFNumber` client ID with 64-bit `CFNumberGetValue` support and
    truthful boolean entitlements), bridges outbound client `_xpc_connection_send_message_with_reply_sync` calls on
    Apple targets (using `-fblocks` in `tools/sapd/build.rs` and the ADI/FairPlay client entitlements in
    `tools/sapd/sapd-ent.plist`, guarding against `com.apple.fairplayd.xpc` self-recursion), provides CF
    boolean/Mach-O `__cfstring`, `IORegistryEntry*` (`IOMACAddress`, `IOBuiltin`, platform serial/UUID, `board-id`,
    `unique-chip-id`, `model`), obfuscated MobileGestalt (`MGCopyAnswer`), `FPDI` dictionary/array, and iOS
    FairPlay VFS/stat shims (including `/var/db/fpsd/SC Info` and `.sids`), and records compact per-RPC shim traces
    (`oneios_fairplay_rt_last_trace`).
  - `POST /fairplay/iokit`: IOKit selector dispatch plus optional selector-26 indirect buffer.
  **Validation:** host-tested with live `26A434` IPSW extraction (`fairplay-fetch`) and `tools/sapd` `cargo test`
  (63/63 passing against `out/fp-26a434`, including `"FPME"` MIG dispatch and `"FPXE"` XPC client-ID forwarding).
  On the Galaxy S24 Ultra (`SM-S928B`, iKernel iOS 27.3 `24C69`), selectors 21–23, primary bootstrap port `1`
  rewriting (`fairplay-mach` 100% `rc=0`), the `"FPXE"` `com.apple.fairplayd.xpc` bridge, caller `fairplay-client`
  + boolean entitlement-mask forwarding, and outbound XPC client forwarding to `com.apple.adid` are phone-verified
  (`Music` clears `ICError -7500`, `ICError -7501` / `ICFairPlayError -42003`, and `SonicKit.FairPlay.Error Code=10`,
  reaches `SC Info.sidb/.sidn/.sids/.sido` lookups + `xpc_sync(com.apple.adid:data)->data` + `AVContentKeySession`
  creation; remaining playback blockers are `ICFairPlayError -42018` on missing `SC Info` keybag / `adid` reply
  handling and `lskdP7d` exiting with `exit(92)`).

```sh
oneios-tool sapd nac-fetch --out DIR [--ipsw URL|FILE] [--key-cache DIR]       # extract & verify AppleAccount_26A434
oneios-tool sapd fairplay-fetch --out DIR [--ipsw URL|FILE] [--key-cache DIR]  # extract & verify fairplayd + FairPlayIOKit
sapd nac-image status [--state-dir DIR]   # is the arm64 AppleAccount available (cache or staged)? + the pins
sapd nac-image fetch  [--state-dir DIR]   # cache -> staged -> oneios-tool sapd nac-fetch; verify
```

## Memory during warm-up

The engine requests a 64 MiB translation cache before initialization (Unicorn 2.1's `UC_CTL_TCG_BUFFER_SIZE`).
This reduces the virtual range that changes between writable and executable on iOS from the arm64 default of
1 GiB. Only touched pages count towards resident memory. The loader also compacts a verified universal binary in
its own allocation before mapping the x86-64 slice, so it does not hold the fat CoreFP image and a full copy of its
slice at the same time. The run deadline is the `Watchdog` thread in `src/unicorn.rs`. To roll back, restore the
previous signed service add-on with `oneios-tool phone addon` before the next boot.

## The build

`oneios-tool build guest compat` builds the in-tree Apple ID, activation, and location shims plus the
FairPlay companion for the default release add-on. It does not build standalone SAPD or fetch Apple assets.
The release checks the two hosted kernel patches and logs inclusion per guest build. The separate SAPD kit
below is separate from the runtime package.

The Rust guest builder owns the orchestration (no Python, no Go module in the tree, no Apple file in the
repo — everything it downloads or builds lands in git-ignored `out/`):

```sh
oneios-tool build guest sapd                                  # host + verified assets
oneios-tool build guest sapd --component host,ios,assets,inject  # the complete phone kit
oneios-tool build guest sapd --component inject               # injection alone
oneios-tool --jobs 8 build guest sapd --ios --inject          # host/assets + iOS + injection
```

`--out DIR` selects the kit directory (default `out/sapd`), and `JOBS=N` or the top-level `--jobs N`
bounds compile lanes. Independent host, iOS and injection lanes split that budget; the standalone default
is `host,assets`. `build guest all` requires the **complete** kit (`host,ios,assets,inject`) unless
`--no-sapd` is explicit. Normal builds do not run test suites.

1. **Unicorn 2.1.4** — Linux x86-64 uses the verified host wheel. On macOS, CMake and Ninja build
   `out/unicorn/host/libunicorn.a` (`-DUNICORN_ARCH=x86;aarch64`) against the macOS SDK. Both macOS and iOS
   read one SHA-256-verified archive (`out/unicorn.tar.gz`, or a read-only input from `--unicorn-tarball` /
   `UNICORN_TARBALL`). iOS extracts into `out/unicorn-src/unicorn-2.1.4` and macOS uses
   `out/unicorn-src/macos/unicorn-2.1.4`. Override `out/unicorn-src` with `--unicorn-src` or `UNICORN_SRC`.
   Only the iOS copy receives ipatool's patch (`tools/sapd/patches/unicorn-ios.patch`, MIT) and builds with
   `-DUNICORN_ARCH=x86;aarch64`. Its archive is `out/unicorn/ios/libunicorn.a`.
2. **The Rust crate** — `cargo build` for the host and/or `--target aarch64-apple-ios` for the phone; the
   iOS binary is signed with ldid + `tools/sapd/sapd-ent.plist` when ldid is available. The complete
   default kit also requires ldid for its injection libraries and fails clearly when it is absent.
3. **The Apple assets** — `sapd assets fetch` verifies the four pinned files under
   `out/sapd/sapd-home/.../apple-assets-v2` and reuses a complete, SHA-256-verified cache. It pulls byte ranges
   from Apple's OS X 10.9 update package only when that cache is absent or invalid, then verifies and installs it.
4. **The inject dylibs** (`--component inject`, needs the iOS SDK + ldid) — hakios's `inject_mescal.m` +
   `inject_store.c` (fetched from a pinned hakios commit), OneiOS's `tools/sapd/fairplay_serve.c`, and the
   in-tree `BSD-2-Clause-Patent` compatibility shims under `tools/sapd/compat/` (`OneiOSAppleID.mm`,
   `OneiOSActivation.mm`, `OneiOSLocation.mm`, ported from `brunostjohn/ios-on-switch-lmao` `9f681c3358`),
   compiled with `scripts/ios/ios-clang` / `ios-clang++` and signed with `ldid -S` into
   `out/sapd/lib/libhakios-mescal.dylib`, `libhakios-store.dylib`, `liboneios-fairplay.dylib`,
   `liboneios-appleid.dylib`, `liboneios-activation.dylib`, and `liboneios-location.dylib`.

Result (`out/sapd`, the reference's `SAPD_DIR`): `sapd-ios`, `sapd-host`, the four Apple files under
`sapd-home/`, and the inject dylibs under `lib/`. `build guest all` also validates the local FairPlay
CoreFP kit and writes `fairplay-kit.json` beside the guest addon unless `--no-fairplay` is explicit.

**Build-host requirements:** cargo/rustc, clang + llvm tools, cmake, ninja, curl and network to Apple for
host/assets. The iOS component additionally needs the repo's ld64 SDK toolchain and Rust target; injection
needs ldid (found in `PATH` or the iOS cctools directory). Missing tools for an explicitly selected
component are errors. A phone boot remains a separate Mac-driven test.

## Staging into the image

A local repository-backed image build requires the complete phone kit by default and rejects a
missing or unsigned component before staging. Use `--no-sapd` to opt out explicitly. The app's
phone-only image builder does not install this local kit or acquire its Apple assets by default.

`sapd` is too big for the RAM disk, so it goes in the flash image like the reference. On OneiOS the
mapping is:

- **the seed tree** (`/private/var/oneios` on the guest): `oneios/sapd/sapd-ios`, the four Apple files
  under `oneios/sapd/sapd-home/.../apple-assets-v2`, `oneios/sapd/lib/*.dylib`, and a **oneios-init
  service** (`oneios/services.d/sapd.conf` + `oneios/enabled/sapd`) that starts sapd at boot — the repo's
  own service manager (docs/userland.md), the equivalent of hakios's `rc.jobs` line. sapd reads its
  asset cache read-only from flash and sets its own `HOME` to `sapd-home`.
- **the overlay** (`overlay/userland/sapd`) — the same files for the runtime to hand the guest.
- **the launchd compiled cache** (optional, `--os-root`): adds
  `EnvironmentVariables: DYLD_INSERT_LIBRARIES=/private/var/oneios/sapd/lib/libhakios-mescal.dylib` to
  the store/AMS daemons (`--procs`, default `appstored amsaccountsd accountsd itunesstored itunescloudd
  jetpackassetd weatherd weatherservicesd`). The inject library only hooks processes that carry the AMS
  Mescal classes and does nothing in the others; when sapd does not answer each hook falls back to the
  phone's own (broken) path, so the default-off build is safe.

Use `oneios-tool build image ... --patch-sapd out/sapd` (also `oneios-tool image build`) to install the
service in a new seed; it is on by default in this branch, with `--no-sapd` as the opt-out. This leaves the
stock OS launchd cache intact. `oneios-tool image sapd-patch --os-root DIR` is a separate operation for a
writable OS tree.

For an **existing Data store**, build a service addon instead of replacing `data.seed`:

```sh
oneios-tool build helpers core                 # oneios-init for a store that has no service manager
oneios-tool image sapd-patch --sapd-dir out/sapd --no-launchd --addon out/sapd-service.gpuaddon
oneios-tool phone addon out/sapd-service.gpuaddon
```

Use `--merge EXISTING.gpuaddon` to preserve Metal, camera, and unrelated services in one sidecar. Hosted patch
0121 mounts only OneiOS's `services.d`, `enabled`, and `sapd` directories, read-only, over the existing store;
other seed services remain visible and Apple's launchd cache is untouched. Service mounts are on by default
(`oneios-service-addon=0` disables them), and `--disable-sapd` stages sapd without its enabled marker. The phone
boot must prove the mounts, signatures, and listener; this migration was host-tested only.

On the phone the same add-on is assembled by `oneios-tool image sapd-place --stage STAGE --out DIR --kit KITDIR`
(`oneios-imagebuild/src/sapdplace.rs`): `KITDIR` is an `out/sapd`-shaped folder plus the signed arm64e
`oneios-init` (and `oneios-oslog` beside it when there is one), verified by `verify_materials`, and packed by the
same `service_addon_files` the PC path uses, so an existing sidecar keeps its Metal, camera and unrelated service
members. A set that has no sidecar of its own starts from the staged runtime's add-on
(`runtime/kernel/<build>/gpuaddon`, else `runtime/kernel/gpuaddon`, with xnuhost's `oneios-target` rule), so the
placed sidecar does not hide the runtime's Metal plug-in, capture plug-in and compatibility dylibs once it wins at
boot; an add-on whose plug-ins name another build is left out, as xnuhost leaves it out, and one that cannot be
read is refused.
It writes only `DIR/kernel.kc.gpuaddon`, `DIR/owner-trust.json` (the set's, with the add-on's CDHashes)
and `DIR/manifest.json`, which the app's root script moves into `image/`. One difference from `sapd-patch
--addon`: `addons/libhakios-store.dylib` is packed as well, so hosted 0031 mounts the store library at
`/System/Library/Extensions/` beside the Mescal library and the four `liboneios-*` dylibs (an older add-on's copy
of that path is replaced, never doubled). Apple's four asset files stay in the service tree only and are never
copied under `addons/`.

**Loading the Mescal hook and FairPlay fast-fail stub on the addon path (hosted patch 0124).** The addon path
never edits Apple's launchd cache, so hosted patch **0124** adds `DYLD_INSERT_LIBRARIES` at exec time in the
kernel instead and marks the gated image `CS_GET_TASK_ALLOW` (clearing `CS_RESTRICT`) so dyld honours the
insert for Apple's platform binaries. Both dylibs are staged in the addon's `addons/` directory so hosted 0031
union-mounts them at `/System/Library/Extensions/` (where Apple's Sandbox and System Policy permit
`file-read-*` and `file-map-executable`, and `owner-trust.json` supplies their CDHashes):

- `/System/Library/Extensions/libhakios-mescal.dylib` -> the store/AMS/Weather/media daemons and apps
  (`appstored`, `amsaccountsd`, `accountsd`, `itunesstored`, `itunescloudd`, `jetpackassetd`, `weatherd`,
  `weatherservicesd`, `com.apple.weatherkit.authservice`, `storekitd`, `storekitagent`, `gamed`, `musicd`,
  `videosubscriptionsd`, `bookassetd`, `bookdatastored`, `promotedcontentd`, `sportsd`, `watchlistd`,
  `newsd`, `networkserviceproxy`, `AppStore`, `MobileStore`, `Music`, `Books`, `News`, `Podcasts`, `Weather`,
  `WeatherWidget` — `locationd` is excluded because the constructor deadlocks it).
- `/System/Library/Extensions/liboneios-fairplay.dylib` (`tools/sapd/fairplay_serve.c`) -> `fairplayd.H2`:
  - **Native passthrough + 15 s startup safety net (default when kernel 0118 registers
    `com_apple_driver_FairPlayIOKit` or `AvpFairPlayDriver`):** probes IOKit via `dlopen`, detects the real
    driver classes, and returns from the constructor so **Apple's real `fairplayd.H2`** runs unmodified against
    our kernel `0118` bridge (never artificially denying legitimate signed-in Apple ID, Music, or App Store
    flows). Because `24B156` `fairplayd.H2` returns from `main()` via `retab` into dyld -> `libSystem`'s `exit()`
    (bypassing `__DATA,__interpose` on `exit`/`_exit`, as proved in S24 Ultra boot12), the constructor arms an
    **`atexit()` handler + `__attribute__((destructor))`** alongside `__DATA,__interpose` on `bootstrap_check_in`,
    `exit`, and `_exit`. If real `fairplayd.H2` exits prematurely within 15 s of startup, the fallback
    catches the exit (clean or not) and enters fast-fail MGI so Music / App Store / Weather never
    hang: the 24C69 on-demand instances return from `main()` in 0-22 ms (launchd pushes the respawn
    out by 10 seconds), and the instant `KERN_FAILURE` is also what lets the Apple ID shim's dt:1
    fallback recover — without it the requests racing the exit are lost with no failure signal and
    every Apple-auth flow stalls at loading.
    (`ONEIOS_FP_WATCH_ONLY=1` disables even the exit fallback; `ONEIOS_FP_FORCE_STUB=1` forces stub mode.)
  - **Sapd-backed MIG + XPC bridge + fast-fail fallback (automatic when `fairplayd.H2` exits prematurely or on
    kernels without a working driver):** checks in to `com.apple.fairplayd` and `com.apple.fairplayd.versioned` on
    direct per-port `mach_msg` worker threads (avoiding Protobox's Mach trap 20 denial). For each MIG request
    (including complex OOL descriptors on `1200`/`1202`), it serializes an `"FPME"` envelope to `sapd`'s
    `POST http://127.0.0.1:8099/fairplay/mach` and returns the emulated macOS `fairplayd` reply (including complex
    OOL reply descriptors) to the caller. For `com.apple.fairplayd.xpc`, it runs an XPC Mach service listener that
    extracts the caller's `audit_token_t` (`pid`, `euid`), `fairplay-client` entitlement (`CFNumber` or
    `CFString`), and boolean FairPlay client entitlements (`com.apple.private.fpsd.client`,
    `FairPlay-CoreML-Client`, `FairPlay-Classic-Client` via `SecTaskCopyValueForEntitlement`), serializes the
    request dictionary plus synthetic caller metadata (`__oneios_fp_*`) into an `"FPXE"` envelope to
    `POST http://127.0.0.1:8099/fairplay/xpc`, and deserializes the `"FPXE"` reply back into an `xpc_object_t`. If `sapd` is unavailable, warming up, returns non-200, or
    `ONEIOS_FP_FORCE_FASTFAIL=1` is set (rollback switch), it falls back immediately to replying `KERN_FAILURE`
    while calling `mach_msg_destroy()` to free complex OOL VM descriptors/vouchers (preventing per-RPC VM leaks),
    and cancels peers on `com.apple.fairplayd.xpc`.

The companion is also the kernel relay's handler (2026-12-10): it opens the FairPlay service with the type
`0x4f4e45` and services `OneiOSFairPlayRelayUserClient` (0 register, 1 next, 2 answer), forwarding unhandled
IOKit selectors to `POST http://127.0.0.1:8099/fairplay/iokit` when `sapd`'s FairPlay runtime is ready (and
falling back to `kIOReturnNotReady` when unavailable or `ONEIOS_FP_FORCE_FASTFAIL=1`;
kernel/patches/oneios-hosted/fairplay/README.md, "The user-space relay").

The gate is `oneios-sapd-inject` (default on; `oneios-sapd-inject=0` is the opt-out) plus 0121's
`/private/var/oneios/enabled/sapd` marker. On a store without sapd the marker is absent and the patch is
inert — no S24 Ultra default changes for a non-sapd boot. Each gated exec logs
`OneiOS sapd-inject: <leaf> gets DYLD_INSERT_LIBRARIES=/System/Library/Extensions/...` to `xnuhost.log`.

**Apple ID, Scoped Activation, and Location compatibility shims (`oneios-appleid-compat=1` by default, opt-out
`oneios-appleid-compat=0`; owner-approved default on 2026-12-07, host-tested only, not yet phone-booted).** Ported from
`brunostjohn/ios-on-switch-lmao` (`9f681c3358`, merged in `90764160f4`, `BSD-2-Clause-Patent`) into `tools/sapd/compat/`
and staged into the same NGPUADD2 addon under `addons/` (union-mounted at `/System/Library/Extensions/` by hosted 0031).
Each shim is injected automatically when its dylib is present in `/System/Library/Extensions/` unless disabled via
`boot-args-add=oneios-appleid-compat=0`:

Every hook checks the method's real type encoding before it replaces anything and refuses with
`Unexpected <hook> ABI` rather than hooking a method it does not understand (`oneios_matches_signature`, whose
decisions are the host-tested `oneios_type_matches_c` in `OneiOSCompatLogic.h`): `BOOL` accepts `B` and `c`,
`INT` accepts every integer width (`c C s S i I l L q Q`), an expected object accepts `@` and a block `@?`, and
everything else must match byte for byte. An iOS 27.2.1 (24B156) boot showed three shapes the earlier, narrower
check refused: `-[AMSURLSession dataTaskWithRequest:signpostID:completionHandler:]` declares its signpostID `I`
and its completion handler `@?`, `-[SSVFairPlaySAPSession signData:completionBlock:]` declares its block `@?`,
and `+[AMSPurchaseProtocolHandler reversePushSamplingPercentageForTask:]` carries three arguments (class,
selector, task). Fixed on 2026-12-10; the hooks are still not phone-proven on 24B156. Every hook of an activator
is tried whatever the others did (`oneios_try_hook`): a selector whose ABI a build does not have no longer keeps
the remaining hooks of the same activator from being installed, and the activator reports the first refusal. A refused hook is remembered for the life of the process (`oneios_refused_hooks`): the activator runs again on every dyld image add, and before 2026-12-12 it re-checked and re-logged the same refusal each time (4117 `Unexpected` lines in one 24A446 boot, 1578 of them from `AppStore`, for `reversePushSamplingPercentageForTask:`, whose 24A446 encoding `@24@0:8@16` returns an object where the table expects `d`).

- `/System/Library/Extensions/liboneios-appleid.dylib` (`tools/sapd/compat/OneiOSAppleID.mm`) -> `akd`, `accountsd`,
  `appstored`, `itunesstored`, `amsaccountsd`, and `AppStore` (colon-joined as
  `libhakios-mescal.dylib:/System/Library/Extensions/liboneios-appleid.dylib` when `sapd` is also active):
  - In `akd` and `accountsd`: interposes `SecItemAdd` / `SecItemUpdate` and hooks `ACDKeychain` /
    `ACDKeychainManager` to downgrade passcode-bound (`akpu` / `kSecAttrAccessControl`) writes to
    `kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly` (`cku`) and clear `requiresTouchID`. In `akd`, also hooks
    `-[AKAppleIDPushHelperService _publicAPSToken]` (ported from MIT `AppleAuthStoreCompat.mm`,
    `oneios_akd_aps_token_should_fast_nil_c`) to return `nil` immediately when `_apsConnection.publicToken` is `nil`
    instead of blocking `_apsTokenSemaphore` for 30 s per `APSTokenPopulate` (passing through unchanged whenever APNs
    yields a real token; host-tested, not yet phone-booted). Proof line in `ioslog.txt`:
    `OneiOSAppleID: AKAppleIDPushHelperService _publicAPSToken fast-nil`.
  - In `appstored`, `itunesstored`, `amsaccountsd`, and `AppStore`: hooks `ISAMSBagShim` (`arrayForKey:` and
    `_bagValueForKey:valueType:`) to return a frozen `AMSBagValue` with the 11 `absinthe-requests` rules from
    `tools/sapd/compat/AbsintheBag.h` whenever the key is missing or an `AMSFailingBagValue`.
  - For Music's sign-in in `accountsd` (every sign-in up to 0.1.129; see
    [Native App Store sign-in](#native-app-store-sign-in)): `POST https://auth.itunes.apple.com/auth/v1/native` is rewritten to
    `/auth/v1/native/fast` (no trailing slash) with the consumer Mac App Store `dt:1` user agent
    (`MacAppStore/3.0 TestFlight/4.4.0 (Macintosh; OS X 13.1; 22C65) AppleWebKit/8614.3.7.1.5 AMS/1 (dt:1)`) and the
    store machine's headers so the issued `mz_at0` / `X-Token` session aligns with `sapd`'s `SapPlatform::macos`
    SAP-200 (`dt:1`), while `Configurator/2.21` is preserved strictly for `volumeStoreDownloadProduct` / `buyProduct`
    purchases so iOS-only apps still purchase and download (host-tested; S24 Ultra phone boot pending). An earlier
    2026-12-26 attempt sent `/auth/v1/native/fast/` with a trailing slash and without `AMS/1 (dt:1)`, which Apple's
    front door dropped with empty 301/204/429/503 answers; rolling back to `Configurator/2.21` on `/auth/v1/native`
    signed in to App Store on SM-S928B (`24C69`) but minted an MDM `,34` session rejected by `musicstatus` /
    `subsEntitlements` (`apple-tk: false` / `3027`). Rollback: set `ONEIOS_STORE_AUTH_FAST=0` or
    `ONEIOS_STORE_AUTH_MODE=configurator` to restore `Configurator/2.21` on `/auth/v1/native`; `ONEIOS_STORE_UA`
    overrides the user agent string. Proof lines in sapd's log:
    `store sign-in: sent to /auth/v1/native/fast as MacAppStore(dt:1) (store machine 1, store GUID 1)`, then
    `store sign-in: HTTP 200` with `bytes` above 0, non-sensitive cookie counts (`ck=... exp=... mz_at0=...
    mz_at_ssl=...`), and `passwordToken` among the names. On the fast route an existing `X-Apple-I-MD-LU` is
    preserved and a missing one is filled from `oneios-anisetted`'s GSA identity (matching tiann/iauth MacFast);
    rollback Configurator/2.21 keeps the historical strip. Type-2 `X-Apple-AMD` / `X-Apple-AMD-M` headers are also
    ensured when absent on both sign-in endpoints (`oneios_store_request_needs_amd_headers_c`). `store-guid` rejects
    non-12-hex provider GUIDs and hooks `ICDeviceInfo deviceGUID` as either an instance or class method; `accountsd`
    disables HTTP/3 on both `+[NSURLSession sessionWithConfiguration:delegate:delegateQueue:]` and
    `+[NSURLSession sessionWithConfiguration:]`. Both the 5-argument (`signpostID:`) and 4-argument (`activity:`)
    `-[AMSURLSession createDataTaskWithRequest:...]` forms are hooked with a re-entrancy guard. Host tests cover the
    new helpers; S24 Ultra phone boot is still pending (`compat-v7` was built before this edit).
  - Genuine storefront JWT `apiToken` capture & `AMSMediaTokenService` fallback (adapted from
    `UniXNU/AppleAuthStore@b3d4005`, MIT; host-tested, pending S24 Ultra phone boot): `AMSURLSession` and
    `NSURLSession` responses from Apple `apiToken` endpoints (`sf-api-token-service.itunes.apple.com` and
    `*.apple.com/*apiToken*`) are inspected for genuine 3-segment base64url JWTs (`token` / `mediaToken` / `apiToken`,
    never fabricating fake tokens and purging any stale `redwood-media-token` in `AMSMediaTokenServiceStore`).
    `-[AMSMediaTokenService fetchMediaToken]` and `cachedMediaToken` fall back to the freshly captured genuine JWT
    (with a bounded <= 2 s off-thread wait only while an `apiToken` fetch is in flight) when native FairPlay/Mescal
    media-token minting fails (`-42184` / `3027`) in Store and Music clients (`AppStore`, `amsaccountsd`, `Music`,
    `itunescloudd`).
    Proof lines in `ioslog.txt`:
    `OneiOSAppleID: captured genuine storefront media JWT (... chars, src=...)` and
    `OneiOSAppleID: AMSMediaTokenService fetchMediaToken -> fallback to captured genuine storefront JWT`.
  - Apple's front door can drop a sign-in without looking at the account: an empty 200 or 204, a redirect, 403, 404, 429
    or 5xx, for which AppleMediaServices logs `Environment: (null)`. iOS then goes back to the choice of sign-in method
    without a message. Such an answer is followed by up to two more requests, each after 30 s, or 50 s for a 429
    (`oneios_store_signin_repeat_delay_c`); any other answer by none. `accountsd` makes its URL sessions without HTTP/3,
    as the clients that work do (`OneiOSStoreSignIn.mm`). Proof line: `store sign-in: sent again in 30 s`.
  - iOS signs in again for each store request that is answered with 401. When the store did not take the session, that was
    29 accepted sign-ins in 80 s (same phone and day), then HTTP 429. After four accepted sign-ins in
    120 s `accountsd` sends no more (`oneios_store_signin_allowed_c`). Identical `(appleId, credential)` bursts within
    30 s (`ONEIOS_STORE_SIGNIN_COALESCE_WINDOW`) and same-account verifications when the 4-per-120 s budget is full
    replay the most recent accepted `HTTP 200 status=0` result (`oneios_store_signin_can_replay_cache_ex_c`,
    invalidated on any `failureType` or 4xx/5xx error) instead of returning `NSURLErrorResourceUnavailable` (-1008),
    which previously caused `AMSAuthenticateTask` in App Store and Music to wipe the stored PET and show a password
    prompt. A fresh cached response carrying `passwordToken` is never overwritten by a token-less silent PET refresh
    (`~3475 B`, `clearToken` only; `oneios_store_signin_should_replace_cache_c`), and a token-less refresh is never
    replayed across a different credential when the budget is full (host-tested, not yet phone-booted). Proof lines in
    sapd's log: `store sign-in: coalesced duplicate within 30 s`,
    `store sign-in: replayed recent accepted session (budget full)`, or `store sign-in: not sent, 4 accepted in the
    last 120 s already` when no cached session applies.
  - What uses the session names the same client as the sign-in: purchases, `pd`, `entitlements` and `ts.itunes.apple.com`.
    When the sign-in was Configurator's and the purchase the Mac App Store's, `buyProduct` answered
    `MZCommerce.ASN.MissingPasswordToken` (2070) and `pd` 401 (same phone and day). An app's purchase also goes to
    `MZFinance.woa/wa/buyProduct`, as `ipatool` sends it, instead of `MZBuy.woa`. That the client was the cause is the
    likely reading, not proven: the log of that boot does not show whether the token was sent. With
    one client `pd` answers 200 and the purchase of a free app `status=0` (phone-booted, same phone and day).
    AppleMediaServices compresses a purchase before our hook sees it and, on 27.3, reads the answer in
    `-[AMSURLProtocolHandler decodeMutableData:task:completionHandler:]`; both are handled.
  - After such a purchase the shim asks for the download itself (`volumeStoreDownloadProduct`). On 27.3 the task is made
    after the hooked method returned, so it did not know which app was bought (`STDQ ... adamId=(null)` in iOS's log) and
    sent nothing; the hook now also takes the task from the creation handler. The download is host-tested, not
    phone-booted. Proof lines in sapd's log: `store purchase: sent to /WebObjects/MZFinance.woa/wa/buyProduct (token 1,
    account 1, cookies 1, store machine 1, GUID 1)`, then `store purchase: HTTP 200` with
    `status=0` and `store download: HTTP 200` with `songList` among the names. To reproduce the fault: sign in to the App Store, tap Get on a free
    app and give the password; the button keeps turning.
  - An app the account already has (the cloud button) is asked for at `buylite.itunes.apple.com/buy/v1/confirmBuy` on 27.3,
    as iOS's own client. The store answered each time with `MZCommerce.ASN.Redownload.BadPasswordToken`, and iOS showed
    "Sign-In Required" over and over (same phone and day). That request now becomes the same
    `volumeStoreDownloadProduct` as after a purchase, on the account's server (`itspod` in its cookies). Phone-booted
    (SM-S928B, iOS 27.3 `24C69`, 2026-12-26): TestFlight was downloaded and installed. iOS cannot open it: the app is
    encrypted by Apple and the iKernel loader refuses it (`cryptid=1`) unless the daemon decrypts the IPA first
    (`oneios-fairplayd`, above) or `fpdec` registered its pages. Proof lines in sapd's log: `store download: sent to`, then `store download: HTTP 200` with `songList`.
    To reproduce the fault: tap Get on a free app, give the password, then tap the cloud.
  - The answer with HTTP 200 was `MZFinance.AccountConversion`: the account had never been used in the store, and "Review" opens
    `buy.itunes.apple.com/.../convertWizard`. The Mac user agent went out on that request too, so Apple sent the Mac's
    page (`finance-app.itunes.apple.com/account/convert`, which iOS's bag leaves out of `commerce-ui-urls`) and the Mac's
    storefront (`,13`), and the App Store logged `Unhandled page url` and went back to Today. With iOS's own user agent
    the store answered `MZFinance.ConvertAccountLoginRequired` instead, as the sign-in had gone out as a Mac. So
    `convertWizard` goes out as the Mac again (`oneios_store_is_convert_wizard_c`), and only `signupWizard` keeps iOS's
    user agent. Apple's page needs the `iTunes` object of iOS's older account viewer (`StoreKitUIService`), and that
    viewer refused it with `Legacy web view not allowed`, for the same missing bag rule. `+[AMSOpenURL openStandardURL:]`
    now sends the page to that viewer through the App Store's own `action=account` link, and `-[AMSURLParser typeForURL:]`
    answers 1, the type the viewer accepts (`oneios_store_review_activate`). A `,13`
    storefront (and Configurator's `,34`) is turned back into iOS's own platform as `,32` already was: `,29` on an
    iPhone, `,30` on an iPad (`oneios_store_native_platform_c`, from `uname()`'s machine). With `,29` on the Tab S9's
    `iPad17,3`, the account's storefront swapped between `,29` and the iPad's `,30` about 100 times a minute, and each
    swap made the App Store drop its bag and reload (2027-01-01). The change of client and
    these two hooks are phone-booted (SM-S918B, iOS 27.3 `24C69`, 2026-12-31: the page opens). Next then failed with
    "We've run into a problem": the page signs each step with `-[SUScriptFairPlayContext signData:]`, which had no
    session, as the bag has no `account-flow-url-patterns` either. When iOS gives no signature, that method now returns
    sapd's, and `-[SUScriptFairPlayContext isOpen]` answers YES, as iOS otherwise keeps the object from the page
    (phone-booted the same day: Next goes on to the payment step). That step had empty rows for the billing name and
    address: its form, `convertAccountFieldsSrv`, was asked for as a Mac and came in the Mac's layout. It now keeps
    iOS's user agent (`oneios_store_is_review_form_c`; phone-booted the same day: the rows are there and the review
    completes). All of that was with a MacAppStore sign-in; the page now goes out as Configurator, like the App Store's
    sign-in (see [Native App Store sign-in](#native-app-store-sign-in)). Proof lines in iOS's log: `account page: opening the review page in the account viewer`,
    `account page: the account viewer may show the review page`, then `account page: signed a step for the page`. To
    reproduce the fault: sign in to the App Store with an account never used in the store, and tap Review.
  - In the same processes a purchase does not wait for a reverse push, which held each `buyProduct` back for 36 s
    (SM-S928B, iOS 27.3 `24C69`): `-[AMSURLRequestProperties reversePushType]` answers 1, which
    `-[AMSURLSession shouldEnableReversePushForTask:]` reads as "disabled by caller". The 0 it answered before means "not
    said". The `reversePushSamplingPercentageForTask:` hook is only installed where that method returns a number.
    Phone-booted on the same phone; proof line in iOS's log: `Reverse push disabled by caller`.
  - In the Store and Music processes (`appstored`, `itunesstored`, `AppStore`, `amsaccountsd`, `itunescloudd`, `Music`,
    `amsengagementd`, `storekitd`, and `accountsd`), `+[AMSDevice deviceGUID]`, `+[AMSDevice uniqueDeviceId]`, and
    `-[ICDeviceInfo deviceGUID]` answer the provider's store GUID, 12 hex digits as on a Mac, instead of this phone's
    identifier (`OneiOSStoreGuid.mm`, from sapd's `GET /identity`). Their sign-in and subsequent Store
    requests carry the same GUID (aligning both `X-Guid` headers and
    `?guid=` URL query parameters whenever UA or AMD alignment applies) and the matching `MacAppStore/3.0 ... AMS/1 (dt:1)` `User-Agent` across
    `AMSURLSession` and `NSURLSession` (`dataTaskWithRequest:*`, `uploadTaskWithRequest:*`, and
    `downloadTaskWithRequest:*`), reserving `Configurator/2.21` strictly for `volumeStoreDownloadProduct` and
    `buyProduct` purchases (or full rollback via `ONEIOS_STORE_AUTH_FAST=0` / `ONEIOS_STORE_AUTH_MODE=configurator`).
    Session UA alignment covers
    explicit Store/Music endpoints (`buy`, `pd`, `entitlements`, `ts`, `musicstatus`, `radio`, `downloaddispatch`,
    `mzstorekit`, `sync`, `se2`, and `play.itunes.apple.com`, including `pNN-` partitions) even on cookie-only
    sessions (`X-Dsid` or `Cookie: mz_at0-`/`mz_at_ssl-` when `X-Token` is absent), plus any other non-excluded
    `*.apple.com` request carrying store auth (`oneios_store_request_needs_session_ua_c`). The following always keep
    iOS's native `User-Agent`: `bag.itunes.apple.com`, `init.itunes.apple.com`, GSA, iCloud, AMP API
    `amp-api*.apple.com`, `buylite.itunes.apple.com` / `/buy/v1/confirmBuy` (so non-STDRDL iPhone-only purchases like
    Strava do not fail with "This app is not compatible with your Mac"), `client-api.itunes.apple.com` (StorePlatform
    Music lookups, which return HTTP 403 under `MacAppStore/3.0`), `buy.itunes.apple.com/commerce/...` (Apple Music
    `subscriptionStatus` and `cloudLibrary/enable`, which return HTTP 500/400 under `MacAppStore/3.0` and HTTP 200
    under native iOS UA carrying `dt:1` plus AMD headers and aligned GUID), `genius-*.itunes.apple.com` and
    `librarydaap.itunes.apple.com` (Cloud Library Match/DAAP sync, where rewriting `genius-download` to
    `MacAppStore/3.0` returned raw gzip without `Content-Encoding: gzip`, causing `medialibraryd`
    `ML3SetCloudIDImportOperation` to roll back and stall Library sync at 25%), `xp.apple.com`, logged-out catalog
    requests, and account wizards. `iTunesCloud` FairPlay SAP signing (`ICSAPSession` /
    `ICFPSAPContext`) is routed to loopback `sapd` alongside `SSVFairPlaySAPSession`
    (`oneios_appleid_activate_ic_signing`), `+[ICADIUtilities generateMachineDataForAccountID:returningMachineIDData:otpData:error:]`
    (with `ICMachineDataSession` / `ICStoreURLRequest` fallbacks in `OneiOSStoreMachine.mm`) and Type-2 `X-Apple-AMD` /
    `X-Apple-AMD-M` headers (without `X-Apple-AMD-RINFO`, matching stock iOS `AMSAnisette` type 2) from
    `oneios-anisetted` supply machine data when absent on `buy`, `musicstatus`, `entitlements`, `downloaddispatch`,
    `radio`, `play`, `sync`, `se2`, and `mzstorekit.itunes.apple.com` (`oneios_store_request_needs_amd_headers_c`),
    `-[ICDeviceInfo fairPlayDeviceType]` falls back to `1` (`dt:1`) when native `fairplayd.H2` returns `0`, `iTunesCloud`
    machine-data actions (`X-Apple-Action: SP|SM|RP` via `ICMachineDataActionHandler` and
    `ICMachineData{Provision,Sync,Erase}Operation` in `OneiOSStoreMachine.mm`) route through `oneios-anisetted`
    `/store?reprovision=1` instead of failing with `ICFairPlayError -43004`, and `AMSKeybag` + `SSAccount` kbsync/import
    fallbacks in `OneiOSFairPlayCompat.mm` cover all ObjC and Swift selectors
    (`keybagSyncDataWithAccountID:transactionType:error:`, `keybagSyncData:transactionType:outError:`,
    `keybagSyncDataWithAccountID:transactionType:errorForSwift:`, `importKeybagWithData:error:`,
    `importKeybagData:outError:`, and `-[SSAccount getKeybagSyncDataWithType:completionHandler:]`). Without a
    provisioned machine iOS's own answer stays. Proof lines:
    `OneiOSStoreGuid: the store GUID is the provisioned machine's`,
    `OneiOSAppleID: ICSAPSession signData ... -> sapd ...`,
    `OneiOSAppleID: hooked -[ICDeviceInfo fairPlayDeviceType] (int)`,
    `store machine (iTunesCloud): hooked +[ICADIUtilities generateMachineDataForAccountID:returningMachineIDData:otpData:error:]`,
    `OneiOSAppleID: aligned session host=... ua=... guid=... amd=... auth=... xtok=... dsid=... ck=...`,
    `OneiOSFairPlay: SSAccount kbsync fallback dsid=...`, and
    `store machine (iTunesCloud): action SP -> provider 200`.
    Phone-booted (SM-S928B, iOS 27.3 `24C69`, 2026-12-30): Strava `confirmBuy` reached native App Store authorization
    without "not compatible with your Mac"; Apple Music Home, New, Radio, Search, Cloud Library (`cloudEnabled=YES`),
    Playlists (`Favourite Songs`, `Internet Songs`, `Purchased Music`), and 354+ Favourite Songs loaded with zero
    `40300` / `ICFairPlayError` / HTTP 403 errors. FairPlay Streaming subscription playback (`subPlaybackDispatch`) and
    Radio `getTracks` still fail with `ICError -7500` / `MPCEnginePlayerError Code=20` / `CoreMediaErrorDomain -19152`
    in that boot: `fairplayd.H2` looked the FairPlay driver up as `AvpFairPlayDriver`, found no service (the native
    iKernel published only `com_apple_driver_FairPlayIOKit`) and exited before opening a user client, so the
    companion's fast-fail stub rejected every FairPlay XPC peer. `fairplay.rs` now publishes the `AvpFairPlayDriver`
    spelling too (host-tested, not yet phone-booted; see docs/userland.md's Apple Music section for the log lines).
  - Probes IOKit for OneiOS's kernel `0118` FairPlay bridge (`com_apple_driver_FairPlayIOKit` /
    `AvpFairPlayDriver`) **and** checks that at least one `com.apple.fairplayd*` LaunchDaemon plist is effectively
    enabled and registered with `launchd` (`bootstrap_look_up` probe in `oneios_fp_daemon_plists_effectively_present()`
    / `oneios_fp_daemon_effectively_available_c` / `oneios_appleid_should_bypass_fairplay_agent_with_daemons_c`): only
    when both the bridge and an active daemon service are present are
    `-[AMSUserAgent _sharedComponentFairPlayDeviceType]` and `-[SSDevice _fairPlayDeviceTypeString]` kept native and
    the dead-XPC guard kept off. On native iKernel (`fairplay.rs` publishes `com_apple_driver_FairPlayIOKit` and
    `AvpFairPlayDriver`, and launchd policy `p1-2-v35` keeps `com.apple.fairplayd.H2` on demand), both FairPlay device-type hooks return `"dt:1"` (aligning
    `AMSUserAgent` and `SSDevice` across Store daemons and `accountsd` with `SapPlatform::macos` SAP-200; host-tested,
    pending S24 Ultra phone boot) and the dead-XPC guard arms automatically (override with
    `ONEIOS_APPLEID_BYPASS_FAIRPLAY=1|0` and `ONEIOS_FP_DEAD_XPC=1|0`). Phone-booted (SM-S928B, iOS 27.3 `24C69`,
    2026-12-30):
    `OneiOSAppleID: FairPlay dead-XPC guard armed` in `appstored` and `itunescloudd`,
    `OneiOSAppleID: aligned session host=musicstatus.itunes.apple.com ua=1 guid=0 amd=1 auth=1`, and zero
    `AMSErrorDomain Code=505` errors.
- `/System/Library/Extensions/liboneios-activation.dylib` (`tools/sapd/compat/OneiOSActivation.mm`) ->
  `mobileactivationd`: interposes `MGCopyAnswer` strictly inside `mobileactivationd` to answer dev-fuse values
  (`CertificateProductionStatus=0`, `EffectiveProductionStatusAp=0`, `CertificateSecurityMode=1`,
  `EffectiveSecurityModeSEP=1`) and hooks `-[DeviceType should_hactivate]` -> `YES` (leaving
  `-[MobileActivationDaemon getActivationStateWithCompletionBlock:]` untouched). Automatically paired with
  `identity-production-fuses=auto` (default, docs/userland.md section 4c): `xnuhost` enables production fuses in
  the device tree **only** when all four safety gates hold — `addons/liboneios-activation.dylib` is non-empty in
  the loaded `gpuaddon`, the kernel carries hosted 0124's `oneios-appleid-compat` injection, and neither
  `sheng-gpu-addon=0` nor `oneios-appleid-compat=0` is set in boot-args — otherwise staying dev-fused (`0`) so
  `Setup.app` can never loop on `"Unable to Activate"` (issue #109; `identity-production-fuses=0` forces dev fuses,
  `=1` forces production fuses with a warning if any gate is unmet; proof in `xnuhost.log`:
  `identity: production-fuses=<auto|0|1> -> <0|1> (<reason>)`).
- `/System/Library/Extensions/liboneios-location.dylib` (`tools/sapd/compat/OneiOSLocation.mm`) -> `locationd`:
  hooks `-[CLMescalSigner initInSilo:]` -> `nil` so `locationd` takes its own SAP-init failure path instead of
  blocking its silo on `fairplayd`.

### Reading sapd's output

sapd's lines go through one `log()` sink (`tools/sapd/src/service.rs`). `oneios-init` sends a service's
stdout/stderr to a per-service file (`/private/var/oneios/log/sapd.log`), which no `oneios-tool phone`
command reads — which is why the 2026-12-05 boot showed sapd only as a CPU line and never its own log. On the
phone sapd now **also mirrors each line to the kernel console** (`/dev/console`), so it surfaces in
`oneios-tool phone log` / `xnuhost.log` as a `guest …` line (the same serial path the guest's own kernel
output takes). It is best-effort — a missing or unwritable console never blocks a sign — and the host build
logs to stderr alone. So `sapd: listening on 127.0.0.1:8099`, `sapd: signer ready` and `sign(N bytes) -> …`
are all readable with `oneios-tool phone log --save FILE` without pulling the Data store. The hook's own
`hakios: mescal: … -> sapd` lines come from inside the Apple daemons and reach iOS's os_log, so they show in
`oneios-tool phone pull-log` (ioslog.txt).

The inject library is **hakios's own code** (`components/apple-id/src/inject_mescal.m`,
`inject_store.c`; MIT for hakios's own work — docs/references.md), fetched from a pinned hakios commit and
built here; it does not embed Apple code (it hooks Apple's ObjC classes at runtime) so it is not
committed — it is built from hakios's pinned sources, credited in docs/references.md, and the exact
pinned commit is the guest builder's `HAKIOS_INJECT_COMMIT` / `--hakios-inject-commit` setting.

## Host tests

For an offline startup benchmark with the verified assets already in `out/sapd`, run from
`tools/sapd` in a fresh process:

```sh
cargo test --release --lib bench_offline_initialize -- --ignored --nocapture
```

The benchmark includes cache verification, machine setup, initialization and teardown. It reports
process CPU, peak RSS and voluntary switches on Linux. Seven paired runs on 2026-12-12 (PR #274) gave median
peak RSS of 60,400 KiB before and 56,684 KiB after. On the phone, check `oneios-top` and `sapd: signer ready`
with a completed signature.

`scripts/sapd/host-test.sh` runs on the build host:
1. `cargo test` in `tools/sapd` — config/protocol validation, the cpio + XAR readers, the Mach-O loader
   and its dyld rebase/bind decode (the host test cross-checks the decoded lists against the pinned
   Apple files; the port's lists matched go-macho's exactly), and the HTTP surface.
2. the four pinned Apple files fetched and SHA-256 verified (network, cached).
3. the **full engine against Apple's real servers**: signer build (cert from `s.mzstatic.com`, setup
   exchange to `fpinit.itunes.apple.com`) and a real `/sign` — a 501-byte `X-Apple-ActionSignature`.
4. the HTTP surface over the loopback (`POST /sign` 200, `GET /healthz` ok).

The migrated Rust guest build was also host-verified on 2026-12-04: the complete three-lane kit produced a
signed Mach-O arm64 `sapd-ios` with the expected three entitlements and both signed arm64e injection dylibs.
The direct Cargo fallback (no `SAPD_UNICORN_LIB`) passed the same 20 unit tests. **Not covered here:** a phone
boot (the Mac drives the phone).

### What a staged boot on the phone must show

Before a boot, `oneios-tool image patches --stage /data/local/tmp/oneios` says what is staged: `sapd-service`
(the add-on's `oneios/services.d/sapd.conf`, `oneios/enabled/sapd`, `oneios/bin/oneios-init` and
`oneios/sapd/sapd-ios`), `sapd-mescal` (`addons/libhakios-mescal.dylib` and `addons/libhakios-store.dylib`),
`sapd-assets` (the four Apple files under the add-on's `sapd-home` path; `unknown` while the service itself is
absent) and `conf` (a `oneios-sapd-inject=0` or `oneios-service-addon=0` kill-switch in `config/xnuhost.conf`).

From `phone log --save FILE` (xnuhost.log; the `guest …` lines) and `phone pull-log` (iOS os_log) once the
kit is staged — on the addon path via the `--addon` step, or in a seed via `--patch-sapd`:

```
OneiOS sapd-inject: appstored gets the Mescal hook via DYLD_INSERT_LIBRARIES   xnuhost.log, patch 0124, per gated daemon exec
guest … sapd: listening on 127.0.0.1:8099   xnuhost.log, right after boot (the /dev/console mirror)
guest … sapd: signer ready                   once Wi-Fi is up and the SAP setup handshake has finished
guest … sign(N bytes) -> signature N bytes   one line per signature asked for
hakios: mescal: … -> sapd …                  ioslog.txt (pull-log): the inject hook delegating a sign to sapd
```

The `OneiOS sapd-inject:` lines prove the kernel added the insert; the `hakios:` lines prove dyld actually
loaded the hook into the daemon. If the inject lines appear for the daemons but no `hakios:` line follows,
dyld pruned `DYLD_INSERT_LIBRARIES` for the platform binary despite `get-task-allow` — the next step is a
wider AMFI dyld-policy relaxation for the gated set (see `kernel/patches/oneios-hosted/README.md`, 0124).

**Phone boots 2026-12-06 (S24 Ultra, iOS 27.2.1 `24B156`, kernel with 0121 + 0124 + `OB_CH_OSLOG`, merged
addon).** Verified live on the phone:
- `oneios-service-addon` mounted `services.d`, `enabled`, `bin`, and `sapd` (`stage 5, status 0`), `sapd.conf`
  runs with `bootstrap=1` (so `sapd-ios` inherits `TASK_BOOTSTRAP_PORT` for DNS), and `Signer::new()` fetches
  Apple's setup certificate before initializing Unicorn (so offline retries cost < 1 ms / 0% CPU).
- `liboneios-fairplay.dylib` stayed resident in `fairplayd.H2`, serving `com.apple.fairplayd`,
  `com.apple.fairplayd.versioned`, and fast-failing `com.apple.fairplayd.xpc`.
- `build_sapd.rs` patches hakios's `inject_mescal.m` to:
  1. Mirror `say()` to `os_log` and cache `/dev/console` `EPERM`/`EACCES` (eliminating sandbox violation spam in
     `Weather`, `AppStore`, and `Music`).
  2. Route Mescal requests over a dedicated ephemeral loopback `NSURLSession` (empty proxy dict, no shared pool
     contention) and make `+[AMSMescal signaturePromiseFromData:type:bag:]` and `-[AMSMescalSession signData:bag:]`
     truly asynchronous via `AMSMutablePromise` (0 ms caller-thread blocking, eliminating the `Weather` app's
     `runningboardd` `0x2182BAD2` watchdog kills during `sapd` warm-up and the 3x 60 s fallback cascade into
     `signData:bag:` -> `AMSMescalFairPlay signData:error:`).
  3. Keep synchronous hooks (`signData:bag:error:`, `AMSMescalFairPlay signData:error:`) on
     `pthread_mutex_t` + `pthread_cond_timedwait` (no Mach trap 38, denied by `Autobox`) with a bounded 20 s
     timeout and direct error return instead of falling back to broken in-process FairPlay SAP crypto.
  4. Hook lazy-loaded `AppleMediaServices` (`MESCAL_LATE_ARM`: from objc's load-image callback, since dyld's comes
     before the classes are registered and left `accountsd` "watching nothing") and fix ARC ownership/parameter typing on
     `-[AMSMescalFairPlay initWithMescalType:logKey:error:]` (`NSInteger` + `ns_consumed` / `ns_returns_retained`).
- `tools/sapd/src/service.rs` builds `Signer::new()` outside the state mutex (coalescing concurrent `/sign`
  callers onto a `Condvar` while keeping `/healthz` and `/readyz` non-blocking, returning `503 Service
  Unavailable` instead of running duplicate back-to-back `Signer::new()` calls when warming or offline). On iOS,
  background warm-up now waits for `/var/run/mDNSResponder` (`wait_for_dns_ready()`, up to 45 s) before the first
  certificate fetch, eliminating the 60 s `dnssd_clientstub` timeout observed in boot 13 before `mDNSResponder` bound
  its socket.
- **Live results (2026-12-06 boots 8–13):** `sapd: listening on 127.0.0.1:8099`, `sapd: signer ready`,
  consecutive `sign(N bytes) -> signature 501 bytes` responses, `com.apple.weatherkit.authservice` HTTP 200
  from `https://weatherkit.apple.com/v3/token`, `WeatherWidget` forecasts, **App Store** Today/catalog with
  zero crashes, and **Music** catalog browsing all confirmed live. In boot 12 (`out/boot12-music-xnuhost.log`),
  async `inject_mescal.m` delivered `signaturePromiseFromData 20 bytes -> sapd 501 bytes, finished promise (async)`,
  and Apple's real `fairplayd.H2` opened `com_apple_driver_FairPlayIOKitUserClient` for the first time — exposing
  two concrete bugs fixed and verified live in boot 13 (`out/boot13-latest-xnuhost.log`, `out/boot13-camera-ioslog.log`):
  1. `fairplayd.H2` called selectors 22 and 23 with `(in=0 out=4)` and hit `0xe00002db` (`kIOReturnNoSpace`) because
     `OneiOSFairPlay.cpp` demanded `out >= 104` / `out >= 24`, while `fairplaydeviceidentityd` flooded selector 40
     `(in=32 out=32)` (~35x `0xe00002c7`). `OneiOSFairPlay.cpp` now answers 4-byte wire queries on selectors 22/23
     alongside the full 104/24-byte structs (verified `0x0` in boot 13), and raises `kMaxSelector` to 48 to deduplicate
     selector 40 logs. Selector 21 (`in=552`) and selector 40 (`in=32`) were honestly refused (`0xe00002c7`) until
     2026-12-10; since then (owner) nothing is refused by design: a selector-21 frame that is not OneiOS's
     `[mode][scope]` shape is answered in place like selector 100's frame (the software identity in the payload,
     the consumed length and a success status in the tail words), and every selector this build does not implement
     is answered with the 4-byte OneiOS version/status word and no key material. A bounded number of lines per boot
     says what was answered: `oneios-fairplay: selector 21 answered as the multiplexed frame (len=<n> in[0]=<b0>
     in[1]=<b1> head=<w0> <w1>)` (kernel/patches/oneios-hosted/fairplay/README.md). The honest boundary is unchanged:
     no content key, no SEP, no decryption.
  2. When real `fairplayd.H2` returned from `main()` (~2–5 s after startup), dyld's `libSystemHelpers->exit()` bypassed
     `__DATA,__interpose` on `exit`/`_exit` and caused a 10.5 s respawn loop that left `com.apple.fairplayd.versioned`
     unserviced and stalled Apple Music's Radio tab. `fairplay_serve.c` now arms `atexit()` + `__attribute__((destructor))`
     plus receive-right validation and invalid-port exit in `serve_one_port()`, verified live in boot 13 (`destructor(0)`
     caught `fairplayd.H2`'s exit at 4,993 ms and cleanly served `com.apple.fairplayd*` with zero respawn loop).

Before Wi-Fi connects sapd retries warm-up up to 90 times (3 s interval) without spinning up Unicorn until the
certificate fetch succeeds. After a successful warm-up, requests reuse the same signer held by the listener,
handling concurrent client connections on per-connection worker threads. The listener binds before starting the
warm-up so a failed bind does not start a setup exchange. The App Store open on Today with its stories and
Weather showing a forecast are the acceptance proxies.

## References

- `ipatool` v2.7.0 `internal/sap` (MIT) — the protocol state machine this crate ports; `tools/sapd` is a
  clean Rust re-implementation, not a copy.
- `oosexgang/hakios-xnu-kernel` (MIT for its own work) tools/sapd + components/apple-id inject — the
  reference integration (the STOREFRONT wiring) this OneiOS feature is mapped from; `inject_mescal.m` /
  `inject_store.c` are fetched and built from it. docs/references.md.
- `unicorn-engine` 2.1.4 (GPL-2.0 for its own code) — the emulator; built as a static lib, never
  redistributed here (out/ is git-ignored).
- Apple's OS X 10.9 update package — the source of the four pinned files (Apple's code; fetched, never
  committed).

## Not one-boot probe

This is a real service (a signer + a boot job + a local image stage), not a probe. The only "probe"
surface is a cheap lasting `sign(N bytes) -> …` log line that a staged boot needs to prove the chain.
