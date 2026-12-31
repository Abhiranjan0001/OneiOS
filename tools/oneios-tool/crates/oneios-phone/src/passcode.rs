//! Explicit recovery of the native iKernel software screen passcode.
use crate::adb::{Adb, STAGE};
use anyhow::Result;

#[derive(clap::Subcommand)]
pub enum Command {
    /// Clear the software passcode in the default guest root while iOS is stopped
    Reset,
}

pub(crate) fn run(adb: &Adb, command: Command) -> Result<()> {
    match command {
        Command::Reset => reset(adb),
    }
}

fn reset(adb: &Adb) -> Result<()> {
    adb.need_root()?;
    adb.refuse_in_session()?;
    let script = format!(
        r#"set -eu
S={STAGE}
fail() {{ echo "passcode: $*" >&2; exit 1; }}
[ -d "$S" ] && [ ! -L "$S" ] || fail 'stage missing or linked'
cd -P "$S" && [ "$(pwd -P)" = "$S" ] || fail 'stage is redirected'
if pidof xnuhost ikernel >/dev/null 2>&1; then fail 'iOS is running'; fi
state=$(sh bin/oneios_root.sh status </dev/null) || fail 'cannot determine session status'
printf '%s\n' "$state" | grep -q '^@@RESULT session none ' || fail 'iOS session is active or starting'
case "$(cat control/state 2>/dev/null || true)" in
    starting|running|returning) fail 'iOS session is active or transitioning' ;;
esac
for config in config/xnuhost.conf image/overlay/userland/xnuhost.conf; do
    if [ -f "$config" ] && grep -Eq '^[[:space:]]*ikernel-root[[:space:]]*=' "$config"; then
        fail 'custom iKernel root requires separate recovery'
    fi
done
for d in ikernel-root ikernel-root/private ikernel-root/private/var ikernel-root/private/var/mobile ikernel-root/private/var/mobile/Library ikernel-root/private/var/mobile/Library/Preferences; do
    [ -d "$d" ] && [ ! -L "$d" ] || fail "guest directory missing or linked: $d"
done
file=ikernel-root/private/var/mobile/Library/Preferences/org.oneios.passcode
if [ -L "$file" ]; then fail 'verifier is a symbolic link'; fi
if [ ! -e "$file" ]; then echo 'passcode: no software passcode exists in the default guest root'; exit 0; fi
[ -f "$file" ] || fail 'verifier is not a regular file'
if pidof xnuhost ikernel >/dev/null 2>&1; then fail 'iOS started during recovery'; fi
rm "$file" || fail 'cannot remove verifier'
echo 'passcode: software passcode reset in the default guest root'
"#
    );
    print!("{}", adb.root_ok(&script, "resetting the software passcode")?);
    Ok(())
}
