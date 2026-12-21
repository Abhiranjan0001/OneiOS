# Porting kernel/ to Rust

`runtime/ikernel` started as a Rust port of iDroid's `kernel/` (tiann/iDroid `2340844`, GPL-3.0-or-later).
The [reference checkout](../../docs/references.md#native-runtime-reference-pin) is
`external/ikernel-oneios/kernel`. See the [backport review](../../docs/port-handoff/idroid-c5efe1f5.md)
for changes already integrated and remaining differences.

## IPC checks

The POSIX named semaphore counter counts permits. After incrementing it, wake futex
waiters without another increment ([iDroid #478](https://github.com/tiann/iDroid/pull/478)).
Work-interval and audit-session handles own no permanent kernel reference. Their
ports retire with the last send right ([iDroid #1748](https://github.com/tiann/iDroid/pull/1748)).
The [signed IPC check](tests/ipccheck.c) exercises both paths in the installed Rust runtime
through `oneios-tool phone ikernel ipccheck` with the V54 root stopped.

The [backport suite](tests/backportcheck.c) checks the wait and signal rights
together, exercises an aligned VM mapping and task headroom, sends a loopback
UDP batch and cycles 6,000 queues after using an alias. The command
`oneios-tool phone ikernel backportcheck` also runs iDroid's `workgroup`,
`once`, `kqclear` and `exitquiet`. See [the second pass](../../docs/port-handoff/idroid-next.md)
for the exact upstream changes and the phone results.

## Native media I/O

The [file worker](src/bsd_aio.rs) implements the positional regular-file subset used by
MediaToolbox with `SIGEV_NONE`. A running operation owns its buffer until completion.
Close, descriptor replacement and exec drain outstanding work. Forked children start
with an empty queue. Mach receive notifications carry the registration generation
through the IPC watcher so stale callbacks cannot activate a recycled knote.
See [playback validation](../../docs/port-handoff/boot45-playback.md).

## GNSS at fork

OneiOS adapts [iDroid #4162](https://github.com/tiann/iDroid/pull/4162) to the
[guest GNSS transport](../../docs/port-handoff/idroid-gnss-fork.md). Guest fork
and spawn take the socket, descriptor and fix locks across the host fork. The
child keeps its inherited descriptors and starts with an empty fix and status cache.

## Conventions

- One Rust module per C++ file pair: `kernel/foo.cpp` + `kernel/foo.h` -> `src/foo.rs`. C++ namespaces
  (`idroid::foo`) are the module; names are kept (snake_case functions, `kConstant`, `g_global`), so the lints for
  case are off crate-wide.
- Log text is byte for byte the C++'s: `logf!`, `ilog!`, `fatal!` take the same printf format and C-typed arguments
  and format with the C library's snprintf (`src/log.rs`).
- C++ globals: an aggregate (`char buf[N]`, a struct) is `global::Global<T>` with the C++ rule for who writes it
  (start-up only, or under the lock that guards it); a scalar is an atomic with Relaxed loads and stores. A C++
  global with a dynamic initialiser that runs before main uses `.init_array`.
- The Linux arm64 ABI that the C++ takes from system headers (ucontext_t, sigcontext records, HWCAP bits, errno, and
  what the libc crate does not export on Android: `dup3`, the `_PRIVATE` futex ops, `FUTEX_WAITERS`,
  `FUTEX_TID_MASK`, `SCHED_OTHER`) is in `src/sys.rs`. Use `crate::sys::X` there, not `libc::X`.
- `unsafe` is fine where the C++ does raw memory, system calls or shared memory; each block says why it holds.
- A function is ported in full or is `todo_port!("file.cpp: name", args...)` and listed in its part's handoff note.
  No stubs that pretend to work.
- `src/entry.S` adapts `kernel/entry.S` with [RCpc2 guest memory helpers](../../docs/port-handoff/idroid-rcpc2.md).
  The build script assembles it with the NDK clang for Android arm64.
- `src/gen.rs` holds the trap and MIG name tables that build.rs generates from `gen/*.inc` (copies of
  `kernel/gen/*.inc`).
- `main()` (main.cpp) is built with `--features main` until every module it calls is ported.

## Build and test

```sh
cd runtime/ikernel
cargo fmt --all --check
cargo check --target aarch64-linux-android            # the groups' base
cargo check --target aarch64-linux-android --features main
cargo test                                            # host unit tests (x86_64)
cargo build --release --target aarch64-linux-android --features main   # the static ikernel binary
```

The linker is `runtime/ndk-cc` (the NDK's aarch64-linux-android30-clang), linked static (`.cargo/config.toml`).
