// SPDX-License-Identifier: GPL-3.0-or-later

//! src/rotblit_words.rs is what gen/rotblit_words.cpp prints from NativeMetal V2's emitter: the quarter-turn copy
//! the GPU host submits on the compositor's context is the emitter's own.

use std::path::PathBuf;
use std::process::Command;

#[test]
fn rotblit_matches_emitter() {
    let nm = std::env::var_os("NATIVE_METAL_SRC")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../external/UniXNU-NativeMetal"));
    let pm4 = nm.join("cpp/pm4-a740");
    if !pm4.join("src/emitter.cpp").exists() {
        panic!("no NativeMetal source at {} (set NATIVE_METAL_SRC)", nm.display());
    }
    let exe = std::env::current_exe().unwrap().with_file_name(format!("rotblit-words-{}", std::process::id()));
    let mut cxx = Command::new(std::env::var_os("CXX").unwrap_or_else(|| "c++".into()));
    cxx.args(["-std=c++20", "-O1"]);
    for dir in [
        pm4.join("include"),
        nm.join("schema/include"),
        pm4.join("src"),
        pm4.join("third_party"),
        pm4.join("third_party/mesa-registers/generated"),
        pm4.join("third_party/mesa-registers"),
    ] {
        cxx.arg("-I").arg(dir);
    }
    for entry in std::fs::read_dir(pm4.join("src")).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|e| e == "cpp") {
            cxx.arg(path);
        }
    }
    assert!(cxx.arg("gen/rotblit_words.cpp").arg("-o").arg(&exe).arg("-lpthread").status().unwrap().success());
    let generated = Command::new(&exe).output();
    std::fs::remove_file(exe).unwrap();
    let generated = generated.unwrap();
    assert!(generated.status.success(), "{}", String::from_utf8_lossy(&generated.stderr));
    let expected = include_str!("../src/rotblit_words.rs");
    let actual = String::from_utf8(generated.stdout).unwrap();
    for (number, (rust, emitter)) in expected.lines().zip(actual.lines()).enumerate() {
        assert_eq!(rust, emitter, "the rotating copy differs from the emitter's on line {}", number + 1);
    }
    assert_eq!(expected.lines().count(), actual.lines().count());
}
