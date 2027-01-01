# S24 Ultra USB watcher

[Boot 36, December 14, 2026](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/usb-watcher.md) started configured with
`sec_charging,adb` on `a600000.dwc3`. The watcher found an unbound controller.
All 36 ordinary writes and four post-rearm writes failed, including two after
replug. The return found `adbd` running and `ffs.ready=1`. One UI restored
the binding with the same daemon PID before the final rearm. Neither the
original unbind cause nor a missing MTP endpoint was established.

## Recovery and rollback

The [watcher](../../runtime/scripts/oneios_switch.sh) samples every three
seconds and spaces repairs 21 seconds apart. Two rearms are available per
debounced connection. A concurrent bind cancels reset. A failed bind records
a recognized errno or `unknown`.

1. Retry the saved configuration. Only if the subsequent manual and normal
   binds both fail may the second rearm request `adb` alone.
2. Require `SM-S928*` takeover, stopped zygote, live cable, debugging and
   repairs enabled, unchanged originally bound controller, matching saved and
   live `sec_charging,adb`, ready configfs and FunctionFS, empty UDC and
   `not attached`. Exclude native mux. Require `ffs.mtp`, `ss_acm.0`, `ffs.adb`,
   `ss_mon.mtp` in order and no `f5`.
3. [Return](../../oneos/recovery.md#6a-usb-and-adb-during-a-session) restores
   the original configuration before zygote and rearms after framework startup.
   No link, ID, persistent property or baseline changes. Roll back the matching
   scripts between sessions. `usb-repair.off` also disables return repairs.

## Evidence

[Host fixtures](../../tools/oneios-tool/tests/phone/usb.sh) passed 71 checks
under Bash as sh and mksh R59. Across ten steady checks, child processes fell
from 136 to 62. Shell reads eliminated 23 `head` and 23 `tr` calls, and sample
reuse removed four `getprop` calls. Boot 35 measured 22.8% of one core for all
recovery watchers combined. USB cost and thermal impact remain unisolated.

Samsung init’s acceptance of adb alone needs device evidence. During an
authorized test, check `oneios-tool phone log --file usb` for uninterrupted
service or `using adb alone for takeover` followed by a bound controller and
`configured`. Verify `phone status` after replug. In `phone log --file return`,
require the original configuration, final rearm and `One UI restored in place`.
