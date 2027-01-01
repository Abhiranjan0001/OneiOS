# Rust CLI migration record

[CLI reference](../README.md) · [Test scope](tests.md) · [Decisions and open checks](../todo_rust.md)

Use this index to interpret 2026 comparisons. The [original results](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/tools/oneios-tool/commands/migration.md)
identify the retired implementations. Current builds use `oneios-tool`.
The counts below belong to specific runs. Later changes to JSON, tar and plist
[changed file hashes](../todo_rust.md#11-format-compatibility).

## Host comparisons

| Command or group | What matched | Limit |
| --- | --- | --- |
| [`sym`](symbols.md#the-comparison) | Output and exit status on 18/18 address sets on each host. | Mac used real logs. Linux used synthetic chains in the real 24A446 cache. |
| [`sym kernel` and `log panic`](symbols.md#sym-kernel) | `llvm-symbolizer --inlining` on three Linux kernel pairs, 19 panic addresses and 31,605 other addresses per pair (311,605 on one). | The Nov 12 Mac panic and a real phone panic remained open. |
| [`log`](log.md#recorded-evidence) | Two repeatable runs each of 67 commands on four real Mac logs and 33 on two Linux fixtures. | No previous implementation. Fixture coverage varied by report. |
| [`image`](image.md#historical-validation), [`remotezip` and `rangeserve`](package.md#ipsw-inputs) | 138 fixtures, 35/36 Linux cases and two full builds, then 25/25 additional cases including an archive and IPSW over HTTP. | Linux lacked `kernel.kc`. Its missing-file diagnostic differed. |
| [`ioslog`](ioslog.md#the-comparison) | Seven archives compared with Mandiant CSV across archive, image and mounted inputs. APFS recovered earlier valid checkpoints. | [Device traces](../../../docs/build/diagnostics.md#native-phone-validation) provide separate evidence. |
| [`prelink`](prelink.md#historical-validation) | All 12 steps matched on two Linux kernels, including stdout and collections `ffbe95f7…` and `cdd98e7e…`. | The Mac-built collection was outside this comparison. |
| [`kernel`](kernel.md#the-comparison) | Nine board archives (261 files), build and three layout records, 20 kernel and 18 prelink helper fixtures, ten real inputs, board, defconfig and three `host-cc` files. | Two `objects.json` source references changed. Three kernel comparisons differed in 2,074, 2,037 and 2,060 metadata bytes. No live display capture or real KDK extraction. |
| [`package`](package.md#runtime-package-checks) | 91 fixture cases including every refusal rule then present, 19 runtime package checks. | Host checks only. |
| [`ios`](ios.md#historical-host-comparisons) | 96 signing cases, 11 Mach-O reports, every export in 4,723 stubs (4.5 s), Metal tree, build record and sidecar. | Linux, 24A446. |
| [`debug`](ios.md#debug-fixtures) and [`json`](configuration.md#json) | 24 early helper comparisons, then APFS, logs, APK, sparse and tar fixtures. Four JSON unit tests included indentation after edits. | Synthetic inputs. |
| [`image tweaks`](package.md#the-comparison) | 33 cases plus 24A446 seed `27ec4e10…` and six overlay files before the format change. | Root ownership and a phone boot required separate checks. |

## Stand-ins and devices

- [Phone](phone.md#evidence-and-limitations) comparisons matched output and
  staged files for runtime, runtime-as-is and image cases. The Nov 21 suite
  passed 257 checks. [Sparse copies](transfer.md#transfer-evidence) matched
  seven streams and a 32 GiB input using about a quarter of the prior CPU.
  [Stand-in design and macOS results](../todo_rust.md#6-phone-app-and-cycle)
  explain the different totals.
- [App and cycle](cycle.md#test-coverage) passed 103 and 117 checks respectively.
  The S24 Ultra ran staging, switching and `app stage-scripts` in November.
  That evidence excludes a real Gradle build, APK install and complete Rust cycle.
- [`serve`](serve.md#historical-validation) initially passed 21 process and
  12 stand-in checks. Host prelink matched 24/24 files. APFS trees, hashes
  and sums matched independent readers. The [Android builds](tests.md#recorded-results)
  and selected S24 Ultra reads do not validate a full on-device image build.

## Additional ports

- [`a64`](a64.md) came from `akshaynexus/iOSPlus10` (`op10tool`,
  `laurel-sprout`, MIT). Unit tests and the QEMU user-mode instruction
  comparison covered non-PAC ARMv8.0–8.2 Treble targets on the host.
- [CoreFP](corefp.md#recorded-checks) had eight unit tests and 28 host checks
  on Dec 3, including real Apple Music libraries, a synthetic object,
  a mock set and selector traces. [SAPD](ios.md#prepare-a-local-sapd-update)
  tested file layout and real kit materials in a mock tree, including
  [hakios's Mescal library](../../../docs/sapd.md). The [host tests](../../../scripts/sapd/host-test.sh)
  established neither an iOS cross-link nor a boot.
- Experimental iOS 16.5 Xclipse plug-ins build locally with
  `oneios-tool build guest radeon`. `oneios-tool build all --with-radeon`
  includes the validated pair in a local runtime package. Standard release
  defaults and A-series iKernel support remain unchanged.
