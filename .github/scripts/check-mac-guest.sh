#!/bin/bash
# CI and release: whether a runtime package can set up OneMacOS (docs/macos-ikernel.md, 4.1).
#   .github/scripts/check-mac-guest.sh PACKAGE.tar.zst
# OneMacOS needs lib/guest-mac/ with Reims graphics (reims-graphics.bundle), audio (iDroidAudio.driver) and DNS
# (idroid-dns). Build them with a full macOS SDK or stage the signed guest from the Mac producer.
# CI warns on developer packages and sets ONEIOS_REQUIRE_MAC_GUEST=1 for runtime releases.
set -euo pipefail
PKG=${1:?usage: check-mac-guest.sh PACKAGE.tar.zst}
d=$(mktemp -d)
trap 'rm -rf "$d"' EXIT
# A package without lib/guest-mac/ makes tar exit non-zero for the member it does not have.
zstd -dc "$PKG" | tar -x -C "$d" --wildcards 'lib/guest-mac/*' 2>/dev/null || true
g="$d/lib/guest-mac"
missing=
[ -f "$g/System/Library/Extensions/reims-graphics.bundle/Contents/MacOS/reims-graphics" ] || missing="$missing reims-graphics.bundle"
[ -f "$g/Library/Audio/Plug-Ins/HAL/iDroidAudio.driver/Contents/MacOS/iDroidAudio" ] || missing="$missing iDroidAudio.driver"
[ -f "$g/usr/libexec/idroid-dns" ] || missing="$missing idroid-dns"
if [ -z "$missing" ]; then
    echo "check-mac-guest: $(basename "$PKG") has lib/guest-mac with reims-graphics.bundle, iDroidAudio.driver and idroid-dns"
    exit 0
fi
msg="$(basename "$PKG") is missing OneMacOS files (lib/guest-mac:$missing). On Linux, set MACOS_SDK to a full MacOSX*.sdk or place it under out/macos-sdk/. Rebuild with oneios-tool build ikernel gpu guest --gpu-parts bundle-mac --guest-parts audio-mac,dns-mac,mac-input before packaging."
echo "::warning title=OneMacOS cannot be set up with this runtime::$msg"
if [ -n "${GITHUB_STEP_SUMMARY:-}" ]; then
    printf '### OneMacOS\n\n%s\n' "$msg" >> "$GITHUB_STEP_SUMMARY"
fi
if [ "${ONEIOS_REQUIRE_MAC_GUEST:-0}" = 1 ]; then
    echo "check-mac-guest: ONEIOS_REQUIRE_MAC_GUEST=1 and the macOS guest files are missing" >&2
    exit 1
fi
