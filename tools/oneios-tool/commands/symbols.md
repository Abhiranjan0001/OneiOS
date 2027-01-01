# Symbolize application and kernel traces

[CLI reference](../README.md) · [Host logs](log.md) · [Cache comparisons](#the-comparison)

Match the trace to its exact build and UUIDs before interpreting a frame.
Use [sym](#sym) for user addresses in the dyld shared cache,
[sym macho](#sym-macho) for a standalone binary or [sym kernel](#sym-kernel)
for an xnuhost panic. Keep Apple files under ignored `inputs/` or `out/`.

## Sym

1. Point `ONEIOS_DSC_DIR` or `--dsc DIR` at `dyld_shared_cache_arm64e` and
   its siblings. For example, copy a local 24A446 cache without mounting it.

   ```sh
   oneios-tool image apfs-copy out/image/24A446/systemos.img \
     System/Library/Caches/com.apple.dyld out/dsc
   export ONEIOS_DSC_DIR=out/dsc
   oneios-tool sym index
   ```

2. Run `oneios-tool sym --slide HEX ADDR...` with hexadecimal addresses from
   `sheng-exc`, `sheng-ubt` or `oneios-ubt`. Add `--stdin` or `-` for more
   addresses. If the slide is unknown, omit it and pass at least eight
   return addresses from **one** backtrace. The tool scores multiples of
   `0x4000` below `maxSlide` by returns immediately after calls. Tied scores
   produce `NOT reliable`. Without cache bytes, unaligned addresses do not
   contribute to the search.
3. Check the image, nearest symbol and offset. The index keeps one name per
   address in each image's `__TEXT`, including locals. Format 3 favors real
   names over `<redacted>`. The first lookup rebuilds an old index if it
   has the cache. Use `index --force` to rebuild explicitly.

The default index is `out/dsc-index/<cache UUID>/`. Override with
`--index DIR` or `ONEIOS_DSC_INDEX`. Ordinary lookups can use the last index
without the cache directory. Confirm the UUID when switching builds.
`--no-index` reads the cache directly. A partial copy leaves missing images
unnamed and reports missing subcaches. The 24B156 QuartzCore work used
the main file, `.01`, `.25.dylddata`, `.26.dyldreadonly`, `.symbols` and
`.81.dyldlinkedit`.

### Look up a crash site

Except for indexed `find`, these commands need cache files. Addresses default
to unslid. `--slide HEX` adjusts searches and results. `dis` labels the
unslid addresses it displays.

| After `oneios-tool sym` | Result |
| --- | --- |
| `find NAME...` | Substring matches by address, image and name. Add `--no-index` for data symbols from image tables and `.symbols`. |
| `callers ADDR...` | Direct `b` and `bl` targets across image code. Objective-C dispatch can reach a method without a direct branch. |
| `cstr TEXT...` | Whole C strings such as selectors, class names and keys |
| `ptrs ADDR...` | Eight-byte words pointing to the low 36 bits of an address, including selector references, class references and CFStrings |
| `refs ADDR...` | Named `adrp` plus `add`, `ldr` or `str` pairs in image text |
| `imm [--image NAME] VALUE...` | Signed decimal or `0x` values loaded by `movz`/`movn` plus same-register `movk` within six following words. Reports the first instruction, matches low 32 bits for W registers. Repeat `--image` by filename. |
| `stub SELECTOR...` | `objc_msgSend$SELECTOR` stubs in executable mappings, including beyond the image text scanned by `callers` and `refs`. Use the stub address for `callers`. |
| `dis ADDR [COUNT]` | Hex count 1–`0x10000`, default `0x40`. Shows branch and page-relative targets, symbols, C strings, indirect strings and selector stubs (add or load form). |

`find`, `cstr` and `imm` report unmatched inputs with status 1. Address scans
also identify targets with no matches. The following historical examples
show what the scans established.

- On 20F66, slide `0x2db08000`, SpringBoard's PC-zero path ran through
  `+[CIContext internalGLContextWithOptions:]` and `CI::GLContext::init`.
  Scanning callers in 3.3 GB took 0.5 s.
- On 24A446, a parallel string scan of 7.3 GB took 12 s. CMCaptureCore kept
  `PrimaryScaler`, `SecondaryScaler`, `StillImage`, `VideoOutputHandlers`,
  `PixelBufferHandler` and `BufferPool`. AnimationKit owned in-process
  animation management and `+[XBApplicationSnapshotManifestImpl _outputFormatForSnapshot:]`
  remained a class method.
- On 24B156, the Fig assertion at `BWGraph.m:1395` passed a line in `w7`.
  `imm --image CMCapture 1395`, file-string references and the cold function's
  callers traced −16401 from `commitConfigurationWithID:error:` through
  `_resolveFormats:` to `-[BWNodeConnection resolveCommonBufferFormat]`.
  On 20 cores the 7 GB search took 20 ms for CMCapture or 0.3 s globally.
  `bxc8` (`0x62786338`) found `FigCapturePixelFormatEquivalentRegroupedLayoutPixelFormat`
  and `BWCompressedShotBufferNode` in 33 ms. Selector text took 0.9 s,
  its stub scan 0.2 s and index rebuild 1.5 s.

## Sym macho

Use a 64-bit arm64e or arm64 Mach-O. Universal binaries prefer arm64e.
`object` reads segments, sections and symbol tables. Both disassemblers use
`yaxpeax-arm` and `yaxpeax-arch` directly, including PAC instructions such
as `pacibsp`, `autibsp`, `blraa`, `braa` and `retab`. Neither needs LLVM
for disassembly. Mach-O annotations handle chained fixups, `__objc_stubs`
and `__cfstring`.

| After `oneios-tool sym macho` | Output |
| --- | --- |
| `sections FILE` | Segment and section VMAs, sizes, file offsets and protections |
| `strings FILE [--grep PAT] [--limit N]` | C literals including `__cstring` and `__oslogstring`, with CFString links. Pattern matches a substring. |
| `imports FILE [--grep PAT] [--all]` | `__auth_stubs` and `__stubs` VMAs to imported names. `--all` adds Objective-C stubs and GOT pointers including `__auth_got`. |
| `xref FILE TARGET [--limit N]` | Hex VMA, symbol, stub or substring. One `__text` pass checks page pairs, `adr`, direct and conditional branches, expanding C strings to CFString references. |
| `dis FILE VMA [COUNT]` | Annotated instructions, default 40 |
| `read FILE VMA [COUNT] [--width N]` | Words, default 16, width 4 or 8 bytes (default 8), with pointer, vtable and string notes |

Here VMA is hexadecimal. Counts accept decimal or `0x` hex up to 4,096.
Synthetic arm64e and fat fixtures cover the parser on the host.

## Sym kernel

Read every panic in a saved log or supply hexadecimal addresses. Existing
file arguments are logs, `-` reads a log from stdin and `--stdin` reads
additional addresses. [Log](log.md#log) `panic` and `stacks` use the same blocks.

```sh
oneios-tool sym kernel xnuhost.log
oneios-tool sym kernel 0xfffffff00b54c094
oneios-tool sym kernel --symbol tcp_input
oneios-tool sym kernel --xnu 0xfffffff007789b78
oneios-tool sym kernel index
```

### Resolve the files

1. Select `--kc PATH` and `--kernel PATH`, or `ONEIOS_KC` and `ONEIOS_KERNEL`.
   Otherwise the tool takes the newest `out/kernel/*/kernel.kc`. It checks
   `kernel.kc.build.json` for `inputs.kernel.path` or a matching
   `inputs.kernel.sha256` under `out/kernel/current-hosted*/xnu.macho`,
   then falls back to the newest such kernel. Worktrees under
   `.claude/worktrees/` also search the parent checkout's output.
2. Check both paths, SHA-256 values, DWARF source and pairing warnings. A
   different prelink input, changed segment size or misplaced retained
   symbol (70,579 compared on the reference build) can invalidate lines.
   `--rehash` bypasses `hashes.json` size/time reuse.
3. For source lines, use `--dsym PATH` (bundle or DWARF file). Otherwise
   lookup tries embedded `__DWARF`, a sibling dSYM with matching UUID and
   the debug map, in order. `addr2line`/`gimli` follow `N_OSO` entries into
   objects and archives (1,070 on the Linux build, whose build-tree dSYM
   was empty). Missing or changed object timestamps suppress those lines.
   LLVM symbolizers alone gave names on that raw debug-map kernel.
4. With missing objects restored or a matching dSYM, run
   `oneios-tool sym kernel index --force` to replace an incomplete index.
   `--no-kernel` or a missing `xnu.macho` limits lookup to collection symbols
   without source lines.

### Address spaces and output

| Input | Conversion |
| --- | --- |
| `caller` and `frame` | Hosted panic subtracts `vm_kernel_slide`. Resolve collection addresses to the smallest containing `LC_SEGMENT_64` of an `LC_FILESET_ENTRY`. The first member owns shared `__LINKEDIT`. |
| Fault `pc` and `lr` | Subtract `slide = RAM - link base` modulo 2⁶⁴. Use `--slide HEX` for hand-entered running addresses or a missing `memory:` line. Check warnings for inconsistent slide or collection base. |
| `com.apple.kernel` | Subtract each segment's own move (collection vmaddr minus original vmaddr) to recover the `xnu.macho` address. `--xnu` accepts that original space. `--symbol NAME` repeats and reports available spaces. |
| Outside both ranges | Retain the address and explain both attempted mappings. |

[The loader](../../../docs/booter.md) uses the lowest collection vmaddr as
link base, maps physical = virtual at `0x2000000000 + (link base mod 2 MiB)`
(retry 16 GiB higher), then copies to `RAM + vmaddr - link base`. With base
`0xfffffff007004000` and RAM `0x2000004000` the slide is `0x2ff9000000`.
PC `0x200454c094` maps to first frame `0xfffffff00b54c094` and LR
`0x2003ff1038` to `0xfffffff00aff1038`, `0x7138` beyond the `tcp_input` frame.

`index` prints all segment moves. One build moved `__TEXT` by `0x180000`,
`__DATA_CONST` by `0xc24000`, `__TEXT_EXEC` and `__KLD` by `0x386c000` and
`__DATA` by `0x3a28000`. A symbol follows `n_sect`, even at an end label
or zero-sized `__LAST`.

- Text shows address, member, segment, function + offset, file and line
  (`--full-paths` for full paths), then nested inline frames from outer to
  inner. Nearest preceding symbols stay within a member and segment but
  have no end check. A large final offset can be misleading. For aliases
  prefer the DWARF function then last external name (`_start` over
  `LowResetVectorEnd`). C++ names are demangled.
- `caller`, `lr` and `frame` show the call four bytes earlier when its
  function or line differs. Apply `--return` to explicit addresses or
  `--no-call-sites` to suppress this. A nonreturning call can sit just before
  the next function.
- `-f json` includes the original address, `space`, `kc_address`,
  `kernel_address`, `member`, `segment`, `symbol`, `raw_symbol`, `offset`,
  `frames` with full paths and mangled names, `call_site` and `note`.
- Members use their own collection symbols. All 134 kexts in the sample
  lacked names, leaving segment offsets at `kernelcache.macho` addresses.
  Kext pairing records do not supply these names.
- `oneios_common::panic_head` recognizes `panic(cpu ` anywhere and partial
  prefixes `anic`, `nic`, `ic`, `c` or none before `(cpu N caller 0x` at
  guest-line start. Summary, timeline, phone panic filtering and cycle
  share that rule. `hosted_panic` stops after 24 frames or a stack change,
  truncates the register message at 1,024 bytes and joined records with
  trailing text after a frame address cannot be parsed as frames.

### Index cost

`out/ksym-index/<kc SHA-256>/<kernel SHA-256>/` (`kc-only` without kernel)
stores members, segments, symbols and inline frames for every kernel
instruction. Override its parent with `ONEIOS_KSYM_INDEX` or `--index DIR`.
`-j N` defaults to available CPUs. Cached calls need no object files.

On four Linux CPUs, 2,471,575 lookups collapsed to 761,328 runs,
23.2 MiB `index.bin` and 0.1 MiB `meta.json`. One, three and four threads
produced identical bytes. First calls cost 2.2–4.4 s (93 MB hashing ~0.7 s,
index 1.3–3.7 s). Two workers took 1.7–2.8 s at load 3 and 6–9 s at
load 8–12. A cached 19-address panic took 4–10 ms, with one unexplained
0.18 s result.

### The comparison

[Cache golden tests](../tests/sym/compare-golden.sh) use `ONEIOS_DSC_DIR`
and two fixed-seed `debug sym-make-log` traces. The 24A446 goldens compare
argument and stdout hashes plus status. Other caches yield `other arguments`.

- On Linux x86_64 (2026-11-12), copying 82 files (7,312,005,844 bytes)
  took 24 s. The 4,696-image, 11,365,799-symbol index (1,068.8 MiB) took
  18.6 s locally or 26.4 s via FUSE. `meta.bin`, `syms.bin`, `names.bin` and
  `calls.bin` matched. FUSE repeatedly expanded `.symbols` (2.5 s for
  16 bytes) and the copy expanded `.dyldlinkedit` too.
- All 18 sets matched. Linux frames followed real `bl` sites at slides
  `0xedb4000` and `0x124d8000` but formed synthetic chains. A 4,000-address
  slid lookup took 14.4 s under disk contention, 1.7–1.8 s cold and 0.03 s
  warm with or without cache files. The unslid run took 1.7 s. A separate
  Mac run matched 18 sets from four real logs at 3–170 ms.
  [Original timings and test cases](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/tools/oneios-tool/commands/symbols.md#L106-L143) include unreliable
  and outside-cache inputs. Synthetic tests cover names/callers, strings,
  pointers, page pairs, immediates and Objective-C stubs.

[Kernel comparison](../tests/ksym/compare.sh) accepts the discovered pair
or `KC KERNEL [LOG]` with optional `DSYM=PATH`, `SAMPLE=N` and `KEEP=1`.
It uses `llvm-symbolizer --inlining --no-demangle` on a supplied dSYM or
one linked by `dsymutil` (5.6 s with LLVM 23.1.4). Without DWARF it compares
names only. Without a log, `debug ksym-make-log` models the Nov 12 panic
with local call sites and `debug kcmap` independently maps segments.

On Nov 13, three Linux pairs (`ffbe95f7/13ed0b70`, `cdd98e7e/399f50fa`,
`ff87a7ee/be249267`) matched 19/19 addresses (17 source lines plus
`hosted_exception_upcall_entry` and `Call_continuation` assembly), 17/17
symbol locations, slides, collection-only offsets and both debug sources.
All 11,605 instructions plus 20,000 samples agreed (31,062–31,065 with
lines, 9,542–9,682 inlined). The first pair also matched 311,605 addresses
with 91,504 inlined. Equivalent same-address mangled aliases counted as
matches (16–21 and 271 respectively), e.g. `inet_arp_handle_input` and
`arp_ip_handle_input`.

On Linux, `handle_kernel_abort` inlined into `sleh_synchronous`, leaving 16
frames. None of 6,070 `tcp_input` instructions inlined `compute_iaj`.
`tcp_input+0x1538` called it at line 3721 and returned to 3723.
`compute_iaj_meat` inlined into 163 of 174 `compute_iaj` instructions.
The Mac panic (`8e7f4fdc`, Nov 12 23:15, originally read with `atos`),
embedded DWARF and real phone panic comparison remained unverified in
that run. See the [original frame example, aliases and test results](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/tools/oneios-tool/commands/symbols.md#L241-L336).
