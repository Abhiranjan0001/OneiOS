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
[ "$#" = 1 ] && [ -f "$1" ] || fail "Pass the local iPad17,3 24A446 IPSW path"
[ ! -e "$dest" ] && [ ! -L "$dest" ] || fail "An ikernel-root already exists"
[ -x "$R/bin/fwprep" ] && [ -x "$R/bin/ikernel" ] && [ -x "$R/lib/guest/reims-graphics.bundle/reims-graphics" ] || fail "Incomplete iKernel runtime"
for proc in ikernel xnuhost; do
    if pidof "$proc" >/dev/null 2>&1; then fail "Stop $proc before setup"; fi
done
echo "Checking iPadOS 27.0.1 IPSW..."
exec 3< "$1"
sum=$(sha256sum < /proc/self/fd/3)
[ "${sum%% *}" = fa93b653cc03c80ee5009302545479cb3b0f7bbaaa43f43a25e70cc328575b7a ] || fail "Wrong or incomplete IPSW"
work=$(mktemp -d "$S/ikernel-setup.XXXXXX")
echo "Preparing in $work"
mkdir "$work/root" "$work/firmware"
"$R/bin/fwprep" install -device iPad17,3 -firmware "$work/firmware" -root "$work/root" -ikernel "$R/bin/ikernel" -local-ipsw <&3
mkdir -p "$work/root/System/Library/Extensions"
[ ! -e "$work/root/$bundle" ] || fail "Unexpected graphics bundle"
cp -R "$R/lib/guest/reims-graphics.bundle" "$work/root/$bundle"
chmod 755 "$work/root/$bundle/reims-graphics"
for part in sbin/launchd .system-volume private/var/.data-volume "$bundle/reims-graphics"; do
    [ -f "$work/root/$part" ] || fail "Missing $part"
done
[ ! -e "$dest" ] && [ ! -L "$dest" ] || fail "Root already exists"
mv -T "$work/root" "$dest"
echo "Native root prepared at $dest"
