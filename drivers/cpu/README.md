# Hosted CPU topology

The [XNU series](../../kernel/device/patches/xnu-12377/series) includes
UniXNU-droidvm's `droidvm-amp.patch`. `__ARM_AMP__` enables the Edge scheduler
and separate processor sets per cluster type. Every CPU node must carry
`cluster-type`. An SMP value can panic in `cluster_type_to_pset_type()`.

| Device tree | Contract |
|---|---|
| `/cpus/cpuN` | `cluster-type` is `E` or `P`, efficiency first when present. Publish nonzero `l2-cache-size` and `l3-cache-size` from the assigned core. |
| `/arm-io/cpufreq` | `reg` spans one 4 KiB register window per vCPU. Requests use that core's capacity and frequency table including boosts. |

[Board generation](../../tools/oneios-tool/crates/oneios-kernel/src/build_oneios_board.rs)
compiles upstream `package/DroidVMCpufreq.c`. `droidvm_cpufreq_attach()` sets
thread-group preferences and forwards frequency requests to the
[host plan](../../docs/hardware-platform.md#1-cpu). Check `hw.nperflevels`
and `hw.perflevel0.*` (P), `hw.perflevel1.*` (E) on a two-cluster guest.
The S24 Ultra uses two E and six P vCPUs. Fast-first placement can map the
first P vCPU to the X4. Never infer host CPU numbers from guest indices.
