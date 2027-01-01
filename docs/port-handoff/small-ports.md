# CPU compatibility, identity and commpage

| Native module | Contract |
| --- | --- |
| [isa_compat.rs](../../runtime/ikernel/src/isa_compat.rs) | Handle FJCVTZS, PACGA, address PAuth, LDAPR and guest timer reads through the signal context in `sys.rs`. |
| [identity.rs](../../runtime/ikernel/src/identity.rs) | Load firmware defaults and platform identity once. Configure the display before retaining identity references or starting threads. |
| [commpage.rs](../../runtime/ikernel/src/commpage.rs) | Preserve both mappings, offsets, protections, Darwin CPU capabilities, wall-clock offset and the 24 MHz guest timebase. |

`signals.rs` initializes emulation and handles guest `SIGILL` with `ILL_ILLOPC`.
`main.rs` configures the display and `proc.rs` installs the commpage.
The [initial host tests](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/small-ports.md) covered ISA behavior, identity parsing,
display overrides and monotonic time. Fixed-address mappings require a separate
check. Compare `commpage caps … ncpu … mem … timebase 125/3` on the same device.
