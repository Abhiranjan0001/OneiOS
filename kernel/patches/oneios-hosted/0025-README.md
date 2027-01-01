# 0025 — Text validation and task isolation

[Patch 0025](0025-text-fixup-once.patch) and the [host task layer](../../../runtime/xnuhost/src/task.rs)
address three failures that occurred together during concurrent launchd spawns.

## Protect signed text

Running `text_fixup` on every validated page changed matching data and link-edit words
as well as code. A UPL commit can invalidate the cached signature check, even after
reading page zero at exec. Revalidation then hashed changed instructions and killed
the process with `Text page corruption detected`.

- After `vm_fault_validate_cs` succeeds, `vm_fault_enter_prepare` calls
  `hosted_text_fix_page` only for untainted file-backed executable user mappings.
  `cs_text_fixup_page` keeps Droid-VM's boot-argument handling.
- For each physical page, track the object, offset and each changed word before and
  after the fixup. Skip matching, already fixed pages. Private copies inherit the changes.
- `vm_page_validate_cs_mapped_slow` hashes a copy from `hosted_text_original` with
  original words restored. `hosted cs:` identifies persistent failures with or without
  fixups. If allocation of a record fails, the page can execute but may fail its next
  validation. Instruction-cache coherence on reuse relies on Linux executable mapping.

## Keep tasks and threads separate

| Failure | Cause and invariant |
| --- | --- |
| dyld `!sMemoryManagerInitialized`, xpcproxy exceptions, `thread_run` returning −3 | Waiting for the factory released the table lock before the chosen slot was marked used. Two vCPUs could share a handle, reply and Linux address space while orphaning another process. Serialize creation from slot selection through reply with `CREATING`. |
| `thread_create` returning −110, premature slot reuse | Signal interruptions reduced a counted 10 s wait to 33 ms. Use elapsed time, retain task slots until the factory reports death, and keep thread slots until Linux clears the TID or the process dies. XNU retries twin creation three times before panic. |
| `hosted check:` | Optional `hosted_mapcheck=1` records virtual mappings, protections and per-page counts. Check replacement without flush and recycling while mapped. Audit every 1,024 user returns and on BRK. Recheck mismatches after 2 ms to exclude modify-bit clearing before range flush. |

`answered after 1 s` once compared only whole seconds. It could fire across a second
boundary without a stall. [0023](0023-user-return-console.patch) fixes a separate panic
from logging with interrupts masked. A backboardd workqueue thread saw syscall 372
(`thread_selfid`) return −1, consistent with an untrapped SVC or the wrong task map.
The cause remains unproven.

## Regression evidence

The [2026-11-11 comparisons](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/kernel/patches/oneios-hosted/0025-README.md) used QEMU Cortex-A710, eight vCPUs, `kernel.kc`,
`oneios-data-wait=3000` and the same Data store. Moving fixups removed the corruption
reports. Clock-based waits alone still lost a task. After serialized creation, 14.5 min
past early boot yielded 129 processes and 137 shared-region unnests without those
failures or audit reports. With 0023 and 0024, a 7 min sample reached 139 PIDs and
168 unnests. The earlier concurrent-load 10 s clone and thread-exit timeout remains
unexplained. These runs did not test hardware seccomp or instruction-cache reuse.
