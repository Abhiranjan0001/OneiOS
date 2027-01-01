# Native compatibility through iDroid ab9709aa

The December 18, 2026 [reference range](https://github.com/tiann/iDroid/compare/c554e1d05e7e70794c91dd455c6fee82175e46c1...ab9709aa20dbaf95ee869b212f636d0078855cc0) covered 363 commits, including
170 touching `kernel/`. These changes had host coverage only.

## Darwin interfaces

| Change | Rust behavior |
|---|---|
| [Signal range in kill, #3246](https://github.com/tiann/iDroid/commit/59f50eb) | Signals ≥32 return EINVAL. |
| [Darwin's RLIM_INFINITY, #3328](https://github.com/tiann/iDroid/commit/5fa7444) | Convert INT64_MAX in both directions so V8 never sees −1 for `RLIMIT_DATA`. |
| [NULL guest paths, #3291](https://github.com/tiann/iDroid/commit/22b4498) | `access` and `readlink` return EFAULT. |
| [Invalid fcntl lock types, #2731](https://github.com/tiann/iDroid/commit/14abd4a) | Reject unknown types after checking EBADF. `F_UNLCK` queries report writers. |
| [Sub-millisecond lock timeouts, #2561](https://github.com/tiann/iDroid/commit/7eb13ce) | `F_SETLKWTIMEOUT` measures monotonic nanoseconds from first conflict. |
| [Task self port on MOVE_SEND, #3324](https://github.com/tiann/iDroid/commit/90b1a78) | Copy the last `mach_task_self()` reference so Chromium helpers keep the name. |
| [SO_ERROR read-once, #2571](https://github.com/tiann/iDroid/commit/4ddd52d) | Read length first, consume once and copy even a short or empty prefix. Zero error still probes NECP readiness. |
| [mprotect alignment, #2999](https://github.com/tiann/iDroid/commit/1d7b922) | Reject unaligned starts and wrapping sizes with EINVAL. |

Far deadlines already used nonwrapping `tick_time` ([#3247](https://github.com/tiann/iDroid/commit/a42c10b)). [#384](https://github.com/akshaynexus/OneiOS/pull/384) covered
stale readiness ([#2716](https://github.com/tiann/iDroid/pull/2716)). [The next update](idroid-225b97ce.md) added
port exhaustion, message bounds, VM tail zeroing, select timeout and
usage fixes. It also passed render events with queued presents on all
phones. This [GPU revision](gpu-patches.md#gpu-compatibility-at-the-december-18-idroid-update)
had used `IKERNEL_QUEUE_DISPLAY=1` only on S24 Ultra.

## Guest adaptations

- Refresh `stream_outputs()` after the S24 Ultra standby return. Bound pool
  allocation, check NV12 and recheck stop after each handler. Preserve
  feedback, raw sensors, still queue and metadata. [#2842](https://github.com/tiann/iDroid/commit/218c9cd)
- The Rust kernel lacks `/dev/idroid-camera-encoder`. Exclude `encoder.m`,
  keep `base.h` beside the provider and return false from
  `cameraEncoderStarting()`. [#2746](https://github.com/tiann/iDroid/commit/889bb6c)
- Retain UDP bind retries [#2565](https://github.com/tiann/iDroid/commit/b611f72). At this pin `lease.inc` replaced upstream
  DNS4 and proxy publication ([#2317](https://github.com/tiann/iDroid/commit/2efbaf1) [#3358](https://github.com/tiann/iDroid/commit/a4f6873)). Hash three installer headers
  in the build stamp.

## Verification

[Host results](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/idroid-ab9709aa.md#verification) included 456 unit and six root
passes, five ignored, two IPv6 failures (EAFNOSUPPORT) and 85 Metal runtime
passes. Local `llvm-as` rejected `captures(none)` in cache tests. Reims
Android checking and pin, gitlink and patch tests passed. Outstanding phone
checks covered Chromium, unaligned `mprotect`, camera preview/record/stills,
S24 Ultra swaps and Metal rebases (runtime 0004/0005/0008 and rendering
0001/0003/0005).
