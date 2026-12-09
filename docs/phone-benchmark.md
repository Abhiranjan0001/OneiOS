# OneiOS native-120 Hz benchmark

From the repository root, run `scripts/phone/benchmark-run.sh run-01` with a guest already running, `oneios-tool` on PATH and ADB available. To choose a phone, set `ANDROID_SERIAL`. To use a different CLI executable, set `ONEIOS_TOOL`. The runner is operator-led and never modifies the phone or uploads logs.

## A/B protocol

- S24 Ultra, native 1440 × 3120 and 120 Hz, same brightness, ambient temperature, Wi-Fi and charging state. Prefer unplugged per run if ADB is available wirelessly. Start within 1°C of the same case temperature. Use the same cached long page and app content. Keep orientation fixed for this test.
- Run each build three times from a cool start. Follow the four 60-second prompts, noting completed lock/unlock and app-open cycles. Lock phases deliberately contain static/off periods and must not be scored as sustained 120 FPS. For unlock or app-launch latency, record the time to first visible response separately; this collector does not measure input-to-present.
- Target: case peak at or below 40°C, with no thermal warning. If the case exceeds 40°C, feels hot, or a warning appears, stop and cool the phone. The script does not enforce a live cutoff. Read the case temperature separately if live logs are unavailable. Do not disable thermal protections.
- During continuous scrolling, aim for one newly presented frame per 8.33 ms refresh, with no two-refresh gaps. 120 Hz panel mode isn't proof of 120 FPS. The report uses completed KMS flips divided by actual logged time. It excludes partial windows and trims the approximate host-log boundaries; older logs may lack measured completions or percentiles. Its p99 is the worst reported included window, not a pooled percentile or a count of misses. Proving zero misses requires per-frame active-workload presentation timestamps; this tool won't claim that from aggregate logs.
- Raw logs can contain identifiers or account details. Leave the run directory private. Share only the checked report and setup notes.

For a saved log: `scripts/phone/benchmark-report.sh xnuhost.log`. That's a mixed-session report, not a benchmark. To label verified timestamp ranges: `scripts/phone/benchmark-report.sh xnuhost.log scroll 120.0 180.0 apps 190.0 250.0`. Use the number in brackets in the host log, not wall-clock time.

## Safari background-audio check

Disconnect AirPlay and Bluetooth so the route is the phone speaker. Start a local, unprotected AAC clip manually in Safari. Confirm audible playback for 15 seconds, go Home for 30 seconds, then return. Restart playback and repeat with Lock for 60 seconds; record whether it continued audibly, and whether it resumed by itself after unlocking. Repeat separately with YouTube Music only using the account and player mode that support background playback on stock iOS. Do not change account, content, or transport between builds.

Keep times for Home, Lock, Wake, and the first audible pause. Use `oneios-tool phone log --file xnuhost` to check host PCM sample totals and underruns, and `oneios-tool phone ioslog` to check WebKit playback state, media assertions, and route changes. A deliberate page pause is not a host underrun. Compare the same page, account, and speaker route on stock iOS if available. Never upload raw logs without redaction.

For a successful result, report the hardware run, full-resolution mode, case peak, workload-specific presentation metrics, and separate Home/Lock audio outcomes. Missing measurements are not passes.

The self-contained `scripts/phone/safari-audio-control.html` fixture generates a two-minute WAV tone in a standard HTML media element and logs playback and visibility events locally. Serve the fixture from an ordinary trusted local web server and open it in Safari; no account is needed. Use this built-in PCM control in addition to the AAC and YouTube Music checks, not as a replacement.

## Automatic takeover workloads (S24 Ultra, no guest passcode)

Build the CLI with the usual Cargo command. Launch the verified guest with `oneios-tool cycle --only switch,watch`. Set `ONEIOS_TOOL` to the newly built CLI; if multiple ADB devices are present, set `ANDROID_SERIAL` explicitly. Use a new output directory per run.

```sh
scripts/phone/benchmark-auto.sh out/bench-lock lock-wake
scripts/phone/benchmark-auto.sh out/bench-safari safari X Y
scripts/phone/benchmark-auto.sh out/bench-apps apps X1 Y1 X2 Y2
scripts/phone/benchmark-auto.sh out/bench-audio audio PLAY_X PLAY_Y
```

For Safari and apps, begin on a known Home Screen layout and supply percent coordinates for those icons. Preload the fixed test page before the Safari run. For audio, begin on the known Safari page and supply the Play button location. The driver automates tap, scroll, Home, lock, and wake; it does not log in or select arbitrary icons. Keep the guest in portrait. It checks the Samsung lrp case sensor between actions and stops if the reading is unavailable or above 40°C. A workload abort does not disable the existing safety protections. Return with `oneios-tool phone return` or the hardware return chord.

The audio run collects foreground, Home, locked, and wake logs. Host PCM movement is evidence that frames reached the speaker bridge, not that the signal was audible or that YouTube Music granted playback. Verify actual page state and speaker output before marking a pass.

For a single command that checks the staged files, boots, runs the specified workload, and returns to One UI even on a thermal abort, use `ANDROID_SERIAL=SERIAL ONEIOS_TOOL="$PWD/tools/oneios-tool/target/release/oneios-tool" scripts/phone/benchmark-cycle.sh out/test-run lock-wake`. Coordinate-based phases require the stated initial screen, so use the already-running runner to prepare those screens.
