# NativeMetal V2 on KGSL (Galaxy Tab S9)

[UniXNU/NativeMetal](https://github.com/UniXNU/NativeMetal) is a direct Metal to Adreno 740/750 driver:
`NativeAdrenoMetalV2` (Objective-C frontend) -> `air-to-nir` (AIR -> NIR -> IR3, no LLVM) -> `metal-plan` ->
`pm4-a740` -> a GPU backend. It has no metal2vulkan, Vulkan or Turnip layer, unlike the NativeMetal pin our
`NativeAdrenoMetal.bundle` builds today (Droid-VM/NativeMetal b0d6a07: Metal -> metal2vulkan -> Turnip, `docs/gpu.md`).

Its backends sit behind `metal_plan::GpuBackendPrimitives` (Contract 1: `allocate_or_import`, `make_gpu_visible`,
`make_cpu_visible`, `submit`, `wait`, `retire`). Upstream has `backend-xnu-adreno` (UniXNU's own XNU GPU driver)
and `backend-linux-msm` (freedreno's `/dev/dri/renderD128`). Neither runs on the Tab S9, whose Android kernel
drives the GPU through Qualcomm KGSL (`/dev/kgsl-3d0`).

## What we add

`userland/nativemetal-v2/patches/`, applied in order to the pin in `.github/workflows/nativemetal-kgsl.yml`
(`NATIVEMETAL_REV`, currently `24d1597`):

1. `0001` `backend-android-kgsl`: Contract 1 over KGSL. GPU objects come from `IOCTL_KGSL_GPUOBJ_ALLOC`, are
   mapped at `id << PAGE_SHIFT` and addressed by `IOCTL_KGSL_GPUOBJ_INFO`; submits are `IOCTL_KGSL_GPU_COMMAND`
   on one draw context (the flags OneiOS's NativeAdreno host uses); fences are that context's timestamps, waited
   with `IOCTL_KGSL_DEVICE_WAITTIMESTAMP_CTXTID`; faults are `KGSL_PROP_GPU_RESET_STAT` and `EPROTO`/`EDEADLK`/`EIO`.
   Owned-coherent buffers are write-back + IO-coherent (write-combined if KGSL refuses). UBWC and external
   imports are refused for now. `BackendKind` gains `AndroidKgsl = 3`. Host tests: ioctl numbers and struct
   sizes against `msm_kgsl.h`, timestamp wrap, millisecond rounding, the PM4 type-7 header, the chip check.
2. `0002` `pm4-runner --kgsl`: the NMRP server (`runner-tablet`) picks drm/msm or KGSL by node, so upstream's
   `nm-harness` smoke tests run unchanged on the tablet. `--kgsl-selftest` is a harness-free check: one
   `CP_MEM_WRITE` into a fresh buffer, submitted, waited and read back.
3. `0003` `nm-harness` links the NDK's libc++ (static) when built for Android; the workflow builds
   `cpp/pm4-a740` with the NDK's clang++ (`CXX`, `AR`).

## Building

CI only for now: the `nativemetal-kgsl` workflow runs the host tests and uploads `pm4-runner` and `nm-harness`
for `aarch64-linux-android` (artifact `nativemetal-kgsl-aarch64-android`). This is a bring-up build; once the
backend passes on the tablet it moves into `oneios-tool build` (the one Rust build interface), and the workflow
calls that.

## Running on the tablet (Android, no iOS session)

```sh
adb push pm4-runner nm-harness /data/local/tmp/nm/
adb shell su -c '/data/local/tmp/nm/pm4-runner --probe-only /dev/kgsl-3d0'
adb shell su -c '/data/local/tmp/nm/pm4-runner --kgsl-selftest'
adb shell su -c '/data/local/tmp/nm/pm4-runner --kgsl --serve 127.0.0.1:7400'   # then, in another shell:
adb shell su -c '/data/local/tmp/nm/nm-harness --rpc-smoke-3d 127.0.0.1:7400'
```

Proof lines: the probe's `chip_id_matches_a740: true`; the self-test's `"pass":true`; `nm-harness` results.

## Status

Run on the Tab S9 (SM-X710, One UI, no iOS session; 2026-12-21, CI run 50854729516, patches at f0b780f3):

- probe: KGSL reports chip id `0x43050a01` (NativeMetal's own Adreno 740 id, `gpu_id` 0), GMEM 3 MiB at UCHE
  `0x1000000`, highest bank bit 16, max clock 719 MHz;
- `--kgsl-selftest`: `"pass":true`, the GPU's `CP_MEM_WRITE` read back, 0 faults, 7.6 ms from submit to retire
  (first submit, GPU waking);
- `nm-harness` over `pm4-runner --kgsl`, every suite `all_passed: true`, 0 faults: `--rpc-smoke-3d` 4/4 (Sysmem and
  GMEM clear and draw, 12-draw rebind, 1024x1024 multi-tile GMEM, bit-exact SHA-256), `--rpc-smoke-frame2` 14/14
  (indexed VFD, bindless UBO/texture, late-Z kill, 3048x2032 Sysmem and GMEM, private-memory spill, long compute,
  primitive restart, 8-bit SSBO), `--rpc-bisect-sysmem` 3/3, `--rpc-bisect-gmem` 3/3, `--rpc-recovery` (a poisoned
  session isolated, clean recovery, address-space generation 1 -> 2). Warm submits retire in 0.5-1.6 ms.

Logs: `out/session-logs/2026-12-21-x710-nativemetal-v2-kgsl/`. Not yet done: UBWC (refused; KGSL's UBWC mode
is not queried yet), external imports (IOSurfaces), and the V2 Metal bundle itself for iPadOS 27 in place of
`NativeAdrenoMetal.bundle`.

## Trying a V2 switch by config

V2 reads its own switches from the environment (`NATIVE_METAL_PREFER_SYSMEM_1X`, `NATIVE_METAL_PREFER_GMEM_1X`,
`NM_V2_DISABLE_INLINE_COMMIT`, ...). `ikernel-native-metal-env=NAME=VALUE,...` in `xnuhost.conf` gives up to 8 of
them to iOS's programs (xnuhost passes each as ikernel's `--guest-env`), so a mode is tried without a rebuild and
without touching Apple's launchd plists. CoreAnimation's own `CA_*` switches pass too (iDroid runs its compositor with
`CA_DISABLE_BACKDROP_COMPUTE=1`, `CA_DISABLE_COMPUTE_BLUR=1`, `CA_DISABLE_COMPUTE_COPY_BASE_MIP=1`,
`CA_DISABLE_COMPUTE_DOWNSAMPLE_BLUR=1` and `CA_VIBRANT_CLAMP_LIMIT=1`; the dock's and widgets' glass glitched on V2):

```sh
oneios-tool phone conf set ikernel-native-metal-env NATIVE_METAL_PREFER_SYSMEM_1X=1
oneios-tool phone conf unset ikernel-native-metal-env
```

Only `NM_*` and `NATIVE_METAL_*` names and plain values (`[A-Za-z0-9._-]`, 1 to 32) are taken; anything else is
refused at config load (`valid_native_metal_env`). Host-tested (`native_metal_env_is_checked_and_given_as_guest_env`,
`the_catalog`); not yet booted.

## Inside iOS: V2's `backend-xnu-adreno` against our NativeAdreno host

Compared 2026-12-21 (code reading, not booted). V2's in-guest backend speaks UniXNU/Adreno740's `NativeAdrenoABI.h`
v2, the same header our host decodes (`runtime/ikernel-gpuhost/src/native_adreno.rs`, from Adreno740 `0bd6c5e`):

| | V2 `backend-xnu-adreno` | Our iKernel + gpuhost |
|---|---|---|
| Open | `IOServiceOpen(accelerator, 'AG' 0x4147)` on the port Metal hands the bundle | `runtime/ikernel/src/native_adreno.rs` `OPEN_TYPE = 0x4147` |
| Tunnel | `{'NTNL', method}` header on a probed selector, probe method `0xffffffff` | `untunnel` strips `'NTNL'`; selector `u32::MAX` answers the probe |
| Struct sizes | `abi.rs` static asserts (Submit 3104, Scoped 3872, Flex 48 + 24 n <= 4080) | the same constants |
| Methods 1-16, 21 | used | served (`native_adreno_link.rs`) |
| 17 `SET_PRIORITY` | called by `nm_v2_device_set_priority`; an error is returned, not fatal | served: levels 0..=15 kept per connection (KGSL fixes a context's priority at creation, so a running queue keeps its own) |
| 18 `NOTE` | diagnostics | served: counted, words not kept |
| 19 `SUBMIT_MANIFEST` | falls back to method 5 on `kIOReturnUnsupported` | unsupported (that reply) |
| 20 `GET_SURFACE_GEN` | one caller | unsupported |
| Status page (`PARAMS_STATUS_PAGE`) | used only when advertised | not advertised: V2 polls `GET_STATUS` |
| Flex submit (`PARAMS_SUBMIT_MANIFEST_FLEX`) | used when advertised | advertised and served |

So V2's bundle should drive our existing host as it is; inside iOS the GPU work goes through our host's own
KGSL code (`native_adreno_kgsl.rs`), not through `backend-android-kgsl` (that one serves the Android-side harness).
The bundle build. Upstream OneiOS builds V2 in `oneios-tool build guest metal` (`build_nativemetal.rs`, patches in
`userland/metal/nativemetal/patches/`, pins `UniXNU-NativeMetal` and `mesa-unixnu`), cherry-picked here from upstream
1cf270fb. Its transport tries our bare-metal `0x4147` first and falls back to the hosted virtgpu `0x4149`, so under
iKernel it talks to the host above. Upstream made V2 the default for every guest; here `--device iPad17,3` keeps
`metal2vulkan-rt` until V2 is booted on the tablet. For the Tab S9:

```sh
oneios-tool build guest metal --device iPad17,3 --build 24C69 --metal-runtime nativemetal --out out/userland
```

CI builds the same on Linux with the iPhoneOS 27 SDK in its own workflow, `nativemetal-v2` (`metal-plugin` with
`metal_runtime: nativemetal`, cached oneios-tool and Mesa builds, about 11 minutes cold), artifact
`NativeAdrenoMetal-24C69-nativemetal`. It is not in the runtime package.

### First tablet run of the V2 bundle (2026-12-22)

CI run 50881280938 (3c32a77b) built it: arm64e, `ios macho-check` 599/599 symbols bound against the SDK stubs, no
Turnip, 3.9 MB add-on. On the Tab S9 (runtime 0.99.35, iPadOS 27.3 24C69) it went in place of the runtime's
`kernel/24C69/gpuaddon` with `ikernel-native-adreno-apps=Preferences,MobileSlideShow,Calculator`; the switch first
refused it (`fwprep tab-s9-metal` required Turnip; fixed in 68c30db1) and then booted. The session ran, and xnuhost
logged `NativeAdreno is available to Preferences,MobileSlideShow,Calculator`, but no app opened a NativeAdreno
connection (0 `native-adreno client` lines, no `org.unixnu.nativemetal` log entry in iOS's log): Settings and
Photos create no Metal device in this sequence, because their layers are drawn by backboardd. So the app-only trial
cannot compare V2 with Reims. The portrait bench (Settings, Photos, Home pages) gave Reims 63.1 and 65.9 busy fps;
the two runs with V2 staged gave 57.9 and 51.9, but those apps still drew through Reims, the first ran 11 C hotter
(SoC average 55.5 C) and the screen turned to landscape during the second, so they measure noise and heat, not V2.
Logs: `out/session-logs/2026-12-22-x710-nativemetal-v2-bundle/` (local).

What is left for a real comparison: V2 in backboardd, the compositor, through the compositor add-on slot
(`kernel/24C69/compositor/gpuaddon`, `ikernel-native-adreno-compositor=1`). From 2026-12-22 the V2 build for `iPad17,3 24C69`
leaves `BacklightMode.inc` out of `OneiOSHooks.mm` (`ONEIOS_HOOKS_NO_BACKLIGHT_MODE`, as the Reims build does; it
made backboardd abort under iKernel on 2026-12-21, docs/tab-s9.md), so the same artifact serves both slots. V2's own
backboardd hooks (`CAWindowServerDisplay`) go through the Objective-C runtime, not shared-cache addresses. Its
framebuffers reach the panel through the host's NativeAdreno present path (`DISPLAY_SURFACE`), as for the Reims
compositor bundle.

### First compositor run (2026-12-22)

CI run 50895783523 (70dec249, `BacklightMode.inc` left out) went into `kernel/24C69/compositor/gpuaddon` with
`ikernel-native-adreno=1` and `ikernel-native-adreno-compositor=1`. backboardd loaded V2 and opened NativeAdreno
(`IOSurface imported`, `mapped writable`, both status 0), then aborted about 10 s later each time, 16 times, with
`Metal failed to build render pipeline`; no frame reached the panel and the session returned to One UI on request.
iOS's log (`ioslog show ... --subsystem org.unixnu.nativemetal`) gave the cause, 20 `nmv2-err` lines per start:

- Every owned buffer, linear texture and shader BO failed at `BO_CPU_MAP` (`IoKitError { method: 13, status:
  kIOReturnBadArgument }`). V2 allocates with `BO_ALLOC`, takes the CPU view (`BO_CPU_MAP`, `IOConnectMapMemory64`)
  and calls `BO_MAP` last; our host gave a CPU view only to a BO already mapped on the GPU (`CPU backing needs a
  mapped, owned BO`). With no shader BO, `newRenderPSO` failed and backboardd aborted. Fixed: `cpu_backing` now
  serves any owned BO, since the memfd made at `BO_ALLOC` is the same pages the GPU map uses later, and the client's
  lease still keeps `BO_FREE` away (host test `cpu_map_lease_before_the_gpu_map_transfers_backing_and_blocks_free`).
- Mipmapped private textures (776x24, 10 levels; formats 10 and 43) failed at `BO_MAP` itself, with
  `kIOReturnBadArgument` and `kIOReturnError`. The host did not log why. From this change gpu-host logs each refusal
  with its reason, `native-adreno refused #N: <reason> (<code>)` and `native-adreno refused #N: method M -> <code>`
  (the first 64, then every 1024th; unsupported selectors 19 and 20 are V2's fallback probe and are not logged), so the
  next run names that cause in `xnuhost.log`.
- V2 also reports `MTLBinaryArchive is unsupported` (not fatal).

Logs: `out/session-logs/2026-12-22-x710-nativemetal-v2-compositor/` (local).

### Second compositor run: V2 draws the Lock Screen (2026-12-22)

With 4848cc5f's gpu-host (CI run 50900526537) and the same V2 add-on, backboardd ran on V2 without an abort: one
NativeAdreno client submitting (137 submits in 11.5 s, 0 failed, fence waits 1.7 ms at most) and the scanout at
119 frames a second to the panel. The owner saw the Lock Screen and Home Screen drawn, with glitches in the dock.
iOS's own screenshot (power + volume up) came out white. The refusal lines named the rest:

- 16 x `File exists (os error 17)` on `BO_MAP` (`method 3`): the host padded each owned buffer to a 16 KiB guest page
  and mapped the padded size at the GPU address, while V2 places buffers 4 KiB apart, so a buffer such as a 28 KiB
  mipmapped texture ran into the next buffer's address and its map failed (the dock's missing textures, a guess).
  Fixed: the memfd stays padded to 16 KiB for the client's CPU view (`backing_bytes`), and only the allocated bytes
  are mapped and imported at the GPU address.
- 1 x `scoped import IOVA does not match BO mapping base` on a method 5 submit with an IOSurface: V2 names a
  scoped import by handle with IOVA 0 (its `abi.rs`), where Adreno740's header sends the mapping base, and on the
  refusal falls back to the plain submit for the rest of the session. Fixed in the next change: 0 is taken as the
  BO's own base (host test `scoped_import_takes_its_mapping_base_or_zero`); another address is still refused.

Portrait bench (Settings, Photos, Home pages; `bench-portrait.sh`, the same sequence as the Reims runs above):

| Run | Busy fps | > 20 ms gaps | Worst gap | SoC average |
|---|---|---|---|---|
| Reims 1 (2026-12-22) | 63.1 | 222 | 5.2 s | |
| Reims 2 | 65.9 | 300 | 3.6 s | |
| V2 compositor, 4848cc5f host (16 maps refused) | 66.6 | 250 | 2.35 s | 43.3 C |
| V2 compositor, 02f0e42f host (no map refused) | 62.4 | 276 | 2.1 s | 52.1 C (69.4 max) |
| V2 compositor, 68056529 host (no refusal at all) | 69.9 | 251 | 2.0 s | 58.6 C (80.1 max) |

So V2 in backboardd is level with Reims on this sequence or a little ahead (the 68056529 run, with V2 on its
scoped submit path, gave the best figure of all five, hottest of all); the spread between runs is still about as
large as the difference, so a cool A/B pair is needed before calling it faster. 0 refused presents in both V2 runs. Each V2 submit costs the guest two fence waits
(about 1.7 ms each): iKernel waits for the GPU after every submission that touches an IOSurface
(`runtime/ikernel/src/native_adreno.rs`), which blocks backboardd's render thread; that is the next thing to remove
for V2 to pull ahead. With the 02f0e42f host, the owner's check of the dock glitches is pending.

### The Lock Screen under V2 (2026-12-22, morning)

In the 68056529 session iOS locked itself after about 35 minutes idle (`Device Has Passcode: YES`), and under V2 the
swipe up no longer reached the passcode keypad or the Home Screen. Touches did arrive (backboardd's `TouchEvents`
and `EventDelivery` lines, SpringBoard's `IdleTimer`), but nothing on screen followed them. Two later fresh sessions
stopped at the Lock Screen too (Settings never ran: `ioslog show --proc Preferences` gave 0 lines, against 60 and
72 in the two V2 boots of the night before), and one boot hung in backboardd's `start AttentionAwareness...` before
the window server, before V2 loads. The V2 errors in iOS's log are the same kinds as in the night's working boots:

- `newBufferNoCopy -> nil ... IoKitError { method: 16, status: kIOReturnBadArgument }`, 21 to 78 per boot:
  CoreAnimation wraps its own memory in a Metal buffer, V2 imports it with `BO_IMPORT`, and iKernel only exported
  IOSurface pixels (`NativeAdreno IOSurface guest backing rejected`). Fixed in this change: iKernel moves a
  private anonymous, non-executable range of whole 4 KiB pages into a sealed memory file in place
  (`memobj::gpu_backing`, `vm::make_shareable_file`, the `make_shareable` path that `mach_vm_remap` uses, writers
  held meanwhile) and hands that file to the host. Such an import takes no Reims surface lock and adds no fence
  wait to a submission. A range that is shared already is still refused. The first one logs
  `NativeAdreno IOSurface guest memory moved into a file for the GPU`.
- `submit ... nm_pm4_a740_emit_batch_inprocess status=-1 [... op=11 ... rp=1600x2560 ...]` and `CB complete error`,
  8 to 22 per boot: V2's own PM4 encoder refuses command 11 of a full-screen pass. Not ours; not fixed yet.
- About 3,800 `com.apple.coreanimation:Metal` errors per boot, as many in the working boots.

The Lock Screen was not V2's: under Reims (boot E49F7BC0, same morning) the same injected swipe
(`50 99.9 -> 50 30` in 500 ms) left iPadOS on the Lock Screen three times, while iOS logged each touch. A tap,
then a fast, long swipe (`50 97 -> 50 10` in 250 ms) opened the Home Screen at once. The scripted unlock now uses
that gesture; the sessions above are to be judged again with it.

**With 690a7fc0's iKernel (V2 compositor, same gpu-host, 2026-12-22 06:07 UTC).** iKernel logged
`NativeAdreno IOSurface guest memory moved into a file for the GPU`; no 4 KiB import was refused any more. The
new unlock opened the Home Screen and the bench ran Settings (`--proc Preferences`: 64 lines): 2267 frames in
47.3 s, 27 busy seconds at **69.6 fps**, worst gap 2.1 s (19.5 s in the run before the fix), 0 refused presents,
SoC 55.0 C average, 67.4 C max. Still refused: 16 imports of 4,096,000 bytes and three of 16 KiB and 80 KiB
(`guest backing rejected`), which `memobj::gpu_backing` turns down (a range already shared, or more than one
mapping); and V2's own `op=11` emit failures (27 `CB complete error`). iOS's screenshots are still white under V2.

Those 19 were Mach memory entries: in backboardd's `/proc/<pid>/maps` the 4,096,000-byte range was a pending
remote map (`---p` until first touched; another task's layer memory handed to backboardd), and others were
`rw-s` maps of `.ikernel-shm/mem-<id>` files. The next change takes them too: `memobj::gpu_backing` realizes a
pending remote map first (`on_remote_fault`, as a touch would), then for a writable entry mapping opens the entry's
file and hands it with the range's offset; private memory still moves into a sealed memory file. The gpu-host
accepts an unsealed backing only when it is such an entry file (iKernel only grows them; KGSL pins the pages). The
log line is now `NativeAdreno IOSurface guest memory handed to the GPU as a file`.

**With 81a78460 (same morning).** The 16 KiB and 80 KiB imports went through; the one 4,096,000-byte buffer
CoreAnimation retried 23 times at `0x5032b4000` still did not, and afterwards backboardd's map there read `---p`
(no access: free pages or an allocation with no access, not a pending remote map). The run also missed the unlock
(Settings did not open; 35.8 busy fps, a 20.9 s gap). To name the cause instead of guessing, `gpu_backing` now
returns why it refuses (`memobj::GpuRefusal`: range, unmapped, free pages, no access, more than one mapping,
executable or unreadable, other shared or file memory, no memory file), and iKernel logs the first refusal of each
kind with the address and host protection: `NativeAdreno guest buffer refused: <why> at <addr>+<len> (host prot
<prot>)`.

**V2 against Reims, same morning, same bench (tap, fast unlock, Settings, Photos, pages; SoC 38-44 C at start).**
V2 with 81a78460: 60.2 and 55.9 busy fps (worst gaps 3.8 s and 4.1 s, SoC max 60.7 C and 63.9 C; Settings opened);
69.6 earlier with 690a7fc0. Reims: 50.0 and 51.8 busy fps (worst gaps 3.7 s, SoC max 73.0 C and 72.6 C). Runs that
missed the unlock (V2 35.8 and 35.1, Reims 61.6 with a 20.9 s gap) are left out. V2 is 10 to 20 percent ahead and
runs cooler; iOS's own screenshots are still white under V2, and V2's `op=11` emit failures remain.

**With 4a9e7c70.** The refusal read `other shared or file memory at 0x5032f0000+0x3e8000 (host prot 1)`: a
copy-on-write snapshot of a memory entry (`r--p` of its `.ikernel-shm` file; another task's bytes). The next change
moves such a snapshot into the sealed memory file too, with the guest's own protection (`logical_prot`), ending
its snapshot tracking as any overwrite does: one copy per buffer, after which the CPU and the GPU see the same pages.

**With 76a44cbb.** One refusal a boot remains: `other shared or file memory at 0xa80b7c000+0x4000 (host prot 3)`.
The task's map there is `rw-s /memfd:ikernel-twice`, the file an earlier import of the same buffer made. iKernel
now keeps each such file by its range and hands it out again; a range's file is forgotten when the guest unmaps or
replaces the range (`on_unmap`, and any later move into a new file), so a freed buffer's pages are not kept.

**V2's own failed command buffers.** The 20 to 30 `CB complete error ... nm_v2_batch_commit failed` per boot all
stop at `ci=30 op=11`: op 11 is `NM_CMD_DISPATCH_COMPUTE`. Its checks in `cpp/pm4-a740/src/emitter.cpp` refuse a
dispatch with a zero threadgroup count, which Metal defines as no work (`dispatchThreads:` already skips one, but
`dispatchThreadgroups:` passes it through), and the refusal fails the whole command buffer: every draw in it is
lost. Patch `0003-pm4-empty-dispatch-noop.patch` makes it a no-op and names each other refusal in the detail's
`tag=` (`dispatch:threadgroup-size`, ...), so a failure that is not the empty grid says which check it was.
CI runs the emitter's own test over the patched pin now (`nativemetal-v2` job `pm4-emitter-test`); it passed.
On the tablet (bundle `f78b17c5`, 4a9e7c70's iKernel) the failures stayed: all 36 tagged
`dispatch:threadgroup-size`, so the grid was not empty; a threadgroup dimension was 0 or over A740's 1024 x 1024 x 64.
Patch `0004-pm4-threadgroup-size.patch` makes a zero dimension a no-op too (no thread) and puts the size in the tag
of the over-limit case that remains.
With 0004 (bundle `59c91ab1`, iKernel 76a44cbb) all 47 refusals read `dispatch:threadgroup-size:599341964x35x1`: the
width is not a size at all. V2 passes the size through untouched (the Objective-C and Rust `NmV2ComputeBundle`
layouts match field for field, and the record packing matches the emitter's unpacking), so the caller hands it in.
Patch `0005-v2-drop-bad-threadgroup-dispatch.patch` drops that dispatch alone, keeping the draws encoded beside
it, and logs the shader function, grid and size of the first eight, to find the caller.

With 0005 (bundle `37f6811b`) no dispatch was dropped, yet the emitter refused 47 with
`599358220x35x1`: read as one word, `inline_args[2]` is `0x2323b97b0c`, an address, not two sizes. The size is valid
where V2 takes it and the FFI and the plan copy it unchanged (one builder of the record, no later writer of a
dispatch's args found), so the bytes change between serialization and the emitter. Patch
`0006-pm4-dump-refused-dispatch.patch` puts the whole record and the previous opcode in the tag.

Its dump (bundle `26a35a10`): `a=300000006,20002000000001,2323b7fabc,100000001,0 prev_op=47`. Grid 6 x 3 x 1 and
last threadgroup 32 x 32 x 1 are right (the last size is computed from the threadgroup size, so that was 32 x 32 x 1
then: 192 x 96 threads); only `inline_args[2]`, the threadgroup's width and height, holds one 64-bit address. The
command before is always `SET_GRAPHICS_CONSTANTS` (47), whose indirect form keeps a GPU address in that same slot.
Patch `0007-v2-probe-threadgroup-corruption.patch` bisects: V2 checks the bundle just before the FFI, the plan marks
a record built from a bad size; neither firing puts the write after the record is built. (One boot with it staged
hung in launchd after corecrypto's self-test, before backboardd started; the next boot was fine.)

**With bbe14723 and 0007** (iKernel `5ae81bd0`, bundle `9d70b070`): no `guest buffer refused` at all, and in the 67 s
V2 logged before its 96-message cap no dispatch was refused and neither probe fired; the boot before showed the first
refusal 13 s in. So the address in the threadgroup size most likely came through the buffer iKernel refused to share
on its second import (not proven: the cap hides what came after). The cap was filled instead by 95
`newTextureWithDescriptor:iosurface:plane: -> nil (iosurface_unsupported_fmt_or_dims ... mtlFmt=542 ...)`, read-only
textures of 544 x 544, 544 x 256 and 256 x 256: Metal format 542 is Apple's two-plane `RGB8_444_2P` (540 is
`RGB8_420_2P`; see [gpu.md](gpu.md) for Reims' handling), which V2 does not map. Bench: 28.1 busy fps, worst gap
27.5 s, SoC max 67.8 C.

Patch `0008-v2-two-plane-rgb-iosurface-textures.patch` takes these formats. A740's sampler has no conversion for
them (only `R8_G8B8_2PLANE_420` returning raw codes), so V2 converts the luma and chroma planes into an RGBA8Unorm
texture at import, BT.709 like Reims, video or full range from the surface's fourcc, in parallel row bands
(`dispatch_apply`). Limit: a surface written after import is not converted again; the surfaces seen are read-only in backboardd
(likely decoded images). Compressed `&...` fourccs are still refused (`two_plane_rgb_fourcc`).

First run (bundle `2d1c1ca9`): all 95 surfaces were refused as `two_plane_rgb_fourcc rc=1599226420`, fourcc
`_RB4` (0x5F524234), not a CoreVideo `444v`/`444f`. It is CoreAnimation's own surface type for these formats, so the
patch now reads `_RB0`/`_RB2`/`_RB4` as full-range planes and logs the range of the stored codes, to confirm the range
on the next run.

The first form of the patch converted with a compute kernel compiled from source at the first import and waited for
it. With it (bundle `b744f9d9`) backboardd stopped at its first import, 13 s into boot: its log ends there, no frame
reached the panel in two bench runs, and V2 logged neither a conversion nor an error, so the source compile or the
wait never returned. The conversion is now done on the CPU as above, with no compiler and no GPU wait.

**CPU form** (bundle `293721c1`): backboardd ran the whole boot, and V2 logged only the `MTLBinaryArchive` error and
four conversions, `_RB4` at 256 x 256, 544 x 544 and 544 x 256, chroma plane at full size (4:4:4, rows 768 / 1280
bytes): no 542 refusal and no refused dispatch over the whole boot, well under the cap. So the op=11 failures are gone
with iKernel `bbe14723`. Both planes use codes 0 to 255. A chroma plane that reaches 0 and 255 is unusual for
Y'CbCr, so `_RB4` may hold G and R/B rather than luma and chroma; the log now also counts sampled pixels that are
grey under either reading, to settle it.

It is settled (bundle `97041435`, eight surfaces): for the 544 x 256 surface 2842 of 2886 sampled pixels have equal
codes in both planes and none a chroma of 128; across all eight, grey under the RGB reading outnumbers grey under
Y'CbCr by over 1000 to 1. So `_RB4` is RGB, the first plane G and the second R and B; the order R then B follows the
fourcc's name and is not checked against a picture. The patch now copies the channels for `_RB` surfaces and keeps the
BT.709 conversion for CoreVideo Y'CbCr fourccs. Bench of that run: 23.4 busy fps, worst gap 38.6 s, SoC max 64.7 C.

With the channel copy (bundle `04995455`): backboardd ran the whole boot, V2 logged only `MTLBinaryArchive` and the
eight conversions, no refusal of any kind. Bench: 26.7 busy fps, worst gap 32.8 s, SoC max 71.0 C. The worst gaps of
these runs are the idle Lock Screen before the bench's first swipe (the scanout's first interval holds them), not
stalls; busy fps is the measure.

**Where V2 loses time (lead, not yet changed).** The pass counters near the end of a boot read `gmem=2446
sysmem=21383 fb_gmem=2244 fb_sysmem=6103`: most passes, and most of CoreAnimation's framebuffer-fetch passes, run
in system memory. In the A740 emitter, hardware binning (VSC) for framebuffer-fetch passes is allowed only on A750
(`vsc_fb_allowed`), so a multi-tile fetch pass would replay every draw in every tile, and the cost guard
(`fb_fetch_pre_vsc_demote`) sends it to system memory instead.

**Correction: there is no cold start, the bench's busy fps was wrong.** It counted every scanout report with
at least 30 frames as busy, including the first one, which spans the idle Lock Screen before the first swipe (for
example 48 frames in 24.4 s). That one report pulled the average down by half in most runs. The bench now counts only
reports of at most 1.5 s. Recomputed from the saved logs:

| Run | Old busy fps | Busy fps, reports up to 1.5 s |
| --- | ---: | ---: |
| V2 p6 / p7 | 38.5 / 28.1 | 71.7 / 63.6 |
| V2 0008 runs (`2d1c1ca9` to `04995455`) | 20.6 to 32.4 | 60.8 to 62.1 |
| V2 `04995455`, a minute after boot | 30.0 | 60.2 |
| V2 `04995455`, minutes after boot | 50.9, 55.2, 56.0 | 54.6, 60.1, 60.9 |
| Reims (`bench-reims-a`/`b`/`c`) | 61.6, 50.0, 51.8 | 67.4, 65.3, 66.2 |

So V2 runs about 60 fps whether measured a minute or several minutes after boot, against about 66 for Reims on the
same bench. The AIR cache already persists: a boot logs `nmv2-air-cache q=192 writable=192 cold=0`, every shader
from disk. The GPU is not the limit either: `gpu_busy_percentage` averaged 8 % right after boot and 22 % later
(maxima 69 % and 57 %), and no thread is near a full core. backboardd's V2 client waits on fences for 1.1 to 2.7 s
in every 10 s of the bench, cold or warm, and Reims' remaining lead is more likely there than in binning.

Bench of the first CPU run: 20.6 busy fps, worst gap 46.2 s, SoC max 65.9 C. (iOS's logd did not
write this bundle's uuidtext; it was rebuilt from the binary's `__cstring` and `__oslogstring` to read the log.)

Bench of the `_RB4`-refusing run (still refusing): 32.4 busy fps, worst gap 19.3 s, SoC max 76.1 C; no dispatch
refusals and no `MTLBinaryArchive` error other than the one at start.

**Screenshots under V2.** The PNG iOS writes is not white but empty: every pixel 0 with alpha 0 (72 KB against
4.4 MB under Reims), so nothing reached the surface the screenshot reads. iOS's log, read with its strings resolved
(`ioslog show ... --dyld-cache <root>/private/preboot/Cryptexes/OS/System/Library/Caches/com.apple.dyld/dyld_shared_cache_arm64e`),
shows SpringBoard's `CaptureScreen` taking 12 ms and one snapshot, and no error from backboardd, CoreAnimation or V2
(`org.unixnu.nativemetal`) in that window. V2's IOSurface counters (`ios_rej=7/0/0/0`) count surfaces it does not
cache, not failed imports. In loop-all-star (runtime 29a0fc44, 2026-12-23) the Home Screen, Calculator and its mode
menu shots were whole again, with the surface locks and handoffs of the two sections below in.

### The second fence wait per submit is gone (2026-12-23, booted on the tablet)

With submits no longer waiting, the two waits per submit were still there, in another place. In loop-tabletrt
backboardd's client logged `518 submits ... fence waits 1034 (0 timed out), 1198.8 ms total` in 10 s. The guest's
Method 6 waited for fence F, and then iKernel handed the surfaces written up to F to Reims, each after a wait of its
own on its own fence, which is at or before F and so already retired: one more round trip to the GPU host and KGSL
per submit. `wait_fence` now passes F as retired and those handoffs go to Reims without a wait
(`complete_handoffs`, test `handoffs_at_or_before_a_retired_fence_are_not_waited_for_again`); a handoff forced by
more than eight pending submissions, or by a close or a freed import, still waits. The proof on the tablet: about
half the fence waits per 10 s in the `native-adreno client` lines for the same number of submits. Booted in
loop-all-star: `530 submits (530 IBs, 0 failed); ... fence waits 529 (0 timed out), 1721.9 ms total` in 10 s, one
wait per submit. The time waited did not fall with them: the second wait was on a fence already retired.

The same submits also locked every mapped IOSurface with the GPU's host twice, read-only before the submit (Reims'
GPU writes first) and for write after it (Reims refreshes its device copy). The host holds only surfaces Reims
works on in place or shows from their pages, and iKernel flags both (`on_gpu`, `display_gpu`) before the host hears
of them; for any other surface the lock found no block and returned at once. With the V2 compositor that is most of
what backboardd draws, so those locks are no longer sent (`iosurface::retain_reims_held`, test
`only_surfaces_reims_may_hold_are_locked_with_the_host`). A surface missing from the table is still locked. Booted
in loop-all-star.

### Black widgets with every program on V2 and buffers over split mappings (2026-12-23)

With `ikernel-native-adreno-apps=*` (loop-all-star) the Home Screen drew four of its five widgets solid black (the
Clock drew); with Calculator alone on V2 (loop-tabletrt) all five drew. The one V2 refusal of the session was
`guest buffer refused: more than one mapping at 0xa810ec000+0x8000 (host prot 3)`: Metal's
`newBufferWithBytesNoCopy` on read-write memory that the host keeps as two mappings (private anonymous regions it
did not merge). `memobj::gpu_backing` took only one host mapping; a run of back-to-back private anonymous mappings
of one protection now becomes one memory file, as `vm::share_into` already moves such a run whole
(`anonymous_run_prot`, test `a_buffer_over_split_anonymous_mappings_of_one_protection_is_one_run`). The refusal
line now names the program (`guest buffer refused in NAME: ...`), once per kind in each program. Booted in
loop-all-star2 (runtime b7b7b0cb): the refusal was iconservicesagent's (`more than one mapping at 0xa810f4000+0x8000`,
so a split that is not one anonymous run), and the widgets were still black: not their cause.

Their cause is in the driver. RenderBox (SwiftUI's renderer, in iconservicesagent and the widget renderer
`com.apple.chrono.WidgetRenderer`) makes private 2D render targets in Apple's two-plane extended-range format 550
(`RGB10A8_2P_XR10`). V2 had no mapping: `newTextureWithDescriptor: -> nil (unmapped_fmt rc=0 mtlFmt=550 ... storage=2
usage=0x5)`, and `heapTextureSizeAndAlignWithDescriptor:` sized it 0, so RenderBox logged `unable to create heap: 0`
and `frame N may contain invalid results`, and the widget renderer stopped on a RenderBox `precondition failure`.
Patch `0013-v2-two-plane-xr10-fp16.patch` holds 550 and its sRGB twin 551 as RGBA16Float in every process, through
the path BGRA10_XR already had for the compositor (userland/metal/nativemetal/README.md, item 13). Booted in
loop-all-star3: `unable to create heap` 0 (was 16); iconservicesagent then asked for memoryless 550 render targets
(`storage=3 usage=0x4`, 16 refusals), which patch 0014 takes too (item 14; not booted yet).

The widgets stayed black, for another reason. The widget renderer draws each widget into an IOSurface in Apple's
two-plane RGB 4:4:4 format 542 (FourCC `_RB4`), which backboardd then shows. V2 takes such a surface as a texture by
converting it into an RGBA8 copy (patches 0008 and 0010), and its log says each one was empty when converted
(`two-plane RGB texture converted: mtlFmt=542 fourcc=0x5f524234 544x544 ... luma=0..0 chroma=0..0`). A render pass
into such a texture writes the copy; nothing writes the two planes back, so the surface backboardd shows stays zero:
black. Under Reims (the default, compositor-only V2) these surfaces draw. Not fixed yet: V2 needs a GPU pass that
encodes a rendered copy back into the surface's two planes. Patch 0015 does this on the CPU, in parallel bands, when the
render pass's command buffer completes (README item 15).

Booted in loop-all-star4 (runtime b7b7b0cb, V2 with patches 0013 to 0015, `ikernel-native-adreno-apps=*`): all five
Home Screen widgets drew (Clock, Notes, Calendar, News, Weather). The widget renderer logged `two-plane RGB texture
written back: 544x544 fourcc=0x5f524234 seed 2`, and backboardd's imports of the same surfaces read
`luma=0..255 chroma=0..255 ... seed=2` where they had read zeros. RenderBox's errors: `unable to create heap` 0,
`mtlFmt=550` refusals 0. Notes' header drew yellow and Calendar's day red, where the compositor-only shots
(loop-tabletrt) show them blue. That swap was V2's: Metal reads these formats as red Cr (the chroma pair's second
code) and blue Cb (its first), as Reims models them, and V2's import (0008) read red from the first code. With the
compositor alone on V2 the widget renderer is on Reims, which writes Metal's order, and backboardd read it swapped;
with every program on V2 the write-back and the import agreed on the wrong order. Patch 0016 takes Metal's order in
both. Booted: loop-comp-0016 (the default, compositor alone on V2) and loop-all-0016 (every program on V2) show the
same Home Screen, Notes yellow, Calendar and News red, all five widgets drawn. Left with every program on V2: cameracaptured's pipelines (render targets in two-plane formats 540 and 543,
imageblock operations, Apple's precompiled pipeline libraries) and nine RenderBox faults in iconservicesagent whose
message the log keeps private; icons draw.

### Submits no longer wait for the GPU (2026-12-22, booted on the tablet)

Reading the code behind those fence waits showed two places where backboardd's V2 client was serialised:

- iKernel waited, inside every submit that used an IOSurface, for that submission's fence before returning, to tell
  Reims of the surfaces it wrote. backboardd's render thread therefore could not encode frame N+1 while the GPU ran
  frame N.
- V2's completion thread and its submitting threads share one IOKit connection, which iKernel carried over one socket
  under one process-wide lock. A completion wait (up to the GPU's frame time) held up every submit behind it, although
  V2 is built to wait and submit at once.

Now a submit returns once KGSL has it; Reims is told of the written surfaces when the fence is waited for (before
the wait returns, so before V2 signals the events CoreAnimation's swap waits for) or past eight pending submissions.
Guest fence waits use a second socket per client that the GPU host serves from its own thread, with the KGSL wait
outside the session lock (gpulink operation 18, `runtime/ikernel-gpuhost/PROTOCOL.md`). Host tests: `ikernel-gpuhost`
(`native_adreno` tests, including `wait_fence_shared` on a shared session) and `ikernel`.

On the tablet (`cd97ef77`) the first form hung backboardd after its first three frames: all its threads parked in
futexes, the GPU host idle. That form also completed pending handoffs before each present (on the display's swap
thread) and each `IOSurfaceLock`, with iKernel's NativeAdreno lock held across the fence wait and Reims' surface lock.
The new GPU host alone (with the previous iKernel) ran the bench at 57.2 and 55.5 busy fps with no hang
(`bench-hostonly-1`/`2`), so the hang was in iKernel. Those two hooks are gone (the swap already waits for V2's events,
which V2 signals after its fence wait, which now completes the handoffs first), and handoffs run with no NativeAdreno
lock held, one thread per client at a time.

On the tablet (`c4d02ea1`, 2026-12-22, phone-booted): no hang; backboardd drew from boot and idled at about one
frame a second. It is not faster. Busy fps over one-second windows (at least 30 frames), the bench with its unlock
step (`prof-bench.sh`), two runs each, all four pairings booted the same evening:

| iKernel + GPU host | Busy fps | SoC average |
|---|---|---|
| before (5ae81bd0 + fc2ce48b) | 59.7 / 64.9 | 46.5 / 56.1 C |
| before + new host | 57.2 / 55.5 | 47.2 / 56.2 C |
| new + before host | 61.1 / 61.1 | 51.9 / 51.7 C |
| new + new (`c4d02ea1`) | 58.0 / 59.3 | 42.2 / 50.2 C |

The spread is within the run-to-run noise: taking the fence waits off backboardd's render thread did not move it, so
they were not what holds V2 near 60. The earlier V2 and Reims runs measured the same way give 72 to 76 and 81 to 84,
but they ran in other sessions without the unlock step. Reims the same night (the same runtime and bench, with
`ikernel-native-adreno-compositor` removed from `xnuhost.conf`): 74.8 / 68.4 busy fps (8 and 4 one-second windows
at 90 or more, SoC 58.0 / 53.9 C). So V2 in backboardd is about 10 fps behind Reims, and rarely reaches 90 a second
where Reims does. Logs: `bench-c4d0-*`, `bench-c4d0-oldhost-*`, `bench-pre-cd97-*`, `bench-hostonly-*`,
`bench-reims-same-*`.

The tablet logs of the `c4d02ea1` runs show what the deferred handoff broke: the GPU host refused buffer frees
(`native-adreno refused: method 4 -> 0xe00002d5`, `Device or resource busy`) 25 and 7 times in two runs, and 8 times
with the earlier host; the iKernel before it had none. `free_bo` (and closing a queue) needs every submission so far
to have retired, and checked without waiting: with submits that no longer wait for the GPU, a buffer freed right
after its last frame found the GPU busy. V2 then keeps the buffer's GPU address taken, or reuses it while the old
buffer is still mapped there (stale or missing textures, a guess for the glass and dock artifacts). Now the free
waits up to a second for that work to retire (`IDLE_WAIT_NS`, `native_adreno_kgsl.rs`). On the tablet (GPU host
`7f7d6976`): 0 refusals in 1264 submits, and iOS's own screenshot of the Home Screen is drawn (it was white before).

### Garbage in the glass and `RB_CCU_CNTL` (2026-12-23)

The owner photographed Calculator's mode menu under V2 with its blurred background full of blocks of other
pictures (the menu's text drawn right), and the rotation half done: Spotlight and the keyboard turned to landscape
over a Home Screen left in portrait. The session's logs were clean (no refusal, no failed submit), but the kernel's
had 133 `kgsl kgsl-3d0: CP: AHB bus error, CP_RL_ERROR_DETAILS_0:0x10008e07` in ten minutes: a write to
`RB_CCU_CNTL` (0x8e07, a register command streams may write: `CMD_REGS<A7XX>`) that the GPU's command processor
could not complete. V2 writes it in each IB1's static init while both threads (`CP_SET_THREAD_BOTH`) are selected;
the render-backend register belongs to BR. A first patch 0009 wrote it on BR alone (V2 run 51155468524): on the
tablet the errors went on, 232 at 0x8e07 and now 108 at `RB_DBG_ECO_CNTL` (0x8e04) in one boot and bench, with 0
refused and 0 failed submits. Turnip (Mesa's `tu6_init_static_regs`, read from the pinned `mesa-unixnu`) writes
`RB_CCU_CNTL` on both threads after a WFI, as V2 did, but guards `RB_RBP_CNTL`, `RB_DBG_ECO_CNTL` and
`RB_UNKNOWN_8E09` with `CP_COND_REG_EXEC(THREAD_MODE, BR)`, which V2 did not. Patch 0009 now does the same and leaves
`RB_CCU_CNTL` where it was.

Booted on the tablet (V2 run 51161577478, commit 233e00cb): the 0x8e04 errors are gone; 255 at 0x8e07 remain, 50
of them before backboardd's first V2 submit, so at least those come from Turnip (Reims, the apps' renderer), which
writes the register the same way. The garbage in Calculator's menu did not change: the register is not its cause.

iOS's log from that session (`oneios-tool phone pull-log --native`) shows backboardd importing CoreAnimation's
two-plane RGB surfaces ('_RB4', Metal format 542) through patch 0008's conversion, which copies them into an RGBA8
texture once, at import. CoreAnimation keeps one texture per surface and reuses its surfaces for other layers, so
the copy goes on showing what the surface held first: blocks of other layers, which is what the glass shows.
Patch 0010 records each converted texture with its surface and seed and converts it again at a commit when the
seed has moved. Booted on the tablet (V2 run 51168925145, add-on `8f5b40f2`): the owner saw the dock fixed and
Calculator's menu glass unchanged, so 0010 fixed one fault and the menu is another.

The Lock Screen shows the menu's fault in small: under the date, `Tue Dec 22` sits on two flat rectangles, each the
bounds of a text run, with stray bars through the glyphs. Vibrant text draws one quad over its bounds and blends
the backdrop by the glyph mask, so a texel outside the glyphs should come out as the pixel already there; here it
does not. The pixel already there comes from framebuffer fetch (`[[color(0)]]`), and V2's own counters show
CoreAnimation uses it heavily (`nmv2-pass-emit ... fb_gmem=3232 fb_sysmem=10682` in one session). Read against
Turnip at the pinned Mesa and not the cause: the descriptors (`pack_fb_fetch_descriptors`: GMEM `TILE6_2` + `WZYX`,
sysmem from the attachment, a pass that cannot pack fails rather than drawing), the per-bin window offsets, and
`GRAS_SC_CNTL.single_prim_mode` (A740 has `has_coherent_ubwc_flag_caches`, so Turnip too uses `FLUSH_PER_OVERLAP`
in both modes). Next, on the tablet: `ikernel-native-metal-env=NATIVE_METAL_PREFER_SYSMEM_1X=1` and then
`NATIVE_METAL_PREFER_GMEM_1X=1` with a Lock Screen screenshot each, to tell which of the two paths reads wrong.

One gap found by reading, against Metal rather than Turnip: Metal's framebuffer fetch is raster-ordered with no
barrier, between the primitives of one draw too. V2 puts a barrier between draws that may overlap (by scissor), but
inside a draw the only guarantee is `GRAS_SC_CNTL.single_prim_mode = FLUSH_PER_OVERLAP`, and V2's per-draw toggle
gave it only to raster-order-feedback passes and to framebuffer reads of UBWC targets. A LINEAR target, or a GMEM
pass (whose preamble keeps `NO_FLUSH`), read stale pixels where one draw's primitives overlap: the stray bars
through the date, and plausibly the menu. Patch 0011 gives every framebuffer-reading draw the flush and leaves
other draws at `NO_FLUSH`. `pm4_a740_test` passes (WSL). Booted on the Tab S9 (2026-12-23): the date was unchanged,
so 0011 is not the cure, though it stays (it is what Metal asks for).

**Found by bisection, fixed by patch 0012 (2026-12-23, booted).** With the dyld cache copied from the tablet
(`out/dsc-24C69`, git-ignored) iOS's log decodes in full, and it has no V2 error for the glass. So the cause was
bisected on the tablet with `ikernel-native-metal-env`, using the Lock Screen date as the test (a script returns,
sets the switch, boots, screenshots and crops the date; about 2.5 minutes a boot):

| Switches | Date |
| --- | --- |
| `NATIVE_METAL_PREFER_SYSMEM_1X=1` | broken |
| eight at once: no UBWC, force SYSMEM, no inline framebuffer load, split barriers, sync submit, no LRZ, safe shader delay, no fast sync | clean |
| the first four of those | broken |
| sync submit, no LRZ | broken |
| safe shader delay | broken |
| `NATIVE_METAL_DISABLE_FAST_SYNC=1` | clean |
| no fast clear sync, no fast CCU barrier, no indirect clean-only, no A740 cache clean-only | clean |
| `NATIVE_METAL_DISABLE_FAST_CCU_BARRIER=1` | broken (different garbage) |
| `NATIVE_METAL_DISABLE_FAST_CLEAR_SYNC=1` | clean |

The fast clear sync follows a SYSMEM A2D clear with a CCU colour clean and invalidate only. A packet dump of both
paths (the emitter, a clear followed by framebuffer-fetch barriers) shows the slow path, which cures it, is the full
barrier: CCU colour and depth clean and invalidate, a UCHE clean and invalidate, the waits and `CP_WAIT_FOR_ME`. A
first 0012 that only added a wait and a UCHE invalidate to the slim sync was booted and did not cure it. 0012 as it
stands makes the A740 always take the full barrier after a SYSMEM clear (the A750 keeps the slim sync), and with it
the date is clean with no switch set (add-on `d787dc4e`). Calculator's mode menu, checked on the panel screenshot of a later scripted round (loop-tabletrt, 2026-12-23, 0012 in the add-on): its glass is clean, no blocks of other layers behind Basic, Scientific, Math Notes and Convert, and the Lock Screen date is clean in the same round. The owner's photo of the menu predates 0012.

### Rotation: backboardd cannot read the orientation device (2026-12-23)

Decoded, iOS's log says why the Home Screen stays portrait. backboardd's CoreMotion starts orientation updates,
fails five times in `IOCreatePlugInInterfaceForService` on the "Device Orientation" HID service ("Unable to create
plugin interface ... (iokit/common) unsupported function"), stops with "latest 0", and tells SpringBoard the device
orientation is unknown. locationd's reading of the same service through its event queue works, which is why other
paths see the rotation. The service iKernel publishes has no `IOCFPlugInTypes`. Giving it IOHIDLib's (the one type
Device Motion has, and then all four IOHIDLib lists) moved the error to "io_service_t has no plugin": CoreMotion asks
for a type IOHIDLib does not offer. On real hardware the AOP's services are served by `AppleSPU.kext`'s
`AppleSPULib.plugin` (types `755EBE42-1F22-467D-8006-6C024B5F6256` and `3BC5CC87-845E-48AB-A9C2-9436001BA68A`,
factory `44F6B535-C083-49EF-BFF0-138653A21786`), whose user client iKernel does not have; backboardd's "missing
accel HID service plugin" is the same gap for the accelerometer. The fix is that user client, not a registry entry.
The registry and FastPath attempt is kept in a stash, not on the branch.

Found and fixed the same day, and it was not the plug-in type alone. CoreMotion opens the plug-in on the orientation
service's grandparent, the AOP's `AppleSPUHIDDevice`, with type `7ACF5332-1A35-4893-87CB-BA64E1887FAE`. iKernel's
service hung off Root. With that chain in the registry and iKernel's `'ashd'` user client (open, close, and the
LastOrientation command), backboardd booted with `Got cached orientation 6` and sent SpringBoard faceDown instead
of unknown. Details are in docs/hardware.md, "Native iKernel: CoreMotion's AOP driver interface".

## Two-plane RGB over camera surfaces and as render targets (2026-12-23)

Reims' measured model (metal2vulkan `bind/ycbcr_convert.rs`, an Apple M4) reads `RGB8_420_2P`, `RGB8_422_2P` and
`RGB8_444_2P` (540-542) as the planes' codes over any surface, CoreVideo `420v` and `422f` included: red Cr, green Y,
blue Cb, no YCbCr matrix, the chroma layout taken from the format and filtered (4:2:0 weights 9/3/3/1, 4:2:2 3/1,
`(S + 8) >> 4`). V2 converted CoreVideo surfaces through BT.709 and took the nearest chroma texel. Patch 0017 reads
them Metal's way.

With every program on V2 (loop-all-star4), cameracaptured's pipelines into such targets were refused
(`newRenderPSO -> nil (unsupported color[0] mtlFmt=540 vs=colorCubeVertex fs=colorCubeFragment2D)`). Patch 0018
gives them the RGBA8 storage their texture already has, and the write-back after the pass now writes 4:2:0 and 4:2:2
surfaces too. Still refused: `mtlFmt=543` (`RGB10_420_2P`, not imported yet), the imageblock shaders
(`warpFrameWithBlendingWeight`, `DownScaleFiltered2x`, `LTM`, `postDemosaicProcStage_dotFix`) and Apple's precompiled
pipeline libraries.

Booted in loop-all-0018 (runtime b7b7b0cb, V2 with 0013 to 0018, every program on V2, Camera opened): the
`mtlFmt=540` pipeline refusals are gone (the one `mtlFmt=540` line left is an import of a `420f` surface), 543 is
refused twice. All five widgets still draw in their colours, written back as before. Camera opens and its controls
draw; the viewfinder is black because no capture device exists (`FigCaptureGetCaptureDeviceCreateFunction: Failed to
load CaptureDeviceCreate function`: the Tab S9 camera trial is not installed), not because of the GPU.

Patch 0019 adds the 10-bit twins (543-545, `RGB10_420_2P` and so on, over `x420`-style surfaces): an RGB10A2 copy,
pipelines into it, and the write-back. Booted in loop-all-0019 (every program on V2, Camera opened): no pipeline
is refused for a two-plane format any more (`unsupported color` 0, was 2 for `mtlFmt=543`), no surface is turned away,
and the widgets are written back as before. cameracaptured still refuses imageblock shaders and Apple's precompiled
pipeline libraries.

Patch 0020 (AIR compiler): `simd_shuffle_and_fill_down/up` (cameracaptured's `DownScaleFiltered2x`) and imageblock
slice copies of any 1-4 component 16/32-bit type (`warpFrameWithBlendingWeight`, `LTM`, `ggFusion`,
`postDemosaicProcStage_dotFix` failed with `invalid imageblock copy type or extent`); refusals now name the reason.
Still unsupported: `write_imageblock_slice_to_texture_2d_array`, `block_read_texture_2d`, Apple's precompiled pipeline
libraries.

Booted in loop-all-0020: `DownScaleFiltered2x` and `postDemosaicProcStage_dotFix` compile; the named refusals left
were packed imageblock members (`... 4 bytes over a 2-byte block: ...texture_2d.v2f16`: `LTM`, `ggFusion`,
`warpFrameWithBlendingWeight`) and `get_simdgroup_index_in_threadgroup` called as a function. Patch 0021 handles both
(the packed members read as 8-bit unorm, inferred from the sizes). Not built yet. Not booted.

Patch 0022 lowers integer `air.min3` / `air.max3` (`directionalLowpass_YCbCr`). Patch 0023 gives samplers with Apple's
cubic filter the A740's hardware cubic filter (`A6XX_TEX_CUBIC`; Mesa marks A7xx `has_tex_filter_cubic`), which
iconservicesagent's sampler had as nearest (`cubic filtering approximated by nearest`). Booted in loop-all-0023:
icons and widgets draw, the cubic note is gone, `directionalLowpass_YCbCr` compiles and the camera pipeline reaches its
next stage (`chromaSuppression_CCUV`: `required Metal function constant missing: index=1`).
Patch 0024 asks only for the function constants a function uses (Metal's rule): a library function's module declares
every constant of its source, and V2 refused `chromaSuppression_CCUV` for `chromaSmoothingSpacing`, which it does not
use. Built in WSL (userland-0024). Not booted.

Patch 0025 makes the screen turn on V2. The sensor path already worked: backboardd sends landscape, SpringBoard lays
out for landscape and iOS screenshots are 2560x1600. But backboardd draws a turned screen through
`newTextureWithDescriptor:iosurface:plane:` with a 2560x1600 descriptor (the private `rotation` set) over the
1600x2560 panel surface, and V2 refused every one (`iosurface_p0_bounds_err`: 95 in rot-live, 90 in the owner's
session), so the panel kept the last portrait frame and looked frozen. V2 now returns a landscape shadow texture,
notes each render pass into it, and at commit adds one A2D copy into the surface turned by the engine's ROTATE field
(a GPU blit, no CPU work). Test: `orientation.request` 3, `nmv2-err` count 0, owner checks which way the panel turns;
`NM_V2_ROTATE_FLIP=1` (`ikernel-native-metal-env`) swaps 90 and 270 if it is upside down.
Booted in pulls-wallpaper (2026-12-23): with landscape held, backboardd made `rotated iosurface texture rot=3 turn=3
desc=2560x1600 surface=1600x2560 fmt=80` twice and V2 refused none (95 before); iOS laid the Home Screen out for
landscape. The owner confirmed the panel turns the right way (2026-12-24). The dock's glass glitched in landscape
only; patch 0029 makes the shadow a linear IOSurface texture like the portrait target (a private one may be
compressed, and V2 refuses partial copies out of compressed textures, which the glass backdrop is). Not booted yet.

Patch 0026 compiles the camera's `CMIStyleEngineCreateISPSTENCoefficients::Create`, which failed with `unsupported
aggregate/value type in PHI node`. A host scan of CMImaging's metallib (pulled from the tablet into the git-ignored
`out/air-probe`) found the cause: nine `<10 x float>` PHIs, a vector NIR has no width for, used only by insertelement
and extractelement; it is the only function of the library's 215 with such a vector. Such vectors are now held as 8
or 16 lanes in registers, never through memory. Not built yet. Not booted.

Patch 0027 adds imageblock slice copies to 2D array textures (STF's `stfLtmLtcLinsysPolyExpandInput`: ten arguments,
the slice before the lod), read from the declaration in STF's metallib. The same scan found a fault in the 2D copy:
the element type was the name's first type part, which in `air.write_imageblock_slice_to_texture_2d.i16.v4f16` (about
80 calls in STF and NRF) is the ushort coordinates' `i16`, so those copies wrote one 16-bit integer a pixel. It is
now the last part. Not built yet. Not booted.

Patch 0028 compiles NRF's `red_face_fix` (and `maskedCubeApply`, `kernelRawDF*`), which call
`air.block_read_texture_2d.v4f16`. Read from NRFV4's declarations and call sites: its arguments are
`air.read_texture_2d`'s (texture, read sampler, coordinate, offset, lod, clamp mode), then a destination array, an
unused pointer and a constant block size (2x1 in every call). Each texel of the block is now one such read, stored
into the array. Not built yet. Not booted.

Booted 2026-12-24 (pulls-r0029, patches 0013 to 0029, `cameracaptured` and Camera on V2): the camera daemon's
shaders that 0026 to 0028 cover were not refused any more. Two camera failures were left. `chromaSuppression_CCUV`
was refused for the function constant `chromaSmoothingSpacing`, which only its sibling shaders in the same module
read; patch 0030 counts only the functions the entry point reaches (not booted yet). `H13FastBayerProc::huemap`
exceeds IR3's spill-matrix budget (3940 blocks after unrolling); the budget stays, as it keeps the compile's time and
memory bounded in the camera daemon.

Booted 2026-12-24 (pulls-r0030): 0030 did not clear the `chromaSuppression_CCUV` refusal; the function does read
`chromaSmoothingSpacing`. The cause: NRF supplies it by its full name,
`H13FastPostDemosaicProc::FunctionConstants::chromaSmoothingSpacing` (66 characters, found in the shared cache), and
V2 kept function constant names in 64 bytes, so its name table held a cut name and the value was dropped. Patch 0031
makes them 256 bytes (air cache format 13). 0030 stays: it is what Metal does for constants a function never reads.
Not booted yet.

Booted 2026-12-24 (pulls-caflags, patches 0013 to 0031): 0031 cleared the `chromaSuppression_CCUV` refusal; the
camera's only refused shader left was `H13FastBayerProc::huemap` (3940 blocks before finalize). Its runtime-indexed
local arrays became if-else trees at every access. Patch 0032 keeps the shader from before the trees when the trees
alone take it over the budget, so the arrays stay indexed in registers, as larger arrays always are. Not booted yet.
The camera preview stays black for another reason: the Tab S9 camera trial (`prepare-tab-s9-ikernel --camera`) was not
installed, and cameracaptured reports `Failed to load CaptureDeviceCreate function`.

Booted 2026-12-24 (pulls-allv2cam: `ikernel-native-adreno-apps=*`, the Tab S9 camera trial, patches to 0032): `huemap`
compiled. The next camera refusal was `H13FastBayerProc::imbMapReduction` (`llvm.usub.sat.i32`), which patch 0033
translates (not booted yet). The dock and widget glass glitched with every program on V2 too, so Reims-drawn surfaces
are not its cause (nor UBWC, nor CoreAnimation's compute blur: pulls-noubwc, pulls-caflags). With the camera trial
installed, cameracaptured reported the cameras' availability changing about 1600 times in a minute and the Home Screen
stopped taking touches; the trial was undone (`prepare-tab-s9-ikernel --restore-camera`).

### Landscape glass on V2 (2026-12-24, booted on the tablet)

Measured on panel captures of the Home Screen held in landscape: the clock widget's glass against the same spot with
backboardd's compositor on Reims (pulls-land-reimscomp), mean difference per channel over a 40x40 patch at (470,180).

- V2, landscape: 25.8 (the glass grey-purple, 105,99,115, where Reims draws tan, 150,129,110). Outside the widgets
  0.2-0.3. The widgets' corners show square blurred-backdrop patches (about 3).
- V2, upside-down portrait (`orientation.request` 2, the 1600x2560 shadow): correct. V2, portrait with the panel
  surface linear (`NM_DISABLE_UBWC_SCANOUT=1`, port-noubwcscan): correct.
- `CA_DISABLE_BACKDROP_COMPUTE=1` (land-nobdcompute): the tint is right (11.3, the clock's hands moved), the time from
  a swap to the picture is the same (median 2.9 ms against 3.0 ms) and so is the GPU time; the square corners stay.
- No change (25.7-25.8): `CA_DISABLE_COMPUTE_BLUR`, `CA_DISABLE_COMPUTE_DOWNSAMPLE_BLUR`,
  `CA_DISABLE_COMPUTE_COPY_BASE_MIP` one at a time; `NATIVE_METAL_FORCE_SYSMEM`; the UBWC, inline FB load, split
  barrier, sync submit, LRZ and fast sync switches; the copy group (A2D copies, coalescing, CP memcpy, tiled mips, CS
  and heap tiling); the state group (bindless, constants, per-draw state, MRT, multi-draw, pass cache); the eight
  depth/stencil switches (land-ds); `NM_V2_ROTATE_FLIP=1` (land-flip: the panel upside down, the glass as bad); the
  shadow reporting rotation 0 to CoreAnimation (a one-boot switch, dropped).

So the fault is in CoreAnimation's backdrop compute path on V2 over the landscape shadow, and only there. The bad
colour is no transposed, mirrored or scaled spot of the right frame, nor the frame's average.

Patch 0035 (with `NATIVE_METAL_LOG_TEX_LAYOUT=1`) logs each distinct texture shape 1024 px or more on a side once to
the unified log (`nm-tex-lay`), as `ikernel-native-metal-env` refuses `NATIVE_METAL_DIAG_LOG`'s path (a value may not
hold `/`). In land-texlog3 it showed backboardd's backdrop textures right after the turn (224x1052 BGRA8 with three
mips and a 210x1040 RGBA16F, then landscape-shaped ones such as 1104x124 and 2348x314 once the dock settled).

The return to One UI did not stall in these rounds: return.log shows it done in about 65 s; adb comes back over USB
only once the tablet wakes, which is what looked like a stall when it dozed during the return.

More rounds on the tablet (2026-12-24), same measure:

- The shadow's layout is not the cause: a private linear shadow (land-tiled, `lay=0`) and a TILE6_3 one (land-tiled2,
  `NATIVE_METAL_DISABLE_TILED_MIPS=0`, `lay=3`) leave the glass at 25.8. The switch was dropped.
- V2's riskier shader folds are not the cause: eight `NM_AIR_*` fold switches off at once (land-folds): 25.8.
- The surface the shadow reports is not the cause: answering `iosurface` with the 1600x2560 panel surface, as Reims
  does (land-panelsurf, a built patch): 25.8. Dropped.
- The square corners are the widgets' blurred backdrop drawn without their rounded mask.
- The large glass widget under the calendar shows horizontal bands on Reims too (pulls-land-reimscomp `home.png`):
  not a V2 fault.
- Next: `CA_DISABLE_DISPLAY_ROTATION=1` (CoreAnimation turns the picture itself, as it does upside-down, which is
  correct on V2, so V2 gets no rotated texture). Round land-nodisprot booted and drew portrait correctly; adb dropped
  at 09:58 before the landscape capture, so there is no landscape result yet.

Fixed (2026-12-24, booted on the tablet). CoreAnimation reads a turned target as the panel lays it out (portrait), as
Apple GPUs store a turned texture: after the turn its backdrop capture ran over portrait-shaped areas (pulls-land-disp,
`nm-dispatch`: 1600 wide, up to 2560 tall). V2 gave those reads its landscape shadow.

- Patch 0037: a compute read of the shadow takes the panel surface under it, copied up to date first (land-physreads:
  the clock widget's glass 0.1, was 25.8).
- Patch 0038: a draw sampling the shadow (not drawing into it) reads the panel surface; the shadow is copied to the
  panel before such a pass (land-physfrag: the widgets' corners 0.3-0.5, were 10-19; the whole frame 1.1, the rest
  being the clock's hands and the status bar's time).
- Both on by default; `NM_V2_ROT_PHYS_READS=0` turns them off. Ruled out on the way: blit copies out of the shadow
  (CoreAnimation makes none) and kernel writes to the panel surface (none).
- `CA_DISABLE_DISPLAY_ROTATION=1` does nothing here: the display has no `IOMFBSupportsRotation` (iOS's log: not
  found), so there is no display rotation to turn off. `CA_DISABLE_BACKDROP_CACHE=1,CA_DISABLE_TILE_SHADERS=1`: no
  change.

### Toward 120 fps: the compositor no longer waits for the GPU after each frame (2026-12-24, host-tested)

The panel and iOS already run at 120 Hz (KMS 2560x1600@120, `IOMFBDisplayRefresh` 120 Hz, backboardd with
`CA_DISABLE_APT=1`), but V2 showed 32-38 fps during Control Centre and Notification Centre pulls (r0029-r0041: 38.4
fps mean, a fifth of the panel's frame gaps 34-100 ms). The scripted swipes send touch at 120 Hz, so the input was not
the limit.

V2's CPU profiler (0039: `COMMIT_PHASE`, `COMMIT_WAIT`) on backboardd during the pulls: commit took 8-9 ms a frame, of
which the submit itself 0.9 ms; no segment, idle or tail fence waits. The rest was the window server's capture sync:
after a write into a linear IOSurface that is not a compressed swapchain surface, commit waits for the GPU to finish
(`nm_v2_is_ws_linear_iosurface_write`, written for screen captures handed to another process). On this port the panel's
framebuffers are linear BGRA, so every frame took it, and backboardd's main thread idled through each GPU frame.

Fix (patch 0040 and iKernel):
- iKernel's NativeAdreno client remembers, per surface, the fence of the last submission that may write it
  (`native_adreno::last_write`). SwapEnd notes it for the swapped surface; the swap thread waits for it before the
  host copies the surface to the panel, off the compositor's thread. The framebuffer line counts the waits
  (`GPU write waits N (T timed out) U us total M max-us`).
- The first time such a wait covers a surface, iKernel sets its IOSurface value `OneiOSDisplayFramebuffer`, and V2
  skips the capture sync for it. Captures and other surfaces keep the wait. `NM_V2_DISPLAY_CAPTURE_SYNC=1` restores it.

Host tests: runtime/ikernel 716 passed (new: the flag's blob parses back as IOSurfaceSetValue's). Booted on the Tab S9
(r0042): backboardd's commit 0.94 ms a frame (was 8-9 ms), V2's Metal calls 1.3 ms a frame; every swap waits for its
writes (4.8k waits, 0 timed out, at most 8-18 ms); the panel capture matches the build before (mean diff 0.47). Pulls
39.8 fps mean (was 38.4): the compositor now idles between frames (backboardd 16%, SpringBoard 34% of a core), so the
remaining gaps come from what feeds it, not from V2.

What limits it after 0040 (2026-12-24, the Tab S9, V2 only):
- The panel's frame gaps over a gesture (a lasting script reads the gpu-host's `the scanout: KMS us` intervals over the
  gesture): a 2 s Notification Centre drag 65-68 fps, a fling 68-71 fps, once warm (the first drag after a boot 35).
  Light frames (the Home Screen settling) run at 120 Hz: iKernel's `--log frames` (`ikernel-log=frames`) shows them
  `8+4` (8 ms apart, on the glass 4 ms after SwapEnd).
- The GPU is the limit: `gpu_busy_percentage` 80-93 % at the 719 MHz top clock during pulls (3-6 % idle). Heavy
  frames reach the glass 20-35 ms after SwapEnd and queue behind each other (`<` in the frames line); the host's
  present (its copy of the framebuffer, on the same GPU) waits behind the compositor's next frame.
- GMEM instead of sysmem for 1x passes (`NATIVE_METAL_PREFER_SYSMEM_1X=0`): no change (drag 64-80, fling 67-71 fps;
  sysmem 65-68 and 68-71), the picture the same (mean diff 0.35). The default stays.
- Next: which passes of a compositor frame cost the GPU time (a per-pass GPU timer in V2).
- Per pass (V2's own pass profiler: `touch /tmp/nm_prof_trigger_<pid>` inside iOS, the dump in
  `/tmp/nm_prof_dump_<pid>.txt`): one backboardd frame during a pull took 8.37 ms of GPU time, 7.7 ms of it in sysmem
  passes over the 1600x2560 linear framebuffer that read it in the shader (CoreAnimation's glass and vibrancy,
  `fl=F`). On A740 those draws run with the single-primitive flush, so overlapping primitives wait for each other:
  one 17-draw pass took 4.56 ms.
- Patch 0041: V2's timed GMEM promotion of such passes (sysmem 1.6 ms or more -> GMEM) now runs on A740 too. Booted
  (r0047): the frame 5.63 ms of GPU time (the 4.56 ms pass 1.74 ms in GMEM); a warm 2 s drag 79-81 fps (was 65-68), a
  fling 68-96 fps (was 68-71); the panel picture the same (mean diff 0.55 against r0042). Keeping every such pass in
  GMEM instead (`NM_DISABLE_PRE_VSC_FB_GUARD=1`) was no faster: each full-screen GMEM pass costs about 0.8 ms to load
  and store the linear framebuffer, so only the slow ones are worth moving.
- Patch 0042: 0041 also moved light passes to GMEM (6-tile GMEM passes cost about 0.8 ms each to load and store the
  framebuffer; the same passes cost 0.03-0.36 ms in sysmem) because they share the heavy pass's signature (most of
  CoreAnimation's fetching passes use one blend shader). The signature now holds the pass's order in the batch.
  Booted (r0048): frames 3.9-7.0 ms of GPU time (three profiles; 0041 5.6-9.3); a warm 2 s drag 85 fps (0041 79-81),
  a fling 85-97 fps (0041 68-96). The first drag after a pause stays at 40 fps; a CPU frequency floor (mid 1.8 GHz,
  prime 2.1 GHz, set by hand) made it 45, so the CPU clock is not its cause.
- The first drag after a pause measured 40 fps only because the gap script's window began while `touch.sh` probed the
  touchscreen over adb (the idle Home Screen swaps 14 times a second): iKernel's frames log (`ikernel-log=frames`,
  r0049) shows that drag at 88 and 75 swaps a second, like a warm one (93, 81, 71). Set `TOUCH_DEV`, `MAXX` and
  `MAXY` to skip the probe.
- During drags the GPU is 64-82 % busy (it was 80-93 before 0041/0042), and the display's swap thread spends 28-56 % of
  each second waiting for the compositor's GPU writes; a present (the host's copy) takes up to 12-17 ms. CoreAnimation
  has two framebuffers and no retire fence on its swaps, so SwapBegin's pacing keeps it from drawing ahead while a
  swap is queued. Patch 0043 can set CA's `CA_FORCE_TRIPLE_BUFFERED_LATENCY`, but CA kept two framebuffers and drags
  ran no faster (r0050), so it was opt-in; since 2026-12-26 it is on by default with the V2 compositor (see "Triple
  buffering is on by default" below).
- Patch 0044: the heavy first pass of a CoreAnimation frame (6-8 full-screen draws without framebuffer fetch, 2.1-4.8 ms
  in sysmem) was meant to get the same timed GMEM promotion. Frames 2.8-7.4 ms of GPU time; drags still 78-80 fps
  (r0051). Since 0041 the compositor's GPU time per frame fell from 8-9 ms to 3-7 ms with drags staying at about
  80 fps, so the compositor's GPU cost is no longer what limits them.
- Patch 0045: the host test written for 0041-0044 showed that 0044 never took effect. The A740 high-tile demotions
  after tile planning sent each promoted pass back to sysmem, so the 1.1-1.9 ms GMEM times r0051's profiles showed
  for that pass came from another path, not from 0044. A promoted pass is now exempt from those demotions. Host
  test: `pm4_a740_test` (all cases, ASan/UBSan clean), with a new case for the A740 timed promotion.
- What limits them now is the display path: iKernel's swap thread presents one frame at a time (wait for the frame's
  GPU writes, then the host's copy into a scanout buffer and its reply), and with KGSL preemption off on this tablet
  (`/sys/class/kgsl/kgsl-3d0/preemption` 0) the copy queues behind the compositor's next frame. The scanout window has
  5-6 buffers, so the copy does not wait for a free one. Next: overlap the presents, or let the compositor's own
  submission write the scanout buffer.
- KGSL preemption cannot be turned on: the kernel takes a write of 1 to `/sys/class/kgsl/kgsl-3d0/preemption` but
  keeps 0 (tested 2026-12-24, restored), so no GPU priority can let the host's copy pass the compositor's frame.
- Stability soak on the 0044 build (2026-12-24, 8 minutes, 570 Notification Centre and Control Centre pulls and page
  swipes): backboardd and SpringBoard kept their pids, no GPU fault or hang in the kernel log, no crash, no failed
  submission, no GPU-write wait timed out, 36,748 frames to the panel. SwapBegin's pacing watchdog (two vblanks)
  fired 0-4 times a second: the swap thread held a swap past 16.7 ms, which is the slow present above.
- iKernel `copy-first` (8ffbe33f, reverted): making backboardd's next GPU submission wait for the host's copy of its
  last swap cut the host's present from 12-17 ms to 5-9 ms at most, but gained no frames and took away the 120 Hz
  ones. Same build (patch 0045), same gestures (2026-12-24): drags 44/71/76 fps on against 47/71/79 off, flings
  70/49/65 against 60/52/78, and gaps of 9 ms or less fell from 27-38% to 1-13%, because the GPU now waits idle
  between each frame and its copy. Patch 0045 booted (r0052, r0053): a 17-draw pass without framebuffer fetch now
  runs in GMEM (2.1 ms), which 0044 alone never did; frames 3.8-5.3 ms of GPU time.
- The way to 120 Hz drags, from the measurements above: the copy into the scanout buffer has to run right after
  each frame on the same GPU queue, with no idle gap. Today the prebuilt Reims library copies (and rotates: iOS's
  framebuffers are 1600x2560 portrait, the panel 2560x1600) into the scanout window's buffers, which xnuhost flips
  with no further copy (`scanout_link`). Skipping the copy would need the display engine to rotate a linear
  framebuffer at scanout; as far as known (not checked on the tablet) the SM8550's display engine rotates only UBWC
  buffers. The other route is a rotating draw at the end of each V2 frame, on backboardd's own KGSL context, into an
  imported scanout buffer, flipped by the swap thread through `scanout_link` with V2's fence as the acquire fence.
  Not started.
- Stability soak on the 0045 build (2026-12-24, 8 minutes, 636 pulls and page swipes): backboardd and SpringBoard
  kept their pids, no GPU fault or hang, no crash, no failed submission, no GPU-write wait timed out, 37,528 frames
  to the panel; the pacing watchdog fired as on 0044.
- Started (step 1 of 4): the GPU host's quarter-turn copy for the compositor's own context,
  `runtime/ikernel-gpuhost/src/rotblit.rs`. Its 354 PM4 words are V2's emitter's own `NM_CMD_BLIT_COPY_TEXTURE`
  with `NM_CMD_FLAG_COPY_ROTATE` (1600x2560 linear BGRA8 into 2560x1600), written to `src/rotblit_words.rs` by
  `gen/rotblit_words.cpp`, which finds the places of the two addresses and the turn by varying them; the test
  `rotblit_matches_emitter` (tests/rotblit.rs) rebuilds the generator against `external/UniXNU-NativeMetal` (or
  `NATIVE_METAL_SRC`) and fails if the words differ. Host-tested only; nothing submits it yet. Next: import the
  panel buffers into the compositor's KGSL context and submit the copy there at SwapEnd (step 2), iKernel's side
  (step 3), boot (step 4).
- Step 2 (GPU host side, host-tested only): `runtime/ikernel-gpuhost/src/panel_copy.rs` keeps three linear
  2560x1600 RGBA8 panel buffers (gralloc, the scanout's allocator), made next to the scanout
  (`IKERNEL_PANEL_COPY=0` makes none; `IKERNEL_PANEL_COPY_TURN=1` turns the other way). Method 22
  (`METHOD_PANEL_COPY`: framebuffer handle, its last write fence, swap time; out: the copy's fence) takes a free
  panel buffer (at most 20 ms, and after its display release fence), imports it into the session once
  (`NativeAdrenoSession::panel_buffer`), and submits the copy on the KGSL context of the frame's last write
  (`panel_copy`, `KgslBackend::submit_words`: a ring of four host IBs outside the client's addresses), then hands
  the flip a KGSL timestamp sync_file (`timestamp_fence`). Any refusal answers an error and shows nothing, so the
  caller shows the frame the old way. Method 22 is for iKernel only: iKernel must not forward it from iOS clients
  (step 3). 152 GPU host lib tests (7 new: ring, refusals, release fences, the frame's context).
- Step 3 (iKernel side, host-tested only): at backboardd's SwapEnd, on CoreAnimation's thread before its next
  frame is submitted, iKernel asks the GPU host for the panel copy (`native_adreno::panel_copy`: the framebuffer's
  BO handle in the client that last wrote it, that write's fence) when the swap's surface is the 1600x2560
  8-bit framebuffer. On success the swap thread waits for the copy's fence instead of the frame's, skips the host's
  present, and gives the swap's retire events at once (the surface is free and the panel has the frame). On any
  refusal the swap goes the old way; an "unsupported" answer turns it off for the process. iKernel refuses
  method 22 from iOS's clients, tunnelled or not. Off switch: `IKERNEL_PANEL_COPY=0` (both iKernel and the GPU
  host read it). 717 iKernel host tests (1 new).
- First boot of steps 2-3 (iKernel 67c9c9d3583c, GPU host 24c6ed8c7dce): the ring made no buffers, because the
  Tab S9's gralloc pads a linear 2560-pixel RGBA8 row to 11264 bytes and the copy was built for 10240; every frame
  went the old way (drags 43/73/75 fps, flings 64/47/81, as before), so the fallback works. The copy's words are now
  built for the 11264-byte rows (one pitch word changed).
- Second boot (GPU host b69581232012): the ring was made, but in the display's process (`--scanout`); each
  NativeAdreno client's session runs in a worker process of its own (`--native-adreno-worker`), which had no ring, so
  the first method 22 answered "unsupported" and iKernel went the old way (drags 47/71/78, flings 66/63/52). The
  display's process now serves its ring on the abstract socket `oneios-panel-copy` to other ikernel-gpuhost
  processes only (the peer's /proc exe must match): a worker takes a free buffer (its dma-buf comes as SCM_RIGHTS,
  already past its release fence), copies on its own KGSL context, and sends the copy's sync_file with the flip;
  buffers a gone worker held are given back. 153 GPU host lib tests (1 new: the socket round trip).
- Third boot (GPU host 804b132e933d): the copy ran (backboardd's worker: two submissions a frame, none failed, no
  timeouts). Drags 47/82/80 fps, flings 53/62/78; gaps of 9 ms or less 39-71% of frames (27-38% before). The panel
  capture showed the colours right but the picture upside down (the dock on the other side from the old present's),
  so the default turn is now three quarters (`IKERNEL_PANEL_COPY_TURN=1`: the other way).
- Fourth boot (iKernel 67c9c9d3583c, GPU host 2331ac1ca844): the panel capture matches the old present's turn and
  colours. Drags 46/80/93 fps, flings 66/61/83 (0045 the old way: 47/71/79 and 60/52/78); gaps of 9 ms or less
  54-66% after the first (cold) drag, 27-38% before. backboardd's worker: 1678 submissions in 10 s, half of them the
  copies, 0 failed.
- Soak of the fourth boot, 8 minutes: 107 rounds, the same processes throughout, no GPU faults, 0 failed submits, 0
  GPU-write timeouts, 38,870 frames to the panel (0045 the old way: 106 rounds, 37,528); the pacing watchdog fired
  211 times (0-4/s, as before).
- Where the rest of the way to 120 Hz is, measured on the fourth boot's binaries:
  - A/B with `NATIVE_METAL_DISABLE_A740_LINEAR_FB_GMEM=1` (0044's promotion off): drags 42/73/67 fps, flings
    51/86/66, against 46/80/93 and 66/61/83 with it on. The promotion stays.
  - iKernel's frame log (`ikernel-log=frames`, one boot): quiet stretches swap every 8-9 ms and show each frame
    6-8 ms later (120 Hz); the heavy middle of a drag swaps every 11-14 ms with each frame shown 21-26 ms later,
    two frames queued behind the GPU. CoreAnimation is held by the frames ahead of it, not by its own CPU work.
  - During a drag the GPU runs at its highest step (719 MHz; floor 550 MHz) and is 71-77% busy. The heaviest
    backboardd passes: the promoted linear GMEM pass (29 draws, 6 tiles, the 16 MiB framebuffer loaded and stored:
    2.07 ms) and an FB-fetch SYSMEM pass (15 draws, 0.88 ms); SpringBoard's frames, the widget renderers and the
    panel copy share the same GPU. Next: less GPU work a frame in those passes.
  - A/B with `NATIVE_METAL_A740_VSC_PROMOTE=1`: drags 46/76/77 fps, flings 72/65/74; no gain, no GPU faults; it
    stays off. The panel copy now times itself on the GPU (the always-on counter around its words, read back when
    its host IB comes round again): `panel copy: N copies, GPU X us each, longest Y us` every 1200 copies.
  - The copy's own GPU time, booted (GPU host built from 5b9a6290): 922-990 us a copy (longest 2.3 ms) over 6000
    copies, about 32 MiB moved per copy. That round: drags 42/90/84 fps, flings 62/94/74 (run-to-run spread is about
    8 fps). A heavy drag frame's GPU work: backboardd 4.6-5.9 ms + the copy about 1 ms + SpringBoard's and the widget
    renderers' frames, about 9 ms of every frame against 8.3 ms at 120 Hz.
  - A/B with `NATIVE_METAL_DISABLE_HW_VSC=0` (hardware binning, off by default on the A740): drags 48/85/77 fps,
    flings 93/71/57, within the run-to-run spread; no GPU faults. Profiles from mid-drag still show the 6-tile linear
    passes (17 and 12 draws, 1.8 and 1.1 ms) as plain GMEM, so one of the emitter's VSC conditions still refuses them.
    Their floor is the full-frame load and store (16 MiB each way, about what the 1 ms panel copy moves). Stays off.
  - Patch 0046's profile (`novsc=N`), booted: in backboardd's drag frames every GMEM pass is one tile (`novsc=2`)
    but one, the 6-tile framebuffer-fetch pass (`novsc=4`: FB-fetch binning was A750-only). Patch 0047 lets it bin
    (`NATIVE_METAL_A740_FB_VSC=1` with `NATIVE_METAL_DISABLE_HW_VSC=0`): booted, the pass ran as GMEM+VSC with no GPU
    faults, but took the same time (12 draws: 1.09 ms, was 1.11; 9 draws 0.88 ms) and gestures were within the
    spread (drags 48/81/87, flings 66/91/73). The pass is bound by its full-frame load and store, so 0047 stays opt-in.
    The remaining large cost is bandwidth: two full-frame linear load+store passes and the copy, about 3 ms a frame.
  - What is left is a compressed (UBWC) framebuffer for backboardd, now possible because the panel copy, not the
    display engine, reads it. Pieces, none started: iKernel answers `hw.unixnu_dpu_ubwc_scanout` (V2 then gives
    backboardd's CAMetalLayer surfaces a UBWC4 companion, `NativeAdrenoMetalV2.mm` `geomUbwcScanoutEligible`); the
    GPU host accepts `UBW4` metadata for that surface alone (it refuses all UBWC today, `native_adreno_link.rs`);
    the copy reads a UBWC source (rotblit words with the flag buffer); the old present path and panel captures read
    the companion. Rotating at scanout instead is unlikely: the DPU's inline rotation is documented for UBWC YUV only
    (not checked on the tablet).
    The A740 UBWC4 layout of backboardd's 1600x2560 BGRA8 framebuffer (`nm_a740_compute_ubwc4_layout`, host-run):
    pitch 6400 (the linear pitch), flags first (81,920 bytes, flag pitch 128), pixels at +81,920, 16,465,920 bytes in
    all, 80 KiB over the linear 16,384,000. So iKernel can allocate those surfaces 80 KiB larger and V2 compresses
    them in place (its `fitsInPlace` branch, today gated on a WindowServer DPU check that iOS never passes), with no
    companion surface; every linear reader of the surface (the old present path, the panel captures) must then go
    through the copy.
  - Compressed framebuffer, built (opt-in: `ikernel-native-metal-env=NM_V2_PANEL_UBWC=1`): iKernel answers
    `hw.unixnu_dpu_ubwc_scanout` 2 and sizes 1600x2560 BGRA surfaces 80 KiB larger; V2 (patch 0048) draws
    backboardd's framebuffer compressed in place; the GPU host takes V2's `UBW4` metadata for exactly that layout while
    a panel ring runs and copies it with the emitter's compressed-source words (`rotblit_words::WORDS_UBWC`, flags at
    the surface, pixels at +81,920). With the copy off the old present path would read compressed bytes, so the
    switch is only for boots with the copy on.
  - Booted (iKernel 6184085724bb, GPU host 19f27c8e4b32, V2 0048), same build off then on (pulls-p13-off,
    pulls-p14-ubwc): drags 47/82/87 -> 47/85/90 fps, flings 73/60/87 -> 93/113/89, the compositor's fence wait 2.95
    -> 2.22 ms a submit, the panel copy 0.95 -> 0.66 ms; panel captures correct in portrait. In landscape the panel
    kept the last portrait frame (pulls-p12-ubwc): the turned copy out of the landscape shadow refused a UBWC target.
    Patch 0049 allows it under the same switch.

### The compressed framebuffer is on by default; landscape fixed (2026-12-24, booted on the Tab S9)

- Landscape with `NM_V2_PANEL_UBWC=1` froze on the last portrait frame even with patch 0049: iOS's log
  (pulls-p15-ubwc-land) showed every landscape frame refused by V2's planner before the emitter saw it,
  `Emit(UnsupportedFeature) (BlitCopyTexture rotate=3 copy=2560x1600 src=2560x1600 dst=(lay=1 1600x2560))`. Patch 0050
  lets the planner plan the turned copy into the UBWC framebuffer (under the same switch) and compare the target's size
  turned; the emitter sizes a UBWC target without metadata by its turned shape. Booted (pulls-p16-ubwc-land): the
  panel capture after the turn is the landscape Home Screen, widgets, icons and dock correct (the banded glass widget
  is the one Reims also shows).
- The slow gestures of the landscape boots (p15 drags 30/53/56, p16 32/50/50) were not the compression: the same
  turn and back with it off (p17-off-rot) gave drags 28/51/45, flings 54/57/59. iOS's screenshot after the step back
  to portrait is still landscape, so those runs swiped portrait gestures on a landscape Home Screen and paid V2's turned
  copy (BLIT_CTEX 2560x1600, 854 us) each frame. The portrait A/B (p13 off, p14 on) stands.
- xnuhost now gives iOS `NM_V2_PANEL_UBWC=1` whenever `ikernel-native-adreno` and `ikernel-native-adreno-compositor`
  are on and `ikernel-native-metal-env` does not name it (`default_panel_ubwc`, `runtime/xnuhost/src/ikernel_host/options.rs`;
  test `the_v2_compositor_gets_the_compressed_framebuffer_unless_turned_off`). Off switch:
  `ikernel-native-metal-env=NM_V2_PANEL_UBWC=0`. Booted with no env setting (pulls-p18-default): the panel copy 650-659 us
  (compressed), drags 47/100/95 fps, flings 73/97/72, no kgsl faults.

### iKernel: a guest close no longer trips Android's fd ownership check (2026-12-24)

- A boot (pulls-p19-frames) ended 10 s after unlock: `fdsan: attempted to close file descriptor 26, expected to be
  unowned, actually owned by DIR*`, then `launchd ended (signal 6)` and the session closed (the way back to One UI
  worked). Guest `close`, `close_nocancel` and `guarded_close_np` went through bionic's `close`, which aborts the
  process when the number belongs to a `DIR`, a `FILE` or a Rust `File` of ours; Darwin has no such rule, and iOS
  closes by number (for one, a forked child closing what it inherited while a parent thread was reading a directory).
- Fix: `guest_close` in `runtime/ikernel/src/bsd.rs` makes the Linux system call itself. Host-tested: runtime/ikernel
  717 passed.
- Frame log of a drag (pulls-p20-frames, `ikernel-log=frames`; each entry is ms since the last SwapEnd + ms to the
  glass): most frames `8+1`/`9+2` (120 Hz); the late ones are `16+2`/`17+1`, a whole missed vsync before SwapEnd with
  the glass 1-2 ms after, so they come from iOS's CPU side (the compositor or SpringBoard), not the GPU or the panel
  copy. Seconds with heavy frames show `<` (queued behind the previous frame) and 6-15 ms to the glass.
- Booted (pulls-p21-close, iKernel c6d46ec798a3 with the fix, V2 0050, compressed framebuffer by default): a 15-minute
  soak (198 rounds of Notification Centre and Control Centre pulls and page swipes) kept the same SpringBoard and
  backboardd, 0 GPU faults, 0 swap timeouts, 0 failed submits, 65k GPU write waits with 0 timed out.
- That boot's own drag numbers (20 fps) were not the build: the session was in landscape (the sensor; iOS's screenshot
  is 2560x1600) with the Camera app's location prompt up, and the script swipes in portrait. The gesture set now holds
  portrait through `orientation.request` (1) while it measures and gives it back (0) after. Rerun on the same session,
  warm after the soak: drags 81/114/116 fps (93% of frames within 9 ms), flings 108/98/108.
- Drags after 20 s idle (pulls-p22-idle, `ikernel-log=frames`): 46-48 fps against 115 warm, with the GPU at its top
  clock (719 MHz) from the first sample. The frame log puts the loss before SwapEnd: gaps of 13-45 ms between swaps
  (warm: 8-9) with the glass 5-6 ms after each, so iOS hands frames over late after idle; the GPU and the panel copy
  keep up. The gesture gap script now also prints the frames inside the gesture (gaps under 100 ms), since a window's
  first and last log lines carry the idle screen's one-a-second frames.
- Part of that was the test's own touch: the injector (the `oneios-tool phone inject` script) paced moves with
  sleeps, and after idle Android's clocked-down CPUs woke it up to 40 ms late, so iKernel's touch line showed half the
  moves within 1 ms of the one before and gaps up to 50 ms (by the events' own times). Spinning on `EPOCHREALTIME`
  instead, the moves arrive evenly (longest gap 8.9 ms) and the same drags after 20 s idle ran 78 and 61 fps (were
  46-48); 5-11% of their frames still take 34-100 ms, before SwapEnd. A finger is paced by the touch IC, not by a
  script. `oneios-tool phone inject` now spins the last 20 ms of each pause (`PACE`,
  `tools/oneios-tool/crates/oneios-phone/src/session.rs`). Host-tested: oneios-phone 299 passed; the one failure,
  `the_committed_devices_json_matches_the_table`, comes from the upstream merge d0afb848 and is not this change.
- CPU profile of a warm drag (simpleperf on the tablet, `-p` SpringBoard and backboardd, 3 s, 2 kHz; the profiler
  itself slowed the drag to 75 fps): 4180 samples. backboardd's iOS frameworks (CoreAnimation in the dyld shared
  cache) 30%, iKernel's threads running shared-cache code 17%, V2's own code in backboardd 12.6% with no hot spot (the
  hottest address 2% of it), backboardd's kernel time 9% (try_to_wake_up 28% of that, futex and unix-socket wakes,
  Samsung's DEFEX syscall hook 9%), iKernel's own code 4%, SpringBoard 8% in all. The late frames are CoreAnimation's
  CPU work on this port: no single V2 or iKernel path dominates.

### Every program on V2 (`ikernel-native-adreno-apps=*`, 2026-12-24, booted on the Tab S9, pulls-p25-allv2)

- The banded glass widget (the empty one beside the calendar) draws the same with every program on V2, the widget
  renderer (`WidgetRenderer_Default`) and `WeatherWidget` included, as it does with them on Reims: its bands are in
  the content it is given, not a fault of either GPU path. (The first two tries, p23 and p24, set the apps line by
  hand; the boot script rewrites it, so they ran the default two apps. `APPS=1` in the script sets it.)
- Not ready as a mode: the scanout's mean 45.2 fps with 31 of 63 seconds under 30 fps, and iOS's own screenshot
  (power + volume up) comes out as tiled or compressed pixels read as rows, where the default session's screenshots
  are correct with the compressed framebuffer on. The default (the compositor, Calculator and the wallpaper on V2)
  stays.

### Screenshots garbled with the compressed framebuffer (2026-12-24, the Tab S9)

- Since the compressed framebuffer became the default (dd9d1b6c), iOS's portrait screenshots came out as compressed
  bytes read as rows (pulls-p18-default `home.png`); landscape ones (2560x1600) were correct. With it off
  (`NM_V2_PANEL_UBWC=0`, pulls-p26-allv2-noubwc) the portrait screenshot is correct. A screenshot's surface has the
  display framebuffer's shape (1600x2560 BGRA, 6400-byte rows): iKernel sized it for the compressed layout too, and V2 in
  backboardd compressed it in place.
- Fix: iKernel sizes a surface for the compressed layout only in backboardd, the display framebuffers' creator
  (`native_adreno::panel_ubwc_here`, set at each exec). Host-tested: runtime/ikernel 717 passed.
- Booted (pulls-p27-shotfix, iKernel 2d5607fd5859, default settings): the portrait screenshot is correct and the panel
  copy stays compressed (656-671 us). Gestures right after the boot: in-gesture drags 59/94/102 fps, flings 110/110 fps.

### Landscape: a dozen turned copies a frame (2026-12-24, the Tab S9)

- Landscape measured with landscape held (`orientation.request` 3) and the pulls from landscape's top edge (the panel's
  right edge): Notification Centre drags 31-41 fps, flings 43-54 fps, against about 115 in portrait. The pass profile
  of a landscape frame: 13.6-15 ms of GPU, 8.6-10.1 ms of it in 12-13 full-screen turned copies (0.7-0.8 ms each) of
  the landscape shadow into the panel. Patch 0038 copied before every render pass that does not draw into the shadow,
  in case a draw of it samples the shadow; CoreAnimation begins about a dozen such passes a frame (its blurs' own).
- With those copies off for a measurement (`NM_V2_ROT_PHYS_READS=0`, which draws the glass wrong; pulls-p28-nophys):
  drags 44-66 fps, flings 66-68. The frame log (pulls-p29-landframes) puts landscape frames 20-30 ms apart before
  SwapEnd with the glass 1-2 ms after; backboardd's CPU (simpleperf) is under one core with no hot spot.
- Patch 0051: the copy waits for a draw that samples the shadow and goes just before that draw's pass. Host-tested:
  metal-plan 51 passed (a new test puts the copy before the open pass). Not booted yet.
- Booted (pulls-p30-lazycopy, V2 addon b6d95c11916d with 0051): landscape drags 29/41/44 fps, flings 49/59/51, about
  the same as before. The pass profile still has 7-11 turned copies a frame (GPU 8.2-14 ms, 4.9-8.6 ms of it copies):
  CoreAnimation really samples its target that often in landscape (its glass and blur backdrops), with draws into it
  in between. Portrait, same boot: drags 50/95/91, flings 107/100/104 (cold, as p27). 0051 stays: it drops the copies
  no draw needs. What is left: each copy turns the whole screen; only what was drawn since the last copy needs it, or,
  deeper, drawing landscape frames turned straight into the panel surface (vertex positions, viewport and scissor
  turned) so no shadow and no copy exist, as Apple's GPUs do for a texture's `rotation`.
- Measured (pulls-p31-dirty, patch 0052, iOS log through `oneios-tool phone pull-log --native`): over 6720 landscape
  turned copies, 70 % of the screen on average was drawn between two copies, and 70 % of the copies followed a whole
  redraw (`rotated shadow: 6720 copies, 70.3% of the screen drawn between copies on average, 4697 whole`). Copying
  only the box drawn would save under a third of the copies' time, so it is not worth its risk. Landscape at 120 Hz
  needs the copies gone: landscape frames drawn turned straight into the panel surface (vertex positions turned in
  each vertex shader's end, viewport, scissor, clears and copies out of the target turned), as Apple's GPUs honour a
  texture's `rotation`. That is a larger change to V2's compiler and planner. Landscape drags on that boot: 27/44/45
  fps, flings 45/60/53.
- Patch 0053 (`NM_V2_ROT_DIRECT=1`, off by default): landscape passes drawn turned straight into the portrait panel
  surface, so no shadow copies. Not built or booted yet.
- Booted 0053 (pulls-p32-direct, `NM_V2_ROT_DIRECT=1`): passes drawn turned into the panel and 64+ turned pipelines
  made; landscape drags 113 fps, flings 100-117 (against 27-45 and 45-60 with the shadow copies). The landscape
  Home Screen came out upside down. With `NM_V2_ROT_DIRECT_SWAP=1` (pulls-p33-direct-swap) it is upright (drags
  103-104, flings 102-110), but only the left 1600 columns were drawn: the pass kept CoreAnimation's landscape render
  area (`renderTargetWidth/Height`), so it covered 1600x1600. Patch 0054 turns the render area, 0055 makes TURN_B the
  default. Still opt-in.
- Booted 0055 (pulls-p34-direct-area, `NM_V2_ROT_DIRECT=1`): the landscape panel capture matches the shadow path's
  (Home Screen, widgets, dock), and landscape Control Centre draws its glass right (`panel-rot-cc`). Landscape
  Notification Centre drags 63/114/110 fps, flings 112/114/111 (27-45 and 45-60 with the copies); portrait on the same
  boot drags 77/108/111, flings 115/110/106. Patch 0056 makes it the default; `NM_V2_ROT_DIRECT=0` is the off switch.
- Booted the default (pulls-p35-default, V2 0056, no switch): the landscape panel capture is right; landscape
  drags 65/104/99 fps, flings 99/110/104; portrait drags 53/95/94, flings 106/108/106 (cold, right after the boot;
  the first gesture of each set is the slow one, as before).
  Landscape Notification Centre on the same boot, captured mid-pull (`panel-rot-nc`): upright, glass edge right.
- Every program on V2 again (pulls-p36-allv2, `ikernel-native-adreno-apps=*`, iKernel 2d5607fd5859, V2 0056):
  iOS's screenshots are now right in portrait and landscape (the panel_ubwc_here fix), and gestures match the
  default session: landscape Notification Centre drags 52/101/101 fps, flings 112/102/108; portrait drags 61/103/93,
  flings 106/105/110. The scanout's whole-session mean (44.9 fps) counts the idle Home Screen's one frame a second,
  so it is no measure of speed; the in-gesture numbers are. The mode stays opt-in.

### The slow first second of a gesture (2026-12-24, the Tab S9)

**Resolved (2026-12-25): not a fault; the bench measured from the wrong moment.** An injected touch (`touch.sh` over
adb) reaches the panel 1-1.4 s after the command starts, and the benches counted from the command. Before the touch,
the Home Screen draws every 75-125 ms on its own: a widget animating (WidgetRenderer commits to backboardd at that
rate; a real iPad does the same). With the touch events and the KMS commit times on the same clock (both
CLOCK_MONOTONIC), the first frame follows touch-down by 30-75 ms (172 ms for a Notification Centre pull),
and a page swipe or fling after a 5 s pause runs at 116-118 fps from its start. The earlier drag figures in this file
(the first drag of each set at 52-77 fps) carry the same error: up to a second of idle widget frames counted as the
gesture. The bench (`gaps.sh`) now takes its window from the touch events themselves (getevent): from the first
event to the last, then the animation after the lift until the first gap of 100 ms. The notes below are kept for the
trail.

- Any gesture after a pause of 2 s or more (Notification Centre, Control Centre, Home Screen pages) runs its first
  second at one frame every 62-128 ms, then snaps to 8 ms (pulls-p37-frames, `ikernel-log=frames`:
  `frames: 14 swaps in 1005 ms ... 51+9 30+3 86+9 86+3 64+2 ...`). The gap is before SwapEnd (iOS's side); the
  glass follows in 2-12 ms. Ruled out on the tablet: the touch events (getevent: one every 8 ms from the start; iKernel's
  `touches:` line: 122 moves a second, longest gap 12.7 ms), the GPU clock (719 MHz throughout), the CPU (clocks at the
  top within 0.5 s, SpringBoard's main thread on the prime core with `uclamp.min` 896), timer slack (1 ns on every
  SpringBoard and backboardd thread).
- In that second the system is mostly idle (51% idle, backboardd under 6% of the CPU), SpringBoard's main thread is
  off the CPU 72% of the time in a futex under iKernel's Mach IPC, and it wakes one backboardd thread about 1150 times
  (simpleperf `sched:sched_wakeup`): many synchronous messages to backboardd for each frame.
- A lasting tool for that: with `ikernel-log=frames` each process names, once a second, the Mach messages it queued
  when they were 500 or more, its busiest five by message id and receiving pid
  (`ipc: PATH queued N messages in MS ms; busiest (id to pid x count): ...`; `ipc.rs` `sent_note`). Host-tested:
  runtime/ikernel 717 passed.
- The gesture scripts' touch injector spins between moves and took a whole core, often the prime one: pinned to the
  little cores (`taskset 7`), warm portrait drags read 114-116 fps (were 93-103 on the same session), flings 107-116.
- With the counter on (pulls-p38-ipcids): SpringBoard queues about 5000 messages a second to backboardd (id 40002)
  in the slow second and in the fast ones alike, so its commits keep coming; backboardd's render loop is what runs
  slow. Its timer-woken thread fires 36 times in the first second of a long swipe and 146 in the third (simpleperf
  `sched:sched_wakeup` over one 4 s swipe), and frames come 9 or 15 refreshes apart (75 or 125 ms) until it switches.
  iKernel's timers are not the cause: mk_timer and kevent timers fire at their deadlines (leeway is ignored). It is
  CoreAnimation's own rate choice after a pause.
- `ikernel-vsync=0` (no `CA_DISABLE_APT=1`; pulls-p39-novsync): every gesture is held at 60 Hz (drags 53-60 fps) and
  the slow first second is still there (60-104 ms frames, then 16 ms). `CA_DISABLE_APT=1` stays. What is left is how a
  real iPad raises its rate at a touch: its digitizer reaches backboardd through MultitouchSupport, while iKernel posts
  IOHID digitizer events directly; the touch-driven raise to the top rate may hang on the first path. Not fixed yet.
- CoreAnimation's own switches, given to iOS's programs through `ikernel-native-metal-env` (a boot each, the 5 s
  pause test): `CA_DISABLE_DISPLAY_IDLE=1` (p40), `CA_FORCE_120HZ=1` with `CA_VELOCITY_FRAME_RATE_UNCONSTRAINED=1`
  (p41), `CA_NO_FENCING=1` (p42): the first second after a pause is the same in each (62-129 ms frames, then 8 ms).
  `CA_PRINT_FRAME_RATE_ARBITRATION=1` (p43) prints to backboardd's stderr, which a session does not keep. In the slow
  second backboardd submits GPU work only every 54-93 ms and the GPU host answers its waits in 0.5-2 ms (14 ms at
  most), so the GPU path keeps up: the render loop itself waits.
- The Notification Centre drag, measured from the touch (p43b, three runs each): portrait 105/112/112 fps, landscape
  97/111/111 fps, 3-10 frames over 17 ms a drag. A scheduler trace of a warm drag: SpringBoard's main thread is the
  busiest thread (64-72% of a CPU in each 100 ms, about 6 ms a frame), and it ran only on cpus 3, 4 and 6, never the
  prime cpu7 (its mask read `0-4,6`). iKernel's home cores (`home_cores.rs`) take the slow cores out of that thread's
  mask for at most 80 ms after a touch and then give its own mask back; the kernel cuts a new mask to the cores active
  at that moment, and Qualcomm's core control parks idle big cores. The give-back falls at the compositor's first
  frame of a touch, just after an idle spell, so the parked cores were lost for the rest of the session. Fix: the
  give-back reads the mask back, and while cores of its own mask are missing the watcher retries once a second (only
  while the mask is still the give-back's: a change by anybody else stands), logging
  `home-cores: SpringBoard's cores are whole again ...` when it takes. Host-tested (718 iKernel tests); not booted
  yet (the tablet was at 23%, under the battery safeguard).
- Turning the UI uclamp boost off (`IKERNEL_UI_UCLAMP=0`, p44) is worse: a paused page swipe 94 fps (116 with it), a
  paused Notification Centre pull 93 (102), drags 102-107. The boost stays.
- A freed buffer no longer waits for the GPU (`ikernel-gpuhost` `native_adreno_kgsl.rs`, `free_bo`). It waited for
  every context's latest submission to retire (`ensure_idle`), on the request thread, with backboardd's calling
  thread blocked meanwhile: 14 such waits in a 2 s Notification Centre drag, up to 5.5 ms each, two of them just before
  23 ms frames. Now the free notes each context's latest timestamp and holds the GPU object and its host mapping
  (`PendingFree`); it goes when those timestamps have retired, read without waiting (`IOCTL_KGSL_READTIMESTAMP`) at
  the next free and at every submit. It still waits for a held buffer whose GPU address a new mapping reuses (KGSL
  and the host mapping both need the range), for all of them past 256 MiB held, and at a drain. Host-tested (157
  ikernel-gpuhost tests, `a_free_holds_for_the_latest_work_of_each_context`,
  `a_held_buffer_blocks_only_a_mapping_over_its_range`); not booted yet.
- Booted both fixes (p46-cores-free, 2026-12-25: iKernel a48f36c03fe9 from ea0569bb, V2 addon 0056). SpringBoard's
  main thread reads `Cpus_allowed_list: 0-7` in the session (it read `0-4,6` before); no error from the held frees
  (`cannot`/`EBUSY`: 0) through the home, Control Centre and Notification Centre screenshots and both gesture sets.
  With the finger on the glass (`gaps.sh` now splits at the lift): Notification Centre drags 113/117/116 fps portrait
  and 113/116/116 landscape with 0-2 frames over 17 ms, flings 113-120. After the lift the settle animation draws
  every 8 ms for about 260 ms, then 17, 31, 42 ms as it slows: iOS lowers the rate for slow or still content (as
  ProMotion does), and the panel at rest at the end of a drag draws every 25-42 ms. Those are not hitches; the "after
  lift" means (88-105 fps) count them.
- Repeat run of the same build (p47-repeat, 2026-12-25, nothing restaged): boot, unlock and both gesture sets with
  no error (`cannot`/`EBUSY`: 0). With the finger on the glass, Notification Centre drags 120/117/117 fps portrait
  and 109/118/117 landscape, with 0 frames over 17 ms in five of the six; flings 111-120. The first drag of each
  set is the slow one (portrait: 141 ms to the first frame; landscape: 3 frames over 17 ms), the later ones are not.
  SpringBoard's main thread read `0-4,6-7`: the prime core is in its mask.
- Traced the first and a second landscape Notification Centre drag (p48-trace, 2026-12-25, same build, a
  system-wide scheduler trace over each, touch tools on the little cores). The first drag was not slow this time
  (first frame 14 ms after touch-down; 108 fps cold, 111 warm under the trace, which itself costs a few fps), so the
  slow first drags of p46/p47 do not reproduce and are not a fixed first-use cost. No compositor thread waited long
  for a CPU: the worst wake-to-run delay was 6 ms for backboardd's busiest thread and 5-15 ms (once or twice per
  drag) for SpringBoard's main thread, which ran 57-72% of one core through the drag. The frames over 17 ms are
  work inside those threads, not the scheduler.
- The GPU host gives held buffers back with one retired-timestamp read per context on each submit, instead of one
  read per held buffer and context (each of which also walked the whole fence table), frees what has retired oldest
  first, and waits, oldest first, only for what must go (an address about to be mapped again, or past 256 MiB held).
  p48-trace had caught the GPU host's main thread running 23 ms inside one 47 ms frame; this is per-submit work on
  that thread. Host tests: 170 pass (`rotblit` fails the same way without the change: the WSL V2 header lacks
  `NM_CMD_FLAG_COPY_ROTATE_SHIFT`). Not booted yet.
- Booted the free-reaping GPU host (p49, 2026-12-25, gpuhost b19a528bafe8, iKernel and V2 add-on unchanged): boot,
  unlock and both gesture sets with no error and no host refusal. With the finger on the glass, drags 118/117/116 fps
  portrait and 112/116/116 landscape, 0 frames over 17 ms in four of the six; flings 113-121. That is level with
  p47 (120/117/117, 109/118/117) within run-to-run spread: the change costs nothing and its gain does not show at
  this resolution. The first portrait drag after the Notification Centre pull again waited 115 ms for its first frame
  (p47: 141 ms, p46: 3 ms), the later ones 0-1 ms. SoC 57.6 C.
- Still-screen gestures (p50, 2026-12-25, same build as p49): each Notification Centre flick and drag started after
  4 s of a still screen. First frame 11-75 ms after touch-down (flicks 75/11/29, drags 38/66/44), then drags at
  111-113 fps with the finger down. The 115-141 ms first frames of p47/p49 came from the same still-screen start, and
  the 0-1 ms ones from gestures that began while the previous close animation was still drawing. CPU and GPU boosts
  are not the wait: the CPU boost reaches the display threads 0.2 ms into each burst (`first-display-us=193-226`,
  the whole scan 27-46 ms) and the GPU floor is set on touch-down. What is left is iPadOS recognising the pan
  (the scripted finger moves about 0.9 px per ms) and its first frame of work; a guess until a slower and a faster
  scripted pull are compared. 0 errors, 0 host refusals.
- Named the p50 profiles (SpringBoard and backboardd over a landscape Notification Centre drag): simpleperf's
  `dso,symbol` lines of the dyld cache subcaches turned into cache addresses (each subcache maps at its file offset:
  `.01` at 0x180400000, `.03` at 0x188400000, `.38` at 0x228400000) and named with `oneios-tool sym --slide 0`
  (the index in `out/dsc-index` matches the tablet's cache, UUID 432560b2...). The busiest SpringBoard entry is one
  ImageIO routine (about 6% of samples, return addresses inside one loop), then libobjc (retain/release, message
  sends); backboardd's are CoreGraphics and ImageIO code with no public name. These were call-graph recordings, so
  the figures include callees; a self-time profile is next. None of the named time is in our GPU host or iKernel
  code (`/data/runtime/bin/ikernel` 0.2%, the kernel about 3%).
- Self-time profiles (p51, 2026-12-25, landscape Notification Centre drag, same build): SpringBoard's own time is in
  the iOS libraries of the dyld cache (32% in its top 200 entries) and only 1.1% in iKernel, 3.9% in the kernel.
  backboardd: 21% the dyld cache, 11.7% the kernel (`try_to_wake_up` 4.1%, `task_defex_enforce` 1.3%, futex and
  socket wakeups: the cost of waking threads, much of it iKernel's Mach messaging), 2.5% the V2 add-on
  (NativeAdrenoMetal), 1.7% iKernel. The GPU host's counters for backboardd (client 8157) show about half the
  submits with no client command buffer: those are the host's own panel copies (`panel_copy`, one quarter-turn
  copy per frame, counted by `count_submit`), not empty client calls. The slow frames are not in the GPU path: the
  V2 add-on and the GPU host are a few percent of the compositor's time.
- Who wakes whom over the warm landscape drag of p48-trace (5 s, about 600 frames): per frame the frame path is
  backboardd's render thread -> the GPU host's per-client worker (`native-adreno-w`) -> the display process's
  `panel-copy-conn` (the panel ring's take and flip) -> the worker -> backboardd, about one wake per hop per frame
  (707, 684, 572, 364 wakes), plus SpringBoard's main thread -> backboardd (735, Core Animation commits). iKernel's
  Mach wakes are already batched after the lock and skipped with no waiter (`ipc.rs` `WakeBatch`). At a few
  microseconds per wake this is about 1-2% of a core and well under a millisecond of latency per frame: not where
  the slow frames come from, so iKernel's messaging is left as it is.
- Fresh GPU buffers no longer fault in their pages on the frame path (2026-12-25, booted on the Tab S9, p52-p56).
  A call-graph profile of the GPU host over a landscape Notification Centre drag (`simpleperf record -p` on the
  host, split by thread with `--comms`) put about half of the thread serving backboardd in
  `kgsl_ioctl_gpuobj_import`: each buffer is a fresh memfd, and KGSL's import (`get_user_pages`) allocated and
  zeroed every 16 KiB page one fault at a time; freeing a buffer then freed all its pages again in the delayed
  `munmap` (about 12%). backboardd allocates about 25 buffers of 1 MiB or more a second while a sheet moves, a new
  size on nearly every frame (22.6, 23.9, 25.1 ... 31.4 MiB). Changes in `runtime/ikernel-gpuhost`:
  `src/backing_pool.rs` keeps fresh memfds of the sizes asked for lately ready, filled with one `fallocate` on a
  thread of its own (`backing-pool`): never a freed buffer's memory, as many of a size as were asked for in the last
  second (at most 6, 8 sizes, 160 MiB in all), everything given back after 10 s without a buffer. Buffers of 1 MiB
  or more round up to size classes an eighth of the next power of two apart (`backing_class`, so those eight sizes
  are three classes); the CPU view the client maps is the larger backing, the GPU mapping stays the buffer's size.
  A freed buffer keeps its memfd open until its mapping is gone, then the pool's thread closes it, so its pages are
  freed there. `IKERNEL_GPU_BACKING_POOL=0` turns it all off (exact sizes, made on the spot). The client's summary
  line now ends `ready backings N taken, M made on the spot (session), kept: 32.0 MiB x3, ...`. Results: ready
  backings for 23% of the large buffers with exact sizes (p53), 32% with per-second counts (p54), 63-68% with size
  classes (p55, p56); `munmap` on the client thread 12% -> 3.4%, the page freeing (`shmem_evict_inode`) now on
  `backing-pool`. Gestures unchanged at 105-120 fps (p56: portrait drags 111/115/116, landscape 110/118/111), 0
  errors, 0 host refusals, battery 29.8 C. Still on the frame path: the import of the 32-37% of buffers that found
  none ready (the steady demand passes the 160 MiB cap), and the import's per-page pinning itself. The real fix is
  in V2: it allocates these transient textures afresh on every gesture.
- V2 patch 0057, texture pool size classes (2026-12-25, booted on the Tab S9, p57): V2's owned-texture pool reused
  a freed texture only for a request up to 2 MiB larger and, for Private UBWC ones with no CPU view, only of the
  exact size; during a sheet animation backboardd asks for a render target a little taller every frame, so a freed
  one never fit. In the compositor, pool-eligible textures are now allocated rounded up to a class an eighth of the
  next power of two apart, a pooled texture of the request's class serves it (no-CPU UBWC included: flag init and
  colour clear on the GPU timeline), and `metal-plan` colour-clears a single-slice UBWC texture in a larger BO like
  an exact-size one. `NM_V2_TEX_POOL_CLASSES=0` turns it off. p57 against p56: backboardd's buffers of 1 MiB or more
  503 -> 396 a session (the GPU host's `ready backings` counts), 0 errors, 0 host refusals, no GPU faults; the
  landscape Home Screen and Notification Centre draw as before (the grey bands of the landscape weather widget and
  the dock's vertical seams are the same in p36's shot). Gestures within run-to-run noise (portrait drags
  114/113/117, landscape 109/115/115 fps). The GPU host's import cost per new buffer is unchanged.
- V2 patch 0058 (2026-12-25, booted on the Tab S9, p58): the compositor's texture pool holds 256 MiB and 128
  textures on iOS with size classes on (was 128 MiB and 64), and `NM_V2_LOG_BO_POOL=1` (through
  `ikernel-native-metal-env`) logs texture pool misses to iOS's log (`nmv2-texpool miss#`). backboardd's buffers of
  1 MiB or more 396 -> 277 a session, pool hits/misses 266/255, gestures 110-122 fps, 0 errors. Read the log of a
  Tab S9 session by copying `private/var/db/uuidtext`, `diagnostics/timesync` and the session's
  `diagnostics/Persist` and `Special` files out of `ikernel-root` into a folder `db/` and running
  `oneios-tool ioslog show FOLDER` (`phone pull-log` expects the S24's Data image). The miss log showed the pool a
  third full at every miss: the misses were RGBA16Float UBWC render targets with no CPU view that grow every frame
  while a sheet opens (10.5, 14.7, 16.8, 21, 25 MiB ...).
- V2 patch 0059 (2026-12-25, booted on the Tab S9, p59): in the compositor a texture takes the smallest idle pooled
  texture up to twice its size (under the 32 MiB cap; a Private UBWC one never a whole multiple of its layout, which
  `metal-plan` would read as an array and not clear). p59 against p58: backboardd's pool hits/misses 377/170 (were
  266/255), buffers of 1 MiB or more 193 a session (277; 503 before 0057), the GPU host's fence waits for backboardd
  1.4 s in 10 s with a 12.8 ms longest (4.8 s, 17.5 ms). Portrait Notification Centre drags 119/119/120 fps with no
  frame over 17 ms (110/114/118), landscape drags 106/115/116, flings 106-118; 0 errors, 0 host refusals, 0 GPU
  faults. The landscape Home Screen and a landscape edge swipe draw as before.
- V2 patch 0060 (2026-12-25, booted on the Tab S9, p60 and p60b): in the compositor, Private UBWC render targets
  with no CPU view of 8 MiB and up get a 32 MiB BO and take any idle one up to it. p59's remaining misses were these
  (an 8-16 MiB request found only 32 MiB idle ones, or a growing sheet outgrew every idle one). backboardd's pool
  hits/misses 484/131 (377/170), buffers of 1 MiB or more about 131-134 a session (193). p60b: portrait drags
  114/118/114 fps and flings 120, landscape drags 110/118/116 and flings 120/116/114; 0 errors, 0 refusals, 0 GPU
  faults. p60's landscape flings (78/34/47, 5-11 frames each) did not repeat in p60b: noise of the scripted fling.
  The landscape Today View's full-screen blur, drawn into reused 32 MiB textures, draws clean.

### Triple buffering is on by default (2026-12-26, booted on the Tab S9)

- xnuhost now gives iOS `NM_V2_CA_TRIPLE_BUFFER=1` (V2 patch 0043, CoreAnimation's
  `CA_FORCE_TRIPLE_BUFFERED_LATENCY`) whenever `ikernel-native-adreno` and `ikernel-native-adreno-compositor` are on
  and `ikernel-native-metal-env` does not name it (`default_ca_triple_buffer`,
  `runtime/xnuhost/src/ikernel_host/options.rs`; test `the_v2_compositor_gets_triple_buffering_unless_turned_off`).
  Off switch: `ikernel-native-metal-env=NM_V2_CA_TRIPLE_BUFFER=0`.
- Why now: on the v0.1.117 runtime (iPadOS 24C69, p60 add-on) the GPU ran at 719 MHz but only 24-75 % busy during
  Notification Centre drags, and backboardd's Metal work was 1.5 ms of a 33.9 ms frame (the V2 CPU profile,
  `/tmp/nm_cpuprof_trigger_PID`): frames waited on the two framebuffers, not on the GPU. Since patches 0059/0060 cut
  the compositor's buffer churn, a third framebuffer lets it draw ahead.
- A/B on the tablet, each boot measured after the first frame (the portrait bench, then two 2 s Notification Centre
  drags; busy seconds only):

  | Boot | Portrait bench busy fps | >20 ms gaps | NC drag busy fps |
  |---|---|---|---|
  | baseline | 91.3 | 91 | 70.3 |
  | baseline, again | 62.6 | 305 | 45.7 |
  | `NATIVE_METAL_SCHEDULED_PRESENT=1` | 73.4 | 137 | 81.8 |
  | `NM_V2_CA_TRIPLE_BUFFER=1` | 92.4 | 85 | 81.9 |
  | `NM_V2_CA_TRIPLE_BUFFER=1`, again | 85.9 | 144 | 98.9 |
  | both switches | 65.6 | 269 | 78.3 |

  Scheduled present (off by default on A740 for ring-preemption safety) sped up the compositor but not the bench, and
  stays off.
- Found on the way: V2's `CAWindowServerDisplay` begin/finishExternalUpdate hooks never fired on 24C69 (`ws_frames=0`,
  `finishCalls=0`, `WS_SUBMIT async=0 inline=92`), so the window server's mid-frame submits stay on its main thread
  (about 0.9 ms a frame). Not fixed yet.
