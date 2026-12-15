// SPDX-License-Identifier: GPL-3.0-or-later
//! Compare the Rust ABI with the actual patched Reims tree, independently of the iDroid reference checkout.

use std::path::PathBuf;
use std::process::Command;

#[test]
#[ignore = "requires REIMS_VGPU_SRC from oneios-tool build ikernel gpu --gpu-parts sources"]
fn wire_matches_headers() {
    let reims = PathBuf::from(std::env::var_os("REIMS_VGPU_SRC").expect("set REIMS_VGPU_SRC"));
    let exe = std::env::current_exe().unwrap().with_file_name(format!("wire-layout-{}", std::process::id()));
    let mut cxx = Command::new(std::env::var_os("CXX").unwrap_or_else(|| "c++".into()));
    for dir in ["crates/reims-vgpu-c/include", "crates/reims-vgpu-graphics/include", "guest/kext/src"] {
        cxx.arg("-I").arg(reims.join(dir));
    }
    assert!(cxx.args(["-std=c++20", "gen/wire_layout.cpp", "-o"]).arg(&exe).status().unwrap().success());
    let generated = Command::new(&exe).output();
    std::fs::remove_file(exe).unwrap();
    let generated = generated.unwrap();
    assert!(generated.status.success());
    let expected = include_str!("../src/wire.rs");
    let actual = String::from_utf8(generated.stdout).unwrap();
    for (number, (rust, header)) in expected.lines().zip(actual.lines()).enumerate() {
        assert_eq!(rust, header, "Reims wire layout differs on line {}", number + 1);
    }
    assert_eq!(expected.lines().count(), actual.lines().count());
}
