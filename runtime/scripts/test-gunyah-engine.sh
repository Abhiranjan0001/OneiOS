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
p="$ONEIOS_TEST_ROOT/prop.$1"
[ ! -f "$p" ] || cat "$p"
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
for m in SM-S938B SM-S936B SM-S948B; do
    echo "$m" > "$FIXTURE/model"
    OUTPUT=$(check gunyah) || fail "$m was refused"
    contains "WARNING: engine=gunyah (from the app) is alpha and not tested on this phone ($m)."
    contains 'WARNING: It was tested only on the Galaxy S25 (SM-S931B).'
    contains 'MODE OK hosted'
done

# The phone probe (check_device). Each case is refused before One UI stops, and the app reads the exit status.
prop() { if [ -n "$2" ]; then echo "$2" > "$FIXTURE/prop.$1"; else rm -f "$FIXTURE/prop.$1"; fi; }
probe() { # the exit status the app's root script reads
    set +e
    OUTPUT=$(PATH="$FIXTURE/bin:$PATH" ONEIOS_TEST_ROOT="$FIXTURE" ONEIOS_RUNTIME="$R" ONEIOS_GUNYAH_STAGE="$G" \
        ONEIOS_GUNYAH_CONF="$CONF" "$TEST_SH" "$R/scripts/oneios_gunyah.sh" --check-device 2>&1)
    rc=$?
    set -e
    [ "$rc" = "$1" ] || fail "probe: exit $rc, not $1 ($2)"
}
CONF="$FIXTURE/data/local/tmp/oneios/config/xnuhost.conf"
mkdir -p "${CONF%/*}"
started() { printf '%s\n%s\n%s\n' "$1" "$2" "$3" > "$G/.gunyah-start"; }
BOOT=$(cat /proc/sys/kernel/random/boot_id)

# Samsung SM8650 (Galaxy S24 Ultra): blocked while locked or unknown, also with gunyah-force=1. Unlocked, it may try.
echo SM-S928B > "$FIXTURE/model"
prop ro.product.manufacturer samsung
prop ro.soc.model SM8650
probe 3 "lock state unknown"
prop ro.boot.flash.locked 1
prop ro.boot.verifiedbootstate green
probe 3 "locked S24 Ultra"
echo 'gunyah-force=1' > "$CONF"
probe 3 "forced on a locked S24 Ultra"
rm "$CONF"
if OUTPUT=$(check gunyah); then fail 'locked S24 Ultra passed'; fi
contains "PREFLIGHT REFUSED: engine=gunyah (from the app): This phone's locked Samsung SM8650 firmware refuses Gunyah VMs"
prop ro.soc.model ''
prop ro.board.platform pineapple
probe 3 "S24 Ultra by its platform"
prop ro.boot.flash.locked 0
prop ro.boot.verifiedbootstate orange
probe 0 "unlocked S24 Ultra"
# The same chip from another maker, and the locked Galaxy S25, which runs these VMs.
prop ro.boot.flash.locked 1
prop ro.boot.verifiedbootstate green
prop ro.product.manufacturer OnePlus
echo CPH2581 > "$FIXTURE/model"
probe 0 "OnePlus 12"
prop ro.product.manufacturer samsung
prop ro.board.platform sun
echo SM-S931B > "$FIXTURE/model"
probe 0 "locked S25"
started trying another-boot 'FW1 '
probe 0 "the S25 is the tested phone"

# The record of the last start, for this firmware only.
echo SM-S938B > "$FIXTURE/model"
prop ro.boot.bootloader FW1
probe 4 "the phone restarted during a start"
if OUTPUT=$(check gunyah); then fail 'a start that reset the phone passed'; fi
contains 'restarted during its last Gunyah start'
echo 'gunyah-force=1' > "$CONF"
probe 0 "forced after a reset"
rm "$CONF"
prop ro.boot.bootloader FW2
probe 0 "new firmware"
prop ro.boot.bootloader FW1
started refused "$BOOT" 'FW1 '
probe 5 "a refused VM"
contains 'refused the last Gunyah VM'
started ran another-boot 'FW1 '
probe 0 "Gunyah ran here before"
started trying "$BOOT" 'FW1 '
probe 0 "a start of this boot"

# What a session that ends records, with the functions of the real script.
sed -n '/^START_RECORD=/,/^check_device() {/p' "$R/scripts/oneios_gunyah.sh" | sed '$d' > "$FIXTURE/record.sh"
mkdir -p "$G/logs"
record() { # <console> <crosvm log> <want>: begin and settle one start
    rm -f "$G/.gunyah-start"
    printf %s "$1" > "$G/logs/console.log"
    printf %s "$2" > "$G/logs/crosvm.log"
    OUTPUT=$(PATH="$FIXTURE/bin:$PATH" ONEIOS_TEST_ROOT="$FIXTURE" STAGE="$G" CROSVM_PID=1 "$TEST_SH" -ec \
        '. "$0"; begin_start; start_state; settle_start; start_state' "$FIXTURE/record.sh" | tr '\n' ' ')
    [ "$OUTPUT" = "trying $3" ] || fail "a start recorded '$OUTPUT', not 'trying $3'"
}
record 'EFI' '' 'ran '
record '' 'GH-DIAG: GH_VM_START failed' 'refused '
record '' 'bad argument' ''
rm -f "$G/.gunyah-start"

# engine=gunyah from xnuhost.conf, and a word that is no engine.
mkdir -p "$FIXTURE/data/local/tmp/oneios/config"
echo 'engine=gunyah' > "$FIXTURE/data/local/tmp/oneios/config/xnuhost.conf"
OUTPUT=$(ONEIOS_TEST_ROOT="$FIXTURE" ONEIOS_TEST_XNUHOST="$FIXTURE/bin/xnuhost" "$TEST_SH" "$SWITCH" --mode-check 2>&1) ||
    fail 'engine=gunyah from xnuhost.conf was refused'
