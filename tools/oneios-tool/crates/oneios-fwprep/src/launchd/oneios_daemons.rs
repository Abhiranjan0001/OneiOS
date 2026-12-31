// SPDX-License-Identifier: GPL-3.0-or-later
//! OneiOS's own launchd daemon jobs in the firmware-root launchd cache: the
//! on-device Anisette/ADI provider `oneios-anisetted` (loopback 127.0.0.1:6969),
//! the offline FairPlay IPA decryption daemon `oneios-fairplayd` (loopback
//! 127.0.0.1:6968) and the SAP/Mescal signer `sapd` (loopback 127.0.0.1:8099).
//!
//! The AppleAuthStore integration ships both on by default (owner decision,
//! docs/research/appleauthstore-integration-plan.md §1):
//!
//! - `com.oneios.anisetted` is added whenever its binary is staged at
//!   `/usr/libexec/oneios-anisetted` and removed when it is not, so the runtime
//!   off switch `oneios-anisette=0` (which does not stage the binary) turns the
//!   job off without a separate launchd edit.
//! - `com.oneios.fairplayd` is added whenever its binary is staged at
//!   `/usr/libexec/oneios-fairplayd` and removed when it is not.
//! - `org.oneios.sapd` (the mandatory signer) is added whenever its binary is
//!   staged at `/usr/libexec/sapd-ios`, unconditionally: the job is never gated
//!   by a disable override, because the signer is mandatory with no off switch.
//!
//! This covers the firmware root `fwprep` prepares (what the native iKernel
//! boots). The per-session native kit stages the same two daemons under
//! `/private/var/oneios/native-sapd/` and adds equivalent jobs to its own
//! session cache (`oneios-sapd/src/native.rs`); both guard against duplicates,
//! so whichever runs first wins and the other is a no-op. The hosted-XNU image
//! runs `sapd` through its service-manager addon rather than launchd.
use std::path::Path;

use plist::{Dictionary, Value};

use crate::plistx::{b, dict, int, s, strs};

const ANISETTE_LABEL: &str = "com.oneios.anisetted";
const ANISETTE_JOB: &str = "/System/Library/LaunchDaemons/com.oneios.anisetted.plist";
const ANISETTE_PROGRAM: &str = "/usr/libexec/oneios-anisetted";
const ANISETTE_BINARY: &str = "usr/libexec/oneios-anisetted";
const ANISETTE_STATE_DIR: &str = "/private/var/oneios/adi";
const ANISETTE_LOG: &str = "/private/var/tmp/oneios-anisetted.log";

const FAIRPLAYD_LABEL: &str = "com.oneios.fairplayd";
const FAIRPLAYD_JOB: &str = "/System/Library/LaunchDaemons/com.oneios.fairplayd.plist";
const FAIRPLAYD_PROGRAM: &str = "/usr/libexec/oneios-fairplayd";
const FAIRPLAYD_BINARY: &str = "usr/libexec/oneios-fairplayd";
const FAIRPLAYD_STATE_DIR: &str = "/private/var/oneios"; // parent state root; the daemon stores under <root>/fairplay
const FAIRPLAYD_LOG: &str = "/private/var/tmp/oneios-fairplayd.log";

const SAPD_LABEL: &str = "org.oneios.sapd";
const SAPD_JOB: &str = "/System/Library/LaunchDaemons/org.oneios.sapd.plist";
const SAPD_PROGRAM: &str = "/usr/libexec/sapd-ios";
const SAPD_BINARY: &str = "usr/libexec/sapd-ios";
const SAPD_HOME: &str = "/private/var/oneios/sapd-home";
const SAPD_LOG: &str = "/private/var/tmp/oneios-sapd.log";

