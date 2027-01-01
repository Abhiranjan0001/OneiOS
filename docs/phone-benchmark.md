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

Start with Music open in a live iKernel session. Check the control positions first.
`radio` is the default. Use `observe` without `--dismiss-alert` to avoid taps.

```sh
oneios-tool phone --serial SERIAL benchmark apple-music out/bench-radio --mode radio --tap-xy 18,19 --wait-secs 6
oneios-tool phone --serial SERIAL benchmark apple-music out/bench-stream --mode stream --tap-xy 79,88.5 --wait-secs 6
oneios-tool phone --serial SERIAL benchmark apple-music out/bench-obs --mode observe --wait-secs 4
oneios-tool phone benchmark apple-music --analyze out/bench-radio --json
```

`--wait-secs` accepts 1–30 (default 4). `--dismiss-alert` first taps OK at 50,55.5%.
`--dyld-cache MAIN` overrides cache detection. `--no-screenshots` skips the
[direct GPU snapshot](phone-takeover-screenshot.md).

[Capture](../tools/oneios-tool/crates/oneios-phone/src/benchmark/apple_music.rs) batches
PID, SAPD health, log offsets and phone UTC. It reads recent Persist and Special traces
since that point, linking `native/db/uuidtext` to `<out_parent>/.oneios-uuidtext-cache/<pid>/`.
Check `sapd_health`, `fairplay_mach`, `amd_headers`, `radio_get_tracks`, `lskd_drm`
(`SIGILL` or early exit) and `playback_active` (excludes microphone-only activity).

SM-S928B on iKernel 24C69 transferred about 90 MB in 19 s cold and 6 MB in 10.8 s
with cached UUID text, including a 6 s playback wait. Host tests `apple_music` and
`pulllog::native` in `oneios-phone` cover classification and cache layout.
