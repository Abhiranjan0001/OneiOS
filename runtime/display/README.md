# The display helper

`oneios-display` presents hosted iOS frames over One UI when xnuhost uses
a shared-memory display (`display=shm`). SurfaceFlinger and the composer
own the panel. For direct DRM see [frame handoff](../../docs/idroid-frame-handoff.md).
For a dark layer during a running session see [recovery](#when-the-panel-goes-dark-while-ios-draws-2026-11-12).

`oneios-display --speaker-snapshot` is separate. Before iKernel takeover
it reads Media mute, index, maximum and the built-in speaker port through
AudioManager without creating a socket or layer. It requires a stable,
positive, unmuted result. See [speaker handoff](../../docs/hardware.md#ikernel-takeover-speaker-handoff).

## Build and host checks

Use the [runtime build prerequisites](../../docs/building.md), including
NDK 28.2.13676358, Rust `aarch64-linux-android`, JDK and `d8` from SDK
build-tools (`ANDROID_SDK_ROOT`, `ANDROID_HOME`, NDK's SDK or `PATH`).
Reflection avoids an `android.jar` dependency.

```sh
oneios-tool build runtime display OUT
cargo test --manifest-path runtime/Cargo.toml -p oneios-display
```

[The builder](../../tools/oneios-tool/crates/oneios-tool/src/build_runtime.rs)
also includes these files in `oneios-tool build runtime STAGE`, which
strips the three ELF files. Both paths run [ELF checks](../package/elf-check.sh)
against API 30 stubs.

| Output | Implementation |
| --- | --- |
| `bin/oneios-display` | [Static launcher](src/bin/launcher.rs) finds sibling library and dex in `../lib` or beside it. Execs `app_process` with the same pid. |
| `bin/displayctl` | [Static test client](src/bin/displayctl.rs) supplies a moving pattern or reads DRM state. |
| `bin/liboneios-display.so` | [Android JNI](src/jni.rs), `Java_OneiOSDisplay_n*`, socket, maps, stop signals and native layer. Rust `cdylib`, `jni` feature, `-Wl,-z,defs`, matching SONAME. Needs libandroid, libnativewindow, libdl, libm and libc. |
| `lib/oneios-display.dex` | [OneiOSDisplay.java](java/OneiOSDisplay.java), `javac` and `d8` minimum API 30. |

Display-only builds isolate `+crt-static` binaries in `$CARGO_TARGET_DIR-static`
(default `runtime/target/display-static`). [Portable tests](src/xhd/tests.rs)
cover protocol, fitting, format conversion, damage, posting and fences.
[displayctl tests](tests/displayctl.rs) use a stand-in helper.
[Mode tests](tests/java_modes.rs) run [TestModes.java](tests/TestModes.java)
when `javac` and `java` exist. [FramePerf](src/frame_perf.rs) has bounded,
allocation-free host tests. Its own helper log integration remains open.

On Linux `oneios-tool kernel display-capture --session DIR --out PREFIX`
can watch an existing PC session in place of the helper and write changed
PNGs. [Direct phone snapshots](../../docs/phone-takeover-screenshot.md) require
an awake, upright SDR iKernel session with `ikernel-gpuhost`. They cannot capture
this hosted helper’s screen.

<a id="how-the-layer-is-made-and-why"></a>
## Create the SurfaceFlinger layer

The root helper runs on One UI's side, outside xnuhost's mount namespace.
`app_process` needs SurfaceFlinger and servicemanager, even without zygote or
system_server. Like OneOSBootStatus, Java creates a parentless
`SurfaceControl.Builder` BLAST layer, `BLASTBufferQueue` and its `Surface`.
Reflection handles renamed methods. This avoids binding unversioned C++
libgui layouts and the NDK's parent requirement. Native code fills gralloc
buffers via `ANativeWindow` or a child SurfaceControl.

### Panel and projection

- Without `--takeover`, use the display manager's logical dimensions,
  `--logical` or the active mode. Leave panel settings alone. Vote for the
  highest refresh at that size with `setFrameRate`.
- With `--takeover`, read active and native modes via `DisplayControl`.
  Select the largest size at its highest rate and request its id every
  time. Open refresh ranges even if already native. Motion smoothness
  Standard can cap a 1440×3120 panel at 60 Hz despite the same resolution
  ([orumanayurpanjayat-ux 84cb2ef](https://github.com/orumanayurpanjayat-ux/OneiOS/commit/84cb2ef)).
  A 120 Hz mode has a different id. FHD+ is typically 1080×2340.
- Read desired specs, replace default mode and widen ranges. Try
  `setDesiredDisplayModeSpecs` on SurfaceControl or DisplayControl with
  token and specs, a trailing `false` or an array with `displayToken` set.
  Look for `via CLASS.setDesiredDisplayModeSpecs(2 args, array)`.
  [emiliauh df01af70](https://github.com/emiliauh/OneiOS/commit/df01af70)
  supplied the SM-S938U One UI 9 / Android 17 variants.
- When projected size changes on Samsung Android 17, bracket the request
  with `startChangeResolution(true/false)` if available. Stage target
  `setDisplaySize` and projection. Reapply actual dimensions and projection
  even when a stale grid remains at native resolution. This uses only
  transactions from [emiliauh 13a4d2fa](https://github.com/emiliauh/OneiOS/commit/13a4d2fa).
  No raw Binder fallback.
- For a different id or size allow up to 1 s (20 × 50 ms, split 10+10
  around resolution signalling when used). Keep the original target through
  transient missing ids. Otherwise skip the wait. On refusal retain the
  last valid active size. If unknown, xnuhost tries DRM before device fallback.
  Explicit guest dimensions win. DRM sessions select their own connector mode.

At native size expect `the frame is the panel's size: shown 1:1, not scaled`.
On mismatch the compositor centres the largest aspect-preserving fit over
a black layer (1320×2868 on 1440×3120 → 1436×3120 at x=2). Both are on top
of the built-in stack. The helper keeps the portrait frame unrotated.

<a id="what-it-does"></a>
## Frame delivery and buffer formats

### Socket protocol

The [portable core](src/xhd/mod.rs) and [system calls](src/sys.rs) are shared
with [xnuhost](../xnuhost/src/display.rs). Each [`SOCK_SEQPACKET` message](src/xhd/protocol.rs)
is 20 bytes, magic plus four little-endian u32 words. Pass fds by `SCM_RIGHTS`.

| Magic | Sender | Words and descriptors |
| --- | --- | --- |
| `XHDP` panel | helper | Width, height, Hz, flags. Bit 0 accepts direct frames. Sent before xnuhost sizes the guest. |
| `XHD1` hello | xnuhost | Width, height, byte stride, format. Frame memfd. |
| `XHDO` options | xnuhost | Flags, 0, 0, 0. Bit 0 serializes posts, bit 1 requests AHB. Follows hello. Older readers ignore it. |
| `XHDF` flush | xnuhost | x, y, width, height in memfd. No completion handshake. |
| `XHDM` memory | xnuhost | RAM bytes low/high, slots, bytes per slot. RAM and table memfds. |
| `XHDS` frame | xnuhost | Slot, sequence low/high, low 32 bits of monotonic send time in µs (0 before November 22). |
| `XHDA` done | helper | Sequence low/high, flags, 0. Through this sequence. Bit 0 failed, bit 1 unchanged. |

The guest can write the session folder. Require a socket, reject symlinks,
ignore unknown messages, clip damage and map only read-only. Each hello
dimension is 1–16,384. Require pixel-aligned stride covering one row,
at most 131,072 bytes, and a full image within the memfd.

[Direct tables](src/xhd/direct.rs) accept one memory announcement with two
sufficiently large fds, nonzero RAM, 1–64 slots of 64 bytes to 64 MiB each,
8-byte aligned. xnuhost uses four slots with at most 16,384 segments each.

- A 64-byte header carries u64 sequence and offset, then u32 stride, width,
  height, segment count, x, y, w, h and format. Each 16-byte segment gives
  u64 RAM-file offset and length. Publish sequence last with release ordering.
  Check the decoded and acquire-loaded sequences. Newest pending frame wins.
- Require format 1, valid dimensions, stride and segment count. Reject reused
  slots (`ESTALE`), wrapping row offsets and out-of-RAM segments (`EINVAL`).
  `copy_direct` handles pixels split across pages. On read failure or missing
  snapshot, answer `DONE_FAILED` so xnuhost resumes memfd copies.
  `--no-direct` requests that path from the start.

### Frames

[Reader and poster](src/xhd/run.rs) share a snapshot lock. The reader
answers a direct frame once captured. The poster waits for a buffer outside
the lock, fills it from one complete picture under lock and posts the newest
picture. Frames arriving during a wait can coalesce. No change means no post.
`display-post=serial` waits for the previous post before the next read.
[Guest flush acknowledgement](../../docs/gpu-pacing.md#120-hz-controls-and-acknowledgement-limits)
can occur earlier with `display-ack=send`.

1. [Snapshot](src/xhd/snapshot.rs) stores the 8-bit picture (~18 MB at
   1440×3120). Scan full rows because a newer slot can supersede unseen
   damage. View contiguous guest rows in place, using row scratch only
   across discontiguous segments. Ignore an incomplete row after failure.
2. Exact matches against a full snapshot skip hashing. Compare other rows
   in up to 24 horizontal tiles at width ≥256 (60 px each at 1440), four
   for smaller frames. Hash ignores X. Copy changed tiles and rehash the
   destination of a direct view so concurrent changes cannot stale the hash.
   `Snapshot::put` overlays console/2D memfd damage and invalidates its tiles.
3. Lock the entire layer buffer. [Buffers](src/xhd/buffers.rs) fills the
   union of changes since that buffer's previous post and this post's change.
   Identify windows by mapped address, AHB by slot. Fill whole for unknown
   or forgotten buffers (eight tracked), or on size mismatch.
4. Read `oneios-display: 10 s:` for frames, unchanged, posted, direct, rows
   changed/filled, guest read mean/max and delay from send, buffer wait,
   copy, `posted mean ... after the read's answer`, `buffers seen (K forgotten)`
   and `this process P% of a core`. The posting delay includes buffer wait
   and fill from the first pending change. `direct damage:` separates
   producer, scanned and snapshot bytes and counts equal rows.

The helper avoids `Surface::lock` copy-back. Its `mDirtyRegion - dirty`
accounting could lose another buffer's updates and briefly display an old
widget or page. `test_buffers` reproduced that on an 8×8 picture over 300
frames with three and four buffers, never two. The repair worked with one
to five buffers in arbitrary order. `test_run_answers_before_the_post`
confirmed 20 replies within 50 ms each despite 100 ms simulated locks,
with complete ordered posts.

### Colour

| Guest | Preferred buffer | Fallback |
| --- | --- | --- |
| 1, BGRX8 (QuartzCore `kCGColorSpaceSRGB`) | Opaque `BGRA_8888` (5), `SRGB` `0x8810000` | Swap to `RGBX_8888` (2) during copy. |
| 2, `display-format=rgba16f` | Window `RGBA_FP16` (22), `SCRGB_LINEAR` `0x18410000` | Encode clamped sRGB in BGRA8, losing extended colours. No snapshot or direct read. |

[Shared pixels](../core/src/pixels.rs) support linear extended sRGB primaries,
including P3 components outside [0,1]. `ANativeWindow_setBuffersDataSpace`
tags buffers. `--format` only chooses 8-bit layout. `--dataspace` can
override the tag, including historical `unknown`. SurfaceFlinger may select
another panel mode while the layer exists. The helper requests no brightness,
colour mode or HDR headroom. Check
`panel colour mode N (of ...); HDR types [...], luminance max ... nits, max average ..., min ...`,
`buffers tagged srgb (dataspace 0x8810000)`, and first-post format, tag
and guest pixels. See [guest rendering](../../kernel/patches/oneios-hosted/display/README.md).

<a id="write-only-buffers-display-presentahb-2026-11-25-not-booted"></a>
## Write-only buffers with `display-present=ahb`

[Portable presentation](src/xhd/present.rs) uses three frame-sized 8-bit
AHardwareBuffers with `CPU_WRITE_RARELY | CPU_READ_NEVER | GPU_SAMPLED_IMAGE | COMPOSER_OVERLAY`,
BGRA then RGBX. xnuhost requests this by default. `display-present=window`
uses the window. Helper environment `ONEIOS_DISPLAY_PRESENT=ahb|window` wins.

- [Child selection](src/xhd/child.rs) runs on first use after options arrive.
  Try `ASurfaceControl_createFromWindow` (API 29) on the BLAST surface.
  Otherwise use `nRun`'s parent layer via `ASurfaceControl_fromJava`
  (API 34, `dlsym` against API 30 linkage) and `ASurfaceControl_create`.
  This handles SM-S938B `S938BXXUDDZJB` reporting
  `no child surface of the layer (ASurfaceControl_createFromWindow gave none)`.
- The child inherits placement. `ASurfaceTransaction` sets buffer with
  unlock fence and damage region. First post sets visibility, opacity,
  dataspace and rate. Keep at most two transactions in flight. Wait up to
  1 s for completion and 200 ms for release. Select another free slot when
  possible. [Wait on actual releases](../../docs/idroid-frame-handoff.md#hosted-wait-on-the-release-fences).
- Track transaction ids, `on_screen` and deferred slots. On completion without
  a release fence while a newer post remains pending, hold both candidates
  for the newer completion and its real fence. This prevents tearing and
  misassigned release fences ([#109](https://github.com/akshaynexus/OneiOS/issues/109)).
  A broken fence does not free a slot.
- Missing option, unsupported format, `AHardwareBuffer_isSupported` failure,
  child/allocation failure, lock/post failure or timeout falls back to the
  window. Never overwrite an unreleased buffer. On exit wait up to 1 s,
  hide and detach the child in one transaction and release buffers.
  Java removes the parent in `finally`.

Look for `display-present=ahb: the child surface by ...`, `3 write-only buffers`
and `at most 2 posts in flight`, or `WHY: the window path`, `the window path from now on`
or `display-present=window:`. At shutdown check `N posts, C completed`,
locks waiting for in-flight posts, waits past 1000 ms and release waits.
Compare wait, fill, CPU share and frames per 10 s against window presentation.
Host `test_present_*` cases cover selection, ring, first-post damage, fallback,
timeouts, coalesced transactions and real release waits on a fake compositor.

<a id="in-a-session"></a>
## Session startup and return

When a switch uses the helper, the OneOS fork starts
`runtime/bin/oneios-display --session <stage>/session --takeover --wait 60`
from the verified runtime in its own session, cgroup `oneios_session`.
The guest cannot write `control/display.pid` or `control/display.log`.
A missing helper can leave the screen dark while iOS and return still work.
It takes no input devices, realtime threads or `/sys/power` controls.

```text
oneios-display (--session DIR | --socket PATH) [--takeover] [--wait SECONDS] [--logical WxH]
               [--hz N] [--format bgra|rgbx] [--dataspace auto|unknown|srgb|p3|scrgb|scrgb-linear]
               [--no-projection] [--no-direct]
```

`--wait` defaults to 30 s. Exit status is 0 on stop or clean close, 2 on
usage or missing files, 3 on socket/hello failure, 4 on buffer failure and
5 on framework exception (stderr trace).

### The OneOS boot screen and this layer

With `--session DIR`, `hold_first` defers posting until `DIR/ready`.
xnuhost marks the first nonblack guest frame or waits `ready-content-wait`
seconds after the first black guest frame (default 120, range 0–480,
0 accepts the first). Console frames do not qualify. Check at each flush
and every 250 ms until first post. Accumulate damage and fill the first
frame whole. A mismatch can draw the black bar layer sooner.
`--socket` and an already-ready session have no hold.

[OneOS fork 3876dd5 and November 15 evidence](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/runtime/display/README.md#L457-L480) explain
the handoff. Opaque layer z 2,147,483,646 covers the boot renderer at
2,000,000,000. Panel blanking sends a black frame on that same layer.
The feeder checks the registered helper's `first frame posted` or
`session/ready` plus `layer up`. `fix-bootui-handoff` starts with an empty
display log to exclude stale lines. The original 30 s no-draw and 600 s
no-ready protections remain separate.

On `3233fed` an empty memfd posted ~1 s after layer creation obscured the
boot screen until the Apple logo. Check the following sequence against
`control/bootui.log` and `control/bootui/renderer.log`. An all-black guest
can still time out to black.

```text
the first frame waits for DIR/ready ... the boot screen stays
display: the guest's first frame of its own: all black ...
guest ready: first frame with content, T s and N frames after the guest's first (black) frame
first frame posted (...; held T s for session/ready, N wakes for flushes not shown)
the boot screen ends
```

### Guest restart and return

An in-place restart, including first-boot Data initialization, can re-exec
xnuhost. On socket close without a stop, remove layers and reconnect only
in session mode (`connecting again (N of 8; a guest restart in place)`).
v0.1.30 with a fresh 27.2.1 image had logged `display: no helper connected within 10 s`
and gone dark before reconnect support. `--socket` exits 0 on close.
[Galaxy S26 #289](https://github.com/akshaynexus/OneiOS/issues/289) previously
showed 496 frames in 5 s but failed the 3 s exit check by reconnecting.

SIGTERM, SIGINT or SIGHUP removes layers. The return script ends the helper
after xnuhost (SIGTERM, 1 s, SIGKILL), then restores composer and restarts
SurfaceFlinger, clearing projection and mode changes. The watcher ends the
helper before return. Cgroup cleanup and dead-client layer removal cover
forced termination.

<a id="when-the-panel-goes-dark-while-ios-draws-2026-11-12"></a>
## Recover a dark panel while iOS keeps drawing

Only use these steps for an authorized, running **shared-memory** session.
First confirm that xnuhost is still flushing and return has not begun.

1. Read `oneios-tool phone log --file display`. Filter with
   `--grep 'panel modes|native mode|layer up|first frame posted|socket|layer removed'`.
   Check `panel modes: active WxH (mode id A, up to R Hz), native WxH at R Hz (mode id N)`
   and `refresh ranges open to R Hz`, `is not active after 1 s` or
   `the native mode was not asked for`. Distinguish scaling from layer loss.
2. For a lost helper, use `oneios-tool phone display-restart`. It refuses
   absent, starting or returning sessions. It checks the executable and
   `/proc/PID/cmdline` before stopping registered helpers (SIGTERM then
   SIGKILL, `--kill-after` defaults to 3 s). Reused unrelated pids survive.
3. Verify `layer up` and `first frame posted` in new log output
   (`--timeout` defaults to 30 s). The command preserves xnuhost and iOS,
   uses the switcher's arguments and stdin, init mount namespace,
   OOM score adjustment 0, session cgroup, pid file and log. If recovery
   fails, use `oneios-tool phone return`. A manual unregistered helper
   previously left the old boot screen visible after exit.

[Replacement options](../../tools/oneios-tool/crates/oneios-phone/src/session.rs)
`--lib PATH` and `--dex PATH` **install files**. They require separate
authorization. They check local types and SHA-256 against staged copies,
update `runtime.sha256` and any existing `runtime.ids` and affect future preflight.
Preserve originals. Each replacement can persist even if the next write or
[restart](../../tools/oneios-tool/commands/session.md#restart-the-display-helper) fails.
Check both files and the lists before retrying. Reverting to a complete matching runtime package after
return is a separate staging operation. Historical restart testing used
a stand-in phone.

| Symptom | Interpretation |
| --- | --- |
| `the socket closed after 7 frames`, `layer removed` | November 12 15:35, cause unresolved. Look for `xnuhost closed the socket` vs `reading xnuhost's socket failed: ...`. |
| `display: the helper's socket is gone (...): closed` | EPIPE, ECONNRESET or ENOTCONN. Other send errors including ENOBUFS and ENOMEM drop only that flush. `dropped, the socket kept (N so far)` logs once per 1,000. |
| `cannot locate symbol "ANativeWindow_getBuffersDataSpace"` | `1f7dd1f`, November 14. The splash remained while iOS drew. Check `-lnativewindow` and `-z defs` in the library build. |
| Flickering stripes, 100% of rows copied every still frame | Check RAM-file offset zero. The old window base read every page 16 KiB too low. |
| SIGBUS | Truncated frame memfd can end the helper. The session and return remain independent. |

<a id="the-phone-test-displayctl"></a>
## Verify the layer with `displayctl`

For a separately authorized display fix check on a rooted phone running
One UI, use the app's **Hardware checks → Display layer** with a matching
installed runtime. It runs [`displayctl test`](src/bin/displayctl.rs).
The full-screen pattern covers status and navigation for 5 s. This check
does not take over the panel or start iOS.

1. Check eight bars shaded darker at the top, left to right white, yellow,
   cyan, green, magenta, red, blue, dark grey. Red/blue reversal indicates
   layout mismatch. Look for smooth square motion and all four sides of
   the two-pixel white frame. WQHD+ reaches the edges, FHD+/HD+ scales.
2. Confirm One UI returns with original colours, resolution and brightness.
   Keep the full output including placement, format, frame count and
   `displayctl: ok` (connected, took frames and exited 0). The client
   stops a stuck helper after 3 s. If the client itself dies, identify
   only its standalone `OneiOSDisplay --socket` child before ending it.
3. For saved output, `oneios-tool checks classify display --exit N` reads
   stdin. The [catalog](../../tools/oneios-tool/crates/oneios-phone/src/checks.rs)
   sets a 30 s check limit.

**Low-level variants.** The app check has no custom argument interface.
For authorized variants the installed `runtime/bin/displayctl` accepts
the following syntax on the phone.

```text
displayctl test [--seconds N] [--size WxH] [--format bgrx|rgba16f] [--helper PATH] [-- helper options]
displayctl drm [PATH]
```

The test creates its own socket under `/data/local/tmp`, uses `--socket`
without a ready hold, and sends one union of the erased and new square
per step. Default 1440×3120 BGRX. Dimensions 16–8192 and duration >0 to
3,600 s. `--seconds 20 --size 1320x2868` exercises scaling. After `--` only
`--format rgbx`, `--hz 60`, `--dataspace unknown` or other valid values of
those options and `--no-projection` are allowed. Reject `--takeover`,
`--session`, `--socket`, `--lib`, `--wait` and `--logical` before launch.
`drm` reads KMS state (default `/dev/dri/card0`) without master or mode changes.

**Wide colour.** `test --seconds 20 --format rgba16f` adds eight patches
to the bottom quarter. Each sRGB primary precedes its P3 counterpart,
then white at 1.0 and 2.0. Expect `buffers tagged scrgb-linear (dataspace 0x18410000)`
and `first frame posted (... format 22 RGBA_FP16, dataspace 0x18410000 scrgb-linear ...)`.
`no buffer in format 22 RGBA_FP16 (...), using BGRA_8888` signals clipping.
P3 should look more saturated, mainly red and green. Record Natural vs
Vivid in One UI's Screen mode because Vivid stretches layers to panel
gamut. Equal whites are expected without `setExtendedRangeBrightness`.
Retain the panel luminance line for guest EDR/brightness comparisons.

<a id="not-done"></a>
## Measurements and remaining limits

- [November 11–23 sessions](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/runtime/display/README.md#L3-L27) showed backboardd frames on the panel.
  November 12 23:45 logged `1440x3120 buffer, stride 1472, format 5`.
  The [Rust port](../RUST.md) first displayed phone frames November 23.
  Earlier results below refer to the C implementation.
- [S24 Ultra 0.1.15, November 22](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/runtime/display/README.md#L370-L398) fixed RAM offsets.
  Motion changed 24–43% of rows, hashing 5.3–5.9 ms, buffer wait 4.3 ms,
  fill 0.5–1.0 ms (max 7.0), CPU 9–23% of a core. Send-to-layer mean
  10.4–11.5 ms, zero unacknowledged after 100 ms. Earlier double reads
  took 5.2–6.0 ms mean, 8.6–21.2 max.
- On M4 `-O2` at 1440×3120, stride 5888, scattered 16 KiB pages, the
  early one-pass design took 3.2–3.3 vs 9.2–9.3 ms unchanged and
  3.6–4.7 vs 9.3–10.2 ms at 30% changed rows. This predates row-view
  and equality optimizations. See [S24 validation](../../docs/s24-ultra-performance-validation.md).
- [YumikoHayamato cdb297bbf](https://github.com/YumikoHayamato/OneiOS/commit/cdb297bbf)
  supplied the C AHB design ported to Rust. S25 Ultra 1080×2340, 60 FPS
  simpleperf measured `dcache_inval_poc` 36%, `dcache_clean_poc` 31%,
  `arch_sync_dma_for_cpu` and `_for_device` 9% each, copy 10%.
  Cached `SW_READ_OFTEN | SW_WRITE_OFTEN` windows maintained the whole
  buffer. AHB reached 114 FPS at 17.1% of one core vs 60 at 49.5%.
  S24 Ultra has ~1.8× the pixels. One full 18 MB fill at 120 Hz costs
  ~2.2 GB/s plus snapshot work. Read-only guest pages count in both RSSes.
- Android 17 overload/projection changes and FP16 BLAST support need device
  confirmation, including 120 Hz under Motion smoothness Standard and
  physical vs logical resolution. Historical colour checks were 110 + 10
  on host. Memory-backed flushes can race writes. An early GPU fence could
  expose partial pixels, though none was confirmed. Tile hashes reflect
  the actual snapshot so a later frame can repair it.
