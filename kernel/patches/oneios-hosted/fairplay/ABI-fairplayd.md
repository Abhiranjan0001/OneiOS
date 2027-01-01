# fairplayd.H2 IOKit ABI evidence

The iPhone18,2 iOS 27.0.1 24A446 `fairplayd.H2` binary (arm64e, 18.2 MB)
exposes four immediate selectors. All 209 visible IOKit method calls use
`IOConnectCallStructMethod`. The import table contains no scalar, generic or
asynchronous call variant. See the [bridge contract](README.md#selector-contract)
for OneiOS operation names and the [device results](README.md#evidence-and-diagnosis)
for later observations.

## Matching and opening

The code signature grants `com.apple.private.FairPlayIOKitUserClient.access`
and exactly two `com.apple.security.iokit-user-client-class` entries,
`com_apple_driver_FairPlayIOKitUserClient` and `AvpFairPlayUserClient`.
All four plaintext FairPlayIOKit/name hits lie in `__LINKEDIT` around file
offset 18,177,600. The 12 `IOServiceMatching` sites (diversity `0x3f34`)
use stack strings. They do not establish 12 distinct service names.

Five `IOServiceOpen` sites use diversity `0xb8cd`. Two supply type 0 at
`text+0x48bec` and `text+0x1fd0c8`. The other types are computed. Two sites
use a frame-relative `x1`. The cause
remains unresolved.

## Immediate selectors

The table gives unslid addresses and observed buffer shapes. In shared-buffer
calls, consume the input before writing the result. `x5` points to output length.

| Selector | Sites | Structure arguments | Evidence |
|---|---|---|---|
| 21 (`0x15`) | 6 | 552 bytes (`0x228`). Five share input and output, often at frame+0x10 | `0x100579088`, `0x1007859f8`, `0x100789dc0`, `0x1008637c8`, `0x1009b8280`, `0x100b53f48` |
| 22 (`0x16`) | 1 | NULL, zero input. Output `sp+0x84`, length `sp+0x88` | `0x10026df80–0x10026df98` |
| 23 (`0x17`) | 1 | NULL, zero input. Output `sp+0x74`, length `sp+0x88` | `0x1003b1e40–0x1003b1e58` |
| 26 (`0x1a`) | 2 | 16 bytes in place, length at `sp` | `0x1003e2900–0x1003e2918`, `0x10002d2a8–0x10002d2bc` |

These shapes suggest a structured operation, two queries and a small control
operation. Elsewhere `0x400` and `0x228` buffers appear to stage IPC. The other
199 sites compute the selector from runtime state and tables. Static inspection
cannot assign those numbers, rule out 0–10 or classify operations by content.

### Separate adid observation

On an S24 Ultra, `/usr/libexec/adid` at `0x10000fd80` called **100** with
144 bytes in and out. `ADIProvisioningEnd` failed with −43004 after the
bridge returned `0xe00002c7`. Sign-in failed despite working App Store and
Weather. This evidence comes from a [device log](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/kernel/patches/oneios-hosted/fairplay/ABI-fairplayd.md#selector-100--adids-provisioning-call-f-a-live-boot-2026-12-10),
outside the `fairplayd.H2` sample. OneiOS interprets the frame as provisioning.
The log cannot establish the semantics of each field.

## Other channels

| Channel | Evidence |
|---|---|
| Mach RPC | 17 `mach_msg` sites, `NDR_record` and five `mig_*` imports. One 0x460-byte receive suggests a MIG service |
| XPC | Four `xpc_connection_create_mach_service` sites, dictionary data/integer operations, sync replies, audit tokens and peer signing requirements. Info.plist names `com.apple.fairplayd.xpc` and `.serial` |
| Bootstrap and notifications | `bootstrap_check_in`, `bootstrap_look_up`, two `bootstrap_port` imports, notify post/check/register/cancel and `com.apple.fairplayd.resync-fpkeybag` |
| Event loop | `CFMachPortCreate/Invalidate/GetPort`, `CFFileDescriptor*`, `kevent` and `kqueue` |
| Identity and authorization | Five `MGCopyAnswer` calls with unresolved keys, `AKDevice`, `MCProfileConnection`, `SecTaskCreateWithAuditToken`, `SecTaskCopyValueForEntitlement`, `audit_token_to_au32` and `proc_pidpath` |
| Storage and diagnostics | `open_dprotected_np`, `container_system_path_for_identifier` and `ptrace` |

## Evidence quality

The [original static record](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/kernel/patches/oneios-hosted/fairplay/ABI-fairplayd.md) used `llvm-objdump` and `strings` with
`__text` base `0x100000c40`. Chained imports numbered 0–179. Only 44 entries
were visible in `__auth_got` (34 at `0x101118038`), `__got` (7 at `0x101118148`)
and `__auth_ptr` (3 at `0x101118180`). Including `__const` and `__data` gave
208 binds and 56,272 rebases. `DYLD_CHAINED_PTR_ARM64E_USERLAND24` uses ordinal
bits 0–23, next 51–61 in eight-byte units, bind 62 and auth 63.

Of 6,296 indirect calls, sites were attributed from nearby `x17` loads and
the bound slot's diversity, cross-checked against argument shapes. Of 203
distinct nonzero discriminators, the IOKit values cited here had no collisions.
Six blocks bindings shared `0x6ae1` and two XPC bindings shared `0x824c`.
`mach_msg` (`0x4ac4` or GOT diversity 0) matched option word `0x03000006`.
`IOConnectCallStructMethod` (`0x8ddd`) matched the six-argument shape.

| Bound import | Slot |
|---|---|
| `IOConnectCallStructMethod` | `0x101106c28` |
| `IOServiceOpen` | `0x101108340` |
| `IOServiceMatching` | `0x1011077b8` |
| `IOServiceGetMatchingServices` | `0x101107d00` |
| `IOIteratorNext` | `0x101108438` |
| `IOObjectRelease` | `0x1011072f8` |
| `IOMainPort` | `0x101107ca0` |
| `mach_msg` | `0x1011071f8` |
| `MGCopyAnswer` | `0x101108138` |
