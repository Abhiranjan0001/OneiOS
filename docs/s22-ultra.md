# Galaxy S22 Ultra (Snapdragon): experimental profile

This profile matches **SM-S908*** only when Android reports **`b0q`** and **`SM8450`**. The Exynos S22 Ultra is not covered.
iKernel takeover boots iOS 27.2.1 (24B156) on an SM-S908U1. No other SM-S908 variant has been tested.

## Device

| Part | Value |
|------|-------|
| Ids | SM-S908U1 / b0q / SM8450 / taro |
| Kernel | 5.10.236-android12 (no udmabuf) |
| GPU | Adreno 730 (chip id 0x07030001) |
| Panel | 1440x3088@120 (also 1080x2316, 720x1544) |
| RAM | 12 GB variant (MemTotal 11473788 kB) |
| Watchdogs | panic_on_rcu_stall=1, softdog.soft_panic=1 |

The row defaults to `panel-fallback=1440x3088@120` and `gpu=auto`. Takeover is allowed and is not the default: start it with
`session-mode=takeover`.

## Contributor results on SM-S908U1

These observations are from [#633](https://github.com/akshaynexus/OneiOS/pull/633) before integration.
The updated GPU patches and shared Wi-Fi backend still need a phone boot together.

| Part | State |
|------|-------|
| Display, touch, return to One UI | Works |
| Metal through Turnip | Works |
| Wi-Fi | Connects, through the HIDL supplicant |
| Haptics | Works, through the vendor's Treble service |
| Camera | Opens through the HIDL provider. Picture quality is not assessed |
| Speaker | The log shows playback. Not confirmed by ear |
| Bluetooth | Reports ready. No accessory tested |
| Cellular, GPS, S Pen, fingerprint | Not tested |

## GPU defaults for this row

These are on for the S22 Ultra only. Other devices keep their settings.

| Setting | Effect |
|---------|--------|
| `METAL2VULKAN_PLAIN_TEXTURES=1` | Leaves out texture tests that no binding of a draw needs |
| `METAL2VULKAN_FETCH_ONCE=1` | Reads a pass's own colour once, not at each use |
| `METAL2VULKAN_RASTER_ORDER=all` | Orders every pipeline of an ordered subpass |

Together they cut the mean GPU time of a heavy job by 6 to 8% in the Today View, while opening apps and while swiping. That was
measured on an earlier translator version. See [gpu.md](gpu.md).

See also [s22.md](s22.md) for the S22+.
