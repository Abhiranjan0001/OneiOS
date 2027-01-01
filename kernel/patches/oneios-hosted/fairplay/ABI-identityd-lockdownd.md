# Identity daemon and lockdownd interfaces

The [hosted bridge](README.md) has evidence of direct calls from
`fairplaydeviceidentityd`. The examined `lockdownd` binary uses an in-process
FairPlay context, lockdown values and MobileActivation. A lockdownd hang alone
cannot establish an IOKit match failure.

This [static record](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/kernel/patches/oneios-hosted/fairplay/ABI-identityd-lockdownd.md) covers arm64e `fairplaydeviceidentityd` (6.6 MB,
iOS 27.0, SDK 24A413 in `__info_plist`) and `lockdownd` (968 KB).
The analysis used `llvm-objdump`, `llvm-nm`, `strings` and the same format-12
chained-fixup interpretation as [fairplayd.H2](ABI-fairplayd.md). Entitlements
show permitted clients. Only runtime evidence establishes which client opened.

## fairplaydeviceidentityd

| Entitlement | Value |
|---|---|
| `com.apple.security.iokit-user-client-class` | `com_apple_driver_FairPlayIOKitUserClient`, `com_apple_driver_TestIOKitUserClient`, `AvpFairPlayUserClient` |
| `com.apple.private.FairPlayIOKitUserClient.access` | true |
| `AvpFairPlayUserClient.access` | true |
| `com.apple.keystore.fairplay` / `com.apple.keystore.sik.access` / `com.apple.system-keychain` | true |
| `com.apple.security.attestation.access` | true |
| `com.apple.mobileactivationd.device-identifiers` / `.spi` | true |
| `com.apple.private.MobileGestalt.AllowedProtectedKeys` | 4 hashed keys (`TF31PAB6aO8KAbPyNKSxKA`, `re6Zb+zwFKJNlkQTUeT+/w`, `VasUgeSzVyHdB27g2XpN0g`, `nFRqKto/RuQAV1P+0/qkBA`) |
| `com.apple.security.exception.mach-lookup.global-name` | `com.apple.mobileactivationd`, `com.apple.securityd` |
| `com.apple.security.exception.shared-preference.read-write` | `com.apple.fairplaydeviceidentityd` |

