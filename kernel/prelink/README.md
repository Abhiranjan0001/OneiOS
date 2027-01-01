# Hosted kernel collection

Prelink combines a hosted `xnu.macho` and the matching firmware extensions into one
`MH_FILESET`. A new kernel needs a new collection because every native address can
move. Keep `kernel.kc` and `kernel.kc.hashes` together, local and out of releases.
See the [kernel distribution rules](../README.md#releases-and-licences).

## Build and verify

1. Follow the [kernel prerequisites](../README.md#build-hosted-xnu). Match the
   installed iOS build and the [XnuPrelink fixtures](../../scripts/setup/get-references.sh).
   The following example uses 24B156.
2. Build the local collection. To reuse a kernel, add `--kernel FILE`. To include
   symbols from a matching RELEASE build with LTO, add `--reference`. The reference
   is for matching only and must come from the same source.

   ```sh
   oneios-tool build kernel --profile 24B156 --out cli
   ```

3. Check the exit status, `audit` for zero failures and `stubs-check` for zero bad
   branches. To recheck the adapter branches alone, run

   ```sh
   oneios-tool prelink stubs-check out/kernel/24B156-cli/kernel.kc
   ```

4. If either check fails, inspect the candidate in `work/`. The builder withholds the
   new collection, so an older pair may remain. Preserve the last verified pair.
   A [phone kernel update](../../CLAUDE.md#existing-phone-installations) requires
   separate authorization and a rollback copy. Host validation leaves the build
   record's `runtime_qualified` false.

| Files in `out/kernel/24B156-cli/` | Contents |
| --- | --- |
| `kernel.kc` and `kernel.kc.hashes` | Collection and SHA-256 per 1 MiB chunk |
| `kernel.kc.build.json` | Input hashes, root set, omissions, fileset entries, rewrites, AMFI pins and counts |
| `kernel.kc.prelink.json` | Emission report, including per-kext `stubbed` functions and `missing` data |
| `kernel.kc.binds.json` | Every audited import and the resolved binding |
| `work/` | Selection, merged records, matching cache, intermediate files and failed candidates |

## Prelink stages

The [Rust pipeline](../../tools/oneios-tool/crates/oneios-prelink/src/build.rs) backs
`oneios-tool prelink build` and the app's `serve` prelink request. Inspect individual
commands with `oneios-tool prelink --help`. Independent stages run concurrently.

1. `native-input` resolves weak lookup binds against the kernel's own definitions,
   then processes the optional reference. The emitter requires an import-free image.
   Examples include `native_source_storage_start` with Linux ld64 and weak boot,
   Adreno and UFS defaults with Xcode.
2. `merge-reviewed` starts with `reviewed-<build>-v54.json`. It considers
   [lead](lead) and [user](user) function records in order. The first record wins.
   Check `work/reviewed.merged.json` for `merge.disagreements` and `merge.no_symbol`
   before trusting the result.
3. `roots` computes the [dependency closure](#extension-selection).
   `hosted` rewrites kext instructions before matching and sealing. The native EL1
   path skips those rewrites and removes stale `hosted.json`.
4. `match` pairs original functions and data to native symbols using strings,
   call graphs, vtables and optional RELEASE names. `work/match.key` includes digests
   of the input, native kernel, optional reference and tool, plus the matcher
   signature (Rust matcher version and fixtures). Change any input to invalidate it.
5. `align` considers link order first within native sources, then the reference.
   It uses immediates, field offsets, named callees and strings. `--explain ADDRESS`
   prints a candidate window. `kclasses` and `structors` identify metaclasses,
   constructors, base destructors and factories from vtables, allocations and
   initialization slots. `vtables` uses named ABI layouts slot by slot. Slots win
   over inferred order. Review `conflicts` and `reviewed_applied.aligned`.
6. `emit` combines reviewed, inferred and matched records, then enforces the
   [known-good lists](#known-good-pairs-and-the-import-audit). It replaces Apple's
   kernel entry, keeps kext placement and sets the collection subtype to match the
   native kernel. If `__DATA` cannot fit before the first kept kext, the emitter
   places it last as `__DATA_KERNEL`. Static virtio GPU buffers once pushed this to
   10 MB.
7. `audit`, `stubs-check`, `record` and chunk hashing read the candidate in parallel.
   Only success publishes the outputs. `--remove-work` discards intermediates even
   after failure. For environments without Git, use `--repo` with `--no-git`.
   `--oneios-commit` and `--xnuprelink-commit` populate otherwise null revision fields.

[Hosted instruction handling](../../tools/oneios-tool/crates/oneios-prelink/src/hosted.rs)
uses `TPIDR_EL0` for the current thread and `ldr wN, [x18]` for `MPIDR_EL1` reads
(the vCPU index at offset zero). APFS had eleven inline `smr_hash_array_decode`
sites restoring bits 48–55 of a packed pointer to `0xff`. Hosted addresses are low,
so the rewrite clears those bits. The report lists privileged instructions.
`prelink hosted --x18` also inventories x18/w18 users with `llvm-mc`. This slower
check is outside the standard build.

The Rust matcher, emitter and layout follow [XnuPrelink 9b950f2](https://github.com/UniXNU/XnuPrelink/tree/9b950f2e104da77f494e8f2735c6f044f0e4db4d).
When updating the pin, review all three ports and the fixtures together.
`prelink port-fixture` originally transferred 50 byte-identical iPad identities.
Revisit those records when the fixture changes.

## Extension selection

[Root selection](../../tools/oneios-tool/crates/oneios-prelink/src/roots.rs) retains
profile roots, code-only libraries and families, and kexts with at least one software
provider. It skips personalities tied only to missing hardware such as Apple SoC
blocks, peripheral buses, coprocessors, SEP, PCIe, USB and accessories.
A dependency of a retained kext can return for code only, without personalities.
Inspect `work/select.json` for missing profile roots and actual dependencies.

| Explicit exclusion group | Reason |
| --- | --- |
| `kec.pthread` | The kernel already links pthread. Duplicate registration fails. |
| AppleSEPKeyStore, AppleSEPCredentialManager, AKSAnalytics | No SEP. The [software keystore](../patches/oneios-hosted/keystore/README.md) needs the AppleKeyStore class name. |
| AppleT8150ANEHAL, TrustedClockingKEXT | Absent Neural Engine and exclave audio callback support |
| FairPlayIOKit, IOAudioCodecs, IOTextEncryptionFamily | Original driver has unresolved computed calls. Its dependents can block configuration indefinitely or delay IOBSD and root discovery by 30 seconds. [Hosted support](../patches/oneios-hosted/fairplay/README.md) is separate. |
| AppleSPU, AppleALSColorSensor, AppleEmbeddedLightSensor, AOPTouchKext, AppleHIDTransportSCMCommon | Prevent an SPU dependency from loading classes already supplied by [hosted HID](../patches/oneios-hosted/hid/README.md). |

On the S24 Ultra, v0.1.29 panicked on duplicate `AppleSPUHIDDevice`. IOKit loads
each kext passing `matchPassive` before comparing probe scores. AppleSPUGestureDriver
matched motion usage `{0xff0c, 3}` over SPU. AppleSPUCT7xx could match the light
sensor at `{0xff00, 4}` on any transport. Filtering only the winning personality
leaves the collision possible. Remove every incoming dependency, including the
indirect AppleHIDTransport path. Older collections containing AppleSPU suppress
hosted motion registration.

The November 2026 fix changed both 24A446 and 24B156 from 130 to 125 roots,
150 to 144 in the closure and 135 to 129 fileset entries. Nineteen exclusions
returned as dependencies. Both builds passed all 666 adapter checks and removed
ten Tightbeam imports. These are [historical counts](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/kernel/prelink/README.md#L99-L143), since selection
and pair records have changed independently.

## Board drivers and original classes

Storage, input, GPU and other hosted drivers link into `xnu.macho` as archives.
A subclass of a firmware class needs that exact build's class record.
`prelink classes` extracts metaclass, size, parent, vtable, slots and constructors
and destructors. It follows a callee-saved metaclass passed to a later initializer.
Verify the IOGPUDevice parent manually when relying on the 256-byte lookback.

- Hosted AES uses `bti c` followed by a branch with an `N_ABS` symbol named
  `<stub>.original`. The emitter retargets it after layout. A literal absolute
  address breaks under slide. AppleImage4 startup requires IOAESAccelerator.
- [Display](../patches/oneios-hosted/display/README.md) originally contributed 428
  branches into IOMobileGraphicsFamily and IOSurface. Keep both roots.
- [NativeAdreno](../../docs/gpu.md) supplies AGXAccelerator under IOGPUFamily's
  IOAcceleratorES. Its constructor and base destructor require adapter branches.
  Keep IOGPUFamily. AGXG18P records are references only.
- The [video codec](../patches/oneios-hosted/codec/README.md) owns
  AppleVideoToolboxParavirtualizationDriver and its user client on IOService and
  IOUserClient. Sandbox literals in 24A446 do not define these classes. IOSurface
  uses matching and virtual `externalMethod`, so no original class or pairing
  records are needed. [Linux and Mac audits](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/kernel/prelink/README.md#L160-L196) confirmed unchanged counts.

## Known-good pairs and the import audit

Use the files for the selected build. Counts below are committed records. A closure
can import only a subset, and a toolchain can omit a symbol.

| Build | Paired functions | Paired data | Stub functions | Unpaired data |
| --- | ---: | ---: | ---: | ---: |
| [24A446](pairs-24A446.json) | 2,465 | 249 | [92](stubs-24A446.json) | 7 |
| [24B156](pairs-24B156.json) | 2,465 | 248 | [92](stubs-24B156.json) | 8 |
| [24C69](pairs-24C69.json) | 2,469 | 248 | [98](stubs-24C69.json) | 9 |

`pairs-<build>.json` binds each original to an **external** native symbol and
records the evidence in `why`. Aliases at one address agree. A pure register-only
`leaf` can match an identical instruction sequence. For a documented `absent`
symbol missing from the toolchain, leave that original unbound. External lookup
matters because local kalloc and kfree implementations can share exported names.

`stubs-<build>.json` records intentional gaps, importers and caller counts.
The [audit](../../tools/oneios-tool/crates/oneios-prelink/src/audit.rs) checks every
chained kext import targeting the original kernel. It rejects unknown bindings,
unexpected targets, unexplained missing imports and any bound stub-list entry.
Renaming a symbol, adding a root or changing kernelcache requires review.
Use `--against OTHER.kc` for comparisons and `--draft FILE` for a separate review
copy. Never write drafts over a committed list.

### Diagnose a bad binding

- An unmapped **function** reaches `_unixnu_fileset_unmapped` with a caller PC.
  For a matching 24B156 build, supply the logged address as `CALLER`. If the
  caller lies in the native kernel, inspect the virtual slot on the kext object.

  ```sh
  oneios-tool prelink unmapped --xnuprelink external/XnuPrelink \
    --kernelcache out/kernel-inputs/24B156/kernelcache.macho \
    --report out/kernel/24B156-cli/kernel.kc.prelink.json \
    --map out/kernel/24B156-cli/work/match.map.json "$CALLER"
  ```

- The default window is `0x2000004000`. Use `--window` for a different load base,
  or `--target` when the address already identifies an original kernel function.
  Unpaired **data** retains a collection address that can now name an unrelated
  object. A silent wrong read may precede a later crash.
- Examine `__auth_got` names in runs per library. A name outside its neighbors
  can indicate an alias or wrong pair. Confirm overloads against caller behavior
  or source. Argument count alone cannot distinguish them. Order inference had
  about 2% errors on held-out known pairs.
- `prelink lead-imports` and `prelink lead-between` expect the older
  [24B156 path layout](../../tools/oneios-tool/crates/oneios-prelink/src/lead.rs),
  including `out/kernel/24B156` and `out/kernel/current-hosted`. Their `--add`
  option writes scratch records outside the build's reviewed list.

### Regression cases

| Symptom | Cause and decision |
| --- | --- |
| S24 Ultra undefined instruction at `0x20068c3c50` after GPU publication | XnuPrelink `b74ed7c` missed all 507 absolute branches, including IOAcceleratorES construction. No split-segment record covered them. `2b7baca` added relocation and `stubs-check` verifies the reverse direction from the import audit. |
| Sandbox panic from `0x20038daa8c` after mounting Data | `mac_posixsem_check_create` called an unmapped `proc_self`. Inlining `zone_id_require` moved the reference outside a 10% size tolerance. Fixed lists protect against compiler-dependent shapes. |
| Metal data abort in `CreateMapping_Impl` | IOGPUFamily passed ownership arguments to a mapping function. `0xfffffe000b34e6a8` and `0xfffffe000b34e6e4` are the general and base descriptor `setOwnership` methods. |
| IOHIDDevice failed to start | `0xfffffe000b391b04` is `addReporterLegend(IOReporter *, const char *, const char *)`. Import order also admitted `addLegendEntry`. IOHIDFamily source resolved it. |
| Linux missing Xcode symbols | A `bti c` and return leaf binds to `_panic_display_hibb`. The four-argument `IODataQueueDispatchSource::DataAvailable_Invoke` is absent on Linux. Its three-argument unsupported variant is incompatible. |

On 24A446 the first Linux/Mac comparison found 2,495 identical bindings, 103 gaps
on both, five Linux-only bindings, 130 Mac-only and 79 disagreements (66 identical
leaves). A matching string also confused inlined `random_cpu_init` with the much larger
`ml_processor_register`. See the [full import analysis](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/kernel/prelink/README.md#L292-L401) and
[remaining ambiguous symbols](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/kernel/prelink/README.md#L460-L509). A successful boot exercises only a subset.
Keep unresolved Tightbeam, excluded-device and ambiguous calls under review.

## AMFI and launch constraints

The reviewed `early_security_init` calls AMFI's policy wrapper through
`_NativePrelinkEarlySecurityInit`. The 24A446 kmod start returned with null
`_realmain`. The `PAGE_SHIFT_CONST` slot at `0xfffffe000812db68` binds to
`unixnu_kernel_stack_shift` for CoreEntitlements' 16 KiB stack alignment.

| Reviewed build | Wrapper |
| --- | --- |
| [24A446](reviewed-24A446-v54.json) | `0xfffffe00092329cc` |
| [24B156](reviewed-24B156-v54.json) | `0xfffffe000927b430` |
| [24C69](reviewed-24C69-v54.json) | `0xfffffe00092aa804` |

Decode `Launch Constraint Violation` fields on 24A446 as follows.

- `c` identifies the trust category source (1 process, 2 parent, 3 responsible
  process). `c[4]` can indicate a constraint in the program's own signature.
- `p` identifies the constraint (1 self, 2 parent, 3 responsible).
- `m[1]` means no match. `e` gives the category or 255 if none applies.
  `c[1]p[1]m[1]e[1]` therefore identifies the process's category-1 self constraint.

AMFI still checks signatures, trust entries, parent, validation category and launch
type. A zero `amfi_enforce_launch_constraints` value does not relax enforcement.
The App cryptex had 14 category-1 and 20 category-2 entries. Both require a system
or authorized authenticated APFS volume. Category 1 also requires launch type and
validation category 1.

The App mount and SystemOS union layer lack `MNT_ROOTFS` and the guest lacks a
personalized manifest. [0032](../patches/oneios-hosted/0032-app-cryptex-authenticated.patch)
and [0047](../patches/oneios-hosted/0047-systemos-authenticated.patch) limit the
`FSIOC_AUTH_FS` exception to their checked read-only APFS mounts on chunk-verified
devices. Other volumes retain their behavior. This personal-guest concession
provides no independent security boundary. SafariConfigurationSubscriber started
on the phone after the SystemOS change.

For 24C69, [hosted 0134](../patches/oneios-hosted/0134-ios273-launch-constraint-data.patch)
and the [native VM patch](../native-vm/gunyah/oneios/oneos-gunyah-launch-constraint-data.patch)
supply three additional bytes for exec versus spawn, platform caller status and
launchd or xpcproxy identity. Sandbox also needs `_vnode_getparent_and_name`.

## Port a new firmware build

1. Pin the decoded kernelcache SHA-256 in its OS profile. Keep each build's
   records separate even if both filesets have the same entries. Board archives
   embed original addresses, so rebuild `xnu.macho` for the new profile.
2. Regenerate classes from the target cache. The following example writes a
   comparison file under the existing 24B156 output directory.

   ```sh
   oneios-tool prelink classes --xnuprelink external/XnuPrelink \
     --kernelcache out/kernel-inputs/24B156/kernelcache.macho \
     --prelink-report out/kernel/24B156-cli/kernel.kc.prelink.json \
     --out out/kernel/24B156-cli/classes-check.json \
     IOAESAccelerator IOCryptoAccelerator IOMobileFramebufferLegacy IOHIDDevice \
     IOSurface IOGPUDevice IOGPU IOAcceleratorES IOGPUDeviceUserClient \
     AGXAccelerator AGXDeviceUserClient
   ```

3. Extract IOAESAccelerator and IOAcceleratorES separately for the AES and GPU
   records. Use `oneios-tool kernel layout hid` and `oneios-tool kernel layout net`
   with `--kernelcache` and `--out` for HID and networking. Confirm the linked
   slide with the new report. The first two firmware builds used `0x1f000000000`.
4. Use `oneios-tool prelink port` with `--from OLD_CACHE --to NEW_CACHE` and one
   `--record IN.json=OUT.json` per pairs, stubs, reviewed, supplemental and display
   record. Include `--fields display --fields request` for display. Inspect
   `--report FILE` omissions. Recheck addresses, sizes, original byte digests,
   class sizes, slots, diversity values and every inferred field offset.
5. Audit the new collection and resolve omitted imports individually. Commit
   reviewed records with evidence. After an authorized app knowledge-base update,
   use `oneios-tool app kb 24B156 --check` with the corresponding build to verify
   that phone prelinking uses the same records.

### Changes between builds

All three original caches had 301 fileset entries. Address and ABI changes still
required separate reviews.

- **24B156** (XNU 13432.42.3). Of 219,799 functions, 211,361 mapped, including
  196,667 with matching shape. Another 183,615 data addresses mapped in the
  four-second port. IOMobileFramebufferLegacy grew from `0x1dd8` to `0x1de0`.
  IOGPU grew from `0x2e8` and 216 slots to `0x2f0` and 217. AGXAccelerator grew
  from `0xcdf8` and 474 to `0xce00` and 475. The display kept 379 slots and 17
  offsets. `request.options` lacked a direct reference.
- The first 24B156 audit failed on ten omitted imports. Five vnode descriptors
  matched by the name pointer at +8. Three more matched by native symbol.
  Two IOSerialFamily data imports remained unpaired because its personalities
  are dropped. [Record-level decisions](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/kernel/prelink/README.md#L547-L601) include the addresses.
- **S24 Ultra Boot 15k, Camera to Video**. An unpaired IOMemoryDescriptor
  metaclass made `safeMetaCast` return null and panicked in
  `IOMultiMemoryDescriptor::initWithDescriptors`. The 24B156 slot had 34 callers
  across 12 kexts. IOUserClient had ten across five. Pairing both reduced
  unpaired data from ten to eight on 24B156 and nine to seven on 24A446.
  [Issue 134](https://github.com/akshaynexus/OneiOS/issues/134) also required
  refreshing both app knowledge bases. See [pointer evidence](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/kernel/prelink/README.md#L605-L619).
- **24C69** (XNU 13432.62.1). The port matched 213,618 functions by shape.
  `vnop_default_desc` and two stubs lacked safe transfers. The framebuffer grew
  to `0x23a0`. Request masks and dimensions moved 160 bytes together. The
  [display record](../patches/oneios-hosted/display/legacy-display-24C69-v54.json)
  infers `options` at 1156 (masks +12). Validate it on the target device.
  The hosted and native audits found 2,712 bindings, 86 stub functions, nine
  unpaired data and zero failures. The added gaps cover six ANE imports and
  three words in code-only IOSerialFamily and AppleSEPManager.

## Historical validation

- [Pipeline comparison](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/kernel/prelink/README.md#L28-L68). Linux kernel `13ed0b70` produced `ffbe95f7`
  through the old stepwise path, one or four Rust workers and `serve`. All 24
  files matched. Four CPUs took 13.7 versus 11.7 seconds. See the [golden](../../tools/oneios-tool/tests/prelink/compare-golden.sh)
  and [build comparison](../../tools/oneios-tool/tests/prelink/compare-build.sh) tests.
- [Early 24A446 builds](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/kernel/prelink/README.md#L224-L291). The M4 RELEASE reference reduced stub
  functions from 396 to 97 and unpaired data from 85 to ten on the same
  94,109,696-byte collection. Cold matching took 45 seconds, warm builds about
  19 seconds. A smaller stub count did not ensure correct bindings.
- [S24 Ultra, 12 November 2026](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/kernel/prelink/README.md#L426-L447). Audited collection `66faa3e8`
  reached the Home Screen with a physical swipe and no stub panic. Initial
  LaunchServices registration held SpringBoard for 11 minutes. Injected swipes
  reached HID without drawing. A separate host panic came from the Wi-Fi driver's
  `runtime_pm` read in `hif_rtpm_log_debug_stats`. Avoid that sysfs node.
- [Original-provider build](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/kernel/prelink/README.md#L510-L546). With `--crypto original` the emitter
  reports no source `__fips_hmacs` field. Source mode reseals after moving text.
  The first Linux candidate produced 96,206,848 bytes twice with the same digest,
  2.8 seconds and 698 MB peak RSS on 20 cores. It passed 666 adapter checks,
  2,711 bindings, 93 stub functions and nine unpaired data. The PC boot reached
  launchd at 184 seconds, SpringBoard at 217 and ready at 314. A separate
  `mach_ports_lookup` failure with both providers traced to hosted 0068.
  These measurements apply to that host only.
