# Native compatibility through iDroid 2ec513e1

The December 21, 2026 [117-commit range](https://github.com/tiann/iDroid/compare/60710777dd401b5d7846961d7ba6aebc6b7b0851...2ec513e1971d42efa8d1fbec820fa7d23a3f06e1) follows
[60710777](idroid-225b97ce.md) and [OneiOS #422](https://github.com/akshaynexus/OneiOS/pull/422).
The [pin and graphics update](https://github.com/akshaynexus/OneiOS/commit/baa806cac695fd9bbe8c051a93abf5687ad159dc) on the [OneiOS base](https://github.com/akshaynexus/OneiOS/commit/130ca49c6094bfc89dc5c15f80140fbc5eb32b0e) preceded
[40914818](idroid-40914818.md) in [OneiOS #475](https://github.com/akshaynexus/OneiOS/pull/475).

The [commit checklist](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/idroid-2ec513e1.md#commit-checklist) records 45 native ports,
12 adaptations, four pinned changes, 22 existing equivalents, 33 external
changes and one separately integrated speaker fix. Android activity controls,
process quotas, Surface transactions, input methods, packaging and translations
do not apply to takeover. Side keys and Android limits remain unchanged.

## Runtime contracts

- Count individual and OOL port rights against 16,383. Retire failed thread
  and semaphore names. Use default receive depth five so CoreMedia can add
  slots. Unwind failed copyout and retain XNU kernel tokens in the native
  trailer. [93df9678](https://github.com/akshaynexus/OneiOS/commit/93df9678d311dfbefc6735ffd57c9d4c08f26fbd) [bbdf4dc6](https://github.com/akshaynexus/OneiOS/commit/bbdf4dc696599c939b5ed2cb916867b97cb312df) [e930c6fe](https://github.com/akshaynexus/OneiOS/commit/e930c6fededb5d74be384f4580be106691c84a45) [c53c9c92](https://github.com/akshaynexus/OneiOS/commit/c53c9c922fde8224ecc2951d3cac2d470c0bdc84)
- Self-suspend at the guest return boundary. Preserve early-wake rechecks,
  interruption and wide timeouts. An exited pthread returns ESRCH to signal
  zero. Bound repeated state diagnostics. [853fdeb4](https://github.com/akshaynexus/OneiOS/commit/853fdeb43907509f35a96194eeded71533af8c4d)
- Use `ppoll` for atomic `pselect`, verify pipe identity and close-on-exec
  across image replacement, and propagate nested kqueue readiness. [79e1b483](https://github.com/akshaynexus/OneiOS/commit/79e1b483d61a95e00a0fcc8f38fc189fe796abaf) [2e8626a5](https://github.com/akshaynexus/OneiOS/commit/2e8626a5eae3930ac058b3e99030020c84a1968b) [6fecec3e](https://github.com/akshaynexus/OneiOS/commit/6fecec3edf058f901f5860b645cee96554879d15)
- [VM queries](../../runtime/ikernel/PORTING.md#host-vm-statistics) count 16 KiB
  guest pages and report residency. Reuse fresh anonymous region notes for
  `VM_SHARE` and region queries. Reuse sealed dyld offsets only for the same
  mapping and file identity. Reset only touched bitmap spans. [64ab89ec](https://github.com/akshaynexus/OneiOS/commit/64ab89ec279ad8a48d0103494a7ed68f7b3bbbf9) [96a5ffe5](https://github.com/akshaynexus/OneiOS/commit/96a5ffe5a2dc6f7f0c55d6cb25c5756ba6b0df2a) [d01ba278](https://github.com/akshaynexus/OneiOS/commit/d01ba2786abdda83879cc994ff274ad2526ab59b) [6e53b655](https://github.com/akshaynexus/OneiOS/commit/6e53b655409aaa6449a58e3305e2bc0f545a96f2)
- Session 66 recorded four MercuryPosterExtension kills, the last pair
  20.69 s apart at memory levels 10–11. Restart backoff rises from 20 to
  640 seconds. Protect interactive Mac panes and Wallpaper.appex until severe
  pressure. Emergency shedding and return reserve take priority. [556f020b](https://github.com/akshaynexus/OneiOS/commit/556f020b948c243cfd337563f35839a94a4dcdfe)
- Check readers of bounded process arguments and birth times. `grantpt`
  assigns guest uid and tty group. `csops` distinguishes teamless embedded
  identifiers from migrated system apps. [84910c40](https://github.com/akshaynexus/OneiOS/commit/84910c40a042c63dd72e75271c50b4c650059f5b) [522f45ec](https://github.com/akshaynexus/OneiOS/commit/522f45ec6df02f0c385d9c03155a872132c82407) [dc62f1ad](https://github.com/akshaynexus/OneiOS/commit/dc62f1adc0c3dd175113d1c4721aa58b99cd3a8f)
- Honor complete temporary paths and read-only grants while retaining the
  caller’s own container and vault checks. There is no general SBPL evaluator.
  Emulate scalar FRINTTS and SB where needed. DIT reads clear and writes
  have no effect or timing guarantee. [b51e7d6a](https://github.com/akshaynexus/OneiOS/commit/b51e7d6a62fc5df3ba9c6e14a051b8a5da81ab67) [8dbc16cc](https://github.com/akshaynexus/OneiOS/commit/8dbc16cc23f5d6c57e3ebe66b2b844fea33db644)

## Media and hardware

- [Mirroring](airplay-mirroring.md) combines UDP, NECP, rate control, codec
  selection, launch jobs and Metal entry 92. Reuse VideoToolbox with
  [stream descriptions](https://github.com/akshaynexus/OneiOS/commit/80747c03) and [slice loss](https://github.com/akshaynexus/OneiOS/commit/c905a244) recovery. Read packed and
  split AVC or packed HEVC configuration without moving cursors.
  [a000e3f0](https://github.com/akshaynexus/OneiOS/commit/a000e3f089d6c85cb28b30b76ef0babba902b7f8) [51ba0238](https://github.com/akshaynexus/OneiOS/commit/51ba023888c72e9d32385f6133da210af9eb1f5f) [e86e979f](https://github.com/akshaynexus/OneiOS/commit/e86e979f287c8263c5f8ea733c8d479cd5aa8631) [0e66496f](https://github.com/akshaynexus/OneiOS/commit/0e66496f9916802e91f7dea861c806315f41c021) [0e434cc8](https://github.com/akshaynexus/OneiOS/commit/0e434cc830f66459f82e9e0df9b58166f3695afc) [ff62a3ca](https://github.com/akshaynexus/OneiOS/commit/ff62a3cac1dc1ad3d57e0022c43c43edebd657b1)
- V54 supports 4:3 rear modes, suppresses unsupported vision delivery and
  keeps mono input processing. [microphone preparation](https://github.com/akshaynexus/OneiOS/commit/70d85342) and [adaptive playback](https://github.com/akshaynexus/OneiOS/commit/acaa21ca)
  preserve PCM on resume and pause after drain. [9d53ad52](https://github.com/akshaynexus/OneiOS/commit/9d53ad5299e57d777bb2cec36b6c60bfb6e9fb0c) [43bcbdda](https://github.com/akshaynexus/OneiOS/commit/43bcbdda4eabaabd569abeecb31daf009ce37cef)
- [ReplayKit](fwprep.md#replaykit-recording-on-updated-roots) supplies AVC
  only for missing defaults. Metal entry 86 writes both YCbCr planes.
  Paired-view XR10 and Maps fixes replace local overlays. Retain format tests.
  Busy surfaces wait for registrations and small allocations for device
  confirmation. [f7a094bc](https://github.com/akshaynexus/OneiOS/commit/f7a094bc2c2d2af18d48f6e4a084cab8b4fb23eb) [b238c7a7](https://github.com/akshaynexus/OneiOS/commit/b238c7a7b9032532feb1d42b3d172d65ab3166a9) [4f8b9e7e](https://github.com/akshaynexus/OneiOS/commit/4f8b9e7e9570d49bca0f6ed4244de698c37dbf51) [46f82db5](https://github.com/akshaynexus/OneiOS/commit/46f82db5d670288562e879f6a7b36d98294de337)
- ADPF uses panel cadence, direct presents and app CPU time, with at most
  31 participants. Union allowed masks, filter online CPUs and fall back
  to status. Preserve idle tick accounting, KGSL queries and guest roles.
  [2212d2af](https://github.com/akshaynexus/OneiOS/commit/2212d2afc870fa6ce0b2c2b15dc6f7d28d85e69a) [20a7b794](https://github.com/akshaynexus/OneiOS/commit/20a7b794741b1aacf24fa382e780b622abf382e7) [53d15ebe](https://github.com/akshaynexus/OneiOS/commit/53d15ebe14384ab555bb4e77e89cb15b57f60ef5) [72039e30](https://github.com/akshaynexus/OneiOS/commit/72039e30ebb3613f705c8144ce5947546a7ffcda) [f72c456f](https://github.com/akshaynexus/OneiOS/commit/f72c456fe3e47b53951d6f8e1e4647799bdf9427)
- Pin scan results per reader through EIO. Drop each weak control sink at
  teardown. See [Wi-Fi association](https://github.com/akshaynexus/OneiOS/commit/dca81b31) and [scan invalidation across power cycles](https://github.com/akshaynexus/OneiOS/commit/8839aa2b).
  [CarPlay](../carplay.md#receiver-touch) keeps separate display and touch
  queues and remains opt-in. Bulk-only surfaces publish an empty dictionary
  and advance seed on keyed attachment. [943c0908](https://github.com/akshaynexus/OneiOS/commit/943c0908d558798232428f041f77d7abb3d12577) [cd69ace7](https://github.com/akshaynexus/OneiOS/commit/cd69ace7c4b0af77e6e58076e90a8001cd8c7695) [93d5aef3](https://github.com/akshaynexus/OneiOS/commit/93d5aef3094b801dfeeac48bd4347c6c2b535dc8) [9597eeac](https://github.com/akshaynexus/OneiOS/commit/9597eeaca8884eac29b88479cfc8d2e9a2f160c9)

## Firmware and Mac compatibility

- [Icon repair](../userland.md#persistent-icon-recovery) requires a stopped
  V54 root, whole-store rollback and direct directories. Keep GPU access or
  icons may disappear. Invalidate MobileGestalt only after registry success.
  Bound slide chains, DeviceTree padding, ZIP64 and APFS extents.
  Reclaim only retired directories. [b941842e](https://github.com/akshaynexus/OneiOS/commit/b941842e1b2df77f5dc8640e52a8b39d198ae5d8) [d5180e25](https://github.com/akshaynexus/OneiOS/commit/d5180e255d5bcb912d49182c92a2415aeeb838e8) [6e255fbe](https://github.com/akshaynexus/OneiOS/commit/6e255fbec6e887f48a6276ee766cd35704796eab) [82eb70e3](https://github.com/akshaynexus/OneiOS/commit/82eb70e3ecdc9d0fa8f00fa28f5bed2b91ecd683)
- Preserve custom GB locale identities, DeviceConfiguration and passd
  listeners. The pinned installer retries orientation on a fresh connection.
  [9ab38abe](https://github.com/akshaynexus/OneiOS/commit/9ab38abee3e3c3783c1b79102c0f1e6c2d90bd20) [b4cb8bdd](https://github.com/akshaynexus/OneiOS/commit/b4cb8bddcae85fc1d63a0d977ee56065ad779196) [baa806ca](https://github.com/akshaynexus/OneiOS/commit/baa806cac695fd9bbe8c051a93abf5687ad159dc)
- Protect profile vaults through existing descriptors. Preserve on-demand
  Shortcuts. Default Safari to App Cryptex, Finder to home and wallpaper
  clicks to keeping windows visible. Migrate only generated volume UUIDs.
  `kern.bootuuid` returns the System UUID or ENOENT. [a68bef75](https://github.com/akshaynexus/OneiOS/commit/a68bef7538fbe3dcf6dfabba495aeb7fbda40860) [a99f896d](https://github.com/akshaynexus/OneiOS/commit/a99f896d200c859af76e404d70aed6b7e83da957) [563ed3a8](https://github.com/akshaynexus/OneiOS/commit/563ed3a85dfaa39fa977ce5d862e9d042d9b08fd) [b88882ff](https://github.com/akshaynexus/OneiOS/commit/b88882ff39d85d39cbfc8d2c09aa6c092157dd04)
- Check guest owner, groups and mode before Finder truncation. Reject
  unsupported decmpfs and preserve data forks. Enumerate O_SYMLINK directories.
  Links inherit ownership without touching referents. [98ad6b66](https://github.com/akshaynexus/OneiOS/commit/98ad6b665bc2b6591e5e3db79c4f7790cd8839fe) [e0aec131](https://github.com/akshaynexus/OneiOS/commit/e0aec131532f2675b0b4bd16dc605ef38b56a000) [5132cd4d](https://github.com/akshaynexus/OneiOS/commit/5132cd4d85aa56ac18445f10ebd4be8fadc86d46)
- Reuse sealed directory handles. Direct lookup falls back on links and
  unsupported hosts. Respect host casefold flags. Bound audit records without
  host logging. Preserve drag samples while replacing hover positions.
  [a51a10b7](https://github.com/akshaynexus/OneiOS/commit/a51a10b74c017934e820290dd3a04f783f138e7f) [67a12059](https://github.com/akshaynexus/OneiOS/commit/67a120590e2c5006c33f9238ff65a193a5aff832) [94b11a3c](https://github.com/akshaynexus/OneiOS/commit/94b11a3c49d1af1896940fbefefc5d0554c77ea7) [7b0c0306](https://github.com/akshaynexus/OneiOS/commit/7b0c030630194700902b143e2c9c346b260aeb2a) [00b4061f](https://github.com/akshaynexus/OneiOS/commit/00b4061fd4c4fedcfa2df1a4dd52775ee225648f)

## Validation limits

[Host checks](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/idroid-2ec513e1.md#host-checks-and-remaining-device-proof) covered Android
linkage, signed guest programs, both firmware cache rate controls and the
[GPU replay](gpu-patches.md). A shared relocation counter required serial
translator tests. A visibility mismatch led to [eight local overlays](https://github.com/akshaynexus/OneiOS/commit/bfaa0f07)
and 137 Metal patches. Desktop and Lavapipe reruns passed 204 and 200 checks.
Only 24B156 had a stock launchd refresh fixture.

Device evidence still needed at this revision included continuous playback
through rotation and reconnect, receiver bytes, a playable color recording,
`ikernel: jetsam:` intervals, frame, touch, thermal and return logs. Guest
ABI execution, Finder installation, cursor behavior and real casefold volumes
also remained unverified.
