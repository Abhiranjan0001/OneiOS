#!/bin/sh
# engine=gunyah in the switch's preflight, against a fake phone (no root, no phone, nothing started): the engine word is
# taken, /dev/gunyah and the runtime's Gunyah session and the staged images are required, the Galaxy S25 (SM-S931B) is the tested phone and
# every other phone is warned, and xnuhost's takeover checks are not asked. docs/gunyah.md section 5.
set -eu

SELF=$(cd "$(dirname "$0")" && pwd)/$(basename "$0")
ROOT=$(cd "$(dirname "$0")/../.." && pwd)
SWITCH="$ROOT/runtime/scripts/oneios_switch.sh"
TEST_SH=${ONEIOS_TEST_SH:-/bin/sh}

# The switch refuses ONEIOS_TEST_ROOT as root: run unprivileged, as test-cpu-cap.sh does.
if [ "$(id -u)" = 0 ]; then
    command -v unshare >/dev/null 2>&1 || { echo "gunyah engine test: unshare is required to run as an unprivileged user" >&2; exit 1; }
    exec unshare --user --map-user=65534 --map-group=65534 -- "$TEST_SH" "$SELF"
fi

FIXTURE=$(mktemp -d "${TMPDIR:-/tmp}/oneios-gunyah-engine.XXXXXX")
trap 'rm -rf "$FIXTURE"' EXIT
# The kernel the session script picks its host modules for (its uname -r): the Galaxy S25's.
export ONEIOS_GUNYAH_KREL=6.6.127-android15-8
fail() { echo "gunyah engine test: FAIL: $*" >&2; printf '%s\n' "$OUTPUT" >&2; exit 1; }
contains() { printf '%s\n' "$OUTPUT" | grep -F -- "$1" >/dev/null || fail "missing output: $1"; }
lacks() { if printf '%s\n' "$OUTPUT" | grep -F -- "$1" >/dev/null; then fail "unexpected output: $1"; fi; }

mkdir -p "$FIXTURE/bin" "$FIXTURE/dev" "$FIXTURE/data/local/tmp/oneios/control" "$FIXTURE/data/local/tmp/oneos-ios"
cat > "$FIXTURE/bin/getprop" <<'GETPROP'
#!/bin/sh
[ "$1" != ro.product.model ] || cat "$ONEIOS_TEST_ROOT/model"
GETPROP
cat > "$FIXTURE/bin/xnuhost" <<'XNUHOST'
#!/bin/sh
echo "xnuhost was asked: $*" >> "$ONEIOS_TEST_ROOT/xnuhost-asked"
echo 'host-info: device=galaxy-s25 takeover=yes (matched)'
XNUHOST
chmod 700 "$FIXTURE/bin/getprop" "$FIXTURE/bin/xnuhost"
echo SM-S931B > "$FIXTURE/model"

check() { # <engine> [extra env]: the preflight's engine and session mode choice
    ONEIOS_TEST_ROOT="$FIXTURE" ONEIOS_TEST_XNUHOST="$FIXTURE/bin/xnuhost" ONEIOS_ENGINE="$1" ONEIOS_SESSION_MODE=takeover \
        "$TEST_SH" "$SWITCH" --mode-check 2>&1
}

# No /dev/gunyah: refused before anything else.
if OUTPUT=$(check gunyah); then fail 'no /dev/gunyah passed'; fi
contains 'PREFLIGHT REFUSED: engine=gunyah (from the app): this phone has no /dev/gunyah'
: > "$FIXTURE/dev/gunyah"

# /dev/gunyah, but the runtime has no Gunyah session or the files it needs.
R="$FIXTURE/data/local/tmp/oneios/runtime"
mkdir -p "$R/scripts" "$R/bin" "$R/lib/gunyah"
if OUTPUT=$(check gunyah); then fail 'missing Gunyah session script passed'; fi
contains 'has no Gunyah session'
cp "$ROOT/runtime/scripts/oneios_gunyah.sh" "$R/scripts/oneios_gunyah.sh"
chmod 700 "$R/scripts/oneios_gunyah.sh"
for f in bin/oneios-gunyah lib/gunyah/crosvm; do
    if OUTPUT=$(check gunyah); then fail "missing $f passed"; fi
    contains 'Gunyah runtime is incomplete'
    contains "runtime/$f"
    printf '#!/bin/sh\n' > "$R/$f"
    chmod 700 "$R/$f"
