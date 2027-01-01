# Guest identity, display and network settings

<a id="guest-platform-differences"></a>

[Userland](userland.md) · [Hosted policy](guest-layout.md) · [Native hardware](hardware.md)

<a id="5-ipados-to-ios-what-differs-from-unixnu-and-droidvm"></a>

## Hosted iPhone identity

The 24A446 comparison used iPhone18,2's IPSW device tree and the iPad17,3 trees
from UniXNU and Droid-VM. The loader builds the guest tree separately. Keep Apple
files local. See the [full comparison and unresolved traits](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/guest-platform.md#L11-L35).

| Property | Reference Wi-Fi iPad | Hosted iPhone |
| --- | --- | --- |
| Model, target, board | iPad17,3, J820, J820AP | iPhone18,2, V54, `V54AP iPhone18,2 AppleARM` |
| Chip and board IDs | `0x8142`, 12 | `0x8150`, `0x0E` |
| Artwork | pad, 2732, 2× | phone, normally 2868, 3× or 2× |
| Display | 2048×2732 with landscape handling | Host panel. No mirrored portrait override, iPad wallpaper or Pencil assumptions. |
| Buttons | Hold, volume down/up, home-button-type 2 | Same. The IPSW's `ringeren` has no host Action key. |
| Telephony | CommCenter disabled | The hosted tree omits `/baseband` (`baseband,n41`) and keeps CommCenter idle. Both guests omit [`/filesystems/fstab`](guest-startup.md#historical-hosted-boot). |
| Services | `fairplayd.A2` | `fairplayd.H2`. aned is disabled. NFC, Secure Element and UWB labels belong to the optional `base` group. |
| Metal | All clients on 27 | Direct tweak defaults include `WidgetRenderer_Default`, `*Poster*`, `iconservicesagent` and `SBRendererService`. Check the built bundle's `.clients` for overrides. |

<a id="51-the-screen-native-resolution-120-hz-ui-scale-3-or-2"></a>

## Screen scale on Galaxy S24 Ultra

The [display helper](../runtime/display/README.md) can show 1440×3120 at 120 Hz
pixel for pixel. Both hosted scales render 19% more pixels per frame than the
1320×2868 Pro Max. Above 60 Hz [xnuhost](../runtime/xnuhost/src/config.rs) requests fixed timing by
default. The S24 Ultra reports 120–120 Hz. Panel idle behavior and actual frame rate
remain separate. See the [24A446 scale analysis](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/guest-platform.md#L36-L92) for measured values
and which MobileGestalt answers remain inferred.

| Scale | Logical points | 44-point target at 505 ppi | Layout risk |
| --- | --- | --- | --- |
| 3× (default) | 480×1040 | 6.6 mm | Closest to 440×956 (7.3 mm target). Known-size tables may clip safe areas, keyboard, Island or wallpaper. |
| 2× | 720×1560 | 4.4 mm | QuartzCore's unmodified fallback. Width-based layouts may switch columns and 3× artwork may scale poorly. Text is about 61% of iPhone size. |

Bounds-based views can fill either size. Older apps may letterbox. Check the first
SpringBoard frame for a mismatch between UIKit layout and rendered scale. Dynamic
Type or Display Zoom can help with small text.

### Follow the hosted scale through the boot

For a new hosted image `--scale 2` changes the hook default. For a session override
use the [mutable configuration](build/session.md) and restore its previous value
afterward. The panel supplies the pixel dimensions.

1. Check `display.scale`, `display.points`, `adt.chosen.display-scale` and
   `adt.product.artwork-scale-factor` in `boot-contract.json`. The seed's `identity.expect`
   lists `main-screen-scale`, width and height. A legacy 1320-pixel expectation can
   explain a `oneios-mg` warning.
2. Compare the effective `scale` with `overlay/userland/xnuhost.conf`. xnuhost writes
   `/chosen display-scale`, `/product artwork-scale-factor`, `/chosen/xnuhost display-*`
   and `offline-legacy-unit-scale`. MobileGestalt reads scale from `/chosen`. Its
   source for dimensions is likely the framebuffer mode.
3. Check `/chosen text-fixups` for 3×. QuartzCore's `-[CADisplayMode preferredScale]`
   uses a preferred mode value first, then native scale for a virtual display or a
   1080-pixel height threshold. These hosted modes normally resolve to 2×. At 3×
   [xnuhost](../runtime/xnuhost/src/config.rs) covers both fallback branches. Unknown
   builds and `scale-fixup=0` get no entries.

| Build | Method offset in `dyld_shared_cache_arm64e.01` | Two 3× fixups |
| --- | --- | --- |
| 24A446 | `0x40b1758` | `0x40b17a8`, `0x40b17bc` |
| 24B156 | `0x3f9d6f4` | `0x3f9d744`, `0x3f9d758` |
| 24C69 | `0x3fd8e44` | `0x3fd8e94`, `0x3fd8ea8` |

### Native iKernel display

[Launch options](../runtime/xnuhost/src/ikernel_host/options.rs) keep native S24 Ultra
geometry (`--panel 1440x3120@505`). Explicit `display-resolution=balanced` selects
`--phone-display 1179x2556@3` (393×852 points at 3×) independently of KMS scanout.
Other profiles can use 2×. macOS receives no iOS layout. The [native update guide](build/v54.md#update-a-stopped-native-v54-root)
covers the matching guest changes.

S24 Ultra 24C69 reported `480x1040@3x 120Hz sRGB SDR`. The first Home icon moved
from about 69 points on 24B156 to 89 points. The [grid correction](../userland/ultra-island/README.md#home-screen-grid)
uses measured pitch and symmetric margins. Preserve the saved arrangement and any
manually installed Island.

## MobileGestalt diagnostics on hosted XNU

### Missing artwork traits

Without an identity tree, [`Machine::tree`](../runtime/loader/src/machine.rs) supplies
`/product` values `artwork-device-idiom=phone`, `artwork-dynamic-displaymode=0`,
`graphics-featureset-class=APPLE10` and `artwork-display-gamut=sRGB`. With an
identity tree it keeps the original subtype and defaults to P3. In the generated
tree `artwork-device-subtype` defaults to 2340 for a 1080×2340 panel and 2868
otherwise. `artwork-subtype=N` overrides that choice. A nonzero `corner-radius=N`
writes `display-corner-radius` as two little-endian u32 values, radius and 1
(Galaxy S25 used 34). These changes draw on NoNameBuilder's
`2a021be7` and `120df342`. The fallback filter removes APPLE2 and MTL2,2 only with
`astc=0`. Check the [snapshot format](switches.md) separately for blank app cards.

In the [24A446 comparison](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/guest-platform.md#L94-L122) the old cache held only `ArtworkDeviceScaleFactor = 3`. Correcting the
traits reduced `couldn't get 'kMGArtwork…'` from 117 lines to zero. Spotlight still
issued 172,846 `faccessat` calls in 30 s in `__UIImageCollectImagePathsForPath`,
within its previous 171,000–179,000 range. This did not explain the offline keyboard
loop. See [dictation preferences](guest-layout.md#first-boot-preferences).

### Stale or missing cache

The MobileGestalt cache lives in
`containers/Shared/SystemGroup/systemgroup.com.apple.mobilegestaltcache/Library/Caches/com.apple.MobileGestalt.plist`
on Data. Strings use `CacheExtra` and flags use `CacheData`. Before hosted 0084,
deleting it on every boot caused 144 open failures in eight seconds in one session.

- A new seed has neither cache nor marker. Before launchd the kernel compares the loader's
  `/chosen oneios-identity` with `/private/var/oneios/mobilegestalt-identity` (16 hex digits).
  A missing or changed marker invalidates the cache once and records the new identity.
- Look for `oneios-mg-cache:` and `cache kept` on the next unchanged boot, with no new
  cache-open errors. The original record lacked this second-boot confirmation.
- `oneios-mg-cache=2` or a legacy tree without the hash triggers deletion each boot.
  `=0` suppresses invalidation. Restore automatic handling after diagnosis.

### Missing product type

Without an identity tree, [runtime defaults](../runtime/xnuhost/src/config.rs) supply a
20-byte `/product product-id`, `product-name` and `product-description`. XNU exposes a
root `serial-number` through `IOPlatformSerialNumber` when present.

| Guest | Value and expected behavior |
| --- | --- |
| iOS 27, `product-id=auto` | V54 `198f22780020de24b092bead6616e6f88085e33c`, no synthetic serial. `product-id=off` reproduces the omission. Without an ID, CoreMotion logged `No accelerometer` despite about 1,120 HID reports/minute on S24 Ultra boot 15e. |
| Hosted iOS 16.5 (20F66) | D22 `fd079b298144a7deb4d7c87fef3eb474d8f0e7eb`, entry 36 of 363 in MobileGestalt. `OneiOS guest` and synthetic `ONEIOS16A56` or `ONEIOS16A55`. `ios16-serial` accepts 8–20 uppercase ASCII letters or digits, NUL-padded to 32 bytes. |

On 20F66 the missing ID returned product type −1. bluetoothd selected no chip and
dereferenced a null pointer at offset `0x260` every 10 s (29 crashes). D22 selects
chip 15. Check the `ios16:` and `oneios-iokit:` product lookup, absence of those
traps and **Settings > General > About**. Transport success and whether root model
and target should also change from iPhone18,2/V54 remain separate questions.
The [original A56 analysis](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/guest-platform.md#L129-L191) did not include a confirming boot.

## Split status bar

[Native selection](../runtime/ikernel/src/proc.rs) loads `/usr/libexec/idroid-status-bar.dylib`
only for SpringBoard with a conventional notch at 2×, no explicit `DYLD_INSERT_LIBRARIES`
and no higher-priority helper. It positions the clock and battery around the notch
when UIKit lacks a fixed layout. Islands, older kits without the library and other
scales keep their layout. Selection has host coverage. Visual verification is open.

## S25 FE startup recovery

`oneios-tool build ikernel guest --guest-parts boot-guard` builds the signed
`/usr/local/lib/liboneios-boot-guard.dylib` for native preparation. Only the first
SpringBoard on S25 FE 24C69 receives it. The [startup guard](native-supervision.md#s25-fe-springboard-startup)
checks notifications and a main-queue callback. A static screen alone cannot trip it.

## Import a saved Wi-Fi network

Use matching switch scripts, xnuhost and the signed [UIKit companion](../userland/OneiOSApp/README.md).
Before takeover the host prepares a private list from the primary Android user's readable
Wi-Fi XML stores. Only supported UTF-8 names for open or WPA personal networks, including
hidden ones, are available on request. Passwords stay on Android.

1. Choose **Import Saved Wi-Fi (Opt-In)** and approve reading the names.
2. Select a network. For a personal network, enter the password in the secure field.
3. Choose **Save**. The NetworkExtension API stores the configuration and attempts a
   nearby join. Cancel leaves settings unchanged. Nothing is applied at startup.
4. Check **Settings** for association and a DHCP address. Saving alone proves neither.

[Galaxy S23 report #647](https://github.com/akshaynexus/OneiOS/issues/647) reached
the old host's unconditional refusal. Filtering, deduplication, escaped and hex names,
malformed data and request handling have host coverage. The Linux build signed the app.
Selection, saving and joining need a phone check.

## VPN consent on the software guest

Only `/usr/libexec/nehelper` loads the signed [VPN helper](../userland/vpn-auth/OneiOSVPNAuth.m).
For device-owner preflight it returns `LAErrorPasscodeNotSet` only when AppleKeyStore
explicitly reports no passcode and unlocked since boot. Other evaluations use the
system implementation. The helper grants no authentication or VPN authorization.

Build with `oneios-tool build ikernel guest --guest-parts vpn-auth`. With native iOS
stopped and the affected files backed up, use `oneios-tool phone ikernel update --vpn-auth PATH`.
Include a matching iKernel only if the installed one lacks the insertion rule.
Verify the consent prompt and tunnel separately on the guest.
