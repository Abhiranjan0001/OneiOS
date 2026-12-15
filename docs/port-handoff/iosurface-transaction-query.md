# Native IOSurface transaction queries

On the S24 Ultra (24B156), the motion-p and motion-q guest logs contained
68,101 and 65,121 instances of `IOSurfaceQueryTransactionList got non-success
return from kernel` respectively. BackBoard recorded repeated fault backtraces
even at rest. QuartzCore's shared-event lookup calls this query while preparing
surfaces for rendering.

The 24B156 client calls IOSurfaceRoot selector 58 with five input scalars
and three output scalars. iKernel validates the request, including the guest
range for the array of 24-byte records, and checks the caller has the surface
mapped. The transaction append and prune traps remain unsupported, so there
are no entries to enumerate. The query returns three zeros without accessing
the array or signalling any event. Adding transaction producers will require
implementing enumeration together with them.

`cargo test --locked --manifest-path runtime/ikernel/Cargo.toml -- --test-threads=1`
passed 374 unit tests and six root checks, with five ignored. This includes
malformed requests and a query before and after removing a local mapping.
The fix has not been booted. Stage the rebuilt `bin/ikernel`, repeat the
rapid app and Control Center benchmarks, and compare the fault count in the
native guest log alongside SwapEnd and KMS intervals. No speedup has been
measured for this change.
