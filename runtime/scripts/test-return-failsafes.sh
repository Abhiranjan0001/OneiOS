#!/bin/sh
# Exercise oneios_switch.sh and oneios_return.sh against a private fake phone root for
# takeover return failsafe fixes:
#   1. Android 16/17 audioserver return deadlock (#534, #510, #524)
#   2. Display composer discovery and start/restart (#486, #514, #507, #505), HIDL registration (#625, #628)
#   3. Android 14 shmem_enabled sysfs write via shell builtin echo + readback (#503)
set -eu

SELF=$(cd "$(dirname "$0")" && pwd)/$(basename "$0")
SCRIPT_DIR=$(cd "$(dirname "$0")" && pwd)
ROOT=$(cd "$SCRIPT_DIR/../.." && pwd)
SWITCH="$ROOT/runtime/scripts/oneios_switch.sh"
RETURN="$ROOT/runtime/scripts/oneios_return.sh"
TEST_SH=${ONEIOS_TEST_SH:-/bin/sh}
[ -x "$TEST_SH" ] || { echo "return-failsafes test: shell is not executable: $TEST_SH" >&2; exit 1; }

# Production scripts refuse ONEIOS_TEST_ROOT when run as root. Preserve that safeguard in root CI too.
if [ "$(id -u)" = 0 ]; then
    command -v unshare >/dev/null 2>&1 || { echo "return-failsafes test: unshare is required as root" >&2; exit 1; }
    exec unshare --user --map-user=65534 --map-group=65534 -- "$TEST_SH" "$SELF"
fi

TMP_CANDIDATE=${TMPDIR:-/tmp}
[ -d "$TMP_CANDIDATE" ] && [ -w "$TMP_CANDIDATE" ] || TMP_CANDIDATE=/tmp
TMP_BASE=$(cd "$TMP_CANDIDATE" && pwd)
FIXTURE=
cleanup() {
    if [ -n "$FIXTURE" ]; then
        case "$FIXTURE" in
            "$TMP_BASE"/oneios-return-test.*)
                chmod -R u+w "$FIXTURE" 2>/dev/null || true
                rm -rf "$FIXTURE" ;;
            *) echo "return-failsafes test: refusing to remove unexpected fixture path: $FIXTURE" >&2; exit 1 ;;
        esac
        FIXTURE=
    fi
}
trap cleanup EXIT

fail() { echo "return-failsafes test: FAIL: $*" >&2; exit 1; }
contains() {
    printf '%s\n' "$OUTPUT" | grep -F "$1" >/dev/null || fail "missing output: $1"
}
not_contains() {
    if printf '%s\n' "$OUTPUT" | grep -F "$1" >/dev/null; then
        fail "unexpected output: $1"
    fi
}

# Build a fake phone root for full end-to-end oneios_return.sh and --takeover-stops runs.
new_fixture() {
    FIXTURE=$(mktemp -d "$TMP_BASE/oneios-return-test.XXXXXX")
    case "$FIXTURE" in "$TMP_BASE"/oneios-return-test.*) ;; *) fail "unexpected mktemp path: $FIXTURE" ;; esac
    STAGE="$FIXTURE/data/local/tmp/oneios"
    CTL="$STAGE/control"
    BASE="$CTL/base"
    mkdir -p "$FIXTURE/bin" "$FIXTURE/state" "$CTL/base" "$STAGE/config" "$STAGE/image" "$STAGE/session" \
        "$FIXTURE/proc/1/ns" "$FIXTURE/proc/sys/kernel/random" "$FIXTURE/proc/sys/kernel" \
        "$FIXTURE/proc/900" "$FIXTURE/sys/fs/cgroup" "$FIXTURE/sys/power" \
        "$FIXTURE/sys/kernel/mm/transparent_hugepage" \
        "$FIXTURE/vendor/etc/vintf" "$FIXTURE/vendor/etc/init" "$FIXTURE/system/etc/init"

    cp "$RETURN" "$STAGE/oneios_return.sh"
    chmod 700 "$STAGE/oneios_return.sh"

    # Simulated clock in tenths of a second; sleep advances it without wall-clock waiting.
    echo 1000 > "$FIXTURE/state/clock_ds"
    cat > "$FIXTURE/bin/now" <<'FAKE_NOW'
