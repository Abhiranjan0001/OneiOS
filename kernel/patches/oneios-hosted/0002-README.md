# 0002 — Hosted user execution and copyio

[Patch 0002](0002-return-to-user-copyio.patch) follows 0001 and 0003 in the
[series](series). It connects XNU exception return and copyio to the
[host-call ABI](../../../runtime/xnuhost/include/xnuhost/hostcall.h).

## Thread and trap contract

1. `arm64_thread_exception_return` branches to `hosted_thread_exception_return`.
   It resets `sp` to `kstackptr` before `hosted_user_loop`. All syscall returns,
   continuations and thread bootstrap returns use this path.
2. `hosted_twin_ensure` pairs each XNU thread with a Linux thread in its task's
   process. It configures `thread_set_pac` from `ARM_MACHINE_THREAD_DISABLE_USER_JOP`
   and retains the pmap until the twin dies. An exec that changes the map replaces
   the twin. `machine_thread_destroy` calls `hosted_thread_twin_destroy` to release it. The machine state uses
   `hosted_thread`, `hosted_pmap`, `hosted_pac` and `hosted_refill` in reserved slots
   4, 12, 14 and 6 respectively.
3. Before `thread_run`, reset the I/O tier, check preemption depth and handle pending
   ASTs through `ast_taken_user` with interrupts masked. Honor the commpage preemption-free zone after an
   interrupt. `recount_enter_user` and `recount_leave_user` bracket user execution.
4. `hosted_state_to_user` and `hosted_state_from_user` convert `arm_context_t` and `xh_user_state`
   (x0–x30, sp, pc, NZCV, fpsr/fpcr, v0–v31 and `tsd` from `cthread_self`).
   `ml_check_signed_state` authenticates the saved state before entry. XNU signs
   it again on return. Twins omit hardware debug and SME state.

| Trap | Dispatch |
| --- | --- |
| SVC, fault, undefined instruction, breakpoint or FP | `hosted_trap_esr` supplies `sleh_synchronous` with context, ESR and FAR. Preserve the SVC immediate, BRK immediate (read from task text if missing), and Linux syndromes such as FPAC. |
| User page fault | Try `hosted_user_fill` first. A missing Linux mapping can be a TLB miss. Otherwise synthesize an EL0 permission fault so `arm_fast_fault` precedes `vm_fault`. Refill on return. [0071](0071-cache-maintenance-fault-read.patch) treats cache maintenance as a read access-flag fault while preserving CM and WnR. |
| Interrupt | `hosted_user_interrupt` calls `sleh_irq` on the interrupt stack. |
| `XH_TRAP_EXITED` | Deliver `SIGKILL` to the task. |

## Copy contract

`WRAP_COPYIO` retains `copy_validate` for `copyin`, `copyout`, `copyinstr`, atomic
operations, `copyin_word`, map variants and `uiomove`. Hosted kernel addresses are low.
Check the kernel range explicitly instead of testing bit 55. Reject user ranges reaching
`VM_MIN_KERNEL_ADDRESS` or `xh_info.user_va_limit`.

`hosted_copy_user_pages` walks the page table and copies through the RAM window.
Under the pmap and TLB locks it touches only the window and a 1 KiB stack buffer.
Access the caller's buffer outside the locks. Try the pmap lock only once if interrupts
are masked. `hosted_user_atomic` performs single-access operations for
`hosted_copyin_atomic32`, `hosted_copyout_atomic32`, their 64-bit counterparts
and `hosted_copyin_atomic32_wait_if_equals`. If paging is allowed,
try `arm_fast_fault` then `vm_fault`. Unresolvable or out-of-window device memory
returns `EFAULT` without a kernel recovery entry. [0025](0025-README.md) supersedes
the original text fixup at validation.

## Historical host coverage

On 2026-11-10, `hosted_selftest=1` on QEMU Cortex-A710 passed 27 checks with twins
(including four vCPUs) and 21 with `--no-tasks`. The eight-page test covered faulting
copies, boundaries, string limits, alignment, atomic wait, protection and address
checks. A twin exercised register and vector state, instruction and write faults, BRK
and undefined instructions. QEMU user mode skipped seccomp SVC. This standalone test
did not exercise a live task's full trap loop or kernel interrupt delivery.
See [the test record](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/kernel/patches/oneios-hosted/0002-README.md) and [subsequent collection boots](notes-boot.md).
