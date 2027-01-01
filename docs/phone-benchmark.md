# Measure display and audio performance

Use the [host CLI](building.md) and an authorized rooted test phone. The
[runner](../tools/oneios-tool/crates/oneios-phone/src/benchmark.rs) accepts
Galaxy S24 Ultra (SM-S928, 1440 × 3120 at 120 Hz) and S25 Ultra (SM-S938, display helper).
Select the phone explicitly. Keep logs, screenshots and account data private.

## Compare two builds

1. Record the engine, image and plug-in hashes, settings, display path, page and app state.
   Change only the component under test. Match coordinates, brightness, network, charge state
   and ambient temperature. Cool back to comparable case, SoC and battery readings.
2. Keep thermal controls enabled. The runner rejects invalid case readings and stops outside
   15–55 °C. `--boot` requires 15–38 °C. Independently, **battery ≥55 °C** triggers
   [takeover return and a latched CPU cap](hardware-power.md#takeover-clock-and-return-policy).
3. For an authorized S24 Ultra boot, [verify the installed guest](build/phone.md#boot-an-installed-system)
   first. `--boot` calls `switch`, supports only idle and lock/wake, and requests return on exit.
   Check `return.txt` and [One UI recovery](../oneos/recovery.md) even on failure.
4. Other runs require a live guest in portrait. Start Safari, apps and stutter on Home.
   Preload the Safari page. Start audio on its play control. Replace coordinates with percentages
   from 1 to 99. Select one command per run and give it a new output directory under an existing parent.

```sh
oneios-tool phone --serial SERIAL benchmark run out/bench-lock lock-wake --boot
oneios-tool phone --serial SERIAL benchmark run out/bench-idle idle --boot
oneios-tool phone --serial SERIAL benchmark run out/bench-safari safari X Y
oneios-tool phone --serial SERIAL benchmark run out/bench-apps apps X1 Y1 X2 Y2 --app-dwell-ms 4000
oneios-tool phone --serial SERIAL benchmark run out/bench-audio audio PLAY_X PLAY_Y
oneios-tool phone --serial SERIAL benchmark run out/bench-stutter stutter X Y
```

Stutter alternates Home flicks and app launches. Apps uses a fixed tap-to-Home dwell
(1,500–10,000 ms, default 4,000). Match `apps-workload.txt` across runs.
This workload cannot measure when an app becomes usable.

## Interpret the report

```sh
oneios-tool phone benchmark report xnuhost.log
oneios-tool phone benchmark report xnuhost.log scroll 120.0 180.0 apps 190.0 250.0
```

Use non-overlapping monotonic windows. Compare confirmed KMS flips over complete reporting
intervals on the same atomic or page-flip path. The report gives the worst window's p95
and p99. A 120 Hz mode, static content or mixed windows cannot establish sustained 120 FPS.
Check per-frame timestamps throughout active motion to rule out missed refreshes.

For a regression, align `frame-gap:` runqueue samples with `display:` copy, queue and flip
timing, GPU fences, `thermal: 30 s:` and `oneios-tool phone --serial SERIAL cpu --trace 30 --out CPU_LOG`.
Use `frame-gap-probe=1` only for authorized diagnostic runs alongside a fix. Restore the
prior value afterward. Keep it off or identical across comparison runs.

`frame-slow:` reports the worst guest flush over 8,333 µs per window at 120 Hz, split at
the first GPU submission. Missing submissions or fences are unknown. A nearby fence
alone cannot establish pixel ownership or GPU duration. Slow content can exceed budget
without skipping a panel refresh.

### Compare 1080 × 2340 guest rendering on S24 Ultra

Keep the panel at 1440 × 3120 and the guest at 1080 × 2340, both 120 Hz. A scaled 720p
guest is a separate mode. Before an authorized configuration change, save `conf show`
and `sums`. With the guest stopped, apply the same settings to both legs.

```sh
oneios-tool phone --serial SERIAL conf set display=drm width=1080 height=2340 hz=120
oneios-tool phone --serial SERIAL conf show
```

After a verified boot, confirm `KMS atomic modeset 1440x3120@120` (required by the runner)
and the guest dimensions in `display: drm, guest frame 1080x2340 at 120 Hz`.
Run the same Safari workload in separate baseline and candidate directories. Restore
previous values with `conf set` or `conf unset KEY` for previously absent keys.

`KMS ... by mode set` identifies legacy `SETCRTC`. Check centering and scaling separately.
Neither `SETCRTC` nor `DIRTYFB` completion counts confirm presentations.
[Native DMA-BUF scanout](native-supervision.md#zero-copy-dma-buf-kms-scanout) now supports
imported buffers and `RMFB` (ioctl `0xAF`, `0xBB` is `CURSOR2`). The
[earlier S25 capture](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/phone-benchmark.md#L97-L108)
had zero DMA-BUF frames.

## Safari background audio

Use the phone speaker with Bluetooth and AirPlay disconnected. Start with owned,
unprotected AAC or the [offline media fixture](../scripts/phone/safari-audio-control.html).
It records playback and visibility locally. For YouTube Music, match a page, account
and mode with background playback on stock iOS.

Compare foreground, Home, Lock and wake captures. Align audible playback with WebKit
state, media assertions and host PCM totals. Check SoC, case and battery separately.
Missing samples, interrupted runs and host frames alone cannot prove audible playback.

## Apple Account rejection check

Keep this test separate from performance runs. It covers Settings on an S24 Ultra with
native iKernel and the tested iOS 27.2.1 layout. Use only an authorized test account.
`benchmark apple-account run` records the phone time and submits a single negative test.
Keep the private prompt and response on the test systems. Inspect the Settings dialog.

After the response, collect the saved attempt in the same session directory.

```sh
oneios-tool phone --serial SERIAL benchmark apple-account collect out/private/account-check
```

Add `--stopped` only after returning from that same boot. If logd has not persisted the
response, collect again after the trace arrives. Each capture contains the account log,
text and JSON reports and `xnuhost.log`. The report gives the AuthKit error chain.
An SM-S928B capture took 8.8 s for 99 MB of traces and 47 KiB of selected text.

## Apple Music radio and streams

Open Apple Music in a live iKernel session. Select the Radio tab for the station
check or queue a song for the stream check. Use a fresh private output directory
for each run.

```sh
oneios-tool phone --serial SERIAL benchmark apple-music out/bench-radio --mode radio
oneios-tool phone --serial SERIAL benchmark apple-music out/bench-stream --mode stream
oneios-tool phone --serial SERIAL benchmark apple-music out/bench-obs --mode observe --no-screenshots
oneios-tool phone benchmark apple-music --analyze out/bench-radio --mode radio --json
```

Radio is the default mode. Tap coordinates are screen percentages, `18,19` for
Radio and `79,88.5` for stream. Override them with `--tap-xy X,Y` or use
`--dismiss-alert` to tap OK at `50,55.5` first. Observe mode rejects both tap
options. The CLI takes a [direct GPU snapshot](phone-takeover-screenshot.md) unless
you pass `--no-screenshots`. `--json` writes one verdict to stdout. A failed check
exits nonzero. `--dyld-cache MAIN` overrides cache detection.

Radio tiles can move, so check the grid with
`oneios-tool phone screenshot --out out/private/radio-grid.png` first. On the S24
Ultra on 2027-01-01 the default tap selected Club. Apple Music 1 was the center
tile at `--tap-xy 50,19`.

The default window is 12 s because the speaker reports every 10 s and on stop.
`--wait-secs N` accepts 1 through 30. Shorter runs can miss the speaker report.
`playback_active` requires both of these in the captured logs with no playback
errors.

- The last recognized player state from Music is playing.
- The speaker report shows played frames and a nonzero guest PCM peak.

A recognized `MPCEnginePlayerError Code=8` cancellation with the exact
`[Queue replaced]` reason clears only when the same Music process later reports
playing. An unresolved cancellation, a mixed error, another process or a later
idle state still fails. A direct station failure or native player error 13 (asset
load) or 20 (lease prevention) leads the summary ahead of an AMD header warning,
and the warning still fails its own check. An asset error alone does not show that
Music displayed "Sign-In Required". Microphone input, a successful request, a
synthetic lease response and a requested playback rate do not establish playback.
A failed check can mean a signal was missing from the capture. The speaker report
covers all guest audio and cannot establish what was audible.

[Capture](../tools/oneios-tool/crates/oneios-phone/src/benchmark/apple_music.rs)
records the session PID, phone UTC clock, service health and starting offsets of
the host, service and MusicBridge logs in one ADB call. When the MusicBridge log
exists at the start, new entries are saved in `bridge.log`.
`phone log --file musicbridge` selects the newest regular
`<UUID>/tmp/oneios-music-bridge.log` under the native app data directory and
rejects symlinks. A Radio request failure there supplies the domain, code and up
to two underlying errors even if `ioslog.txt` is empty. A station failure or a
callback with no tracks fails the request check even when another request in the
window succeeds. A positive track count alone cannot establish playback. Offline
analysis accepts captures without `bridge.log` and leaves the original reports
unchanged. Use `--mode radio` for every station, including International
Broadcasters.

After the wait window the CLI pulls the newest `.tracev3` files from
`diagnostics/Persist` and `diagnostics/Special`, caching `uuidtext/` per session
PID under `<out_parent>/.oneios-uuidtext-cache/<pid>/`.

SM-S928B on iKernel 24C69 transferred about 90 MB in 19 s cold and 6 MB in 10.8 s
with cached UUID text, including a 6 s playback wait. Run
`cargo test -p oneios-phone` from `tools/oneios-tool` to check the classifier,
file handling and cache layout. On 2027-01-01 offline replay of 13 Radio, seven
stream and one observe capture removed two false `playback_active` passes based on
microphone input. All 21 overall verdicts remained failures. A separate 12 s
observe run on the S24 Ultra produced one JSON verdict identical to the saved
report, with no playing state or nonzero speaker PCM. Live playback results are in
[the Apple Music record](guest-services.md#s24-ultra-playback-checks-2027-01-01).
