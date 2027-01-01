# App protocol and log messages

[Session ABI 1](interface.md) · [Runtime package](staging.md) · [Tool protocol](../tools/oneios-tool/commands/serve.md)

## 7. Overlay mode

The Android manager runs takeover sessions. Overlay mode is outside this ABI.

<a id="8-log-lines-the-fork-reads-session-logs-fork-0476"></a>
## Session log markers

[`OneiosLogs.kt`](https://github.com/akshaynexus/OneOS/blob/f09d40318bc2d952a2df67ad896db61481661b51/app-android/core/model/src/main/kotlin/com/fahadali/oneos/core/model/OneiosLogs.kt)
summarizes `session/xnuhost.log` and rotated logs from root's read-only `logs` and
`logfile` verbs. Missing markers leave gaps. **Collect logs** redacts the same files.
Coordinate changes with `OneiosLogsTest`, the [switch feeder](../runtime/scripts/oneios_switch.sh)
and `OneiosScriptTest`.

[Runtime framing](../runtime/core/src/log.rs) uses `[seconds.millis] xnuhost I|E|D text`,
`[seconds.millis] guest text` (tag padded to nine characters), or untimed
`xnuhost !! text 0x<16 hex> 0x<16 hex>`. Filters match `xnuhost E`, `xnuhost !!`,
`guest` and `panic`. The table lists feeder steps, with the `xnuhost I` or guest
prefix omitted. The app summary orders backboardd before SpringBoard and uses its
furthest recognized stage. It does not count every feeder step.

| Step | Trigger |
| --- | --- |
| 1 | Switch begins stopping One UI |
| 2 | `oneios inner: ` or `xnuhost: session ABI`. A new ABI line resets the boot. |
| 3 | `memory: the guest's RAM is held for the session`, `ikernel: cpus=` or `ikernel: gpu engine:` |
| 4 | `memory: the guest's RAM is held:`, `cpu0: entering the kernel at`, `Darwin Kernel Version`, `BSD root:`, `ikernel: gpu host:` or `ikernel: started, pid` |
| 5–6 | `OneiOS Data: first start` then `OneiOS Data: unpacking the seed` on first use only |
| 7–8 | `load_init_program: attempting to load` then `com.apple.xpc.launchd\|` |
| 9 | `SpringBoard[` or `crashed: SpringBoard.` |
| 10 | `backboardd[`, `ikernel: panel link on` or `ikernel: panel link: connected` |
| 11 | `display: the guest's first frame of its own` or `ikernel: panel power on` |
| 12 | `guest ready: first frame`. Check the [black-frame timeout](startup.md#5-what-xnuhost-must-do-for-the-switch). |

### Failures and exit records

- Guest panic uses `panic(cpu N caller 0x...): TEXT`. Process deaths use
  `sheng-exit: NAME[PID] status 0xS reason ns N code 0xC` (signal in the low seven
  status bits), `Process[PID] crashed: NAME.` or `[NAME: killed] exiting with signal N`.
- `stopping: WHY (reason R, code C)` reports `signal N`, `the guest halted on cpuN`,
  `PSCI SYSTEM_OFF`, `PSCI SYSTEM_RESET`, `kernel fault` or the verbatim reason.
  `R` maps to `XH_HALT_*`. Use `xnuhost I exit N` or, for setup failure before
  kernel entry with no exit line, the last `xnuhost E`. See [exit codes](../docs/booter.md).
- `xnuhost !!` reports `fault inside a host call: signal, address` or
  `fault on a host thread: signal, address` (signal first),
  `kernel fault with no exception upcall` or `fatal signal N (NAME) on thread 'T' (tid N): code C`
  with sender PID and UID or fault address.
- The inner shell appends `oneios inner: DATE TIME xnuhost PID ended: exit N` or
  `killed by signal S (NAME)`. Match `xnuhost.exit` by PID. Without a matching
  record the watcher reports `how is not recorded`.
- Before logs rotate, the watcher copies bounded evidence to `return.log`. Check
  kernel OOM and low-memory kills (six lines), supervisor and `ikernel-gpuhos` matches
  (four excluding binder `returned -11` so [GPU kills](https://github.com/akshaynexus/OneiOS/issues/551)
  remain visible), lmkd or killinfo (three) and PID logcat (four). Correlate with
  `MemAvailable`, `SwapTotal`, `SwapFree`, memory PSI and cgroup `memory.events`
  where the controller exists.

### Current switch progress

1. Match `@@RESULT switch-attempt EPOCH.PID OFFSET` immediately before `@@OK switch`.
   The latter acknowledges dispatch only. `OFFSET` is the byte position before the
   new header in `switch.log`.
2. `switchlog OFFSET` checks file type and links. After `@@OK switchlog`, treat
   complete `| `-prefixed lines as data. Start at the matching
   `=== OneOS switch attempt EPOCH.PID ===`. Stop on another attempt, refusal,
   recognized failure or launch. Closing the reader (5 min, 1 MiB limits) leaves
   the session running.
3. Recognize `CHECKING:`, `PREFLIGHT REFUSED:`, five session stages and V54
   `step` and `progress BYTES FILES` messages. File counts reset per volume. Share
   only filtered, bounded details unless the full file was explicitly requested.
   Avoid automatic `status` after dispatch. Even `prepare-v54 --check` competes
   for the preparation lock. Evidence covers host tests and S24 Ultra log replay,
   with live screen verification still pending.

<a id="9-oneios-tool-in-the-app-fork-branch-app-oneios-tool-2026-11-15-not-run-on-the-phone-yet"></a>
## Tool requests from OneOS

[OneOS](https://github.com/akshaynexus/OneOS/blob/f09d40318bc2d952a2df67ad896db61481661b51/app-android/core/model/src/main/kotlin/com/fahadali/oneos/core/model/OneiosTool.kt)
runs the staged `bin/oneios-tool` once per flow. Paths below are relative to
`/data/local/tmp/oneios` unless absolute.

- `oneios_root.sh tool work` and `tool read` require the stage, runtime and
  matching `runtime.sha256` entry. Work refuses during a session. After `@@OK tool <mode>`
  root runs `nice -n 10 runtime/bin/oneios-tool serve --stage /data/local/tmp/oneios`
  with `TMPDIR` under `tool/`. Exchange one JSON object per line.
- Require `hello.proto=1`. Use `cmds` for capabilities and `kb` for pairing format.
  Missing `kb` implies format 1 (through 0.1.13). Format 2 contains reviewed `match/`
  fixtures only. An old reader blocks kernel update and counts as lacking `make-image`.
  `tool` is display-only. Before 0.1.17 it could show crate version 0.1.0
  ([#75](https://github.com/akshaynexus/OneiOS/issues/75)).
- Standard reads include strict `sums` against runtime and image lists, `cpu`,
  `log-list`, `log` (`file=xnuhost`), `ioslog-boots` and `ioslog-show`
  (`source=data/data.img`, `boot=last` for hosted logs).
- Send `{"cmd":"cancel","id":...}` to cancel. On pipe close the tool cancels
  active work, cleans temporary files, sends `bye` and exits. After 10 s the
  app can run `untool` to end matching serve processes and descendants four
  levels deep (SIGTERM, then SIGKILL after 2 s) before closing `su`.
- When advertised, `pause` and `resume` with the same ID handle user requests
  and network loss. Track `paused`, `resumed`, `net` (`state` waiting or resumed,
  `next`, `text`) and ID-specific errors. Reissue the same request to reuse saved
  parts after app termination.

### Image creation

Use this contract only for a requested image build. It can replace an installation.
Match changes to `OneiosTool.makeImageRequest` and `OneiosMakeImage`.

1. Check `status`, an actual staged kernel and the pairing inputs via `kbinput`
   (nine for the original fixture set). A missing kernel, placeholder or older
   capability can trigger one runtime update attempt. A missing kernel or pairing
   input yields `not-found`.
2. Root starts `begin image` and `tool work`. Send one `make-image` request with
   `profile` under `runtime/lib/profiles/`, `indir=make/inputs`, `work=make`,
   `out=image.new`, `sums_list=image.new.sha256`, `ids_list=image.new.ids` and
   `resume=true`. Use the selected build, e.g. `ios-27.3-iPhone18-2.toml` for
   24C69. The older default request names 27.0.1. Supply matching `xnu` and `kb`
   for additional builds. Explicit profiles avoid ambiguous older readers.
3. Let `make-image` check space **before** fetching. It resumes pinned inputs,
   authenticates and verifies the images, reads APFS `/private/var` without mounting,
   applies root tweaks, packs the seed and prelinks against the matching Apple
   kernelcache. Require audit and stub checks, manifest verification and complete,
   sorted digest and identity lists including `manifest.json`.
4. Accept `start` with the [defined steps](../tools/oneios-tool/crates/oneios-imagebuild/src/lib.rs),
   one `space` event (`need`, `free`), byte progress and pause/resume events.
   Handle `space`, `auth`, `mismatch`, `audit`, `not-ported`, `not-found`, `usage`
   and `exists` refusals. On cancel or failure retain `make/inputs` and discard
   incomplete build outputs. Never publish an empty set or lists.
5. On `ok` pass `files`, `format`, `version` and `build` to `finish image` in order.
   The response also gives `out`, `bytes`, `manifest_sha256`, `seed_sha256`, `metal`
   and `kernel_sha256` when available.

[Request options](../tools/oneios-tool/crates/oneios-serve/src/cmds.rs) include
`kernelcache`, `kc`, `no_kernel`, `fetch`, `source`, `keep_work`, `helpers`,
`metal_plugin`, `camera_plugin`, `runtime_plugins`, `scale`, `tweaks_config` and
`tweak_args`. Reserve `tweaks=false` for tests. Required launchd changes may be absent.
Do not send redundant `fetch`, `aea` or keyless `tweaks` requests.

| Separate request | Contract |
| --- | --- |
| `aea` | `in`, `out`, `sha256`, `key_cache`, `key_file`, `resume`. Steps `key`, `check`, `decrypt`, `place`. Verify `plain_sha256` and keep `.aea-keys/` private. Authentication failure refuses the request. Result includes `out`, `bytes`, `sha256` and `key`. |
| `tweaks` | `data`, `overlay` and one of `os_root` or `os_image` with optional `os_volume`. Options include `build`, `device`, `helpers`, `metal_plugin`, `camera_plugin`, `scale` (2 or 3), `config`, `args`, `owners` and `info`. Expect a space check, `tweaks` and `place`. Invalid inputs can yield `input` or `usage`. |
| `tweaks` result | `out`, `build`, `disabled_jobs`, `owner_cdhashes`, `first_start_unpacker`, `off` and `not_found`. The manifest records `hook` (`oneios-tool image tweaks`), tool digest `hook_sha256` and `info`. |

### Hosted kernel update

`OneiosTool.kernelcacheFetchRequest` and `kernelcacheDecodeRequest` coordinate this
flow. After `status` and matching `kbinput`, reuse the decoded cache only when it
matches `kb.json`. Otherwise `fetch` the selected profile's `["kernelcache"]` role
with resume into `make-kernel/inputs`. Decode `kernelcache.release.v54` via `im4p` to
`make-kernel/kernelcache.macho` and pass its `bytes` and `sha256` to `kbcache`.

`prelink` writes `make-kernel/out`. The manager can activate it automatically.
Before `finish kernel`, preserve any previous fallback separately. Activation replaces
the single `kernel.prev` with the current set. **Restore kernel** exchanges the kernel
pair, manifest, image lists and `image.conf`. With `gpu.kept` it also restores the
sidecar and owner trust, including prior absences. Check for unrelated updates before
approving this swap. For a scoped change use the [hosted patch procedure](../docs/phone-staging-flow.md).
[Historical Linux result](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/oneos/protocol.md)
measured 12.4 s fetch and 0.1 s decode for 78,135,296 bytes (`349c4692…`).

### Configuration and reporting

- Match `conf check` to the exact draft. A refused write can include `show` for
  unchanged settings. Retain the draft. Catalog v1 `switches` and `keys` support
  config-only choices such as `native-cellular` (including catalog 0.1.88).
  Edit in memory and recheck. Only explicit save writes. Warnings are advisory.
  Review missing rules and ambiguous lines. See [CLI checks](../tools/oneios-tool/commands/configuration.md).
- Keep the failed step, refusal code and remedy. Filter diagnostics before display
  or copy. Show config rule and line without quoting private drafts. Copying cannot
  restart a job or authorize reporting.
- In authorized performance sharing, a truncated `telemetry-sessions` preview may
  lack engine or version. Preserve order, ID and fingerprint for `report-attest`.
  Match known values to full-log metrics. Send the attested bytes unchanged.
  Never infer missing values from current settings.

### Native iOS 27.3 update

Root uses `phone ikernel update-v54 --local STAGE --check` on stopped standard
installations. Read `@@RESULT native` separately from the hosted manifest.

| Result | Meaning |
| --- | --- |
| `24B156` | Eligible native base. Check for `native-companion missing`. |
| `24C69` | Installed 27.3. `native-old 1` can indicate an older copy or leftover transfers. |
| `unprepared` | No native root. The app can first prepare the staged 24B156 image. This is installation. |
| `runtime` | Update command unavailable. Check runtime compatibility and repeat detection before downloading. |

Absent or unknown results grant no permission. For a requested [full update](../docs/build/v54.md#stage-a-native-273-upgrade),
`update-ikernel` takes no arguments. It verifies selection, tools and stopped state,
can prepare a missing base, checks the installed 24B156 and invokes `update-v54 --local STAGE`.
Track `@@STEP` including `iKernel: checking copied iOS data`. Require exit 0,
`@@RESULT native 24C69` and `@@OK update-ikernel`. Selection keeps independent Data
copies. Refresh status and preflight before a separately authorized boot.

### Native iPhone storage

In One UI with native iOS selected, `ikernel-storage show` uses
`oneios-tool phone ikernel storage --local STAGE --json`. Require one `@@RESULT storage`
JSON record. `used_bytes` sums `system_bytes`, `data_bytes` and `update_bytes`. Also read
`available_bytes`, `capacity_bytes`, `max_bytes`, `host_available_bytes`, `reserve_bytes`,
`limit_bytes` and `live`. The root verb refuses an open session. Standalone CLI live
figures are estimates. For a standard 24B156 or 24C69 root, `auto` or a whole GiB
value changes [reported capacity](../docs/build/phone.md#native-ios-storage) under
the preparation lock. Invalid totals leave the old setting intact. Zero limit means
automatic, with 2 GiB reserved for One UI.

### What iOS uses on the phone

`oneios_root.sh storage show` reports `@@RESULT storage-item <id> <KiB>` and
`@@RESULT storage-free <KiB>`. Shared hard links count once. The IDs include `image`,
`runtime`, `ikernel`, `hosted-data`, `remove-macos`, `gunyah`, `old-ios`, `kernel-backup`,
`downloads`, `old-builds` and `other`.

**`storage clean` can delete user data and rollback files.** It accepts downloads,
old builds and the kernel backup, plus guarded installation, hosted Data and macOS
removals. Hosted image deletion requires a fresh `storage-hosted` confirmation key
and verified native installation. `remove-old-ios` and `gunyah-reset` are separate
destructive verbs. Require explicit authorization, verified backups and an idle
stage. Never change the selected engine to get past a refusal.

### iKernel firmware repair

[Repair](../docs/build/phone.md#repair-native-system-files) uses `prepare-v54 --local STAGE --repair`.
It needs a matching verified image, preserves displaced firmware in
`.ikernel-cryptex-repair/OS` and attempts to undo only the firmware publication on
immediate loader failure. Check for rollback failure. Preserve custom roots, prior backups,
`private/var` and disks. Repair can first recover an interrupted exchange, then apply
guest, storage, label and retired-directory changes. Obtain approval for the full scope.
Recheck immediately
with `--check` and require `iKernel root ready`. A busy lock signals concurrent work.
Repair never starts iOS.

## Native iOS restart and preflight

`control/restart-v1` advertises support. After readiness, exit 3 or a clean exit 0
with host-owned `control/restart.PID/ready` can restart native iOS up to 16 times.
A pending return wins. The shell clears readiness and bind-mounts any session patches
read-only. The watcher accepts only the inner shell's new `xnuhost` child in the
original namespace during a bounded handoff. Otherwise it returns. Verify
`watcher: native restart OLD -> NEW` and a fresh first frame.

[Hosted restarts](../runtime/xnuhost/src/session.rs) instead exec the supervisor
in place, retaining PID, cgroup and namespace. `the guest asked for a restart: starting again`
marks the new boot. `XNUHOST_RESTARTS` resets on readiness. Eight restarts without
readiness lead to `the guest restarted N times without getting ready` and exit 3.
Full preflight requires complete metadata and hash results on either path.
