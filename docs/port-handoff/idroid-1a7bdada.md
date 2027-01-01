# Native compatibility through iDroid 1a7bdada

The [previous audit](idroid-40914818.md) stopped at `40914818`.
[Ten changes](https://github.com/tiann/iDroid/compare/40914818...b39c8ec7)
led to `b39c8ec7`, followed by [430 changes](https://github.com/tiann/iDroid/compare/b39c8ec7...1a7bdada05131e92e64c99215f5cbeb6381c6528).
The [build pin](../../tools/oneios-tool/crates/oneios-tool/src/build_ikernel.rs)
and `external/ikernel-oneios` gitlink select
`1a7bdada05131e92e64c99215f5cbeb6381c6528`. The shipped kernel and firmware
tool are Rust. C++ and Go builds provide comparisons only.

The [original 440-row ledger](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/idroid-1a7bdada.md) records every disposition and test.
Of these, 96 changes affected the Android app, 73 covered separate upstream
tools, tests or documentation and nine targeted other systems. The sections
below group the remaining decisions by contract. The audit was host-tested.
It provides no phone performance or compatibility result.

With a full upstream history, reproduce the ordered list from the repository root.

```sh
git -C external/ikernel-oneios log --reverse --format='%H %s' 40914818..1a7bdada
```

## Checked guest memory

- Android guest threads use fault recovery for in-place copies so lazy faults
  and copy-on-write still work. Host and helper threads use checked `process_vm`
  transfers. The scope includes packed and unaligned records and read-only or
  missing pages. Pathname and ioctl coverage still needs separate review. [`31045707`](https://github.com/tiann/iDroid/commit/31045707b5bbbac4cd6bfc6036ea0bcdb430c9ab) [`75c0f99a`](https://github.com/tiann/iDroid/commit/75c0f99a2e7e7a90f54648feba566524780f62b9)
- BSD validates policy, work intervals, audit records, UUID, usage, coalition
  and persona data before publication. Bound diagnostic strings and zeroing.
  Undo unsent rights and failed allocations. Reject invalid buffers with
  `EFAULT`. [`15ebb8e3`](https://github.com/tiann/iDroid/commit/15ebb8e3d208e734293b82bf32c2ad78a3bf0143) [`2cafe2a0`](https://github.com/tiann/iDroid/commit/2cafe2a092015116d5b9635ce280a2e41ed9b7d4)
- File and terminal controls, disk records, resource limits, time, login,
  locks, statfs, mount counts, directory outputs, poll/select and xattrs use
  checked lengths, names and transfers. `utimes` resolves and holds the target
  before reading times. Preserve error precedence and completed writes.
  [`7ac7051f`](https://github.com/tiann/iDroid/commit/7ac7051f4e547b845747c5df20b5d98196238974) [`c1e87539`](https://github.com/tiann/iDroid/commit/c1e875398874fb16815a34588de2a02dfab3619f) [`a3be9074`](https://github.com/tiann/iDroid/commit/a3be9074b6aed9fcf53c00ad089f09cba28bb8dc) [`6bb998e1`](https://github.com/tiann/iDroid/commit/6bb998e1cab7691c7011a0a2d848e024bf12f6ea) [`ccb0c4fc`](https://github.com/tiann/iDroid/commit/ccb0c4fc7e46e428dee8b5359eee77e0713301a9)
- Snapshot iovecs before reads, retries and logging. Check scalar and positioned
  ranges, including `preadv` after a copy-on-write fault. Validate directory,
  stat and packed thread copyout. [`8e5cc2a0`](https://github.com/tiann/iDroid/commit/8e5cc2a01c7af8fd110f58e7c1e9d844b8aa299c) [`a8c89589`](https://github.com/tiann/iDroid/commit/a8c8958906893cc89b748ceaa7aeb9b1ff1be28a)
- Spawn and exec check paths, actions, policies, attributes, descriptors,
  arguments and environment. Check pid and `wait4` outputs. System controls
  bound MIBs and names, then copy results through guest mappings. [`18051fb6`](https://github.com/tiann/iDroid/commit/18051fb65f921b4007df66a5db586e864143fb6a) [`43942f8d`](https://github.com/tiann/iDroid/commit/43942f8d93fa62dbd8a3aaab46b198d0d56f8837)
- IOKit checks method headers and OOL inputs before dispatch and uses fault-aware
  outputs for GPU, HID, surfaces, radio and bridge calls. Readers bound scalar,
  fixed and padded fields. Binary and XML nesting stop at 64, with stricter
  attachment budgets. XML checks closing tags, quotes and integer overflow.
  Validate seed output before fencing or mutation and on lock/unlock return.
  [`9b349bda`](https://github.com/tiann/iDroid/commit/9b349bda03f7e00667f14e44c0d64ac7cef06f64) [`b0d19e64`](https://github.com/tiann/iDroid/commit/b0d19e6428d0f9265f4ed9a37cba19979c472104) [`8559bdfa`](https://github.com/tiann/iDroid/commit/8559bdfa85f3de726963291190eac82dd9ea82eb) [`1d2408e7`](https://github.com/tiann/iDroid/commit/1d2408e78c4d51c6bdc3017d688d29eadff90bae) [`5d110f23`](https://github.com/tiann/iDroid/commit/5d110f238783872bc8eea8838ca948073c69cf09)
- Signal actions snapshot inputs before reporting prior state. Validate
  masks, alternate stacks, contexts, frames, emulated instructions and frame
  walks. Bad asynchronous frame delivery ends with `SIGILL`. Unblock the raised
  signal for waiters and preserve interrupted `errno` (`8e1b7972`, `ef4cba5c`).
  [`d4d3d381`](https://github.com/tiann/iDroid/commit/d4d3d38145ccb71c5e5a606fb6ed26be49532067) [`f7785a69`](https://github.com/tiann/iDroid/commit/f7785a69217b78c077bb2c25fa3784d723bd0b5a) [`1aa1b977`](https://github.com/tiann/iDroid/commit/1aa1b977323215c6bdf7b37bf7c724c0ecf86398) [`ff1297e8`](https://github.com/tiann/iDroid/commit/ff1297e85a5a9c53d576eadfe5d032b684e2ddc4)

## Mach, events and synchronization

- Trap and IPC checks cover VM results, port attributes, descriptors, names,
  options, vectors, voucher recipes and bounded inline snapshots. Roll back
  allocations and retain per-trap errors. Validate task, request length and
  ranges for `mach_vm_read` and both overwrite variants. [`177376fc`](https://github.com/tiann/iDroid/commit/177376fc075461f54c18c4285d01cd8a587428c9) [`adebb218`](https://github.com/tiann/iDroid/commit/adebb2180ce3d8b6c9f8bb8d4ed6547393972010) [`edd36d8e`](https://github.com/tiann/iDroid/commit/edd36d8e21d8e5425ec16c7b4cc8aab736bb84b5) [`ec254a82`](https://github.com/tiann/iDroid/commit/ec254a82477d94c6c19b953700a65348d02b600f)
- `host_info` checks input and capacity. `HOST_PRIORITY_INFO` follows XNU field
  order. A live thread without debug registers returns 130 zero words plus
  the count. Both entry points share `ipc::io_main_port`. [`faef76b6`](https://github.com/tiann/iDroid/commit/faef76b6bc9f1302150844f26be862376bf6e867) [`01c39b3a`](https://github.com/tiann/iDroid/commit/01c39b3aa05c85de48ce9b0f96276e6c2421863e) [`aa1e34e4`](https://github.com/tiann/iDroid/commit/aa1e34e45305cacdc1d04a7bea1ffadc330b4c93) [`02f6a9c8`](https://github.com/tiann/iDroid/commit/02f6a9c8c80a15c0750a62a6fd025672f7b80bf4)
- Six-bit port generations and delayed FIFO recycling prevent stale saved,
  OOL, timer or message rights from addressing new objects. `mod_refs` enforces
  kind, counts, singleton deltas, saturation and expired send-once handling.
  Deallocating one set preserves readiness in other sets. [`d84b40eb`](https://github.com/tiann/iDroid/commit/d84b40eb842bed0660bca748400364f04e3cb03b) [`1d95dece`](https://github.com/tiann/iDroid/commit/1d95deceddbd70075b54ef9e5949c9633a6db750) [`473c76eb`](https://github.com/tiann/iDroid/commit/473c76eb3caaa2c4e246e417fdc6b570bb2e9b62)
- Reject receive-right cycles for inline, guarded and OOL moves. Drain without
  recursion, tested to 2,048 rights. Release destination holds under lock.
  Drop the IPC hold before `MACH_RCV_LARGE` copyout. Recheck once with acquire
  ordering before the futex compare. A timed spin conflicts with thermal and
  no-polling requirements. [`74a6a6e8`](https://github.com/tiann/iDroid/commit/74a6a6e894199a97af0b734190eef19118afd55c) [`fea328ba`](https://github.com/tiann/iDroid/commit/fea328ba1e0ce29c31a3c06978c3b2102b18681a) [`f4d5b797`](https://github.com/tiann/iDroid/commit/f4d5b79755e6878b20c3ee58b19229f583991274)
- Retain COPY_SEND and MOVE_SEND vouchers through delivery, discard or
  rollback. Serialize peer and self adoption with resume, release on exec,
  death or worker reuse. Persona lookup intersects name, ID and type, reports
  full counts or `ESRCH`. GET and INFO use the adopted persona, PIDINFO the
  process. [`ee2d488b`](https://github.com/tiann/iDroid/commit/ee2d488b6a27ff6a79f3c9e020d213ca6d696ba5) [`4757d06e`](https://github.com/tiann/iDroid/commit/4757d06ea538d9f2e3ac541f6b9130d6340f5bc0)
- Kevent validates each record and retains applied changes. Update ordinary
  `udata` on touch without losing specific keys, and deliver EVFILT_USER data.
  Bound Mach stack transfers by actual trailer, alignment and remaining space.
  Pin dynamic queue slots across unlocks, advance `data_out` and saturate
  deadlines. [`864bf7c9`](https://github.com/tiann/iDroid/commit/864bf7c9a878da091437f8c1802871143ea15a89) [`ba0340b2`](https://github.com/tiann/iDroid/commit/ba0340b28173f221810d37ff50ab33ae35cde776) [`74c55c41`](https://github.com/tiann/iDroid/commit/74c55c417f95568dc5d7b11033d8c28995629fe6) [`66d43c1e`](https://github.com/tiann/iDroid/commit/66d43c1e0777a88330acb233dc75669070c54b92)
- Keep disabled EPOLLONESHOT registrations. Publish readiness to poll, select,
  nested queues and passed aliases, clear on replacement and exec, and skip
  unwatched eventfd writes. [`9168d2db`](https://github.com/tiann/iDroid/commit/9168d2dba096455cf86048fdc39accf8cbb8eb2b)
- Check packed pthread slots before allocating rights and on worker reuse.
  Publish stack hints and first-fit mutex policy at libpthread offsets.
  Validate psynch condition records for waits, broadcasts and directed wakes.
  Pair lock owner TIDs with boot ticks without changing the futex low word.
  [`eef8142f`](https://github.com/tiann/iDroid/commit/eef8142ff0ced25bc56be4c366ce69d7600adf43) [`c7a4f712`](https://github.com/tiann/iDroid/commit/c7a4f71247e32b919bd658d971119d9029cbc221) [`ac0a4b53`](https://github.com/tiann/iDroid/commit/ac0a4b53e7e87e31138e13472dfcd2178ec55a61) [`4e668e4f`](https://github.com/tiann/iDroid/commit/4e668e4f77e5ed50d7552ee4b616d897af561016)

## Process policy and memory pressure

- Publish initial register frames before thread ports become visible. Respect
  counted holds, termination and parked-thread state. Check MIG type, task,
  local thread key and TID after unlocked waits to avoid reused names.
  Process holds remain independent of `START_SUSPENDED`. Sensor intervals
  start at zero. [`335a9ea2`](https://github.com/tiann/iDroid/commit/335a9ea2675c769195aa6c7341343c6882268af3) [`3a6e355d`](https://github.com/tiann/iDroid/commit/3a6e355df5cfe5cadaccdbd0f004f1e6045b8799) [`56f1a940`](https://github.com/tiann/iDroid/commit/56f1a940ef62d00926e934e729774ceb859bd31e)
- Apply UID, saved UID, session and pid 1 checks to `kill`, including groups,
  signal zero and unreaped targets. Reject nonpositive termination targets
  before reading payloads. `sigwait` and nocancel consume one pending signal
  in Darwin order, restore masks, respect ignored dispositions and reap
  SIGCHLD. Final wait retries EINTR and handles ECHILD. [`e3afddd1`](https://github.com/tiann/iDroid/commit/e3afddd1615bf7583a05341bf4ecd436eec33ad8) [`89b47d95`](https://github.com/tiann/iDroid/commit/89b47d95a3eb3a03fff0d663688de00d23f3a4cf) [`18d83a17`](https://github.com/tiann/iDroid/commit/18d83a173465da74cae69fe1bcb30f6ac0417539) [`76186ffe`](https://github.com/tiann/iDroid/commit/76186ffec7a2baa3e0abd2f08768d75948965d8b)
- [Dirty control](../../runtime/ikernel/src/proc/memory.rs) checks credentials
  and separate marks with ten seconds of grace. `memorystatus_control` handles
  commands 2, 14–17 and 100 with group prevalidation, cookies, spawn flags
  and elevated/dirty transitions. Preserve role fallback, idle ordering and
  command 28. [`589b436b`](https://github.com/tiann/iDroid/commit/589b436b47b839833870befc2e61c07fa30723c9) [`97674881`](https://github.com/tiann/iDroid/commit/97674881f95402bac734bebc1b65a537338a8af9)
- After 90 seconds and above 80 processes, reap at most two eligible services
  per tick with 120/240 s grace and respawn protection. Exclude protected or
  interactive paths and PhotosPosterProvider. Managed extensions require
  explicit demotion, suspension and both clocks rechecked. [`1110f8ee`](https://github.com/tiann/iDroid/commit/1110f8eedd1e6f8467307d5e83c5b98b45e8f180) [`ae40c0d2`](https://github.com/tiann/iDroid/commit/ae40c0d2f289beddf2ab00d1defe9ff28dac7758) [`fd705aaf`](https://github.com/tiann/iDroid/commit/fd705aaf29e74025b157222aa5931fcb92e9726f)
- [App retention](../../runtime/ikernel/src/proc/retention.rs) separates helper
  and user LRUs. Under high pressure keep one warm user app for 15 s. Under
  moderate pressure keep 2–6 by RAM for 45 s. Limit deliveries to four per
  tick, recheck host pid, hold and path, and preserve recovery reserve and
  restart cooldown. Activity-driven swap, prewarming and hidden-app policies
  do not apply. [`1a7bdada`](https://github.com/tiann/iDroid/commit/1a7bdada05131e92e64c99215f5cbeb6381c6528) [`bae33387`](https://github.com/tiann/iDroid/commit/bae33387c8c511b2ab7e2840b7002836860e1f39) [`6cfbe6cf`](https://github.com/tiann/iDroid/commit/6cfbe6cfc350f5ca3ff09fd9d5c94f66c0f64009) [`c6a93c47`](https://github.com/tiann/iDroid/commit/c6a93c4718570c0aec3778fa9a977a001a4f68a5)
- Keep the local sharded arena and reclaim latency changes (`47f08e7c`,
  `874e348e`), background collection (`5de5092d`), atomic limits and
  fork-safe counters. Check executable mapping residency in batches to avoid
  touching WebKit’s sparse 512 MB JIT reservation. Use `MADV_REMOVE` only for
  aligned writable shared anonymous `/dev/zero` ranges on this path. Keep the
  checked fallback for GPU memfds. [`472cd775`](https://github.com/tiann/iDroid/commit/472cd775bf849cc5f49dfae3045cd748b19597ae) [`c966312e`](https://github.com/tiann/iDroid/commit/c966312e2f69bf08c2ca7141091f815d7ee98d42) [`a576161a`](https://github.com/tiann/iDroid/commit/a576161a8c1024bd212e6c9b6f68b80eec85440c) [`fd9f9dbf`](https://github.com/tiann/iDroid/commit/fd9f9dbf51d887d3be9e7de7e0ab441d28b3e8d9)
- Reject overlapping copy-on-write guards under `LocalGuard` to preserve the
  first writer’s permissions. Mac heap-tagged maps check aligned capacity
  before searching higher. [System V shared memory](../../runtime/ikernel/PORTING.md#system-v-shared-memory)
  uses boot-private 16 KiB mappings with credentials, generation IDs,
  `IPC_RMID`, fork inheritance and lifecycle cleanup. [`1965163a`](https://github.com/tiann/iDroid/commit/1965163aac796737ebc4f81741ab7f18a5cc806c) [`054afde9`](https://github.com/tiann/iDroid/commit/054afde91615753ba7c8260fc86a88b186ffac73) [`7bc3e7b9`](https://github.com/tiann/iDroid/commit/7bc3e7b9bc1fd8ce9b28c484f8f2e1823fe31314)

## Scheduling and startup

- Map advertised QoS, fixed priority and precedence to nice values. Helpers
  inherit the process tier within the nice limit. Creation failure yields
  `ENOMEM` before mutation. Retry only missing helpers and reset at fork.
  Rotate guest CPU register values within one cluster, including reused
  blocks. Keep all permitted cores available, including Exynos 990. [`c5aab979`](https://github.com/tiann/iDroid/commit/c5aab9794391b926066063b98bbccbe780334699) [`e11bd3cd`](https://github.com/tiann/iDroid/commit/e11bd3cd19ebd761cf6de487fe5084e5eae30b71) [`beaa7d3e`](https://github.com/tiann/iDroid/commit/beaa7d3ecbb01fb7502a8f53af45ba1b828c7cfa) [`ead64fcb`](https://github.com/tiann/iDroid/commit/ead64fcba2d20a3289a519108d413d64e750e6e3) [`d3712182`](https://github.com/tiann/iDroid/commit/d37121824d18a1b57fde56c80975c00b564b2f5e) [`a004b2b5`](https://github.com/tiann/iDroid/commit/a004b2b59a6ea90100e75a72e41c67cd8b301a43)
- [Cold launch](https://github.com/akshaynexus/OneiOS/commit/ad933598) shares
  path invalidation across fork and uses checked acquire loads, striped ulock
  counts and a final recheck. Cache by inode, offset, size and nanosecond
  mtime/ctime with relocation per exec. Only resolved sealed Mac paths qualify.
  Bound readahead for direct dependencies and private read-only maps after the
  last launch hold. Cancel before fork/exec and retain FREE/ZERO semantics.
  [`1054a7f2`](https://github.com/tiann/iDroid/commit/1054a7f279561da848945908e1e1187bc6198443) [`7a8085ed`](https://github.com/tiann/iDroid/commit/7a8085edf07774b6998623d8d799a5ce1d14d26b)
- [Placement](../../runtime/ikernel/src/home_cores.rs) may narrow the foreground
  main thread within its allowed mask for 1,500 ms. Restore on clone, fork or
  exec and honor program policy. `FRAME_THREAD` kind 2 requests a peer-checked
  hint with cooldown and bounded floor. Keep HomeCores, FrameHint and realtime
  guards. The upstream fixed P-core hotplug policy does not apply. [`c6ad1462`](https://github.com/tiann/iDroid/commit/c6ad1462ad44fab0687663646994bc46813ef591) [`35c6edf2`](https://github.com/tiann/iDroid/commit/35c6edf2a7863354376e4e96c50a5ea71833a752)
- Use host HWCAP for AdvSIMD, FP, crypto, CRC32 and RDM aliases. Retain
  compatibility answers for emulated instructions, including the four ARM64
  SHA-512 instructions before SIMD gates. Commpage supplies `kern.boottime`.
  `kern.clockrate` returns a 20-byte read-only `S,clockinfo` record. [`85db5977`](https://github.com/tiann/iDroid/commit/85db5977bce397a7862a7cf7c60ef92bb1f538ad) [`f66c7ca1`](https://github.com/tiann/iDroid/commit/f66c7ca158f5dbf7b48cb5ceb150f8e918365787) [`e3771258`](https://github.com/tiann/iDroid/commit/e377125898b73e400a3866a00162ae05d784bfb7) [`6a826278`](https://github.com/tiann/iDroid/commit/6a826278e12806c8cbfd9b38d6e527367f62fcfd)
- Validate decimal proc fields, dirent length, header and terminating NUL in
  FD counts, lists and thread dumps without signal-path allocation. Saturate
  tick and page conversions, exclude PROT_NONE reservations, preserve read-error
  fallback and NUL-terminate truncated BSD names. [`37cd7da2`](https://github.com/tiann/iDroid/commit/37cd7da265a6bf650ddfa02e9b388d5c09738d6d) [`bde5b0ab`](https://github.com/tiann/iDroid/commit/bde5b0ab27696a588552fab07df2daa4c956cb0f) [`4b08c96c`](https://github.com/tiann/iDroid/commit/4b08c96c059a08f22e86a83584f04beddf243653) [`29651b0a`](https://github.com/tiann/iDroid/commit/29651b0a8092344bf9ae70eb8a703476eb5de704) [`13b16d87`](https://github.com/tiann/iDroid/commit/13b16d87a2f8e17592aa8e2dc527e22e7f1f03b0)

## Files, permissions and installation

- Preserve `AT_FDONLY` precedence over path lookup. Honor
  `AT_SYMLINK_NOFOLLOW_ANY` on metadata, access, mode, owner, unlink and both
  link operands. Short-circuit intermediate ENOENT without masking ENOTDIR
  or traversal errors. Limit WebKitCache, NetworkCache and unlink aliases to
  exact guest-root directories. [`d29a80ff`](https://github.com/tiann/iDroid/commit/d29a80ffe45b9d66a126f134a0232d17c8bc9333) [`8e97d713`](https://github.com/tiann/iDroid/commit/8e97d71355d32e50de04f9ea176901c079e1ba39) [`1d7fd6c2`](https://github.com/tiann/iDroid/commit/1d7fd6c230c1bba8dfb9b275f560f6bf86e02e45) [`483e8696`](https://github.com/tiann/iDroid/commit/483e8696147fe28c0cb50d61996c7f4879140520)
- `F_PREALLOCATE` reserves rounded blocks without growing the file and reports
  actual bytes. Honor `F_SINGLE_WRITER`, `fdatasync` and both `msync` variants
  with Darwin flags and hole checks. `FIODTYPE` distinguishes terminals, disks,
  random devices and sockets. `mkfifoat` shares mkfifo checks. [`55afdb66`](https://github.com/tiann/iDroid/commit/55afdb6649fb6ed8ceca7689b21bd9554ba2498c) [`42b69433`](https://github.com/tiann/iDroid/commit/42b69433a57a0edcaf9899915af5312eaae5605c) [`cbac31ba`](https://github.com/tiann/iDroid/commit/cbac31ba7cafc57920c7cdeab98f05b2751d6398) [`c7e0016e`](https://github.com/tiann/iDroid/commit/c7e0016eaf653f8c8bde6eced4d305c0e6fc7cb3)
- Restrict no-replace copy fallback to staged sibling `.tmp` and exact UUID names.
  Complete partial clone writes and retry EINTR. Preserve owner, mode, flags,
  xattrs and guest birth time. Sockets, FIFOs and symlinks inherit parent guest
  ownership. Bound `kauth_filesec` xattrs and distinguish removal from empty
  ACLs through `mkdir_extended` and recursive `CLONE_ACL`. [`5766c3e4`](https://github.com/tiann/iDroid/commit/5766c3e43f4dc096576c26f5e95832531be5fba0) [`6165f3b7`](https://github.com/tiann/iDroid/commit/6165f3b708b420836b3cf4be4f8835cecc15aa6b) [`b28c0e05`](https://github.com/tiann/iDroid/commit/b28c0e05b3bf5ec5b2e72cd4689b27abf3d98483) [`c0d2b8c5`](https://github.com/tiann/iDroid/commit/c0d2b8c5ffaa5227538a4f3304ac612989d20ffe)
- `sendfile` holds duplicated descriptions, rechecks identity and uses
  positioned reads with interruptible sends. Snapshot header/trailer vectors
  and account for partial progress, timeouts and backpressure. [`d270df72`](https://github.com/tiann/iDroid/commit/d270df72a8193dc0e4870c3aade245bf741cd0a3) [`14e1a168`](https://github.com/tiann/iDroid/commit/14e1a1682b4bcf733836978d9edf2d8abc6424d5)
- Existence tests obey read restrictions and extensions. A HOME hint differs
  from an explicit container. Require equivalent confirmed inheritance or
  a consumed token. Exempt daemons, bundle and group lookups cannot claim a
  home. Keep the same policy for bootstrap tools. [`d1cd006e`](https://github.com/tiann/iDroid/commit/d1cd006e0abbdf69c8e2800959c450bfa4d9fe4c) [`523b6bf5`](https://github.com/tiann/iDroid/commit/523b6bf5e625e8d46bfd74808704f8a902b503ac) [`5eb8ece1`](https://github.com/tiann/iDroid/commit/5eb8ece131552c22e1a3f24f9c8a1984b886e6d5) [`8a25a7e8`](https://github.com/tiann/iDroid/commit/8a25a7e824ad87212aa1317ad91826bb9ee85423)
- Check archive and fat offsets against file length, including 64-bit offsets.
  Retry short or interrupted reads. Reject truncated cache/dyld paths and
  oversize restore entries. Build complete detach paths. Validate SuperBlob
  and IM4P enclosing ranges, field and allocation lengths while allowing
  trailing padding. [`7c6f3941`](https://github.com/tiann/iDroid/commit/7c6f39412ba0000da08386e7b51fe22677b6ee9b) [`f3e1a86a`](https://github.com/tiann/iDroid/commit/f3e1a86ae4353e533b0ea16dda875a169c971490) [`06aa55bd`](https://github.com/tiann/iDroid/commit/06aa55bd25e89e2a10a9ef61dd5bdad4f117de74) [`b6370418`](https://github.com/tiann/iDroid/commit/b6370418668fea5bb6f9cbb301305dc519b2190b)
- Rust [firmware preparation](fwprep.md) rejects trailing arguments before
  mutation. Resolve cryptex and Mac parent chains, avoid redirected cache
  writes, compare clone directory identity and reject empty destinations or
  failed removals. Check NXSB before reuse and after format. Preserve a damaged
  disk under a unique unformatted name. [`05e24fe6`](https://github.com/tiann/iDroid/commit/05e24fe690d372f168ddd8d304246b8a32517c98) [`c58b0691`](https://github.com/tiann/iDroid/commit/c58b06910957a78fa304aa931cbb6298d05aaee7) [`ebd5b22c`](https://github.com/tiann/iDroid/commit/ebd5b22cfdcb54b66bf150ace96b732b46d56c59) [`abb77c3e`](https://github.com/tiann/iDroid/commit/abb77c3e571877781ec81e4674d25fa0a0e8adad)
- Bound APFS recursion, sibling names and resource-fork chunks up front.
  Retain visited directories across branches while allowing file hard links.
  Reject symlink or shared outputs and invalid zlib streams. Preserve damaged
  nonempty all-zero mobile container databases and backups unless WAL or
  journal recovery is available. [`8d574198`](https://github.com/tiann/iDroid/commit/8d574198321abf51f08b9ffcf7671e52b308b16c) [`c29005be`](https://github.com/tiann/iDroid/commit/c29005bec2a22b3a9821c1ce4c29be1f58169c94) [`5bfd59ad`](https://github.com/tiann/iDroid/commit/5bfd59ad97e1bb7a5c576a588e74b80ee1d581c5) [`11c13157`](https://github.com/tiann/iDroid/commit/11c13157a63f279d70c122c8a20c57f168d7fdf6)
- Merge preferences through held no-follow descriptors, retaining mode and
  xattrs. Respect umask and atomically record completed locale groups for
  retries. Remove stale Wi-Fi service references in every network set
  ([e282ef6b](https://github.com/akshaynexus/OneiOS/commit/e282ef6b)). [`ab5650ff`](https://github.com/tiann/iDroid/commit/ab5650ff9c8ca9789f08dba1dfea6ed751f8e015) [`b19d6452`](https://github.com/tiann/iDroid/commit/b19d64522105c367d62b1999d221f7ba9da04852) [`ccd79e43`](https://github.com/tiann/iDroid/commit/ccd79e434c43a9056b8d097ca1eae6444a806856)

## Guest profiles

- `--device-model` changes mobile labels and display caches. Keep firmware,
  profile choice, provisioning and security tied to the installed machine.
  Preserve explicit identifiers even if all-zero. [`e1db8de7`](https://github.com/tiann/iDroid/commit/e1db8de78221ece460872b096d9258ac4ef048b4) [`15afbcf1`](https://github.com/tiann/iDroid/commit/15afbcf10f801f813cffb361013356af4973859a)
- Retain profile geometry (`ffd43a87`), including S24 Ultra defaults.
  Validate even-point immersive heights at 2× and 3× up to rounded 22.5:9.
  Unknown-screen launch-storyboard support targets only the exact
  iPhone14,7 24B156 cache. The signed split status bar applies to conventional
  2× notches, respecting explicit libraries and boot guard order. [`c0c224d0`](https://github.com/tiann/iDroid/commit/c0c224d027ee2bc8d3e222ae5f6097ccf7bebd23) [`fe06c176`](https://github.com/tiann/iDroid/commit/fe06c1764c1b51ae1df01605e3c23f171f667c8f) [`c43d7de1`](https://github.com/tiann/iDroid/commit/c43d7de13299fa96a1492d6dfc80795923ced7ab) [`6e6ef800`](https://github.com/tiann/iDroid/commit/6e6ef800caad414a325885c4311c38f33a0f0548)
- Require all three D27 poster sites and both cleanup slots. Keep ambient
  repairs gated by matching repeated crashes and recognized configurations.
  A missing role alone grants no repair permission. Explicit preference sync
  clears only the old boolean true plain-clock override. [`26814b34`](https://github.com/tiann/iDroid/commit/26814b34b0e97f30c7c76fcdd2cc3c026a445237) [`ab02e0af`](https://github.com/tiann/iDroid/commit/ab02e0afe2da556244ead1fbf036061804ba520b) [`5bbdb9b3`](https://github.com/tiann/iDroid/commit/5bbdb9b30f4741c1fd04c174108bfb1afb18f8ad)
- Seed `SBDisableHomeButtonDoublePress` in the iOS user domain on preparation
  or job refresh. Preserve explicit choices and damaged or linked files.
  Home release reuses the bounded HomeCores hint. [`c6c6a1ee`](https://github.com/tiann/iDroid/commit/c6c6a1eec2c2b82949720181be737e8c40720746)
- Keep SiriTTS on demand, `imagent` profile-gated and native Find My separate
  from hosted `fmflocatord` policy. Launch policy v33 restores missing FitCore
  without its push listener, preserving disables, local definitions, Watch
  exclusions and session rules. Photos subject masks lack the paired Vision
  backend. [`57f7ad42`](https://github.com/tiann/iDroid/commit/57f7ad425104df9b030c5ebe7ef345df6778441b) [`4ea48d7c`](https://github.com/tiann/iDroid/commit/4ea48d7cc0556aebcbf31cf91ceef47d54b73533) [`edd386c3`](https://github.com/tiann/iDroid/commit/edd386c3405703e831058254b095f45d197e5b71) [`f57bb611`](https://github.com/tiann/iDroid/commit/f57bb6110350c07735513c001daaf47da904ff1a) [`56747c2f`](https://github.com/tiann/iDroid/commit/56747c2f8ad3f122342fdda232152acb0d0920ea)
- On Mac, migrate mac-2 through mac-4 identifiers to mac-5 synthesized disks.
  mac-7 preserves installed IDs, removes the unmounted generated snapshot
  and groups System with Data. IOKit selectors 9 and 44 agree. MIG 2872
  selector 8 returns NUL-terminated IOCF XML using a shared `statfs` free
  pool. Keep measured iPhone allocations distinct. [`943a307c`](https://github.com/tiann/iDroid/commit/943a307cdb751d2fd459d399ff434dcc43fe80e3) [`ec4fc133`](https://github.com/tiann/iDroid/commit/ec4fc133c9084b0d3cd1e3c65c183542098c372e) [`22b4dc66`](https://github.com/tiann/iDroid/commit/22b4dc66171d8fca3b7e7fe09f9ae2d93210b08f)
- Match registered volumes only for metadata probes. Reject empty automounts,
  expose LiveFS and the internal media icon, keep `/usr/local` writable on Data.
  Mac installer jobs use mask 0022, BOMCopier link fallback and held descriptors
  for protected Data writes. Joined roots self-parent. `VFS_CONF` and
  `VFS_MAXTYPENUM` expose active APFS and devfs types. [`215a3b8e`](https://github.com/tiann/iDroid/commit/215a3b8ea2aa43fdbcc1cb786937015cbdc199af) [`f31265f0`](https://github.com/tiann/iDroid/commit/f31265f089eefc33aa259d98216ee4584fec74b1) [`3f88e539`](https://github.com/tiann/iDroid/commit/3f88e53963132d5486ced1a9870eca32af9ca188)
- Mac directory events use bounded alias-aware queues. Handle loss and rearm
  wakes, publishing only fresh creates and successful changes. iOS readers
  stay idle. Restore `suhelperd` in both Mac job sources. Sync invalidations
  before repair and each replacement before stamping. Retry failed disabled
  LaunchAgent migrations and matching icon-cache invalidations. [`3b16fdf4`](https://github.com/tiann/iDroid/commit/3b16fdf461757a06dde5b42b8eaf9de90f466d6d) [`384c5707`](https://github.com/tiann/iDroid/commit/384c5707d549e537ef4b25a47eee17eb88742ed0) [`461353ce`](https://github.com/tiann/iDroid/commit/461353cee1acb994d8dba592c1207cf287733b7a) [`ae334fda`](https://github.com/tiann/iDroid/commit/ae334fda9ad60238b52924fb72b7aa051bc1c1b7) [`9cd9786e`](https://github.com/tiann/iDroid/commit/9cd9786e374d1889416f101d33863ca486ccc16c)
- Prepare Pictures and Trash without replacing content. Restore Mac
  `photolibraryd` and `photoanalysisd` on demand. Bound sidebar dimming to the
  matching Mac cache UUID, digest and mapping. Mac cache mac-7 backs off HFP
  retries to one minute only while `bluetoothd` is disabled. [`5cc9231a`](https://github.com/tiann/iDroid/commit/5cc9231a98d3644d022413f5ceb345b01c781dfc) [`50072525`](https://github.com/tiann/iDroid/commit/5007252552499868fc90d5bc4eae1562d2fc6b6f) [`90b596ce`](https://github.com/tiann/iDroid/commit/90b596ce225728193bf05249322a3618a3e19f49) [`a279a04e`](https://github.com/tiann/iDroid/commit/a279a04ea032ec6db2b2249a48cbb803dccd69dd)
- mac-8 advertises trackpad axes, buttons, scrolling, usage pairs, resolution
  and acceleration. Migrate custom values. IOHIDSystem shares six fixed-point
  settings across processes for the session. [`de8ad7a6`](https://github.com/tiann/iDroid/commit/de8ad7a636a95d786ebd628528beec4be27f7e5e)

## Networking, input and location

- A live `wifi_ifname` lease takes precedence for `en0` beside a cellular default.
  Gate Wi-Fi gateway, MTU and metadata on station identity. Skip restricted
  proc routes for Android app UIDs only. QMI and IRadio own SIM state. [`d0697505`](https://github.com/tiann/iDroid/commit/d0697505e385a093bab81ca65e66b484b3655553) [`e38174f2`](https://github.com/tiann/iDroid/commit/e38174f2f9987723624b4d14a5144af4dc8edbd3) [`648bf35b`](https://github.com/tiann/iDroid/commit/648bf35baa699f8a814e8c61c16670a692cc7757)
- Snapshot and bound address, message, ancillary and payload data before
  consumption. Preserve pending NECP results, bound Mac peer accounting and
  close delivered descriptors on copy failures, truncation, excess, EOF or
  bad markers. Keep CLOEXEC. Map IPv4 path MTU and IPv6 DONTFRAG. [`1b8f0a5d`](https://github.com/tiann/iDroid/commit/1b8f0a5db52a8ff836f92970c15c79860183cb56) [`2814e683`](https://github.com/tiann/iDroid/commit/2814e683aa964160a1427904637c661a8de810b2) [`5aa2945a`](https://github.com/tiann/iDroid/commit/5aa2945a5b08838d2dc482d79c0fabcf887f92f2) [`fa7f8205`](https://github.com/tiann/iDroid/commit/fa7f82058444c09745ef6bd5eb20f8fad0f3694d) [`099ae462`](https://github.com/tiann/iDroid/commit/099ae4625af623ac4d0b15996e64eb4a1a0ac405)
- Translate datagram TTL (1–255), reject conflicting IPv6 link-local zones
  and use Wi-Fi for unscoped `224.0.0.251:5353` without overriding binds or
  `utun`. DNS answers IPv4 and IPv6 localhost locally, refuses `.local` and
  returns SERVFAIL on failed lookups. [`64dd7a24`](https://github.com/tiann/iDroid/commit/64dd7a2456a329c032fac3d69e25718c822ef87d) [`085a0938`](https://github.com/tiann/iDroid/commit/085a0938049e3a3efcb53ac90430c0fada3c63d7)
- Check Apple80211 and KEV buffers before radio access or scan advancement.
  Stream supported-channel zero tails in 4 KiB chunks. Serialize filter open,
  update and close with nonblocking sends and acquire/release FD tracking.
  Clear stale association fields below AUTH or on power-off, retaining the
  result and associated zero-BSSID sentinel. Only LINK_UP emits link events.
  [`3ff985c3`](https://github.com/tiann/iDroid/commit/3ff985c395daa6bf6a81db1823fd42ed415fd537) [`ffb5af58`](https://github.com/tiann/iDroid/commit/ffb5af58c7140749648e644dac76a2145dfb266b) [`703ba772`](https://github.com/tiann/iDroid/commit/703ba77285e384cf0ea0b9a5849e9a8a5700692d)
- [Independent scan readers](../../runtime/ikernel/PORTING.md#wi-fi-scan-generations)
  and subscriber fanout handle deferred completion. [c19f8d89](https://github.com/akshaynexus/OneiOS/commit/c19f8d89)
  and [bd9907b7](https://github.com/akshaynexus/OneiOS/commit/bd9907b7) cover empty
  batches, lazy scans and element transport from [d0164e72](https://github.com/tiann/iDroid/commit/d0164e72).
  Torch joins command watchers before eventfd closure. Wi-Fi uses a control socket. [`a4f1e704`](https://github.com/tiann/iDroid/commit/a4f1e704f5fca21aa5943f4e955d20bd2b2ab424) [`b351f748`](https://github.com/tiann/iDroid/commit/b351f74842d428e433d31cd9a53c8081c4be894d)
- [CarPlay](../carplay.md) remains opt-in (`ikernel-carplay=0` by default).
  Root takeover has no paired RFCOMM peer, Android approval dialog, panel
  `Network.bindSocket` ownership, `IDWF` transport or peer-aware TCP filter.
  Factory handoff (0x5701/0x5703), panel-only discovery and AP retry do not
  apply. Existing LAN sessions close on disconnect or return. [`73ca5199`](https://github.com/tiann/iDroid/commit/73ca5199d10a713449a4871e704f56aad7c0d261) [`b0020f93`](https://github.com/tiann/iDroid/commit/b0020f9358e0116c90ffadd4305cf24b28d32db3) [`873056e7`](https://github.com/tiann/iDroid/commit/873056e741a93b7d5e8cfb4500290b27f2880731) [`2026ac02`](https://github.com/tiann/iDroid/commit/2026ac02c268550fa20c2f925158c893a9d29276) [`884c9807`](https://github.com/tiann/iDroid/commit/884c9807c1d6f8177e0ecd9797b5651c1ac6b59b)
- Preserve strict 109-byte two-finger reports and support OEM USB descriptors
  with up to five contacts, split frames, restart masks and lift before down.
  Contact count, slot, tip, range, X and Y share a Report ID. Keep the first
  count, allow unrelated vendor reports and widen range arithmetic to 64 bits.
  `CarPlayControls` handles arrays, keys, dials, hats and joysticks. Detach
  only the owned generation on process exit or image replacement. [`a01d723c`](https://github.com/tiann/iDroid/commit/a01d723cb40b1066c37919d1dd08f2816068104c) [`c1d26048`](https://github.com/tiann/iDroid/commit/c1d2604841ed805160ca39ae4d6b3b6982058707) [`1a612fa1`](https://github.com/tiann/iDroid/commit/1a612fa11b74acc505054cdfd30b2cb7638fd952)
- Native S Pen preserves Pencil behavior and reports maximum pressure to
  UIKit. Keep local AirDrop. No Android activity owns Quick Share, simulated
  mouse input or leave/return lock transitions. [`ac9fbbbc`](https://github.com/tiann/iDroid/commit/ac9fbbbc3b8ee3424662a992961755c4fc3b6f2d) [`b29f8e97`](https://github.com/tiann/iDroid/commit/b29f8e971ade037c7b9c5428c0d0d426847cca7c) [`2ae9026f`](https://github.com/tiann/iDroid/commit/2ae9026f6091ad8529795acc1c79cfc6028c7c11) [`357cbff5`](https://github.com/tiann/iDroid/commit/357cbff50dc55ef98b570237f43819cf009bf9ed)
- HCI and user-pipe rings publish completed packets once after partial errors,
  preserving bad slots for retry. Rust owns wire constants and skips unknown
  20-byte `I[A-Z0-9]{3}` panel records. Bad magic still disconnects. [`93ea84aa`](https://github.com/tiann/iDroid/commit/93ea84aa327647a2b0063879989ee9913be6bc42) [`ac9c4bb4`](https://github.com/tiann/iDroid/commit/ac9c4bb4ac59a2a5769ddc5e8cc49eb6f4101226) [`09f6fa58`](https://github.com/tiann/iDroid/commit/09f6fa583c4273313a2e7fcb91acbf53e69ddf8e)
- Active CoreGPS owners receive directed normal or emergency replies and
  per-open caches. Disconnect and HAL death retire callbacks. Only active
  non-system clients at 100 m or coarser can request balanced positioning.
  Use best accuracy for unknown, precise or emergency requests, combining
  the strongest hint and fastest interval. Mac lacks the consent owner,
  sensor-8 link and signed provider. No permission changes. [`25262908`](https://github.com/tiann/iDroid/commit/25262908c583674130025cd76a4e01ae90196975) [`d9030f39`](https://github.com/tiann/iDroid/commit/d9030f39cad757a21d834e7eb4db9091bbc542d6) [`a30e86ec`](https://github.com/tiann/iDroid/commit/a30e86ec3f3cb25f0114af39a9491a613c3eacd5)
- Validate tap, swipe, sequence timing and screenshot/photo destinations
  before connecting. Keep atomic no-clobber saves. A one-point
  `drag HOLD_MS MS X,Y` holds for 1–60,000 ms. Reselect slot zero and release
  once on completion, failure, EXIT, HUP, INT or TERM. [`68ece3bd`](https://github.com/tiann/iDroid/commit/68ece3bd9854eb40004d5ddf7d1893d16c13823e) [`04d1c10b`](https://github.com/tiann/iDroid/commit/04d1c10bb2d46ef0ff34839b018020b3a4416584)

## Camera and playback

- Keep NV12 previews and legacy sources. Video can use tiled vImage BGRA
  conversion, reusing scratch per pump and tracking `nv12.h` in the cache.
  Coalesce `SET_FPS` to the selected sensor’s limit. Preserve profile rates
  above 60 fps and reject the incompatible three-byte packet. [`272e001c`](https://github.com/tiann/iDroid/commit/272e001ce94c693403a2343b004a20e63a72e2f3) [`02df8300`](https://github.com/tiann/iDroid/commit/02df8300fbd7ef499c14a286061b0ec51086bb86)
- Restore calibrated V54 zoom before focus after format, rate or RAW fallback.
  Retry failed sends. Coalesce adjacent ramps without reordering lens or
  shutter actions. D27 mode 10 would crop twice. Reuse the extended AF/AE and
  compensation packet. An extra compact command can be mistaken for a still.
  [`5dee2c6d`](https://github.com/tiann/iDroid/commit/5dee2c6dfa839fa0e12e396896b0c293e335c960) [`b6cabbe1`](https://github.com/tiann/iDroid/commit/b6cabbe12b39be1fbffd62d78ca8da9ad2be0f66) [`ec9b4f73`](https://github.com/tiann/iDroid/commit/ec9b4f739f30db0f8a1e15e646fc819afc25eda8)
- Send per-shot flash before shutter 1 and retain video torch handoff.
  Preview feedback already owns tag 2, so reject the incompatible 20-byte
  scene record. On Reims peer death, hide only AppleCamera/iDroidCamera using
  pidfd or checked PID. Direct and NativeMetal discovery stay unchanged. [`8bf9009d`](https://github.com/tiann/iDroid/commit/8bf9009d407534a20a085a418501485276c1db89) [`826e0b9e`](https://github.com/tiann/iDroid/commit/826e0b9e88f2655e0d4db47f9d615d0787c23563)
- [Display AVC](../../runtime/ikernel/src/codec/display.rs) registers `ftvc`
  only for iPhone `/usr/libexec/airplayd` with host AVC. OCDC v1, `avc1`,
  VUI timing, parallel `420f`/`420v` packing and eager hardware open with
  software fallback work independently of CarPlay. [`9960640c`](https://github.com/tiann/iDroid/commit/9960640c657e29607eee2e5944cfde5ef39e906c)
- Mode 11 uses `u32::MAX - 2`, BT.709 limited SDR, CBR with VBR fallback,
  2.5–5.5 Mbps, 30 fps, five-second fallback IDRs and no B-frames. Bound
  MediaCodec PTS deltas to 1–250 ms while preserving guest CMTime. Check
  `avgFps`, `avgKbps` and `idr` at close. Keep HEVC and ordinary AVC distinct.
  Preserve the audio driver’s TV jack ID when adding microphone controls.
  [`0406b499`](https://github.com/tiann/iDroid/commit/0406b49952009c191b4cd9af55554838721453c5) [`51092fc8`](https://github.com/tiann/iDroid/commit/51092fc8f1c95626a2df699af31ab30718a49bb8)

## GPU ownership and replay

- Preserve crash context on repeated connection refusal. Use the [KMS link](gpuhost.md)
  instead of the upstream display-relay utility. `DisplayPace` honors live
  refresh. Frame hints rank recently active workers (`69569e75`) and clear
  guest period on roster loss or shutdown. KGSL utilization expires after one
  second. Keep per-backend surface settings and SDR-specific headroom without
  a blanket linear mode or HDR clamp. [`032a2c9d`](https://github.com/tiann/iDroid/commit/032a2c9dc95862af80e5a99f5368835187e43787) [`ab5ef4c4`](https://github.com/tiann/iDroid/commit/ab5ef4c434f3ec39948ed6c175a2c331d544687d) [`7caa8243`](https://github.com/tiann/iDroid/commit/7caa8243582eef6193c03fdba2a0fee83d457d8e) [`466679ec`](https://github.com/tiann/iDroid/commit/466679ec0b1cad4fc3f3173654e9680a957d3476) [`f4db9bf8`](https://github.com/tiann/iDroid/commit/f4db9bf8b9e894390441b247bff62ab3c29aa59b) [`b283a73d`](https://github.com/tiann/iDroid/commit/b283a73d323a31769fd701ef5f44870768e7f389) [`23c060c5`](https://github.com/tiann/iDroid/commit/23c060c58d2525651c1f61f1829680d76cf6d348) [`b6efad69`](https://github.com/tiann/iDroid/commit/b6efad698fad9b2cc047a9a8627a55175fafb4c9)
- GPU operation 20 publishes clean IOSurface blocks without changing the
  seed or waiting for device writes. Hold RAM across unlock, reset child
  writer counts and drain dead task references without dropping surviving
  mappings or rights. Selector 58 returns an empty transaction list only
  for a valid local surface. [`27741987`](https://github.com/tiann/iDroid/commit/277419874c138a2cd1b0e1fd0640beb3e5e836c0) [`f9646329`](https://github.com/tiann/iDroid/commit/f96463292cedd149552e33464952cafd8389a14a) [`e6d80b9b`](https://github.com/tiann/iDroid/commit/e6d80b9b7101f268c88ffa6c103f6dfc9d8d472f)
- Within 100 ms of a hidden presentation, retire the uncopied CPU front first,
  complete superseded fences in order and signal missed scans. Preserve host
  holds, frame completion, unfenced work and power-off barriers. [`517b0774`](https://github.com/tiann/iDroid/commit/517b0774269ab26cc8173d97c312f462caf0a97c)
- The [rebase](gpu-patches.md) includes MPS. Two clean replays of all 233
  patches produced identical trees. Earlier manifests covered PowerVR
  multisampled XR, padded 10-bit photo planes and BGR10 XR sRGB. Guest
  shader tests need matching Metal and IOSurface linkage and embedded source
  or library. [`4c043594`](https://github.com/tiann/iDroid/commit/4c043594dd846a7546a54e34560c4561295b79e2) [`2bfff3fc`](https://github.com/tiann/iDroid/commit/2bfff3fce902169a97a851aa6823d16372d6aef4) [`24a1b5a5`](https://github.com/tiann/iDroid/commit/24a1b5a59e0db5b6c3b99bdb7d476086631e316c) [`b39c8ec7`](https://github.com/tiann/iDroid/commit/b39c8ec716758af8b3411661f9b7532823b4cc27)
- The new base absorbs mipmap queries, drawless multisample resolve, sampled
  depth, RGB10_420_2P (543), fixed 2D layered views and the unknown-matrix
  BT.601 fallback. Do not apply the old patches again. [`69cd944f`](https://github.com/tiann/iDroid/commit/69cd944fd1f589cf6ba82047732005a09b909e38) [`47c46f76`](https://github.com/tiann/iDroid/commit/47c46f76af1ad5c2ef038ce64d3ee4ce319c1616) [`23ac908e`](https://github.com/tiann/iDroid/commit/23ac908e8c574917b84596b6611f06133108b8c8) [`56dd0972`](https://github.com/tiann/iDroid/commit/56dd0972ad53b7d4caf076ef4d231922524a022f) [`b72d3714`](https://github.com/tiann/iDroid/commit/b72d3714cbb3382a8d73516a59c8ea8c81784664) [`f24c02b3`](https://github.com/tiann/iDroid/commit/f24c02b3428d7e879ec829582ad6ef2db3da6e7f)
- Retain ordered fixes for Turnip submit retries, PowerVR inline passes,
  Shared heap placement, VFX bindings and 32-bit async copy counts. [`9e0267c5`](https://github.com/tiann/iDroid/commit/9e0267c591cf458f404354251d23d42c6b68e84f) [`4820972e`](https://github.com/tiann/iDroid/commit/4820972e5c5ff09a06fae4a238deb4053de536fa) [`268c9912`](https://github.com/tiann/iDroid/commit/268c9912b1a686ba7407b0fe57ec211b7388f048) [`6e72b03a`](https://github.com/tiann/iDroid/commit/6e72b03ac9772cc225ad05ea156bbb59d97615f8) [`f9e0bf30`](https://github.com/tiann/iDroid/commit/f9e0bf302ccb0c2130ea55d5aa0aff1ae321f02c) [`8a355b7d`](https://github.com/tiann/iDroid/commit/8a355b7d48ae4b650a07cea20546854c9d7a25d4)
- XR fixes cover multi-output keys, dual-source limits, BGRA10_XR in-place
  blending, all Qualcomm in-place reads and optimal Adreno two-plane targets.
  Disable capture replay on proprietary Qualcomm drivers. [`bf6628de`](https://github.com/tiann/iDroid/commit/bf6628de2fd4ce77d699e765ef9c202396d14fab) [`f942bc68`](https://github.com/tiann/iDroid/commit/f942bc68213649294ca67b2f126bc87fb54e7f8a) [`65902ebf`](https://github.com/tiann/iDroid/commit/65902ebf4b9421b00c04246c1cd7d53df00adcdf) [`162d4106`](https://github.com/tiann/iDroid/commit/162d4106b6c62f317144589829512039d3b9c8db) [`b543c778`](https://github.com/tiann/iDroid/commit/b543c778ca495c98626025657f58ae24c5a7eb6e) [`b95d14c9`](https://github.com/tiann/iDroid/commit/b95d14c973d661dfc6bf3076c6ad3db10cd683d0)
- Use coherent tile reads only on supported drivers. Keep Mali r49p1 and
  r56p0 workarounds distinct. Query depth/stencil copies by aspect. The
  separate PanVK kbase series is excluded. [`a77bc002`](https://github.com/tiann/iDroid/commit/a77bc002531ff370e3f50e0f7ddaa96553c82cea) [`37eca4f8`](https://github.com/tiann/iDroid/commit/37eca4f80ce274cdca179e8d1ddcdd1e1569de7f) [`816eba7b`](https://github.com/tiann/iDroid/commit/816eba7bf9f6ebe3a65f38009ba837a07c0b7335) [`d3091359`](https://github.com/tiann/iDroid/commit/d3091359bdeaeab02600286b9f53d99b63ea5677) [`cf4dd98a`](https://github.com/tiann/iDroid/commit/cf4dd98a41f11814a3d6c219f8763d8ee2c1a4b1)
- Quarantine a library after two host exits during replay. Reclaim idle
  queue buffers under pressure and full Arm command pools. Pair individually
  recorded pass boundaries with the Vulkan adapter. Skip finalization after
  device loss. [`4143da2a`](https://github.com/tiann/iDroid/commit/4143da2a9ecdacf2788094f7714209f6856de0df) [`f7ba04c8`](https://github.com/tiann/iDroid/commit/f7ba04c80c2a2c9314c68cd92bcaf17182c869ea) [`3c04cea3`](https://github.com/tiann/iDroid/commit/3c04cea366bd12ece5a48be656f401aab8443711) [`66694129`](https://github.com/tiann/iDroid/commit/66694129ba2a332aa2b3de0091161d4cb88ea24d) [`3ad8eff2`](https://github.com/tiann/iDroid/commit/3ad8eff2e0ff5c815c147371443ce578f5bc3abc)

## Limits and verification

- The Rust tool has no equivalent HFS+ walker or compressed app importer,
  AAR or OTA extractor, Sileo package parser, Mac app archive reader,
  pkgjobs filter, tvgraphics rewriter or legacy bundle deletion. These
  upstream changes provide no coverage for OneiOS. [`3de0b995`](https://github.com/tiann/iDroid/commit/3de0b9959b150fea43a362aa7d5651a7fc5fca2f) [`c9c43075`](https://github.com/tiann/iDroid/commit/c9c430750747a2c812421034d4aefec95449498f) [`f539875f`](https://github.com/tiann/iDroid/commit/f539875fdca18b4115028372327f48de950e4d14) [`ce935fdc`](https://github.com/tiann/iDroid/commit/ce935fdc05468c7a114159c00293130914ae6f6c) [`15f5e077`](https://github.com/tiann/iDroid/commit/15f5e0779f6c03cfef971c621df39fcacb4ed552) [`272c1788`](https://github.com/tiann/iDroid/commit/272c178878298e3c3aa500b1562f050f8dff196b) [`9eacf0a6`](https://github.com/tiann/iDroid/commit/9eacf0a6496423d6e87390e0612f3a6e9e8a66b7) [`398c0027`](https://github.com/tiann/iDroid/commit/398c00277c8bdffa48299cc043c5602accf192c4) [`afe67993`](https://github.com/tiann/iDroid/commit/afe679938fab97ae7b1eba2f4e19beab475f1b15) [`3574a650`](https://github.com/tiann/iDroid/commit/3574a650a7db68b5ce8af6a0bb01e1e691d0dcc0) [`952fcf4b`](https://github.com/tiann/iDroid/commit/952fcf4b4a7111caf97aad96ed57562984d7e780)
- Encrypted executables remain refused (`60c46dbe`). No new signature
  authority, simulator support, key retrieval or protected content handling.
  [`21d69102`](https://github.com/tiann/iDroid/commit/21d691024364a6a7156cd4be5b84cc00f1fd70ed) [`56bf8b95`](https://github.com/tiann/iDroid/commit/56bf8b9590d339edfca467ac128097686eabae39) [`3c867490`](https://github.com/tiann/iDroid/commit/3c867490d7bd3e5244626e52ad3240bef1d9116c) [`774280ce`](https://github.com/tiann/iDroid/commit/774280ce06a84ec4006a8616bddffe071afc7120) [`d9ef590f`](https://github.com/tiann/iDroid/commit/d9ef590f8a0c57e56ca70c4bd29e5a7301ed4ea0) [`a5fc4b94`](https://github.com/tiann/iDroid/commit/a5fc4b94bda198d99ce037dd3760d8a122f4c8cf)
- The `network` and `avcpreset` checks establish compiler and framework
  flags only. `metaldev` still needs a live startup-role test. [`ca291520`](https://github.com/tiann/iDroid/commit/ca2915208c09509a937cadf853dd00339ddb4754) [`30fe6883`](https://github.com/tiann/iDroid/commit/30fe6883a9ac505d068ae6d8e7b0a47ffd09161e) [`eac3a7c0`](https://github.com/tiann/iDroid/commit/eac3a7c04d94b8a0c434b1882f39c995c5f04269)
- [Host checks](host-tests.md) included 143 GPU host tests and the wire
  comparison with `REIMS_VGPU_SRC`. Both `oneios-tool build ikernel gpu --gpu-parts lib,bundle`
  and the archive-based `--gpu-parts sources,host,record,bundle` build passed
  with an 80-object wire-v3 bundle. The reference and 217 guest outputs
  built. Cross-compilation does not establish device execution.
  [AT_FDONLY fixture correction](https://github.com/akshaynexus/OneiOS/commit/add40369).
