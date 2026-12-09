#!/usr/bin/env bash
# Bounded native-display test for a no-passcode S24 Ultra guest already in takeover.
set -euo pipefail
umask 077
fail() { echo "benchmark-auto: $*" >&2; exit 1; }
[[ $# == 2 || $# == 4 || $# == 6 ]] || fail 'Usage: benchmark-auto.sh OUT lock-wake | OUT safari X Y | OUT apps X1 Y1 X2 Y2 | OUT audio X Y (Play control on current page)'
out=$1 phase=$2
shift 2
case "$phase:$#" in lock-wake:0|safari:2|apps:4|audio:2) ;; *) fail 'Invalid phase or coordinate count' ;; esac
for xy in "$@"; do
    LC_ALL=C awk -v x="$xy" 'BEGIN { exit !(x~/^[0-9]+([.][0-9]+)?$/ && x+0>=1 && x+0<=99) }' || fail 'Coordinates must be 1..99 percent.'
done
tool=${ONEIOS_TOOL:-oneios-tool}
here=$(cd -- "$(dirname -- "$0")" && pwd)
mkdir -- "$out"
phone() { timeout 10s "$tool" phone "$@"; }
adb_cmd() { timeout 8s adb "$@"; }
zone=/sys/class/power_supply/battery/lrp
guard() {
    local sample
    sample=$(adb_cmd shell "su -c 'cat $zone'" | tr -d '\r')
    printf '%s\t%s\n' "$(date -u +%FT%TZ)" "$sample" >> "$out/case.tsv"
    LC_ALL=C awk -v s="$sample" 'BEGIN { exit !(s ~ /^[0-9]+$/ && s+0>=150 && s+0<=400) }' ||
        fail "Invalid or over-40°C case reading (${sample:-unavailable} tenths of °C). Stop and cool the phone."
}
snap() { phone log --file xnuhost > "$1"; }
stamp() { LC_ALL=C awk '/^\[[ \t]*[0-9]+[.][0-9]+\]/ { sub(/^\[[ \t]*/, ""); sub(/\].*$/, ""); if($0+0>m)m=$0+0 } END {if(m)printf "%.3f\n",m; else exit 1}' "$1"; }
cleanup() {
    if snap "$out/xnuhost.log" && [[ -n ${start:-} ]]; then
        LC_ALL=C awk -v start="$start" '/brightness: iOS.s display (on|off) / {
            t=$0; sub(/^\[[ \t]*/, "", t); sub(/\].*$/, "", t)
            if (t+0>start+0) { state=$0; sub(/^.*display /, "", state); sub(/ .*/, "", state); print t "\t" state }
        }' "$out/xnuhost.log" > "$out/panel-events.tsv"
        if [[ "$phase" == lock-wake ]]; then
            awk '$2=="off"{off=1} $2=="on"&&off{n++;off=0} END{printf "Guest confirmed %d complete display off/on cycles.\n",n}' "$out/panel-events.tsv"
        fi
    fi
    rm -f -- "$out/.pace"
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
mkfifo -- "$out/.pace"
exec 9<>"$out/.pace"
rm -- "$out/.pace"
# A fixed animation/media dwell, not a readiness or connection polling loop.
pace() { IFS= read -r -t "$1" -u 9 unused || :; }
swipe() { phone inject swipe "$@"; }
tap() { phone inject tap "$@"; }
power() { guard; phone inject power; }
home() { swipe 50 99.5 50 60; }
guard
snap "$out/start.log"
grep -aq 'guest ready: first frame' "$out/start.log" || fail 'Guest not ready.'
grep -aq 'KMS atomic modeset 1440x3120@120' "$out/start.log" || fail 'Native S24 Ultra 120 Hz modeset not found.'
start=$(stamp "$out/start.log")
case "$phase" in
  lock-wake)
    for i in {1..8}; do
        power; pace 2; power; pace 1; home; pace 3
    done
    ;;
  safari)
    tap "$1" "$2"; pace 2
    for i in {1..15}; do
        guard; swipe 50 76 50 22 --ms 350; pace 1
        guard; swipe 50 22 50 76 --ms 350; pace 1
    done
    ;;
  apps)
    for i in {1..9}; do
        guard; tap "$1" "$2"; pace 1.5; home; pace 1
        guard; tap "$3" "$4"; pace 1.5; home; pace 1
    done
    ;;
  audio)
    tap "$1" "$2"; pace 6
    snap "$out/audio-foreground.log"; guard
    home; pace 10; guard
    snap "$out/audio-home.log"
    power; pace 15; guard; pace 15; guard
    snap "$out/audio-lock.log"
    power; pace 1; home; pace 2
    snap "$out/audio-wake.log"
    ;;
esac
guard
snap "$out/end.log"
end=$(stamp "$out/end.log")
read -r first last < <(LC_ALL=C awk -v a="$start" -v b="$end" 'BEGIN { if (b-a<=24) exit 1; printf "%.3f %.3f\n", a+12, b-12 }')
if ! cmp -s -n 512 "$out/start.log" "$out/end.log"; then fail 'The log changed or restarted during the workload.'; fi
sh "$here/benchmark-report.sh" "$out/end.log" "$phase" "$first" "$last" | tee "$out/report.txt"
echo 'Compare the recorded workload and audible playback before claiming a pass.'
