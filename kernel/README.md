# Build the OneiOS kernel

| Target | How it runs | Start here |
| --- | --- | --- |
| Hosted XNU | Linux process under xnuhost | [Kernel build](../docs/build/kernel.md), [hosted patches](patches/oneios-hosted/README.md) |
| iKernel | Separate native runtime | [Rust runtime build](../docs/build/ikernel.md) |
| Native VM | EL1 guest under a hypervisor | [Gunyah guest kit](../docs/gunyah.md#on-phone-setup-with-the-guest-kit) |

## Build hosted XNU

Install the [host tools](#host-toolchains), check free space on the build volume and
match the profile to the installed iOS build. From the repository root, run

```sh
oneios-tool build kernel --profile 24B156 --out cli
```

This compiles XNU and [prelinks](prelink/README.md) a local collection. It leaves the
phone untouched. For an authorized kernel update, [back up and replace the matching
pair](../CLAUDE.md#existing-phone-installations). Keep the previous pair for rollback.

- The defaults above select iPhone18,2 iOS 27.2.1. This tree also includes 24A446
  (27.0.1) and 24C69 (27.3). The CLI recognizes `duo` (24B91034), but the matching
  OS profile and reviewed tables are absent. Never substitute another build's tables.
- `--out` names the work tree using ASCII letters, digits, `-` or `_`. The builder
  appends the iOS build. It locks `out/kernel/.oneios-tool-build.lock` during shared
  source staging and compilation. If busy, let the active build finish.
- `--no-prelink` compiles only. Alternatively, `--kernel FILE` reuses an existing
  hosted kernel and checks the adjacent `.build.json` profile when present.
  `--reference` builds or reuses a matching RELEASE `reference.macho` beside the kernel.
- The global `--jobs N` or `JOBS` limits workers. Otherwise the builder uses all
  available CPUs. The header preparer caps transfers at 16.

### Outputs and checks

| Directory for this example | Contents |
| --- | --- |
| `out/kernel-inputs/24B156/` | Decoded `kernelcache.macho`, `devicetree.bin` and `SHA256SUMS` |
| `out/kernel/current-hosted-cli-24B156/` | `xnu.macho`, its `.build.json` record, `series.txt` and optional reference |
| `out/kernel/24B156-cli/` | `kernel.kc`, `kernel.kc.hashes` and the build, prelink and binding records |
| `out/kernel-hosted-cli-24B156/`, `out/hosted-device-cli-24B156/` | Compiler work and private board copy |

The [builder](../tools/oneios-tool/crates/oneios-tool/src/build_kernel.rs) reuses both
decoded files if present and the kernelcache matches the OS profile's SHA-256. Otherwise
it reads IPSW members from `INPUTS` or `inputs/<build>/`, fetching missing inputs into
the override or `out/kernel-inputs/<build>/ipsw/`. It decodes the pair concurrently
when possible and checks the cache before publishing the inputs.

Verify the exit status, profile, final kernel digest and import audit. The build ID
identifies inputs, including the board sources. Two builds with the same ID can differ
in bytes. If the audit or stub check fails, inspect `work/kernel.kc.binds.json` and
the error before retrying. A previous output can remain in place.

## How the series is assembled

1. [Hosted build orchestration](../tools/oneios-tool/crates/oneios-kernel/src/hosted_build.rs)
   stages [pinned sources](pins.sh), including Droid-VM's UniXNU fork, ArmDTPlatform,
   ArmCpu, kernel pthread, firehose and AppleKeyStoreState. It archives `kernel/device`
   from `HEAD`, so uncommitted edits there are excluded. It sets the selected
   `os_profile` in the private board copy. The [committed board](device/board.toml)
   retains 24A446 for native builds and generator tests.
2. The fork layers 68 arm64e and four Darwin 26 patches over XNU 12377.121.6.
   The [board series](device/patches/xnu-12377/series) adds 18 Droid-VM patches,
   compiler and host portability fixes and three OneiOS changes. The [profile](profiles/iphone18-2-ios27.md)
   explains selection and class bindings. Apply the [hosted series](patches/oneios-hosted/series)
   individually in order.
3. [UniXNU adaptations](patches/unixnu) retain pinned submodules, provide
   `native_owner_boot_manifest_status` for Xcode's RELEASE link, skip the source seal
   in original mode and invoke the Rust header preparer and sealer.
4. The bootstrap pass collects compile records before the board archives exist.
   `oneios-tool kernel gen board` builds `liboneiosdrivers.a` from
   [drivers/sources.txt](../drivers/sources.txt) and `liboneiosboard.a` from
   Droid-VM's `DroidVMCpufreq.c`. Archive `objects.json` files track source digests.
   Include each new archive in `CONFIG_XNU_EXTRA_LD_ARCHIVES`. After the weak
   `native_source_storage_start` hook, `bsd_init` calls `oneios_board_late_start`
   to attach cpufreq and start the drivers.
5. UniXNU stops before prelink. The Rust builder performs `hosted-fixup`, provider
   checks and any required seal. It writes the final size, SHA-256, patch order,
   configuration, host and redistribution status beside the resulting binary.

`kernel/series-tree.sh` creates a patch development tree with one commit per patch.
Run `kernel/tests/host.sh` for host invariants. The compatibility wrapper
`kernel/build-hosted.sh` forwards older `HOSTED_OUT` workflows to the Rust builder.
Its crypto default differs from `oneios-tool build kernel`.

### Header preparation

`oneios-tool kernel prepare-xnu-source` fills missing DriverKit, DriverKit/crypto and
TrustCache headers. `UNIXNU_DRIVERKIT_TAG` and `UNIXNU_TRUSTCACHE_TAG` select sources.
It caches GitHub contents responses, checks Git blob SHA-1, records SHA-256 and keeps
source-list order across concurrent transfers. Replacing an existing record retains
its position. Requests have a 60-second timeout and retry handling. Tokens
(`GITHUB_TOKEN` or `GH_TOKEN`) go only to `api.github.com` and `raw.githubusercontent.com`.

## Host toolchains

Both hosts need Rust and the pinned upstream tools. OneiOS owns orchestration in Rust.
Upstream dependencies still use Python for UniXNU, archive and storage builders,
Linux source preparation, boot progress, identity, display, GPU and AES generators,
and the Linux `iig`. See the [upstream call inventory](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/kernel/README.md#hosted-build-through-oneios-tool).

### Linux

Install clang, lld, LLVM, Git, Make, CMake, Ninja, Flex, Bison, m4, Autoconf,
Automake, pkg-config, ncurses development headers, libbsd, libuuid, libdispatch,
BlocksRuntime and the upstream Python runtime. Use Swift or libdispatch on Arch,
`libdispatch-dev libblocksruntime-dev` on Debian or `swiftlang libblocksruntime-dev`
on Ubuntu 26.04 (dispatch under `/usr/libexec/swift`). No root, SDK or KDK is required.

- [Toolchain setup](linux/setup-toolchain.sh) builds pinned
  [xnu-linux-toolchain](https://github.com/Allenwdk/xnu-linux-toolchain) tools in
  `out/toolchain`, including cctools-port ld64-956.6, mig, lzfse, unifdef, tcsh and iig.
- [Layout](linux/unixnu-layout.sh) validates tools, libraries, wrapper and UniXNU shims
  before replacing `out/toolchain/unixnu`. It resolves symlinked output paths so
  removing a worktree cannot break the links. A stale layout or broken `ld` link
  triggers regeneration. `UNIXNU_LAYOUT_SRC` overrides the shim checkout. The staged
  PATH supplies xcrun, plutil, pax and codesign, with `HOST_CSH` for doconf.
- The [clang wrapper](linux/clang-wrapper) sets the arm64e target, destructor options,
  ARMv8.5 assembler mode and ld64. Explicit `-fptrauth-intrinsics`, `-fptrauth-calls`
  and `-fptrauth-returns` from the A56 port also cover compilers that omit them.
  Host tests check cc1 receives them.

| Difference from Apple clang | Consequence |
| --- | --- |
| No `__builtin_xnu_type_*` | kalloc types use the data heap, weakening isolation |
| [No `authenticates-null-values` qualifier](device/patches/xnu-12377/oneios-stock-clang-ptrauth.patch) | Null `ucred.cr_label` and IOCircularDataQueue pointers store zero. An Apple-built client authenticating a null field can fail. Exposure in sandbox or AMFI remains unknown. |
| Portable iig | DriverKit RPC `*_Invoke` returns unsupported. No dext runs. |
| `-w` | Errors stop the build, but warnings such as pointer mismatches are hidden. |

### macOS

Use macOS 27 with Xcode 27.2, the iphoneos SDK and Homebrew. [Host setup](lib/host.sh)
uses `/Applications/Xcode.app` or `XCODE_APP`, requires `ALLOW_XCODE=1` for another
version and installs missing `cmake ninja unifdef llvm lld`. To tolerate Apple's
`-Wextern-c-compat` in `ccchacha20poly1305.h`, XNU uses `XNU_BUILD_WERROR=0` and
archive replay uses `CCC_OVERRIDE_OPTIONS='# +-Wno-error'`. Warnings stay in logs.

The native Mac script checks `MACOS_VERSION=26.5` against the XNU profile. Optional
`KDK_HEADERS=1` reads about 200 headers from KDK 26.5.2 25F84 over HTTP. Public
headers suffice by default. A hosted M4 build through 0038 succeeded with Xcode
27.2 27B52 and SDK 27.2. A native Mac VM boot and Linux/Mac code generation
equivalence remain unverified. See [build evidence](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/kernel/README.md#L186-L206).

## Kernel handoff

The kernel is arm64e PAC00 Mach-O `MH_EXECUTE` with `MH_PIE` and
`LC_DYLD_CHAINED_FIXUPS`. Read `LC_UNIXTHREAD` for the entry each time.
The kernel uses 4 KiB pages with a 16 KiB user ABI.

| Target | Entry contract |
| --- | --- |
| [Hosted](../runtime/xnuhost/include/xnuhost/hostcall.h) | vCPU 0 enters on a 256 KiB stack with virtual `boot_args` in x0, `xh_vector` in x1 and `xh_cpu` in x2. RAM is already mapped at `virtBase`. |
| Native VM | DarwinBoot enters physical `_start` at EL1 with physical `boot_args` in x0, interrupts masked and MMU and caches off. XNU rebases itself. |

The [loader](../docs/booter-machine.md) supplies the Apple device tree. ArmDTPlatform
needs `/cpus`, `/arm-io`, `/defaults`, `/options` and a CHRP NVRAM proxy in `/chosen`.
Every CPU needs an E or P `cluster-type` to avoid a `cluster_type_to_pset_type` panic.
ArmCpu uses GICv3 distributor and redistributor windows, SGI or SPI IPIs,
virtual timer PPI 27 and PSCI `CPU_ON`. Userland sees 24 MHz.
See [native link addresses, register counts and boot argument layout](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/kernel/README.md#L207-L230)
for the original pre-hosted binary.

The isolated [VM builder](build-native-vm.sh) uses `oneios_defconfig` without
`CONFIG_XNU_HOSTED=y` under `out/kernel-native-vm/`. `kernel/build-native-vm.sh --check`
checks tools, config and patch availability without building. Generic KVM
(`GUNYAH_OVERLAY=0`) has host evidence. The default [Gunyah overlay](native-vm/gunyah/README.md)
has separate Galaxy S25 SM-S931B boot evidence.

## Releases and licences

- Ship [NOTICE.kernel](NOTICE.kernel) and the build record naming every XNU
  modification (Apple Public Source License 2.0, section 2.2). UniXNU and
  UniXNU-droidvm use BSD-2-Clause-Patent, firehose uses Apache 2.0, and libpthread
  and libplatform use APSL 2.0. See xnu-linux-toolchain for its component licences.
- `--crypto original` is the hosted CLI default. The optional
  [original-provider patch](patches/oneios-hosted/optional/original-corecrypto-only.patch)
  uses the collection's `com.apple.kec.corecrypto` after local prelink. Require
  `releasable: true`, empty `restricted_sources` and no linked internal-use symbols.
  On the first 24A446 candidate the audit found 0 of 1,191 source archive globals
  against 878 in source mode. The 18 remaining `cc*` symbols belonged to APSL XNU.
  [Candidate build and packaging evidence](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/kernel/README.md#releases-and-licences) covers the host.
- `--crypto source` seals at link and again after fixup. Kernels linking UniXNU's
  corecrypto-2023 carry Apple's Internal Use License and **must never ship**.
  The [Gunyah seed](native-vm/gunyah/README.md) has its own provider check.
- Keep all IPSW members, kernelcaches, KDK headers and prelinked collections out of
  Git and releases. Each phone prelinks its own collection. See [releases](../docs/releases.md).
