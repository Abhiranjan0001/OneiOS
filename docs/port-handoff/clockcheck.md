# Native guest clock consistency

[clockcheck](../../runtime/ikernel/tests/clockcheck.c) extends the pinned `timebase` coverage of absolute and
continuous time and kevent timers. It tests Mach clocks, boot identity
and local TimeSync in one guest process, independent of clocksyncd,
XPC, network synchronization and receiver compatibility.

## Build and verify

With the [iOS SDK and matching stubs](../build/ikernel.md), run

```sh
oneios-tool build ikernel guest --guest-parts tests --out out/ikernel
C=out/ikernel/guest/usr/local/bin/clockcheck
oneios-tool ios codesign --verify "$C"
oneios-tool ios macho-check "$C"
```

The [builder](../../tools/oneios-tool/crates/oneios-tool/src/build_ikernel_guest.rs)
rejects duplicate upstream names. The arm64e iOS 27 test signs as
`clockcheck` without entitlements. On SDK 26.5 a generated header
declares `pipe2`, `dup3` and Darwin 27 `O_CLOFORK` for `bootfixes`,
`kqclear` and `openlock`. Calls link against iOS 27 libSystem.

## Run on the phone

For an authorized [stopped-root test](../build/v54.md#compare-stopped-root-tests)
with One UI active and matching iKernel installed, run
`oneios-tool phone ikernel clockcheck --from out/ikernel`.
The [phone command](../../tools/oneios-tool/crates/oneios-phone/src/ikernel/clockcheck.rs) checks signing ID and SHA-256, runs just this
program under `ikernel-root/private/var/tmp` with panel port zero
and a 30 s timeout, then removes temporary files.

The [standalone alternative](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/clockcheck.md#run-on-the-phone) requires separate
authorization to change `ikernel/root` with `bin/fwprep` installed.
Use a fresh output directory, back up the standalone installation first
and check all previously staged guest files. The runner copies them
and prepares registry and Data. Restore saved files on failure.
This path has host coverage only. With the test built above, stage only
the executable and signed fixture in a fresh directory.

```sh
D=out/ikernel/standalone
oneios-tool build ikernel rust --out "$D"
mkdir -p "$D/guest/usr/local/bin"
cp -p "$C" "$D/guest/usr/local/bin/"
oneios-tool phone ikernel stage "$D"
oneios-tool phone ikernel run --timeout 30 /usr/local/bin/clockcheck
```

## Read the result

A pass starts `clockcheck ok tb=125/3` and ends
`uuid_stable=1 local_clocks=2`. No wall times or identifiers are printed.

| Field | Requirement |
| --- | --- |
| `wait_us` | Both clocks advance. A 24 MHz `mach_wait_until` wait reaches at least 10,000 µs. |
| `system_span_ns` | Wider of two `mach_absolute_time` brackets. Each SYSTEM_CLOCK read fits its bracket after truncating fractional nanoseconds. |
| `wall_span_us` | Wider `gettimeofday` bracket. CALENDAR_CLOCK fits each at µs precision. |
| `boot_gap_us` | Maximum distance of calendar minus `kern.boottime` outside Mach sampling, below 100 ms per [commpage tests](../../runtime/ikernel/src/commpage.rs). Wall corrections can change it independently. |

Boot time and a valid nonzero NUL-terminated `kern.bootsessionuuid`
stay stable **within** the run. Type 42 returns base clock ID and Mach
domain. Match both services by `ClockIdentifier`, registry ID and timebase.
Selectors 0/1 round-trip three adjacent ticks exactly, covering all 125/3
fractional phases. Through the daemon user client register, open, read
and close handles. Balance port manager references, require one nonzero
CoreAudio domain and subscribe/cancel for types 42 and 24.

Failure exits 1 with `clockcheck fail check=<name> code=<number>`.
The code is a Mach/system error, selector for scalar-count mismatch,
or zero for a comparison failure.

## Validation

On the [S24 Ultra stopped root](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/clockcheck.md#validation), the old iKernel
failed `clock_ports code=0`. Updated runs all reported zero boot gap,
stable UUID and two local clocks.

| Check | Wait (µs) | System bracket (ns) | Calendar bracket (µs) |
| --- | ---: | ---: | ---: |
| Before Boot 43, run 1 | 10,091 | 3,583 | 2 |
| Run 2 | 10,094 | 3,542 | 2 |
| Run 3 | 10,089 | 2,875 | 2 |
| Boots 44 and 45 | 10,102 and 10,081 | — | — |
| 24C69 daemon handles | 10,086 | — | — |
| 24C69 domains, subscriptions and references | 10,110 | — | — |

The [PR 275](https://github.com/akshaynexus/OneiOS/pull/275) Linux build verified signatures and imports for
67 programs including clockcheck (39 imports), bootfixes (82) and
timebase (10). It skipped four
Metal tests now built with embedded shader source. See [clock service registration](boot42-clock.md#native-24c69-clock-daemon)
for live daemon results.
