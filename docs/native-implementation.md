# iKernel implementation and ownership

[Native runtime](native-runtime.md) · [Source comparisons](port-handoff/README.md)

## Goal and licensing decision

Native iOS uses [Rust iKernel](../runtime/ikernel/Cargo.toml), a separate
GPL-3.0-or-later executable. OneiOS retains the MIT-licensed drivers, supervisor
and bridge protocol. Hosted XNU remains an independent engine. Retiring it requires
device evidence for hardware coverage and safe return to One UI.

The [original Rust baseline](https://github.com/tiann/iDroid/tree/23408440acd7d2b1155d2ba399cb14f0999a1724)
predates the [active iDroid pin](https://github.com/tiann/iDroid/tree/1a7bdada05131e92e64c99215f5cbeb6381c6528).
The [builder](../tools/oneios-tool/crates/oneios-tool/src/build_ikernel.rs),
`external/ikernel-oneios` gitlink, C++ reference, guest components and
[GPU inputs](port-handoff/gpu-patches.md) use `1a7bdada`. See the
[compatibility audit](port-handoff/idroid-1a7bdada.md) for ports and differences,
including earlier [syscall](port-handoff/idroid-ab9709aa.md) and
[bridge updates](port-handoff/idroid-225b97ce.md). The [December 16 comparison](https://github.com/tiann/iDroid/compare/c5efe1f58703263a01c37bf9b2a7309d6f10f957...c554e1d05e7e70794c91dd455c6fee82175e46c1)
records an intermediate source revision. Normal builds can fetch the
[pinned reference](references.md#native-runtime-reference-pin) directly. The
comparison executable stays out of the runtime package.

Keep iDroid derivatives separate from MIT executables. Before distributing a
combined build, verify terms and include applicable source, build materials and
notices. A process or submodule boundary alone cannot settle distribution terms.

## Code ownership after cutover

| Owner | Responsibility |
| --- | --- |
| Rust iKernel | iOS process loading, Darwin ABI, Mach services, VM and threads |
| [Hardware bridges](../runtime/bridges/) | Android HAL access and privileged handles, independent of hosted XNU memory and vCPUs |
| [xnuhost](native-supervision.md) | Sessions, thermal guards and [return to One UI](../oneos/interface.md) |
| [GPU path](../runtime/xnuhost/src/ikernel_host/options.rs) | Default Metal2Vulkan/Reims (`reims-graphics.bundle` and `ikernel-gpuhost`). Opt-in `ikernel-gpu-engine=nativemetal` uses UniXNU/NativeMetal direct KGSL `0x4147` on Adreno 740/750. Missing or unsupported targets fall back to Reims. The opt-in path has host coverage only. |

Use bounded, typed control messages and explicitly authorized buffer handles.
Keep bulk data off the control channel. Retain buffers through fence completion.
Do not expose arbitrary syscalls, ioctls or address spaces to the guest.

## Dyld image information

On exec [iKernel](../runtime/ikernel/src/proc.rs) records the address and size of
dyld's `__all_image_info`. [`TASK_DYLD_INFO`](../runtime/ikernel/src/mig.rs) returns
four 32-bit words and the 64-bit format in a fifth word if space permits.
`PROC_INFO_CALL_SET_DYLD_IMAGES` replaces the disk address once when dyld enters
the shared cache. Fork inherits it until exec. Startup clients such as Sentry
can read the live image list.

## Timer and message costs

- [kqueue](../runtime/ikernel/src/kevent.rs) scans a bitmap of armed timers in slot
  order under the event lock. Disabled timers accumulate missed ticks. One-shot
  expiry, deletion and child reset clear membership. Mach and kqueue timers publish
  the next wake under lock. Only an earlier deadline needs a futex wake. Expired
  waits go directly to expiry.
- [Mach IPC](../runtime/ikernel/src/ipc.rs) keeps 1–24 byte bodies in the same
  128-byte arena class, avoiding a second allocation. Port lookups reject impossible
  names such as a swap release flag `0x1` before locking. Valid names retain rights
  and dead-name checks. This private layout changes with the process.
- [IOSurfaceRoot selector 58](port-handoff/iosurface-transaction-query.md) returns
  an empty transaction list for valid local mappings. There are no transaction
  producers. Invalid requests still fail.

The isolated x86-64 release benchmark used seven batches of 50,000 scans and 256
occupied slots. Median cost with four timers fell from 174.8 to 10.3 ns and with
256 from 339.8 to 194.1 ns. This excludes registration, wake and delivery. To
repeat just the host comparison from the repository root, run

```sh
cargo test --release --locked --manifest-path runtime/ikernel/Cargo.toml timer_scan_bench -- --ignored --nocapture
```

## Memory and power

RunningBoard logged 88 limit conversion errors in ten seconds during app switching
on SM-S928B 24C69. Following [XNU](https://github.com/apple-oss-distributions/xnu/blob/main/bsd/kern/kern_memorystatus.c#L8148-L8174),
[`MEMORYSTATUS_CMD_CONVERT_MEMLIMIT_MB`](../runtime/ikernel/src/bsd_misc.rs) returns
positive MiB values, the task default for nonpositive limits and `ESRCH` for missing
or exited tasks. Only root or `com.apple.private.memorystatus` may use
`MEMORYSTATUS_CMD_SET_PRIORITY_PROPERTIES`. Lower bands reclaim first within a tier,
falling back to task role until updated. [Eligibility, budget and return reserve](port-handoff/wallpaper-guest.md#lock-screen-reclaim-under-pressure)
remain unchanged.

[PR #508 measurements](port-handoff/ikernel-thermal-efficiency.md) include an S24 Ultra
24B156 takeover and host benchmarks. First frame went from 15.8 to 13.6 s under
different loads and starting temperatures. S23, S25 and S26 had host coverage only.
The [allocator](../runtime/ikernel/src/shm.rs) uses 16 class locks. The initial
64 KiB tail-discard experiment was [superseded](https://github.com/akshaynexus/OneiOS/commit/874e348e28c2a62e45d6be341af2f838e0ba8c8f).
Only blocks **above 1 MiB** discard tail pages on free. Smaller IPC blocks stay
warm to avoid TLB shootdowns and page faults.

For a log reading `busy >= 10% or steady 20/70%`, see [interactive power control](port-handoff/ikernel-power.md).
During steady unattended flips the GPU needs 20% busy to keep a hold and 70%
to reenter. SoC-only changes at 86, 92 and 97 °C require 5 s dwell and 6 °C
recovery hysteresis. Case and battery thresholds act immediately. At 55 °C
battery temperature the takeover guard requests return and holds the CPU
ceiling at 60% or lower until return.
