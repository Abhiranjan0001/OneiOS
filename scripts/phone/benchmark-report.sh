#!/bin/sh
# Local OneiOS benchmark report. Reads a single boot's xnuhost.log and writes only aggregates to stdout.
# Usage: benchmark-report.sh LOG [LABEL START END ...]
# START/END are xnuhost monotonic seconds (the bracketed log times), not wall-clock or time since the boot button.
# Example: benchmark-report.sh xnuhost.log static 120.0 240.0 motion 245.0 425.0
# Each labeled range must be disjoint. Without ranges the report is explicitly mixed, not a sustained-motion result.
set -eu

usage() {
    printf '%s\n' 'Usage: benchmark-report.sh LOG [LABEL START END ...]' >&2
    exit 2
}

[ "$#" -ge 1 ] || usage
log=$1
shift
[ -f "$log" ] && [ -r "$log" ] || { printf '%s\n' 'Cannot read the specified log.' >&2; exit 2; }
[ "$(($# % 3))" -eq 0 ] || usage
ranges=
while [ "$#" -gt 0 ]; do
    case "$1" in ''|*[!a-zA-Z0-9_-]*) usage ;; esac
    for time in "$2" "$3"; do
        case "$time" in ''|*[!0-9.]*) usage ;; esac
    done
    ranges="$ranges $1 $2 $3"
    shift 3
done

LC_ALL=C awk -v ranges="$ranges" '
function bad(why) {
    print "benchmark-report: " why
    failed = 1
    exit 2
}
function metric(text, name, sep,    key, fragment) {
    key = name sep "-?[0-9]+([.][0-9]+)? C"
    if (!match(text, key)) return ""
    fragment = substr(text, RSTART, RLENGTH)
    sub("^" name sep, "", fragment)
    sub(/ C$/, "", fragment)
    return fragment
}
function thermal(i, type, reading,    key) {
    if (reading == "") return
    key = i SUBSEP type
    if (!samples[key]++ || reading+0 > maximum[key]) maximum[key] = reading+0
}
function temp_line(i, type,    key) {
    key = i SUBSEP type
    if (samples[key]) printf "  %s peak %.1f C (%d samples)\n", type, maximum[key], samples[key]
    else printf "  %s peak unavailable (no readable samples)\n", type
}
function record_time(t) {
    if (have_time && t + 0.5 < last_time) bad("monotonic times moved backward: use a single boot log")
    if (!have_time || t > last_time) last_time = t
    have_time = 1
}
BEGIN {
    trimmed = ranges
    sub(/^ /, "", trimmed)
    if (trimmed == "") {
        label[1] = "mixed/unannotated"
        n = 1
    } else {
        annotated = 1
        fields = split(trimmed, arg, " ")
        for (j = 1; j <= fields; j += 3) {
            if (arg[j+1] !~ /^[0-9]+([.][0-9]+)?$/ || arg[j+2] !~ /^[0-9]+([.][0-9]+)?$/ ||
                arg[j+1]+0 >= arg[j+2]+0) bad("invalid monotonic window")
            for (i = 1; i <= n; i++)
                if (label[i] == arg[j] || (arg[j+1]+0 < end[i] && arg[j+2]+0 > start[i]))
                    bad("window labels must be unique and windows cannot overlap")
            label[++n] = arg[j]
            start[n] = arg[j+1]+0
            end[n] = arg[j+2]+0
        }
    }
}
/^\[[[:space:]]*[0-9]+[.][0-9]+\]/ {
    t = $0
    sub(/^\[[[:space:]]*/, "", t)
    sub(/\].*$/, "", t)
    t += 0
    if ($0 ~ /display: [0-9]+ s: KMS [0-9]+ queued, [0-9]+ committed, [0-9]+ completed,/ &&
        match($0, / over [0-9]+([.][0-9]+)? s; by (atomic|page flip)([;,]|$)/)) {
        reported = substr($0, RSTART + 6, RLENGTH - 6) + 0
        if (reported <= 0) next
        record_time(t)
        # The runtime prints duration to tenths and monotonic timestamps to milliseconds. Leave a
        # 60 ms guard on the starting boundary instead of crediting a partially overlapping window.
        partial_start = t - reported - 0.06
        for (i = 1; i <= n; i++) {
            if (annotated && (partial_start < start[i] || t > end[i])) continue
            value = $0
            sub(/^.* committed, /, "", value)
            value += 0
            completed[i] += value
            duration[i] += reported
            windows[i]++
            if (match($0, /interval p50\/p95\/p99 [0-9.]+\/[0-9.]+\/[0-9.]+ ms/)) {
                values = substr($0, RSTART, RLENGTH)
                sub(/^interval p50\/p95\/p99 /, "", values)
                sub(/ ms$/, "", values)
                split(values, quantile, "/")
                if (!percentiles[i]++ || quantile[2]+0 > p95[i]) p95[i] = quantile[2]+0
                if (quantile[3]+0 > p99[i]) p99[i] = quantile[3]+0
            }
        }
    } else if ($0 ~ /display: [0-9]+ s: KMS [0-9]+ frames/) {
        legacy++
    }
    if ($0 ~ /thermal: [0-9]+ s: host CPU/ || $0 ~ /thermal: .* \(was .*; by.*\): case /) {
        record_time(t)
        for (i = 1; i <= n; i++) {
            if (annotated && (t < start[i] || t >= end[i])) continue
            thermal(i, "case", metric($0, "case", " "))
            thermal(i, "battery", metric($0, "battery", " "))
            thermal(i, "SoC", metric($0, "SoC", " "))
        }
    }
}
END {
    if (failed) exit 2
    for (i = 1; i <= n; i++) {
        printf "%s", label[i]
        if (annotated) printf " (%.3f to %.3f monotonic s)", start[i], end[i]
        print ":"
        if (windows[i]) {
            printf "  KMS %d confirmed completions / %.1f reported s (%d windows) = %.2f FPS\n", completed[i], duration[i], windows[i], completed[i] / duration[i]
            if (annotated) printf "  Report coverage %.1f%%; excludes partial/unreported time\n", 100 * duration[i] / (end[i] - start[i])
            if (percentiles[i]) printf "  Worst window interval p95 %.1f ms / p99 %.1f ms (%d windows with percentiles; not pooled)\n", p95[i], p99[i], percentiles[i]
            else print "  KMS interval p95/p99 unavailable"
        } else {
            print "  Confirmed KMS FPS unavailable (no complete atomic/page-flip windows)"
        }
        temp_line(i, "case")
        temp_line(i, "battery")
        temp_line(i, "SoC")
    }
    if (legacy) printf "Ignored %d legacy KMS frame lines without a confirmed completion count.\n", legacy
    if (!annotated) print "No annotated workload windows; this is not sustained-motion FPS."
}
' < "$log"
