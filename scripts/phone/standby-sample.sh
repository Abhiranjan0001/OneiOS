#!/usr/bin/env bash
# Read-only standby sampling. Start with the screen already locked.
set -euo pipefail
umask 077
if [[ $# -ne 2 || ! "$1" =~ ^[a-zA-Z0-9_-]+$ || ! "$2" =~ ^[0-9]+$ ]] ||
    (( 10#$2 < 2 || 10#$2 > 120 )); then
    echo 'Usage: ANDROID_SERIAL=SERIAL standby-sample.sh LABEL SAMPLE_COUNT (2–120, five seconds apart)' >&2
    exit 2
fi
: "${ANDROID_SERIAL:?Set ANDROID_SERIAL to the intended phone.}"
label=$1
count=$((10#$2))
tmp=$(mktemp -d)
trap 'rm -rf -- "$tmp"' EXIT
mkfifo -- "$tmp/timer"
exec 9<>"$tmp/timer"
printf 'label\tutc\tguest\tcase_dC\tbattery_dC\tcurrent_uA_raw\tvoltage_uV\tcharge_uAh\tusb_online\tstatus\tcpu_total_ticks\tcpu_idle_ticks\tsuspend_success\n'
for (( i=1; i<=count; ++i )); do
    values=$(timeout 8s adb shell 'su -c sh -s' <<'DEVICE' | tr -d '\r'
read_one() { cat "$1" 2>/dev/null || printf 'NA'; }
b=/sys/class/power_supply/battery
p=$(read_one /data/local/tmp/oneios/session/xnuhost.pid)
guest=0
case "$p" in ''|*[!0-9]*) ;; *) if grep -a -q xnuhost "/proc/$p/cmdline" 2>/dev/null; then guest=1; fi;; esac
printf '%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t' "$guest" "$(read_one "$b/lrp")" "$(read_one "$b/temp")" "$(read_one "$b/current_now")" "$(read_one "$b/voltage_now")" "$(read_one "$b/charge_counter")" "$(read_one /sys/class/power_supply/usb/online)" "$(read_one "$b/status")"
awk '/^cpu / {printf "%.0f\t%.0f\t",$2+$3+$4+$5+$6+$7+$8+$9,$5+$6; exit}' /proc/stat
read_one /sys/power/suspend_stats/success
DEVICE
)
    printf '%s\t%s\t%s\n' "$label" "$(date -u +%FT%TZ)" "$values"
    case_temp=$(cut -f2 <<< "$values")
    LC_ALL=C awk -v t="$case_temp" 'BEGIN{exit !(t~/^[0-9]+$/ && t+0>=150 && t+0<=400)}' ||
        { echo 'Stopped sampling: case sensor missing or above 40°C.' >&2; exit 1; }
    if (( i < count )); then
        IFS= read -r -t 5 -u 9 unused || :
    fi
done
