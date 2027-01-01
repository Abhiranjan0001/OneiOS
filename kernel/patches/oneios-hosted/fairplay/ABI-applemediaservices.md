# AppleMediaServices device identity ABI

Static evidence from the iPhone18,2 iOS 27 24A446 arm64e shared cache
places two constraints on [software identity records](README.md#selector-contract).
AppleMediaServices (AMS) reads a `uint32` device type and a 24-byte hardware
record whose first word must be 1–20. The hosted service uses selector 26
for device type and 23 for hardware info. These assignments are local.
The cache establishes neither the kernel selector mapping, the meaning of the
remaining 20 bytes nor server acceptance.

## Framework entry points

| Export | Consumer and behavior |
|---|---|
| `AMSFairPlayGetDeviceType` (`0x18c46cc58`) | One direct caller at `0x18c4329f4` in `AMSUserAgent._sharedComponentFairPlayDeviceType`. Zero the output, call `0x18c3f7b54`, copy one word on success and return a Boolean. Failure uses a 12-byte boxed error (`float, int64`) |
| `AMSFairPlayGetHardwareInfo` (`0x18c82bd1c`) | Zero a 24-byte local, call `0x18c3f4010(0, 0, &local)` and validate the kind even for NULL output. Copy 16+8 bytes on success. Calls at `0x18c82c1b0` in the context cluster and `0x18c891ca8` near Mescal priming and `bagSubProfile` (`0x18c890b34`) |

Global context initialization reports hardware-info and status failures near
`0x18ccba08d` and `0x18ccba113`. Both helpers use computed branches. The
downstream provider, challenge handling and relationship to IOKit remain
unresolved. The cache contains the service name `com.apple.fairplaydeviceidentityd`
at `0x18cc96e6a` and a `com_apple_driver_FairPlayIOKitUserClient` string in
subcache .01 at offset `0x6ac9dc`, without a matching FairPlayIOKit symbol.
Neither the latter string's owner nor the XPC protocol was established.
See [daemon evidence](ABI-identityd-lockdownd.md).

## Session and request handling

Block symbols preserve these Objective-C names even where individual
method-list names do not resolve.

- `+[AMSFairPlayDeviceIdentityProvider initializeSessionWithBag:url:buyParams:requestMethod:completionHandler:]` (block `0x18c82c540`)
- `+[AMSFairPlayDeviceIdentityProvider resetSessionWithBag:url:buyParams:requestMethod:completionHandler:]` (block `0x18c82c6b8`)
- `+[AMSFairPlayDeviceIdentityResponseHandler handleResponse:request:buyParams:userInfo:bag:fairPlayDeviceIdentity:]` (blocks `0x18c82c6c8`, `0x18c82c8f4`)
- `+[AMSURLRequestDecoration addFPDIHeadersToRequest:buyParams:bag:retryCount:fairPlayDeviceIdentity:fpdiNetworkProvider:]` (blocks `0x18c48dde0`, `0x18c94b1a0`, `0x18c94b208`)
- `+[NSData(AMSFPDI) ams_createDataWithFPDIResult:length:]` (block `0x18c82c9f0`)
- `+[AMSUserAgent _sharedComponentFairPlayDeviceType]` (block `0x18c4329d0`)

The names suggest bag-configured initialization and reset, server responses,
per-app cached sessions and request decoration. AMS handles opaque identity
data via `NSData`. No fixed kernel blob format, Apple-issued certificate flow
or specific validation implementation was visible at this boundary.

| Class | Address | Method count and list | Implementation evidence |
|---|---|---|---|
| `AMSFairPlayContext` | `0x1e8376d40` | 6, `0x18cc2c290` | `0x18c82be68–0x18c82c394` includes the hardware-info call |
| `AMSFairPlayDeviceIdentitySession` | `0x1e7087eb8` | 10, `0x18cc2c2e0` | Contiguous `0x18c82ca70–0x18c82d17c` |
| `AMSMescalFairPlay` | `0x1e7087788` | 13, `0x18cc30848` | `_dataWithFairPlayBytes:length:` at `0x18c485498` |
| `AMSMescalSession` | `0x1e7088e88` | 12, `0x18cc308f0` | `defaultSession` and `primeSession` blocks at `0x18c4c7cb0` and `0x18c892ce8` |
| `AMSMescalAccountPrimeSession` | `0x1e83737c0` | 9, `0x18cc307d0` | Account priming |

The [original symbol inventory](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/kernel/patches/oneios-hosted/fairplay/ABI-applemediaservices.md) also records class, instance and protocol
lists for the identity, provider, response handler, session and network provider.
Swift `FairPlayDeviceIdentity` (`0x18ccd26c0`) includes `SessionProtocol`,
`SessionCacheProtocol`, `SessionCache` and `SessionInfo`. `State` at
`0x18cc507c8` appears to be an eight-byte handle associated with
`AsyncSerialQueue<State>` (`0x18ccd1206`).

Diagnostic strings distinguish the following stages.

- **Session** — expired cache (`0x18cca67a0`), context limit and app-specific
  reinitialization (`0x18cca6690`), failure clearing basic or full sessions,
  zero session ID (`0x18cca6ab0`), missing cache directory or process identifier.
- **Bag** — missing keys (`0x18cca6840`), undefined init/setup URLs
  (`0x18cca6800`, `0x18cca6820`), model creation failure (`0x18cca6860`).
- **Request** — creation and network retrieval failures (`0x18cca69b0`,
  `0x18cca69f0`). `AMSFPDIStage` and `FairPlayDeviceIdentityRequest` identify
  metrics. Error domains distinguish session, bag, signature, network and cache.

## Bag vocabulary

`FairPlayDeviceIdentityBag` has a 32-byte reflected layout at `0x18cc50ab8`.
Swift metadata (`0x18ccd27ca–0x18ccd281c`) names `SignedActions`, `Actions`,
`Criteria`, `Configuration`, `Mode`, `HashAlgorithm`, `Order` and Codable keys.
Strings identify the following `fpdi-config` terms. Their grouping is inferred.

| Term | Address | Evidence |
|---|---|---|
| `order` | `0x18cca6920` | Order enum |
| `hash-algo` | `0x18cca6916` | SHA-256 and SHA-512 at `0x18cca6935` and `0x18cca693d` |
| `session-duration` | `0x18cca14b0` | Likely cache lifetime |
| `signed-actions` | `0x18cca6926` | `urlRegex`, `method` and `body` at `0x18cca68f4`, `0x18cca6902` and `0x18cca690a` |
| `actions` | `0x18cca68ae` | URL matching |
| `mode` | `0x18cca68a0` | `basic` and `full` at `0x18cca68dc` and `0x18cca68e2`. Full can fail when identity is unavailable |
| `fpdi-init`, `fpdi-setup` | `0x18cca68c6`, `0x18cca68bb` | Endpoint keys |
| `maxSetupRetryCount` | `0x18cca6a20` | Retry limit |

The first four terms also occur in [Apple Music for Android](README.md#android-client-reference).
`AMSFairPlayDeviceIdentityLevel` has witnesses at `0x18cc3f88c` and `0x18ccccbb0`.
The matching vocabulary does not establish shared numeric modes.
`FairPlayDeviceIdentityInitSetupData` (name `0x18cc51a50`, layout `0x18cc51a30`)
has no recovered field names. `Criteria` exists at `0x18ccd27dc` without a
literal `criteria` key.

`AMSMescal._matchSignedActions:withURL:` (`0x18c489634`),
`_matchSignSapURL:bagDictionary:` (`0x18c4962f4`) and a regex sample
(`0x18cca68e7`) support pattern-based request selection. The exact FPDI
matching rules remain unknown.

## Header and framework boundaries

| Header literal | Address | Likely role |
|---|---|---|
| `X-Apple-FPDISignature` | `0x18cccadb0` | Request identity |
| `X-Apple-FPDIAction` | `0x18cccadc6` | Matched bag action |
| `X-Apple-FPDIRetryCount` | `0x18cccadd9` | Retry count |

The same cluster contains `X-Apple-ActionSignature`, MD, AMD, BOP, TID and FSR
families and account/storefront headers. No `X-Apple-Hasset-*` string surfaced.
Mescal uses `addMescalHeaderToRequest:type:bag:logKey:` (`0x18c44920c`).
The cache scan found no corresponding Android FootHill symbol. APFoundation
`_FPDI` and FileProviderDaemon FPD names are unrelated matches.

- MediaToolbox references the identity provider class (`0x196ff3830`).
  StoreServices sets `setShouldMescalSign:` and makes local Mescal requests.
  iTunesCloud verifies responses. iTunesStoreUI's `SUMescalSession` has exchange,
  signing, account priming and verification blocks (`0x2ba49e724–0x2ba49f208`).
- AppleMediaServicesUI loads Mescal sessions (`0x1af03a8f0`). JetEngine
  (`0x1a6cfdea0`) and MetricsKit reference the bag contract. NewsCore,
  AppAnalytics, Osprey and WatchListKit also carry Mescal symbols.

## Scope and reproducibility

The 20-file cache placed AppleMediaServices `__TEXT` at `0x18c380000` with
size `0x9ec2c8`. On a private local copy, inspect symbols and direct callers
using the matching cache index.

```sh
ONEIOS_DSC_DIR=out/ios27-cache oneios-tool sym find AMSFairPlayGetHardwareInfo
ONEIOS_DSC_DIR=out/ios27-cache oneios-tool sym callers 0x18c82bd1c
```

The [historical analysis](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/kernel/patches/oneios-hosted/fairplay/ABI-applemediaservices.md) also reconstructed mapped Mach-O sections and
chained pointers for LLVM inspection. It scanned 91,619 strings including
85 `X-*` headers. Cache-wide selector pooling left `__objc_methname` empty.
Counts and implementation ranges come from `__objc_classlist`. Individual
names come from block symbols and literals. Among 378 `__swift5_fieldmd`
descriptors (29,196 bytes at `0x18cce3af0`), none exposed FairPlay field names.
These observations leave server behavior and device validation open.
