# Standalone CPU selection at exec

The [Rust command](../../runtime/ikernel/src/main.rs) implements [iDroid #3886](https://github.com/tiann/iDroid/pull/3886) with `--p-cores` and
`--e-cores` before the guest path. Lists contain comma-separated,
case-sensitive executable basenames. Both default empty. Performance
wins ties. Takeover, device profiles, cpusets, frequency limits, thermal
guards and realtime policy remain unchanged.

## Selection and restore

1. The [program policy](../../runtime/ikernel/src/home_cores/programs.rs) follows the [upstream topology rules](https://github.com/tiann/iDroid/blob/409148180bd899feae6a7394d98bbe96addc552f/kernel/cpu_topo.h). Use
   hardware maxima unless incomplete and scaling maxima cover more policies.
   Never mix sources. Require unique assignments covering all online CPUs
   and ≥10% spread. Efficiency covers policies within 5% of the minimum.
2. Intersect the group with inherited affinity. Linux also applies cpuset
   and online constraints. Require two available cores. Threads inherit
   the result.
3. Fork preserves original affinity for cluster changes, unlisted helpers
   and unusable groups. External changes supersede saved masks.
   The [SpringBoard touch watcher](../../runtime/ikernel/src/home_cores.rs) shares the fork/exec lock. Exec ends
   temporary placement and sets the new restore mask.

## Verification

Run `runtime/ikernel/test-host.sh home_cores:: -- --test-threads=8` with
at least four available CPUs. [Ten tests](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/idroid-exec-cores.md#verification) passed
on 32 CPUs and under `taskset --cpu-list 0-3`, covering real fork, exec
during touch and inherited, external and unavailable masks. Android arm64
linked. Earlier sessions 63 and 65 supplied eight-CPU fixtures only.

For an authorized standalone check with [matching runtime and prepared root](../building.md),
set `ANDROID_SERIAL` to the selected device.

```sh
oneios-tool phone ikernel boot -- --p-cores SpringBoard,backboardd --e-cores analyticsd
oneios-tool phone ikernel status
```

Inspect `Cpus_allowed_list` in `/proc/<pid>/status`. With all eight CPUs
and those frequency layouts expect P 2–7, E 0–1 on S24 Ultra and P 3–7,
E 0–2 on S23 Ultra. Unlisted helpers recover inherited affinity. Run
`oneios-tool phone ikernel stop` and omit both options next boot.
Battery and temperature effects remain unmeasured.