done
if OUTPUT=$(check gunyah); then fail 'missing firmware passed'; fi
contains 'Gunyah runtime is incomplete'
contains 'edk2-gunyah.fd'
printf x > "$R/lib/gunyah/edk2-gunyah.fd"

# The host modules of this phone's own kernel branch: 6.1, 6.6 or 6.12, and no other kernel.
mkdir -p "$R/lib/gunyah/mods"
for k in 6.1 6.6 6.12; do
    ONEIOS_GUNYAH_KREL=$k.99-android
    for m in gunyah-host-share gh-unmovable udmabuf; do
        if OUTPUT=$(check gunyah); then fail "missing $m for $k passed"; fi
        contains "$m-gki-$k.ko, the module for this phone's $k kernel"
        printf x > "$R/lib/gunyah/mods/$m-gki-$k.ko"
    done
    if OUTPUT=$(check gunyah); then fail "no guest files passed on $k"; fi
    contains 'Gunyah guest files are not staged'
done
for k in 5.15.1-android13 6.18.1-android17; do
    ONEIOS_GUNYAH_KREL=$k
    if OUTPUT=$(check gunyah); then fail "kernel $k passed"; fi
    contains "host modules for Android kernels 6.1, 6.6 and 6.12 only. This phone runs $k"
done
ONEIOS_GUNYAH_KREL=6.6.127-android15-8

# Refuse a partial guest stage even after the boot disk and OS image are present.
G="$FIXTURE/data/local/tmp/oneos-ios"
for f in droidvm-disk.img os.img systemos.img app.img data.seed; do
    : > "$G/$f"
    if OUTPUT=$(check gunyah); then fail "empty $f passed"; fi
    contains 'Gunyah guest files are not staged'
    contains "oneos-ios/$f"
    contains 'oneios-tool build gunyah stage'
    printf x > "$G/$f"
done
: > "$G/data.img"
if OUTPUT=$(check gunyah); then fail 'empty data.img passed'; fi
contains 'Gunyah data disk is invalid'
printf x > "$G/data.img"

# The Galaxy S25: the tested phone, no warning, and the app's takeover toggle does not reach xnuhost's checks.
OUTPUT=$(check gunyah) || fail 'staged Galaxy S25 was refused'
contains 'Engine: gunyah (from the app): the Galaxy S25, the phone it was tested on'
contains 'MODE OK hosted'
lacks 'WARNING'
[ ! -e "$FIXTURE/xnuhost-asked" ] || fail "xnuhost's takeover checks ran for engine=gunyah"

# The Galaxy S25 Ultra and any other phone: allowed, with the not-tested warning.
for m in SM-S938B SM-S936B SM-S928B; do
    echo "$m" > "$FIXTURE/model"
    OUTPUT=$(check gunyah) || fail "$m was refused"
    contains "WARNING: engine=gunyah (from the app) is alpha and not tested on this phone ($m)."
    contains 'WARNING: It was tested only on the Galaxy S25 (SM-S931B).'
    contains 'MODE OK hosted'
done

# engine=gunyah from xnuhost.conf, and a word that is no engine.
mkdir -p "$FIXTURE/data/local/tmp/oneios/config"
echo 'engine=gunyah' > "$FIXTURE/data/local/tmp/oneios/config/xnuhost.conf"
OUTPUT=$(ONEIOS_TEST_ROOT="$FIXTURE" ONEIOS_TEST_XNUHOST="$FIXTURE/bin/xnuhost" "$TEST_SH" "$SWITCH" --mode-check 2>&1) ||
    fail 'engine=gunyah from xnuhost.conf was refused'
contains 'engine=gunyah (from xnuhost.conf)'
if OUTPUT=$(check kvm); then fail 'engine=kvm passed'; fi
contains "PREFLIGHT REFUSED: engine 'kvm' (from the app) is not xnu, ikernel or gunyah"

echo 'gunyah engine test: pass (needs /dev/gunyah, the Gunyah runtime files and the images, S25 tested, others warned, no xnuhost takeover checks)'