/// The loopback Anisette/ADI provider: root, adaptive, keep-alive, memory-capped
/// (matches userland/anisette/com.oneios.anisetted.plist). The listen port and
/// state dir are also honoured from the environment by the daemon.
fn anisetted_job() -> Value {
    dict([
        ("Label", s(ANISETTE_LABEL)),
        ("ProgramArguments", strs(&[ANISETTE_PROGRAM, "--state-dir", ANISETTE_STATE_DIR])),
        ("UserName", s("root")),
        ("ProcessType", s("Adaptive")),
        ("RunAtLoad", b(true)),
        ("KeepAlive", b(true)),
        ("ThrottleInterval", int(1)),
        ("StandardErrorPath", s(ANISETTE_LOG)),
        ("EnvironmentVariables", dict([("ONEIOS_ADI_DIR", s(ANISETTE_STATE_DIR))])),
        (
            "JetsamProperties",
            dict([
                ("ActiveSoftMemoryLimit", int(256)),
                ("InactiveHardMemoryLimit", int(192)),
                ("JetsamMemoryLimit", int(256)),
                ("JetsamPriority", int(100)),
            ]),
        ),
    ])
}

/// The offline FairPlay IPA decryption daemon on 127.0.0.1:6968 (root: its
/// state root is root-owned, keep-alive, adaptive, memory-capped like the
/// daemon's launchd job in userland/fairplay).
fn fairplayd_job() -> Value {
    dict([
        ("Label", s(FAIRPLAYD_LABEL)),
        ("ProgramArguments", strs(&[FAIRPLAYD_PROGRAM, "--port", "6968", "--state-dir", FAIRPLAYD_STATE_DIR])),
        ("UserName", s("root")),
        ("ProcessType", s("Adaptive")),
        ("RunAtLoad", b(true)),
        ("KeepAlive", b(true)),
        ("ThrottleInterval", int(1)),
        ("StandardErrorPath", s(FAIRPLAYD_LOG)),
    ])
}

/// The mandatory SAP/Mescal signer on 127.0.0.1:8099 (mobile, background,
/// keep-alive, 30 s throttle), matching the native kit's job shape.
fn sapd_job() -> Value {
    dict([
        ("Label", s(SAPD_LABEL)),
        ("ProgramArguments", strs(&[SAPD_PROGRAM])),
        ("UserName", s("mobile")),
        ("ProcessType", s("Background")),
        ("RunAtLoad", b(true)),
        ("KeepAlive", b(true)),
        ("ThrottleInterval", int(30)),
        ("StandardErrorPath", s(SAPD_LOG)),
        ("EnvironmentVariables", dict([("SAPD_HOME", s(SAPD_HOME))])),
    ])
}

fn has_label(daemons: &Dictionary, label: &str) -> bool {
    daemons
        .values()
        .any(|job| job.as_dictionary().and_then(|j| j.get("Label")).and_then(Value::as_string) == Some(label))
}

