# Native compatibility through iDroid 60710777

The December 20, 2026 [update after ab9709aa](idroid-ab9709aa.md) covered
147 commits in the [reference range](https://github.com/tiann/iDroid/compare/ab9709aa20dbaf95ee869b212f636d0078855cc0...60710777dd401b5d7846961d7ba6aebc6b7b0851). This is host evidence. Keep the
[S24 Ultra A/B requirement](../../AGENTS.md) and the thermal, battery,
realtime and return safeguards. Disable individual defaults with
[`ikernel-features`](../booter.md#idroid-features), for example
`ikernel-features=-frame-hint`.

## Launch and signals

- Siri uses `AF_MULTIPATH` over a single TCP stream. [#3466](https://github.com/tiann/iDroid/commit/d4ca9a4)
- Validate executables before `execve` or `posix_spawn`. Reject missing,
  unreadable or irregular programs and missing or nested script interpreters.
  Resolve relative paths after CHDIR actions. Only record-lock holders
  need a separate file table for reads. [#3373](https://github.com/tiann/iDroid/commit/758238b) [#2207](https://github.com/tiann/iDroid/commit/2c58fbd)
- Exec and SETEXEC stop sibling threads with `thread_terminate`. After
  4 s a straggler is logged and exits before guest reentry. Guest fault
  handlers skip frames on exhausted guard stacks. Only apps get the JVM
  option (`fault-handlers`). [#3634](https://github.com/tiann/iDroid/commit/39e1b08) [#3662](https://github.com/tiann/iDroid/commit/f8a2699)
- RunningBoard roles survive `PRIO_DARWIN_ROLE` and `TASK_CATEGORY_POLICY`,
  allowing foreground checks such as Instagram's. `TASK_SUPPRESSION_POLICY`
  reads unset. [#3191](https://github.com/tiann/iDroid/commit/af44278) [#3659](https://github.com/tiann/iDroid/commit/c0887a2)
- `tsd-reads` removes shared-cache dependence on x18. Read fwprep’s
  `idroid-tsd-ADDRESS` index or search libSystem and Objective-C on older
  roots. Private memory-file patches retain cache names in `proc_info`.
  Split groups outside branch reach. A 128 KiB gap instead of 384 KiB cut
  copies from 16 to 8.6 MB on iOS 27.3's first subcache. [#3605](https://github.com/tiann/iDroid/commit/352a571) [#3393](https://github.com/tiann/iDroid/commit/31332a6)
- `soft-pacga` installs stubs at map time on heterogeneous or per-thread-key
  hosts, avoiding image changes. Tests compare emitted instructions and
  interpret them. [#3768](https://github.com/tiann/iDroid/commit/1974ab8) [#3441](https://github.com/tiann/iDroid/commit/7165fcb)

## Mach, memory and files

| Interface | Required behavior | iDroid |
|---|---|---|
| `port-limit` | Queue depth, `MACH_SEND_TIMEOUT`, send-possible notifications, recoverable name exhaustion and descriptor bounds from one message copy | [#3310](https://github.com/tiann/iDroid/commit/062f82c) [#3249](https://github.com/tiann/iDroid/commit/257a7a5) [#3248](https://github.com/tiann/iDroid/commit/72d455f) |
| Mach events | Peek, inherit and swap exception ports, keep signal delivery. Watch port identity through name reuse. Missing receive right gives ENOENT. | [#3616](https://github.com/tiann/iDroid/commit/0b5933a) [#3314](https://github.com/tiann/iDroid/commit/4678265) [#3113](https://github.com/tiann/iDroid/commit/52d3126) |
| VM entries | Store view offsets, lengths and per-mapping protection on the port. Honor requested `mach_vm_remap_new` protection. | [#3325](https://github.com/tiann/iDroid/commit/bb13aac) [#1292](https://github.com/tiann/iDroid/commit/88b4b97) [#3374](https://github.com/tiann/iDroid/commit/1f53050) |
| `export-remap` | Snapshot mutable pages across tasks, permit source overlap, share exported pages by file and keep untouched holes sparse. | [#2977](https://github.com/tiann/iDroid/commit/b684292) [#1637](https://github.com/tiann/iDroid/commit/7a047cd) [#3181](https://github.com/tiann/iDroid/commit/78e1504) |
| Private file tail | Zero through the guest 16 KiB boundary on 4 KiB hosts to avoid searchd SIGBUS. Join split maps for region and process queries. | [#3224](https://github.com/tiann/iDroid/commit/e462df8) |
| Allocator | Claim fixed ranges under one lock. Try heap last for large untagged maps. Reap unreferenced files at 64 objects or 32 MiB. Read maps outside the table lock, serialize growth and reject failed growth. | [#3450](https://github.com/tiann/iDroid/commit/6b2ccb1) [#3326](https://github.com/tiann/iDroid/commit/ef97290) [#2960](https://github.com/tiann/iDroid/commit/00624fe) |
| Process | XNU stack string order, `waitid(WNOWAIT)`, real `wait4` and `getrusage`, supplementary groups, `issetugid` and checked `setrlimit` | [#3657](https://github.com/tiann/iDroid/commit/e663a26) [#3636](https://github.com/tiann/iDroid/commit/4eb11cc) [#3330](https://github.com/tiann/iDroid/commit/c9902c2) [#3661](https://github.com/tiann/iDroid/commit/003837b) [#3617](https://github.com/tiann/iDroid/commit/f25cab1) [#462](https://github.com/tiann/iDroid/commit/d9559d5) |
| Metadata | Extended mkdir, mkfifo, umask and getattrlist, clone modes and current FSEvents ID | [#3607](https://github.com/tiann/iDroid/commit/28cbe87) [#3351](https://github.com/tiann/iDroid/commit/10fa63b) [#3010](https://github.com/tiann/iDroid/commit/79847e1) |
| Inspection | `KERN_PROC` list, `proc_info` flavor 31 mappings, `pbi_nfiles`, `PROC_PIDLISTFDS` and `PROC_PIDFDSOCKETINFO` TCP endpoints | [#3329](https://github.com/tiann/iDroid/commit/94d04c0) [#3412](https://github.com/tiann/iDroid/commit/33b4872) [#3638](https://github.com/tiann/iDroid/commit/afb60f0) |
| Events | Rearm already-ready descriptors without losing delivery mode. Wake only interested process watchers. Stack-store up to 64 poll/select descriptors and reject invalid timeouts. | [#3847](https://github.com/tiann/iDroid/commit/f85644b) [#2717](https://github.com/tiann/iDroid/commit/11229c2) [#3421](https://github.com/tiann/iDroid/commit/518a256) [#3303](https://github.com/tiann/iDroid/commit/fb97072) |
| SysV semaphores | Shared guest sets support atomic batches, interruption and `SEM_UNDO` on exit or kill. | [#3635](https://github.com/tiann/iDroid/commit/17b09ff) |

Descriptor, flag and length regressions cover `getentropy` [#3515](https://github.com/tiann/iDroid/commit/466fa53), `munmap`
[#3516](https://github.com/tiann/iDroid/commit/8f95ea9), `fsync` [#3517](https://github.com/tiann/iDroid/commit/9c9d7f5), `flock` [#3518](https://github.com/tiann/iDroid/commit/9461b2b), `renameatx_np` [#3519](https://github.com/tiann/iDroid/commit/1f07b69), `fcntl` [#3520](https://github.com/tiann/iDroid/commit/900b84d),
`ioctl` [#3521](https://github.com/tiann/iDroid/commit/cc24e5e), `faccessat` [#3522](https://github.com/tiann/iDroid/commit/8f4ef22), other `*at` calls [#3523](https://github.com/tiann/iDroid/commit/8e051d4) and directory
`unlink` [#3524](https://github.com/tiann/iDroid/commit/d88e53e).

## Scheduling and display

- `queued-present` passes the final render event to the GPU queue after
  waiting on earlier events. `qos-policy` tracks thread policies, background
  priority and temporary work-item overrides. Reset workers on reuse. Keep
  compositor nice −8, other realtime −6 and posters behind the screen. [#3422](https://github.com/tiann/iDroid/commit/ab9709a) [#3177](https://github.com/tiann/iDroid/commit/c2b948e)
- `home-cores` restores SpringBoard's original affinity after the next
  compositor frame or 80 ms of touch boost. `frame-hint` uses Android
  performance hints or vendor `IPower/default` without system_server.
  Rank active workers ahead of sleepers, send compositor and recent main
  threads over `FRAME_THREAD=17` and tear down sessions on SIGHUP/SIGTERM.
  The [later limit](idroid-2ec513e1.md) is 31. [#3668](https://github.com/tiann/iDroid/commit/def9b77) [#3081](https://github.com/tiann/iDroid/commit/f4af617) [#3623](https://github.com/tiann/iDroid/commit/48a73ff)
- PanVK relay releases the display lock for acquire-fence polling (500 ms
  monotonic deadline). Reader replacement waits for polls to finish.
  DRM scanout forwards fences to KMS. [#3591](https://github.com/tiann/iDroid/commit/fb1db8d)
- Night Shift and True Tone use framebuffer selector 55 (9 × S31.32) and
  deduplicated `IDCO`/`IDCX`. Reset CRTC `CTM` to identity at close.
  CPU frames use parallel IEC 61966-2-1 LUT strips. ALS `0xff00/0x04`,
  type 9, subscribes via `IDSR(6)`. CIE 1931 XYZ carries lux in Y
  (24B156 offsets +64/+72). Vendor CCT and helper transforms are separate. [#3380](https://github.com/tiann/iDroid/commit/3134c5b)
- IOKit allocates one reply buffer. GPU parent `AppleARMIODevice` exposes
  four-byte LE vendor/device IDs from `RgfxDeviceInfo`. Diagnostics report
  rejected IOSurface layouts and SIGILL opcodes. [#3174](https://github.com/tiann/iDroid/commit/0318f3a) [#3658](https://github.com/tiann/iDroid/commit/64fb039) [#3622](https://github.com/tiann/iDroid/commit/d3e4e6f) [#3624](https://github.com/tiann/iDroid/commit/b4b3ea2)

## Sensors, firmware and guest differences

- `compass-motion` fuses calibrated hub accelerometer, gyroscope and magnetic
  readings for both locationd services. Suppress uncalibrated samples.
  Propagate intervals across processes, clear inherited HID clients and
  accept GNSS course at ≥1 m/s. [#3721](https://github.com/tiann/iDroid/commit/28f0e57)
- Validate `IOC_POWER` payload or `req_val` (EINVAL/EFAULT). Bypass stale
  cache on read, mask guest-off state and invalidate scan cursors. [#3550](https://github.com/tiann/iDroid/commit/c5dd7fe)
- Drain CNAME replies, short-circuit literal IPv4 and return ENETUNREACH for
  unreachable global IPv6. `net.idroid.dns4` (0x1ffa) wakes NECP.
  `lease.inc` forwards DNS4 and mirrors the `en0` proxy. [#2317](https://github.com/tiann/iDroid/commit/2efbaf1) [#3358](https://github.com/tiann/iDroid/commit/a4f6873)
- Preserve managed preferences, modes and xattrs with no-follow atomic writes.
  Keep Automatic dark mode and ARKit ANE opt-out. Check `/Sets/` and quarantine
  zero-filled Wi-Fi preferences. [#3627](https://github.com/tiann/iDroid/commit/4dd8a9a) [#3631](https://github.com/tiann/iDroid/commit/8b9bd92) [#3460](https://github.com/tiann/iDroid/commit/a9c26e4) [#2426](https://github.com/tiann/iDroid/commit/bda2553) [#3698](https://github.com/tiann/iDroid/commit/f537d5f)
- Load healthd and Mac biometrickitd on demand. Restore App cryptex launch
  jobs as needed. Rebuild camera presets at VGA, 1080p and 4K.
  [#3549](https://github.com/tiann/iDroid/commit/2ab66ea) [#3438](https://github.com/tiann/iDroid/commit/41dcf5f) [#3538](https://github.com/tiann/iDroid/commit/347c19b) [#3614](https://github.com/tiann/iDroid/commit/f1a2575) [#2842](https://github.com/tiann/iDroid/commit/218c9cd) [#3462](https://github.com/tiann/iDroid/commit/70363d5)
- Invalidate only MobileGestalt on panel shape/scale change. Reject symlinks
  for `display-mode` beside `ikernel-root`. Retain the Ultra Island tweak
  and add `clock_icon_ticks.m` to Reims. [#3501](https://github.com/tiann/iDroid/commit/1782018) [#2808](https://github.com/tiann/iDroid/commit/e2aa236)
- At this pin the host required 16-bit PCM, so the guest retained that header
  and stream over upstream Float32. Camera already timestamped once per frame.
  Reims supplies the `metaltri.m` compute selector. [#3446](https://github.com/tiann/iDroid/commit/ff03ee2) [#3170](https://github.com/tiann/iDroid/commit/7b1d5dc) [#3842](https://github.com/tiann/iDroid/commit/9aed50d) [#3579](https://github.com/tiann/iDroid/pull/3579)
- [GPU replay](gpu-patches.md#gpu-compatibility-at-the-december-20-idroid-update)
  rebased six Metal overlays. PanVK alone avoids AFBC using
  `VK_EXT_image_compression_control` or the `STORAGE` fallback. [#3818](https://github.com/tiann/iDroid/commit/7f70cb6)

The [scope comparison](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/idroid-225b97ce.md#already-in-ours) identified existing behavior.

- Log SIGKILL senders ([#3535](https://github.com/tiann/iDroid/commit/8bf1cc5)), cache datagram types ([#3296](https://github.com/tiann/iDroid/commit/a59bfeb)) and use
  a live parent for guest task creation ([#3473](https://github.com/tiann/iDroid/commit/f5b8bdf)).
- Use `BTN_TOOL_PEN` and `IDPN` for pen input ([#3874](https://github.com/tiann/iDroid/commit/c143fb7)) and
  `kIORegistryIterateParents` for iPhone Storage ([#3705](https://github.com/tiann/iDroid/commit/225b97c)).
- Launch `deviceaccessd` on demand ([#3553](https://github.com/tiann/iDroid/commit/2a689aa)). Current [fwprep](../../tools/oneios-tool/crates/oneios-fwprep/src/data.rs)
  removes a true `SBDisallowGlassTime` while setting lock-screen policy
  ([#3508](https://github.com/tiann/iDroid/commit/f598cb5)). Retry guest DNS bind after 10 s ([#2565](https://github.com/tiann/iDroid/commit/b611f72)).

OneiOS uses system VideoToolbox, `CodecServer` and parallel `StripPool`
copies for AVC and HEVC. The upstream camera-only encoder, Android activity,
location daemon and Mac-only changes stayed separate.

## Verification

[Host results](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/idroid-225b97ce.md#verification) include 162 signed guest tests,
89 Reims and 145 Metal patches (tree `7135d4ca`), and 368 passing Metal tests.
`the_product_sources_take_one_path_for_every_device` also failed upstream.
Phone checks still needed at this revision covered app launch, lock and Clock,
speaker and camera, color and ALS, Wi-Fi, heading, games, Chromium and Siri.
Compare frame, touch and thermal traces and verify Power HAL teardown and
CTM reset on return.
