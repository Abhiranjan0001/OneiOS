# Native runtime regressions at iDroid c5efe1f5

This [second comparison](idroid-c5efe1f5.md) retained the installed GPU stack.
[GPU migration](gpu-patches.md) used the same revision separately.

## Runtime contracts

- **kqueue.** Last alias close wakes blocked callers with EBADF. Defer slot
  reuse until active calls finish. Preserve dup2 and initial `EVFILT_USER`
  clear mode on re-registration. [#1756](https://github.com/tiann/iDroid/pull/1756) [#2022](https://github.com/tiann/iDroid/pull/2022) [#2023](https://github.com/tiann/iDroid/pull/2023)
- **Sockets.** Report high-descriptor readiness, accepted resets while
  dispatch is disabled and writable space. UDP `sendmsg_x` returns partial
  completion for batches of up to 256. [#1643](https://github.com/tiann/iDroid/pull/1643) [#1883](https://github.com/tiann/iDroid/pull/1883) [#650](https://github.com/tiann/iDroid/pull/650)
- **Idle.** Park unused timer and process watchers. Wake on earlier
  deadlines, NECP registration, children and pressure subscriptions.
  PID 1 keeps pressure checks. Read deadline time only for positive
  waits. [#1828](https://github.com/tiann/iDroid/pull/1828) [#2100](https://github.com/tiann/iDroid/pull/2100) [#2053](https://github.com/tiann/iDroid/pull/2053)
- **Memory.** Align absolutely, wrap searches within bounds and undo failed
  reservations. Zero-length operations preserve pages. Skip clearing only
  after successful discard. Reuse staging for large copies. [#1777](https://github.com/tiann/iDroid/pull/1777) [#1749](https://github.com/tiann/iDroid/pull/1749) [#2024](https://github.com/tiann/iDroid/pull/2024)
- **Headroom.** Task flavors and syscall 534 [cache](../../runtime/ikernel/src/mig/memory.rs)
  the current process sample per thread for 50 ms. Report the smaller
  of `max(total / 2, 1536 MiB) − RSS` and host availability less the
  [configured return reserve](../booter.md#210-ikernel-mode-engineikernel---mode-ikernel), both floored at zero. RSS approximates
  footprint. Region count is estimated at 256. Prefer other restartable
  extensions before WebKit WebContent, Networking and GPU helpers unless
  pressure is severe or the return reserve is at risk. [#1362](https://github.com/tiann/iDroid/pull/1362) [#1638](https://github.com/tiann/iDroid/pull/1638) [#1862](https://github.com/tiann/iDroid/pull/1862)
- **Lifetime.** Check both semaphore rights and sample zero-time waits
  before signaling. Check registry generations even for high IDs. One
  thread handles exit while siblings park. Bound shared lock and deferred
  wake draining at 50 ms. Fork resets exit state. [#1965](https://github.com/tiann/iDroid/pull/1965) [#1755](https://github.com/tiann/iDroid/pull/1755) [#1659](https://github.com/tiann/iDroid/pull/1659) [#2174](https://github.com/tiann/iDroid/pull/2174)
- **Workgroups.** Use guest CPU count for parallelism. Sample the read-only
  commpage quiescence counter every 16 traps, updating at most once per
  4 ms across forks. Retain 24 MHz and epoch. [#2176](https://github.com/tiann/iDroid/pull/2176) [#1334](https://github.com/tiann/iDroid/pull/1334)
- **Graphics.** Release respects active lookups. Keyed selectors 9–11
  share up to 4 MiB per surface separately from bulk attachments.
  `&20h` maps to four-byte RG16Float `2C0h`. Fork handles idle,
  connecting and borrowed event sockets. Thread-local replies respect
  exact receive limits. [#1776](https://github.com/tiann/iDroid/pull/1776) [#776](https://github.com/tiann/iDroid/pull/776) [#2167](https://github.com/tiann/iDroid/pull/2167) [#2056](https://github.com/tiann/iDroid/pull/2056) [#1758](https://github.com/tiann/iDroid/pull/1758)

## Build and regression checks

With [native prerequisites](../building.md#native-runtime-build-ikernel-and-phone-ikernel),
build all targets or select `oneios-tool build ikernel rust` for the kernel
alone. Building leaves the installed runtime unchanged.

```sh
oneios-tool build ikernel all --out out/idroid-next
oneios-tool build runtime out/idroid-next-host
bash runtime/ikernel/test-host.sh -- --test-threads=8
cargo test --manifest-path runtime/Cargo.toml --locked --offline -p xnuhost --lib ikernel_host::run
cargo test --manifest-path tools/oneios-tool/Cargo.toml --offline --locked -p oneios-tool --bin oneios-tool
cargo test --manifest-path tools/oneios-tool/Cargo.toml --offline --locked -p oneios-phone -p oneios-package --lib
```

[Host results](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/idroid-next.md#build-and-regression-checks) recorded six targets,
761 passes, ten ignored and 114 signed xtool guests. Four shaders embedded
all 6,119 pinned `metaltri.metal` bytes in `__DATA,__oneios_msl`. Runtime
shader compilation remained unverified.

## S24 Ultra verification

On December 15, 2026 a stopped SM-S928B iPhone18,2 24B156 root (0.1.92)
failed all five [backportcheck](../../runtime/ikernel/tests/backportcheck.c) fields with `a8cd550ab3d3`. After backup,
only kernel `17d00666fb0d` and supervisor `401b4a733b76` changed.

The following device tests require an authorized, stopped takeover root.
They upload temporary signed checks and run the installed kernel.

```sh
oneios-tool phone ikernel backportcheck --from out/idroid-next
oneios-tool phone ikernel ipccheck --from out/idroid-next
oneios-tool phone ikernel clockcheck --from out/idroid-next
oneios-tool phone ikernel aiocheck --from out/idroid-next
```

Handoff, alignment, memory, UDP, queues, workgroup, once, kqclear, exitquiet,
IPC, clock and AIO passed. Queue coverage held an alias through 6,000 cycles.
The 8 GiB alignment test used the heap because the cache can occupy the
only aligned default address. [Clock and AIO measurements](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/idroid-next.md#s24-ultra-verification)
include a 10,085 µs wait, stable UUID and two local clocks.

| Boot | First frame and presents | Temperature and return |
|---|---|---|
| Eight CPUs, 1792 MiB reserve | 10.9 s, 24,921/24,921 | Guard blocked injection at 45.3 °C case, 88.4 °C SoC. Enforcing One UI in 75 s. |
| Same pair | 12.0 s, 4,151/4,151 | Started at 41.4/89.6 °C case/SoC, heavy at 95.4 °C SoC, ended at 44.2 °C case. Enforcing One UI in 77 s. |

On boot two, Safari launched from dock slot two (1560,3740). Unresolved
shared strings prevented `transition-evidence` from confirming Home → app →
Home (exit 1). The 51 s log had no hangs, watchdog kills, jetsam or crashes.
All 600 moves ran in 5 s. Four windows showed 477 frames over 4.02 s
(118.66 FPS), zero drops or release waits and a 64.593 ms maximum commit
gap. These data establish neither app visibility nor a performance gain.

After return, `oneios-tool phone ikernel update` restored both originals
from backup. Reapplying the installed V54 kit reproduced all phone sums
and 22 hashes, `session none returned` and `ready 1`. Deliberate memory
pressure, Mac desktop changes and [xzm reclamation](https://github.com/tiann/iDroid/pull/1761) remained separate.