/// Ensure OneiOS's own daemon jobs in the firmware-root launchd cache. Returns
/// whether the cache changed, so the caller rewrites it only when needed.
pub(super) fn ensure(root: &Path, daemons: &mut Dictionary) -> bool {
    let mut changed = false;
    const FACE_JOB: &str = "/System/Library/LaunchDaemons/org.oneios.faceunlockd.plist";
    const GESTALT_JOB: &str = "/System/Library/LaunchDaemons/org.oneios.face-gestalt.plist";
    if root.join("usr/local/lib/liboneios-faceid.dylib").is_file()
        && root.join("usr/libexec/oneios-faceunlockd").is_file()
    {
        if !daemons.contains_key(GESTALT_JOB) && !has_label(daemons, "org.oneios.face-gestalt") {
            let cache_dir =
                "/private/var/containers/Shared/SystemGroup/systemgroup.com.apple.mobilegestaltcache/Library/Caches";
            daemons.insert(
                GESTALT_JOB.into(),
                dict([
                    ("Label", s("org.oneios.face-gestalt")),
                    ("ProgramArguments", strs(&["/usr/libexec/oneios-faceunlockd", "gestalt"])),
                    ("RunAtLoad", b(true)),
                    ("WatchPaths", strs(&[cache_dir, "/private/var/containers/Shared/SystemGroup"])),
                    ("ThrottleInterval", int(1)),
                    ("UserName", s("root")),
                    ("StandardErrorPath", s("/private/var/tmp/oneios-faceunlockd.log")),
                ]),
            );
            changed = true;
        }
        if !daemons.contains_key(FACE_JOB) && !has_label(daemons, "org.oneios.faceunlockd") {
            daemons.insert(
                FACE_JOB.into(),
                dict([
                    ("Label", s("org.oneios.faceunlockd")),
                    ("ProgramArguments", strs(&["/usr/libexec/oneios-faceunlockd"])),
                    ("UserName", s("root")),
                    ("ProcessType", s("Adaptive")),
                    ("RunAtLoad", b(true)),
                    ("KeepAlive", b(true)),
                    ("ThrottleInterval", int(30)),
                    ("StandardErrorPath", s("/private/var/tmp/oneios-faceunlockd.log")),
                    ("StandardOutPath", s("/private/var/tmp/oneios-faceunlockd.log")),
                ]),
            );
            changed = true;
        }
    } else {
        changed |= daemons.remove(FACE_JOB).is_some();
        changed |= daemons.remove(GESTALT_JOB).is_some();
    }

    // Anisette: default-on, present exactly when its binary is staged. Never
    // clobber an existing job with this label (a user or the native path may own
    // it); only add or remove our own generated entry by its canonical key.
    let anisette_staged = root.join(ANISETTE_BINARY).is_file();
    let anisette_present = daemons.contains_key(ANISETTE_JOB) || has_label(daemons, ANISETTE_LABEL);
    if anisette_staged {
        if !anisette_present {
            daemons.insert(ANISETTE_JOB.into(), anisetted_job());
            changed = true;
        }
    } else if daemons.remove(ANISETTE_JOB).is_some() {
        changed = true;
    }

    // FairPlay daemon: default-on, present exactly when its binary is staged.
    let fairplayd_staged = root.join(FAIRPLAYD_BINARY).is_file();
    let fairplayd_present = daemons.contains_key(FAIRPLAYD_JOB) || has_label(daemons, FAIRPLAYD_LABEL);
    if fairplayd_staged {
        if !fairplayd_present {
            daemons.insert(FAIRPLAYD_JOB.into(), fairplayd_job());
            changed = true;
        }
    } else if daemons.remove(FAIRPLAYD_JOB).is_some() {
        changed = true;
    }

    // sapd: mandatory and unconditional. Add it whenever its binary is staged;
    // never gate it on a disable override. Leave an existing job of this label
    // untouched (preserve customization) — its mere presence satisfies "on".
    if root.join(SAPD_BINARY).is_file() && !daemons.contains_key(SAPD_JOB) && !has_label(daemons, SAPD_LABEL) {
        daemons.insert(SAPD_JOB.into(), sapd_job());
        changed = true;
    }

    changed
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::util::testutil::TempDir;
    use crate::util::{mkdir_all, write_file};

    fn job_label(daemons: &Dictionary, key: &str) -> Option<String> {
        daemons.get(key)?.as_dictionary()?.get("Label")?.as_string().map(str::to_owned)
    }

    fn stage(root: &Path, rel: &str) {
        let path = root.join(rel);
        mkdir_all(path.parent().unwrap(), 0o755).unwrap();
        write_file(&path, b"\x7fELF-stub", 0o755).unwrap();
    }

    #[test]
    fn anisette_is_added_when_staged_and_removed_when_absent() {
        let tmp = TempDir::new();
        let root = tmp.path();
        let mut daemons = Dictionary::new();

        // Absent binary: nothing added, no change.
        assert!(!ensure(root, &mut daemons));
        assert!(daemons.is_empty());

        // Staged binary: the job appears with the right label, program and env.
        stage(root, ANISETTE_BINARY);
        assert!(ensure(root, &mut daemons));
        assert_eq!(job_label(&daemons, ANISETTE_JOB).as_deref(), Some(ANISETTE_LABEL));
        let job = daemons[ANISETTE_JOB].as_dictionary().unwrap();
        assert!(job["RunAtLoad"].as_boolean().unwrap());
        assert!(job["KeepAlive"].as_boolean().unwrap());
        assert_eq!(job["ProgramArguments"].as_array().unwrap()[0].as_string(), Some(ANISETTE_PROGRAM));
        assert_eq!(
            job["EnvironmentVariables"].as_dictionary().unwrap()["ONEIOS_ADI_DIR"].as_string(),
            Some(ANISETTE_STATE_DIR)
        );
        // Idempotent.
        assert!(!ensure(root, &mut daemons));

        // Off switch (oneios-anisette=0): binary not staged -> job removed.
        std::fs::remove_file(root.join(ANISETTE_BINARY)).unwrap();
        assert!(ensure(root, &mut daemons));
        assert!(!daemons.contains_key(ANISETTE_JOB));
    }

    #[test]
    fn sapd_is_unconditional_when_staged_and_preserves_custom_jobs() {
        let tmp = TempDir::new();
        let root = tmp.path();
        let mut daemons = Dictionary::new();

        stage(root, SAPD_BINARY);
        assert!(ensure(root, &mut daemons));
        assert_eq!(job_label(&daemons, SAPD_JOB).as_deref(), Some(SAPD_LABEL));
        let job = daemons[SAPD_JOB].as_dictionary().unwrap();
        assert!(job["RunAtLoad"].as_boolean().unwrap());
        assert_eq!(job["ProgramArguments"].as_array().unwrap()[0].as_string(), Some(SAPD_PROGRAM));
        // Idempotent and never clobbers an existing job of the same label.
        let custom = dict([("Label", s(SAPD_LABEL)), ("ProgramArguments", strs(&["/custom/sapd"]))]);
        daemons.insert(SAPD_JOB.into(), custom.clone());
        assert!(!ensure(root, &mut daemons));
        assert_eq!(daemons[SAPD_JOB], custom);
    }

    #[test]
    fn fairplayd_is_added_when_staged_and_removed_when_absent() {
        let tmp = TempDir::new();
        let root = tmp.path();
        let mut daemons = Dictionary::new();

        assert!(!ensure(root, &mut daemons));
        assert!(daemons.is_empty());

        stage(root, FAIRPLAYD_BINARY);
        assert!(ensure(root, &mut daemons));
        assert_eq!(job_label(&daemons, FAIRPLAYD_JOB).as_deref(), Some(FAIRPLAYD_LABEL));
        let job = daemons[FAIRPLAYD_JOB].as_dictionary().unwrap();
        assert!(job["RunAtLoad"].as_boolean().unwrap());
        assert!(job["KeepAlive"].as_boolean().unwrap());
        let args = job["ProgramArguments"].as_array().unwrap();
        assert_eq!(args[0].as_string(), Some(FAIRPLAYD_PROGRAM));
        assert_eq!(args[1].as_string(), Some("--port"));
        assert_eq!(args[2].as_string(), Some("6968"));
        assert_eq!(args[4].as_string(), Some(FAIRPLAYD_STATE_DIR));
        assert_eq!(job["StandardErrorPath"].as_string(), Some(FAIRPLAYD_LOG));
        assert!(!ensure(root, &mut daemons));

        std::fs::remove_file(root.join(FAIRPLAYD_BINARY)).unwrap();
        assert!(ensure(root, &mut daemons));
        assert!(!daemons.contains_key(FAIRPLAYD_JOB));
    }

    #[test]
    fn existing_fairplayd_label_is_not_duplicated() {
        let tmp = TempDir::new();
        let root = tmp.path();
        stage(root, FAIRPLAYD_BINARY);
        let mut daemons = Dictionary::new();
        daemons.insert("other.plist".into(), dict([("Label", s(FAIRPLAYD_LABEL))]));
        assert!(!ensure(root, &mut daemons));
        assert!(!daemons.contains_key(FAIRPLAYD_JOB));
    }

    #[test]
    fn existing_anisette_label_is_not_duplicated() {
        let tmp = TempDir::new();
        let root = tmp.path();
        stage(root, ANISETTE_BINARY);
        let mut daemons = Dictionary::new();
        // A job with the anisette label already owns a different key (e.g. a
        // session cache or user job): do not add a second one.
        daemons.insert("other.plist".into(), dict([("Label", s(ANISETTE_LABEL))]));
        assert!(!ensure(root, &mut daemons));
        assert!(!daemons.contains_key(ANISETTE_JOB));
    }
}
