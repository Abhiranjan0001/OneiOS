# Session processes, display and input

[CLI reference](../README.md) · [Phone selection and boot](phone.md) ·
[Native benchmarks](native.md#native-benchmarks)

Use `oneios-tool phone` before each command. Identify the live session before
sending input or restarting a helper. Keep traces, addresses, serials and screenshots private.

## The process list (`procs`, 2026-11-23)

`procs` requires root to read other processes. It works with or without a guest.
Use `--from` to reproduce a report on a host with no phone.

```sh
oneios-tool phone procs --seconds 30 --raw > procs.raw
oneios-tool phone procs --from procs.raw --sort mem
```

| Option | Measurement |
| --- | --- |
| `--seconds N` | Two samples 5 s apart by default. Zero means one sample without CPU percentages. |
| `--sort cpu`, `--sort mem` | Order Android and vendor processes by CPU then anonymous memory plus swap, or the reverse. `--top N` limits rows (0 means all). `--kernel` lists every kernel thread instead of the first eight busy ones. |
| `--threads PID --seconds 2 --top 10` | Android `top` interval sample with each busy thread's allowed CPU list and requested `uclamp.min/max` at the end (`?` when unavailable). Checks the Linux process start time on both sides. |
| `--memory PID` | One `smaps` read of one native iKernel process or its GPU host, totals by mapping type in KiB. |
| `--threads PID --sample --seconds 2` | Private user-space call graph for an installed native iKernel guest or its GPU host. Requires `simpleperf` and 1–10 s. The sampling shell removes the recording on exit. |

`--memory PID` takes the Linux PID from the table. The phone checks the executable
and process lifetime. For the GPU host it also reports whether `/dev/udmabuf` is
visible in that mount namespace, which alone does not establish a successful
import. PSS apportions shared pages, including those inherited at fork. Private
dirty and anonymous pages can overlap. The read can briefly delay mapping changes,
so use it between workloads. Driver allocations without a CPU mapping are outside
these totals.

Native rows such as `SpringBoard [ikernel]` use the 15-byte Linux task name.
Use the host PID to resolve duplicates. [Accounting](../crates/oneios-phone/src/procs.rs)
checks start ticks for PID reuse. The same rules apply to saved captures.

- CPU percentage uses `utime + stime` divided by the change in aggregate `/proc/stat`
  ticks per online CPU. New processes start at zero. Exited children can disappear
  from the session total. Only watcher and adb shell groups include `cutime + cstime`
  deltas for short commands. The host total includes all work.
- One root script samples `/proc/stat` and `stat` for PIDs named by `ps`, reads
  `Uid`, `VmRSS`, `RssAnon`, `RssFile`, `RssShmem` and `VmSwap` from `status`, then
  arguments, `init.svc.*`, `init.svc_debug_pid.*`, memory and session/display PIDs.
  Three `ps`, two `cat`, one `grep`, one `getprop` and the sampling interval suffice.
  The process table avoids `smaps` and `smaps_rollup` walks under mmap locks and has no PSS.
  `anon` measures private pages. RSS counts shared file pages per process.
- Groups separate verified xnuhost and display descendants, switch/return/root watchers
  and key readers, adbd and children including this shell, `PF_KTHREAD` and remaining
  Android/vendor processes. `service` comes from init, `NAME+` means a child.
  `bridge` marks a dependency, `keep` protects return, keys, TEE, thermal or charging,
  and `restart list` identifies zygote services. An unclassified `-` gives no permission to stop it.

### CPU and standby

`cpu` reads cpu0–7 MIDR, capacity, cluster, related CPUs, maximum, table and boost frequencies,
governor and current clocks. `CAPPED` means `scaling_max_freq` is below the top.
Check X4 boost, `cpufreq/boost` and `top-app`, `foreground`, `background` and
`system-background` cpusets. During a session compare `allowed 0-7`, one vCPU per CPU,
thread CPU, nice, cpuset and `uclamp.min/max` from `ps -T` and `/proc/PID/task/TID/sched`.
Guest children of `xnuhost-tasks` group by CPU and minimum clamp (look for 1024 on UI
performance cores, 0 in background). These are comparison targets.

`cpu` also reads optional Adreno KGSL fields: clock in MHz, busy percentage and
power level indices (lower is normally faster). They are a snapshot, not an
average over a trace interval.

`cpu --trace SECONDS --out FILE` records Perfetto `sched freq idle`, copies
`/data/misc/perfetto-traces/oneios-cpu.pftrace` to the host (default `oneios-cpu.pftrace`)
and removes the phone trace. `standby LABEL COUNT` prints screen-off case, battery,
CPU and suspend TSV every 5 s for 2–120 samples. Use ASCII letters, digits, hyphens
or underscores in the label.

## The session's own commands (`display-restart`, `touch`, `backlight`)

These [controls](../crates/oneios-phone/src/session.rs) require root and a live guest.
`no session is open` protects One UI's hardware. They leave xnuhost, guest files and the
return path alone. The script uses named nodes and PIDs, never `/sys/power`.

| Command | Effect |
| --- | --- |
| `touch status`, `touch wake` | Read `/sys/class/sec/tsp/enabled`. Wake sends `2,0` then `2,1` (early and late panel-on events) and requires readback 1 or exits 1. |
| `pen status`, `pen wake` | Same operation on `/sys/class/sec/sec_epen/enabled`. Samsung Wacom screen-off state 0 sends no positions. `2,1` invokes `wacom_enable`. The brightness bridge wakes both when `ONEIOS_PEN_IC=1`. |
| `backlight status`, `backlight set N` | Read panel brightness, maximum and saved `control/base/backlight`. Write and read back 1 through `max_brightness` (12,750 on S24 Ultra). Zero is refused. |

The next iOS brightness change can overwrite a manual setting.
[Bright shutdown](../../../runtime/bridges/brightness/README.md) restores the baseline even
if its last write matched it (`d4b26a6`). Return restores it again after xnuhost exits.

### Restart the display helper

`oneios-tool phone display-restart` restarts only the helper. **Optional `--lib PATH` and
`--dex PATH` persistently replace runtime files.** Save originals first. After returning,
check `phone sums` and restore the matching full package with `phone stage runtime DIR`
only when that replacement is in scope.

1. The CLI checks the ARM64 shared object and dex headers. It refuses `starting`, `returning`,
   `returned`, `failed` or `session/return.request`. The acting script rechecks the session
   and state before stopping or starting the helper.
2. Replacements must already exist as `runtime/bin/liboneios-display.so` and
   `runtime/lib/oneios-display.dex` and be listed in `runtime.sha256`.
   The CLI hashes the local and uploaded copies in `/data/local/tmp/oneios-display-tmp/`,
   checks a root-owned `.part` with original mode and renames it. A transfer mismatch
   stops that replacement before restart. Check each path separately after failure.
   `runtime.sha256` and existing `runtime.ids` change. `runtime.conf` version and
   `runtime/runtime.json` stay unchanged. Full preflight rejects stale sums with
   `does not match its SHA-256`. A cycle can restage a different package.
3. Only `control/display.pid` entries whose cmdline contains `OneiOSDisplay` or
   `oneios-display` get SIGTERM, then SIGKILL after `--kill-after` (default 3 s).
   Missing and reused PIDs are skipped. SurfaceFlinger removes dead clients' layers.
   A helper lacking a PID record loses its socket when the new client connects.
4. The launcher mirrors the switch. It checks a regular, root-owned, executable,
   non-writable-by-others `runtime/bin/oneios-display` and uses BusyBox `setsid`,
   `--session STAGE/session --takeover --wait 60`, null stdin, `control/display.log`,
   `control/display.pid`, OOM adjustment 0 and the `oneios_session` cgroup.
   It retains nice and uses init's mount namespace (BusyBox `nsenter -t 1 -m` if needed).
   The launcher sets `CLASSPATH` and finds the adjacent library and dex.
5. Only new complete lines count, read twice per second. Require
   `oneios-display: first frame posted`. [Display](../../../runtime/display/README.md)
   waits for `session/ready`, then posts after `layer up` without another flush.
   A return, two consecutive missing-helper checks or `--timeout` (default 30 s)
   gives exit 1. Check the tail for `cannot locate symbol`. A timeout leaves the
   helper waiting up to 60 s for `display.sock`.

### Input and capture

- `inject tap X Y` and `inject swipe X1 Y1 X2 Y2` use screen percentages across and down.
  The Samsung injector matches `sec_touchscreen`, reads `getevent -pl` ranges and writes
  multitouch protocol B frames through one descriptor into the grabbed evdev node.
  One builtin write per frame avoids uneven per-event processes (Boot 15f snap-back).
  Default `--steps 12 --ms 200` requests a flick. The scheduler raises move count to
  approximate 120 Hz (24 moves for 200 ms), capped at 200.
- `inject seq --file FILE` or inline steps validate before adb. Supported steps include
  tap, swipe, pinch, drag, wait and repeat. `inject seq "drag 600 0 50,25"` holds slot 0
  in place for 600 ms. A stationary hold accepts 1–60,000 ms. Exit, HUP, INT and TERM
  traps lift the contact once even on timer or write failure. `inject power` checks
  the native takeover banner against xnuhost's PID and presses the guest power key once.
- `inject text --check` tests a matching native iOS or macOS keyboard link without typing.
  Use an awake screen, default panel port 27042, matching host/phone tools and a trusted
  terminal. Focus an empty field and enter harmless text at `inject text`'s hidden prompt.
  Backspace edits locally, Ctrl-C or Ctrl-D cancels, Enter sends 1–128 printable US ASCII
  characters and `--enter` adds Return. There is no argument, clipboard or file input.
  A bounded frame crosses adb stdin without a phone terminal. The receiver checks the same
  guest and socket owner (`backboardd` or `WindowServer`) before HID delivery. The command
  cannot verify focus, layout, Caps Lock, correction or receipt. Inspect before retrying.
  Use direct device entry for secrets. Host, adb, phone and app can see input.
- `screenshot --out NEW.png` saves the awake native compositor directly. See
  [capture limits](native.md#live-native-checks). `camera-photo BASE --tap X Y` instead
  presses the confirmed shutter in the open native Camera app once. It privately copies
  one new `.HEIC` or `.JPG` and **leaves the photo in Photos**.
  [Capture checks](../../../docs/port-handoff/rear-hal.md) validate output paths and
  gesture parameters before adb and use atomic no-clobber creation (host-tested).
  From One UI with iOS stopped, `camera-modes` lists HAL focus, exposure, processing,
  sizes, pixel modes and formats without opening a stream. `--backend ndk` selects NDK.

### Hardware inventory

With iOS stopped, `oneios-tool phone hw --out out/private/phone-hw` reads named files
and reports available results in `hw.txt`. Default output is `phone-hw`.
[Porting](../../../docs/porting.md) and [hw.rs](../crates/oneios-phone/src/hw.rs) give the source paths.

| Files | Contents |
| --- | --- |
| `fdt.dtb`, `config.gz`, `kernel.config` | Magic-checked `/sys/firmware/fdt` (decode with `dtc -I dtb -O dts`), raw and unpacked `/proc/config.gz` |
| `cmdline.txt`, `version.txt`, `cpuinfo.txt`, `meminfo.txt`, `iomem.txt`, `partitions.txt`, `interrupts.txt`, `modules.txt` | Kernel inventory including real physical addresses |
| `cpuregs.txt`, `drm.txt`, `by-name.txt`, `props.txt` | CPU0–7 MIDR and REVIDR, card0 DSI-1 status/modes, block names, selected properties |
| `hyp.txt`, `avf.txt` | Gunyah, KVM, udmabuf and AVF nodes, properties and features. `vm info`, `crosvm version` and run help get 20 s each. No VM starts. |
| `treble.txt` | [Treble](../../../docs/treble.md) vendor/ODM VINTF, KGSL, renderD128–129, card0–3, Mali, pvrsrvkm, udmabuf, system DMA heap and backlight/LED nodes |
| `services.txt`, `telephony-features.txt`, `satellite-service.txt` | Binder/HIDL, telephony, satellite and GPS features and service handlers. No subscription dump or evidence of registration or provisioning. |

One script separates text with `=== NAME` and runs commands with null stdin to prevent
`vm info` blocking. Each binary gets one `exec-out`. `qrtr` uses staged `sensorctl` to
list QRTR nodes, services and an SNS (400) lookup. `--sensors` adds SUIDs and attributes
without starting streams. `--save FILE` records output. `--binary FILE` temporarily pushes
`/data/local/tmp/oneios-sensorctl` and removes it. See [sensor support](../../../runtime/bridges/sensors/README.md).

### Recorded checks

YumikoHayamato/OneiOS `9ff6bbd9` recorded hardware on SM-S938B on 2026-11-20.
Three inventory and two CPU tests cover named paths and parsing. Replaying a Mi A3 GSI
capture tested native process reporting on the host. The original pen test covered only
the script. The stand-in lacks `sec_epen`.

On 2026-11-14, a manual display repair followed a linker fault (`f7bb1c3`), touch slept
at zero brightness and the panel was set to 5350. Subsequent Linux tests covered
94 session cases, 200 phone checks, 65 app, 103 cycle and 15 phone unit tests in the
[recorded host run](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/tools/oneios-tool/commands/session.md). They cover state races, reused PIDs, split readiness lines,
SIGKILL, corrupted uploads, failed wake, level restoration and cleanup. They leave real
SELinux, mount namespace, adb detachment, app_process, SurfaceFlinger, IC readback and
return after restart unverified.