#!/bin/sh
ds=$(cat "$ONEIOS_TEST_ROOT/state/clock_ds" 2>/dev/null || echo 1000)
echo $((ds / 10))
FAKE_NOW
    cat > "$FIXTURE/bin/sleep" <<'FAKE_SLEEP'
#!/bin/sh
t=$ONEIOS_TEST_ROOT
# The watchdog advances the same clock in 2 s steps. Record only the
# display retry interval between composer readiness and ctl.start.
if [ "$1" = 0.5 ] && [ -e "$t/state/composer_ready" ] && [ ! -e "$t/state/sf_started" ]; then
    touch "$t/state/sf_retry"
fi
ds=$(cat "$t/state/clock_ds" 2>/dev/null || echo 1000)
add=$(awk -v s="${1:-1}" 'BEGIN { v = int(s * 10 + 0.5); if (v < 1) v = 1; print v }')
echo $((ds + add)) > "$t/state/clock_ds"
FAKE_SLEEP
    cat > "$FIXTURE/bin/kill" <<'FAKE_KILL'
#!/bin/sh
exit 0
FAKE_KILL
    cat > "$FIXTURE/bin/sync" <<'FAKE_SYNC'
#!/bin/sh
exit 0
FAKE_SYNC
    cat > "$FIXTURE/bin/timeout" <<'FAKE_TIMEOUT'
#!/bin/sh
[ "$2" != lshal ] || echo "$*" >> "$ONEIOS_TEST_ROOT/state/lshal.log"
shift
exec "$@"
FAKE_TIMEOUT
    cat > "$FIXTURE/bin/getenforce" <<'FAKE_GETENFORCE'
#!/bin/sh
echo Enforcing
FAKE_GETENFORCE
    cat > "$FIXTURE/bin/vdc" <<'FAKE_VDC'
#!/bin/sh
exit 0
FAKE_VDC
    cat > "$FIXTURE/bin/am" <<'FAKE_AM'
#!/bin/sh
echo "RUNNING_UNLOCKED"
FAKE_AM
    cat > "$FIXTURE/bin/settings" <<'FAKE_SETTINGS'
#!/bin/sh
echo 0
FAKE_SETTINGS

    cat > "$FIXTURE/bin/getprop" <<'FAKE_GETPROP'
#!/bin/sh
PFILE="$ONEIOS_TEST_ROOT/state/props"
if [ $# -eq 0 ]; then
    cat "$PFILE" 2>/dev/null
    exit 0
fi
sed -n "s/^\[$1\]: \[\(.*\)\]\$/\1/p" "$PFILE" 2>/dev/null | head -n 1
FAKE_GETPROP

    cat > "$FIXTURE/bin/setprop" <<'FAKE_SETPROP'
#!/bin/sh
t=$ONEIOS_TEST_ROOT
PFILE="$t/state/props"
k=$1; v=$2
echo "$k $v" >> "$t/state/setprop.log"
set_p() {
    tmp="$PFILE.tmp.$$"
    grep -v "^\[$1\]: " "$PFILE" 2>/dev/null > "$tmp" || true
    printf '[%s]: [%s]\n' "$1" "$2" >> "$tmp"
    mv -f "$tmp" "$PFILE"
}
case "$k" in
    ctl.stop)
        set_p "init.svc.$v" stopped
        ;;
    ctl.start|ctl.restart)
        case "$v" in
            audioserver)
                if [ -f "$t/state/audio_fail_start" ]; then
                    set_p init.svc.audioserver stopped
                elif [ -f "$t/state/audio_stuck_pid" ]; then
                    set_p init.svc.audioserver running
                else
                    set_p init.svc.audioserver running
                    set_p init.svc_debug_pid.audioserver 202
                    echo 202 > "$t/state/pid.audioserver"
                    if [ -f "$t/state/audio_crash_after_start" ]; then
                        # Simulate audioserver dying while Gate B polls media.audio_policy.
                        set_p init.svc.audioserver stopped
                    fi
                fi
                ;;
            surfaceflinger)
                touch "$t/state/sf_started"
                set_p init.svc.surfaceflinger running
                echo 502 > "$t/state/pid.surfaceflinger"
                ;;
            netd)
                set_p init.svc.netd running
                ;;
            zygote)
                set_p init.svc.zygote running
                echo 900 > "$t/state/pid.system_server"
                if [ -f "$t/state/audio_register_on_system_server" ]; then
                    touch "$t/state/svc.media.audio_policy" "$t/state/svc.media.audio_flinger"
                fi
                ;;
            *)
                if [ ! -f "$t/state/composer_fail_start" ]; then
                    set_p "init.svc.$v" running
                    set_p "init.svc_debug_pid.$v" 402
                    if [ -f "$t/state/composer_auto_restarts_sf" ]; then
                        echo 502 > "$t/state/pid.surfaceflinger"
                    fi
                fi
                ;;
        esac
        ;;
    *)
        set_p "$k" "$v"
        ;;
