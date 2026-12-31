//! Markdown shared by local releases, GitHub Actions and the read-only preview.
use super::{checked_output, git, parse_version, Result, REPO};
use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

#[derive(clap::Args, Debug)]
pub struct Args {
    /// Runtime version, optionally prefixed with v
    #[arg(value_parser = parse_version)]
    version: String,
    /// Render just the SAPD companion's release notes
    #[arg(long, conflicts_with_all = ["no_kit", "apk_version", "apk_code"])]
    kit: bool,
    /// Omit the SAPD release link
    #[arg(long)]
    no_kit: bool,
    /// Android versionName, when publishing an APK
    #[arg(long, requires = "apk_code")]
    apk_version: Option<String>,
    /// Android versionCode from the built APK
    #[arg(long, requires = "apk_version", value_parser = clap::value_parser!(u32).range(1..))]
    apk_code: Option<u32>,
}

pub(super) enum Edition<'a> {
    Main { apk: Option<(&'a str, u32)>, include_kit: bool, notice: Option<&'a str> },
    Kit,
}

pub(super) struct Release<'a> {
    pub root: &'a Path,
    pub version: &'a str,
    pub sha: &'a str,
}

impl Release<'_> {
    // Publishing only links tags that exist on origin. A preview can be completely offline.
    pub fn previous(&self, remote: Option<&str>) -> Result<Option<String>> {
        let tags = checked_output(&mut git(
            self.root,
            &["tag", "--merged", self.sha, "--sort=-v:refname", "--list", "v[0-9]*"],
        ))?;
        let published = remote.map(|list| {
            list.lines().filter_map(|line| line.split_once('\t')?.1.strip_prefix("refs/tags/")).collect::<BTreeSet<_>>()
        });
        Ok(tags
            .lines()
            .find(|&tag| {
                parse_version(tag).is_ok_and(|v| v != self.version)
                    && published.as_ref().is_none_or(|set| set.contains(tag))
            })
            .map(str::to_owned))
    }

    fn changes(&self, previous: Option<&str>, kit: bool) -> Result<String> {
        let prefix = if kit { "sapd-kit-" } else { "v" };
        let path = self.root.join(format!("docs/changelogs/{prefix}{}.md", self.version));
        match fs::read_to_string(&path) {
            Ok(text) => {
                let body = text.trim();
                // The app rejects a release with conflicting version codes. Only the APK owns this field.
                if body.to_ascii_lowercase().contains("versioncode") {
                    return Err(format!("{}: remove versionCode, it comes from the APK", path.display()));
                }
                if !body.is_empty() {
                    return Ok(body.to_owned());
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("{}: {e}", path.display())),
        }
        let Some(previous) = previous else { return Ok(String::new()) };
        let range = format!("{previous}..{}", self.sha);
        let mut log = git(self.root, &["log", "--no-merges", "--format=%H%x1f%s", &range, "--"]);
        if kit {
            log.args(["tools/sapd", "tools/oneios-tool/crates/oneios-tool/src/build_sapd.rs"]);
        }
        fallback(&checked_output(&mut log)?)
    }

    pub fn render(&self, previous: Option<&str>, edition: Edition<'_>) -> Result<String> {
        let version = self.version;
        let repo = format!("https://github.com/{REPO}");
        let mut body = self.changes(previous, matches!(edition, Edition::Kit))?;
        let mut footer = Vec::new();
        match edition {
            Edition::Kit => footer.push(format!("[OneiOS {version} release notes]({repo}/releases/tag/v{version})")),
            Edition::Main { apk, include_kit, notice } => {
                if let Some(text) = notice {
                    body = format!("> **Compatibility** {text}\n\n{body}");
                }
                if let Some((name, code)) = apk {
                    if name.is_empty()
                        || !name.bytes().all(|c| c.is_ascii_alphanumeric() || b".-+_".contains(&c))
                        || code == 0
                    {
                        return Err("invalid Android release version".into());
                    }
                    let url = format!("{repo}/releases/download/v{version}/OneiOS-{name}-debug.apk");
                    footer.push(format!("[Android app]({url}) · versionName **{name}**, versionCode **{code}**"));
                }
                let mut links = vec![match previous {
                    Some(prev) => format!("[Full changelog]({repo}/compare/{prev}...v{version})"),
                    None => format!("[Release source]({repo}/commit/{})", self.sha),
                }];
                if include_kit {
                    links.push(format!("[SAPD kit]({repo}/releases/tag/sapd-kit-{version})"));
                }
                footer.push(links.join(" · "));
            }
        }
        let mut notes = footer.join("\n\n");
        if !body.trim().is_empty() {
            notes = format!("{}\n\n---\n\n{notes}", body.trim());
        }
        Ok(format!("{notes}\n"))
    }
}

pub fn preview(args: Args, root: &Path) -> Result<String> {
    let tag = format!("v{}", args.version);
    let local = checked_output(&mut git(root, &["tag", "--list", &tag]))?;
    let target = if local.is_empty() { "HEAD".to_owned() } else { format!("refs/tags/{tag}^{{commit}}") };
    let sha = checked_output(&mut git(root, &["rev-parse", "--verify", &target]))?;
    let release = Release { root, version: &args.version, sha: &sha };
    let edition = if args.kit {
        Edition::Kit
    } else {
        Edition::Main { apk: args.apk_version.as_deref().zip(args.apk_code), include_kit: !args.no_kit, notice: None }
    };
    release.render(release.previous(None)?.as_deref(), edition)
}

