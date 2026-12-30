# Native-display benchmarks

Build `oneios-tool`. Use an explicitly selected S24 Ultra, the same native 1440 × 3120 at 120 Hz, brightness, ambient temperature, network, charging state, page and app content for each build. Start close to the same case temperature. Do not change thermal protections.

```sh
oneios-tool phone --serial SERIAL benchmark run out/bench-lock lock-wake --boot
oneios-tool phone --serial SERIAL benchmark run out/bench-idle idle --boot
oneios-tool phone --serial SERIAL benchmark run out/bench-safari safari X Y
oneios-tool phone --serial SERIAL benchmark run out/bench-apps apps X1 Y1 X2 Y2 --app-dwell-ms 4000
oneios-tool phone --serial SERIAL benchmark run out/bench-audio audio PLAY_X PLAY_Y
oneios-tool phone benchmark report xnuhost.log
oneios-tool phone benchmark report xnuhost.log scroll 120.0 180.0 apps 190.0 250.0
```

## Apple Account rejection check

On the Galaxy S24 Ultra running native iKernel with the tested iOS 27.2.1 layout,
open Settings > Apple Account > Sign in Manually and focus the empty email
field on the phone. The command prompts privately for a test account email,
then uses the keyboard link and the phone's sequence timing to submit one
generated incorrect password. Use a test account you control.

```sh
oneios-tool phone --serial SERIAL benchmark apple-account run out/private/account-check
# Once Settings shows its response:
oneios-tool phone --serial SERIAL benchmark apple-account collect out/private/account-check
```

The collector uses the saved phone UTC time and writes the Apple Account log,
the text and JSON reports, and `xnuhost.log` in a new capture subdirectory.
It can run during takeover or with `collect --stopped` after returning from that
boot. If logd has yet to persist the response, collect again after it writes its
trace. The sequence leaves the response in Settings for inspection.

On the Galaxy S24 Ultra (SM-S928B), an attempt-scoped export took 8.8 seconds
after the relevant traces were available. It transferred 99 MB of native traces
and wrote 47 KiB of selected text. The report records the AuthKit error chain
observed in that window. Check the Settings dialog for the user-facing result.

## Apple Music radio and stream check

On a live iKernel session with Apple Music open, `benchmark apple-music` runs a
fast fix-and-verify check for Radio or catalog stream playback without pulling a
full log archive:

```sh
oneios-tool phone --serial SERIAL benchmark apple-music out/bench-radio --mode radio --tap-xy 18,19 --wait-secs 6
oneios-tool phone --serial SERIAL benchmark apple-music out/bench-stream --mode stream --tap-xy 79,88.5 --wait-secs 6
oneios-tool phone --serial SERIAL benchmark apple-music out/bench-obs --mode observe --wait-secs 4
oneios-tool phone benchmark apple-music --analyze out/bench-radio [--json]
```

Options: `--mode radio|stream|observe` (default `radio`), `--tap-xy X,Y`
(screen percentage; defaults `18,19` for `radio` and `79,88.5` for `stream`),
`--dismiss-alert` (tap OK at `50,55.5` first), `--wait-secs N` (`1..=30`,
default `4`), `--dyld-cache MAIN` (auto-detected if present), `--no-screenshots`
(screenshots use the direct GPU framebuffer snapshot, never `--photos`), and
`--json`.

Before tapping, the command batches the session PID, `oneios-sapd.log` and
`xnuhost.log` byte offsets, phone UTC clock, and `sapd /health` into a single
ADB call. After the wait window, it pulls only the newest `.tracev3` files from
both `diagnostics/Persist` and `diagnostics/Special` and caches `uuidtext/`
locally per live session PID under `<out_parent>/.oneios-uuidtext-cache/<pid>/`
(symlinked into `native/db/uuidtext`), then decodes only Music, FairPlay,
`lskd`, and audio processes since the start timestamp. It classifies
`sapd_health`, `fairplay_mach`, `amd_headers`, `radio_get_tracks`, `lskd_drm`
(`SIGILL` and premature `exit(...)`), and `playback_active` (excluding
microphone-only audio lines).

On the Galaxy S24 Ultra (`SM-S928B`, iKernel iOS 27.3 `24C69`), a cold run
transferred ~90 MB in ~19 s; subsequent runs in the same boot session reused the
cached `uuidtext/` tree and transferred ~6 MB in ~10.8 s total (including a 6 s
playback wait). Host unit tests (`cargo test -p oneios-phone` `apple_music` and
`pulllog::native`) cover the offline classifier and window-pull cache layout.

`--boot` starts a verified staged guest for idle or lock/wake, only at 38°C case or cooler, and requests and verifies One UI restoration on exit. Runs stop above 55°C case (40°C before 2026-12-12, raised by the owner; the runtime thermal steps and CPU cap still apply). Other phases require a running guest and a known portrait initial screen: Safari and apps start on Home, and Safari must have the test page preloaded. Audio starts on the prepared Safari page. Coordinates are screen percentages. Use the actual built command; no shell wrappers.

The `apps` phase waits four seconds after each tap before sending Home, instead of interrupting a slow launch at 1.5 seconds. Use `--app-dwell-ms` (1500–10000) to choose a longer dwell for slower apps or match an existing run. Keep it identical across A/B runs; the selected dwell is saved in `apps-workload.txt`. This workload does not detect when an app is ready or measure tap-to-content latency.

The report uses confirmed KMS flips and reported window durations. It excludes partial windows. Its p99 is the worst included window, not pooled. Static, locked and mixed runs are not sustained-motion FPS. Proving no skipped refreshes requires per-frame active-workload timestamps. Native 120 Hz is not proof of 120 FPS.