`kern.hv_vmm_present` (near `0x1005d525b`) is the only `kern.*` string and
`sysctlbyname` is imported. A virtual-platform branch could explain the AVP
client. The Test class occurs only in entitlements. Neither observation proves a
particular selection rule. The [S24 Ultra record](README.md#evidence-and-diagnosis)
identifies calls to 26 and 40.

### Import evidence

The daemon imports `IOMainPort`, `IOServiceMatching`, plural
`IOServiceGetMatchingServices`, `IOIteratorNext`, `IOObjectRelease`,
`IOServiceOpen` and only the structure variant `IOConnectCallStructMethod`.
`IORegistryEntryFromPath` and `IORegistryEntryCreateCFProperty` support reads.
The analysis found no registry property setter.

| Import | Bound addresses in `__DATA_CONST,__const` |
|---|---|
| `IOServiceMatching` | `0x100626d38`, `0x100630920` |
| `IOServiceOpen` | `0x100626978`, `0x100630af8` |
| `IOConnectCallStructMethod` | `0x100626b18`, `0x100630bc0` |

Computed loads access the 202 imports. The FairPlay class names occur only
in entitlement XML (file offset 6587739 onward), absent from the seven CFString
objects and readable constants. A 16-instruction window before indirect calls
found only zero immediate candidates for `w1`. The static evidence leaves service
names, open types, selector numbers and buffer sizes unresolved.

### Identity and IPC

| Evidence | Interpretation and limits |
|---|---|
| `ChipID`, `29BoardId` fragment, `UniqueChipID`, `UniqueDeviceID`, `SerialNumber`, `model`, `product-id`, `XXXX99XXXXXX` and `-ZZ…-ZZ` masks | MobileGestalt and device-tree inputs. Prefix of BoardId unresolved. Preserve masking |
| `IODeviceTree:/`, `/product` and `/defaults`, `MGCopyAnswer` | Registry and Gestalt reads. Family strings include iPhone, iPad, iPod, AppleTV and iProd. `com.apple.XCSim` suggests environment-specific handling |
| `SecTask*`, `SecCertificateCopyData`, `SecKeyCreateSignature`, `kSecKeyAlgorithmECDSASignatureMessageX962SHA256` | Audit-token checks and certificate APIs. Embedded Apple Root, FairPlay AAA, Technologies Root and Internal chains establish no host credential |
| `DeviceIdentityIsSupported`, `DeviceIdentityCreateHostSignatureWithCompletion`, `DeviceIdentityIssueClientCertificateWithCompletion`, `kMAOptionsBAA*` | Host-signature and BAA certificate workflows rely on services outside the software IOKit identity |
| `mach_msg`, `mig_get/put/dealloc_reply_port`, `NDR_record` and `bootstrap_look_up` | Mach RPC support. Exact purpose unresolved |

The `com.apple.fairplaydeviceidentityd` peer handler logs dictionary errors and
disconnects. `client-identifier` and `capabilities` appear in plaintext.
`com.apple.private.fairplay.FPDI`, mobileactivationd and securityd lookups
suggest identity clients but leave the protocol unspecified. The executable
Info.plist omits MachServices.

- Activity labels include `.BAA`, `.baa-prefetch`, `com.apple.fpdi.certpreload.querycert`,
  `com.apple.fpdi.certpreload.schedule`, `com.apple.fpdi.backgroundactivity`
  and `kFPDIBAAPrefetchActivityEvent`.
- Preferences include `fp-identity-scrambler-version`, `BAAScheduledPrefetchAbsoluteTime`,
  `BackgroundActivityLastRan`, `delay_time`, `current_time`, `scheduled_time`
  and `rescheduled`. Scheduling evidence cannot establish attestation or
  certificate issuance.

## lockdownd

### IOKit evidence

The user-client exception lists AppleSSMAServicesUserClient, AppleSMCClient,
AppleGasGaugeUpdateUserClient, AppleHPMUserClient, AppleARMIICUserClient,
IOThunderboltFamilyUserClient, AppleAstrisGpioProbeUserClient and IOUserUserClient.
There is no FairPlay entry or `kern.hv_vmm_present` reference.

The sole `IOServiceOpen` loop (`0x100092bec–0x100092c18`) walks a 0xa8-stride
table at `0x1000d6900` for AppleANS2DARTNVMeController, AppleANS3CGv2Controller,
AppleANS3NVMeController and AppleEmbeddedNVMeController. It opens type 0 and
stores the result at +0x10.

The wrappers at `0x1000927a8` and `0x100092870` use that port and a selector
cached at +0x1c. One takes 24 input bytes at `sp+0x18` (u32 pad, u16
`arg0 | 1`, two u32 arguments, zero tail) and returns 4 bytes. The second
takes a caller-owned output buffer and reopens on `0xe00002bd`
(`kIOReturnNoMemory`). These calls appear related to storage or battery services.
Their retry behavior cannot establish a FairPlay selector.

### FairPlay and activation evidence

- `fairplay-client` is 453076874 (`0x1b01678a`). `create_cesm_context`,
  `FairPlayGetHWInfo` and `FairPlayInitContext` identify local initialization.
  `retryFairplay` logs missing or dead contexts. Related paths are
  `/private/var/mobile/Media/iTunes_Control/iTunes` and `/var/mobile/Library/FairPlay/vdpf`.
- Lockdown values near `0x1000a4e00` include `FairPlayID`, `FairPlayGUID`,
  `FairPlayCertificate`, `FairPlayContextID`, `FairPlayRentalClockBias`,
  `DeviceCertificate`, `ActivationState` and `LastActivated`.
  The `com.apple.fairplay` domain includes `RentalBagRequest`, `RentalBagResponse`,
  `RBRequestVersion` and `RentalCheckinAckRequest` / `RentalCheckinAckResponse`
  near clock, time-zone and 24-hour fields.
- MobileActivation imports include `MAEGetActivationStateWithError` and
  `kMAActivationStateActivated` / `kMAActivationStateFactoryActivated`, with
  `com.apple.mobileactivationd.spi` and `com.apple.private.MobileActivation`.
  `GetActivationState`, `ActivationStateAcknowledged`, missing or invalid
  `ActivationRecord`, key and `DeviceCertificate` errors during
  `handle_start_session` / `EnableServiceSSL` distinguish state and session failures.
- `ShouldHactivate` references baseband class, product identity, `hw.model`
  and `lockdown-certtype`. A guest without a baseband may take the non-telephony
  branch. `AllowUnactivatedService`, `USBOnlyService`, `DeveloperModeStatus`
  and brick-state lookup affect service availability. The fallback assumes
  unactivated. `com.apple.mobile.lockdown.requestreactivation` uses the
  notification proxy.

These are observations of Apple binaries. The IOKit bridge neither implements
lockdown activation policy nor handles pairing, escrow, AFC or file relay.
