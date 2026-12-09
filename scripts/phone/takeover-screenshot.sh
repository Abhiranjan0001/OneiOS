#!/usr/bin/env bash
# Take a normal iOS screenshot during Samsung takeover; never read scanout.
set -euo pipefail
umask 077
[[ $# == 1 && "$1" == *.png ]] || { echo 'Usage: ANDROID_SERIAL=SERIAL takeover-screenshot.sh NEW_FILE.png' >&2; exit 2; }
: "${ANDROID_SERIAL:?Select the intended Samsung phone.}"
out=$1
[[ ! -e "$out" && ! -L "$out" ]] || { echo 'Choose a new output file.' >&2; exit 2; }
tmp=$(mktemp -d)
remote="/data/local/tmp/oneios-screenshot-$$"
root() { timeout 12s adb shell 'su -c sh -s'; }
cleanup() {
    printf 'rm -f -- %s %s.part\n' "$remote" "$remote" | root >/dev/null 2>&1 || true
    rm -rf -- "$tmp"
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
mkfifo -- "$tmp/timer"
exec 9<>"$tmp/timer"
pause() { IFS= read -r -t "$1" -u 9 unused || :; }
list_png() {
    root <<'DEVICE'
set -e -o pipefail
s=/data/local/tmp/oneios
a="$s/runtime/bin/oneios-tool"
img="$s/data/data.img"
root=/mobile/Media/DCIM
"$a" image apfs-ls --apfs own --volume Data --newest "$img" "$root" |
    awk '$NF~/^[1-9][0-9][0-9]APPLE$/ {print $NF}' |
    while IFS= read -r dir; do
        "$a" image apfs-ls --apfs own --volume Data --newest "$img" "$root/$dir" |
            awk -v d="$dir" '$NF~/^IMG_[0-9][0-9][0-9][0-9][.]PNG$/ {print d "/" $NF}'
    done
DEVICE
}
list_png | LC_ALL=C sort -u > "$tmp/before"
root <<'DEVICE'
set -e
s=/data/local/tmp/oneios
p=$(cat "$s/session/xnuhost.pid")
case "$p" in ''|*[!0-9]*) echo 'No active guest' >&2; exit 2 ;; esac
grep -aq xnuhost "/proc/$p/cmdline"
grep -aq 'session: Android takeover' "$s/session/xnuhost.log"
grep -aq 'guest ready: first frame' "$s/session/xnuhost.log"
awk '/brightness: iOS.s display (on|off) / {seen=1; on=($0~/display on /)} END{exit !(seen&&on)}' "$s/session/xnuhost.log"
awk '($1>=150 && $1<=400) {safe=1} END {exit !safe}' /sys/class/power_supply/battery/lrp
pick() {
    found=
    for n in /sys/class/input/event*; do
        [ "$(cat "$n/device/name" 2>/dev/null)" = "$1" ] || continue
        p=/dev/input/${n##*/}
        getevent -lp "$p" 2>/dev/null | grep -qw "$2" || continue
        [ -z "$found" ] || return 1
        found=$p
    done
    [ -n "$found" ] && echo "$found"
}
power=$(pick pmic_pwrkey KEY_POWER)
vol=$(pick gpio-keys KEY_VOLUMEUP)
release() {
    sendevent "$vol" 1 115 0; sendevent "$vol" 0 0 0
    sendevent "$power" 1 116 0; sendevent "$power" 0 0 0
}
trap release EXIT
# Real iOS screenshot chord, not the return chord (no Volume Down).
sendevent "$power" 1 116 1; sendevent "$power" 0 0 0
sendevent "$vol" 1 115 1; sendevent "$vol" 0 0 0
usleep 65000
DEVICE
pause 6
diff_png() {
    list_png | LC_ALL=C sort -u > "$tmp/after"
    LC_ALL=C comm -13 "$tmp/before" "$tmp/after" > "$tmp/new"
}
diff_png
if [[ ! -s "$tmp/new" ]]; then
    # A second, bounded opportunity for Photos to persist an APFS checkpoint.
    pause 8
    diff_png
fi
[[ $(wc -l < "$tmp/new") -eq 1 ]] || { echo 'No unique new iOS screenshot persisted; nothing copied.' >&2; exit 1; }
shot=$(cat "$tmp/new")
[[ "$shot" =~ ^[1-9][0-9][0-9]APPLE/IMG_[0-9]{4}\.PNG$ ]] || exit 1
printf 'set -e; s=/data/local/tmp/oneios; "$s/runtime/bin/oneios-tool" image apfs-copy --apfs own --volume Data --newest "$s/data/data.img" /mobile/Media/DCIM/%s %s >/dev/null\n' "$shot" "$remote" | root
timeout 12s adb exec-out su -c "cat $remote" > "$tmp/screenshot.png"
sig=$(od -An -tx1 -N8 "$tmp/screenshot.png" | tr -d ' \n')
[[ "$sig" == 89504e470d0a1a0a && $(wc -c < "$tmp/screenshot.png") -le 33554432 ]] ||
    { echo 'The new screenshot was not a supported PNG.' >&2; exit 1; }
( set -o noclobber; cat "$tmp/screenshot.png" > "$out" )
printf 'Guest screenshot saved: %s\n' "$out"
