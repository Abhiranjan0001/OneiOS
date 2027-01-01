# Guest helpers

For hosted XNU, prepare the [guest toolchain](../../docs/build/guest.md), then run
`oneios-tool build helpers core` from the repo root. The [builder](../../tools/oneios-tool/crates/oneios-tool/src/build_helpers.rs)
compiles in parallel, defaults to `arm64e-apple-ios27.0` and signs each Mach-O with the
`oneios-tool ios sign` implementation. Output defaults to `out/userland/helpers`.

`ONEIOS_IOS_TARGET` overrides the compiler target. The builder signs with
`com.apple.private.security.no-container` by default and uses
[custom entitlements](oneios-oslog.entitlements) for the logger. It rejects a
signature report without `arm64e pages=4096`. Compare `cdhashes.txt` with
`owner-trust.json` for the [helpers actually installed](../../docs/guest-startup.md#hosted-xnu).
When the SDK lacks `libproc.h`, `oneios-bootstat` declares `proc_listallpids` and
`proc_name` locally. [24A446's libSystem exports both](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/guest-startup.md#L82-L91).

| Helper | Role | Host build |
| --- | --- | --- |
| [oneios-init](oneios-init.c) | Supervises `services.d/NAME.conf` entries with `enabled/NAME` markers outside launchd. Records logs and status and waits for bootstrap when needed. | Yes |
| [oneios-bootstat](oneios-bootstat.c) | Logs `ONEIOS-GUEST stage=` for BackBoard, SpringBoard, lock and display transitions. | Yes |
| [oneios-seed](oneios-seed.c) | Extracts the [pax seed](../../docs/image-format.md#5-data-seed-dataseed) into new Data, validates paths and records the supplied SHA-256 last. | Yes |
| [oneios-thermal](oneios-thermal.c) | Publishes host thermal pressure to `com.apple.system.thermalpressurelevel`. | Yes |
| [oneios-mg](oneios-mg.c) | Compares MobileGestalt identity, resolution and scale with `identity.expect`. Requires CoreFoundation. | No |
| [oneios-oslog](oneios-oslog.m) | Streams guest logs via `/dev/oneios-oslog`, a file or stdout. Uses separate entitlements. | No |

Use `oneios-tool build helpers host out/helpers-host` (or `--host`) for the four portable
programs. Keep these outputs separate from guest binaries. See [host checks](../tests/host.sh).

The [image hook](../../docs/guest-layout.md#1-how-to-run-it) takes `--helpers DIR`, puts
service binaries in `/private/var/oneios/bin` and records CDHashes in `owner-trust.json`.
The standalone `oneios-seed` goes in `overlay/userland/bin`. Hosted patch 0004 extracts the
seed in the kernel. The [log service](../../docs/guest-startup.md#hosted-log-transport) can
arrive with the 0121 add-on.
Check the enabled services before packaging. Missing `oneios-init` leaves
the service files inactive.

## A debug shell

SSH is optional. On macOS with the iOS SDK and network access, `oneios-tool build helpers all`
includes core, Dropbear 2022.83 and zsh. Use `dropbear` or `zsh` in place of `all` to build
one component. The pinned builds check arm64e signatures with 4 KiB pages.

Including Dropbear enables port 2222 with first-use host keys (`-R`) and public-key login.
Supply the matching zsh and authorized public keys in `/private/var/root/.ssh/authorized_keys`.
[The PTY patch](dropbear-pty.patch) uses the slave name from `openpty` because native
`ttyname` can return null for a working devpts terminal. For a build without SSH, use
a clean core-only output directory. See the [ownervisor and iOSPlus10 provenance](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/userland/helpers/README.md#a-debug-shell).
