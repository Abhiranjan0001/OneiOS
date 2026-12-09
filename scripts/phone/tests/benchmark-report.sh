#!/bin/sh
set -eu
report=$(dirname "$0")/../benchmark-report.sh
log=$(mktemp)
trap 'rm -f "$log"' EXIT HUP INT TERM
cat > "$log" <<'LOG'
[  100.000] I display: 10 s: KMS 1500 queued, 1450 committed, 1400 completed, 22 replaced before completion, 0 stale, 0 unexpected events, 0 copies waited for a buffer, 0 late (> 25 ms), 0 flipped later over 10.2 s; by atomic; flip p50/p95/max 3.0/6.0/10.0 ms (1400 events), interval p50/p95/p99 8.0/12.0/16.0 ms
[  108.000] I display: 10 s: KMS 999 frames (99.9/s)
[  109.000] I thermal: 30 s: host CPU 80% of 800 (sys 10%, user 70%, irq 0%), swap in 0 out 0 KiB/s, xnuhost 12%; battery 38.9 C, Discharging; case 43.0 C, SoC 92.0 C (cpu-0)
[  111.600] I display: 10 s: KMS 700 queued, 681 committed, 600 completed, 40 replaced before completion, 0 stale, 0 unexpected events, 0 copies waited for a buffer, 0 late (> 25 ms), 0 flipped later over 11.6 s; by page flip; flip p50/p95/max 1.0/3.0/7.0 ms (600 events), interval p50/p95/p99 8.0/22.0/29.0 ms
[  117.000] I thermal: heavy (was light; by case): case 46.0 C, SoC ?, battery 40.0 C
[  122.000] I display: 10 s: KMS 1200 queued, 1130 committed, 1100 completed, 30 replaced before completion, 0 stale, 0 unexpected events, 0 copies waited for a buffer, 0 late (> 25 ms), 0 flipped later over 10.4 s; by atomic
[  135.700] I display: 10 s: KMS 1300 queued, 1299 committed, 0 completed, 0 replaced before completion, 0 stale, 0 unexpected events, 0 copies waited for a buffer, 0 late (> 25 ms), 0 flipped later over 13.7 s; by DIRTYFB
LOG
out=$("$report" "$log" motion 89.0 103.0 static 103.0 128.0)
printf '%s\n' "$out" | grep -F '1400 confirmed completions / 10.2 reported s (1 windows) = 137.25 FPS'
printf '%s\n' "$out" | grep -F '1100 confirmed completions / 10.4 reported s (1 windows) = 105.77 FPS'
printf '%s\n' "$out" | grep -F 'p95 12.0 ms / p99 16.0 ms'
printf '%s\n' "$out" | grep -F 'KMS interval p95/p99 unavailable'
printf '%s\n' "$out" | grep -F 'case peak 46.0 C (2 samples)'
printf '%s\n' "$out" | grep -F 'battery peak 40.0 C (2 samples)'
printf '%s\n' "$out" | grep -F 'SoC peak 92.0 C (1 samples)'
printf '%s\n' "$out" | grep -F 'Ignored 1 legacy KMS frame lines'
out=$("$report" "$log")
printf '%s\n' "$out" | grep -F '3100 confirmed completions / 32.2 reported s (3 windows) = 96.27 FPS'
printf '%s\n' "$out" | grep -F 'p95 22.0 ms / p99 29.0 ms'
printf '%s\n' "$out" | grep -F 'not sustained-motion FPS'
if "$report" "$log" a 1 3 b 2 4; then
    printf '%s\n' 'Overlapping windows should fail.' >&2
    exit 1
fi
printf '%s\n' '[  10.000] I thermal: 30 s: host CPU 10%, battery 10.0 C; case 20.0 C, SoC 25.0 C' >> "$log"
if "$report" "$log"; then
    printf '%s\n' 'A timestamp reset should fail.' >&2
    exit 1
fi
