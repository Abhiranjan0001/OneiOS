# Guest services and failure diagnosis

<a id="guest-service-records"></a>

[iOS userland](userland.md) · [Account diagnostics](guest-store.md) · [Native supervisor](native-supervision.md)

Check which engine produced the error. A hosted IOKit refusal, a missing native
Mach service and a rejected server request require different fixes.

<a id="12-sandbox-grants-for-the-paravirtualized-services--the-macf-audit-2026-12-04"></a>

## Hosted XNU sandbox grants

[Patch 0033](../kernel/patches/oneios-hosted/0033-gpu-grant-decides.patch) applies
`NativeSandboxGrantProcess` to both `IOServiceOpen` checks. Listed callers use
the service grant. Other callers retain the sandbox verdict. For new publishers,
declare any required grant beside `IOUserClientClass`, limited to demonstrated
profile gaps or `IOUC <class> failed MACF in process pid N, <name>` evidence.
Check the 16-character `proc_selfname` boundary when matching comma-separated names.

| Service | Grant or diagnostic |
| --- | --- |
| `IOPMrootDomain` | [0120](../kernel/patches/oneios-hosted/0120-root-domain-grant.patch) grants `backboardd,SpringBoard,MobileSafari,com.apple.Safari`. Browser refusals on `RootDomainUserClient` prevented power and thermal notifications. |
| `AppleVideoToolboxParavirtualizationDriver` | [Codec adaptation](../tools/oneios-tool/crates/oneios-kernel/src/staged/codec_paravirt.rs) grants `com.apple.WebKit*,videocodecd`. A WebKit refusal coincided with software video decode and 102% GPU-process CPU. |
| `AGXAccelerator` | The boot argument controls render clients, initially `backboardd`. A refused `iconservicesagent` open previously left icons missing. |
| IO80211 and AWDL | Grants include `wifid` and `wifip2pd`. Type-0 `0xe00002c2` means bad argument. AWDL reports occupancy every 60 s. |
| Audio and motion | Core Audio opened the HAL (three clients). Zero SPU opens can coexist with motion via HID. No refusal justified wider grants. |
| Display, touch, pen, buttons | Zero swap-validation clients excludes Apple's adopted display chain. BackBoard opened each HID client. |
| Camera, haptics and FairPlay | `cameracaptured` and `audiomxd` opened their clients. A Bluetooth `IOClassNameOverride` query (`0xe00002f0`) alone proves no FairPlay open. |

