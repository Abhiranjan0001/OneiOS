# Kernel collection and prelink

[CLI reference](../README.md) · [Kernel build](../../../docs/build/kernel.md) · [Prelink design and recovery](../../../kernel/prelink/README.md)

Use `oneios-tool build kernel --profile 24B156 --out cli` for a normal
hosted build. Use `prelink` to assemble or diagnose a collection from
**existing matching inputs**. It does not stage or boot a phone.
Keep kernelcache, work files, collection and hashes local and out of releases.

## Prelink

1. Match the decoded kernelcache to the OS profile and the kernel to the
   same build. `oneios-tool prelink pin PROFILE` prints the expected
   `[kernel.prelink] kernelcache_sha256`. Supply reviewed records, pairs,
   stubs and a matcher directory containing `fixtures/fileset-*-symbols.json`.
   Missing files or fixtures fail as `not-found`. A pin mismatch stops the build.
2. Choose a dedicated output directory. This example assumes a 24B156
   `--out cli` build and a populated `external/XnuPrelink`.

   ```sh
   P=kernel/prelink
   oneios-tool prelink build \
     --kernel out/kernel/current-hosted-cli-24B156/xnu.macho \
     --kernelcache out/kernel-inputs/24B156/kernelcache.macho \
     --profile kernel/unixnu/profiles/os/ios-27.2.1-24B156/profile.toml \
     --reviewed "$P/reviewed-24B156-v54.json" \
     --more-reviewed "$P/lead/reviewed-lead-24B156-v54.json" \
     --more-reviewed "$P/user/reviewed-user-24B156-v54.json" \
     --pairs "$P/pairs-24B156.json" --stubs "$P/stubs-24B156.json" \
     --xnuprelink external/XnuPrelink --out out/kernel/24B156-check
   ```

3. Check the **exit status**, audit and reverse stub check. The audit rejects
   imports off known-good pairs or on an unexplained stub. `stubs-check`
   requires each stub to branch to its `.original` symbol. Both standalone
   checks exit 1 on failure. Inspect `OUT/work/kernel.kc.binds.json` or the
   first reported failures if work was removed.
4. Only after both checks pass does the tool copy `kernel.kc.prelink.json`,
   `kernel.kc.build.json` and `kernel.kc.binds.json`, then rename `kernel.kc`
   and `kernel.kc.hashes` (1 MiB chunks) separately. This is **not an atomic
   five-file update**. Keep the previous complete set for rollback. On a
   placement error, verify the pair and records before use.

