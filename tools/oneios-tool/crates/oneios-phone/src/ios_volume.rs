//! Only update the built-in speaker preference while MediaExperience is stopped.
use crate::adb::{Adb, STAGE};
use anyhow::{ensure, Context, Result};
use oneios_fwprep::plistx;
use sha2::{Digest, Sha256};
use std::fmt::Write;

fn volume(bytes: &[u8], percent: Option<u8>) -> Result<(f64, Option<Vec<u8>>)> {
    let mut root = plistx::unmarshal(bytes)?;
    let mut field = &mut root;
    for key in ["volumes", "Speaker~Speaker", "Audio/Video"] {
        field = field.as_dictionary_mut().and_then(|d| d.get_mut(key)).context("missing iOS speaker preference")?;
    }
    let previous = field.as_real().context("expected a real speaker volume")?;
    ensure!((0.0..=1.0).contains(&previous), "invalid speaker volume");
    let Some(n) = percent else { return Ok((previous, None)) };
    ensure!(n <= 100, "volume outside 0-100");
    let value = f64::from(n) / 100.;
    if previous == value {
        return Ok((previous, None));
    }
    *field = value.into();
    let new = plistx::marshal_binary(&root)?;
    ensure!(plistx::unmarshal(&new)? == root, "preference round trip changed values");
    Ok((previous, Some(new)))
}

pub fn run(adb: &Adb, percent: Option<u8>) -> Result<()> {
    adb.need_root()?;
    adb.refuse_in_session()?;
    let check = format!(
        r#"set -eu
cd {STAGE}
[ "$(cat control/state)" = returned ] || exit 1
f=ikernel-root/private/var/mobile/Library/Preferences/com.apple.mediaexperience.plist
[ -f "$f" ] && [ ! -L "$f" ] && [ "$(stat -c %s "$f")" -le 65536 ] || exit 1
"#
    );
    let read = || -> Result<Vec<u8>> {
        let text = adb.root_ok(&format!("{check}od -An -v -tx1 \"$f\"\n"), "reading stopped iOS speaker preference")?;
        Ok(text.split_whitespace().map(|s| u8::from_str_radix(s, 16)).collect::<Result<Vec<_>, _>>()?)
    };
    let bytes = read()?;
    let (old, new) = volume(&bytes, percent)?;
    println!("iOS speaker media volume {:.2}%", old * 100.);
    if let Some(new) = new {
        let mut script = format!(
            r#"{check}
umask 077
tmp=$(mktemp "$f.XXXXXXXX")
trap 'rm -f "$tmp"' EXIT
cp -p "$f" "$tmp"
{{
"#
        );
        for chunk in new.chunks(256) {
            script.push_str("printf '");
            for b in chunk {
                write!(script, "\\{b:03o}")?;
            }
            script.push_str("'\n");
        }
        writeln!(
            script,
            r#"}} > "$tmp"
[ "$(sha256sum "$tmp" | cut -d' ' -f1)" = "{:x}" ] || exit 1
[ "$(sha256sum "$f" | cut -d' ' -f1)" = "{:x}" ] || exit 1
[ "$(cat control/state)" = returned ] || exit 1
mv -f "$tmp" "$f"
trap - EXIT"#,
            Sha256::digest(&new),
            Sha256::digest(&bytes)
        )?;
        adb.root_ok(&script, "updating iOS speaker volume")?;
        ensure!(read()? == new, "speaker preference readback mismatch");
        println!("Verified iOS speaker media volume {}%", percent.unwrap());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn speaker_only() {
        let prefs = plistx::dict([(
            "volumes",
            plistx::dict([
                ("Speaker~Speaker", plistx::dict([("Audio/Video", 0.2f64.into()), ("Ringtone", 0.5f64.into())])),
                ("Other", plistx::s("untouched")),
            ]),
        )]);
        let original = plistx::marshal_binary(&prefs).unwrap();
        let (_, patched) = volume(&original, Some(0)).unwrap();
        let muted = patched.unwrap();
        assert_eq!(volume(&muted, Some(0)).unwrap(), (0., None));
        assert_eq!(volume(&muted, Some(20)).unwrap().1.unwrap(), original);
        assert!(volume(&muted, Some(101)).is_err());
    }
}