The [2026-12-04 audit](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/guest-services.md#L5-L41) predates the current AppleKeyStore dispatch.
With soft lock and keybag disabled, the [hosted generator](../tools/oneios-tool/crates/oneios-kernel/src/build_oneios_keystore.rs)
routes selectors 8 and 32 to success without output. Selector 107 takes no scalar
input and returns one scalar zero. A malformed request returns `kIOReturnBadArgument`.
The old `0xe00002c7` was a selector result, separate from MACF.
See [selector tests](../kernel/patches/oneios-hosted/keystore/tests/selectors.cpp).

The root-domain and [codec](https://github.com/akshaynexus/OneiOS/commit/3178358a9a6cb7df62797cef5f567067ea8c9385)
changes had host checks (`kernel/tests/host.sh` and `grant_edit_shape`). Confirm on
device by checking both classes for refusals while `videocodecd` actually decodes.

## Native iPhone storefront jobs

[Launchd policy](../tools/oneios-tool/crates/oneios-fwprep/src/launchd.rs) v35 restores
stock listeners from the firmware backup. Existing custom programs, event dictionaries
and subsequent explicit disables take precedence. A restored job can clear an old
generated disable. On V54, the [guest update marker](../tools/oneios-tool/crates/oneios-phone/src/ikernel/prepare_v54/guest.rs)
tracks the selected guest files, `oneios-tool`, `camctl`, model, build and relevant
settings. A standard manifest change confined to an unrelated Android helper
leaves it intact. For an authorized migration, [update the stopped root](build/v54.md#update-a-stopped-native-v54-root)
and keep matching runtime and launchd files together for rollback.
[Native SAPD](sapd.md#native-ikernel) adds `org.oneios.sapd` only to a session copy.

### Native App Store and Music service audit

The [S24 Ultra 24B156 comparison](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/guest-services.md#native-app-store-and-music-service-audit)
on 2026-12-16 found 733 stock daemon entries. The v22 cache omitted 153 and added
two. Retained listeners could answer XPC while stripped events prevented download
completion wakeups. v24 restored 18 jobs with 126 Mach names, accounting for
1,003 failed lookups including retries.

| Dependency | Restored providers and observed symptoms |
| --- | --- |
| Account prompts and protection | `followupd` and `cdpd`. AuthKit queried both and CoreCDP returned 4099. |
| Identity and trust | `identityservicesd`, `transparencyd` and `devicecheckd`. 45 identity lookups included Store, cloud music and AuthKit. |
| Shared data | `cloudd`, `syncdefaultsd` and `homed`. 678 CloudKit and 24 key-value failures, plus Home multi-user requests. |
| Purchases and restrictions | `familycircled`, `askpermissiond`, `ScreenTimeAgent`, `ScreenTimeSettingsAgent`, `FamilyControlsAgent` and `ManagedSettingsAgent` for exceptions, age ranges and approvals. |
| Games, connectivity and library | `gamed`, `symptomsd` and `privacyaccountingd` for Game Center, network status and library access. |
| Protected content | `fairplayd.H2` had 93 failed lookups, including `appstored`, `itunescloudd`, `atc` and App Store. See the v35 change below. |

[Store event rules](../tools/oneios-tool/crates/oneios-fwprep/src/launchd/store_events.rs)
kept 51 registrations across 12 jobs on that build. Five URL-session completions cover
App Store, iTunes Store, media accounts, managed distribution and Wallet. Other events
cover accounts, storefront, installs, Ask to Buy, subscriptions, library, artwork and
offline downloads. Keep stock names, payloads and client IDs. These rules add no
periodic, boot, unlock or keep-alive triggers. Shared listeners can initiate identity
registration or CloudKit requests under account settings. They grant no payment,
Secure Enclave, backup, NFC, telemetry or Watch capability.

### How to interpret earlier service errors

The [S24 Ultra account logs](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/guest-services.md#L43-L85) distinguish a missing listener,
a daemon exit and an authentication failure after a successful lookup.

| S24 Ultra 24B156 policy | Evidence and limit |
| --- | --- |
| v16–20 | Stock account jobs returned. 52 missing `com.apple.adid` lookups (error 3) preceded Anisette −8025 / ADI −45017 despite a ready SAPD listener. Restoring `adid` stopped the lookup errors. |
| v21 | `ctkd`, `amsengagementd` and `jetpackassetd` restored after token-client failures and `JetEngine.DaemonError` 1. All three started alongside `adid`. `ACMContextCreate` −5 and reference-key −26276 persisted. Missing `apsd` caused `APSPubSubErrorDomain` 100 and JetEngine 5. |
| v22–23 | On-demand `apsd` without eager triggers restored the account sheet. AuthKit −7018, Anisette −8001/−8004 and ADI −43004 remained. `followupd` restored `com.apple.corefollowup.agent` after 4099. No evidence tied it to ADI. See [storage 4099](native-storage.md#native-iphone-storage-reporting). |
| v24 | All 126 listeners and 51 events matched. No missed restored listener in 165 s. Startup still saw 42,076 attempts to contact `dmd` and 112 H2 launches. |
| v25 | Three `dmd` listeners, no eager triggers. Screen Time connected once. H2 exited 17 times with status 0, each restart deferred 10 s. Store configuration stalled before task creation. |
| v26 | Removing only generated H2 jobs restored catalog loading. Of 32 backed-up files only the phone tool and cache changed. Same kernel, two completed configurations, 12 URL tasks, eight SAPD successes and no failures or H2 loop. |
| v27 | Restoring `com.apple.mobile.softwareupdated` fixed component loading (domain error 7). Download completed, then [root media lookup failed](native-storage.md#native-iphone-software-update). |

**Current H2 policy (v35, 2026-12-30).** The stock `com.apple.fairplayd.H2`
job stays on demand for `com.apple.fairplayd.versioned` and its XPC listener.
Respect local replacements and `disabled.plist`. On 24C69, instances returned from
`main` in 0–22 ms, losing requests during the 10 s restart delay. The companion
`liboneios-fairplay.dylib` keeps the ports available to return `KERN_FAILURE`
promptly. `lskdd` remains disabled after exit 92 every second without SEP.
The migration had host checks only. Installed-app support does not establish
FairPlay Streaming or CKC support.

### Apple Music subscription lookup on the S24 Ultra

Analyze one capture at a time with `oneios-tool ioslog appleid ioslog.txt xnuhost.log`.
For a separately authorized native capture, `oneios-tool phone pull-log DIR --native --dyld-cache MAIN`
uses a matching main cache for MusicUI and iTunesCloud strings. Keep account logs private.

[SM-S928B, iOS 27.3 24C69, 2026-12-30](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/guest-services.md#apple-music-subscription-lookup-on-the-s24-ultra)
showed multiple independent failures. Times are UTC.

| Session | Observation | Interpretation |
| --- | --- | --- |
| Early captures | HTTP 403 and later `NSURLErrorDomain` −1009 | Different sessions. Neither identifies a license request. |
| 03:00 | Expired token, `ICError` −7402 (recent silent attempt), −7901 (capabilities), then −7403 with AMS 100, 2 and 0. `appstored` had no cached subscriptions and returned zero entitlements. | Authentication failed. No Music records. Subscription status and cause remain unknown. |
| 07:13 | Enabled individual subscription after a library token change. Eight MusicKit 40300 responses. Two registration HTTP 500s, error 2022 and sync disabled (−3). | The first 403 preceded registration failure. |
| 07:26 | AuthKit throttled (−7120), registration declined another silent attempt (−7402), six 40300s. | Music and Search opened while sync stayed off. |
| 07:44 | Recommendations (`ListenNowPageIntent`) returned 403, suggestions 200. Registration returned HTTP 200 with “Sign-In Required”. Two retries preceded silent sign-in refusal. | At 07:52:18 `isAppleMusicSubscriber=1, cloudLibraryIsOn=0` overruled Music's “Successfully enabled Cloud Library”. |

[Client policy](../tools/sapd/compat/OneiOSCompatLogic.h) preserves the native iOS
User-Agent for `itunescloudd` (and for Music under an older runtime) on buy confirmation, client API, commerce,
Genius, DAAP and XP routes. The Store role aligns device type, AMD headers and GUID.
See the [endpoint record](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/guest-services.md#L244-L252).

- **Authorization and browsing.** Strava (`com.strava.stravaride`) reached native
  authorization without a Mac compatibility rejection. Home, New, Radio, Search,
  playlists and Favourite Songs loaded. `cloudEnabled=YES`, completed Saga DAAP
  sync and a 4.43 MB `MediaLibrary.sqlitedb` confirmed library sync. No 40300,
  `ICFairPlayError` or HTTP 403 occurred in this result.
- **Playback.** `subPlaybackDispatch` and Radio `getTracks` failed with `ICError`
  −7500, `MPCEnginePlayerError` 20, CoreMedia −19152 and SonicKit FairPlay 10.
  [Native IOKit](../runtime/ikernel/src/iokit/fairplay.rs) now publishes both
  `AvpFairPlayDriver` and `com_apple_driver_FairPlayIOKit`, matching hosted 0118.
  The H2 `IOKit lookup failed: no service` disappeared. Successful protected
  playback remains unverified.
- **Purchased Music.** DRM-free redownload can request a password
  (`MZCommerce.ASN.Redownload.BadPasswordToken_message`) when a silent PET cookie
  exists without a cached `passwordToken`.

iKernel leaves requests and account data in the system Music app to iOS and loads
only the [Radio observer](sapd.md#native-android-corefplskd-helper-and-musicbridge).

#### S24 Ultra playback checks, 2027-01-01

SM-S928B, iKernel, iOS 27.3 `24C69`, runtime `0.1.128-dev`. Library and Radio grid
loaded and Music reported `statusType:Enabled`, `reasonType:Individual`. An active
subscription was confirmed again before the last repeats. No check reached Music
playback. Times are UTC.

| Time and setup | Result |
| --- | --- |
| 04:38 and 04:48, before the change | Apple Music 1 (`ra.978194965`) and Club (`ra.1740613859`): `failed to build URL request`, `ICError -7501` over `ICFairPlayError -42003`, "Unable to Play". Both failed locally before transmission. |
| 05:08, full switch with the Music catalog role and observer | Same chain. `-45061` during header generation on both (an earlier Apple Music 1 capture lacked it). Library and New tracks: `MPCEnginePlayerError Code=20` (lease prevention). |
| 05:28, session-only update, three to two injected libraries | Generic Store client absent. Browsing worked with HTTP 200. Same station and track failures. |
| Full switch (`bin/ikernel`, `bin/oneios-audio`, manifest) and 05:51 | Apple Music 1, Club, Hits (`ra.1498155548`): `ICFairPlayError -42018`, no track list, plus `-45061`. The log does not describe `-42018`. Two subscription tracks: error 20. A Store purchase: player error 13 and "Sign-In Required" (dismissed without credentials). |
| 06:12, session-only, one injected library | Subscription enabled, Home, New, Radio, Library loaded, 16 HTTP 200s, no Apple ID add-on messages in Music. Apple Music 1 and Club, and two International Broadcasters stations (Virgin Radio Italy, Nova 100): `-7501` over `-42003`. Library and New: error 20. Library guest PCM peak zero over 489,536 frames. |
| 06:24, full switch with that change installed | Only `bin/ikernel` and `runtime.json` changed. Two HTTP 403s before the first tap. Apple Music 1 and Hits: `-42018`. Library and New: error 20, zero peak over 481,280 frames, no drops. |
| 06:38, two 30 s repeats | Apple Music 1: `-42018`. A different Library song passed the eligibility check and went from preload to idle in 2.16 s with error 20. |

The station error varied between a session restart (`-42003`) and a full switch
(`-42018`) under both Music process policies, so record the boot method when
comparing. The [speaker control](hardware-audio.md#accounting-for-native-writes-during-recovery)
played a 40 s WAV through the recovered mixer. Removing the extra request handlers
kept browsing working and did not restore playback. The cause of the authorization
failure is not identified.

## Chrono startup on V54

Boot 27 on S24 Ultra 24B156 aborted `chronod` before the first Vulkan frame with
`RunAtLoad=false`. Boot 28 kept the cache hash and had no abort in the first
minute. Preserve stock events, widget services and restarts. See [the bounded
BackBoard wait](native-supervision.md#chrono-startup-on-native-iphones).

## Native extension exits

[iKernel](../runtime/ikernel/src/bsd_proc.rs) retains the first successful SIGKILL
request through reaping. After `waitid` confirms the signal, the parent can query
namespace, code and flags through `PROC_PIDEXITREASONBASICINFO` (24 bytes) or
`PROC_PIDEXITREASONINFO` (32 bytes). No variable kcdata survives. Direct requests
use one bounded pidfd wait where supported.

[Passbook on S24 Ultra 24B156](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/guest-services.md#native-extension-exits) illustrates the distinction.

- Boot 26 logged `ikernel: jetsam:` for PID 184 at memory level 7.
- Boot 31 (2026-12-14) lost PIDs 133 and 158 to host signal 9 about 13 s apart.
  No jetsam record or further exit appeared for over nine minutes. `ended without notice:
  host signal 9` cannot identify a sender.
- Boot 32 recorded `SIGKILL requested by guest pid 26 (runningboardd) namespace 20 code 0x3e9`
  for PIDs 127 and 158. This identifies the watchdog, leaving the timed-out call unknown.

## Native discovery and system services

v19 restored `rapportd`, `deviceaccessd`, `coreduetd`, `biomed`, `searchd`
(`com.apple.spotlight.IndexAgent` on 24B156) and [media routing](port-handoff/media-routing.md)
via `intelligentroutingd`. Match [DNS-SD ownership](port-handoff/airplay-resolver.md)
to the DNS helper. Boot 40 confirmed Bonjour and the [pairing listener](port-handoff/airplay-services.md).

v34 added `com.apple.findmy.findmylocated`, `com.apple.icloud.findmydeviced`,
`com.apple.icloud.searchpartyd` and `com.apple.cloudpaird` through `RESTORE_ONCE`.
The last uses `audioaccessoryd` for `com.apple.BTServer.cloudpairing`,
`com.apple.AudioAccessoryServices` and `com.apple.HearingModeService`. No `RunAtLoad`,
`KeepAlive` or `LaunchEvents`. Watch and `com.apple.accessibility.heard` stay disabled
for these paths. Host-tested only.

## Native Passbook widget services

`PKPassLibrary`, `PKAccountService` and FinanceKitUI's `WalletCardsBalanceWidget`
depend on seven listeners from `passd` and `financed`. iPhone policy v17 restored
both on demand. Watch, NFC, Secure Element, entitlements and watchdog rules are unchanged.

Migrating the saved Boot 26 cache with its original firmware backup restored only
those two jobs. A repeat was byte-identical. On S24 Ultra Boot 33, the widget and
both daemons kept their PIDs through an 84.7 s AOD cycle. No watchdog recurrence
in four minutes or NFC retry loop occurred. Payment and account functions remain unproven.
