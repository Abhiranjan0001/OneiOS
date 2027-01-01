# Native guest memory policy model

<a id="native-guest-memory-policy"></a>

This [standalone crate](src/lib.rs) models a cgroup v2 policy. It neither writes
cgroup files nor signals processes. The [active iKernel supervisor](../../xnuhost/src/ikernel_host/options.rs)
reports `memory.max=none lock=off`. Its normal Linux mappings have no preallocated
guest pool. See [current memory accounting](../../../docs/architecture.md#native-memory-and-cpu-accounting).

## Plan and validate a child

1. Supply fresh `MemAvailable`, memory and swap controller support, and every
   non-root ancestor's current charge, high limit and maximum.
2. Take the smaller of host availability after the recovery reserve and the
   remaining capacity under each finite ancestor limit. Subtract future host
   overhead, then round down to pages. Accept an exact aligned limit only if
   it fits, meets the minimum and exceeds the reclaim margin.
3. Before guest allocation, validate an exclusive empty child. Require
   `memory.min=0`, `memory.high=max`, the planned `memory.max`,
   `memory.swap.max=0`, zero memory and swap charges and `populated 0`.
   The lower reclaim threshold is advisory.

## Interpret pressure

Any swap charge, loss of the recovery reserve or reaching the maximum requests
orderly return. Above the reclaim threshold, choose at most one unprotected guest
app, suspended before background, then by descending private bytes. Skip PID 1
and below, unknown start times and zero private charges. Recheck PID, birth time
and membership before acting. Resample pressure before choosing again. If none
qualifies, return `NoEligibleVictim`. Never substitute protected or host tasks.

Run `cargo test --locked --offline` here for the model. A live integration would
also need checks for accounting, zero swap, CPU affinity and normal and failed return.
