# Phone controls over MCP

[CLI reference](../README.md)

Configure a trusted client to launch `oneios-tool mcp` over stdio.
Use the absolute executable path if needed. Pin an authorized device before sending input.

## mcp: the phone's screen as a Model Context Protocol server

| Tool | Effect |
| --- | --- |
| `set_serial(serial)` | Sets `--serial` on subsequent calls. `null` restores default adb selection. |
| `screenshot` | Runs `phone screenshot --out FILE`. Returns a PNG from the native iKernel SDR compositor and its private local path. |
| `tap(x, y)` | `phone inject tap` with coordinates in screen percentages (0–100). |
| `swipe(x1, y1, x2, y2, steps?, ms?)` | `phone inject swipe`, default 12 steps in 200 ms. |
| `power_button` | `phone inject power` presses the guest power key once. |
| `type(text)` | Sends 1–128 printable US ASCII characters to the focused field over the `phone inject text` keyboard link. Never sends Return. |
| `seq(steps[])` | Runs one or more `tool` entries from the preceding five actions in order. Stops on the first failure. Earlier actions stand. |

Add `screenshot: true` to an input action or sequence for a final capture.
Each command has 120 s including output collection and 1 MiB per stream.
PNG data travels separately. A timeout stops the process group. Check the field before retrying.

Typing uses a copy of the server executable and a private pipe.
`ONEIOS_TOOL` overrides only the other phone commands.
`cargo test -p oneios-mcp` in the CLI workspace uses a stand-in executable.
