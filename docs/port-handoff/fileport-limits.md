# Fileport tests under Linux descriptor limits

The [fileport keeper](../../runtime/ikernel/src/bsd_misc.rs) places its client socket at descriptor ≥2,000.
Its private table needs 4,096 file descriptions plus three standard
streams and a socket.

| Limit | Failure reproduced with eight threads |
|---|---|
| 1,024 soft or less | `F_DUPFD_CLOEXEC` returns EINVAL at production startup. |
| 4,096 hard | `SCM_RIGHTS` runs out of space before the table fills. A failed test can leave the keeper full. |
| 16 hard | Concurrent output pipes can exhaust the parent's descriptors. |

[PR #315](https://github.com/akshaynexus/OneiOS/pull/315) isolates startup and two live tests in serial children. Require
both exit success and a final completion marker. The [launcher](../../runtime/ikernel/test-host.sh) passes
inherited limits unchanged. Only live children raise their own soft limit
as needed to the smaller of 4,100 and the hard limit.

With fewer than 4,100 descriptors the fixture reserves four, fills the rest
and falls back to the highest descriptor if 2,000 is unavailable. It needs
at least 16. It still tests transfers, exhaustion, rejection, slot reuse,
stale replies and fork lifetime. Android placement stays unchanged.

## Reproduction on Linux

Run from `runtime/ikernel`. Each `prlimit` applies to a single command.

```sh
cargo test --locked --offline fileport -- --test-threads=8
prlimit --nofile=1024: -- cargo test --locked --offline fileport -- --test-threads=8
prlimit --nofile=1024:1024 -- cargo test --locked --offline fileport -- --test-threads=8
prlimit --nofile=4096:4096 -- cargo test --locked --offline fileport -- --test-threads=8
```

All eight fileport tests passed at 15 soft/hard combinations, including
20 repeat runs at a hard limit of 16 and both sides of the 4,100 boundary.
The launcher passed the full eight-thread suite at 1,024 soft and at hard
limits of 1,024, 4,096 and 8,192. Android arm64 compilation and formatting
passed. For device failures check for `fileport keeper unavailable` and see the
[Boot 41 ownership notes](boot41-ports.md). A constrained developer shell
does not establish a descriptor failure on the phone.
