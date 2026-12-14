//! Normal iOS screenshot in takeover. Do not read DRM scanout or existing photo payloads.
use crate::adb::{Adb, STAGE};
use anyhow::{bail, ensure, Context, Result};
use std::collections::BTreeSet;
use std::io::{Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const DCIM: &str = "/mobile/Media/DCIM";
const PNG: &[u8; 8] = b"\x89PNG\r\n\x1a\n";
const MAX_BYTES: u64 = 32 * 1024 * 1024;

// The switch runs both engines with session-mode=takeover. Only --mode ikernel
// mounts a directory as the guest root. A data.img can still exist from a prior boot.
const SESSION: &str = r#"
live() {
    marker="$s/session/xnuhost.pid"
    [ ! -L "$s" ] && [ ! -L "$s/session" ] && [ ! -L "$marker" ] && [ -f "$marker" ] || return 1
    [ ! -e "$s/session/return.request" ] || return 1
    p=$(cat "$marker") || return 1
    case "$p" in ""|*[!0-9]*) return 1 ;; esac
    cmd=$(tr "\000" " " < "/proc/$p/cmdline") || return 1
    case "${cmd%% *}" in */xnuhost|xnuhost) ;; *) return 1 ;; esac
    case "$cmd " in
        *" --mode ikernel "*) echo "$p ikernel" ;;
        *" --mode takeover "*) echo "$p takeover" ;;
        *) return 1 ;;
    esac
}
"#;

#[derive(Clone, Copy)]
struct Session {
    pid: u32,
    native: bool,
}

impl Session {
    fn current(adb: &Adb) -> Result<Self> {
        let value = adb.root(&format!("s={STAGE}\n{SESSION}\nlive\n"))?;
        let Some((pid, mode @ ("ikernel" | "takeover"))) = value.out.trim().split_once(' ') else {
            bail!("Start an iOS takeover session first.");
        };
        let pid = pid.parse::<u32>()?;
        ensure!(value.ok() && pid > 0, "No active guest.");
        Ok(Self { pid, native: mode == "ikernel" })
    }

    fn guard(self) -> String {
        let mode = if self.native { "ikernel" } else { "takeover" };
        format!("s={STAGE}\n{SESSION}\npid={}\nengine={mode}\n[ \"$(live)\" = \"$pid $engine\" ] || exit 2\n", self.pid)
    }
}

fn apple_folder(s: &str) -> bool {
    s.len() == 8 && s.ends_with("APPLE") && s.as_bytes()[0] != b'0' && s.as_bytes()[..3].iter().all(u8::is_ascii_digit)
}

fn screenshot_name(s: &str) -> bool {
    s.len() == 12 && s.starts_with("IMG_") && s.ends_with(".PNG") && s.as_bytes()[4..8].iter().all(u8::is_ascii_digit)
}

fn listing(adb: &Adb, path: &str) -> Result<String> {
    let script = format!(
        "{STAGE}/runtime/bin/oneios-tool image apfs-ls --apfs own --volume Data --newest {STAGE}/data/data.img {path}\n"
    );
    adb.root_ok(&script, "checking the guest screenshot directory")
}

// Reject links at each component and stay in this directory for both listing
// and transfer. The listing contains names only, never photo contents.
const NATIVE_DCIM: &str = r#"
cd "$s" || exit 2
for component in ikernel-root private var mobile Media DCIM; do
    [ ! -L "$component" ] && cd -P "$component" || exit 2
done
[ "$(pwd -P)" = "$s/ikernel-root/private/var/mobile/Media/DCIM" ] || exit 2
"#;

const NATIVE_LIST: &str = r#"
for d in [1-9][0-9][0-9]APPLE; do
    [ ! -L "$d" ] || exit 2
    [ -d "$d" ] || continue
    for f in "$d"/IMG_[0-9][0-9][0-9][0-9].PNG; do
        [ ! -L "$f" ] || exit 2
        [ -f "$f" ] && echo "$f"
    done
done
[ "$(live)" = "$pid $engine" ] || exit 2
"#;

fn native_name(name: &str) -> bool {
    name.split_once('/').is_some_and(|(dir, file)| apple_folder(dir) && screenshot_name(file))
}

fn snapshots(adb: &Adb, session: Session) -> Result<BTreeSet<String>> {
    if session.native {
        let result = adb.root(&format!("{}{NATIVE_DCIM}{NATIVE_LIST}", session.guard()))?;
        ensure!(result.ok(), "Could not check the active iKernel guest's DCIM directory.");
        ensure!(result.out.lines().all(native_name), "Unexpected native screenshot name.");
        return Ok(result.out.lines().map(str::to_owned).collect());
    }
    let mut result = BTreeSet::new();
    for dir in listing(adb, DCIM)?.lines().filter_map(|line| line.split_whitespace().last()).filter(|s| apple_folder(s))
    {
        let path = format!("{DCIM}/{dir}");
        for name in listing(adb, &path)?
            .lines()
            .filter_map(|line| line.split_whitespace().last())
            .filter(|s| screenshot_name(s))
        {
            result.insert(format!("{path}/{name}"));
        }
    }
    Ok(result)
}

