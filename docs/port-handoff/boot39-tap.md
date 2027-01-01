# Native double-tap wake on the Galaxy S24 Ultra

In [Boot 39](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/boot39-tap.md#boot-39-baseline-2026-12-14), SM-S928 event7
`sec_touchscreen` advertised `KEY_WAKEUP` and axes 0–4095. Brightness
entered AOD with the touch IC awake. IDPW reported 1 Hz 1 ms later.
The GPU hold expired after 2.58 s. Neither capture showed a forwarded
firmware wake or raw contacts. Linked side-key presses restored the panel
at 120 Hz in 167 and 182 ms.

## Input policy

After [75bf48f7](https://github.com/akshaynexus/OneiOS/commit/75bf48f7fcc88481ddd041bd906380c94eb5e858), incidental AOD contacts cannot renew the GPU hold.
[The reader](../../runtime/xnuhost/src/ikernel_host/touch.rs) also
recognizes ordinary slots on an eligible SM-S928 touchscreen advertising
`KEY_WAKEUP`. Either power channel may announce AOD first. Explicit Off
excludes raw recognition. Firmware wake remains valid from Off or AOD.

- Forward all frames. Require two single taps of 15–220 ms each with
  30–350 ms between first lift and second press. Normalized distance
  with doubled vertical delta must stay within 0.05 per tap and 0.12
  between taps. Reject extra fingers, slot replacement, dropped reports
  and failed writes.
- Recheck AOD on second lift, then send one Consumer/Power down-up pair.
  Both paths share 800 ms debounce on success. Failure earns no boost
  or debounce. Only iOS changes power. Side keys stay shared.
- `touch-wake-gesture=0` or `ONEIOS_TOUCH_WAKE_GESTURE=0` disables both paths.

## Validation

[PR 275](https://github.com/akshaynexus/OneiOS/pull/275) passed host and Android link checks. The [scanout test fix](https://github.com/akshaynexus/OneiOS/commit/8ed58f1deb9b042d9f4557dab5922c7b1fbcde9f)
waits for fake framebuffer destruction after the release packet, and
pen-hover coverage checks the exact minimum distance. From `runtime/`,
run `cargo test --locked -p xnuhost --lib ikernel_host::touch::`.

Physical thresholds remain unverified. For an authorized test, [update
only xnuhost](../build/v54.md#choose-the-component). After `panel power aod (dimmed)`
and `gpu boost: hold released`, try a tap, drag and double tap. Expect one
`native touchscreen wake gesture` (AOD double tap or KEY_WAKEUP),
`linked=true`, iOS `panel power on, refresh 120 Hz` and resumed flips.
Ordinary contacts must leave `ui uclamp: burst` idle. Check the GPU
floor and `thermal: 30 s`, no active-screen lock, firmware wake from Off,
side key and [return to One UI](../build/phone.md#boot-an-installed-system).
