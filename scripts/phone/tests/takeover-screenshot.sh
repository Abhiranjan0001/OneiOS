#!/usr/bin/env bash
set -euo pipefail
d=$(mktemp -d)
trap 'rm -rf -- "$d"' EXIT
export MOCK_DIR="$d" ANDROID_SERIAL=fixture
cat > "$d/adb" <<'MOCK'
#!/usr/bin/env bash
set -euo pipefail
if [[ "$1" == exec-out ]]; then
    printf 'image-fetched\n' >> "$MOCK_DIR/events"
    printf '%s' 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+aRhkAAAAASUVORK5CYII=' | base64 -d
    exit
fi
script=$(cat)
case "$script" in
  *'image apfs-ls'*)
    echo 100APPLE/IMG_0001.PNG
    if [[ -e "$MOCK_DIR/pressed" ]]; then echo 100APPLE/IMG_0002.PNG; fi
    ;;
  *'image apfs-copy'*)
    [[ "$script" == *'/100APPLE/IMG_0002.PNG '* && "$script" != *'/100APPLE/IMG_0001.PNG '* ]]
    echo new-only >> "$MOCK_DIR/events"
    ;;
  *'sendevent "$vol" 1 115 1'*)
    [[ "$script" != *' 114 1'* ]]
    touch "$MOCK_DIR/pressed"
    ;;
  *'rm -f'*)
    ;;
  *) exit 9 ;;
esac
MOCK
chmod +x "$d/adb"
PATH="$d:$PATH" "$(dirname "$0")/../takeover-screenshot.sh" "$d/actual.png"
[[ "$(od -An -tx1 -N8 "$d/actual.png" | tr -d ' \n')" == 89504e470d0a1a0a ]]
grep -qx new-only "$d/events"
test "$(grep -c image-fetched "$d/events")" -eq 1
