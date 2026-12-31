//! These commands must reject bad input even on a host without a connected phone.
use std::fs;
use std::os::unix::fs::{symlink, DirBuilderExt, PermissionsExt};
use std::process::Command;

#[test]
fn phone_controls_validate_all_inputs_before_adb_discovery() {
    let dir = std::env::temp_dir().join(format!("oneios-controls-{}", std::process::id()));
    fs::DirBuilder::new().mode(0o700).create(&dir).unwrap();
    let _cleanup = oneios_common::job::temp(&dir);
    let adb = dir.join("adb");
    fs::write(&adb, "#!/bin/sh\nprintf '%s\\n' \"$*\" >> \"$0.calls\"\nexit 1\n").unwrap();
    fs::set_permissions(&adb, fs::Permissions::from_mode(0o700)).unwrap();
    let calls = dir.join("adb.calls");
    let run = |args: &[&str]| {
        let output = Command::new(env!("CARGO_BIN_EXE_oneios-tool"))
            .current_dir(&dir)
            .env("ADB", &adb)
            .arg("phone")
            .args(args)
            .output()
            .unwrap();
        assert!(!output.status.success(), "{args:?}");
        String::from_utf8(output.stderr).unwrap()
    };
    fs::write(dir.join("good.seq"), "tap 50 25\n").unwrap();
    fs::write(dir.join("bad.seq"), "tap 50 25\nrepeat 2\npinch 5 50 10 20\nend\n").unwrap();
    fs::write(dir.join("occupied.png"), b"old").unwrap();
    fs::write(dir.join("regular"), b"not a dir").unwrap();
    fs::write(dir.join("occupied-jpg.JPG"), b"old").unwrap();
    fs::write(dir.join("occupied-heic.HEIC"), b"old").unwrap();
    symlink(dir.join("absent.png"), dir.join("dangling.png")).unwrap();
    symlink(&dir, dir.join("link-dir")).unwrap();
    for args in [
        &["inject", "tap", "NaN", "0"][..],
        &["inject", "swipe", "0", "0", "100", "101"],
        &["inject", "swipe", "0", "0", "100", "100", "--ms", "0"],
        &["inject", "seq", "--file", "bad.seq"],
        &["inject", "seq", "--file", "good.seq", "wait -1"],
        &["inject", "seq", "tap 1 2; drag 100 20 50,25 0,inf"],
        &["inject", "seq", "tap 1 2; swipe 0 1 2 3 1.2.3"],
        &["inject", "seq", "tap 1 2; drag 0 0 50,25"],
        &["inject", "seq", "drag 0 200 50,25"],
        &["inject", "seq", "drag 60001 0 50,25"],
        &["screenshot", "--out", "shot.jpg"],
        &["screenshot", "--out", "occupied.png"],
        &["screenshot", "--out", "dangling.png"],
        &["screenshot", "--out", "missing-dir/shot.png"],
        &["screenshot", "--out", "regular/shot.png"],
        &["camera-photo", "photo", "--tap", "NaN", "80"],
        &["camera-photo", "occupied-jpg", "--tap", "50", "80"],
        &["camera-photo", "occupied-heic", "--tap", "50", "80"],
        &["camera-photo", "missing-dir/photo", "--tap", "50", "80"],
        &["camera-photo", "regular/photo", "--tap", "50", "80"],
        &["camera-photo", "link-dir/photo", "--tap", "50", "80"],
    ] {
        let error = run(args);
        assert!(!error.is_empty() && !calls.exists(), "{args:?}: {error}");
    }
    // Positive controls: valid commands reach the stand-in adb exactly once each.
    for args in [
        &["inject", "seq", "--file", "good.seq", "drag 600 200 50,25", "drag 600 0 50,25", "swipe 50 99 50 25"][..],
        &["screenshot", "--out", "fresh.png"],
        &["camera-photo", "fresh", "--tap", "50", "80"],
    ] {
        let _ = fs::remove_file(&calls);
        run(args);
        assert_eq!(fs::read_to_string(&calls).unwrap(), "devices\n", "{args:?}");
    }
}
