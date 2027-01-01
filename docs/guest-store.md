# App Store, account and FairPlay diagnostics

<a id="app-store-and-fairplay-records"></a>

[Userland](userland.md) · [SAPD](sapd.md) · [Native launchd policy](guest-services.md#native-iphone-storefront-jobs)

Check the engine, OS build, runtime and kit before comparing results. A catalog can
load before account sign-in. Authentication, iCloud enrollment, purchases, app
launch, library sync and protected playback each need their own evidence. Keep
account logs, identifiers, Apple materials and private credentials out of Git,
public reports and releases.

<a id="4d-reading-an-apple-id-failure-oneios-tool-ioslog-appleid-ikernel-appleid-2026-12-19"></a>

## Read an Apple Account failure

Use the iOS unified log and `xnuhost.log` from **one** session. A tracker summary
alone can miss the account error, as in [#373](https://github.com/akshaynexus/OneiOS/issues/373)
on S24 Ultra runtime 0.1.93. Work from local text copies.

1. Identify process exits and service lookup failures.

   ```sh
   oneios-tool log summary xnuhost.log
   oneios-tool ioslog appleid ioslog.txt xnuhost.log
   ```

   [Native diagnostics](../runtime/ikernel/src/appleid.rs) emit `ikernel: appleid:`
   once per missing IOKit match per process and for each account daemon exit.
   The combined report includes AuthKit, Anisette, ADI and AMS codes. Use `--json`
   for structured output.

2. Find the **first** failed stage below. Compare the time and process to later
   retries. For a hosted boot, `oneios-tool corefp boot ioslog.txt` summarizes
   fairplayd launches, missing services, lockdownd/accountsd hangs and AMS errors.
   Run it separately on `xnuhost.log` for bridge records.
3. Check private `/private/var/tmp/oneios-sapd.log` when iOS redacts the response
   or loses the end of a session. `note: iCloud token exchange:` and
   `note: store sign-in:` retain HTTP status, size, key names, approved reason
   codes and nested errors. Keep these logs private too.

| Symptom | Check next |
| --- | --- |
| `ikernel: sapd: off` or no `org.oneios.sapd` | [Kit selection and opt-outs](sapd.md#native-ikernel). A mounted service, ready signer, successful signature and loaded catalog are distinct results. |
| Error 3 or XPC 4099 | [Stock listeners and triggers](guest-services.md#how-to-interpret-earlier-service-errors). Preserve custom jobs and explicit disables. |
| `Failed to add Mescal headers`, AMS 12 | Client selection, including `Accounts.framework/accountsd` without `Support/` on 24C69. Runtime 0.1.120 missed that path. A Wi-Fi lease alone proves no signer request. |
| `Skipping GUID … bag was not provided`, AMS 2, 7 or 205 | Check whether the bag request finished, network availability and the account's storefront. The warning can precede the response. |
| HTTP 200 on provisioning start, then −43004 | The local provisioning end failed. Look for the full chain `AKAuthenticationError` −7018, `AKAnisetteError` −8004, `AKUnderlyingADIErrors` −43004. The failing internal check remains unknown. |
| `ACMContextCreate` −5 or reference-key −26276 | A separate keychain failure. A software identity cannot demonstrate Secure Enclave support. |
| HTTP 409 after two-factor verification | Read the reason. Terms, account restrictions and unsupported device responses need different handling. Leave terms and recovery decisions to the user. |
| Music loads but audio stalls | Compare [subscription, library and playback evidence](guest-services.md#apple-music-subscription-lookup-on-the-s24-ultra). A 403 on a recommendation is insufficient to identify a license failure. |

<a id="4a-app-store-and-fairplay-the-fairplayiokit-bridge---patch-fairplay"></a>

## FairPlay service boundaries

The hosted collection excludes Apple's FairPlayIOKit kext. Hosted 0118 publishes
a [software IOKit service](../kernel/patches/oneios-hosted/fairplay/README.md).
[Native iKernel](../runtime/ikernel/src/iokit/fairplay.rs) has separate dispatch.
Both publish `com_apple_driver_FairPlayIOKit` and `AvpFairPlayDriver` for matching
clients. `oneios-fairplay=0` turns off the software service. A self-signed response
does not establish Apple attestation, entitlement, purchase approval or protected
playback. Apple's servers determine authorization.

The hosted [implementation](../kernel/patches/oneios-hosted/fairplay/OneiOSFairPlay.cpp)
has a startup self-test covering the RFC 4231 vector, determinism, identity
verification, tamper rejection and all 20 hardware kinds. A failure prevents startup.
`com_apple_driver_FairPlayIOKitUserClient`, `AvpFairPlayUserClient` and
`com_apple_driver_TestIOKitUserClient` share the software interface. Distinguish
observed frame lengths from OneiOS's provisional interpretation of their purpose.

| Selector | Diagnostic interpretation |
| --- | --- |
| 0–5 | Open handshake on the ordinary user client |
| 7, 8 | OneiOS-specific keyseed and local identity verification. These assignments remain provisional. |
| 21 | Scoped identity (`OFS1`) or in-place work request. The original analysis identified a 552-byte frame. |
| 22 | Four-byte status query or 104-byte self-signed `OFP1` identity |
| 23 | `OHW1` hardware information, 24 bytes and kind 1–20. The kind allocation belongs to OneiOS. |
| 26 | 16-byte control frame with a OneiOS device-type word |
| 100 | 144-byte provisioning frame in the hosted implementation. Confirm the actual caller and result in the same log. |
| Native 40 | 32-byte device-identity exchange from fairplaydeviceidentityd. Separate from hosted selector numbers. |

Shape and size errors can yield `kIOReturnBadArgument` or `kIOReturnNoSpace`.
`0xe00002bd` would prompt some wrappers to reopen. Older logs show `0xe00002c7`
for unhandled requests. Current hosted dispatch can consult a user-space handler
and return a software status word on fallback. Neither a zero result nor the status
word establishes a working client operation. Compare the
[original ABI observations](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/guest-store.md#L47-L108) with the current implementation.

### Hosted 24B156 evidence

| S24 Ultra session | Observation and limit |
| --- | --- |
| Before 0118 | 22 H2 PIDs in about seven guest minutes, peaking at 17–18% CPU. Removing H2 from the hardware group let the stock job run. A missing `Disabled` key and 0 of 120 changes by 0092 were compatible with normal launch. |
| 2026-12-04 | The bridge started with a fallback root. The pulled iOS log showed 132 H2 starts followed by exit 0, usually 0.2–1 s after successful class-12 container lookup, once 10.8 s. No selector line from H2. The host log alone missed these starts. |
| Same boot | No `oneios-init` in the old seed. appstored, itunesstored, amsaccountsd, accountsd, fairplaydeviceidentityd and App Store ran. Neither sapd nor storekitd appeared. The local account had no storefront. |
| 2026-12-05, kernel `29a98642a4d0` | Four service mounts and `sapd-ios` appeared. The bridge used the existing Data identity. H2 still exited. JetEngine canceled prewarm after about 200 ms. jetpackassetd opened its valid SQLite cache about 105 s later. A separate HTTPS 200 did not establish catalog completion. |

The signer now shares successful warm-up state with the listener. See the
[original hosted log analysis](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/guest-store.md#L110-L169) and the later
[native H2 policy](guest-services.md#how-to-interpret-earlier-service-errors). The
v26 native decision to omit H2 was superseded by v35 on-demand listeners.

<a id="4b-the-storefront-signing-kit-sapd---patch-sapd"></a>

## Storefront service selection

[Native setup](sapd.md#native-ikernel) creates read-only session mounts and a copy
of launchd's cache. Automatic selection respects explicit disables and validates the
source against the selected build. Matching runtime components can update the
compatibility libraries while the selected kit retains its local assets.
Check `ikernel: sapd: sapd-native: ready`, the actual client and request results.
For a revision check compare the staged session library hash to the matching
runtime add-on. Teardown removes the mounts.

[Hosted setup](sapd.md#hosted-xnu) uses oneios-init. Hosted 0121 can supply
`oneios/services.d`, `enabled`, service binaries and manager through a boot add-on
on an older store. A new seed is a separate operation. See
[image add-ons and local kits](image-format.md#boot-add-ons-and-local-kits) before
changing any hosted files. Keep the previous manifest, add-on, owner trust and
matching runtime for rollback.

| Component | Scope |
| --- | --- |
| SAPD | Local action signatures at `127.0.0.1:8099`. Rust port of ipatool v2.7.0 with HakiOS Mescal integration. The 501-byte host signature in the [initial record](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/guest-store.md#L171-L199) established signer output only. |
| Anisette | Local account provider at `127.0.0.1:6969`. Diagnose reachability and timing independently of action signatures. |
| Offline install service | Separate loopback service at `127.0.0.1:6968`. State under `/private/var/oneios/fairplay` and private log at `/private/var/tmp/oneios-fairplayd.log`. Host and cross-build evidence alone does not verify an app launch or streaming support. |

The Android Apple Music `libCoreFP.so` examined in the older kit was an ARM64 ELF
with 31 bionic imports and `JNI_OnLoad`. iOS dyld loads Mach-O. Keep the native
library format, local signer assets and kernel service separate when diagnosing
a load failure.

<a id="4c-the-device-identity-identity--oneios-tool-phone-identity-2026-12-05"></a>

## Hosted device identity

Session fields live in `config/xnuhost.conf` outside the image. Inspect the masked
profile with `oneios-tool phone identity show`. Keep identifiers private. The
[profile command](../tools/oneios-tool/crates/oneios-phone/src/identity.rs) masks all
but the last four characters by default. Editing requires a stopped session.
Retain a private copy of existing choices before changing them.

[Shared validation](../runtime/switches/src/identity.rs) applies to the CLI and
xnuhost. Text fields in the tree are NUL-padded to 32 bytes. ARM XNU reads
the serial as a C string. The older Mac layout truncated `ONEIOS16A56` to `A56`.

| Session field | Valid value | Guest property |
| --- | --- | --- |
| `identity-serial` | 8–20 uppercase ASCII letters or digits | Root `serial-number`, published as `IOPlatformSerialNumber` |
| `identity-mlb` | 12–20 uppercase ASCII letters or digits | Root `mlb-serial-number` |
| `identity-model` | 6–15 characters, starts with M, uppercase letters and digits, ends in the only `/A` | Root `model-number`, including region |
| `identity-imei` | 15 digits, Luhn valid | `/baseband device-imei` only. The node carries no driver match. Whether MobileGestalt also requires CommCenter remains open. |
| `identity-ecid` | Nonzero hexadecimal u64, optional `0x` | `/chosen unique-chip-id`. The store's saved value remains intact. Guest MAC addresses follow the effective value. |
| `identity-udid-version` | `2` or off | `/product udid-version`. Version 2 formats chip and ECID as eight and sixteen hexadecimal digits separated by a hyphen. |

Generated serial, MLB and model values are synthetic. `phone identity clear` removes
the six managed overrides together. Restore individual prior settings if others must
survive. A tree change can [invalidate the cache once](guest-platform.md#stale-or-missing-cache).
Changing the profile does not require restaging an image.

`identity-production-fuses` is a **separate** [runtime setting](../runtime/xnuhost/src/config.rs).
Keep the default `auto`. It requires add-on mounts and Apple ID compatibility enabled,
kernel support for 0124 and a nonempty activation library in the loaded add-on.
Otherwise it keeps the development profile. Inspect `identity: production-fuses=`
for the decision. Forcing the setting without its dependencies caused **Unable to
Activate** on S25 Ultra ([#109](https://github.com/akshaynexus/OneiOS/issues/109)).
Explicit 0 selects development metadata and 1 forces production metadata with a
warning if prerequisites are missing. [Loader tests](../runtime/loader/src/machine.rs)
cover the five `/chosen` keys, region and public regulatory code. These are guest
properties, independent of physical fuses.

### Provisioning failures on 24B156

The [December 4–10 records](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/guest-store.md#L201-L321) separate client state from server responses.

- On December 4, Store and Weather waited for authentication. adid reported 275
  missing-file sequences (A6/A7, A4 −45052), akd recorded 170 routing errors
  (−45059) and started 85 attempts, up to 13/min. All 56 HTTP 200 starts ended
  in −43004. Another 29 starts returned 503. Stop repeated attempts when throttled.
- The same log contained 51 missing system-container paths across 26 IDs. adid
  reported A14/2 and akd had no usable SQLite temporary directory. A later S24
  Ultra boot logged syscall 381 errno 45 and 170 errno 34, each at count 64.
  ENOTSUP lacks a policy or selector. ERANGE can mean a short buffer. Neither
  proves a denied entitlement. Hosted 0034's `oneios-errno:` lines can distinguish
  `__mac_syscall` from `csops_audittoken` in diagnostic captures.
- S25 Ultra SM-S938B v0.1.72 on December 10 had the container fix enabled and
  no `Unexpected ABI`. Provisioning still ended −43004. The pulled log showed
  H2, fairplaydeviceidentityd and lskdd opening the bridge, **no adid open** and
  no selector 100. H2 exited in 257 ms after selector 21 returned `0xe00002c7`.
  The observed `0xe00002d8` belonged to the stock coredump path. Anisette −8007
  and A5/A9/A25/A28/A30/A33 remained unexplained.

<a id="4e-the-on-device-anisette-provider-and-the-injected-compat-guards-toolssapdcompat-2026-12-25"></a>

## Provider timing and safeguards

[Native process selection](../runtime/ikernel/src/proc.rs) checks named system
programs and eligible system Mach-O dependencies. It excludes third-party apps
and critical boot, media and radio programs from automatic dependency matching.
Framework-specific methods activate when the classes load. A mismatched ABI is
logged once and skipped. Other compatible methods remain available.

[Issue #639](https://github.com/akshaynexus/OneiOS/issues/639) involved a Galaxy S25
SM-S931U on native 24C69. Wi-Fi leased at about 12 s. Settings and App Store
requested the library at 32 and 83 s. The [0.1.123 client](https://github.com/akshaynexus/OneiOS/blob/v0.1.123/tools/sapd/compat/OneiOSAppleID.mm#L3153-L3200)
treated durations as absolute deadlines and could return before opening a socket
after 20 s uptime. The 0.1.123 kit and 0.1.123/0.1.124 runtime add-ons shared that
library. The report contained neither a provider response nor an account error chain.

[The transport](../tools/sapd/compat/OneiOSLoopback.h) now starts each deadline from
the monotonic clock. Connect, send, receive and any permitted retry share the budget.

| Request | Total budget | Connect budget | Maximum body |
| --- | ---: | ---: | ---: |
| Account or Store, main thread | 250 ms | 80 ms | 64 KiB |
| Account or Store, background | 12 s | 1 s | 64 KiB |
| Identity | 250 ms | 100 ms | 1 KiB |
| Background NAC | 20 s | 250 ms | 16 KiB |
| Queued diagnostic note | 2 s | 250 ms | 256 bytes |

- Default endpoints require HTTP loopback with an explicit port. An explicit remote
  exception cannot run on the main thread. Local HTTP/1.1 uses socket timeouts
  because akd can deny `SYS_poll` (230). Account and Store failures back off
  independently for 2–16 s.
- Only a background provider GET may retry a transient connect failure once.
  The [provider's outbound budget](https://github.com/akshaynexus/OneiOS/commit/e05f52fb5)
  separately counts failed connects toward four attempts in four seconds and skips
  attempted addresses before fallback.
- AuthKit reset or erase on server response 433 has a 15 s cooldown. The Store
  tracks account (type 1) and device (type 2) state separately, including per-type
  erase limits. Request transport and a completed server verdict are distinct.
- The [web callback](https://github.com/UniXNU/AppleAuthStore/pull/10) preserves both
  `BOOL` and `NSError *` on the original queue. An absent completion stays absent.
  Eligibility is restricted to HTTPS port 443 at `icloud.com`, `icloud.com.cn`
  and their subdomains. A cached pair expires after 30 s or a failed lookup.
  The callback performs no network I/O and stores no one-time tokens.
- The FairPlay service guard checks IOResources first. An unreachable registry
  is indeterminate. Only confirmed absence plus absent or disabled jobs supports
  fast failure. The guard reads XML or `bplist00` overrides. `ONEIOS_FP_DEAD_XPC`
  overrides automatic handling. A transient miss retains the 15 s exit fallback.

The deadline fix has host clock and loopback coverage, a checked arm64e build
and a staging check. Device confirmation remains open. See the
[provider and callback record](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/guest-store.md#L353-L441) for the original observations.

### S24 Ultra account evidence on native 24C69

These [SM-S928B sessions](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/guest-store.md#L442-L516) reached different stages.

| Stage | Result |
| --- | --- |
| December 26 sign-in | Password and second factor accepted. An earlier identity mismatch could surface −22410 or 433. Authentication alone did not establish iCloud enrollment. |
| iCloud exchange | HTTP 400 twice with NAC initialization −42184. A later 676-byte request produced 1,205 bytes and HTTP 409. An arm64 result of 1,077 bytes and a later handshake correction both retained 409. A serial mismatch was a hypothesis, not a demonstrated cause. |
| Terms | `MOBILEME_TERMS_OF_SERVICE_UPDATE` returned 409. A separate AuthKit session received two 401s on the page. A later run displayed the terms and the user accepted them. |
| After acceptance | `ICLOUD_UNSUPPORTED_DEVICE` persisted. The account had only used iCloud.com. Whether prior enrollment on Apple hardware changes this result was untested. |
| December 29 | A stale profile triggered 433. Recovery and auth-mode lookup completed, then `OneiOSSignIn: GSA srp: ec=-20209` and Settings reported **Apple Account Locked**. Treat this as an account verdict. |

<a id="4f-the-ios-27-clean-sign-in--sign-out-hooks-toolssapdcompatoneiossignincompatmm-2026-12-25"></a>

## Compatibility rollback and validation

`oneios-appleid-compat=0` disables the Apple ID integration. For narrower rollback,
`ONEIOS_APPLEID_SIGNIN_COMPAT=0` turns off sign-in compatibility including the web
callback. Preserve prior settings and use the [SAPD rollback guidance](sapd.md#native-ikernel)
for service mounts.

- A missing APNs registration once delayed IDS for about 180 s. The compatibility
  timeout is capped at 5 s. Sign-out may still encounter absent data-class services
  or `ACErrorDeniedByPlugin` (accounts code 17). A guest UI change cannot establish
  server-side removal or activation.
- Keep default CoreCDP enrollment. Skipping repair can leave CKKS in `waitfortrust`.
  Trusted-device passcode and recovery-key prompts remain user decisions.
- [Additional retry limits](../tools/sapd/compat/OneiOSSignInRetry.h) are off by
  default. Earlier pacing stalled sign-in on device. When enabled, erase and sync
  share six calls with successful repeats delayed 1, 2, 4, 8 and 16 s. Errors return
  immediately. Later calls can return `EAGAIN` for 60 s. Explicitly silent renewals
  have a six-per-minute cap. Interactive, forced and ambiguous requests keep their path.
  No result or credential is cached.
- Host tests cover process selection, policy, timing and callback ABI. The method
  check tolerates the `V` oneway qualifier. A retained first error survives the
  autorelease pool. Explicit ARC ownership for XPC and dynamic alloc/init avoids
  over-release ([#550](https://github.com/akshaynexus/OneiOS/issues/550),
  [#608](https://github.com/akshaynexus/OneiOS/issues/608)). A Darwin XPC runtime
  check still needs macOS. A cross-build cannot establish a working sign-out flow.

## Source and license boundaries

- [OneiOSAppleID.mm](../tools/sapd/compat/OneiOSAppleID.mm) is BSD-2-Clause-Patent.
  Its sources include MIT-licensed work from UniXNU/AppleAuthStore `ceacc01`
  and DenialOfGravity/ios-redfin (dipa-studio). The provider policy headers and
  [GSA integration](../tools/sapd/compat/OneiOSGsaIdentity.mm) retain MIT notices.
- [Sign-in compatibility](../tools/sapd/compat/OneiOSSignInCompat.mm) is a separate
  GPL-3.0-or-later port of tiann/iauth `88c16e9` with [retry work](https://github.com/tiann/iauth/pull/6).
  [Store machine](../tools/sapd/compat/OneiOSStoreMachine.mm), the offline install
  integration and its daemon retain their GPL-3.0-or-later boundaries. The iOSStore
  submodule retains its MIT license. Keep these notices with the source.
