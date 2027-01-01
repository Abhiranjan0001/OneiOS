# Galaxy S25 Gunyah patches

[Cris](https://github.com/crisazas) booted iOS 27 at native EL1 on the Galaxy S25
SM-S931B with these patches on OneiOS `c801314e`. The [VM builder](../../build-native-vm.sh)
applies the overlay in an isolated worktree by default (`GUNYAH_OVERLAY=1`).
Hosted XNU uses a separate series.

On Linux, `oneios-tool build gunyah kernel-seed --build 24A446` builds that guest
seed locally. Omit `--build` to include 24C69, 24B156 and 24A446. The [guest kit](../../../docs/gunyah.md#on-phone-setup-with-the-guest-kit)
prelinks the matching collection on the phone. `oneios-tool kernel gen gunyah-storage`
generates storage support and `oneios-tool build gunyah disk` installs `efi/unixnu.toml`
on the boot disk.

## Provenance and local changes

Keep Cris's files verbatim from [crisazas/OneOS at f7d1d9a7](https://github.com/crisazas/OneOS/tree/f7d1d9a7/ios)
(branch `ios`), including `storage/GunyahDataBlock.cpp` and `efi/unixnu.toml`.
Refresh upstream patches from `ios/patches/{oneios,droid-vm-unixnu,unixnu-droidvm}`
into `oneios/`, `armcpu/` and `unixnu-droidvm/` respectively.

Cris contributed these files under Apache 2.0. The underlying projects retain
their licences (OneiOS MIT, UniXNU and UniXNU-droidvm APSL-2.0 / BSD-2-Clause-Patent,
Apple XNU APSL-2.0).

Keep OneiOS adaptations separate. `oneios/0013-native-vm-launch-constraint-data.patch`
and `oneios/oneos-gunyah-launch-constraint-data.patch` supply [iOS 27.3 launch data](../../prelink/README.md#amfi-and-launch-constraints).
`seed/original-corecrypto.patch` selects the collection's provider for distribution.
Packaging rejects kernels linked to the internal-use source archive.