Keep raw run artifacts private. Never upload raw device logs without redaction.

### Finding what made an animation slow

For a short diagnostic run, set `frame-gap-probe=1` before boot (or enable it in Switches), reproduce one workload, and save the runtime log. Turn the probe off afterward. It samples host scheduling and should be off for final comparison runs unless both legs use it.

- `frame-slow:` summarizes guest flush intervals over the 8,333 µs reference budget for 120 Hz. It prints the single worst interval each reporting window, split into time before first GPU submission and time from submission to the guest flush. A missing submission or fence is reported as unknown, not zero. A render fence observed inside that interval is a timing hint, not proof that it belongs to those pixels or measures GPU execution alone.
- Pair the monotonic timestamp with nearby `frame-gap:` host runqueue and `display:` copy, queue, and confirmed KMS flip statistics. An over-budget guest flush can be caused by intentionally slower content; it is not itself a missed panel refresh. Diagnose during a known active scroll or animation, not at idle.

## S24 Ultra: 1080×2340 guest render at 120 Hz

This is a separate comparison from the generic native 1440×3120 protocol above. Keep the **guest framebuffer at
1080×2340 and the S24 Ultra panel in its native 1440×3120 mode at 120 Hz in both baseline and candidate runs**. This
measures the requested 1080×2340 guest render; a 720p guest image stretched to fill the screen is a separate, opt-in
performance mode and is not a resolution fix or a passing result for this comparison.

DMA-BUF scanout is outside this change. The current `display=drm` path copies guest pixels into panel-sized DRM dumb
buffers; `runtime/xnuhost/src/display.rs` has no imported DMA-BUF scanout or RMFB ioctl path. The S25 capture with zero
DMA-BUF frames therefore does not validate such a path. Keep any DMA-BUF scanout implementation separate until a
compatible device reports successful scanned-out frames. If that code is added later, DRM's RMFB ioctl number is
`0xAF`; `0xBB` is CURSOR2.

Use DRM for both runs when evaluating the KMS `SETCRTC` fallback. Hold the display backend and selected presentation
path (`atomic`, `PAGE_FLIP`, or `SETCRTC`) constant; if the selected path differs, the runs do not isolate the candidate
change. Keep the image and guest plug-in hashes the same; the candidate runtime should be the only changed component.
Keep the app, preloaded page, scroll sequence and coordinates, brightness, network state, unplugged charging state,
ambient temperature, and thermal configuration identical. Start each run at comparable case, SoC, and battery
temperatures, and allow the phone to cool back to those temperatures between runs. Do not disable or change thermal
protections. The existing benchmark guard starts `--boot` runs only at 38°C case temperature or cooler and stops runs
above 55°C (40°C before 2026-12-12).

The session config keys `width`, `height`, `hz`, and `display` are accepted by `phone conf set`. For this comparison,
the intended values are `display=drm width=1080 height=2340 hz=120`; apply the same values for baseline and candidate.
For example, the documented command shape is:

```sh
oneios-tool phone --serial SERIAL conf set display=drm width=1080 height=2340 hz=120
oneios-tool phone --serial SERIAL conf show
oneios-tool phone --serial SERIAL sums
oneios-tool phone --serial SERIAL benchmark run out/s24-1080-baseline safari X Y
oneios-tool phone --serial SERIAL log --save out/s24-1080-baseline/xnuhost.log
oneios-tool phone benchmark report out/s24-1080-baseline/xnuhost.log
oneios-tool phone --serial SERIAL benchmark run out/s24-1080-candidate safari X Y
oneios-tool phone --serial SERIAL log --save out/s24-1080-candidate/xnuhost.log
oneios-tool phone benchmark report out/s24-1080-candidate/xnuhost.log
```

Use the same Safari page and coordinates for both active-scroll runs. Record the actual modes and selected paths, not
just the requested config: `xnuhost.log` must report `display: KMS 1440x3120@120` and `display: drm, guest frame
1080x2340 at 120 Hz`. The periodic `display: 10 s: KMS ... by mode set` line identifies the legacy `SETCRTC` path.
`SETCRTC` and `DIRTYFB` have no confirmed flip count, so their `completed` counters are not proof of panel presentations
and the benchmark report cannot establish their FPS. For a presentation-rate A/B, use the same DRM path with flip events
or signalled out-fences in both runs; evaluate the `SETCRTC` centering/scaling fallback separately and do not infer its
FPS from the mode-set counters. The benchmark report excludes partial windows. The panel's 120 Hz mode and the guest's
configured 120 Hz are not by themselves proof of 120 presented frames per second. Compare active-workload frame timing,
CPU traces (`oneios-tool phone cpu --trace 30 --out ...`), GPU/fence timing, and `thermal: 30 s:` SoC, case, and
battery readings across the matched runs.

No benchmark was run for this update: `adb devices -l` listed no connected phone, and the prescribed build host
(`ssh -o BatchMode=yes -o ConnectTimeout=7 akshay@100.76.16.53 exit`) timed out.

## Safari background audio

Use the phone speaker, disconnect AirPlay and Bluetooth, and use the same page and account as on stock iOS. Test owned/unprotected AAC or the included `scripts/phone/safari-audio-control.html` fixture before YouTube Music. The fixture uses a standard media element, makes no network requests and logs play/pause and visibility locally. For YouTube Music use an account and playback mode that support background playback on stock iOS.

Test foreground, Home and Lock separately. Compare timestamps, audibility, WebKit playback state, media assertions and host PCM totals; host frames alone do not prove the audio was audible. Compare case, SoC and battery readings separately. A stopped run or missing measurement is not a pass.
