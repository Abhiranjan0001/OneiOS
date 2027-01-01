# Hosted patches 0118–0139

[Patch index](README.md) · [Series order](series) · [Original December 2026 records](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/kernel/patches/oneios-hosted/notes-later.md)

The series determines application order. In particular 0133 follows 0125. Use
[host profiles](../../../tools/oneios-tool/crates/oneios-phone/src/host.rs) for device
defaults and [device results](../../../README.md#devices) for current validation.

## GPU and power clients (0119, 0120)

### Escaped AGX open

On 27.2.1, backboardd's shader-graph compiler (`DG::GenerateFunctionDigraph`,
`E5DB::GetE5FunctionInformation`, `DG::AddTensorLabel`) used an unsupported accelerator
open. Only `0x41476e23` coincided with both observed exits. The first exit was immediate
and the second followed in 298 ms. The compiler had a nil connection, `0x41476e20` in two
registers and a translation fault (ESR `0x9200000f`). RunningBoard then killed SpringBoard
and widgets, restarting the cycle.

0119 retries **only** an `AGXAccelerator` open returning `kIOReturnUnsupported` with no client
and type `0x41476e20`–`0x41476e23`. It asks the same service for `0x4149` and returns that
result, providing OneiOS's `AGXDeviceUserClient` with its own semantics. The first success
for the table row produces `oneios-gpu-open-answer:`. Check `oneios-gpu-open:` for the
final status. `oneios-gpu-open-answer=0` restores the original refusal.

