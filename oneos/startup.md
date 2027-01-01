# Startup and readiness

[Session ABI 1](interface.md) · [Boot checks](../docs/build/phone.md#boot-an-installed-system) · [Return](recovery.md)

## 4. How the switch starts xnuhost

[`oneios_switch.sh`](../runtime/scripts/oneios_switch.sh) runs preflight before stopping
One UI. **Read pending preparation messages even after `PREFLIGHT OK`.** A real switch
can modify the guest before a later refusal. Check the installed selection and scope
before switching. Never infer permission to install, repair or change engines.

### CLI and manager launch paths

- [`oneios-tool phone switch`](../tools/oneios-tool/crates/oneios-phone/src/phone.rs)
  calls `oneios_root.sh switch VERSION_CODE 1`. It skips the Kotlin add-on checks
  and omits optional app arguments. Verify the effective guest, engine and mode.
- The pinned [manager's Switch action](https://github.com/akshaynexus/OneOS/blob/f09d40318bc2d952a2df67ad896db61481661b51/app-android/app/src/full/kotlin/com/fahadali/oneos/session/OneiosJob.kt#L1299-L1325)
  first attempts to stage session scripts and boot-screen files. For iOS outside
  Gunyah, [add-on checks](https://github.com/akshaynexus/OneOS/blob/f09d40318bc2d952a2df67ad896db61481661b51/app-android/app/src/full/kotlin/com/fahadali/oneos/session/OneiosJob.kt#L1166-L1219)
  with an installed image can merge hosted plug-ins, place CoreFP or refresh SAPD
  before root preflight. A native kit can change independently of hosted plug-ins.
- Both paths can synchronize `oneios_switch.sh` and `oneios_return.sh` from the
  verified runtime. `phone preflight` checks the current top-level script directly.
  An earlier preflight cannot guarantee identical scripts or rule out extra writes.

For boot-only work, stop if the matching path would also install, update or repair
components outside the request.

### Process and mount contract

After stopping zygote, the detached switch runs `--inner` as root in a new mount
namespace. SELinux retains its prior mode. The [stage](staging.md#3-stage-on-the-phone)
covers `/data`. Android's `system`, `misc` and `user` under that directory must be invisible.
The phone still supplies `/system`, `/vendor`, `/apex`, `/dev`, `/proc` and `/sys`.

- Bind `runtime`, `image`, `config`, `control`, `bin`, `sapd-kit` and both session scripts
  read-only where present. BusyBox needs both mount paths for single files on the A56
  ([#73](https://github.com/akshaynexus/OneiOS/issues/73)). If remount fails, as on
  SC-51G with BusyBox 1.36, `xnuhost --ro-bind` retries the syscall. Abort if the
  scripts or control directory remain writable.
- Use `/data` as working directory, `/dev/null` as stdin and append stdout and stderr to
  `/data/session/xnuhost.log`. Run the manifest's `xnuhost` executable, static or linked
  only to `/system` and `/apex` libraries. This example starts hosted XNU.

```sh
/data/runtime/bin/xnuhost --session-abi 1 --mode takeover \
  --runtime /data/runtime --image /data/image --data /data/data --session /data/session \
  --set session-mode=hosted
```

`ONEIOS_SESSION_ABI`, `ONEIOS_MODE`, `ONEIOS_RUNTIME`, `ONEIOS_IMAGE`, `ONEIOS_DATA`
and `ONEIOS_SESSION` mirror those arguments. `TMPDIR=/data/session/tmp`. The switch
always supplies the resolved session mode. Otherwise a takeover profile could claim
DRM while SurfaceFlinger owns the panel ([#134](https://github.com/akshaynexus/OneiOS/issues/134)).

The inner shell waits in the foreground so SIGINT and SIGQUIT work. Its child writes
`session/xnuhost.pid` then execs the binary. On final exit the shell logs the result,
writes `pid PID exit N` or `pid PID signal S` to `session/xnuhost.exit` and returns
the same status (128 + S for signals). Old switches through app 0.5.80 can lack the record.

### Display and boot progress

- Hosted shared-memory display keeps SurfaceFlinger and the vendor composer.
  [`oneios-display`](../runtime/display/README.md) records PIDs in `control/display.pid`
  and output in `control/display.log` (previous session in `display.log.1`). Its opaque
  layer at z 2,147,483,646 covers the boot screen at 2,000,000,000. Screen off posts
  black on the same layer. `--session` holds posting until ready to avoid a black gap
  ([3233fed](https://github.com/akshaynexus/OneiOS/commit/3233fed)).
- The boot screen yields on `oneios-display: first frame posted` or `layer up` after
  `session/ready`. A newly started helper posts immediately if ready. The renderer
  times out after 30 seconds without a frame.
- Native DRM stops the composer. `xnuhost` draws bounded KMS progress from
  `ONEIOS_BOOT_STATUS_DIR=/data/control/bootui` until the first guest DMA-BUF flip.
  No SurfaceControl helper runs there.
- Root owns `control/bootui/`. The switch, feeder and return maintain `title`,
  `system_name`, `status`, `hint`, `verbose`, `native` (panel projection), `icon.png`,
  `generation`, `ready`, `stop`, `supervisor`, `worker`, `feeder.pid`, `events.log` and
  `renderer.log`. `progress` is `<step> <steps> <fraction>`, e.g. `7 12 0.235`. Its
  fraction increases to 1.000 at step 12 and resets on restart. `next` is empty after
  panic or completion and shows the return after exit. Publish changed records by
  rename at most once per second. Return removes both. See [markers](protocol.md)
  and `oneios-tool phone status`.

Before covering Android data, `xnuhost --prepare-wifi-picker` may save network names,
protection and hidden flags in `control/wifi-choices.json` (0600). Failure is nonfatal.
Both normal and failsafe returns remove the file.

<a id="4a-the-session-mode-hosted-or-the-opt-in-android-takeover-2026-11-23"></a>
## Session mode and takeover

App overrides (`ONEIOS_ENGINE` and `ONEIOS_SESSION_MODE`) take precedence.
[CLI launch](../docs/build/phone.md#boot-an-installed-system) omits the optional mode and
engine arguments to `oneios_root.sh switch`, including `ikernel-metal`.
Without an override,
the last setting wins across `image/xnuhost.conf`, `image/overlay/userland/xnuhost.conf`
and `config/xnuhost.conf`, in that order. App `do_conf` and `oneios-tool phone conf`
edit the mutable file outside the image. Some legacy manifests retain an overlay entry
for compatibility with apps through 0.5.104. [Manifest checks](staging.md) skip both
image configs. The switch still enforces the separate `image.sha256` list.

| Engine | Selection and session mode |
| --- | --- |
| Hosted XNU (`xnu`) | Explicit choice or fallback without executable `bin/ikernel` or on 20F66. `session-mode=hosted` by default. Android takeover uses `--set session-mode=takeover` and may select profile DRM. |
| Native (`ikernel`) | Default when available except 20F66. Forces `--mode ikernel --set session-mode=takeover --set display=drm`. An automatic profile requires iKernel, `ikernel-gpu-host=auto`, GPU host and hardware Metal. Detection never establishes support. [Galaxy A-series limits](../CLAUDE.md) apply. |
| Gunyah | Explicit selection only. Uses its own Android handoff and guest files. |

Preflight rejects unknown modes. With `ONEIOS_REQUIRE_METAL=1` a missing automatic
profile or `host-device=none` fails. Android takeover requires a readable battery
temperature, at least one CPU policy and a compatible `xnuhost --host-info` with the
active configs. `takeover=yes` proceeds, `untested` warns and `no` refuses. Check the
bounded `Host profile: host-info:` and `Session mode:` lines against the
[profile contract](recovery.md#automatic-profile-contract).

### Reversible changes

The switch holds `oneios_session` awake and feeds Samsung's software watchdog.
Android apps, zygotes, system_server and InputDispatcher stop. Kernel, init, storage,
keystore, radio, vendor services and required audio/network services remain available.
Read `/dev/input/event*` directly. Only [hosted XNU](../runtime/xnuhost/src/input.rs) can grab
Samsung's `sec_touchscreen` with `EVIOCGRAB`. Closing the descriptor releases it.
Native iKernel never grabs input devices. Never grab or intercept return keys.

1. Save CPU policy minima and maxima, Samsung QoS, GPU and KGSL limits. Once the
   framework stops, use hardware or profile ceilings. `clocks-top=oneui` preserves
   One UI CPU ceilings subject to profile limits. Save the **bare** shmem THP mode,
   then request `advise` if possible. Only `MADV_HUGEPAGE` mappings such as hosted
   RAM request 2 MiB shmem pages. Check `memory: 2 MiB host pages`. Return restores
   the saved mode even on early cleanup.
2. In takeover, start `--cpu-cap` outside the session. **At 55 °C battery temperature
   every device must request return and hold a 60% CPU ceiling or stricter cap until
   return.** Independent case limits can reduce clocks without requesting return.
   Some SoC profiles cap the GPU too. Check `control/cpu-cap.log` and `cpu-cap.level`.
   If the watcher fails to start, request return. See
   [thresholds, hysteresis and clock restoration](../docs/hardware-power.md#takeover-clock-and-return-policy).
3. Apply `takeover-stops`. Record running, noncritical services in `control/base/stopped`
   **before** `ctl.stop`. Require a matching init definition under system, system_ext,
   product, vendor, odm or APEX. Log skipped services, those still running after
   5 seconds and the change in `MemAvailable`.
4. With `takeover-reclaim=1` (default), sync, drop caches (3) and compact zram.
   Compare available/free memory, zram and dma-buf pools. Caches refill normally.
   `takeover-swappiness` defaults to 0 for iKernel and `keep` otherwise. An explicit
   `keep` or 0–200 wins. Save the prior value in `control/base/swappiness` before
   writing. Both return paths restore and read it back, logging failure.
5. The stop loop covers zygotes, bootanim and recorded services in `TAKEOVER_STOPPABLE`.
   `xnuhost --prop-wait 60 init.svc.NAME=running ...` waits on properties, with a 0.2 s
   delay on wake. Older runtimes, errors or `stop-loop=poll` fall back to one check
   per second. Return sets `control/stop-loop.off` and ends only the matching wait PID.
   Check `control/stop-loop.log` for the stop count.

`takeover-stops=default` selects `cameraserver`, `mediaextractor`, `media.tuner`,
`perfmond` and `wificond`. Camera uses the provider HAL and Wi-Fi scans use nl80211.
Use `none` or a comma-separated subset of the eight `TAKEOVER_STOPPABLE` names, each
once. DRM takeover independently adds SurfaceFlinger and any detected composer even
with `none`. They fall outside the loop's service filter. The three additional choices are `mediametrics` (stopping it blocks AMediaCodec
in libmediametrics), `netd` and `media` (join and encode without them remain unverified).
[Return](recovery.md) restores the recorded set before zygote.

<a id="4b-native-runtime-engineikernel---mode-ikernel-2026-12-13-host-tested-not-phone-booted"></a>
## Native runtime

`xnuhost` supervises Linux processes under `bin/ikernel`. The app and switch use
[preparation checks](../docs/build/phone.md) to distinguish installation from guest,
storage and Android label refreshes. `ONEIOS_NATIVE_PREPARED=0` enables the initial
label check. The mandatory recheck and app repair result cannot depend on its success.

The exact line `ONEIOS_IKERNEL_WITHOUT_IMAGE=1` in the **active** switch script
advertises image-free boot. Keep `ikernel-root/`, `disks/`, `config/`, `data/` including
`ikernel-scratch/` and all settings. Any `image/`, `image.conf`, `image.ids` or `image.sha256`,
even a dangling link, keeps hosted validation active. Never remove remnants to pass a check.

With all four absent, quick and full preflight require the standard root-owned
installation, APFS disk, tools and GPU host. Local `phone ikernel update-v54 --local STAGE --check`
identifies 24B156 or 24C69. `phone ikernel prepare-v54 --local STAGE --check` checks
the loader. Expect `format ikernel-ios`. These checks have host coverage for both builds.
Require independent first-frame and return evidence on the phone.

- CPU affinity expands to all online CPUs within the cpuset. Native processes allocate
  directly from Linux. Hosted block sizing, prefault, `mlock`, task trim, pressure
  valve and `memory.max` do not apply. Expect `ikernel: cpus=N ram=all gpu=uncapped cpufreq=uncapped memory.max=none lock=off return-reserve=NMiB realtime=on|off`.
  This describes the supervisor. Thermal protection still applies.
- [GPU host](../runtime/ikernel-gpuhost/PROTOCOL.md) uses `@oneios-ikernel-gpu` and
  `@oneios-scanout` for dma-bufs. It prepends runtime `lib/` and optional
  `lib/ikernel-gpu/` to `LD_LIBRARY_PATH` for patched `libreims_vgpu.so`. On compatible
  Adreno devices `ikernel-gpu-driver=auto` detects `libvulkan_freedreno.so` there with
  `libidroid_vulkan.so` in `bin/` or `lib/` and passes `--driver DIR`. Override with
  `off` or a directory. See the [packaging requirements](staging.md#runtime-manifest).

## 4c. Gunyah readiness

Use the [Gunyah guide](../docs/gunyah.md) for an explicitly chosen VM. The
[VM script](../runtime/scripts/oneios_gunyah.sh) distinguishes the device probe
(`--check-device`) from `--check-stage`. A switch preflight for Gunyah calls the latter,
which can install or load the huge-page module and reserve RAM. Confirm authorization
for those changes first. After a successful VM the packaged default is `RETURN_MODE=reboot`.
The VM uses a 1.5-second volume-key chord and owns return. A reported in-place return
on another configuration does not establish the packaged default.

`@@RESULT gunyah 1` means `/dev/gunyah`, runtime components and guest files in
`/data/local/tmp/oneos-ios` are present. A zero or missing result leaves the configured
engine in use. An explicit selection still reaches switch preflight.

`@@RESULT gunyah-prepare 1` requires both guest kit manifests and the device node.
`gunyah-prepare` verifies them and the tool, ends only earlier phone preparation
processes, then runs `oneios-tool build gunyah prepare` beside One UI. The switch
checks integrity and return safeguards separately. `@@RESULT gunyah-files 1` identifies
resettable files. **`gunyah-reset` deletes the stage and `.oneos-ios.prepare`**.
It requires separate authorization and refuses active sessions or mounts.
See [Gunyah setup](../docs/gunyah.md#the-build-in-order).

## 5. What xnuhost must do for the switch

- Keep all descendants inside the mount namespace and cgroup. Restrict hosted writes
  to `/data/data` and `/data/session`. Preserve Android data and the return path.
  Native `xnuhost` uses `PR_SET_CHILD_SUBREAPER` and kills and reaps descendants
  before restoring the panel.
- Hosted threads cannot run realtime. In iKernel only guest time-constraint or realtime
  USER_INTERACTIVE threads can use FIFO 1–40. Drop `CAP_SYS_NICE` in children,
  set `RLIMIT_RTPRIO=40` and `RLIMIT_RTTIME` to 200 ms (SIGXCPU, SIGKILL at 1 s)
  for the eligible guest tree. The [GPU host](../docs/native-supervision.md#full-resources-and-bounded-realtime)
  stays on the fair scheduler with `RLIMIT_RTPRIO=0`.
  Check kernel RT throttling without writing it. No throttling means no realtime.
  Reserve FIFO 50 for the blocking return guard. Roll back with `ikernel-realtime=0`.
- Create `session/ready` for the first guest frame. Hosted XNU waits for nonblack
  backboardd content or `ready-content-wait` (default 120 s after the first black frame).
  Console output never counts. `xnuhost I guest ready: first frame` can therefore
  report an all-black timeout. Verify actual output. The watcher allows 60 s for
  startup and `ONEIOS_RETURN_MAX` (default 600 s) for readiness.
- Write `session/return.request` to return from inside. The watcher checks it each
  second, including during restart. A final supervisor exit triggers return.
  See [restart and failure evidence](protocol.md#native-ios-restart-and-preflight).
