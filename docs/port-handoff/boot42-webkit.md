# WebKit shared-memory ownership

On S24 Ultra native 24B156, [Boot 42](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/boot42-webkit.md#evidence-and-scope)
recorded 376 `VirtualMemory` invalid arguments (4) during Safari playback
after AirPlay activation, 299 from `SharedMemoryHandle::takeOwnershipOfMemory`
and 77 from `setOwnershipOfMemory` in 82.675 s. Playback impact is unknown.
[PR 275](https://github.com/akshaynexus/OneiOS/pull/275) reproduced the lost purgeable flag on the host.

## Wire and accounting rules

1. WebCore requests `VM_FLAGS_ANYWHERE | VM_FLAGS_PURGABLE` (3) with
   `mach_vm_allocate`. [Native VM](../../runtime/ikernel/src/vm.rs) records
   purgeable ranges until shared, overwritten, unmapped or invalidated.
2. `createSendRight` uses `mach_make_memory_entry_64` with
   `MAP_MEM_VM_SHARE | MAP_MEM_USE_DATA_ADDR` and read or read/write
   protection (0x500041 or 0x500043). Only a full share preserves
   protection and validates the generation after copying. Partial views,
   copies, ordinary anonymous pages and lost cache provenance cannot
   authorize whole-object charges.
3. Both WebKit paths call `mach_memory_entry_ownership` with zero ledger
   flags. [MIG 4902](../../runtime/ikernel/src/mig.rs) takes one port
   descriptor and two inline integers after NDR. Verify live task or
   identity token and entitlements for cross-task transfers, network tag
   and special flags.
4. [The object lock](../../runtime/ikernel/src/memobj.rs) protects the
   guest PID, ledger tag and flags. Count the backing size once across
   views. Linux controls residency. Physical footprint counters and
   reclamation policy remain separate.

## Validation

`bash runtime/ikernel/test-host.sh ownership -- --test-threads=1` checks
wire layout, tag, charge, contents, stale tokens, closed entries, range,
copy and authorization failures. Original full runs passed 299 with
three ignored in serial and parallel, plus Android target checks.

For a device comparison run `oneios-tool build ikernel rust` and
[update only iKernel with rollback](../build/v54.md#update-a-stopped-native-v54-root).
No data migration is needed. Compare both failure counts over equal
playback intervals on the same route in fresh [guest logs](native-pull-log.md).
Verify playback and route stability independently. No phone result for
the fix was recorded.
