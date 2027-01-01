# Cellular services

Use [slot and route diagnostics](hardware-radio.md#identifying-the-mobile-data-slot)
before changing settings. A listening socket, a responding modem, a registered
SIM, a working data connection, SMS and two-way voice are separate results.
A request to boot an [installed system](build/phone.md#boot-an-installed-system)
does not authorize preparation, switching engines or changing radio settings.

**Use a separate test Data store and a consenting test line.** A session can
change Messages jobs and preferences, interrupt IMS and miss calls or texts.
Never rely on it for emergency or critical calls. Keep Android profiles,
SIM PINs, firmware and carrier settings intact. Leave SELinux enforcing and
the return path available. Do not stop or reconfigure `rild` or `imsd`.

## Identify the failure

1. In One UI, run `oneios-tool phone sim` and `oneios-tool phone sim esim`.
   Record slot state, registration, the default route and active versus stored
   counts. Verify mobile data and an ordinary call with Wi-Fi off. Keep
   raw `isub`, `telephony.registry`, APNs, traces and config private. Never
   publish ICCIDs, IMSIs, EIDs, numbers, emergency lists or cell identities.
2. If the HAL is suspect, `oneios-tool phone sim probe` reads versions and
   hashes through staged `cellctl`. `--binary FILE` copies a temporary helper
   and removes it afterward. Reserve `--live` for a session with exclusive
   access to the callbacks. It registers response functions and can displace
   another client. `cellctl status` normally refuses while `com.android.phone` runs.
3. Check `oneios-tool phone conf show` and the selected engine. During a
   session the CLI skips unavailable framework dumps. A missing subscription
   list means counts **unknown**. In `oneios-tool phone log` identify the
   transport, then check the next failing stage below.

| Path | What it provides | First evidence |
|---|---|---|
| [Hosted XNU `wifi=cell`](#hosted-uplink-over-mobile-data) | Existing Android uplink presented as joined Wi-Fi | `cell:` verdict and `oneios-net: up` on a modem interface |
| [iKernel IRadio](#base-galaxy-s26-mobile-data-in-ikernel-takeover) | Android data call when the native bridge is off | `ikernel: cell: iradio`, address, `net uplink` and DNS |
| [Native modem](#native-radio-eligibility) | CommCenter via guest IOKit, host QMUX and Qualcomm QRTR | In iKernel require `ikernel: baseband: listening`, then guest QMUX TX **and** RX |
| [Native packet data fallback](#native-packet-data-on-s25-ultra-and-s26-ultra) | Host WDS call when the guest leaves the bearer idle | `pdn: PDN up on rmnet_data7` and `published primary=cellular nameservers=` above zero |

## Native radio eligibility

Both engines require Takeover. `native-cellular=0` overrides even
`s26-cellular=1` and `ONEIOS_IKERNEL_BASEBAND=1`. The environment override
can start a **live modem bridge** and make physically matched S25 and S26 Ultra
phones eligible for WDS. S23 Ultra, S24 Ultra and REDMAGIC also require explicit
`native-cellular=1` for WDS. A simulated baseband or `wifi=cell` excludes it.
`--baseband-socket` can name a path with no listener. Check
`ikernel: baseband: disabled (<reason>)`. The app can show `Off (opt-in)`
while `telemetry.json` retains `disabled`.

[Hosted eligibility](../runtime/xnuhost/src/session/bridges.rs) and
[iKernel WDS eligibility](../runtime/xnuhost/src/ikernel_host/run.rs) check
live hardware. A forced profile, simulator or saved property dump cannot
substitute for it. iKernel can request a bridge on other phones with
`native-cellular=1`, without gaining WDS support.

| Model, device and SoC | iKernel Takeover | Hosted XNU Takeover |
|---|---|---|
| S23 Ultra SM-S918B, dm3q, SM8550 | `native-cellular=1` for WDS | Ineligible |
| S24 Ultra `SM-S928*`, e3q, SM8650 | [Explicit opt-in](#s24-ultra-packet-data-in-ikernel) for WDS | Automatic on SM-S928B only |
| S25 Ultra `SM-S938*`, pa3q, SM8750 | Profile enables bridge and WDS | Profile requests native cellular |
| Base S26 `SM-S942*`, m1q, SM8850 | IRadio by default. No WDS fallback | Automatic |
| S26 Ultra SM-S948B, m3q, SM8850 | [`s26-cellular=1`](#opt-in-native-radio-on-the-galaxy-s26-ultra) for bridge and WDS | Same opt-in, 24B156 only |
| [REDMAGIC 11 Pro+](redmagic.md), NX809J model and device, canoe, SM8850, QTI | `native-cellular=1` for WDS with named or automatic detection | Ineligible |

### S24 Ultra packet data in iKernel

The [S24 Ultra change](https://github.com/akshaynexus/OneiOS/issues/489)
is host-tested. Earlier SM-S928B boots had no active SIM. For an explicitly
authorized radio change on an existing V54 root, follow these steps.

1. With iOS stopped, confirm `oneios-tool phone ikernel status` and
   `oneios-tool phone ikernel prepare-v54 --check`. Follow the
   [stopped-root backup and update procedure](build/v54.md#update-a-stopped-native-v54-root).
   Verify the matching `bin/ikernel` and `bin/xnuhost` and save all affected
   files, including identity, registry, launchd overrides and preferences.
2. Keep `wifi=auto`. Use `oneios-tool phone conf set native-cellular=1`
   or **Switches → Cellular**. On other models use the table above.
3. Recheck the proposed changes. `oneios-tool phone ikernel prepare-v54`
   can create or broadly refresh a root. Run it only for approved changes,
   then repeat the check and `oneios-tool phone preflight`. Stop on unexpected work.
4. [Test separately](#validate-and-return). To disable the bridge, set
   `oneios-tool phone conf set native-cellular=0` and repeat authorized
   preparation. To roll back, restore the prior values with `phone conf set`
   or `oneios-tool phone conf unset native-cellular` if originally absent.
   Restore changed files from verified backups and recheck before booting.

[Native preparation](build/v54.md#native-cellular-migration) and
[launchd policy](https://github.com/akshaynexus/OneiOS/commit/4804d11673fefc96d55f6fcc1b729e7bbc288fd2)
reconcile CommCenter, its mobile helper and on-demand CallKit listeners
both ways. Runtime cleanup edits stale XML entries, leaving unrelated
overrides and binary plists intact. Missing sockets gate the
[radio manager](guest-recovery.md#native-cellular-call-services)
([#319](https://github.com/akshaynexus/OneiOS/issues/319)). Stale jobs
without AppleIPAppender caused 15 CommCenter failures in six minutes on
SM-S928U 0.1.100 ([#423](https://github.com/akshaynexus/OneiOS/issues/423)).
With cellular off expect `baseband: updated launchd cellular jobs (bb=0)`
when corrected and no repeated CommCenter guest faults. Messages migration
restores jobs and seeds only a missing SMS notification marker with the
installed build. Existing preferences survive.

### Opt-in native radio on the Galaxy S26 Ultra

[BlueOutside's S26 Ultra work](https://github.com/BlueOutside/OneiOS-S26U/commit/8d61213ec801843d4fb48c3345998dba81678fc6)
informs the hosted 24B156 descriptor. After worker startup the guest
receives one descriptor with the extra version and scalar fields, without
copied firmware, boot blobs, hardware-tree pointers or a Samsung IMEI read.

For iKernel, use `oneios-tool phone conf set s26-cellular=1` and the
[stopped-root procedure above](#s24-ultra-packet-data-in-ikernel).
`sync-v54` removes the obsolete `ikernel-cell-data` job. `prepare-v54`
also removes its executable, which triggers guest refresh, and synchronizes
two guarded cache changes. CoreTelephony runs the capability query and
SystemStatus reports dual SIM only on success. Stock slot state remains
authoritative. Method-specific instruction context governs matching.
Unknown or ambiguous signatures stay untouched. Ownership markers permit
restore or migration. An owned change with an unverified signature fails.
To disable, set `s26-cellular=0` and reconcile the root before a new session.

On 24C69, [5471fd9b](https://github.com/akshaynexus/OneiOS/commit/5471fd9b)
opened the channel and published two DNS servers in both directions of a
Wi-Fi switch. Safari errors had unresolved strings. Page loads, calls
and subsequent review fixes need confirmation. In a
[separate earlier test](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/cellular.md#L338-L345), a full-service SIM sent and
received SMS with a notification while locked. The second SIM was data-only.
Policy toggles and upgrade migration have host coverage only.

## Native iKernel eUICC boundary (Takeover)

iKernel refuses access to the shared eUICC profile store. AppleBaseband selector `0x41` and its legacy
host request return an unsupported error, and modem info leaves the profile fields clear. The native
QMUX branch denies raw UIM APDUs and ISD-R logical channel selection. It rebuilds both UIM Get Slot
Status replies and Slot Status indications without the shared EID or eUICC flag, preserving the
ordinary slot state and valid protocol and ATR data. UIM extensions above `0x48` are withheld from
the native guest in both directions. The existing provisioning map request (`0x6e`) gets its local
reply and never reaches the modem. The hosted XNU policy is unchanged.

Ordinary registration can still expose a ready line's subscriber identity
to cellular services. `supports_esim=1` describes the stock V54 iPhone.
No independent eUICC or isolated provisioning client is assigned to iOS.
A free logical slot or inactive profile grants no ownership. Guest inventory,
download, install, transfer, enable, disable and deletion remain unavailable.

On a matched SM-S928B or S25 Ultra already in exclusive Takeover,
`oneios-tool phone sim profiles --slot 1` (or `--slot 2`) requests only
GSMA ES10c GetProfilesInfo on the shared host eUICC via a private QMI UIM
logical channel over QRTR. The helper closes it on success or error.
The CLI enforces a 35 s timeout and prints counts without identifiers.
An empty list differs from failure. Leave One UI profiles unchanged.

See [GSMA SGP.22](https://www.gsma.com/solutions-and-impact/technologies/esim/esim-specification/),
[libqmi UIM](https://github.com/linux-mobile-broadband/libqmi/blob/main/data/qmi-service-uim.json)
and [lpac ES10c](https://github.com/estkme-group/lpac/blob/main/euicc/es10c.c).

## Native packet data on S25 Ultra and S26 Ultra

[PR #334](https://github.com/akshaynexus/OneiOS/pull/334) addressed an
MTS SIM with an attach APN but no guest WDS StartNetwork, even after a
Settings toggle. Its contributor reported S25 Ultra Safari and DNS with
Wi-Fi off, before the ownership changes below. On NX809J 0.1.123,
[#642](https://github.com/akshaynexus/OneiOS/issues/642) showed live QMUX
but `primary=cellular nameservers=0` on an inherited Android link.
The current S25 cleanup and NX809J bearer need phone verification.

The [worker](../runtime/bridges/baseband/README.md#native-packet-data-session-ownership)
requires an enabled iKernel bridge and [physical match](#native-radio-eligibility).
`wifi=cell` and `ONEIOS_S25_PDN=0` disable the fallback. It has no iOS-build
allowlist. Guest adaptations still require matching signatures.

### Subscription and ownership

1. The backend owns one PDN per generation. Both guest QMUX proxies
   borrow it. PCI closes and NAS watcher restarts leave it intact.
   Reset or final disconnect joins readers before releasing ownership.
2. Each proxy retries UIM reads at most six times while a present SIM
   starts and can refresh missing identities at BSP activation. Only a
   ready provisioning app maps a physical slot to a GW subscription.
   `ONEIOS_CELL_SLOT=1` or `2` sets the initial slot. S26 Ultra guest
   preferences can change it live. Without selection require a single
   verified card. Never guess between two SIMs.
3. Cache the selected line's attach APN only from TLV `0x10` in a valid
   bound WDS `0x00c6` indication. `0x00a5` reports throughput. On a miss,
   query Get LTE Attach Parameters (`0x0085`) on that subscription before
   using `native-cellular-apn`. This optional fallback accepts up to 100
   ASCII bytes in 1–63 character alphanumeric labels separated by dots.
   Hyphens are allowed internally. Both host and C constructor validate it.
4. [Bind WDS](https://github.com/linux-mobile-broadband/libqmi/blob/main/data/qmi-service-wds.json#L2310-L2320)
   to the [primary or secondary ID](https://github.com/linux-mobile-broadband/libqmi/blob/main/src/libqmi-glib/qmi-enums.h#L229-L245).
   Abort a failed bind. Use a private client for StartNetwork, settings
   and StopNetwork, including on partial failure. Full frames require an
   explicit private `trace_path`, unset in shipping code. Log results and
   errors without APNs or SIM identities.
5. Data-off, radio-off and line changes cancel pending or live calls.
   Radio-off also clears APNs and invalidates mappings. Radio-on refreshes
   UIM through live proxies or on the next open. Wait for fresh mapping.
   Guest StartNetwork takes priority after the host releases mux 8.
   Refuse transfer on StopNetwork failure. Once the guest takes ownership,
   the host stays out for that generation.

### Routing, DNS and cleanup

| Resource | Session contract |
|---|---|
| `rmnet_data7` | Guest success on mux 8 may raise an addressless link. For host calls save ifindex, UP, address, mask and MTU. Reuse a matching active address and refuse a different or dormant one. Preserve later changes and check link identity at cleanup. |
| IPv4 | Add the address, main-table default and priority-30500 rule for traffic bound to this interface with exclusive netlink requests. Remove only acknowledged creations. Failed routing must not advertise connectivity. |
| `NetUplink` | Own unbound traffic in table 208 and prefer Wi-Fi. Match session `pdn-dns.state` by interface and address before publishing `uplink.state` and `resolv.conf`. Use Wi-Fi DNS while primary. Never invent missing DNS. The worker removes only its unchanged sidecar. |
| Guest | Share `pdp_ip0` address and mask across processes. Ignore late deletion of a previous address. Retire stale state on data-off, radio-off or line change. Publish NECP cellular TCP metadata only for verified owner, peer and unique source. Keep Wi-Fi-only WebKit QUIC policy. |
| Helpers | Private process groups keep the supervisor from reaping `NetUplink` child status. Propagate real command failures. |

## Base Galaxy S26 mobile data in iKernel Takeover

[Report 68](https://github.com/akshaynexus/OneiOS/issues/474) on SM-S942W,
24B156, runtime 0.1.111 showed LTE-CA home registration, −109 dBm (one bar),
`data calls 0` and `primary=none`. With `system_server` and `com.android.phone`
stopped, no framework client had configured the link. Before the first
`radioStateChanged` indication, the old client printed `radio unavailable`
by default. It now reports registered or unreported.

With `cell-iradio=1` and the native bridge off, the [worker](../runtime/xnuhost/src/ikernel_host/cell_link.rs)
runs once. The [planner](../runtime/bridges/cell/src/data.rs) reuses an
active call or requests one default internet call for a ready SIM registered
at home on GSM, UMTS, LTE, LTE-CA or NR. It skips roaming, locked, absent
or unregistered SIMs. A `setupDataCall ... refused: cause N` reply can
indicate carrier rejection of the empty default APN. `ONEIOS_CELL_APN`
supplies an explicit APN. `ONEIOS_CELL_DATA=0` keeps the client read-only.
`cell-iradio=0` disables it.

For a new call the worker configures link, IPv4 and any valid MTU
(576–9,000) on a validated `rmnet_data*`.
For an existing bearer the worker claims no address. `NetUplink` matches
the live name and IP before using a queued update for table 208 and DNS. It refuses IPv6-only
bearers without framework CLAT. Check `ikernel: cell: data: rmnet_dataN`,
`primary=rmnet_dataN` and DNS. The host route alone supplies no carrier
bars. Close wakes waiting requests, deactivates owned calls and removes only
the address added. Require `taken back` and working One UI data. This fix
has host coverage only.

## Hosted uplink over mobile data

For existing IPv4 service without native cellular, `wifi=cell` presents
`OneiOS uplink` as open and joined on `en0`. iOS uses DHCP, a DNS relay and
[a TAP with IPv4 NAT](../runtime/bridges/net/oneios-net.sh). It loses real
Wi-Fi access and treats traffic as Wi-Fi, without cellular data-saving
policy. Raw IP rmnet needs no Ethernet header. CID survival after zygote
stops and IPv6-only 464XLAT availability remain carrier-dependent.

1. With a working mobile default route, no Wi-Fi address and `wifi=auto`,
   use `oneios-tool phone conf set wifi-cell-if-no-wifi=1` for an approved
   fallback test. The setting overrides `ONEIOS_WIFI_CELL_IF_NO_WIFI` and
   leaves the chip available on future Wi-Fi-connected starts. Automatic
   fallback is off by default on S24 Ultra. Native cellular takes precedence.
2. If authorized, `oneios-tool phone conf set cell-iradio=1` overrides
   `ONEIOS_CELL_IRADIO` and requests HAL status in this mode. Hosted XNU
   refreshes state for up to 1.5 s. It does not start the base S26 iKernel
   data worker.
3. Check `net:` for the initial addresses, `wifi:` for selection, `cell:`
   for slot and route, optional `cell: iradio` and
   `oneios-net: up: oneios0 192.168.77.1/24 -> rmnet_dataN`. Confirm actual
   traffic. The S24 Ultra hosted test still needs a subscribed phone.
4. After return verify NAT and policy cleanup by selector. Restore saved
   settings or unset previously absent keys. Never remove netd rules by
   priority alone.

### Android radio ABI and limits

The [SM-S928B inventory](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/cellular.md#L59-L77) used S928BXXS6EZJ1, Android 17,
SDK 37, vendor 34. Both DSDS slots were absent and radio power was on.
One UI had six stored eSIM records among 16 subscriptions, none active.
Samsung's LPA handled the enabled eUICC (`tsds2`), with Google's also
running. The framework, IMS apps, `UiccController` and LPAs disappear when
zygote stops. Init retains `imsd` and Samsung `/vendor/bin/hw/rild`
(`ril-daemon`, radio, `u:r:rild:s0`, NET_ADMIN/NET_RAW). Qualcomm `qcrild`,
`netmgrd` and `dataqti` were dummies. Kernel support included `AF_QIPCRTR`,
`/dev/tun`, `/dev/net/tun` and `rmnet_data0..13` over `rmnet_ipa0`.
Netd used table 1000 + ifindex (wlan0 44 → 1044).

KernelSU could look up Binder HALs under enforcing SELinux. Callback
permission needs a separate check. The [frozen AIDL v2 client](../runtime/bridges/cell/src/iradio.rs)
uses these live GET_HASH matches from SM-S928B.

| Interface | SHA-1 |
|---|---|
| `IRadioModem` | `09927560afccc75a063944fbbab3af48099261ca` |
| `IRadioSim` | `4f348cc7aca716cc41c09ea95895c4b261231035` |
| `IRadioNetwork` | `1b6608f238bd0b1c642df315621a7b605eafc883` |
| `IRadioData` | `cb458326b02e0e87143f24118543e8cc7d6a9e8e` |
| `IRadioConfig/default` | `0be135cf3de9586d6aab5b8cb6af0ba425431743` |

Both slots expose modem, SIM, network, data, messaging, voice, SAP and
Samsung extensions. [RadioClient](../runtime/bridges/cell/src/client.rs)
uses eight callback objects for modem, SIM, network and data, condition
variables, `*_ACK_EXP` acknowledgements and `setResponseFunctions(null, null)`
on close. Card status retains identifier presence, slot map and MEP mode.
Registration skips CellIdentity. [onecell-parse](../runtime/bridges/cell/parse/src/lib.rs)
shares property, subscription, registry and IPv4 route parsing without I/O.
It recognizes rmnet, ccmni, their `v4-` variants, `seth_` and the declared prefix.

This client offers no PIN/subscription UI or SMS handoff. IMS may lapse
and unacknowledged `newSms` PDUs may be lost or repeated. A future handoff
would require `acknowledgeLastIncomingGsmSms` and provider integration.
A parallel Ethernet `en1` would need a virtio-net guest driver and tree
node, DHCP and tested service order while `en0` is joined.
[24B156 status-bar selectors](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/cellular.md#L161-L175) in `STTelephonyStateProvider`
and `STTelephonyStatusDomainDataProvider` indicate where an IRadio status
bridge could feed per-slot state. They do not implement Settings XPC,
Apple/carrier entitlements or activation. IMEI identity is independent.

<a id="2-what-ios-27-needs-24a446--24b156-f-unless-marked"></a>

## Guest baseband contract

On 24A446 and 24B156, `_LimitLoadToDeviceTree` selects one of two jobs
with the same CommCenter label and binary. Without `/baseband` the hosted
baseline runs `CommCenter-noncellular`. The cellular job adds
`com.apple.CellularPlanDaemon.xpc` and `commcenter.carrierspace`. Its stack
uses AppleBaseband PCI IPC, AppleIPAppender, QMI, ARI, BBUpdater and
`pdp_ip0..9`. On 24B156, missing AppleIPAppender caused a null PDP helper
before QMUX open. iKernel exposes a type-0 user client and general-interest
subscription. Apple filter offload returns `kIOReturnUnsupported`.

### Experimental hosted XNU

The [board check](../runtime/xnuhost/src/session/board.rs) requires the
[matched profile](#native-radio-eligibility), Android 17, bridges enabled,
`system_server` stopped, `wifi` other than `cell` and an iPhone18,2
24A446 or 24B156 image (S26 Ultra only 24B156). Use a matching kernel
with `oneios-baseband-abi-v1` and no conflicting AppleBaseband kext.
An unset request falls back if ineligible. A positive request, including
the S25 Ultra profile default, fails on unmet requirements. The host
strips supplied `oneios-native-cellular=` boot arguments before selection.

The [guest driver](../kernel/patches/oneios-hosted/baseband/) and host
adapter handle QMUX over QRTR, raw rmnet IP, SMS and call audio. Hosted
data requires an already-up vendor link. The backend bounds input, drops
retired callbacks and clears call routing on return without changing link
flags, offloads or sysctls. `ril.cs_svc=0` warns of IMS-only
service. CS DialCall may return `0x005a` and StartNetworkInterface may
return `0x000e` while `imsd` holds the IMS PDN.
S24 mapping, voice and texts still require a phone. A separate 24A446
BBUpdater transport failure remains unresolved.

[ASoftware v0.1.8](https://github.com/alpersamur3/asoft-ios-android/releases/tag/v0.1.8)
reported calls, SMS, data and partial sound on one rooted S25 Ultra.
OneiOS adapted the [hosted source](https://github.com/alpersamur3/asoft-hosted/tree/f3af69576aff59c8b54058586c95236e7c290244).
No private release binary is used.

### Hosted model and interface matching

On the [24B156 trial](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/cellular.md#L353-L359) `OneiOSAP` failed
`TelephonyUtilParseHardwareModel` and selected `NoBBRadioModule`.
`V54AP` reached Searching but enabled AVGestalt's webcam entry, preventing
VirtualAudio, speaker and haptics. The [loader default](../runtime/loader/src/machine.rs)
`ONEIOSV54AP` gives MobileGestalt `/product unique-model`. Telephony reads
`V`, 54, `AP`, release 2. CMCapture opens hosted patch 0088's uppercase
`ONEIOSV54` link to V54. Neither 41-row Gestalt table recognizes that name.

Telephony accepts up to 31 ASCII characters. From the end, strip non-digit
suffix characters, parse a required digit run and retain its preceding
letter. Release types are DEV 1, AP 2, SIM 3, FPGA 4, otherwise 5.
`camera-model` further limits names to 3–15 alphanumerics ending in AP.
Check `Successfully set the hardware model info`, camera tables and
the absence of a webcam subport. Require S24 Ultra A/B phone evidence
for camera, audio, haptics, `frame:`, `touch:` and `thermal:` before release.

A `locationd` platform open, 14 published interfaces and 10 PDP devices
still left that trial at link 0, stage 0. Look for `off:` with no host
channel, duplicate class or failed registration, then for a **CommCenter**
interface open. The hosted ABI was traced on 24A446. On 24B156
`IOABPClass::start_nl` matches `AppleBasebandPCIInterface` by
`ABPInterfaceProtocol`. Absent `ABPInterfaceUnit` still matches unit 0 via
`compareProperty`. No `IOUserClientClass` string appeared in libIOABP.
Verify `newUserClient` and selector behavior independently.

### Native Preboot across iOS 27 updates

`BootControllerLegacy::prepare` checks the Mav25 directory before power-on.
MSU type 1 reads `/chosen/asmb lp-nsih` then `/chosen boot-manifest-hash`.
For iPhone18,2 V54AP iOS 27 with a baseband socket, [iKernel](../runtime/ikernel/src/baseband.rs)
creates `oneios-boot.manifest` before launchd under
`/private/preboot/<96 uppercase hex>/usr/local/standalone/firmware/Baseband/Mav25`.
It records the staged 24-series build, registry SHA-384, OBB1/QRTR, Android
ownership and firmware version. The manifest SHA-384 supplies both directory
key and 48-byte DeviceTree property. Reverting builds reuses a matching
manifest. No Apple firmware or signatures are added.

Existing nonzero hashes and policy take precedence. Invalid versions
(including the old `1.50.01` placeholder), conflicting files and symlinks
block publication. Check [firmware identity sync](https://github.com/akshaynexus/OneiOS/commit/94ce435a)
if stale. Restoring `bin/ikernel` on a previously synced root reverts
publication. An unused local manifest can remain.

### Boot 34 power-on and retries

On 24B156, selector `0x17` reads manager state. Values 0–2 imply unclean
shutdown, so fresh sessions begin stopped (3, `finishStop_sync`).
Replacement tasks see the last write. Selector `0x01` requires one scalar,
0 for power-off and 1 for power-on. Neither changes Android modem power.

A low-power reply clears the task's power acknowledgement. Replacement
tasks cannot inherit it. Startup needs both an acknowledged request and
live NAS, in either order. Coalesce retries only for the same task, proxy,
confirmed online reply and live link. Explicit controls still reach the host.
Initial down and first AMSS reports preserve `bootstage`.

Registration retains wake and provider ports and supplies a notifier send
right per callback. Queue modem transitions in order even before registration
reply copyout. Removing a registration discards only its events. Battery
updates can still coalesce. Late listeners and normal NAS changes must
never synthesize an ABP error (`0xe3ff8100`).

### Host-managed modem startup

24B156's BBUpdater expects Apple boot assets after power-on. The
[ASoftware 24A446 reference](https://github.com/alpersamur3/asoft-hosted/blob/1fdda34971a6e85e234e20c5048365165d9d9fed/engine/runtime/xnuhost/src/config.c#L739-L743)
identifies the ownership decision. iKernel validates 24B156 and 24C69
layouts independently.

1. The [private NAS client](../runtime/bridges/baseband/README.md#discovery-and-guest-clients)
   gets 300 ms to validate transaction, result and network status in a
   Get Serving System reply. Expect `native QMUX1 startup NAS serving`.
   Searching with no subscription is valid. Late private replies never
   enter guest queues.
2. A fresh physical response can append `QMI1` to the eight-byte OBB1
   state. A cached link, simulation or power acknowledgement alone cannot.
   ModemInfo bit 7 requires a known registration sample for a single ready
   line. Ambiguity must not revive stale carrier or default-line state.
3. Only the iPhone18,2 CommCenter child with a manifest, matching cache UUID,
   verified policy digest and pristine private data can initialize its
   process-local `capabilities::abs::shouldBoot()` cache to false before
   dyld. Unknown layouts retain guest startup. Instructions and disk files
   stay unchanged. The bridge waits up to 500 ms for power and one second
   for the modem. Require `CommCenter using Android-managed firmware (live QMI)`.
4. Check `PCI CommCenter read bootstage=3`. A property lookup need not
   open PCI control (kind 1). Expect `kind=2 iface=4` or `5`,
   `opens qmux1` or `opens qmux2`, guest TX, RX and guest delivery
   (`rx iface=4` for QMUX1). Private NAS exchanges do not count.

The [PCI contract](port-handoff/baseband-transport.md) retains aliases and
client classes. Only the open handle may start, abort, transfer or close.
Close drops queued frames and completes reads with `kIOReturnAborted`.
Socket loss retires channels and unsent traffic, fails reads with
`kIOReturnIPCError` and requires new opens. The same-UID OBB1 link has
no per-direction or per-write modem acknowledgement. Platform selectors
`0x00`, `0x03` and `0x06` return `kIOReturnUnsupported` without reset
events. Firmware-download interfaces stay blocked.

### S24 Ultra transport evidence

| SM-S928B trial | Furthest observed stage |
|---|---|
| [24B156 Boots 23–26](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/cellular.md#L98-L128) | Platform power and appender opens. [Shared listeners](https://github.com/akshaynexus/OneiOS/commit/592e89c96dc86e89f049bfab81bea4515b996362) queued six startup and three late callbacks. Jetsam stopped CommCenter with TX/RX zero. |
| [28](https://github.com/akshaynexus/OneiOS/commit/111ff45b13376e116d877e25dcd41a96c108b083) and [31](https://github.com/akshaynexus/OneiOS/commit/b6ec246bcd2168c9244e117e8fee0ea66e70d0ac) | NAS in 46 and 33 ms, six startup callbacks, no guest PCI. Logs lacked the power scalar. |
| [33](https://github.com/akshaynexus/OneiOS/commit/7fa0230cee0cf8c121356d9436d6b5388360c7f6) | Manager 3 → 0 → 1 after 90.061 s. No power-on in four minutes. |
| [34](https://github.com/akshaynexus/OneiOS/commit/00339f0dcac2ac8fd3c43505bb1e3fca88d741f3) and [35](https://github.com/akshaynexus/OneiOS/commit/2e49271e) | Preboot allowed power-on at 299 ms, NAS 11 ms later, 12 callbacks. 15 requests in 1.215 s became one host request on retry. State 1 at 90.023 and 90.067 s respectively, no guest PCI. |
| [36](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/cellular.md#L661-L686) | NAS 2 (searching), firmware handoff and QMUX1 open 70 ms after manager start. No guest traffic, `callservicesd` abort and 160 reset requests over 805 s before the [completion fix](https://github.com/akshaynexus/OneiOS/commit/22dd3c7fc7a8868f788810f766ea2b560bca03e9). |
| [37](port-handoff/qmux-lifetime.md) | Bidirectional QMUX but 1,697 reset requests, 1,693 private starts and 399 drops. PCI closes amplified retries. Initial trigger unresolved. |
| [38](port-handoff/esim-settings.md) | Over 30 min, one private start, both channels opened once, no live drops or resets. Channel 4 reached 1,024 RX and 568 TX. Twelve unsupported resets after return began. Warning cleared. No SIM, `guest_qmux=bidirectional` and `add_esim=blocked`. |
| [24C69](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/cellular.md#L549-L585) | A 24B156-only gate left a zero digest and `Baseband Firmware Path Not Found`. After per-build Preboot, health passed, QMUX1 reached 256 RX/223 TX and QMUX2 290 RX/256 TX. [Repeat](https://github.com/akshaynexus/OneiOS/commit/7b56d29dbcf96421fd9d626ff00a44402dea8f9b) reached 287 RX/256 TX on QMUX1, initial QMUX2 send only. Both had zero startup, crash and ping failures and no SIM. |

## Validate and return

Host fixtures cover parsing, redaction, callbacks, ownership, failure
cleanup and routing. Run from the repository root with the runtime
dependencies available.

```sh
cargo test --locked --manifest-path tools/oneios-tool/Cargo.toml -p oneios-phone sim
cargo test --locked --manifest-path runtime/Cargo.toml -p onecell -p onecell-parse
cargo test --locked --manifest-path runtime/Cargo.toml -p onebridges -p xnuhost --lib baseband
runtime/ikernel/test-host.sh baseband::tests:: -- --test-threads=1
sh runtime/tests/pdn.sh
```

For an authorized phone test, record model, build, engine and selected
slot. Use the same line before, during and after the session.

1. Save Android link flags, addresses, MTU, routes and policy rules
   privately. Check the [installed boot path](build/phone.md#boot-an-installed-system).
2. Verify transport, registration, carrier display and actual service
   separately. With Wi-Fi off, check DNS and load a fresh Safari page.
   Exercise data off/on and both Wi-Fi transitions.
3. Test ordinary SMS in both directions, including a locked notification.
   Verify incoming ringing, outgoing and incoming answer, two-way speech
   and hangup with a consenting test handset. Check [call routing](../runtime/bridges/baseband/README.md#native-call-notifications).
4. Run `oneios-tool phone return`. Require session closure and, for host
   WDS, `pdn: host bearer released`. Compare link and routing state, verify
   Android audio and retest mobile data and an ordinary call in One UI.
   Check restart and early exit separately. On failure restore the
   pre-test configuration and matching binaries before further attempts.