Keep all other answers intact. The plug-in branches on the unsupported result for progress
markers and 0039 text rows. Neither [0111's role client](notes-compatibility.md) nor
`0x4148` and `0x4149` use the retry. [Host fixtures](gpu/tests/test_open_answer.c)
check all `0x4147xxxx` values, neighboring types, wider samples and the crash-log cases.

### Root-domain notifications

`IORegisterForSystemPower` failed for `MobileSafari` and `com.apple.Safari` in the
24B156 guest, so the browser missed power and thermal notifications. 0120 publishes
`NativeSandboxGrantProcess` beside `RootDomainUserClient` before `registerService()`,
limited to `backboardd`, `SpringBoard`, `MobileSafari` and `com.apple.Safari`.

This is a sandbox exception. 0033 compares each name exactly against `proc_selfname`
(up to 16 characters) and skips the MACF open check on service and client for a match.
Other opens retain the normal decision. [Userland policy](../../../docs/userland.md)
covers the service audit. Host checks verify placement, gating and lengths. On the phone
check for successful notices and no `IOUC RootDomainUserClient failed MACF` for these clients.

## Service add-ons on existing Data (0121)

Use the [sapd guide](../../../docs/sapd.md) for an authorized service update. A new seed
can reset Data. The add-on path preserves existing Data and leaves the sealed OS and
launchd cache untouched. Keep a [verified sidecar and trust backup](../../../docs/build/session.md)
and merge changes into the current sidecar. Building an add-on does not stage it.

### Valid service records

Paths are relative to the `NGPUADD2` root. The [builder](../../../tools/oneios-tool/crates/oneios-ios/src/addon.rs)
rejects duplicate paths, traversal, absolute names, unrecognized components and unsafe
modes. It checks signed arm64e helper slices and emits their CDHashes in `OUTPUT.cdhashes`.

| Path | Mode and content |
|---|---|
| `oneios/services.d/NAME.conf` | 0644, nonempty |
| `oneios/enabled/NAME` | 0644, empty |
| `oneios/bin/oneios-init`, `oneios/bin/oneios-oslog` | 0755, nonempty. No other bin entries. |
| Regular files under `oneios/sapd/` | 0644 or 0755, validated path components |

1. The kernel checks paths, modes and sizes before the first write. `native_gpu_addon_install`
   writes under `/private/var/ngpu`, checking service parents with `VNODE_LOOKUP_NOFOLLOW`
   before and after directory creation. Existing symlinks or nondirectories must fail.
2. After a complete install, prune missing enabled markers **only** in the add-on's upper
   directory. Service write errors, unreadable marker state, overflow or unlink failure
   suppress service mounts. `oneios-service-addon=0` disables mounts, leaving prior Data
   contents in place.
3. Only populated `services.d`, `enabled`, `bin` and `sapd` directories receive independent
   read-only bindfs unions from `/private/var/ngpu/oneios` over `/private/var/oneios`.
   Either helper can trigger the bin mount. Lower services, binaries and markers remain
   visible. `oneios-init` still requires root-owned configuration without group/world writes.
   [0090](notes-services.md) selects `addons/` and `camera/` independently.

### Packaging and verification

- `oneios-tool image sapd-patch` uses `--no-launchd --addon OUT --merge EXISTING` for an
  existing sidecar. It replaces the kit's own entries and retains unrelated files.
  `--service-manager FILE` overrides `out/userland/helpers/oneios-init`. A missing default
  is an error. Use `--no-service-manager` only if a manager is already available. It
  preserves any merged manager.
- A sibling `oneios-oslog` adds its own config and marker (`bootstrap=1`).
  `--disable-sapd` keeps the payload and configuration but omits markers for sapd and its
  bundled `anisetted` and `fairplayd` helpers. The oslog marker is independent. Inspect
  lower-store markers too. The general `oneios-tool ios addon OUT --service-tree TREE`
  accepts the same namespace.
- On an authorized deployment, `oneios-tool phone addon FILE` stages the sidecar and merges
  its CDHashes into owner trust. Inspect each expected `oneios-service-addon:` mount and
  confirm the intended services start once. Restore both saved files with
  `oneios-tool phone manifest BACKUP_DIR --stage` if rollback is needed.

The S24 Ultra 24B156 run on 6 December 2026 showed stage 5/status 0 on all four mounts.
`oneios-init` started sapd and oslog after `TASK_BOOTSTRAP_PORT` arrived, with Metal and
camera mounts intact. Host fixtures separately cover malformed or truncated records,
duplicate entries, signature checks, helper discovery, merges and lower-store coexistence.

## Guest upgrades and migration (0122, 0123, 0131)

**AirTraffic stalled loading AirFair.** The migration wrapper used synchronous Mach calls
without deadlines. `oneios-airfair-deadline=1` adds 30 s per untimed IPC phase only in
`com.apple.migrationpluginwrapper`. The kernel fallback is off. Profiles including S24 Ultra
supply 1. Existing deadlines and other calls stay unchanged. Matching requires the message
ID and both byte counts because IDs are local to a server.

| MIG ID | Send | Receive |
|---|---:|---:|
| 1200 | 64 | 220 |
| 1201 | 164 | 44 |
| 1202 | 84 | 80 |
| 1203 | 24 | 60 |

An interrupted receive retries with the same ID and receive size, no send and zero send
size. A responsive server returns normally. A stalled phase returns the Mach timeout.
The [S24 Ultra upgrade from 24A446 to 24B156](../../../docs/migration-24b156-2026-12-04.md)
applied the deadline to 1203. AirTraffic finished in 61 s and Data migration in 479 s.

**Missing stock apps.** A mounted read-only `/Applications` view left Safari, Camera and
App Store as demoted placeholders. Use the
[system app workflow](../../../docs/build/session.md#system-apps-after-an-ios-upgrade)
to distinguish upgrade preparation from registration repair.

| `oneios-app-stage` | Effect |
|---|---|
| 1 | Prepare a writable copy from the running OS before launchd. Publish `/private/var/staged_system_apps` only after copying. Keep an existing destination. Interrupted work remains private and version-specific. |
| 2 | After confirming the stock app view mounted, remove per-user and system-content LaunchServices caches so visible bundles can register again. |

Mode 2 removed two caches on an existing S24 Ultra 24B156 store. iOS logged registration
for all three apps. The original check left pre-upgrade preparation and launching those
apps unverified.

**Incoming SMS counted but silent.** On 24A446 Messages stored an SMS and updated the badge
without a banner or sound. The seed marked general migration complete, so MessagesDataMigrator
never recorded `kIMDPersistenceLastBuild`. IMDPersistence also requires that value to match
`ProductBuildVersion` before notifications.

0131 runs only for `oneios-native-cellular=1` before launchd and cfprefsd. It reads
`SystemVersion.plist` and adds the build to mobile's `com.apple.imdsmsrecordstore.plist`
(501:501, 0600) if absent, an empty 42-byte binary dictionary or an XML dictionary lacking
the key. It leaves unreadable files, existing keys including other builds, and populated
binary plists alone. Check `oneios-cellular-messages:` for the decision.

## Data and container compatibility (0127, 0129)

[0022](keystore/README.md) stores protection classes in extended attributes. **The hosted
Data volume lacks hardware-backed per-file encryption.** User-visible flags and compatibility
successes do not provide that protection. Preserve host storage safeguards.

0127 is a clean-room implementation based on XNU's APSL VFS sources. It requires
`owner-dataprotect` (default 1), writable APFS and a clear mount `MNT_CPROTECT`. Read-only
and genuinely protected volumes keep their native behavior.

| Request | Hosted behavior |
|---|---|
| Raw lookup | `VNOP_LOOKUP` temporarily clears `CN_RAW_ENCRYPTED`, restoring it for cross-mount symlinks. Resource fork lookup skips `NS_GETRAWENCRYPTED`. |
| `vn_open_auth` | Clear raw flags across create, compound open and open. `FENCRYPTED` must not reach `vn_read` as `IO_ENCRYPTED`. |
| `APFSIOC_VOLUME_CLASSKB_OP` | Command `0x80284a5a` (`_IOW('J', 90, …)`), 40-byte payload. Operation 5, `WAIT_UNLOCKED`, succeeds. Operation 4, `WAIT_LOCKED`, and other requests return `ENOTSUP`. |
| `F_ASSERT_BG_ACCESS`, `F_RELEASE_BG_ACCESS` | Succeed only after platform-binary, vnode, regular-file, read-authorization and `copyin` checks. |

On 24B156, `containermanagerd_system` returned BSD 381 errno 45 and 26 daemons reported
missing system container paths. The user-mounted Data volume lacked system flags and
`/private/var/tmp`. SQLite temporary directory checks in `akd` found `EPERM` under mobile
and `ENOENT` under `/var/tmp`.

0129 derives from `emiliauh/OneiOS` `10fc36d8d9` (upstream 0127).
`oneios-container-fix=1` is experimental and off in the kernel by default.

- Marks the verified writable APFS `/private/var` mount `MNTK_SYSTEM | MNTK_SYSTEMDATA`,
  exposing `MNT_EXT_ROOT_DATA_VOL` (1) through `f_flags_ext` and `ATTR_VOL_MOUNTEXTFLAGS`.
- With `owner-dataprotect=1`, `oneios_cp_emul_visflags` reports `MNT_CPROTECT` through
  32/64-bit statfs, `VFS_CTL_STATFS64` and `ATTR_VOL_MOUNTFLAGS`. It leaves `mp->mnt_flag`
  clear for APFS and 0127.
- Ensures `mobile`, `mobile/tmp`, `containers/{Bundle,Data,Data/System,Shared,Shared/SystemGroup,Temp}`
  and `keybags` exist without changing existing containers. Normalizes `/private/var/tmp` to
  root 01777. New keybags use 0700, Bundle 33:33 and mobile directories 501:501.
- The separate `oneios-mac-syscall:` diagnostic checks `ENOTSUP` before evaluating arguments,
  then records policy, call, process and stage up to 32 times per boot. `oneios-mac-enotsup=0`
  disables it. See [container tests](tests/test_container_fix.c).

## Boot arguments and workload controls (0125, 0126, 0130, 0133)

[0125 and 0126](https://github.com/DriftCore647/OneiOS-S25-Ultra/commit/2c07baaf9b9b4c6682d9db0b2d1648ab2d9b14d6)
adapt S25 Ultra work. The original 1,024-byte command line left little room for device
exclusions such as `biomed` (86–99% CPU on SM-S938) and `modelcatalogd`.

- **0125.** `oneios-disable-jobs-add=LABEL,…` uses a 512-byte input and appends to the
  selected 1,024-byte disable list. An empty or `-` base takes just the additions. Skip
  empty names and stop at the first label that cannot fit whole. Check `oneios-jobs:` for
  the added count. See [tests](tests/test_jobs_add.c) and [0133 camera precedence](notes-overhead.md).
- **0130.** Hosted `BOOT_LINE_LENGTH=4096` includes the NUL. `struct boot_args` is `0x1080`
  bytes, `bootFlags` at `0x1070` and `memSizeActual` at `0x1078`. Assembly offsets, sysctl,
  stackshots and IONVRAM take sizes from the header. Per-option bounds still apply.
  [xnuhost](../../../runtime/xnuhost/src/session/board.rs) selects `BootRequest::long_boot_args`
  by the exported `oneios_boot_line_length` symbol unless legacy layout is requested.
  On an older 1,024-byte kernel `fit_old_kernel` drops whole labels from the tail of the
  **last** additions list and logs which jobs stay on. If still too long, boot fails.
  Loader fixtures cover 608-, 1,024- and 4,096-byte layouts.
- **0126.** `oneios-reusable-keep=1` retains mappings on the first `MADV_FREE_REUSABLE`
  transition but updates the reusable attribute and ledger. The VM can clear its dirty bit,
  so pmap conservatively reports modified on disconnect to preserve writes during pageout.
  This can use more compressor space. A later write may still count as reusable until
  explicit reuse or unmap. [0116](notes-compatibility.md) still handles `MADV_FREE`
  and both forms with the default 0. Compare `oneios-perf: 0126:`, refmod, resident and
  compressed memory and frame intervals under the same S25 Ultra workload and pressure.

## Display notifications and KeyStore (0128)

Adapted from `brunostjohn/ios-on-switch-lmao` under `BSD-2-Clause-Patent`. The display
portion comes from `SwitchRelbufInfo.h` and `NativeLegacyDisplay.cpp` (`e4b1b52919`,
`a7bb323b42`). [KeyStore](keystore/README.md) covers `AKSSelectors.h` and
`NativeKeyStoreEvents.cpp` (`9f681c3358`), current staged selectors, UUIDs, first-unlock
latch and asynchronous wake-port ownership.

`oneios-display-relbuf=1` enables 24B156 `IOMobileFramebufferRelbufInfo`. After
`completeCurrentSwap()` a lock-free five-word callback carries swap ID, time 1 low/high,
time 2 low/high via `sendAsyncResult64WithOptions` with `kIOUserNotifyOptionCanDrop`.
Use notification type 7 and `EnableNotifications` selector 72. On arm64e, guard port,
enable and close/free hooks in `IOUserClient.cpp` before dereferences to preserve PAC
vtable integrity. Check `oneios-display: relbuf_info enabled` and `SupportRelbufInfoCb=1`.
[Host fixtures](display/tests/test_relbuf_info.cpp) cover the ABI. Keep the default off
until an S24 Ultra A/B compares `frame:`, `touch:` and `thermal:`.

## Launch constraints (0134)

24C69 AMFI imports `launch_constraint_data_is_exec`,
`launch_constraint_data_caller_is_platform` and `launch_constraint_data_caller_is_launchd`.
Without the exports the collection cannot bind AMFI. The hosted port of the
[Gunyah patch](../../native-vm/gunyah/oneios/oneos-gunyah-launch-constraint-data.patch)
keeps `launch_type` at offset zero for 24A446 and 24B156. `posix_spawn` and `execve` set
`IMGPF2_CALLER_PLATFORM` and `IMGPF2_CALLER_LAUNCHD`. `mac_proc_check_launch_constraints`
populates the three values. The 24C69 `ded473287616` host audit paired 2,712 imports with
666 valid stubs and zero failures. See [prelink details](../../prelink/README.md#amfi-and-launch-constraints).

## Guest power-off and restart (0132, 0135)

[Galaxy S26 Ultra issue 459](https://github.com/akshaynexus/OneiOS/issues/459) showed
SpringBoard requesting power-off (`reboot(2)` flags `0x8`). Launchd quiesced, Data unmounted
and the console reached `CPU halted`. One core stayed busy until the 30 s watchdog fired,
causing a panic and exit 4. ARM64 prints that message **before** `PEHaltRestart`. A hosted
board without `PE_halt_restart` could return −1 and spin.

- 0132 skips final forced unmount only for exactly `RB_HALT` and an authorized, verified
  read-only block root (`MNT_ROOTFS | MNT_RDONLY`). The host discards that disk on exit.
  Process Data and other mounts normally. Restart, update, delayed, panic, quick and
  no-sync paths retain the normal sweep.
- 0135 calls `hosted_halt` after `handlePlatformHaltRestart` returns, keeping the watchdog
  armed through driver notifications and power-management quiescence. Restart reports
  `XH_HALT_RESTART`, power-off including UPS delay reports `XH_HALT_OFF`. Panic callouts
  and panic reboot fallback bypass this branch.

24B156/24C69 compile checks and a mocked harness covered stalls and panic restarts.
After final unmount, device proof requires `reason 0, code 0` and `exit 0` for power-off.
A guest restart outside a return request should report `reason 1, code 0` and
`the guest asked for a restart: starting again`. See [exit handling](../../../docs/booter-options.md#shutdown-and-exit-codes).

## Guest identity and store integration (0118, 0124, 0136–0139)

The [software service](fairplay/README.md) is enabled by default in this branch.
`oneios-fairplay=0` disables it. The service provides local compatibility and diagnostic
responses. It supplies no Apple-issued attestation, purchase authorization or playback
license. Consult the service reference for client classes, measured wire formats, unverified
operation assignments and startup self-tests.

- On the first 24B156 run the Data service was absent from the registry at late start,
  triggering a constant identity fallback. The device-tree `/arm-io/data-store` lookup now
  precedes service discovery. Check for a Data-derived identity and treat fallback as a
  failure of per-store identity. A separate S24 Ultra report observed `adid` using selector
  100 with a 144-byte in/out frame and `ADIProvisioningEnd` error −43004. Catalog or Weather
  access alone cannot verify account provisioning.
- 0124 supports [sapd](../../../docs/sapd.md) on existing Data. `oneios-sapd-inject=0`
  disables the marker-dependent Mescal and FairPlay paths. `oneios-appleid-compat` separately
  controls Apple ID, activation and location companions based on file presence. Both default
  on. Gate before image access and cache only positive lookups so an early exec cannot
  permanently miss a later mount. Scope these policy exceptions to the listed targets.
- In the initial phone run dyld accepted the environment for seven daemons, but sandbox
  or System Policy rejected the corresponding Data paths. A separate `fairplayd.H2` exit
  loop left clients waiting on launchd's ports. The extension overlay and fast-failure
  companion addressed these distinct symptoms. Keep `locationd` outside the Mescal list
  because the constructor deadlocked there. On the S24 Ultra 24B156 run of 6 December,
  Weather and App Store Today/catalog loaded without crashes. Those results predate 0136.

0136–0139 adapt `UniXNU/AppleAuthStore` `ceacc01` (XNU patches MPL-2.0, pager MIT).
Their initial validation was host-only. Preserve the S24 Ultra A/B release requirement.
`XNU_HOSTED` confines these changes to hosted builds.

| Patch | Contract |
|---|---|
| 0136 | Additional auth and store policy exceptions use independent `oneios-auth-compat` and `oneios-store-compat` switches, both initially on. Check both before touching image or signature data. Identity checks and executable lists are distinct. Use the split OneiOS libraries and avoid duplicate environment entries. |
| 0137 | `CS_OPS_ENTITLEMENTS_BLOB` and `CS_OPS_TEAMID` can fall back to validated embedded XML. Bounds-check the generic blob header and XML end. For a missing non-platform team ID prefer `com.apple.developer.team-identifier`, then the prefix before the first dot in `application-identifier`. Preserve `CS_PLATFORM_BINARY`. |
| 0138 | The [pager](fairplay-pager/README.md) archive provides the strong initializer. The series alone has a weak stub. `oneios-fp-pager=0` disables the hook while leaving the privileged control device and read-only statistics available when linked. |
| 0139 | Return fatal `KERN_MEMORY_ERROR` as a fault (SIGBUS) to avoid an endless retry. Other failures retain `KERN_ABORTED`. |

0137 and 0139 are compile-time hosted changes. Neither defines a separate runtime off switch.
