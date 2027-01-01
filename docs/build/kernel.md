# Build a hosted kernel and collection

[Build guide](../building.md) · [Host toolchains](../../kernel/README.md#host-toolchains) · [Prelink](../../kernel/prelink/README.md)

## 2. The kernel

Use this procedure for hosted XNU. [Native iKernel](ikernel.md) and the
[Gunyah VM](../gunyah.md#the-build-in-order) have separate builds.
A hosted kernel change needs a matching collection. It does not require a new
image, a runtime rebuild or an installation.

1. Check free space and [reference pins](../references.md). Match the installed
   build and board. The example uses iPhone18,2 iOS 27.2.1 on Linux or macOS.
2. From the checkout containing the drivers and ordered patches, run

   ```sh
   oneios-tool build kernel --profile 24B156 --out cli
   ```

   Use a distinct output name per build. A shared lock protects source staging.
   Wait for the active job to finish if the lock is busy. For an optional RELEASE
   matching reference, add `--reference`.
3. Check `out/kernel/current-hosted-cli-24B156/` for `xnu.macho`, its
   `.build.json` and `series.txt`. Verify profile, source hashes, ordered patches
   and [provider restrictions](../../kernel/README.md#releases-and-licences).
   The CLI defaults to `--crypto original`. Keep any `--crypto source` build
   local under Apple's Internal Use License. Never publish its kernel.
4. Check the [collection](#3-the-kernel-collection-kernelkc) before considering
   deployment. A successful host build does not establish a boot.

To separate compilation and prelink, use these two commands **instead**.
Keep `reference.macho` beside the kernel and refresh it when its source changes.

```sh
oneios-tool build kernel --profile 24B156 --out cli --reference --no-prelink
oneios-tool build kernel --profile 24B156 --out cli --reference \
  --kernel out/kernel/current-hosted-cli-24B156/xnu.macho
```

### Diagnose compilation

- An early undefined symbol during the bootstrap pass can precede
  [board archive generation](../../kernel/README.md#how-the-series-is-assembled).
  Judge the final link and process status. For Linux, keep the matching
  [reviewed pairs](../../kernel/prelink/README.md#known-good-pairs-and-the-import-audit).
- If touch is missing, check the [pinned HID input](../../scripts/setup/get-references.sh)
  (`24f1f3f`) and inspect the actual output. Shared output symlinks once selected
  an older checkout's drivers. Confirm that `oneios_drivers_start` calls
  `oneios_hid_input_start`.

  ```sh
  llvm-objdump -d --disassemble-symbols=_oneios_drivers_start \
    out/kernel/current-hosted-cli-24B156/xnu.macho | grep oneios_hid_input_start
  ```

## 3. The kernel collection (`kernel.kc`)

Prelink uses the pinned decoded `out/kernel-inputs/24B156/kernelcache.macho`.
Each OS build binds different original classes. Rebuild the collection when
`xnu.macho` changes because native addresses can move.

1. Require zero audit failures and zero bad stub branches. Recheck the final
   collection with `oneios-tool prelink stubs-check out/kernel/24B156-cli/kernel.kc`.
2. Verify [output hashes and records](../../kernel/prelink/README.md#build-and-verify).
   Keep `kernel.kc` and `kernel.kc.hashes` together. Both stay out of Git and releases.
3. On failure inspect `work/kernel.kc.binds.json`. An older pair may still exist.
   Review new roots, renamed functions and stub reasons against the matching
   [pairs](../../kernel/prelink/pairs-24B156.json) and [exceptions](../../kernel/prelink/stubs-24B156.json).
   Do not stage a failed candidate. For an authorized update, follow
   [pair backup, replacement and rollback](../phone-staging-flow.md#replace-the-kernel-pair).

### Historical build times

These [host measurements](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/build/kernel.md)
describe earlier inputs and toolchains. They are useful for sizing jobs.

| Environment | Measurement |
| --- | --- |
| M4, 10 cores, Xcode 27.2 | Empty tree with cached feeds and RELEASE reference 270 s, incremental 30–100 s. First 170 MB feed download took 14 min. |
| Linux x86_64, 4 CPUs, Clang 23.1.4 | Empty tree including toolchain, feeds and RELEASE reference 683 s. |
| Linux, 20 cores | Original-provider build 336 s, followed by passing prelink and host boot. The [A56 port](../a56.md) supplied the approach. |
| M4 prelink, 24A446 with reference | 46 s cold, 19 s with cached pairing. Collection 94,109,696 bytes, 92 stubbed functions and nine unpaired data entries. |