// Keep the automatic summary short. The comparison carries every commit, including housekeeping.
fn fallback(log: &str) -> Result<String> {
    let mut groups = [("Fixes", Vec::new()), ("Updates", Vec::new())];
    let mut seen = BTreeSet::new();
    for line in log.lines() {
        let (sha, subject) = line.split_once('\x1f').ok_or("invalid changelog record")?;
        let (title, pr) = subject
            .strip_suffix(')')
            .and_then(|s| s.rsplit_once(" (#"))
            .filter(|(_, n)| !n.is_empty() && n.bytes().all(|c| c.is_ascii_digit()))
            .map_or((subject, None), |(title, n)| (title, Some(n)));
        // A conventional commit scope belongs in the full comparison. Keep the action.
        let (scope, message) = title.split_once(": ").filter(|(s, _)| s.len() <= 32).unwrap_or(("", title));
        let lower = title.to_ascii_lowercase();
        if title.trim().is_empty()
            || message.chars().count() > 144
            || [
                "ci:",
                "ci(",
                "docs:",
                "docs(",
                "chore:",
                "chore(",
                "release ",
                "release:",
                "releases:",
                "test:",
                "test(",
                "tests:",
                "merge ",
            ]
            .iter()
            .any(|p| lower.starts_with(p))
            || [" tests:", "host-tested", "not booted", "validation", "versioncode", "versionname", " tests passed"]
                .iter()
                .any(|s| lower.contains(s))
            || !seen.insert(lower.clone())
        {
            continue;
        }
        let fixes = lower.starts_with("fix") || lower.contains(": fix") || lower.contains(" crash");
        let group = &mut groups[usize::from(!fixes)].1;
        if group.len() >= 4 {
            continue;
        }
        let link = pr.map_or_else(|| format!("commit/{sha}"), |n| format!("pull/{n}"));
        let mut label = message.trim().to_owned();
        if let Some(first) = label.get_mut(..1) {
            first.make_ascii_uppercase();
        }
        if !scope.is_empty() && !matches!(scope, "fix" | "feat" | "perf" | "refactor") && !scope.contains('(') {
            label.push_str(&format!(" ({scope})"));
        }
        let label = label
            .replace('\\', "\\\\")
            .replace('[', "\\[")
            .replace(']', "\\]")
            .replace('<', "&lt;")
            .replace('>', "&gt;");
        group.push(format!("- [{label}](https://github.com/{REPO}/{link})"));
    }
    Ok(groups
        .into_iter()
        .filter(|(_, items)| !items.is_empty())
        .map(|(heading, items)| format!("## {heading}\n\n{}", items.join("\n")))
        .collect::<Vec<_>>()
        .join("\n\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn release_bodies_are_specific_to_each_asset_and_keep_the_updater_contract() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../..");
        let release = Release { root: &root, version: "0.1.121", sha: "fc3f26a2" };
        let apk = Some(("0.5.259", 388));
        let main = release.render(Some("v0.1.120"), Edition::Main { apk, include_kit: true, notice: None }).unwrap();
        let kit = release.render(Some("v0.1.120"), Edition::Kit).unwrap();
        assert!(main.contains("Upgrading from OneOS"));
        assert_eq!(main.matches("versionCode").count(), 1);
        assert!(main.contains("versionName **0.5.259**, versionCode **388**"));
        assert!(main.contains("/download/v0.1.121/OneiOS-0.5.259-debug.apk"));
        assert!(main.contains("/compare/v0.1.120...v0.1.121"));
        assert!(main.contains("/tag/sapd-kit-0.1.121"));
        assert!(kit.starts_with("## Apple ID and iCloud"));
        assert!(!kit.contains("Android") && !kit.contains("versionCode"));
        for notes in [main, kit] {
            for excluded in ["## Validation", "Host-tested", "not booted", "Install OneiOS runtime", "SHA-256"] {
                assert!(!notes.contains(excluded), "{excluded}");
            }
        }
    }

    #[test]
    fn runtime_only_omits_absent_downloads_and_preserves_compatibility_warnings() {
        let source = Release { root: Path::new("."), version: "0.0.0-test", sha: "abc" };
        let edition = Edition::Main { apk: None, include_kit: false, notice: Some("Metal is unavailable.") };
        let notes = source.render(None, edition).unwrap();
        assert!(notes.contains("Metal is unavailable."));
        assert!(notes.contains("/commit/abc"));
        assert!(!notes.contains("versionCode") && !notes.contains("SAPD kit"));
    }

    #[test]
    fn fallback_groups_and_bounds_changes_without_repeating_pr_numbers_or_test_details() {
        let log = "abc\x1fFix Wi-Fi (#407)\ndef\x1fFix Wi-Fi (#407)\n123\x1fAdd [storage] (#not-a-pr)\n456\x1fCI: logs\n789\x1fRelease notes: validation\nabc\x1fHost-tested only\n123\x1freleases: document an update\ndef\x1ffeat: add iOS storage";
        let text = fallback(log).unwrap();
        assert!(text.starts_with("## Fixes\n\n- [Fix Wi-Fi]"));
        assert_eq!(text.matches("/pull/407").count(), 1);
        assert!(text.contains("## Updates\n\n- [Add \\[storage\\]"));
        assert!(text.contains("/commit/123"));
        assert!(!text.contains("/pull/not-a-pr"));
        assert!(text.contains("[Add iOS storage]") && !text.contains("document an update"));
        assert!(!text.contains("logs") && !text.contains("validation") && !text.contains("Host-tested"));
        assert!(fallback("broken record").is_err());
        let many = (0..15).map(|i| format!("abc\x1fAdd feature {i}\n")).collect::<String>();
        assert_eq!(fallback(&many).unwrap().matches("- [").count(), 4);
    }
}
