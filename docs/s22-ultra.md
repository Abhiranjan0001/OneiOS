# Galaxy S22 Ultra (Snapdragon)

[PR #633](https://github.com/akshaynexus/OneiOS/pull/633) reports iKernel takeover on **SM-S908U1**, iOS 27.2.1 (`24B156`).
The [profile](../profiles/host-galaxy-s22-ultra-sm8450.toml) requires `SM-S908*`,
`b0q` and `SM8450` (`taro`). Other variants remain unverified. Exynos and the
[S22+](s22.md) are outside this profile.

## Contributor results on SM-S908U1

- Display, touch, Turnip Metal, HIDL supplicant Wi-Fi, Treble haptics and
  in-place return worked before integration. Retest the updated GPU and shared Wi-Fi code together.
- The HIDL camera opened. Photo quality, audible speaker output and Bluetooth
  accessories were unverified despite playback and Bluetooth-ready logs.
- Cellular, GPS, S Pen and fingerprint were untested.

The 12 GB phone (11,473,788 kB MemTotal) has Adreno 730 (`0x07030001`) and kernel
`5.10.236-android12` without `udmabuf`. Watch for `panic_on_rcu_stall=1` and
`softdog.soft_panic=1`. The 1440×3088 at 120 Hz panel also supports 1080×2316 and 720×1544.

## GPU defaults for this row

The [runtime](../runtime/bridges/hw/host_device.rs) sets `gpu=auto` and
`panel-fallback=1440x3088@120`. It marks takeover tested without setting a session
mode. [iKernel uses takeover](architecture.md#session-mode-and-display-ownership).

| Translator setting | Effect |
| --- | --- |
| `METAL2VULKAN_PLAIN_TEXTURES=1` | Skip tests for unused texture bindings. |
| `METAL2VULKAN_FETCH_ONCE=1` | Fetch a pass's own color once. |
| `METAL2VULKAN_RASTER_ORDER=all` | Order every pipeline of an ordered subpass. |

Together these reduced mean GPU time per heavy job by 6–8% in Today View, app
launches and swipes on the earlier translator at 1440×3088. See [graphics](gpu.md).
