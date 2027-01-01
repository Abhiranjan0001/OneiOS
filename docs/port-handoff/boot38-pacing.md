# Galaxy S24 Ultra display pacing and AOD boosts

Boot 38 on SM-S928B predates the [native power controls](ikernel-power.md)
in [PR 275](https://github.com/akshaynexus/OneiOS/pull/275). The [December 14, 2026 capture](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/boot38-pacing.md) separates
compositor submissions from scanout.

| Observation | Evidence |
|---|---|
| Unlocked drag | 2,884 submissions in 27.98 s (103.07 FPS), then 3,423 in 29.10 s (117.63 FPS). No drops, release waits or present warning over 50 ms. Slowest window sent all 48 in 1.29 s. Nearby backboardd used 53.6 ms GPU in 1.1 s with ≤1 ms delivery delay. |
| Lock / poster | Five warnings preceded a pipeline-create reply wait (command 525). Four more during poster work coincided with 670 ms GPU/s and all 39 presents delivered. Check upstream of KMS before assigning cause. |
| Wallpaper | 119.2 controller FPS and 1,201 flips over 10 s. GPU coverage and deadlines remain separate questions. |
| Wake | 2,959 active and 3,251 locked threads. A 496-thread clamp readback followed the key by 66 ms including scheduling. The old watchdog walked threads before applying the GPU floor. |
| AOD | In 127 s without a power key, 27 hold releases but only two single-frame minute updates. Bursts 13 and 27 affected 501 and 500 threads. Host CPU was already 204% of 800%, xnuhost 4%. |

AOD previously allowed finger or pen input to restart a 1,200 ms hold.
Either brightness or `IDPW` reporting AOD now blocks contact boosts while
retaining input and scanout. Delivered power, accepted double taps,
animation and guest wake still qualify. On after a key renews the hold
without a second `touch_wake` write (previously 99 ms apart). Apply the
thermal GPU floor before CPU scans.

## Validation

[Host tests](ikernel-power.md#validation) covered both notification orders,
PMIC key edges, tap, AOD animation, guest wake, restoration and floor order
(625 passes, three ignored). Android checking passed. Strict Clippy retained
display hook and mock scheduler findings.

For an authorized comparison with only `bin/xnuhost` updated, run
`oneios-tool phone ikernel bench --seconds 30 --save drag.log`,
then `oneios-tool phone inject power`. Observe two minute ticks after
`panel power aod`. Non-waking contacts should cause no repeated
`ui uclamp: burst` or `gpu boost: hold released`. Check `panel power on`,
resumed flips, idle floor restoration, thermal windows and late presents.
