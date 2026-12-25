# Stream D — kernel (hosted XNU) patches for AppleAuthStore integration

Date: 2026-12-25. Worktree `/mnt/seagate/GitHub/OneiOS-appleauthstore`, branch
`feat/appleauthstore-integration`. Owner of `kernel/patches/oneios-hosted/**` only. No `git` run by this stream.

Adapted from **UniXNU/AppleAuthStore@`ceacc01`** (XNU patches MPL-2.0; the pager MIT). All four changes are
separate numbered `#if XNU_HOSTED` patches, additive (stock non-hosted behaviour is byte-for-byte unchanged),
ship **on by default** with a documented off switch, and obey the CLAUDE.md guard-before-dereference rule.

## Patch files added (+ series position)

Appended to `kernel/patches/oneios-hosted/series` in this order, **after** `0135-hosted-halt-restart.patch`
(each with a comment block above it):

| # | File | Touches | Applies on top of |
|---|---|---|---|
| 0136 | `0136-auth-store-amfi-inject.patch` | `security/mac_base.c`, `bsd/kern/kern_exec.c` | 0129 (mac_base.c), 0124 (kern_exec.c) |
| 0137 | `0137-csops-entitlements-teamid.patch` | `bsd/kern/kern_proc.c` | pristine (no hosted patch touches kern_proc.c) |
| 0138 | `0138-fairplay-pager.patch` | `osfmk/arm64/oneios_host.c` + new archive `fairplay-pager/` | 0118 (oneios_host.c) |
| 0139 | `0139-vm-apple-protect-decrypt-err.patch` | `osfmk/vm/vm_apple_protect.c` | pristine |

New archive directory `kernel/patches/oneios-hosted/fairplay-pager/`:
`FairPlayPager.c` (463 lines), `FairPlayPagerCore.h` (2541 lines), `README.md`. Vendored MIT, renamed
`unixnu`->`oneios` only; OneiOS default flipped to ON.

### 0136 — exec DYLD inject + AMFI `__mac_syscall(#90)` allowlist
Complements 0124 (does **not** duplicate it: disjoint daemon leaf set, reuses 0124's `oneios_exec_leaf` and
`ONEIOS_APPLEID_INJECT_ENV`). Allowlists the **split** `liboneios-appleid.dylib`, never the combined dylib.
- `security/mac_base.c` (hunk after 0129's `done:` ENOTSUP block; adds `#include <sys/codesign.h>` into 0129's
  XNU_HOSTED include block): AMFI call-90 allowlist that ORs the dyld insertion bits `0xbf` for the gated,
  csid-matched auth+store+cdpd+cloudd+apsd identities. `CS_PLATFORM_BINARY`/signature untouched. **Both
  kill-switches read first**, before `csproc_get_blob(p)` / `copyin` (guard rule).
