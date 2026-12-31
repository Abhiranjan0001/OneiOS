#!/system/bin/sh
set -eu
umask 077
S=/data/local/tmp/oneios
R=$S/runtime
dest=$S/ikernel-root
bundle=System/Library/Extensions/reims-graphics.bundle
fail() { echo "$*" >&2; exit 1; }
[ "$(id -u)" = 0 ] || fail "Run as root in One UI"
[ "$(getprop ro.product.model)" = SM-X710 ] || fail "Expected SM-X710"
[ "$#" = 1 ] || [ "$#" = 2 ] || fail "Pass --sync, --camera, --restore-camera, --from-app, --test-27-3 <ipsw>, or a local iPad17,3 24A446 IPSW path"
[ -x "$R/bin/fwprep" ] && [ -x "$R/bin/ikernel" ] && [ -x "$R/lib/guest/reims-graphics.bundle/reims-graphics" ] || fail "Incomplete iKernel runtime"
[ -d "$R/lib/guest/TabS9Services.bundle" ] || fail "Missing Tab S9 guest services"
for proc in ikernel ikernel-gpuhost xnuhost; do
    if pidof "$proc" >/dev/null 2>&1; then fail "Stop $proc before setup"; fi
done
sync_services() {
    "$R/bin/fwprep" tab-s9-services -root "$1" -guest "$R/lib/guest/TabS9Services.bundle"
}
if [ "$1" = --camera ] || [ "$1" = --restore-camera ]; then
    # Only the explicitly requested test touches camera settings.
    if [ "$1" = --camera ]; then
        (cd "$S" && sh oneios_switch.sh --check) || fail "Preflight failed before camera setup"
        # The capture graph needs each lens's pixel size, focal length and
        # aperture. Read them from Android's camera HAL (characteristics only,
        # no stream) while One UI owns the cameras.
        [ -x "$R/bin/camctl" ] && grep -aFq oneios-camera-v1 "$R/bin/camctl" || fail "Missing camctl with HAL inventory"
        inv=$S/tmp/tab-s9-camera-inventory
        mkdir -p "$S/tmp"
        toybox timeout -k 1 12 "$R/bin/camctl" --backend hal inventory >"$inv" || fail "camctl HAL inventory failed"
        status=0
        "$R/bin/fwprep" tab-s9-services -root "$dest" -guest "$R/lib/guest/TabS9Services.bundle" -camera -camera-inventory "$inv" || status=$?
        rm -f "$inv"
        exit "$status"
    fi
    exec "$R/bin/fwprep" tab-s9-services -root "$dest" -guest "$R/lib/guest/TabS9Services.bundle" "${1#-}"
fi
if [ "$1" = --sync ]; then
    [ -f "$dest/.system-volume" ] && [ -f "$dest/private/var/.data-volume" ] || fail "Missing prepared volume markers"
    for part in sbin/launchd System/Library/Caches/idroid/registry.bin "$bundle/reims-graphics"; do
        [ -f "$dest/$part" ] && [ -s "$dest/$part" ] || fail "Missing or empty $part"
    done
    [ "$(dd if="$S/disks/disk0s1" bs=1 skip=32 count=4 2>/dev/null)" = NXSB ] || fail "Missing APFS disk header"
    sync_services "$dest"
    exit 0
fi
if [ "$1" = --test-27-3 ]; then
    [ "$#" = 2 ] && [ -f "$2" ] || fail "Pass --test-27-3 <path-to-iPad17,3-27.3-24C69-IPSW>"
    slot=$S/ikernel-24C69
    [ ! -e "$slot/root" ] && [ ! -L "$slot/root" ] || fail "An ikernel-24C69/root already exists"
    [ ! -e "$slot/disks" ] && [ ! -L "$slot/disks" ] || fail "Existing ikernel-24C69/disks, refusing to overwrite it"
    echo "Checking iPadOS 27.3 (24C69) IPSW..."
    exec 3< "$2"
    sum=$(sha256sum < /proc/self/fd/3)
    [ "${sum%% *}" = 78495ab0a7c66f19f71caf95d462f6c6dca87fb1158feab85f128a68994b6bc6 ] || fail "Wrong or incomplete iPadOS 27.3 IPSW"
    mkdir -p "$slot"
    work=$(mktemp -d "$slot/setup.XXXXXX")
    mkdir "$work/root" "$work/firmware"
    "$R/bin/fwprep" install -device iPad17,3 -build 24C69 -firmware "$work/firmware" -root "$work/root" -ikernel "$R/bin/ikernel" -local-ipsw <&3
    mkdir -p "$work/root/System/Library/Extensions"
    [ ! -e "$work/root/$bundle" ] || fail "Unexpected graphics bundle"
    cp -R "$R/lib/guest/reims-graphics.bundle" "$work/root/$bundle"
    chmod 755 "$work/root/$bundle/reims-graphics"
    sync_services "$work/root"
    for part in sbin/launchd .system-volume private/var/.data-volume "$bundle/reims-graphics"; do
        [ -f "$work/root/$part" ] || fail "Missing $part"
    done
    [ "$(dd if="$work/disks/disk0s1" bs=1 skip=32 count=4 2>/dev/null)" = NXSB ] || fail "Missing APFS disk header"
    mv -T "$work/disks" "$slot/disks"
    if ! mv -T "$work/root" "$slot/root"; then
        mv -T "$slot/disks" "$work/disks"
        fail "Could not publish prepared 24C69 root"
    fi
    echo "Side-by-side iPadOS 27.3 (24C69) root prepared at $slot/root (24A446 untouched at $dest)"
    exit 0
