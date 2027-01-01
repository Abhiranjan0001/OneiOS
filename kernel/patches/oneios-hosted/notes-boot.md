# Hosted machine layer and early boot failures

[Patch index](README.md) · [Build a hosted collection](../../../docs/build/kernel.md) · [Current devices](../../../README.md#devices)

## Machine contract

The [series](series) follows the board patches. `CONFIG_XNU_HOSTED=y` in
[oneios_hosted_defconfig](../../device/configs/oneios_hosted_defconfig) passes
`-DXNU_HOSTED=1` to C and assembly. The VM build uses a separate tree and defconfig.
See [0001](0001-hosted-machine-layer.patch), the [host ABI](../../../runtime/xnuhost/include/xnuhost/hostcall.h)
and the [loader](../../../docs/booter-machine.md).

| Boundary | Implementation |
| --- | --- |
| Entry | `_start` → `hosted_start` takes x0 boot arguments, x1 host-call vector, x2 vCPU. `hosted_asm.s` also starts secondary CPUs, enters upcalls and changes stacks. `hosted_apply_chained_fixups` rebases standalone kernels before function calls. |
| Registers | `x18` points to `struct xh_cpu` and its interrupt mask. `TPIDR_EL0` holds the current thread. `HOSTED_FN` and `hosted_hc` call unsigned vector entries from arm64e. Context switches avoid EL1 PSTATE fields. |
| Kernel VA | `0x2000000000..0x3bffffffff` maps the −128 to −16 GiB layout modulo 2³⁸, preserving T1SZ=26 table indices. Pointer stripping, PVH, zone page numbers, pointer unpacking and SMR hashing account for low kernel addresses. |
| Mappings | The image window doubles as the physical aperture (`physmap_base = gVirtBase`). Dynamic memory starts at `xh_info.kva_base` and spans `kva_size`. No low-globals alias, TTBR switch or TLBI. `hosted_pmap.h` walks guest tables, eagerly enters kernel pages and treats host mappings as TLB entries. Flushes include nested pmaps. |
| Faults and I/O | `hosted_machine.c` tries a kernel fill before `sleh_synchronous` on a synthesized `arm_context_t`. `hosted_mmu_kvtop` translates addresses. `ml_io_map` uses the host `io_map` call. See [user return and copyio](0002-README.md). |
| Interrupts and stop | `hosted_irq_upcall`, `hosted_irq_poll` and `hosted_interrupt` provide IRQ delivery. Idle uses `cpu_idle`. `pe_serial.c` uses the host console. Panic logs and halts with `XH_HALT_PANIC`. |

The hosted build omits TCR programming and scheduling-hygiene timeouts. The
`kalloc.c` guard permits stock Clang builds without fixed or variable type views.

## November 2026 boot evidence

These [early runs](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/kernel/patches/oneios-hosted/notes-boot.md) used iPhone18,2 24A446 hosted XNU. Native iKernel results for the
[S24 Ultra](../../../docs/native-runtime.md#staged-native-273-upgrade) and
[Mi A3](../../../docs/laurel-sprout.md) cover different engines and builds.

- **QEMU user mode, 11 November.** Cortex-A710, eight vCPUs, 4 GiB, real image set.
  The default `max` CPU's 512-byte DC ZVA block overwrote the stack in XNU's
  64-byte `bzero` loop. The collection through 0015 (277 panic stubs) started
  corecrypto POST, PSCI, Image4, AMFI, Seatbelt and APFS, then mounted root and
  SystemCryptex. First-start `newfs_apfs` (PID 2) incurred shared-cache validation.
  [0013](0013-shared-region-size.patch) provides an 8 GiB region and
  [0014](0014-parallel-code-hash.patch) hashed 5.8 GiB on eight threads in about
  3 min. The [Data seed](0004-README.md) took 61 s for 6,024 files (1,216,961,847
  bytes) and 14,813 folders. On reuse, launchd incurred validation instead.
- **Launch.** `Early boot complete` preceded about 125 processes in 5 min, but
  SpringBoard trapped seven times. Through 0025 (214 panic stubs), 1,000 s yielded
  123 services and about 190 processes without panic. SpringBoard and backboardd
  survived. `chronod` aborted in `query_displays`. The single-color console flushed
  about twice per second without a compositor swap or `session/ready`.
- **S24 Ultra, 11 November.** Eight CPUs and 5,791 MiB hashed in 23 s. First user
  process `newfs_apfs` exited with wait status `0xb` and Data mount failed with 5.
  libobjc's `realizeClassWithoutSwift` masked an isa to bits 3–42, retaining four
  authentication bits on a 39-bit Linux host. [0027](0027-user-pac-off-narrow-host.patch)
  selects XNU's unsigned user state and disables user keys on narrow hosts
  (fewer than 47 bits). A wide-VA QEMU run cannot validate that path.

| Symptom | Resolution or interpretation |
| --- | --- |
| Nested kernel fault during copyout | [0015](0015-fault-depth-per-thread.patch) tracks depth per thread because a handler may sleep and yield the CPU. |
| First workqueue assert or `Debugger synch pending on cpu 0` | [0016](0016-nonstandard-cpu-topology.patch) handles a single CPU or missing core class. [0017](0017-debugger-ack-timeout.patch) allows for host scheduling during stackshots. |
| Missing AppleKeyStore and fatal system bag error | [0022](keystore/README.md) supplies a software service. The task then logged `DONE MKB_INIT`. |
| `FBDisplayManager` trap or `query_displays` abort | Missing main display. [0020](display/README.md) allowed clients to open the framebuffer. [HID](hid/README.md) queued events. Neither alone proves visible output. |
| Text corruption, dyld assertions or failed workqueue trap | [0025](0025-README.md) separates task creation, timing and page validation failures. |

Nonfatal early findings included an absent fstab entry, overprovisioning-volume
creation failure and a seed without `oneios-init`. A standalone `xnu.macho` cannot
reach these stages without [prelinking](../../prelink/README.md).

## iOS 16.5 compatibility

The [Galaxy A56 fork](../../../docs/a56.md) reached the Lock Screen with 20F66.
Consult the [profile generator](../../../tools/oneios-tool/crates/oneios-tweaks/src/apply.rs)
and [later compatibility patches](notes-compatibility.md) before changing defaults.

| Patch | Selection and ABI |
| --- | --- |
| 0068 | MIG IDs 3403/3404 use three registered ports on iOS 27 and one out-of-line descriptor on 16.5. `mig_init` selects `hosted_task_ios16_server.c` only with `oneios-legacy-registered-ports=1`. Changing `task.defs` globally broke iOS 27 launchd with `MIG_TYPE_ERROR` (−300) and `initproc exited` at 184 s in the 21 November test after `b2fa083`. |
| 0077 | `oneios-legacy-bootstrap-replies=1` accepts ordinary MIG reply ports at bootstrap. Default 0 preserves the iOS 27 check. |
| 0072 | Size-triggered IOMobileFramebuffer conversion maps the 0x46c swap record to 0x6e0 and adapts frame info from two outputs to one. IOSurface info maps 0xc68 to 0xa68 and limits 0x28 to 0x18. `oneios-iomfb-swap16=0` disables it. Bulk attachments and accelerator calls are outside this conversion. |
| 0073, 0074 | Exec-label diagnostics identify a refusing MAC policy. [Sandbox exceptions](notes-startup.md) are narrowly scoped. The cache-volume check accepts SystemOS above the verified OS mount. |
| 0004, 0029 | `oneios-amdgpu-probe=1` enables the optional probe. The IOKit trace includes scalar and structure sizes. |
