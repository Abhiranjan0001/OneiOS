# SAPD and guest account services

SAPD provides local storefront signing for App Store, Weather, Music and
other clients. Choose the installed engine before diagnosing startup.
A working catalog establishes browsing only. Account access, installation,
cloud enrollment and protected playback each require separate evidence.

| Task | Start here |
| --- | --- |
| Diagnose an installed session | [Check service health](#check-service-health), then [account failures](guest-store.md#read-an-apple-account-failure). |
| Build local binaries | [Build SAPD](#the-build). This leaves the installed system unchanged. |
| Change a specific component | [Native helpers](build/v54.md#authentication-helpers) or [hosted add-on](#hosted-xnu). Preserve the prior kit, policy and runtime. |
| Review protocols | [Engine health](../tools/sapd/README.md), [service boundaries](guest-store.md#storefront-service-selection) and [integration decisions](research/appleauthstore-integration-plan.md). |

Keep services on loopback. Store private logs, Apple assets, account state
and identifiers outside Git, releases and public reports. Never initiate
an account action or purchase to check that a daemon is running.

## Native iKernel

An installed, enabled kit needs no Data seed replacement. Before launchd,
xnuhost invokes [offline preparation](../tools/oneios-tool/crates/oneios-sapd/src/native.rs)
inside the switch namespace. Keep `bin/xnuhost`, `bin/ikernel` and
`bin/oneios-tool` from the same runtime.

1. **Honor policy.** Only normal iPhone startup qualifies. Watch, macOS,
   custom initial programs and an existing or disabled `org.oneios.sapd`
   job prevent automatic setup. Check `oneios-service-addon`,
   `oneios-sapd-inject`, `sheng-gpu-addon` and the enabled marker.
   A disabled service sidecar or an overlay configuration without its
   marker blocks fallback even when a newer kit exists.
2. **Select the service.** The image's `kernel.kc.gpuaddon` takes priority
   when it contains service files or policy. Compatibility libraries and
   `addons/oneios-anisetted` alone leave the overlay eligible. The read-only
   `/data/sapd-kit` can supply missing services or supersede an older image
   when it adds a daemon, NAC support or the paired runtime. Without a
   signer kit the runtime can still provide Anisette. A
   `ready (runtime anisette)` message does not establish SAPD availability.
3. **Validate the source.** Check service configuration, iOS Mach-O types,
   sidecar CDHashes against manifest-listed owner trust, overlay digests
   against the manifest and four required asset sizes and SHA-256 pins.
   Reject kit symlinks. Each optional engine asset is limited to 32 MiB.
   Invalid inputs must fail preparation.
4. **Refresh session binaries.** Use `ProductBuildVersion`, falling back
   to the image manifest build. Prefer `kernel/<build>/gpuaddon` to
   `kernel/gpuaddon`. For replacement the default archive needs a matching
   kernel profile or bundle `oneios-target`. A conflicting target prevents
   refresh. Verify the archive hash in `runtime.json` and the signed
   arm64/arm64e iOS file types. A matched archive can replace all four
   compatibility libraries and both daemons, even in a complete kit.
   Missing members retain their checked source copies. Older archives
   without a manifest can only fill gaps. The selected source retains
   `sapd-ios`, Mescal and the Apple assets.
5. **Mount session files.** The tool builds `<ikernel-scratch>/native-sapd`.
   xnuhost mounts its payload and launchd cache copy read-only at
   `/private/var/oneios/native-sapd` and `/System/Library/xpc/launchd.plist`.
   The original cache and backup remain intact. The `mobile` job gets
   launchd's bootstrap port, keepalive and a 30-second restart throttle.
   Teardown removes both mounts. The next session revalidates inputs.

[Process selection](../runtime/ikernel/src/proc.rs) covers the App Store,
Weather, WeatherWidget, WeatherFace, weatherd, WeatherKit auth service,
Stocks, Music and specific framework executables. Keep
[stock service definitions](guest-services.md#native-iphone-storefront-jobs)
separate. Restoring missing definitions on an existing root needs its
original launchd cache. The current iPhone launchd policy is `p1-2-v35`.
Older reports that omitted the H2 job describe earlier policies.

Verify `ikernel: sapd: sapd-native: ready` and the expected client. For
the Apple ID library, compare the SHA-256 of
`<ikernel-scratch>/native-sapd/payload/lib/liboneios-appleid.dylib` with
the matching runtime add-on. Injection into `AuthKit.framework/akd` alone
cannot identify the revision. See [native DNS](../tools/sapd/README.md#native-takeover-dns).

For `ikernel: sapd: off`, read the reason before replacing files.
Preserve explicit disables. Restore the prior compatible kit and runtime
for rollback. A runtime update alone leaves the installed signer intact.
To disable the entire service add-on with approval, set
`oneios-service-addon=0` for the next session. For narrower changes see
[compatibility rollback](guest-store.md#compatibility-rollback-and-validation).

### Native App Store sign-in

The [client selection tests](../tools/sapd/compat/tests/test_compat_logic.c)
distinguish Store processes from Music. `accountsd` selects by the requesting
client. iOS shares a session, so switching clients can prompt again.
Never log credentials, headers, account identifiers or session material.

[Compatibility policy](../tools/sapd/compat/OneiOSCompatLogic.h) coalesces
identical sign-in requests for 30 s. Keep account boundaries and reject
cache entries after a clock reversal. A silent refresh must not overwrite
a still-valid interactive result. When comparing logs, record whether
`ONEIOS_STORE_AUTH_MODE` or `ONEIOS_STORE_AUTH_FAST` overrode the
per-program policy. [The shim](../tools/sapd/compat/OneiOSAppleID.mm)
checks method arity and return and argument encodings. A refused hook
leaves the original method in place.

- [S26 Ultra #623](https://github.com/akshaynexus/OneiOS/issues/623)
  (SM-S948B, OneOS 0.5.243, runtime 0.1.121, 24C69) showed catalog access
  and library injection. The missing error chain leaves sign-in unresolved.
- [S24 and S23 Ultra observations](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/sapd.md#L99-L124)
  separate a 3027 Music entitlement failure on SM-S928B from a 2002
  `MZCommerce.BadPasswordToken` error on SM-S918B after successful sign-in.
  A fixed-client S23 Ultra session installed an app. The subsequent
  per-program policy and Music flow had host coverage only.
- The [0.1.121 transport regression](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/sapd.md#L126-L139)
  let Store HTTP 503 suppress account lookups. Each endpoint now has its
  own 2–16 s cooldown. Only a transient connection failure before sending
  permits one retry. Both attempts share 12 s in the background. The main
  thread gets one 250 ms budget. Never replay a request after a read timeout.

Review `sign-in` and `store-account` in `ioslog-appleid.txt` from the
same session. Compare [24C69 evidence](guest-store.md#s24-ultra-account-evidence-on-native-24c69)
before treating a new failure as a known issue.

### Native session evidence

| Observation | Interpretation |
| --- | --- |
| [S26 Ultra #468](https://github.com/akshaynexus/OneiOS/issues/468) and [S23 Ultra #469](https://github.com/akshaynexus/OneiOS/issues/469) | GPU-only add-ons lacked the service. A host fixture with a verified sibling kit changed all three SAPD rows to applied. [OneOS 0.5.217](https://github.com/akshaynexus/OneOS/pull/38) added the kit check. Check Weather and the [separate widget crash](native-runtime.md#chrono-startup-on-native-iphones) independently. |
| [S24 Ultra boot 36](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/sapd.md#L184-L192) | Five DNS errors, two deferrals, four failures and no successful signatures despite three applied rows. App Store started before usable Wi-Fi. |
| [S24 Ultra v24 and v26](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/sapd.md#L193-L206) | v24 was ready with no completed requests. v26 showed eight successes, no deferrals, failures or DNS errors and a visible catalog. The search ads refusal (−1004) persisted in both. |
| [S24 Ultra boot 39, 24B156](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/sapd.md#L174-L182) | Twelve `StocksKitAuthService` errors (AMS 12) preceded failed quotes. Host checks cover the stock `/Applications/Stocks.app/Stocks` executable and OS Cryptex aliases. Confirm quotes separately on the phone. |

## Hosted XNU

Hosted `oneios-init` starts the service. The flash-backed seed places files
under `/private/var/oneios`. The overlay mirrors them under
`overlay/userland/sapd`. For existing Data, patch 0121 can supply
`services.d`, enabled markers, manager, binaries and kit at boot.
Patch 0124 handles selected clients. Mescal uses
`/System/Library/Extensions/libhakios-mescal.dylib`. The launchd label
`com.apple.weatherd` differs from the executable `weatherd`.

For an approved local update, start with the verified kit, existing sidecar
and signed service manager. Write to a separate output. Substitute the
actual existing file for `EXISTING.gpuaddon`.

```sh
oneios-tool image sapd-patch --sapd-dir out/sapd --no-launchd \
  --addon out/sapd-service.gpuaddon --merge EXISTING.gpuaddon
```

Omitting `--merge` loses unrelated members in the new output. A successful
command without an output option can write nothing. See
[output and trust requirements](../tools/oneios-tool/commands/ios.md#prepare-a-local-sapd-update).
Changing a writable launchd cache, building a fresh image and deploying
the [hosted add-on](phone-staging-flow.md#replace-a-hosted-add-on) are
separate operations. Keep the previous sidecar, manifest, matching trust
and runtime until [verification or rollback](phone-staging-flow.md#verify-or-roll-back).

<a id="offline-fairplay-decryption-oneios-fairplayd-and-the-install-hooks"></a>

### Installation and media limits

[The install service](../userland/fairplay/README.md), [account provider](../userland/anisette/README.md),
[software IOKit service](guest-store.md#fairplay-service-boundaries) and
[Android library record](corefp.md) have different roles. Never interpret a
local status word, a mounted kit or a successful installation as evidence
of protected playback, entitlement or attestation. See
[Apple Music and attestation](apple-music-attestation-plan.md).

### Check service health

1. Inspect the selected build and runtime. On a local copy use
   `oneios-tool image patches --stage DIR`. Compare `sapd-service`,
   `sapd-mescal`, `sapd-assets` and `conf`. Missing and unknown differ.
   Check for intentional disables first.
2. In an authorized live diagnostic, `oneios-tool phone ikernel status`
   distinguishes native listener state from the last 64 KiB of saved logs.
   Counts start at the last listener banner if present. A partial tail can
   miss prior requests. The native log is `/private/var/tmp/oneios-sapd.log`.
3. For hosted logs, `oneios-tool phone log --save FILE` captures console
   output mirrored from `/private/var/oneios/log/sapd.log` on a best-effort
   basis. Look for `sapd: listening on 127.0.0.1:8099`, `sapd: signer ready`
   and a completed request. Client messages use the iOS unified log.
4. Verify the intended result separately, such as a current forecast or
   visible catalog. Check DNS, service startup and client selection before
   changing the kit. Stop on an account lock or other server refusal.

[The listener](../tools/sapd/src/service.rs) binds before warm-up and
initializes the signer outside the state lock. Concurrent clients share
the result via a condition variable. Health checks remain responsive.
A warming or degraded engine can return 503. The warm-up wait is 95 s.
Hosted iOS waits up to 45 s for mDNSResponder. Background setup can try
90 times, 3 s apart, then retry on demand. Fetching the certificate first
avoids starting Unicorn on every offline attempt.

### Hosted device evidence

[S24 Ultra boots 8–13 on 24B156](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/sapd.md#L943-L999)
confirmed 501-byte responses, WeatherKit HTTP 200, forecasts, App Store
Today and Music catalog browsing. Keep these regression checks:

- Missing bootstrap DNS led to a 60 s timeout. Preserve `bootstrap=1`.
- Blocking Mescal fallback triggered Weather watchdog `0x2182BAD2`.
  The [guest build](../tools/oneios-tool/crates/oneios-tool/src/build_sapd.rs)
  keeps asynchronous promises, a dedicated ephemeral loopback session and
  a 20 s synchronous limit. Use `pthread_cond_timedwait` because Autobox
  denies Mach trap 38. Register late clients after Objective-C class
  loading (`MESCAL_LATE_ARM`). Cache console access denial to avoid repeated sandbox errors.
- Boot 13 verified four-byte status replies for selectors 22 and 23.
  A daemon returning after 4,993 ms previously caused a 10.5 s respawn
  loop. Exit handling and receive-right validation kept the service
  available. See [hosted observations](guest-store.md#hosted-24b156-evidence).

## The build

Use the [guest toolchain](build/guest.md) with Rust, Clang/LLVM, CMake,
Ninja and the iOS Rust target. Full kits need `ldid`. Use a private cache
and allow network access only for the required build inputs.

| Command | Local result |
| --- | --- |
| `oneios-tool build guest sapd` | Host binary and verified assets in `out/sapd`. |
| `oneios-tool build guest sapd --component host,ios` | Both binaries without fetching storefront assets. |
| `oneios-tool build guest sapd --component host,ios,assets,inject` | Signer binaries, local assets and libraries. Check [daemon requirements](build/options.md#check-outputs) before treating this as a complete kit. |
| `oneios-tool build guest compat` | Four signed compatibility libraries. No standalone service or asset fetch. |

See [build components](../tools/oneios-tool/commands/components.md#build-guest-sapd)
for architecture, archive and input selection, [kit checks](../tools/oneios-tool/commands/corefp.md#placement-and-sapd)
for verified outputs and [source notices](../tools/sapd/README.md#provenance)
for licenses. The [original implementation record](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/sapd.md#L297-L476)
documents engine history. [Client compatibility observations](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/sapd.md#L649-L871)
include earlier releases and superseded policy.

### Startup benchmark

With verified cached assets and a fresh process, run this offline host
benchmark from `tools/sapd`.

```sh
cargo test --release --lib bench_offline_initialize -- --ignored --nocapture
```

The [seven paired runs](https://github.com/akshaynexus/OneiOS/pull/274)
reduced median peak RSS from 60,400 to 56,684 KiB. The 64 MiB translation
cache replaces a 1 GiB virtual range. Only touched pages contribute to RSS.
Compacting the universal binary in place also avoids a second slice copy.
The benchmark includes verification, setup and teardown. The separate
[host integration script](../scripts/sapd/host-test.sh) contacts external
services. Neither substitutes for checking the target device.
