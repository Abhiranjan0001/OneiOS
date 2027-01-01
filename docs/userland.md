# iOS userland

Check the [engine and build](architecture.md#engine-selection) first. Hosted XNU uses an
image set. Native iKernel uses a prepared root. For an existing installation, follow the
[component update guide](../CLAUDE.md#existing-phone-installations).

## Choose the right layer

| Task | Reference |
| --- | --- |
| Check an app, wallpaper or recording | [Guest apps](guest-apps.md) and the [companion](../userland/OneiOSApp/README.md) |
| Inspect hosted policy with `oneios-tool image tweaks daemons` | [Layouts and tweaks](guest-layout.md), [image format](image-format.md) |
| Diagnose launchd or helper startup | [Boot contract](guest-startup.md), [native supervisor](native-supervision.md) |
| Investigate account or playback failures | [App Store and FairPlay](guest-store.md), [service dependencies](guest-services.md) |
| Compare display, identity, Wi-Fi and VPN behavior | [Platform differences](guest-platform.md) |
| Trace icon, clock, camera, GPS or call problems | [Native recovery](guest-recovery.md), [hardware bridges](hardware.md) |

<a id="find-a-reference"></a>

## Section links

- <a id="1-how-to-run-it"></a>[Inspect or apply the hosted hook](guest-layout.md#1-how-to-run-it)
- <a id="2-layouts"></a>[Layouts](guest-layout.md#2-layouts)
- <a id="3-the-tweaks"></a>[Root and Data changes](guest-layout.md#3-the-tweaks)
- <a id="ambient-clock-recovery"></a>[Ambient clock recovery](guest-recovery.md#ambient-clock-recovery)
- <a id="apple-music-subscription-lookup-on-the-s24-ultra"></a>[Apple Music subscription lookup on the S24 Ultra](guest-services.md#apple-music-subscription-lookup-on-the-s24-ultra)
- <a id="chrono-startup-on-v54"></a>[Chrono startup on V54](guest-services.md#chrono-startup-on-v54)
- <a id="home-on-native-ios"></a>[Home on native iOS](guest-apps.md#home-on-native-ios)
- <a id="import-a-saved-wi-fi-network"></a>[Import a saved Wi-Fi network](guest-platform.md#import-a-saved-wi-fi-network)
- <a id="install-user-apps"></a>[Install user apps](guest-apps.md#install-user-apps)
- <a id="native-app-store-and-music-service-audit"></a>[Native App Store and Music service audit](guest-services.md#native-app-store-and-music-service-audit)
- <a id="native-cellular-call-services"></a>[Native cellular call services](guest-recovery.md#native-cellular-call-services)
- <a id="native-gps-daemon-selection"></a>[Native GPS daemon selection](guest-recovery.md#native-gps-daemon-selection)
- <a id="native-iphone-storefront-jobs"></a>[Native iPhone storefront jobs](guest-services.md#native-iphone-storefront-jobs)
- <a id="native-passbook-widget-services"></a>[Native Passbook widget services](guest-services.md#native-passbook-widget-services)
- <a id="native-sensor-still-processing"></a>[Native sensor still processing](guest-recovery.md#native-sensor-still-processing)
- <a id="persistent-icon-recovery"></a>[Persistent icon recovery](guest-recovery.md#persistent-icon-recovery)
- <a id="screen-recording"></a>[Screen recording](guest-apps.md#screen-recording)
- <a id="split-status-bar"></a>[Split status bar](guest-platform.md#split-status-bar)
- <a id="v54-rear-camera-on-boot-48"></a>[V54 rear camera on Boot 48](guest-recovery.md#v54-rear-camera-on-boot-48)
- <a id="vpn-consent-on-the-software-guest"></a>[VPN consent on the software guest](guest-platform.md#vpn-consent-on-the-software-guest)
