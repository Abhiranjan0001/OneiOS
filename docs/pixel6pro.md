# Pixel 6 Pro (raven, GS101)

The [experimental profile](../runtime/bridges/hw/host_device.rs) selects
hosted 2D with a 1440×3120 at 120 Hz fallback. Takeover is unverified.

[julfy-0's iOS 27.2.1 report](https://github.com/akshaynexus/OneiOS/blob/3e2c790c99af753a065a7cd05ecb80178308ed5b/README.md#pixel-6-pro)
records a boot with all cores online, Wi-Fi, Bluetooth, touch and buttons.
Graphics were slow without usable acceleration. Camera failed. Audio and
haptics were untested. The report omits the engine, active driver and
runtime revision.

The [Android 17 record](../profiles/host-pixel-6-pro-gs101.toml) lists kernel
6.1.162, Mali-G78, `/dev/mali0`, `/dev/udmabuf` and `/dev/dri/card0`, without
hardware PAC. CPU frequency policies and input names remain unknown.

In iKernel, the [display code](../runtime/xnuhost/src/ikernel_host/run.rs)
limits the shifted framebuffer layout to this phone. The [Mali fallback](https://github.com/akshaynexus/OneiOS/commit/7e81db679)
keeps `backboardd` on the CPU. Hardware Metal remains unverified.
