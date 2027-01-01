# Galaxy S25 Ultra UI geometry

[geometry.c](geometry.c) adapts the SM-S938U measurements from
[emiliauh/OneiOS](https://github.com/emiliauh/OneiOS/commit/f1508a665fcb279fe7c9f3b97e514711423453cd).
Identify the model separately. The C helper calculates portrait cutout and compact
Dynamic Island placement for the 480-, 440- and 360-point tiers. Landscape returns
only keyboard insets. Unmeasured sizes such as 393×852 points are unsupported.

[Host tests](tests/host.sh) cover geometry and keyboard bounds. The fork's Boot 11A
tested a corner mask. This helper draws nothing, changes no display settings and
has no runtime or packaged renderer. Landscape keyboard changes still need phone validation.
