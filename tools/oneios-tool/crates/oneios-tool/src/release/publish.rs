//! Release manifest validation, notes, and publication. No publishing starts before
//! every enabled lane succeeds and every local asset is checked.

use super::{notes, Args, Lane, REPO};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};

type Assets = BTreeMap<String, String>;

fn sha256(path: &Path) -> Result<String, String> {
    let metadata = fs::symlink_metadata(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if !metadata.is_file() || metadata.len() == 0 {
        return Err(format!("{}: expected a nonempty regular release file", path.display()));
    }
    oneios_common::sha256_file(path).map(|(_, digest)| digest).map_err(|e| format!("{e:#}"))
}

fn checked_pair(dir: &Path, name: &str, assets: &mut Assets) -> Result<(), String> {
    if name.is_empty() || name.contains(['/', '\\']) || name.chars().any(char::is_whitespace) {
        return Err(format!("invalid release asset name: {name:?}"));
    }
    let digest = sha256(&dir.join(name))?;
    let sum_name = format!("{name}.sha256");
    let sum_path = dir.join(&sum_name);
    let sum_digest = sha256(&sum_path)?;
    let sum = fs::read_to_string(&sum_path).map_err(|e| format!("{}: {e}", sum_path.display()))?;
    let checksum_line = sum.trim_end_matches(['\r', '\n']);
    let Some((expected, target)) = checksum_line.split_once("  ").or_else(|| checksum_line.split_once(" *")) else {
        return Err(format!("{sum_name}: malformed checksum"));
    };
    if expected != digest || target != name {
        return Err(format!("{sum_name}: checksum or filename mismatch"));
    }
    if assets.contains_key(name) || assets.contains_key(&sum_name) {
        return Err(format!("duplicate release asset: {name}"));
    }
    assets.insert(name.to_owned(), digest);
    assets.insert(sum_name, sum_digest);
    Ok(())
}

fn write_notes(path: &Path, notes: &str) -> Result<(), String> {
    fs::write(path, notes).map_err(|e| format!("{}: {e}", path.display()))
}

fn verify_remote(lane: &mut Lane, tag: &str, assets: &Assets) -> Result<(), String> {
    let mut cmd = lane.exec("gh", &["release", "view", tag, "--repo", REPO, "--json", "assets"]);
    let raw = lane.capture(&mut cmd)?;
    check_remote_assets(tag, assets, &raw)
}

fn check_remote_assets(tag: &str, assets: &Assets, raw: &str) -> Result<(), String> {
    let value: serde_json::Value =
        serde_json::from_str(raw).map_err(|e| format!("release {tag}: invalid asset listing: {e}"))?;
    let remote = value["assets"].as_array().ok_or_else(|| format!("release {tag} has no asset list"))?;
    if remote.len() != assets.len() {
        return Err(format!("release {tag} has {} assets, expected {}", remote.len(), assets.len()));
    }
    let mut seen = BTreeSet::new();
    for asset in remote {
        let name = asset["name"].as_str().ok_or_else(|| format!("release {tag}: asset missing name"))?;
        let expected = assets.get(name).ok_or_else(|| format!("release {tag}: unexpected asset {name}"))?;
        if !seen.insert(name)
            || asset["digest"].as_str().and_then(|s| s.strip_prefix("sha256:")) != Some(expected.as_str())
        {
            return Err(format!("{name} on {tag} is not the file built here"));
        }
    }
    Ok(())
}

fn draft(lane: &mut Lane, tag: &str, title: &str, notes: &Path, assets: &Assets, flags: &[&str]) -> Result<(), String> {
    let ctx = &lane.ctx;
    let mut cmd =
        lane.exec("gh", &["release", "create", tag, "--repo", REPO, "--draft", "--target", &ctx.sha, "--title", title]);
    cmd.args(flags).arg("--notes-file").arg(notes).args(assets.keys().map(|name| ctx.files.join(name)));
    lane.run(&mut cmd)?;
    verify_remote(lane, tag, assets)
}

fn promotion_args<'a>(tag: &'a str, flags: &[&'a str]) -> Vec<&'a str> {
    // GitHub decides which release is latest at publication, even if the draft set --latest=false.
    let mut args = vec!["release", "edit", tag, "--repo", REPO, "--draft=false"];
    args.extend_from_slice(flags);
    args
}

fn promote(lane: &mut Lane, tag: &str, assets: &Assets, flags: &[&str]) -> Result<(), String> {
    let mut edit = lane.exec("gh", &promotion_args(tag, flags));
    lane.run(&mut edit)?;
    verify_remote(lane, tag, assets)?;
    let remote_ref = format!("refs/tags/{tag}");
    let refspec = format!("{remote_ref}:{remote_ref}");
    let mut fetch = lane.exec("git", &["fetch", "-q", "origin", &refspec]);
    lane.run(&mut fetch)?;
    let mut resolved = lane.exec("git", &["rev-parse", &format!("{remote_ref}^{{commit}}")]);
    if lane.capture(&mut resolved)?.trim() != lane.ctx.sha {
        return Err(format!("tag {tag} is not at {}", lane.ctx.sha));
    }
    let mut show = lane.exec(
        "gh",
        &[
            "release",
            "view",
            tag,
            "--repo",
            REPO,
            "--json",
            "url,assets",
            "--jq",
            r#".url, (.assets[] | "  \(.name) \(.size)")"#,
        ],
    );
    lane.run(&mut show)
}

pub(super) fn finish(lane: &mut Lane, args: &Args) -> Result<(), String> {
    lane.phase("Verifying assets");
    let version = lane.ctx.version.clone();
    let sha = lane.ctx.sha.clone();
    let tag = lane.ctx.tag.clone();
    let out = lane.ctx.out.clone();
    let files = lane.ctx.files.clone();
    let mut assets = Assets::new();
    if !args.apk_only {
        checked_pair(&files, &format!("oneios-runtime-{version}-arm64.tar.zst"), &mut assets)?;
        checked_pair(&files, &format!("oneios-tool-{version}-android-arm64"), &mut assets)?;
    }
    let apk = if args.runtime_only {
        None
    } else {
        let raw = fs::read_to_string(out.join("apk.txt")).map_err(|e| format!("apk.txt: {e}"))?;
        let lines: Vec<_> = raw.lines().collect();
        let [file, name, code] = lines.as_slice() else {
            return Err("apk.txt: expected filename, versionName and versionCode".into());
        };
        let code = code.parse::<u32>().map_err(|_| "apk.txt: invalid versionCode")?;
        if *file != format!("OneiOS-{name}-debug.apk") || code <= 143 {
            return Err("apk.txt: invalid APK metadata".into());
        }
        checked_pair(&files, file, &mut assets)?;
        Some((name.to_string(), code))
    };

    let kit_tag = format!("sapd-kit-{version}");
    let mut kit = Assets::new();
    if !args.no_kit {
        checked_pair(&files, &format!("{kit_tag}.tar.zst"), &mut kit)?;
        if !args.apk_only && !args.no_metal {
            lane.phase("Comparing runtime compatibility libraries and Anisette with the verified SAPD kit");
            oneios_ios::addon::check_release_kit(&out.join("runtime-unpacked"), &out.join("kit/stage"))
                .map_err(|e| format!("runtime and SAPD kit consistency: {e:#}"))?;
        }
    }

    lane.phase("Writing release notes");
    let source = notes::Release { root: &lane.ctx.root, version: &version, sha: &sha };
    let remote = if args.build_only {
        None
    } else {
        let mut cmd = lane.exec("git", &["ls-remote", "--tags", "--refs", "origin", "v[0-9]*"]);
        Some(lane.capture(&mut cmd)?)
    };
    let prev = source.previous(remote.as_deref())?;
    let metal = fs::read_to_string(out.join("metal.txt")).unwrap_or_default();
    let backend = metal.lines().nth(3).unwrap_or_default();
    let notice = if args.apk_only {
        Some("This update includes the Android app only.")
    } else if args.no_metal {
        Some("This runtime does not include a Metal plug-in.")
    } else if args.metal_legacy || backend.starts_with("624bab3") {
        Some("Hosted XNU uses the legacy Metal plug-in 624bab3.")
    } else if args.metal_rt || backend.starts_with("rt") {
        Some("Hosted XNU uses the metal2vulkan-rt fallback.")
    } else {
        None
    };
    let edition = notes::Edition::Main {
        apk: apk.as_ref().map(|(name, code)| (name.as_str(), *code)),
        include_kit: !kit.is_empty(),
        notice,
    };
    let notes_path = out.join("notes.md");
    write_notes(&notes_path, &source.render(prev.as_deref(), edition)?)?;
    let kit_notes_path = out.join("kit-notes.md");
    if !kit.is_empty() {
        write_notes(&kit_notes_path, &source.render(prev.as_deref(), notes::Edition::Kit)?)?;
    }

    if args.build_only {
        lane.phase("Built and checked (nothing published)");
        let summary = format!("files in {}; notes in {}", files.display(), notes_path.display());
        if lane.ctx.mode == super::Mode::Bars {
            crate::build_bars::shared().line("release", false, &summary);
        } else {
            println!("release: {summary}");
        }
        return Ok(());
    }

    let mut flags = Vec::new();
    if version.contains('-') {
        flags.push("--prerelease");
    }
    let mut title = if args.apk_only {
        flags.push("--latest=false");
        format!("OneiOS {version}")
    } else {
        format!("OneiOS runtime {version}")
    };
    if let Some((name, _)) = apk {
        title.push_str(&format!(", OneiOS {name}"));
    }
    lane.phase("Uploading and checking release drafts");
    draft(lane, &tag, &title, &notes_path, &assets, &flags)?;
    if !kit.is_empty() {
        draft(lane, &kit_tag, &format!("OneiOS SAPD kit {version}"), &kit_notes_path, &kit, &["--prerelease"])?;
    }

    lane.phase("Publishing verified releases");
    promote(lane, &tag, &assets, &flags)?;
    if !kit.is_empty() {
        promote(lane, &kit_tag, &kit, &["--prerelease"])?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn draft_publication_keeps_the_latest_runtime_for_apk_only_releases() {
        let apk = promotion_args("v0.1.126", &["--latest=false"]);
        assert!(apk.ends_with(&["--draft=false", "--latest=false"]));
        assert!(promotion_args("v0.1.125", &[]).ends_with(&["--draft=false"]));
        assert!(promotion_args("v0.1.127-rc", &["--prerelease", "--latest=false"]).ends_with(&[
            "--draft=false",
            "--prerelease",
            "--latest=false"
        ]));
    }

    #[test]
    fn local_checks_require_the_paired_digest_and_filename() -> Result<(), std::io::Error> {
        let dir = std::env::temp_dir().join(format!("oneios-release-checks-{}", std::process::id()));
        fs::create_dir(&dir)?;
        fs::write(dir.join("archive"), b"release")?;
        let mut assets = Assets::new();
        assert!(checked_pair(&dir, "archive", &mut assets).is_err());
        let hash = sha256(&dir.join("archive")).unwrap();
        fs::write(dir.join("archive.sha256"), format!("{hash}  wrong-name\n"))?;
        assert!(checked_pair(&dir, "archive", &mut assets).is_err());
        fs::write(dir.join("archive.sha256"), format!("{hash}  archive\n"))?;
        assert!(checked_pair(&dir, "archive", &mut assets).is_ok());
        assert_eq!(assets.len(), 2);
        fs::remove_dir_all(dir)
    }

    #[test]
    fn remote_checks_require_the_exact_asset_set_and_digests() {
        let assets = Assets::from([("archive".into(), "a".into()), ("archive.sha256".into(), "b".into())]);
        let ok = r#"{"assets":[{"name":"archive","digest":"sha256:a"},{"name":"archive.sha256","digest":"sha256:b"}]}"#;
        assert!(check_remote_assets("tag", &assets, ok).is_ok());
        let missing = r#"{"assets":[{"name":"archive","digest":"sha256:a"}]}"#;
        assert!(check_remote_assets("tag", &assets, missing).is_err());
        let duplicate = r#"{"assets":[{"name":"archive","digest":"sha256:a"},{"name":"archive","digest":"sha256:a"}]}"#;
        assert!(check_remote_assets("tag", &assets, duplicate).is_err());
        assert!(check_remote_assets("tag", &assets, &ok.replace("sha256:b", "sha256:c")).is_err());
    }
}