| Option | Effect |
| --- | --- |
| `--reference K` | Supply a symbol-bearing RELEASE kernel of the same source. Extra `--more-reviewed FILE` inputs merge in argument order. |
| `--native` | Preserve kext EL1 instructions for a native Gunyah guest kernel. This switch differs from the path-valued `--native K` of individual steps. |
| `--repo DIR` | Set the checkout for the build record. Otherwise infer it from `--reviewed`. |
| `--no-git` | Use `--oneios-commit C` and `--xnuprelink-commit C` or null without starting Git. |
| `--remove-work` | Remove **all of `OUT/work`** on success or failure once the work guard exists. Without it, retain the audit and reusable match. [Serve](serve.md#the-commands) removes work unless `keep_work` is true. |
| `oneios-tool --jobs N prelink build …` | Set 1–8 workers before `prelink`. Per-step reports can arrive out of order. |

### Individual steps

Run `oneios-tool prelink STEP --help` for exact input flags. Use dedicated
output paths for generated or edited records.

| Step | Purpose and distinguishing options |
| --- | --- |
| `roots CACHE OUT [PROFILE]` | Compute the kext closure, exclusions and reasons. `hosted CACHE OUT REPORT [--closure FILE]` rewrites thread registers and reports privileged instructions. Its optional `--x18` needs `llvm-mc` and runs outside the combined build. |
| `native-input IN OUT REPORT` | Resolve weak lookups to the kernel's own definitions. `merge-reviewed --reviewed F --native K --out F EXTRA...` reads symbols internally. |
| `match CACHE K --xnuprelink DIR --out MAP` | Pair functions and data. `--entry` defaults to `com.apple.kernel`, `--max-rounds` to 40. `--reference-kernel K` supplies more unique matches. |
| `align` | Infer pairs by link order. Defaults `--threshold 2 --holdout 2500`. `--features` supplies a different kernel for features, `--also` fixes earlier pairs, `--position` accepts the sole gap between anchors and `--explain ADDR` prints a window and stops. |
| `kclasses`, `structors`, `vtables` | Use registered class names, constructors/destructors, factories, VNOP wrappers and method slots. The last two accept `--classes`. In `vtables`, `--also` pairs stand while slots override `--weak`. |
| `emit` | Use `--xnuprelink`, transformed `--kernelcache`, `--original-kernelcache`, `--native`, `--map`, `--roots` and `--reviewed`. Repeat `--aligned` for inferred pairs. `--output` and `--report` select the collection and report. `--pairs` overrides inferred, reviewed and matcher pairs. `--stubs` keeps listed originals unpaired. |
| `audit`, `stubs-check KC`, `record` | Check `--collection` imports (optional `--against`, `--draft`, `--report`), verify reverse branches and record inputs, outputs and revisions. |
| `classes` | Derive original class layouts, optionally using `--prelink-report`. Pass each class separately. Embedded spaces are refused to avoid misreporting a missing static initializer. |
| `unmapped` | Identify the original function behind an `unmapped kernel function` panic. Defaults `--lines 24 --window 0x2000004000`. `--target` selects a function instead of a caller. |
| `port-fixture` | Updates `--reviewed` from unique iPad fixture matches, omitting ambiguous candidates. Both this and `unmapped` require the `--xnuprelink` argument but use the internal reader. |

`lead-between NAME_A NAME_B` compares intervening functions.
`--add [NOTE]` writes only when counts, known positions and shapes agree.
`lead-imports [--kext K]` infers targets by import order. `--add` writes
unique candidates. Both use `llvm-nm` and **fixed 24B156 paths** under
`--repo` (current directory by default), including `out/kernel/current-hosted`,
`out/kernel/24B156/work` and the emitter report. They write
`kernel/prelink/lead/lead-reviewed.json`. Preserve it before edits.

### Port records to another build

`oneios-tool prelink port --from KC_A --to KC_B` is a separate review step
for the same device and XNU branch, such as 24A446 to 24B156. Repeat
`--record IN.json=OUT.json` for pairs, reviewed records, stubs, class
layouts or display records. Request `--map OUT` and `--report OUT`.
**`--strict` can fail after writing files** when records were omitted.
Inspect omissions and review marks before replacing any input.

The mapper checks target bytes, including unique objects such as
`vnop_*_desc` pointing to the same name at the same offset. For a
`family_text` range, repeat `--fields KEY` (e.g. `display` and `request`)
to recalculate field offsets from code. `--fields-loose` chooses the most
votes when uses disagree. See [port.rs](../crates/oneios-prelink/src/port.rs)
for shape, order, slot and data rules.

<a id="prelink-build-and-the-threads-2026-11-15"></a>

### Matcher identity and execution order

[The Rust matcher and emitter](../crates/oneios-prelink/src) follow
[XnuPrelink 9b950f2](https://github.com/UniXNU/XnuPrelink/tree/9b950f2e104da77f494e8f2735c6f044f0e4db4d).
Update the port when the pin moves. `signature DIR` hashes
`oneios-prelink matcher 8`, NUL, then each sorted fixture filename, NUL and
contents with SHA-256. `emit` checks `match.map.json` against that signature.
App KB format 2 needs only fixtures in `kb/match`. Reuse of `match.key` also
requires identical input, native kernel, optional reference and tool hashes.

- `native-input`/`merge-reviewed` overlap `roots`/`hosted`, the alignment
  passes overlap `kclasses` and `structors`, and audit, stub check, record
  and hashing run together. `match`, `vtables` and `emit` each run alone.
  Serve can cancel between steps and between kexts in `hosted`/`emit`.
- Kext scans run in parallel but rewrites and rebinding keep original order
  for deterministic stub allocation and counts. Shared code, rewrites on
  load commands and `--x18` require serial hosted processing.
- The reader preserves fileset offsets, chain order and pointer formats 7/8.
  `pyset.rs` preserves set order and sampling because the first metaclass
  site and holdout sample affect pairs. `prelink_xml.rs` restricts entities
  to `&lt;`, `&gt;` and `&amp;` for `OSUnserializeXML`. Reading uses `plist`.
  Other dependencies include `rand_mt`, `indexmap`, `md-5`, `sha2`, `hmac`
  for FIPS seals, `toml`, `base64`, `memchr` and `rayon`.

### Historical validation

[Golden comparison](../tests/prelink/compare-golden.sh) checks names,
sizes, hashes, stdout and status. [Build comparison](../tests/prelink/compare-build.sh)
checks the standalone and serve paths. Both clear their `WORK` directories.
Use disposable locations under `out/`. Missing inputs can fail before
comparison. A missing golden exits 3. `UPDATE=1` writes new expectations,
so review and explain any rule change first.

- For 24A446 cache `349c4692` and runtime v0.1.13 kernel `326e2144`
  (`kernel-xnu-…-703a6b34e73f`, no reference), the kit at `b74ed7c`
  supplies the recorded commit. Normalization removes work paths, input
  directories and the OneiOS commit. The fixture-only change on 2026-11-22
  changed `b4a694e2` to `a3552ce4` and the key, preserving the 96,206,848-byte
  `276aadac` collection with zero audit failures. Excluding AppleSPU and
  four dependents on Nov 25 changed selection, binds, draft, emit, audit,
  record and collection (`c961e687`), preserving pairing. Repeat runs
  matched 35/35 hashes, or 10/10 for roots and hosted without `KERNEL`
  (local `kernelcache.txt` is ignored).
- On Linux x86_64, kernel `13ed0b70` with reference `ac72f98d` yielded
  `ffbe95f7` and `399f50fa` yielded `cdd98e7e`, each with 666 good stubs
  and 40/40 original hashes. The first matched 11,458/21,793 functions
  and 540 data entries. Alignment found 480 + 24, class discovery 157,
  structors 233 and vtables 587. Audit counted 2,711 paired, 93 on stubs,
  nine unpaired data and zero failures.
- Four-CPU Nov 15 comparisons matched 24 files including 19 work files
  after path and revision normalization. Best of three under load was
  14.84 s (one worker, 96% CPU), 11.65 s (four, 122%) and 11.23 s
  (serve, 124%) versus sequential 13.71 s (102%). Repeated parsing
  limits gains. Three earlier signature-bearing files differed in a
  37/40 check. A different fixture checkout was suspected but unconfirmed.

That comparison did not cover a phone run, Mac kernel `eae11352`,
`hosted --x18`, `align --explain` or a failing audit.
[Detailed step timings and historical hashes](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/tools/oneios-tool/commands/prelink.md#L63-L192)
preserve the individual comparisons.