contains 'engine=gunyah (from xnuhost.conf)'
if OUTPUT=$(check kvm); then fail 'engine=kvm passed'; fi
contains "PREFLIGHT REFUSED: engine 'kvm' (from the app) is not xnu, ikernel or gunyah"

# Gunyah VM RAM sizing (regression for #431: never force 2048 MiB when hugepage pool is tiny).
sed -n '/^compute_gunyah_mem_mib() {/,/^}/p' "$R/scripts/oneios_gunyah.sh" > "$FIXTURE/mem.sh"
check_mem() { # <pool> <coalesce> <safe_tail> <max_mem> <req_mem> <want_rc> <want_mem>
    RC=0
    GOT=$(POOL_MIB="$1" COALESCE_MB="$2" SAFE_TAIL_MIB="$3" MAX_MEM_MIB="$4" MEM_MIB="$5" \
        "$TEST_SH" -c '. "$0"; compute_gunyah_mem_mib >/dev/null; rc=$?; echo "$rc:$MEM_MIB"' "$FIXTURE/mem.sh") || RC=$?
    [ "$RC" -eq 0 ] || fail "compute_gunyah_mem_mib harness failed ($RC)"
    [ "$GOT" = "$6:$7" ] || fail "compute_gunyah_mem_mib($1,$2,$3,$4,$5) gave '$GOT', want '$6:$7'"
}
# Issue #431 repro: 60 MiB hugepages + 6818 MiB safe host tail -> max safe 1408 < 1664 -> refuse cleanly.
check_mem 60 1024 6818 9216 0 1 0
check_mem 60 1024 6818 9216 6500 1 0
# 512 MiB hugepages: auto raises within 1408 MiB 4 KiB Stage-2 cap -> 1888 MiB (< 2048).
check_mem 512 1024 6818 9216 0 0 1888
# 704 MiB hugepages: auto reaches 2048 MiB cleanly (4 KiB tail 1344 <= 1408).
check_mem 704 1024 6818 9216 0 0 2048
# 2048 MiB hugepages: auto gives pool + 1024 - 32 = 3040; explicit 6500 clamps to 2048 + 1408 - 32 = 3424.
check_mem 2048 1024 6818 9216 0 0 3040
check_mem 2048 1024 6818 9216 6500 0 3424

# Gunyah early-boot hugepage preflight (regression for #433: refuse BEFORE stopping One UI).
HP_FAKE_PARAM="$FIXTURE/hp-param"
HP_FAKE_DIR="$FIXTURE/hp-mod"
HP_FAKE_SRC="$R/lib/gunyah/ksu/gh-hugepage-reserve"
mkdir -p "$HP_FAKE_SRC"
printf '#!/system/bin/sh\nexit 0\n' > "$HP_FAKE_SRC/load.sh"
chmod 755 "$HP_FAKE_SRC/load.sh"
check_hp() { # <quick> <want_rc> <want_substr>
    RC=0
    OUTPUT=$(PATH="$FIXTURE/bin:$PATH" ONEIOS_TEST_ROOT="$FIXTURE" ONEIOS_RUNTIME="$R" ONEIOS_GUNYAH_STAGE="$G" \
        ONEIOS_GUNYAH_CONF="$CONF" ONEIOS_GUNYAH_HP_PARAM="$HP_FAKE_PARAM" ONEIOS_GUNYAH_HP_DIR="$HP_FAKE_DIR" \
        ONEIOS_CHECK_QUICK="$1" "$TEST_SH" "$R/scripts/oneios_gunyah.sh" --check-stage 2>&1) || RC=$?
    [ "$RC" -eq "$2" ] || fail "hugepage preflight(quick=$1) exited $RC, want $2"
    [ -z "$3" ] || contains "$3"
}
rm -f "$CONF"
# 1) Unloaded + not installed, quick status check: read-only refusal, does not write hp-mod.
check_hp 1 1 'Tap Switch to install it, then reboot'
[ ! -d "$HP_FAKE_DIR" ] || fail 'quick status check must not mutate hp-mod'
# 2) Unloaded + not installed, real Switch preflight: auto-installs hp-mod and asks for 1 reboot.
check_hp 0 1 'Installed gh-hugepage-reserve'
[ -x "$HP_FAKE_DIR/load.sh" ] || fail 'switch preflight did not install gh-hugepage-reserve'
[ -f "$HP_FAKE_DIR/settings.prop" ] || fail 'switch preflight did not write settings.prop'
# 3) Loaded late with only 66 pages (repro of #433): refuses BEFORE stopping One UI.
mkdir -p "$HP_FAKE_PARAM"
echo 66 > "$HP_FAKE_PARAM/pool_avail"
echo 66 > "$HP_FAKE_PARAM/pool_avail_cma_able"
echo 0  > "$HP_FAKE_PARAM/pool_cma"
check_hp 0 1 'Only 132 MiB of 2 MiB hugepages are reserved'
# 4) gunyah-force=1 overrides the preflight refusal.
echo 'gunyah-force=1' > "$CONF"
check_hp 0 0 ''
rm -f "$CONF"
# 5) Early-boot pool (512 avail + 1536 cma = 4096 MiB): passes preflight cleanly.
echo 512  > "$HP_FAKE_PARAM/pool_avail"
echo 512  > "$HP_FAKE_PARAM/pool_avail_cma_able"
echo 1536 > "$HP_FAKE_PARAM/pool_cma"
check_hp 0 0 ''

echo 'gunyah engine test: pass (probes the phone, needs /dev/gunyah, the Gunyah runtime files and the images, S25 tested, others warned, no xnuhost takeover checks)'
