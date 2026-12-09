#!/usr/bin/env bash
# Boot and run a bounded benchmark against the already staged runtime and image.
set -euo pipefail
umask 077
[[ $# -ge 2 ]] || { echo 'Usage: ANDROID_SERIAL=SERIAL benchmark-cycle.sh NEW_RUN_ROOT PHASE [COORDINATES...]' >&2; exit 2; }
[[ -n ${ANDROID_SERIAL:-} ]] || { echo 'Set ANDROID_SERIAL to the intended S24 Ultra.' >&2; exit 2; }
export ANDROID_SERIAL
root=$1; shift
tool=${ONEIOS_TOOL:-oneios-tool}
here=$(cd -- "$(dirname -- "$0")" && pwd)
cd "$here/../.."
mkdir -- "$root"
s=$(timeout 8s adb shell "su -c 'cat /sys/class/power_supply/battery/lrp'" | tr -d '\r')
LC_ALL=C awk -v s="$s" 'BEGIN {exit !(s~/^[0-9]+$/ && s+0>=150 && s+0<=380)}' ||
    { echo "Case must be 38°C or cooler at start; got ${s:-unavailable} tenths of °C." >&2; exit 1; }
"$tool" phone status > "$root/status-before.txt"
grep -qx 'session: none' "$root/status-before.txt" || { echo 'Another guest session is active.' >&2; exit 1; }
"$tool" phone image-check
"$tool" phone inject power --help >/dev/null
return_guest() {
    local status=$?
    trap - EXIT
    "$tool" phone return --timeout 180 --note 'OneiOS automatic benchmark ended' > "$root/return.txt" 2>&1 || {
        echo "One UI restore not verified; see $root/return.txt." >&2
        (( status != 0 )) || status=1
    }
    cat "$root/return.txt"
    exit "$status"
}
trap return_guest EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
"$tool" cycle --only switch,watch --ready-timeout 90 --name "native120-auto-$(date -u +%H%M%S)"
ONEIOS_TOOL="$tool" "$here/benchmark-auto.sh" "$root/workload" "$@"
