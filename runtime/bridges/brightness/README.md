# Panel brightness and ambient light

[Guest driver](../../../drivers/brightness/README.md) ·
[Input diagnostics](../../../docs/hardware-input.md) ·
[Display power evidence](../../../docs/hardware-power.md#oled-lock-fades-and-always-on-display)

[Bright](session.rs) writes a backlight class node as root. A direct `pwrite`
works without `system_server`, SurfaceFlinger, the composer, binder or hidden
display APIs. The session namespace needs access to the panel, sensor
`enable` and applicable touch nodes. The bridge grabs no devices, starts
no external process and leaves `/sys/power` alone.

## Check the panel

1. On an authorized S24 Ultra use `oneios-tool phone backlight status`.
   It reads `panel0-backlight` and the switch's saved value. For passive
   discovery from the installed runtime directory in a root Android shell,
   run `bin/brightctl inspect`. It checks five common names read-only.
   Other Treble paths can still exist.
2. **Stop if a lit panel reads zero or its path is uncertain.** Only `inspect`
   avoids opening the bridge. `info`, `levels` and `als` can change panel
   state. Treble can unblank `bl_power` even with nonzero brightness.
   Use active tests only with explicit authorization, a verified lit panel,
   recovery access and One UI running. Record brightness and adaptive settings.
3. If testing the slider, temporarily turn off One UI adaptive brightness
   to avoid competing writes. Run `bin/brightctl levels` for 5/25/50/75/100/10%
   (2 s each, 300 ms fades) or `bin/brightctl levels --ms 1000 1 50 100`.
   Compare requested and actual values. For rear light readings run
   `bin/brightctl als 15` and vary the light.
4. Verify restoration after exit or Ctrl-C, then restore adaptive brightness.
   If interrupted abnormally, restore brightness in One UI. Panel response
   in the session's SELinux context requires a separate guest test.

From `runtime/` on Linux run `cargo test -p onebridges brightness::` for mapping,
wake, AOD and fake sysfs tests. `cargo test -p onebridges --test brightness_inspect`
checks passive discovery, the warning and unchanged files.

## Backend and range

Check `hw: backlight: backend`. `hw-backend-backlight` overrides `hw-backend`.
Tests can set `brightness::Options.backend`.

| Selection | Discovery and behavior |
| --- | --- |
| Samsung | Under `/sys/class/backlight` try `panel`, `panel0-backlight`, then enumerate. Halve doubled maxima 510 and 51000 to avoid the high-brightness range. |
| Treble | Check `panel0-backlight`, `panel1-backlight`, `backlight`, `lcd-backlight`, `panel`, [additional SoC names](../hw/treble.rs) and `/sys/class/leds/lcd-backlight` without listing directories. Use the full range and leave Samsung touch nodes alone. |
| Treble device missing | Stay off unless `hw-backend-fallback=1` allows Samsung discovery. |

Treble opens a writable panel, clears nonzero `bl_power` and nudges a nonzero
target by one step before reapplying it. On msm-4.14 SDE after `SETCRTC`, DCS
`0x51` can reset while the cached sysfs value still looks correct. The bridge
restores brightness on close but does not save and restore `bl_power` separately.

## The curve

[map](mod.rs) takes 0–65535. Square slider positions (Mi A3 `laurel_level_for`)
and use linear nits fractions directly. Map onto `ONEIOS_BRIGHT_MIN` (default 1)
through `ONEIOS_BRIGHT_MAX` (at most `max_brightness`). The Snapdragon S26
and S26 Ultra rows use 2300, the S26 Ultra manual maximum. `ONEIOS_BRIGHT_NITS`
defaults to a nominal 500 nits for iOS. Neither endpoint measures emitted light.

- Hosted `OB_CH_BRIGHTNESS` carries `OB_BRIGHT_QUERY` → `OB_BRIGHT_STATE`,
  `OB_BRIGHT_SET`, `OB_BRIGHT_POWER` and `OB_BRIGHT_ALS`.
  `Bright::set` schedules fades in 16 ms steps without blocking.
- `Bright::set_native` batches nonzero instantaneous linear updates while an
  AOD-capable panel is on. Replace the target within 8 ms of the first update
  without extending that deadline. Zero, fades, power and cap changes bypass it.
- A failed write leaves `written` unchanged for retry. Log the first failure
  and each 64th until success. With `ONEIOS_BRIGHTNESS_HOLD_OFF=1`, retain a
  new level set during Off until wake and discard a following zero. The S24
  Ultra default writes through. Both behaviors have host coverage
  ([S25+ source](https://github.com/Clysmic590/OneIOS-s25plus/commit/ddb13693)).

## Start and restore

Open saves the original brightness. If the switch left zero, light the panel
at `ONEIOS_BRIGHT_START` (default 50% slider, 25% light). Report that level
and restore it instead of zero. `Bright::shutdown` on SIGTERM joins workers,
always rewrites the saved start level in case another writer intervened, wakes
the controllers and disables any sensor it enabled. The normal close budget
is 300 ms. SIGKILL skips cleanup. Check the switch's `control/base/backlight`,
One UI restoration and input after return. An asleep IC may need the framework
to wake it.

## The touch IC follows the display

On the S24 Ultra, sleeping the touch IC on a zero nits report disabled touch
even after brightness rose. The bridge uses framebuffer power changes or a
power-key press. A level of zero only reaches the panel floor.

| Event | Order |
| --- | --- |
| Open or On, including repeats | Apply the lit target, then `2,0` and `2,1`. |
| Off | Send `1,0` and `1,1`, then apply the floor. Preserve the wake target. |
| AOD on OLED | Keep or wake touch and dim. On a blocked request use Off and ignore late clock updates. |
| Power key | Wake regardless of cached state. A subsequent Off can put the IC to sleep again. |
| Close | Restore the panel, then wake touch. |

Samsung requires `state,event` (early 0, late 1). A bare `1` does nothing.
Only `/sys/class/sec/tsp*/enabled` for `sec_touchscreen` qualifies. The wake
gesture setting `ONEIOS_TOUCH_WAKE_GESTURE` defaults on (`aot_enable,1` on
the sibling `cmd`). `touch-sleep=0` / `ONEIOS_TSP_OFF=0` suppresses sleep,
as does an absent framebuffer Off event. Log the first three controller
write failures. `brightctl` leaves the touch directory disabled by default.

For a selected S Pen, `ONEIOS_PEN_IC=1` adds `sec_epen/enabled` only if its
optional input link names `sec_e-pen`. Wacom `2,1` enables positions and
`1,0` enters screen-off survey. A missing node leaves the panel functional.
Touchpads and unrelated devices never qualify.

### Always On Display

`ONEIOS_AOD` overrides automatic OLED/LTPO detection. Unknown panels need
evidence such as `vrr_lfd` or an `AMS`/`AMB` family code. Skip incomplete UTF-8
prefixes. The word `SAMSUNG` alone cannot identify OLED.

IDPW and `brightness.sock` can request AOD in either order. Dim on first
entry only. Recover the last lit target under `ONEIOS_AOD_DIM_LEVEL` (slider
4096 by default). If the default rounds to Off, use the next step only when
it costs ≤1% of range. Explicit nonzero settings take precedence. Ignore
fade values that round to Off, accept dimmer lit values and retain separate
output caps. Compare linear targets and squared slider caps in panel units
on wake. No panel refresh rate is selected here.

## The light sensor

Prefer sensor-hub `ambient_light` through `Bright::als_feed`. Native panel
sensor 6 reports XYZ with Y in lux. For all-zero input the iKernel HID event
uses D65 at one millilux in color fields alone. Cached lux and automatic
brightness stay zero. See [#467](https://github.com/akshaynexus/OneiOS/issues/467).

### Rear sensor fallback

Samsung can read `als_rear` (STK6D2x, I²C 0x47) by evdev name without grabbing.
Treble needs an external source or `hw-backend-fallback=1` for this lookup.
Enable via `/sys/class/input/eventN/device/enable` if necessary and retry
after 3 s without reports because the camera HAL shares the switch.

`REL_RY` clear, `REL_X` infrared and `REL_RX` UV carry gain-normalized averages
plus one, then `ABS_Y/Z/RX` gains and `EV_SYN`. Samsung also exposes
`als_ir`, `als_clear`, `als_uv` and `als_raw_data` under `/sys/class/sensors/als_rear`.
Multiply clear counts by `ONEIOS_ALS_SCALE` millilux (default 1000, uncalibrated).
Compare with two known illuminances. A phone lying face up can read darkness.
Send changes of at least 10% or 1 lux, whichever is larger, at most five per
second and at least once per 2 s while readings continue.
