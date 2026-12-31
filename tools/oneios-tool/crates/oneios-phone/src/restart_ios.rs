//! A request belongs to one running PID. Only the trusted outer host can publish it.
//! Patches live in control/, mounted read-only in the session, never in the staged runtime.
use crate::adb::{Adb, STAGE};
use anyhow::{ensure, Context, Result};
use std::{collections::BTreeMap, fs::File, io::Read, path::Path};

const CHECK: &str = r#"
set -eu
[ "$(cat control/state)" = running ] && [ "$(cat control/base/engine)" = ikernel ] &&
[ -f control/restart-v1 ] && [ -f session/ready ] && [ ! -e session/return.request ] ||
    { echo "Need a ready native session started with restart support"; exit 1; }
pid=$(cat control/xnuhost.pid)
case "$pid" in ''|*[!0-9]*|0|1) exit 1;; esac
[ "$(readlink /proc/$pid/ns/mnt)" = "$(cat control/mntns)" ] &&
[ "$(cat /proc/$pid/comm)" = xnuhost ] || { echo "Session is changing"; exit 1; }
"#;

fn supported(name: &str, header: &[u8; 64]) -> bool {
    matches!(name, "xnuhost" | "ikernel" | "ikernel-gpuhost")
        && header.starts_with(b"\x7fELF\x02\x01\x01")
        && matches!(u16::from_le_bytes([header[16], header[17]]), 2 | 3)
        && header[18..20] == [183, 0]
        && header[24..32] != [0; 8]
}

pub fn run(adb: &Adb, paths: &[String]) -> Result<()> {
    let mut patches = BTreeMap::new();
    for path in paths {
        let name = Path::new(path).file_name().and_then(|n| n.to_str()).context("missing patch filename")?;
        let mut head = [0; 64];
        File::open(path)?.read_exact(&mut head)?;
        ensure!(supported(name, &head), "expected an ARM64 executable named xnuhost, ikernel or ikernel-gpuhost");
        let (size, hash) = oneios_common::sha256_file(path)?;
        ensure!(
            size <= 256 * 1024 * 1024 && patches.insert(name, (path, hash)).is_none(),
            "oversize or duplicate patch: {name}"
        );
    }
    adb.need_root()?;
    let check = format!("cd {STAGE} || exit 1\n{CHECK}");
    let current = adb.root_ok(&format!("{check}\necho $pid\n"), "checking native session")?;
    let pid = current.trim().parse::<u32>()?;
    let mut apply = format!(
        r#"{check}
[ "$pid" = "{pid}" ] || exit 1
umask 077
dir=control/restart.$pid
mkdir "$dir" || exit 1
trap 'rm -rf "$dir"' EXIT
"#
    );
    let mut tmp = None;
    if !patches.is_empty() {
        let r = adb.shell("mktemp -d /data/local/tmp/oneios-restart.XXXXXXXX")?;
        let path = r.out.trim();
        ensure!(
            r.ok()
                && path
                    .strip_prefix("/data/local/tmp/oneios-restart.")
                    .is_some_and(|s| s.len() == 8 && s.bytes().all(|b| b.is_ascii_alphanumeric())),
            "cannot allocate upload directory"
        );
        tmp = Some(path.to_owned());
    }
    let result = (|| -> Result<()> {
        if let Some(tmp) = &tmp {
            for (name, (path, hash)) in patches {
                adb.push(path, &format!("{tmp}/{name}"))?;
                apply.push_str(&format!(
                    r#"
cat {tmp}/{name} > "$dir/{name}"
chmod 0700 "$dir/{name}"
echo "{hash}  $dir/{name}" | sha256sum -c - >/dev/null
"#
                ));
            }
        }
        apply.push_str(&format!(
            r#"
{CHECK}
[ "$pid" = "{pid}" ] || exit 1
touch "$dir/ready"
kill -TERM "$pid"
trap - EXIT
"#
        ));
        adb.root_ok(&apply, "requesting native restart")?;
        println!("Requested iOS restart after xnuhost {pid} shuts down. Follow with oneios-tool phone log --follow --markers");
        Ok(())
    })();
    if let Some(tmp) = tmp {
        let _ = adb.shell(&format!("rm -rf {tmp}"));
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn limits_session_overlays() {
        let mut h = [0; 64];
        h[..7].copy_from_slice(b"\x7fELF\x02\x01\x01");
        h[16] = 3;
        h[18] = 183;
        h[24] = 1;
        assert!(supported("ikernel", &h));
        assert!(!supported("../ikernel", &h));
        assert!(!supported("oneios_return.sh", &h));
        h[18] = 62;
        assert!(!supported("xnuhost", &h));
    }
}