fn select_new<'a>(before: &'a BTreeSet<String>, after: &'a BTreeSet<String>) -> Result<&'a str> {
    let mut diff = after.difference(before);
    let Some(shot) = diff.next() else {
        bail!("No new screenshot was saved. Use iOS Settings > General > Screen Capture: disable Full-Screen Previews and select SDR, then retry.")
    };
    if diff.next().is_some() {
        bail!("More than one new PNG appeared; no photo was copied.");
    }
    Ok(shot)
}

fn guest_chord_script(session: Session) -> String {
    format!(
        "{}{}",
        session.guard(),
        r#"
set -e
awk -v pid="$pid" -v engine="$engine" '
    /xnuhost: session ABI / {
        active=($0 ~ /xnuhost: session ABI 1, mode takeover, pid / && $NF == pid)
        takeover=ready=on=0
    }
    active && /session: Android takeover/ { takeover=1 }
    active && /guest ready: first frame/ { ready=1 }
    active && engine=="ikernel" && /ikernel: panel power / { on=($0~/panel power on,/) }
    active && engine=="takeover" && /brightness: iOS.s display (on|off|aod) / { on=($0~/display on /) }
    END {exit !(active && (engine=="ikernel" || takeover) && ready && on)}
' "$s/session/xnuhost.log" || { echo 'The current guest must be ready and its display fully on in takeover'; exit 2; }
awk '($1>=150 && $1<=400) {safe=1} END {exit !safe}' /sys/class/power_supply/battery/lrp
pick() {
    found=
    for n in /sys/class/input/event*; do
        [ "$(cat "$n/device/name" 2>/dev/null)" = "$1" ] || continue
        x=/dev/input/${n##*/}
        getevent -lp "$x" 2>/dev/null | grep -qw "$2" || continue
        [ -z "$found" ] || return 1
        found=$x
    done
    [ -n "$found" ] && echo "$found"
}
power=$(pick pmic_pwrkey KEY_POWER)
vol=$(pick gpio-keys KEY_VOLUMEUP)
[ "$(live)" = "$pid $engine" ] || exit 2
release() {
    set +e
    sendevent "$vol" 1 115 0; sendevent "$vol" 0 0 0
    sendevent "$power" 1 116 0; sendevent "$power" 0 0 0
}
trap release EXIT
sendevent "$power" 1 116 1; sendevent "$power" 0 0 0
sendevent "$vol" 1 115 1; sendevent "$vol" 0 0 0
usleep 65000
"#
    )
}

fn native_stream(session: Session, shot: &str) -> Result<String> {
    ensure!(session.native && native_name(shot), "Invalid native screenshot.");
    let (dir, _) = shot.split_once('/').unwrap();
    // Check the open descriptor itself before sending any bytes. A shell
    // redirection follows links, so checking just the pathname is insufficient.
    Ok(format!(
        r#"exec 2>/dev/null
{guard}{NATIVE_DCIM}
[ ! -L {dir} ] && [ ! -L {shot} ] && [ -f {shot} ] || exit 2
exec 3< {shot} || exit 2
fd=/proc/$$/fd/3
[ "$(readlink "$fd")" = "$(pwd -P)/{shot}" ] && [ -f "$fd" ] && [ "$fd" -nt "$s/session/xnuhost.pid" ] || exit 2
[ "$(stat -Lc %h "$fd")" = 1 ] && [ "$(stat -Lc %s "$fd")" -le {MAX_BYTES} ] || exit 2
[ "$(live)" = "$pid $engine" ] && cat <&3 && [ "$(live)" = "$pid $engine" ] && echo DONE
"#,
        guard = session.guard()
    ))
}

fn fetch(adb: &Adb, session: Session, shot: &str, out: &Path) -> Result<()> {
    let id = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
    let tmp = format!("/data/local/tmp/oneios-screenshot-{}-{id}", std::process::id());
    let result = (|| -> Result<()> {
        let stream = if session.native {
            native_stream(session, shot)?
        } else {
            let script = format!(
                "{}umask 077\n{STAGE}/runtime/bin/oneios-tool image apfs-copy --apfs own --volume Data --newest {STAGE}/data/data.img {shot} {tmp}\n",
                session.guard()
            );
            adb.root_ok(&script, "extracting only the new guest screenshot")?;
            format!("{}cat {tmp} && [ \"$(live)\" = \"$pid $engine\" ] && echo DONE", session.guard())
        };
        let mut child = adb.exec_out(&adb.root_cmd(&stream))?;
        let mut bytes = Vec::new();
        let max = MAX_BYTES + b"DONE\n".len() as u64;
        let read = child.stdout.take().context("no screenshot stream")?.take(max + 1).read_to_end(&mut bytes);
        if read.is_err() || bytes.len() as u64 > max {
            let _ = child.kill();
        }
        let status = child.wait()?;
        read?;
        let bytes = bytes.strip_suffix(b"DONE\n").context("Screenshot stream interrupted or session changed.")?;
        if !status.success() || !complete_png(bytes) {
            bail!("The new file was not a complete PNG within the screenshot size limit.");
        }
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(out)
            .with_context(|| format!("creating {}", out.display()))?;
        if let Err(err) = f.write_all(bytes) {
            drop(f);
            let _ = std::fs::remove_file(out);
            return Err(err.into());
        }
        Ok(())
    })();
    if !session.native {
        let _ = adb.root(&format!("rm -f -- {tmp} {tmp}.part\n"));
    }
    result
}

fn complete_png(bytes: &[u8]) -> bool {
    if bytes.len() as u64 > MAX_BYTES || !bytes.starts_with(PNG) {
        return false;
    }
    let mut rest = &bytes[PNG.len()..];
    let mut data = false;
    let mut first = true;
    while rest.len() >= 12 {
        let size = u32::from_be_bytes(rest[..4].try_into().unwrap()) as usize;
        if size > rest.len() - 12 {
            return false;
        }
        let (chunk, tail) = rest.split_at(12 + size);
        let mut crc = flate2::Crc::new();
        crc.update(&chunk[4..8 + size]);
        if crc.sum().to_be_bytes() != chunk[8 + size..] {
            return false;
        }
        match &chunk[4..8] {
            b"IHDR" if first && size == 13 => (),
            b"IHDR" => return false,
            _ if first => return false,
            b"IDAT" => data |= size > 0,
            b"IEND" => return size == 0 && data && tail.is_empty(),
            _ => (),
        }
        first = false;
        rest = tail;
    }
    false
}

pub fn run(adb: &Adb, out: &Path) -> Result<()> {
    if out.extension().and_then(|s| s.to_str()) != Some("png") || std::fs::symlink_metadata(out).is_ok() {
        bail!("Choose a new .png output file.");
    }
    adb.need_root()?;
    let session = Session::current(adb)?;
    let before = snapshots(adb, session)?;
    adb.root_ok(&guest_chord_script(session), "taking a normal iOS screenshot in takeover")?;
    // Allow the standard Photos save/checkpoint to finish; no device polling.
    std::thread::park_timeout(Duration::from_secs(12));
    let after = snapshots(adb, session)?;
    let new = select_new(&before, &after)?;
    fetch(adb, session, new, out)?;
    println!("Guest screenshot saved to {}. The original remains in iOS Photos.", out.display());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_new_names_in_numbered_stock_camera_folders() {
        assert!(apple_folder("100APPLE"));
        assert!(screenshot_name("IMG_0012.PNG"));
        for bad in ["../100APPLE", "012APPLE", "100APL", "é0APPLE"] {
            assert!(!apple_folder(bad));
        }
        for bad in ["IMG_1111.JPG", "IMG_0000.PNG;touch", "IMG_É11.PNG", "IMG_11111.PNG"] {
            assert!(!screenshot_name(bad));
        }
        let before = BTreeSet::from(["old".to_owned()]);
        assert!(select_new(&before, &before).is_err());
        assert_eq!(select_new(&before, &BTreeSet::from(["old".into(), "new".into()])).unwrap(), "new");
        assert!(select_new(&before, &BTreeSet::from(["old".into(), "new".into(), "other".into()])).is_err());
    }

    #[test]
    fn chord_guards_takeover_and_cannot_send_the_return_key_pair() {
        let script = guest_chord_script(Session { pid: 42, native: false });
        assert!(script.contains("session: Android takeover"));
        assert!(script.contains("guest ready: first frame"));
        assert!(script.contains("trap release EXIT"));
        assert!(!script.contains("1 114"));
        assert!(script.contains("sendevent \"$vol\" 1 115 1"));
    }

    #[test]
    fn incomplete_or_corrupt_png_does_not_reach_the_output() {
        let mut png = PNG.to_vec();
        for (kind, payload) in [
            (b"IHDR", &b"\0\0\0\x01\0\0\0\x01\x08\x00\0\0\0"[..]),
            (b"IDAT", &b"\x78\x9c\x63\x60\x00\x00\x00\x02\x00\x01"[..]),
            (b"IEND", &b""[..]),
        ] {
            let mut crc = flate2::Crc::new();
            crc.update(kind);
            crc.update(payload);
            png.extend_from_slice(&(payload.len() as u32).to_be_bytes());
            png.extend_from_slice(kind);
            png.extend_from_slice(payload);
            png.extend_from_slice(&crc.sum().to_be_bytes());
        }
        assert!(complete_png(&png));
        for cut in 0..png.len() {
            assert!(!complete_png(&png[..cut]));
        }
        png[42] ^= 1;
        assert!(!complete_png(&png));
        png[42] ^= 1;
        png.push(1);
        assert!(!complete_png(&png));
    }
}

#[cfg(all(test, target_os = "linux"))]
mod takeover_tests;
