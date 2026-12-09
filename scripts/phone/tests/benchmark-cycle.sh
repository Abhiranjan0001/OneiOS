#!/usr/bin/env bash
set -euo pipefail
tmp=$(mktemp -d)
trap 'rm -rf -- "$tmp"' EXIT
test_tool=$(cd -- "$(dirname -- "$0")/.." && pwd)/benchmark-cycle.sh
cat > "$tmp/adb" <<'MOCK'
#!/usr/bin/env bash
case "$*" in
  *'/sys/class/power_supply/battery/lrp'*) ;;
  *) exit 9 ;;
esac
n=$(cat "$MOCK_DIR/calls" 2>/dev/null || echo 0)
printf '%s\n' "$((n+1))" > "$MOCK_DIR/calls"
if (( n == 0 )); then echo 350; else echo 417; fi
MOCK
cat > "$tmp/cli" <<'MOCK'
#!/usr/bin/env bash
printf '%s\n' "$*" >> "$MOCK_DIR/commands"
case "$*" in
  'phone status') echo 'session: none' ;;
  'phone image-check'|'phone inject power --help'|cycle\ *|phone\ return\ *) ;;
  'phone log --file xnuhost') echo '[ 2.000] test log' ;;
  *) exit 9 ;;
esac
MOCK
chmod +x "$tmp/adb" "$tmp/cli"
if PATH="$tmp:$PATH" MOCK_DIR="$tmp" ONEIOS_TOOL="$tmp/cli" ANDROID_SERIAL=fake \
    "$test_tool" "$tmp/run" lock-wake > "$tmp/output" 2>&1; then
    echo 'Expected the above-target workload to fail.' >&2; exit 1
fi
grep -q 'above\|over-40°C' "$tmp/output"
grep -q $'\t417$' "$tmp/run/workload/case.tsv"
grep -q '^cycle --only switch,watch' "$tmp/commands"
grep -q '^phone return ' "$tmp/commands"
! grep -qx 'phone inject power' "$tmp/commands"