fi
[ "$#" = 1 ] || fail "Unexpected arguments"
[ ! -e "$dest" ] && [ ! -L "$dest" ] || fail "An ikernel-root already exists"
[ ! -e "$S/disks" ] && [ ! -L "$S/disks" ] || fail "Existing disks directory, refusing to overwrite it"
if [ "$1" = --from-app ]; then
    inputs=$S/make/inputs
    [ -s "$inputs/DeviceTree.j820ap.im4p" ] || fail "Missing J820 device tree"
    # The image OneOS made on this tablet names its build: 24A446 (iPadOS 27.0.1) or 24C69 (27.3).
    build=$(sed -n 's/^build=//p' "$S/image.conf" 2>/dev/null)
    case "$build" in
        24A446) images="043-68950-668.dmg 043-69086-713.dmg" ;;
        24C69) images="141-81693-101.dmg 141-81604-109.dmg" ;;
        *) fail "The staged image is ${build:-missing}: make an iPadOS 27.0.1 or 27.3 image in OneOS first" ;;
    esac
    verify_image() {
        [ -f "$inputs/$1" ] || fail "Missing $1"
        echo "Checking $1..."
        digest=$(sha256sum "$inputs/$1")
        [ "${digest%% *}" = "$2" ] || fail "Unexpected iPadOS $build image: $1"
    }
    if [ "$build" = 24A446 ]; then
        verify_image 043-68950-668.dmg 8a12cdad43f8f0d33dadcf01a800a560222baf40c05f71374c460ba57ba3a739
        verify_image 043-69086-713.dmg d5b4873d35c85f96eaafaa31c59602b485afe33b5067eff1af67ba31204cdb4a
    else
        # The image set holds these decrypted images as hard links: check each against the hash the
        # image build recorded for its linked file in image.sha256.
        for part in $images; do
            ino=$(stat -c %i "$inputs/$part") || fail "Missing $part"
            linked=$(find "$S/image" -inum "$ino" -type f | head -n 1)
            [ -n "$linked" ] || fail "$part is not part of the staged image"
            want=$(awk -v p="${linked#$S/image/}" '$2 == p { print $1 }' "$S/image.sha256")
            [ -n "$want" ] || fail "No recorded hash for ${linked#$S/image/}"
            verify_image "$part" "$want"
        done
    fi
else
    [ -f "$1" ] || fail "IPSW not found"
    echo "Checking iPadOS 27.0.1 IPSW..."
    exec 3< "$1"
    sum=$(sha256sum < /proc/self/fd/3)
    [ "${sum%% *}" = fa93b653cc03c80ee5009302545479cb3b0f7bbaaa43f43a25e70cc328575b7a ] || fail "Wrong or incomplete IPSW"
fi
work=$(mktemp -d "$S/ikernel-setup.XXXXXX")
echo "Preparing in $work"
mkdir "$work/root" "$work/firmware"
if [ "$1" = --from-app ]; then
    # Isolate the verified plain files from any stale encrypted download.
    for part in $images DeviceTree.j820ap.im4p; do
        ln -s "$inputs/$part" "$work/firmware/$part"
    done
    "$R/bin/fwprep" install -device iPad17,3 -build "$build" -firmware "$work/firmware" -root "$work/root" -ikernel "$R/bin/ikernel" -keep
else
    "$R/bin/fwprep" install -device iPad17,3 -firmware "$work/firmware" -root "$work/root" -ikernel "$R/bin/ikernel" -local-ipsw <&3
fi
mkdir -p "$work/root/System/Library/Extensions"
[ ! -e "$work/root/$bundle" ] || fail "Unexpected graphics bundle"
cp -R "$R/lib/guest/reims-graphics.bundle" "$work/root/$bundle"
chmod 755 "$work/root/$bundle/reims-graphics"
sync_services "$work/root"
for part in sbin/launchd .system-volume private/var/.data-volume "$bundle/reims-graphics"; do
    [ -f "$work/root/$part" ] || fail "Missing $part"
done
[ ! -e "$dest" ] && [ ! -L "$dest" ] || fail "Root already exists"
# iKernel opens disk nodes relative to the root's parent. Move the sparse
# image on the same filesystem without copying its logical 128 GiB.
[ "$(dd if="$work/disks/disk0s1" bs=1 skip=32 count=4 2>/dev/null)" = NXSB ] || fail "Missing APFS disk header"
[ ! -e "$S/disks" ] && [ ! -L "$S/disks" ] || fail "Disks already exist"
mv -T "$work/disks" "$S/disks"
if ! mv -T "$work/root" "$dest"; then
    mv -T "$S/disks" "$work/disks"
    fail "Could not publish prepared root"
fi
echo "Native root prepared at $dest"
