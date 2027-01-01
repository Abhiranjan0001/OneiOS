# Guest layout and daemon policy

[Userland](userland.md) · [Hosted boot contract](guest-startup.md) · [Native policy](#native-guest-policy)

The [image hook](image-format.md#6-the-userland-hook) prepares a **hosted** Data seed and
overlay. Native iKernel prepares its own root. Neither a normal boot nor a component
update calls for preparing a fresh image.

<a id="1-how-to-run-it"></a>

## Inspect or apply hosted tweaks

`oneios-tool build image` runs the Rust hook by default. OneOS uses the same code through
the `tweaks` request to `oneios-tool serve`. For an offline check, use a copy of the seed
tree, a separate output directory and either an extracted OS tree or raw OS image.
Keep the live Data store out of this procedure.

1. Check the policy with `oneios-tool image tweaks daemons`. The binary embeds
   [userland/config](../userland/config). Use `--config userland/config` to read edits
   directly or rebuild the tool to embed them.
2. Run **one** form. `--root-volume` selects a volume by number or name in a raw image.

   ```sh
   oneios-tool image tweaks apply --root OS_TREE --data DATA_TREE --out OUT
   oneios-tool image tweaks apply --root-image out/image/24B156/os.img --data DATA_TREE --out OUT
   ```

3. Review `report.txt` or `report.json` for `applied`, `kept`, `not-found`, `off` and
   `contract`. Data also gets `oneios/roottweak-report.txt`. A second pass over unchanged
   inputs is idempotent. An invalid preference plist stops the run.
4. To inspect signed Mach-O inputs use `oneios-tool image tweaks cdhash FILE`. After a
   boot, check a **copy** of the mounted Data tree with
   `oneios-tool image tweaks boot-check --data DATA_VOLUME --root OS_TREE`.

The builder puts these files and the reports in `overlay/userland/`.

| File | Consumer |
| --- | --- |
| `boot-contract.json` | Specifies identity, display, mounts, features and launch policy for comparison with the loader and kernel. |
| `xnuhost.conf` | Hosted image scale, 3 by default or 2 with `--scale 2`. [Session settings](build/session.md) can override it. |
| `owner-trust.json` | Owner binaries' CDHashes for the kernel trust cache. Hosted 0090 also supports staged add-ons. |
| `tweaks.manifest.json` | Changed paths, owners and modes. Unprivileged builds record the owner rules through `ONEIOS_OWNERS`. |

The [device profile](../userland/config/device-iphone18,2.toml) accepts the build and
`ProductVersion` pairs 24A446/27.0.1, 24B156/27.2.1 and 24C69/27.3. The
[version check](../tools/oneios-tool/crates/oneios-tweaks/src/tweaks.rs) reads
`SystemVersion.plist`. `--any-version` relaxes the check without establishing compatibility.
The [hosted A56 profile](a56.md) has a separate 20F66/16.5 exception, D22 jetsam
properties, build-specific keybagd and QuartzCore fixes, and [legacy boot arguments](../tools/oneios-tool/crates/oneios-tweaks/src/apply.rs).
The original 20F66 report found just six jobs to disable.

<a id="2-layouts"></a>

## Layouts

| Change | `sealed` (shipping default) | `rw` (test roots only) |
| --- | --- | --- |
| OS | Unchanged, verified Apple images and trust caches, following UniXNU | Writable root with `launchd_unsecure_cache=1`, following iOSPlus10 and vphone |
| Writes | Data seed, overlay and boot contract | Also modifies the root and compiled launchd cache |
| Disabled jobs | Data overrides and hosted mounts | Also removes jobs and `DisableAllowed = false` entries from the root |
| Crash policy | Retain stock launchd rules | Rename `_PanicOnCrash` and normally remove `RecoverOnCrash` for backboardd, SpringBoard, configd and runningboardd. `--keep-recover-on-crash` preserves the latter. |
| Helpers | Contract requests a kernel start of `/private/var/oneios/bin/oneios-init` | `com.oneios.init` launchd job |
| Extensions | Bind mounts | Install in place. ExtensionKit's signed XPC cache check is off because the cache changes. |

The writable layout has only been exercised on a synthetic root. It requires `--root`.
For exact source paths see the [original upstream comparison](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/guest-layout.md#L69-L114).
The design draws on [UniXNU](https://github.com/UniXNU/UniXNU),
[Droid-VM](https://github.com/Droid-VM/UniXNU-droidvm),
[ownervisor](https://github.com/Droid-VM/ownervisor), HakiOS,
[iOSPlus10](https://github.com/akshaynexus/iOSPlus10) and its vendored ios-sweet tools,
vphone-android and vphone-cli 2.14.2's iOS 27 guest research.

<a id="3-the-tweaks"></a>

## Hosted files and mounts

Paths below are relative to `/private/var` unless absolute. The
[implementation](../tools/oneios-tool/crates/oneios-tweaks/src/tweaks.rs) records required
kernel features and the identity check against the target jetsam properties.

| Component | Contract and failure modes |
| --- | --- |
| Data | Prepare `containers/{Bundle,Data/System,Shared/SystemGroup,Temp}`, `mobile/tmp`, `tmp` (1777), `run` and `vm` (root 0755). Missing `vm` prevented guest swapfile creation before 0057. The host still locks guest RAM. |
| Logs and identity | Create `db/{diagnostics,uuidtext,diagnostics/timesync}` with migration markers for uid 272. Drop stale MobileGestalt cache data from the seed. |
| Key store | Empty `keybags/` (0700) for the default hosted stand-in, system handle 0, no passcode. Look for `DONE MKB_INIT`. The optional ios-sweet plain bag requires a kernel that reads it. |
| Services | `oneios/{bin,services.d,enabled,identity.expect}` for the [helpers](../userland/helpers/README.md). Without `--helpers` the service files have no manager. |
| Metal | `oneios/addons/Extensions` over `/System/Library/Extensions` with `<Name>.clients` and `<Name>.publish`. Check the [build and target](image-format.md#the-metal-plug-in-of-an-image-made-on-the-phone). |
| Camera | 0056 exposes `oneios/addons/MediaCapture/H9ISP.mediacapture` under `/System/Library/MediaCapture`. CMCapture expects `AppleH9CamIn`. Check `camera`, `addon_mounts` and the owner's CDHash. |
| App cryptex | 0032 authenticates the `app.img` mount at `/private/preboot/Cryptexes/App` for launch constraints. `--appos DIR` carries the files on Data instead. |
| Removable stock apps | 0035 exposes `staged_system_apps` in `/Applications` unless `owner-staged-apps=0`. `rw` moves them. On a requested upgrade, 0123 provides writable staging for System App Migrator. See [missing system apps](build/session.md#system-apps-after-an-ios-upgrade). |
| CoreLocation | `preferences/FeatureFlags/Domain/CoreLocation.plist` (root 0644) disables `CLAutoCohort`. Separate queues avoid the 17 locationd crashes per session at PC 0 in `_dispatch_lane_serial_drain`. Hosted 0048 covers older stores. |

For an iOS 27 seed with a camera plug-in and unusable HEIC/HEVC capture, pass
`--tweak-arg --camera-most-compatible` to `oneios-tool build image` or
`--camera-most-compatible --camera-plugin DIR` to `image tweaks apply`.
This [iDroid #231](https://github.com/tiann/iDroid/pull/231) preference selects JPEG/H.264
when unset and survives CameraUI's first migration. It leaves saved choices, live Data,
encoder capabilities and preview failures alone.

<a id="31-preferences-userlandconfigprefstoml"></a>

### First-boot preferences

[Preferences](../userland/config/prefs.toml) lists the domains, keys and sources. Mobile
files use 501:501 and mode 0600. Omit a default group with `--no-GROUP`.

| Group | Effect and evidence |
| --- | --- |
| `setup` | Complete Setup Assistant (SetupVersion 11), clear seven mini-buddy flags and suppress cloud configuration prompts. |
| `migration` | Record the initial build in `LastSystemVersion`, `DMUserDataDisposition` and `DMLastMigrationResults`. Existing stores still run [iOS migration](migration-24b156-2026-12-04.md). |
| `watchdogs` | SpringBoard, FrontBoard and PosterBoard get `BKNoWatchdogs`, scale 4 and per-app exceptions up to 100. Poster scenes hit 10 s `0x8BADF00D` kills. On two S25 Ultras local files left 65–76 kills on first boot. 24B156's current-app lookup reaches mobile `.GlobalPreferences`, so new seeds also set `BKNoWatchdogs` there. Older stores retain their files. |
| `awake` | Keep the display awake during input bring-up. `--no-awake` restores ordinary dimming in a fresh seed. |
| `coreanimation` | Disable deep framebuffers and framebuffer/IOSurface compression across users, and Medina in CoreAnimation. The host could not display compressed 10-bit frames. Medina triggered a SpringBoard camera-indicator abort. |
| `dictation` | Empty `Offline Dictation Status` in `com.apple.assistant.support` prevents a keyboard availability loop offline (Spotlight at 105% CPU, Settings busy for 389 s). Hosted 0083 covers older stores. |
| `visuals` | Opt in with `--lighter-visuals` for Reduce Motion and higher background contrast on CPU rendering. |

<a id="4-daemons-keep-idle-replace-disable-userlandconfigdaemonstoml"></a>

## Hosted daemon policy

[Daemon groups and reasons](../userland/config/daemons.toml) select **27 labels** by
default. The hook reports missing jobs and writes only matches. `--group NAME` adds a
group to disable, `--no-group NAME` removes it, `--keep LABEL` exempts a job and
`--disable LABEL` explicitly disables it.

| Policy | Labels | Reason |
| --- | ---: | --- |
| Keep | 58 | Boot, installation and services whose clients retry when absent |
| Idle | 11 | Jobs expected to wait for hardware or use a stand-in. This overlaps the keep list. |
| Replace | 5 | The host handles return and updates in place of watchdogd and four OTA jobs. |
| Hardware | 1 | No Neural Engine for aned. `fairplayd.H2` follows its [stock job](guest-store.md). |
| Loops | 3 | aonsensed and prngseedd respawned without hardware. axassetsd started four speech extensions every 8–10 s. Kills in dyld exhausted the corpse limit. Downloadable accessibility assets are lost. |
| Telemetry | 18 | Both osanalyticshelper jobs, analytics and diagnostics uploads. ReportCrash still writes local `.ips` files. Hang and power reporting are lost. |
| Optional, off by default | 109/4/2 | `base`, `extra`, `signin`. vphone measured 29% lower memory, 26% lower idle CPU and 60% fewer idle writes. Here the broad policy broke Mail, widgets, kvsd and the wallpaper gallery. |
| Other optional groups | 2/8/9 | `store`, `fewest` and `bringup-26` cost features or lack iOS 27 validation. |

launchd reads `db/com.apple.xpc.launchd/disabled.plist` once after `finish-demo-restore`.
Require `{label: true}`, root:wheel 0644 and an empty `disabled.migrated` beside it.
Check for `Ignoring disabled state because DisableAllowed=false`. Hosted 0098 renames
the marks in a copy mounted by 0031 before launchd. Verify that both counts on
`oneios-disable-allowed:` match (19 on 24A446 V54). `oneios-disable-allowed=0`
removes the copy and restores stock interpretation.

- **High CPU after Wi-Fi join.** osanalyticshelper used 55–103% of a CPU and spent
  10.4 of 13.7 s on 70,895 faults. Its second job still used 15–49%, and launchd
  overrides left 31–85% until 0098. Hosted 0053 and 0092–0094 reconcile older stores.
- **Repeated lookups.** Missing analyticsd drove backboardd to 217% CPU, missing navd
  caused about 28,000 widget retries and missing maild produced about 300,000 lines
  on YumikoHayamato's take18. Keep CommCenter and both helpers on iPhone. Droid-VM's
  Wi-Fi iPad differs. Revisit that choice only for a confirmed baseband crash loop.
- **`JETSAM_REASON_MEMORY_PERPROCESSLIMIT`.** Metal drove iconservicesagent and
  MapKit.SnapshotService past 15 MB (kills at 16–29 MB in v0.1.44/v0.1.46).
  Active soft and inactive hard limits have 128 MB floors. Check
  `launch_policy.jetsam_overrides` and `oneios/preboot/Cryptexes/Supplemental/System/Library/JetsamProperties/com.apple.jetsamproperties.cryptex.plist`
  (root:wheel 0644, mounted by 0004). Writable roots retain higher stock limits.

See the [original measurements, policy changes and open questions](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/guest-layout.md#L115-L211).

<a id="ultra-dynamic-island-on-native-ikernel"></a>

## Native guest policy

[First preparation and updates](build/v54.md#update-a-stopped-native-v54-root) use a
matching DeviceTree and root build. The [guest updater](../tools/oneios-tool/crates/oneios-phone/src/ikernel/prepare_v54/guest.rs)
checks the runtime manifest during preparation, backs up replacements and rolls back
failed writes. It records the [guest update marker](guest-services.md#native-iphone-storefront-jobs)
at `System/Library/Caches/idroid/oneios-guest.sha256` last. Preserve an interrupted
`.ikernel-guest-update` for inspection. A HAL inventory failure keeps the camera profile.
DNS, GPS, audio, ISP and DNS-SD updates have a wider scope than a single binary change.

- **Wallpaper.** Since policy v14, duetexpertd and mobileassetd serve PosterBoard on
  demand, including `com.apple.proactive.FaceSuggestions.xpc` and DuetExpertCenter's
  data vault. The [iDroid fix](https://github.com/tiann/iDroid/commit/1fb39fb78295bc339d283f1c2b3d5c9e28b08e0d)
  has host coverage. Boot 23 lacked the gallery lookup. Check for a peer connection
  then `Pushing … descriptors to gallery controller` in Add New Wallpaper.
- **AirDrop.** Since v15 iPhone roots preserve wifip2pd's stock Mach services on demand
  and clear its old override. Migration can recover the job from the stock cache
  while keeping local edits. AWDL requires Wonder. Watch policy still disables this job.
- **Companion and Island.** See [icon placement](../userland/OneiOSApp/README.md) and
  [Ultra display modes and validation](../userland/ultra-island/README.md). Privacy
  indicators retain the stock presentation.
