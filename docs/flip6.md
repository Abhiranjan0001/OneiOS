# Galaxy Z Flip6 (SM-F741, b6q, SM8650)

The [`galaxy-flip6` profile](../runtime/bridges/hw/host_device.rs) targets
the unfolded main panel in a hosted session. Boot, touch, takeover and in-place
return remain unverified. The profile excludes the cover display.

## SM-F741B hardware

The [December 8, 2026 capture](../profiles/host-galaxy-flip6-sm8650.toml)
identified `b6q`, `pineapple`, Android 17 / One UI 9 (`F741BXXU4EZJC`),
vendor API 34 and KernelSU with SELinux enforcing. Kernel
`6.1.162-android14-11-34343818` uses 4 KiB pages and 39-bit virtual addresses.

| Hardware | Implication |
| --- | --- |
| Cortex-X4 at 3.40 GHz, five A720s, two A520s, Adreno 750 v2 at up to 1 GHz | Same SoC as S24 Ultra. KGSL and `udmabuf` suggest drm2kgsl can work. |
| 12 GB RAM (11,381,276 kB) | Reserve 2048 MiB for return. |
| DSI-1 command mode, 120/96/60/48/30/24/10 Hz | `panel-fallback=1080x2640@120`. Main backlight maximum 12750. |
| DSI-2, 720×748 at 60 Hz | Exclude cover touch `sec_touchscreen2` (event11). |

## What a phone run must show

Confirm the manager offers iOS for this profile. Check the main Lock Screen
and `sec_touchscreen` (event8), lid behavior (`flip`, event6) and return with
both volume keys held for three seconds. There is no S Pen. Thermal trips,
encoder selection, backlight limits and DRM takeover remain unmeasured.
See [foldable profiles](foldables.md).