esac
FAKE_SETPROP

    cat > "$FIXTURE/bin/pidof" <<'FAKE_PIDOF'
#!/bin/sh
f="$ONEIOS_TEST_ROOT/state/pid.$1"
if [ -s "$f" ]; then
    cat "$f"
    exit 0
fi
exit 1
FAKE_PIDOF

    cat > "$FIXTURE/bin/service" <<'FAKE_SERVICE'
#!/bin/sh
# service check <name>
[ "$1" = check ] || exit 1
if [ "$2" = SurfaceFlinger ] && [ ! -e "$ONEIOS_TEST_ROOT/state/audio_at_sf" ]; then
    cat "$ONEIOS_TEST_ROOT/state/pid.audioserver" > "$ONEIOS_TEST_ROOT/state/audio_at_sf"
fi
if [ -e "$ONEIOS_TEST_ROOT/state/svc.$2" ]; then
    echo "Service $2: found"
else
    echo "Service $2: not found"
fi
FAKE_SERVICE

    chmod 700 "$FIXTURE"/bin/*

    # Baseline /proc, /sys, vintf, control/base
    echo "boot-test-1" > "$FIXTURE/proc/sys/kernel/random/boot_id"
    echo "boot-test-1" > "$BASE/boot_id"
    echo "Enforcing" > "$BASE/selinux"
    ln -s "mnt:[4026531840]" "$FIXTURE/proc/1/ns/mnt"
    printf '1 0 1:1 / / rw - ext4 /dev/root rw\n' > "$FIXTURE/proc/1/mountinfo"
    printf '/\n' > "$BASE/mounts"
    echo "system_server" > "$FIXTURE/proc/900/comm"

    echo 101 > "$FIXTURE/state/pid.vold"
    echo 102 > "$FIXTURE/state/pid.keystore2"
    echo 103 > "$FIXTURE/state/pid.servicemanager"
    echo 501 > "$FIXTURE/state/pid.surfaceflinger"
    echo 101 > "$FIXTURE/state/pid.audioserver"
    cat > "$BASE/pids" <<'PIDS'
vold 101
keystore2 102
surfaceflinger 501
servicemanager 103
PIDS

    echo "running" > "$CTL/state"
    echo "1000" > "$CTL/stopped"
    echo "takeover" > "$BASE/mode"
    printf '<manifest><hal><name>android.hardware.graphics.composer3</name></hal></manifest>\n' \
        > "$FIXTURE/vendor/etc/vintf/manifest.xml"
    printf 'always within_size [advise] never deny force\n' \
        > "$FIXTURE/sys/kernel/mm/transparent_hugepage/shmem_enabled"
    printf 'never\n' > "$BASE/shmem_enabled"

    # Default registered services (S24 Ultra fast path)
    touch "$FIXTURE/state/svc.android.hardware.graphics.composer3.IComposer/default" 2>/dev/null || {
        mkdir -p "$FIXTURE/state/svc.android.hardware.graphics.composer3.IComposer"
        touch "$FIXTURE/state/svc.android.hardware.graphics.composer3.IComposer/default"
    }
    touch "$FIXTURE/state/svc.SurfaceFlinger" \
          "$FIXTURE/state/svc.vold" \
          "$FIXTURE/state/svc.installd" \
          "$FIXTURE/state/svc.media.audio_policy" \
          "$FIXTURE/state/svc.media.audio_flinger"

    cat > "$FIXTURE/state/props" <<'PROPS'
[init.svc.vold]: [running]
[init.svc.keystore2]: [running]
[init.svc.servicemanager]: [running]
[init.svc.zygote]: [stopped]
[init.svc.audioserver]: [running]
[init.svc_debug_pid.audioserver]: [101]
[init.svc.vendor.qti.hardware.display.composer]: [running]
[init.svc_debug_pid.vendor.qti.hardware.display.composer]: [301]
PROPS
    cp "$FIXTURE/state/props" "$BASE/props"
}

# Android 17 S23/S23 Ultra DRM takeover stops both services. The unrelated
# HALs queried by 'lshal list -i' can time out even with a live composer.
hidl_fixture() {
    new_fixture
    echo '<manifest><hal format="hidl"><name>android.hardware.graphics.composer</name></hal></manifest>' \
        > "$FIXTURE/vendor/etc/vintf/manifest.xml"
    echo vendor.qti.hardware.display.composer > "$BASE/composer"
    ONEIOS_TEST_ROOT="$FIXTURE" "$FIXTURE/bin/setprop" ctl.stop vendor.qti.hardware.display.composer
    rm -f "$FIXTURE/state/pid.surfaceflinger" "$FIXTURE/state/svc.android.hardware.graphics.composer3.IComposer/default"
    cat > "$FIXTURE/bin/lshal" <<'FAKE_LSHAL'
#!/bin/sh
t=$ONEIOS_TEST_ROOT/state
case "$*" in
    'wait android.hardware.graphics.composer@2.1::IComposer/default')
        touch "$t/composer_ready"
        [ "$(getprop init.svc.vendor.qti.hardware.display.composer)" = running ] || exit 128
        [ ! -e "$t/composer_crash" ] || setprop ctl.stop vendor.qti.hardware.display.composer
        exit "$(cat "$t/wait_status")" ;;
    'list -i -S --types=b --neat')
        [ -f "$t/binderized" ] || exit 124
        cat "$t/binderized" ;;
    *) exit 124 ;;
esac
FAKE_LSHAL
    chmod 700 "$FIXTURE/bin/lshal"
    echo "$1" > "$FIXTURE/state/wait_status"
}

run_return() {
    if OUTPUT=$(ONEIOS_TEST_ROOT="$FIXTURE" ONEIOS_TEST_SH="$TEST_SH" "$TEST_SH" "$RETURN" manual 2>&1); then
        return 0
    else
        rc=$?
        return "$rc"
    fi
}

# --- Test 1a: S24 Ultra fast path (composer running -> ctl.restart, audioserver -> ctl.restart, immediate audio) ---
new_fixture
run_return || { printf '%s\n' "$OUTPUT" >&2; fail "1a: S24 Ultra fast path return failed"; }
contains "Gate B: display, audio and One UI's services up"
contains "shmem_enabled back: never"
contains "One UI restored in place"
[ ! -e "$FIXTURE/state/lshal.log" ] || fail "1a: the AIDL path must not use lshal"
grep -qx 'ctl.restart vendor.qti.hardware.display.composer' "$FIXTURE/state/setprop.log" ||
    fail "1a: expected ctl.restart on running S24 Ultra composer"
grep -qx 'ctl.restart audioserver' "$FIXTURE/state/setprop.log" ||
    fail "1a: expected ctl.restart audioserver"
if grep -qx 'ctl.stop audioserver' "$FIXTURE/state/setprop.log"; then
    fail "1a: must not call ctl.stop audioserver"
fi
[ "$(cat "$CTL/state")" = returned ] || fail "1a: state is not returned"
cleanup
echo "return-failsafes test: pass (1a: S24 Ultra fast path preserved)"

# --- Test 1b: Android 16/17 non-Samsung audioserver deferral to Gate C (#534, #510, #524) ---
new_fixture
rm -f "$FIXTURE/state/svc.media.audio_policy" "$FIXTURE/state/svc.media.audio_flinger"
touch "$FIXTURE/state/audio_register_on_system_server"
run_return || { printf '%s\n' "$OUTPUT" >&2; fail "1b: deferred Android 17 audioserver return failed"; }
contains "deferring audio binder check until system_server starts"
contains "Gate B: display and One UI's services up (audio binder check deferred to Gate C)"
contains "Gate C: deferred audio services registered (media.audio_policy, media.audio_flinger)"
contains "One UI restored in place"
[ "$(cat "$CTL/state")" = returned ] || fail "1b: state is not returned"
cleanup
echo "return-failsafes test: pass (1b: Android 17 audioserver deferred to Gate C succeeds)"

# --- Test 1c: Gate B still failsafes immediately if audioserver is NOT running ---
new_fixture
rm -f "$FIXTURE/state/svc.media.audio_policy" "$FIXTURE/state/svc.media.audio_flinger"
touch "$FIXTURE/state/audio_fail_start"
if run_return; then
    printf '%s\n' "$OUTPUT" >&2
    fail "1c: expected failsafe when audioserver fails to restart"
fi
contains "FAILSAFE: One UI's audioserver did not restart"
grep -qx 'sys.powerctl reboot,oneios-inplace-failsafe' "$FIXTURE/state/setprop.log" ||
    fail "1c: expected failsafe reboot"
cleanup

new_fixture
rm -f "$FIXTURE/state/svc.media.audio_policy" "$FIXTURE/state/svc.media.audio_flinger"
touch "$FIXTURE/state/audio_crash_after_start"
if run_return; then
    printf '%s\n' "$OUTPUT" >&2
    fail "1c-crash: expected failsafe when audioserver stops during Gate B"
fi
contains "FAILSAFE: One UI's audioserver did not restart"
grep -qx 'sys.powerctl reboot,oneios-inplace-failsafe' "$FIXTURE/state/setprop.log" ||
    fail "1c-crash: expected failsafe reboot"
cleanup
echo "return-failsafes test: pass (1c: dead audioserver still failsafes in Gate B)"

# --- Test 1d: Gate C failsafes if deferred media.audio_policy never registers after system_server starts ---
new_fixture
rm -f "$FIXTURE/state/svc.media.audio_policy" "$FIXTURE/state/svc.media.audio_flinger"
if run_return; then
    printf '%s\n' "$OUTPUT" >&2
    fail "1d: expected Gate C failsafe when deferred audio never registers"
fi
contains "deferring audio binder check until system_server starts"
contains "FAILSAFE: One UI's media.audio_policy did not register after system_server started"
grep -qx 'sys.powerctl reboot,oneios-inplace-failsafe' "$FIXTURE/state/setprop.log" ||
    fail "1d: expected failsafe reboot"
cleanup
echo "return-failsafes test: pass (1d: missing deferred audio still failsafes in Gate C)"

# --- Test 2a: oneios_switch.sh --takeover-stops saves MediaTek composer to base/composer, return starts it ---
new_fixture
cat > "$STAGE/config/xnuhost.conf" <<'CONF'
session-mode=takeover
display=drm
CONF
cat > "$FIXTURE/state/props" <<'PROPS'
[init.svc.vold]: [running]
[init.svc.keystore2]: [running]
[init.svc.servicemanager]: [running]
[init.svc.zygote]: [stopped]
[init.svc.audioserver]: [running]
[init.svc_debug_pid.audioserver]: [101]
[init.svc.surfaceflinger]: [running]
[init.svc.vendor.composer-hal-3-0]: [running]
[init.svc_debug_pid.vendor.composer-hal-3-0]: [301]
PROPS
cp "$FIXTURE/state/props" "$BASE/props"
cat > "$FIXTURE/system/etc/init/surfaceflinger.rc" <<'RC'
service surfaceflinger /system/bin/surfaceflinger
    class core animation
RC
cat > "$FIXTURE/vendor/etc/init/mtk-composer.rc" <<'RC'
service vendor.composer-hal-3-0 /vendor/bin/hw/android.hardware.graphics.composer3-service
    interface aidl android.hardware.graphics.composer3.IComposer/default
    class hal animation
RC
OUTPUT=$(ONEIOS_TEST_ROOT="$FIXTURE" ONEIOS_TEST_SH="$TEST_SH" "$TEST_SH" "$SWITCH" --takeover-stops 2>&1) || {
    printf '%s\n' "$OUTPUT" >&2
    fail "2a: --takeover-stops failed"
}
[ "$(cat "$BASE/composer")" = "vendor.composer-hal-3-0" ] ||
    fail "2a: expected base/composer=vendor.composer-hal-3-0, got '$(cat "$BASE/composer" 2>/dev/null)'"
grep -qx 'ctl.stop vendor.composer-hal-3-0' "$FIXTURE/state/setprop.log" ||
    fail "2a: --takeover-stops did not stop vendor.composer-hal-3-0"
# Now composer is [stopped] in live props; run full oneios_return.sh!
: > "$FIXTURE/state/setprop.log"
run_return || { printf '%s\n' "$OUTPUT" >&2; fail "2a: return failed for stopped MediaTek composer"; }
grep -qx 'ctl.start vendor.composer-hal-3-0' "$FIXTURE/state/setprop.log" ||
    fail "2a: expected ctl.start for stopped composer"
if grep -qx 'ctl.restart vendor.composer-hal-3-0' "$FIXTURE/state/setprop.log"; then
    fail "2a: must use ctl.start (not ctl.restart) when composer is stopped"
fi
contains "display: composer vendor.composer-hal-3-0 restarted (was stopped)"
contains "One UI restored in place"
cleanup
echo "return-failsafes test: pass (2a: switch saves MediaTek composer, return restores via ctl.start)"

# --- Test 2b: Return fallback without base/composer finds stopped non-hardcoded composer via base/props & live getprop ---
new_fixture
rm -f "$BASE/composer"
cat > "$FIXTURE/state/props" <<'PROPS'
[init.svc.vold]: [running]
[init.svc.keystore2]: [running]
[init.svc.servicemanager]: [running]
[init.svc.zygote]: [stopped]
[init.svc.audioserver]: [running]
[init.svc_debug_pid.audioserver]: [101]
[init.svc.vendor.mtk-composer3-default]: [stopped]
PROPS
# Also omit it from base/props so live getprop [stopped] matching is directly proven!
grep -v 'mtk-composer3-default' "$FIXTURE/state/props" > "$BASE/props"
run_return || { printf '%s\n' "$OUTPUT" >&2; fail "2b: live getprop stopped composer fallback failed"; }
grep -qx 'ctl.start vendor.mtk-composer3-default' "$FIXTURE/state/setprop.log" ||
    fail "2b: expected ctl.start vendor.mtk-composer3-default"
contains "One UI restored in place"
cleanup
echo "return-failsafes test: pass (2b: stopped composer found via live getprop regex)"

# --- Test 2c: .rc fallback scans /vendor/etc/init/*.rc for android.hardware.graphics.composer ---
new_fixture
rm -f "$BASE/composer"
cat > "$FIXTURE/state/props" <<'PROPS'
[init.svc.vold]: [running]
[init.svc.keystore2]: [running]
[init.svc.servicemanager]: [running]
[init.svc.zygote]: [stopped]
[init.svc.audioserver]: [running]
[init.svc_debug_pid.audioserver]: [101]
[init.svc.vendor.custom_disp_hal]: [stopped]
PROPS
cp "$FIXTURE/state/props" "$BASE/props"
cat > "$FIXTURE/vendor/etc/init/custom-disp.rc" <<'RC'
# service ignored_comment /vendor/bin/hw/android.hardware.graphics.composer3-service
service vendor.custom_disp_hal /vendor/bin/hw/vendor-disp-hal
    interface aidl android.hardware.graphics.composer3.IComposer/default
    class hal animation
RC
run_return || { printf '%s\n' "$OUTPUT" >&2; fail "2c: .rc fallback composer discovery failed"; }
grep -qx 'ctl.start vendor.custom_disp_hal' "$FIXTURE/state/setprop.log" ||
    fail "2c: expected ctl.start vendor.custom_disp_hal from .rc fallback"
contains "One UI restored in place"
cleanup
echo "return-failsafes test: pass (2c: custom composer discovered via /vendor/etc/init/*.rc fallback)"

# --- Test 2d: a responsive composer passes even when a global HAL scan would time out. ---
hidl_fixture 0
run_return || { printf '%s\n' "$OUTPUT" >&2; fail "2d: HIDL wait failed"; }
[ "$(cat "$FIXTURE/state/lshal.log")" = '10 lshal wait android.hardware.graphics.composer@2.1::IComposer/default' ] ||
    fail "2d: expected one bounded lookup of SurfaceFlinger's HIDL interface"
contains "display: composer vendor.qti.hardware.display.composer restarted (was stopped)"
[ -e "$FIXTURE/state/sf_started" ] && [ ! -e "$FIXTURE/state/sf_retry" ] ||
    fail "2d: waited for an old SurfaceFlinger even though it was stopped"
[ "$(cat "$FIXTURE/state/audio_at_sf")" = 202 ] ||
    fail "2d: audioserver restart did not overlap SurfaceFlinger registration"
contains "One UI restored in place"
cleanup
echo "return-failsafes test: pass (2d: S23 HIDL composer restored without listing unrelated HALs)"

# --- Test 2e: a tool without wait can still prove live registration. ---
hidl_fixture 1
echo 'android.hardware.graphics.composer@2.4::IComposer/default   alive' > "$FIXTURE/state/binderized"
run_return || { printf '%s\n' "$OUTPUT" >&2; fail "2e: failed to find live binderized composer"; }
[ "$(grep -c '^5 lshal list ' "$FIXTURE/state/lshal.log")" = 1 ] || fail "2e: expected one bounded fallback"
contains "One UI restored in place"
cleanup
echo "return-failsafes test: pass (2e: live HIDL 2.4 binderized fallback)"

# --- Test 2f: a declaration, a dead registration, and a different instance cannot start One UI. ---
hidl_fixture 128
cat > "$FIXTURE/state/binderized" <<'HALS'
android.hardware.graphics.composer@2.1::IComposer/default declared
android.hardware.graphics.composer@2.4::IComposer/default non-responsive
android.hardware.graphics.composer@2.4::IComposer/default2 alive
HALS
if run_return; then fail "2f: HIDL without a live default composer passed"; fi
contains "FAILSAFE: the display composer (HIDL) did not come back"
grep -qx 'sys.powerctl reboot,oneios-inplace-failsafe' "$FIXTURE/state/setprop.log" ||
    fail "2f: expected failsafe reboot"
if grep -Eq '^ctl\.(re)?start (surfaceflinger|zygote)$' "$FIXTURE/state/setprop.log"; then
    fail "2f: started Android without a live composer"
fi
cleanup
echo "return-failsafes test: pass (2f: HIDL needs a live default composer)"

hidl_fixture 0
touch "$FIXTURE/state/composer_crash"
if run_return; then fail "2g: HIDL composer stopped during registration check"; fi
contains "FAILSAFE: the display composer (HIDL) did not come back"
cleanup
echo "return-failsafes test: pass (2g: HIDL composer must still be running)"

hidl_fixture 0
rm -f "$FIXTURE/state/svc.SurfaceFlinger"
if run_return; then fail "2h: accepted an unregistered SurfaceFlinger"; fi
contains "FAILSAFE: One UI's surfaceflinger did not register"
cleanup
echo "return-failsafes test: pass (2h: HIDL wait still requires live SurfaceFlinger)"

hidl_fixture 124
if run_return; then fail "2i: both HIDL checks timed out"; fi
contains "FAILSAFE: the display composer (HIDL) did not come back"
[ "$(wc -l < "$FIXTURE/state/lshal.log")" -eq 2 ] || fail "2i: repeated a timed-out lookup"
cleanup
echo "return-failsafes test: pass (2i: HIDL timeouts remain bounded and fail safe)"

# --- Test 3a: shmem_enabled restore uses shell builtin echo (never external printf) and verifies readback (#503) ---
new_fixture
cat > "$FIXTURE/bin/printf" <<'TRAP_PRINTF'
#!/bin/sh
if [ "${2:-}" = "never" ]; then
    echo "TRAP: external printf called for shmem_enabled" >&2
    exit 99
fi
exec /usr/bin/printf "$@"
TRAP_PRINTF
chmod 700 "$FIXTURE/bin/printf"
run_return || { printf '%s\n' "$OUTPUT" >&2; fail "3a: shmem_enabled restore failed with printf trap"; }
contains "shmem_enabled back: never"
not_contains "TRAP: external printf"
[ "$(cat "$FIXTURE/sys/kernel/mm/transparent_hugepage/shmem_enabled")" = "never" ] ||
    fail "3a: shmem_enabled not written to never"
cleanup
echo "return-failsafes test: pass (3a: shmem_enabled restored via builtin echo, no external printf)"

# --- Test 3b: shmem_enabled genuinely unwritable (readback disagrees) still triggers Gate A failsafe ---
new_fixture
chmod 444 "$FIXTURE/sys/kernel/mm/transparent_hugepage/shmem_enabled"
if run_return; then
    printf '%s\n' "$OUTPUT" >&2
    fail "3b: expected failsafe when shmem_enabled write fails and readback stays advise"
fi
contains "FAILSAFE: shmem_enabled is advise, was never at the switch, and the write back failed"
grep -qx 'sys.powerctl reboot,oneios-inplace-failsafe' "$FIXTURE/state/setprop.log" ||
    fail "3b: expected failsafe reboot on shmem_enabled readback mismatch"
cleanup
echo "return-failsafes test: pass (3b: shmem_enabled readback mismatch still failsafes)"

# --- Test 3c: static regression guard against Toybox printf '%s\n' into sysfs/configfs nodes ---
if grep -nE "printf '%s\\\\n'.*>.*(SHMEM_EN|CPUFREQ_MAX_LIMIT_NODE|UDC_FILE)" "$SWITCH" "$RETURN"; then
    fail "3c: found unsafe printf '%s\\n' write to sysfs/configfs node"
fi
echo "return-failsafes test: pass (3c: no printf '%s\\n' writes to sysfs/configfs nodes)"

# --- Test 4: the watcher's dmesg notes keep the OOM killer's line when the session's own lines crowd in (#551) ---
# Report 99 (S23 Ultra): six binder "returned -11" lines of xnuhost's pid filled every place the watcher kept, so an
# OOM kill of ikernel-gpuhost a moment earlier could not be seen.
new_fixture
cat > "$FIXTURE/bin/dmesg" <<'DMESG'
#!/bin/sh
echo "[20249.700000] Out of memory: Killed process 19474 (ikernel-gpuhos) total-vm:9000000kB, anon-rss:2000000kB"
echo "[20249.710000] oom_reaper: reaped process 19474 (ikernel-gpuhos), now anon-rss:0kB"
for i in 1 2 3 4 5 6 7 8; do echo "[20249.90000$i] binder: 19399:19422 ioctl c0306201 7bdd61f920 returned -11"; done
echo "[20249.923598] wacom_w90xx 60-0056: [sec_input] enabled_store: [xnuhost] device already enabled"
DMESG
printf '#!/bin/sh\nexit 0\n' > "$FIXTURE/bin/logcat"
chmod 700 "$FIXTURE/bin/dmesg" "$FIXTURE/bin/logcat"
OUTPUT=$(ONEIOS_TEST_ROOT="$FIXTURE" ONEIOS_TEST_SH="$TEST_SH" "$TEST_SH" "$SWITCH" --death-notes 19399 2>&1) || {
    printf '%s\n' "$OUTPUT" >&2
    fail "4: --death-notes failed"
}
contains "kernel: [20249.700000] Out of memory: Killed process 19474 (ikernel-gpuhos)"
contains "kernel: [20249.710000] oom_reaper: reaped process 19474"
contains "kernel: [20249.923598] wacom_w90xx 60-0056: [sec_input] enabled_store: [xnuhost]"
not_contains "returned -11"
cleanup
echo "return-failsafes test: pass (4: the OOM killer's dmesg line survives the session's binder lines)"