- `bsd/kern/kern_exec.c` (helper before `exec_extract_strings`, call site after 0124's inject block): adds
  `DYLD_INSERT_LIBRARIES=.../liboneios-appleid.dylib` for the auth/store leaves 0124 omits. Gate read before
  `imgp` is touched.
- Switches: `oneios-auth-compat=` (default **1**, off `=0`), `oneios-store-compat=` (default **1**, off `=0`).

### 0137 — CS_OPS_ENTITLEMENTS_BLOB / CS_OPS_TEAMID from embedded entitlements
`bsd/kern/kern_proc.c`. Additive `#if XNU_HOSTED`; serves entitlements/team-id from the CodeDirectory's embedded
blob for ad-hoc re-signed non-platform apps when AMFI left them empty. Every embedded-blob read NULL/length
guarded. No switch (narrow, safe fallback; off = build without XNU_HOSTED, i.e. not hosted).

### 0138 — FairPlay kernel pager (`fairplay-pager/` archive)
Hooks `text_crypter_create` so `apple_protect_pager` decrypts registered `cryptid=1` pages per page on page-in.
Root-only `/dev/oneios_fp` ioctls `ONEIOS_FP_IOC_{REGISTER,UNREGISTER,FLUSH_ALL,GET_STATS}`; read-only
`sysctl kern.oneios_fp_stats`. Weak-stub + `oneios_board_late_start` call pattern (mirrors 0118); strong
`oneios_fairplay_pager_init()` comes from the compiled archive. Gate + all privilege checks run inside the
archive before any registry/crypto work.
- Switch: `oneios-fp-pager=` (default **1**, ON; `=0` disables the hook, device+sysctl stay up).

### 0139 — vm_apple_protect decrypt failure → KERN_MEMORY_ERROR
One-line behavioural change (guarded `#if XNU_HOSTED`): a FairPlay pager decrypt failure returns
`KERN_MEMORY_ERROR` → clean SIGBUS, instead of the stock `KERN_ABORTED` infinite retry on an undecryptable
`cryptid=1` page. Any other failure keeps `KERN_ABORTED`.

## Switches added and defaults (summary)

| Switch | Patch | Default | Off |
|---|---|---|---|
| `oneios-auth-compat` | 0136 (mac_base + kern_exec) | **on (1)** | `=0` |
| `oneios-store-compat` | 0136 (mac_base + kern_exec) | **on (1)** | `=0` |
| `oneios-fp-pager` | 0138 (fairplay-pager archive) | **on (1)** | `=0` |

(0137 and 0139 have no boot-arg; they are additive, inert on stock/non-hosted builds.) These belong in
`runtime/switches/src/lib.rs` and `docs/switches.md` (Stream E / orchestrator) as:
`oneios-auth-compat` BOOL default 1 off 0; `oneios-store-compat` BOOL default 1 off 0;
`oneios-fp-pager` BOOL default 1 off 0.

## CREDITS / NOTICE entries (orchestrator-merged)

- `kernel/patches/oneios-hosted/fairplay-pager/FairPlayPager.c` + `FairPlayPagerCore.h` — **MIT**, vendored from
  `UniXNU/AppleAuthStore@ceacc01` (`kernel-pager/`). SPDX `MIT` headers kept; "Vendored from
  UniXNU/AppleAuthStore@ceacc01 (MIT); adapted for OneiOS" line added. List in `CREDITS.md` and the release
  add-on NOTICE.
- 0136/0137 XNU patches — derived from `UniXNU/AppleAuthStore@ceacc01` `patches/xnu/apple-auth-store-inject.patch`
  and `patches/xnu/csops-entitlements-teamid.patch` (**MPL-2.0**). The patches modify OneiOS's pinned XNU under
  `#if XNU_HOSTED`; credit the derivation in `CREDITS.md`.

## Orchestrator build wiring needed (outside kernel/patches/oneios-hosted/ — NOT done here)

The `fairplay-pager/` sources are on disk but **not yet compiled/linked**. Pick one:

- **Recommended (Option A, least surface):** compile `fairplay-pager/FairPlayPager.c` into the **existing**
  `fairplay` archive. In `tools/oneios-tool/crates/oneios-kernel/src/build_oneios_fairplay.rs`: add
  `fairplay-pager/FairPlayPager.c` (and `-I kernel/patches/oneios-hosted/fairplay-pager`) as a second source
  into `liboneiosfairplay.a`, and add `_oneios_fairplay_pager_init` to the `REQUIRED` symbol list. No
  `board.toml`/defconfig/`host.sh`/`build-hosted.sh` change (archive count stays 10). It is plain C and links
  beside the C++ fine.
- **Option B (literal "new archive"):** add `Archive::FairplayPager` (lib.rs) + match arm, a new
  `build_oneios_fairplay_pager.rs`, `gen` name `fairplay-pager`, a `board.toml` archive entry, the hosted
  defconfig `CONFIG_XNU_EXTRA_LD_ARCHIVES` force-load (`hosted_device.rs`), the `kernel/build-hosted.sh`
  archive list (`for name in storage board aes keystore fairplay fairplay-pager net ...`), and the
  `kernel/tests/host.sh` archive list + **count 10 -> 11** (lines ~131-134). Also add a host.sh unit test for
  `fairplay-pager/FairPlayPagerCore.h` (vendored test is `tests/test_fairplay_pager.c` in the AppleAuthStore
  ref).

The startup wiring (weak stub + `oneios_board_late_start` call) is already in 0138; both options only add the
strong symbol to the link.

## Validation run here (host-tested only; NOT phone-booted; no QEMU/kernel rebuild per CLAUDE.md)

- `git apply --check` (exact counts, reconstructed bases) passes for all four patches (0136/0137/0138/0139).
- Renamed `fairplay-pager/FairPlayPagerCore.h` `-fsyntax-only`/compiles clean in host/userspace mode.
- `oneios-tool kernel series-check` → exit 0 (series well-formed with the four new entries).

```
$ kernel/tests/host.sh            # (ONEIOS_TOOL set to the prebuilt tool so series/archive checks run)
...
ok 37: 0127: clean-room Data volume VFS content-protection ops (FENCRYPTED, CN_RAW_ENCRYPTED, CLASSKB_OP, BG_ACCESS)
ok 38: 0128: opt-in 24B156 Display relbuf_info (default off, gated hooks, lock-free table and payload tests)
ok 39: 0129: opt-in container mapping + MNT_CPROTECT visflags and capped __mac_syscall ENOTSUP diagnostics
all 39 tests passed
                                  # exit 0

$ .github/scripts/check-invariants.sh
invariants: ok
                                  # exit 0
```

## Caveats / what remains

- Patch hunks were validated against **reconstructed** base files (pinned XNU is not checked out in this
  worktree). The context lines are faithful to the AppleAuthStore source plus the 0124/0129/0118 additions they
  stack on, but the orchestrator must confirm `git apply` of the full series on the actual pinned XNU at
  `oneios-tool build kernel` time. 0136 depends on 0124 (kern_exec.c) and 0129 (mac_base.c); 0138 depends on
  0118 (oneios_host.c) — all three precede the new patches in the series.
- `fairplay-pager/` is not yet compiled into the kernel — needs the orchestrator build wiring above.
- `runtime/switches/src/lib.rs` + `docs/switches.md` entries for the three new boot-args are Stream E /
  orchestrator (outside this stream's ownership) — values listed above.
- Nothing left half-done in `kernel/patches/oneios-hosted/**`: 4 patches + archive + series + README done and
  green on `host.sh` (39/39) and `check-invariants.sh`.
