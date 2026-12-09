#!/bin/sh
# Operator-led OneiOS benchmark. Never injects input, starts/stops the guest, or changes settings.
set -eu
umask 077
[ "$#" -eq 1 ] || { echo "Usage: sh benchmark-run.sh NEW_OUTPUT_DIRECTORY" >&2; exit 2; }
dir=$1
tool=${ONEIOS_TOOL:-oneios-tool}
here=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
mkdir -- "$dir"
dir=$(CDPATH= cd -- "$dir" && pwd)
fail() { printf '%s\n' "$*" >&2; exit 1; }
snap() {
    "$tool" phone log --file xnuhost > "$dir/.snapshot" || fail "Could not read the phone log."
    stamps=$(LC_ALL=C awk '/^\[[ \t]*[0-9]+[.][0-9]+\]/ {
        s=$0; sub(/^\[[ \t]*/, "", s); sub(/\].*$/, "", s);
        if (!first) first=s; if (s+0>last+0) last=s;
    } END { if (first && last) print first, last; else exit 1 }' "$dir/.snapshot") || fail "No timestamped xnuhost log."
    first=${stamps% *}
    stamp=${stamps#* }
    if [ -z "${session:-}" ]; then session=$first; fi
    [ "$first" = "$session" ] || fail "The log changed boots or was truncated. Use a new run."
    mv -- "$dir/.snapshot" "$dir/xnuhost.log"
}
input() { IFS= read -r answer || fail "Stopped: no input."; [ "$answer" != q ] || fail "Stopped; snapshots retained privately."; }
echo 'Start with a cool phone in a running guest at native resolution and 120 Hz.'
echo 'Keep brightness, page, apps and charging state identical between builds. Stop if the case exceeds 40°C, feels hot, or a thermal warning appears.'
echo 'Type q at a prompt or Ctrl-C to stop. This script does not enforce a live temperature cutoff.'
printf '%s\n' '# label start-xnuhost-seconds end-xnuhost-seconds' > "$dir/workloads.tsv"
set --
for phase in idle lock_wake safari_scroll app_open_close; do
    case "$phase" in
        idle) cue='Leave the home screen untouched for about 60 seconds.' ;;
        lock_wake) cue='For about 60 seconds, repeat lock, wait ~2 seconds, then wake and unlock yourself. Count completed cycles.' ;;
        safari_scroll) cue='With the same long page already loaded, scroll up/down continuously for about 60 seconds. No media or network reloads.' ;;
        app_open_close) cue='For about 60 seconds, alternate Settings and Photos from Home. Return to Home each time, without force-quitting them. Count completed opens.' ;;
    esac
    printf '\n%s: %s\nSet up, then press Enter (q to stop).\n' "$phase" "$cue"
    input
    snap
    start=$stamp
    printf '%s\n' 'Go. Press Enter immediately when done (q to stop).'
    input
    snap
    # The newest pre-phase log record can predate the prompt. Trim 12 seconds at
    # both boundaries, then report only whole KMS intervals inside that range.
    bounds=$(LC_ALL=C awk -v start="$start" -v end="$stamp" 'BEGIN {
        if (end-start < 45) exit 1; printf "%.3f %.3f", start+12, end-12
    }') || fail "Not enough new telemetry for $phase; use a new run."
    begin=${bounds% *}
    end=${bounds#* }
    printf '%s\t%s\t%s\n' "$phase" "$begin" "$end" >> "$dir/workloads.tsv"
    set -- "$@" "$phase" "$begin" "$end"
    printf '%s\n' 'Record cycle count, lag and case reading for this phase in your notes.'
done
sh "$here/benchmark-report.sh" "$dir/xnuhost.log" "$@" > "$dir/report.txt"
cat -- "$dir/report.txt"
printf '\nSaved in %s. Raw logs stay local; review even the summary before sharing.\n' "$dir"
