# Galaxy S24 Ultra firmware evidence

These observations cover One UI 8 on **SM-S928B**, build `S928BXXU6EZIF`,
CSC OXM6EZIF, September 2026, AP `META_OS17`. The source archive was
`SM-S928B_4_20260920035540_tjiwm69uku_fac.zip`. The live comparison came
from `oneios-tool phone hw`. See the [host profile](../profiles/host-galaxy-s24-ultra-sm8650.toml)
and [performance validation](s24-ultra-performance-validation.md) for runtime behavior.

The [original extraction record](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/s24u-firmware-mining.md#L3-L21) used `simg2img`, `lpunpack`, `7z`
and locally built [erofs-utils](https://github.com/erofs/erofs-utils) 1.8.9
with `erofsfuse`. The ignored `out/s24u-fw-mine/` directory held parsed
`keys/` tables, `dtbo/ent*.dtb` and `.dts` overlays and the `live/` capture.
Keep firmware and derived artifacts out of Git and releases.

## 1. Display and 120 Hz timing

### 1.1 Panel identity

Ten of 50 AP `dtbo.img` overlays describe primary panels. Entries 15–19
identify `S6E3HAE_AMB681AZ01` and 20–24 identify `S6E3HAF_AMB679FN01`.
The live unit selected `msm_drm.dsi_display0=E3_S6E3HAF_AMB679FN01` with
`msm_drm.lcd_id=829855`. The selector and a vendor comparison were unavailable.

The HAE node's `samsung,resolution_info` lists 1440×3088, 1080×2316 and
720×1544. The [live DRM path](../runtime/xnuhost/src/display.rs) uses
1440×3120 at 120 Hz on HAF. Verify the active mode before calculating stride,
bandwidth or presentation rate.

### 1.2 Variable refresh rates

Entries 15 and 20 share this `qcom,mdss-dsi-display-timings` matrix.
The [parsed table](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/s24u-firmware-mining.md#L43-L72) also identifies NS variants and the HS flag.

| WQHD HS rate (Hz) | QSync minimum (Hz) | Vertical front porch | MDP transfer (µs) |
|---:|---:|---:|---:|
| 120 | 105 | 0x0c | 7,533 |
| 96 | 85 | 0x0d | 7,533 |
| 60 | 60 | 0x0e | 7,533 |
| 48 | 48 | 0x10 | 9,616 (0x2590) |
| 30 | 30 | varies | 7,533 |
| 24 | 24 | varies | 7,533 |
| 10 | 10 | varies | 7,533 |

Every mode specifies `0x512fb100` (1,362,080,000 Hz) and PHY timing
`00 2c 0c 0c 29 26 0c 0c 0b 02 04 00 25 1b`. The shared values, porch
changes and `FREQ_MODE_CHANGE_SETTING_HS/NS`, `TE_FRAME_SEL` and `ASYNC_*`
commands suggest that the panel can change rate at constant link speed.
The tables alone cannot establish actual PLL or reset behavior.

### 1.3 Brightness and refresh

- `/vendor/etc/display/qdcm_calib_data_E3_S6E3HAF_AMB679FN01.json` was the
  sole matching QDCM file (2.6 MB). The r66451 and vtdr6130 files are references.
- `samsung,br_tables` supplies gamma and high-brightness mode (HBM) data
  per rate, flash addresses `0x06–0x0b`, normal/HBM offsets `0xb76f6/0xb7762`
  and ELVSS, AOR and GLUT compensation. Check for flicker at rate changes.
- `/vendor/etc/displayconfig/display_id_4630947039571902851.xml` maps
  0, 0.62 and 1.0 to 2, 500 and 800 nits. HBM needs a fraction above 0.85
  and ≥10,000 lux, with 300 s per 1,800 s and a 60 s guard.
- `/vendor/etc/display/thermallevel_to_fps.xml` sets `DefaultDevice` rendering
  limits of 144, 120, 90 and 60 fps at levels 1–2, 3–4, 5–7 and 8–10.
  A rendering limit does not establish a physical panel mode.

### 1.4 Framework policy

[Vendor properties](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/s24u-firmware-mining.md#L94-L118) enable early wakeup and disable dynamic FPS,
optimized refresh, DPPS dynamic FPS and smooth motion. Both idle timers are
zero, deferral is four frames and the game override is 60 fps. In
`/vendor/etc/smomo_setting.xml`, both 60 and 120 fps games can map to 120 Hz
with QSync. The 120 fps entry specifies bypass and 3/1/6 ms vsync move,
early and late times. No latency or power measurement follows from these values.

## 2. Power and thermal policy

### 2.1 CPU limits

The [`cpufreq_limit` table](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/s24u-firmware-mining.md#L124-L138) in entry 15 and the live device tree
starts clusters at CPUs 0, 2, 5 and 7. It lists a 499.2 MHz titanium floor,
960 and 1,132.8 MHz silver boost entries and `little_max_freq=0xdc500`
(902.4 MHz). Check the active vendor policy before interpreting these values
as enforced limits. The table supplies no measured heat reduction.

### 2.2 GPU DVFS

The live `soc/kgsl-3d0@3d00000` node (`adreno-gpu-gen7-9-1`) lists 15 Adreno
750 levels in MHz, descending from 999 through 948, 902, 834, 770, 719, 681,
630, 578, 500, 421, 365, 311, 231 and 155. The initial/minimum field is
`0x0d`. The lowest listed frequency alone does not establish the idle clock.

`/vendor/etc/powerhint.xml` lists pineapple VR requests for B/L/P clusters
of 902–2,092, 595–1,286 and 921–2,112 MHz, GPU levels 9 through 5 and at
least three big cores and one prime indefinitely. Keep these [hint tokens](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/s24u-firmware-mining.md#L147-L153)
separate from live KGSL indices.

### 2.3 Sensors and mitigation

Samsung's thermal service names AP, back, camera, modem, flash, radio and
battery thermistors. The [sensor inventory](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/s24u-firmware-mining.md#L155-L173) lists their paths.
`/vendor/etc/thermal-engine.conf` was empty. Neither the Qualcomm binary
nor the vendor files yielded a readable Samsung threshold table. The source
of calibration remains unknown.

Device-tree cooling maps cover `modem_bcl`, `cdsp_sw`, `msm_gpu` and
`cpu4_pause`/`APC1_pause` with two warning and four abort states. Preserve
vendor limits and the independent OneiOS return safeguards.

## 3. Camera hardware

`/vendor/etc/init/camera.unihal.rc` enables `vendor.camera.unihal.enable`.
Samsung's 64-bit provider loads CamX device and provider implementations.
The live `camera` module had 36 references and shared `msm_mmrm` with DRM.

| Slot in `/vendor/lib64/camera/` | Sensor and file suffix | Reported use |
|---|---|---|
| 0 | `lsi_s5khp2` | 200 MP main, Dual-PD |
| 1 / 12 | `lsi_s5k3lu[_full]` | Front or auxiliary |
| 2 | `sony_imx564` | Ultra-wide |
| 3 | `sony_imx754_x3` | 3× telephoto |
| 6 | `sony_imx754_x10` and `sony_imx854` | 10× crop path and 5× periscope definitions |

Slot 6 has two definitions. Verify actual routes through the
[camera bridge](../runtime/bridges/camera/README.md) before selecting a lens.
The [module inventory](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/s24u-firmware-mining.md#L189-L231) preserves setfile versions, EEPROM IDs,
sensor tuning, STM32G OIS, calibration files, CHI nodes, BPS/IFE/IPE hardware
descriptors, face detection and external USB configuration.

## 4. Stock kernel

The [live kernel record](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/s24u-firmware-mining.md#L235-L255) identifies Linux
`6.1.162-android14-11`, the performance governor, `sched_pelt_multiplier=4`,
`irqaffinity=0-1` and `rcu_nocbs=0-7`. It includes command-line settings and
modules for display, fences, camera, input and Kiwi Wi-Fi. These values
describe the captured device. Leave the installed kernel and firmware intact.
