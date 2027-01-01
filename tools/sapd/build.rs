//! Links the Unicorn library that `oneios-tool build guest sapd` prepares:
//! the verified Linux wheel, the macOS static build, or pinned Unicorn 2.1.4 + ipatool's iOS patch
//! (tools/sapd/patches/unicorn-ios.patch) for iOS. The path is taken from
//! `SAPD_UNICORN_LIB`; without it the default host location under
//! `out/unicorn/host/` is used. Fails clearly rather than linking silently.

use std::env;
use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-env-changed=SAPD_UNICORN_LIB");
    println!("cargo:rerun-if-changed=build.rs");

    let lib = match env::var_os("SAPD_UNICORN_LIB") {
        Some(p) => PathBuf::from(p),
        None => {
            // Default host location prepared by the Rust guest build.
            let crate_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
            let library = if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
                "libunicorn.a"
            } else {
                "libunicorn.so"
            };
            crate_dir.join("../../out/unicorn/host").join(library)
        }
    };

    if !lib.is_file() {
        panic!(
            "no Unicorn library at {} — run oneios-tool build guest sapd (it prepares \
             the pinned Unicorn 2.1.4 library) or set SAPD_UNICORN_LIB to a built library",
            lib.display()
        );
    }

    println!("cargo:rerun-if-changed={}", lib.display());
    let dir = lib.parent().unwrap();
    println!("cargo:rustc-link-search=native={}", dir.display());
    let name = lib.file_name().unwrap().to_string_lossy();
    if name.ends_with(".so") {
        // e.g. libunicorn.so.2 — the reference's prebuilt host library
        println!("cargo:rustc-link-lib=dylib=unicorn");
        println!("cargo:rustc-link-arg=-Wl,-rpath,{}", dir.display());
    } else {
        println!("cargo:rustc-link-lib=static=unicorn");
    }

    // Unicorn's TCG uses 16-byte atomics (cputlb.c); on Linux x86-64 those come
    // from libatomic. aarch64 targets provide them natively, so iOS needs none.
    let target = env::var("TARGET").unwrap_or_default();
    if target.contains("linux") && target.contains("x86_64") {
        println!("cargo:rustc-link-lib=dylib=atomic");
    }

    // The vendored Absinthe/NAC engine (corefp/absinthe_nac.c, MPL-2.0) and the
    // OneiOS Unicorn vtable shim (corefp/nac_uc_api.c). Both are platform-neutral
    // C; the shim binds fuxi_uc_api_t to the Unicorn symbols linked above and
    // provides the platform callbacks (tools/sapd/src/nac.rs). On iOS the
    // vendored engine is built with the Unicorn headers' exact enum values; on
    // the host the numeric constants in absinthe_nac.h (Unicorn 2.1.x) are used.
    println!("cargo:rerun-if-changed=corefp/absinthe_nac.c");
    println!("cargo:rerun-if-changed=corefp/absinthe_nac.h");
    println!("cargo:rerun-if-changed=corefp/nac_uc_api.c");
    cc::Build::new()
        .file("corefp/absinthe_nac.c")
        .file("corefp/nac_uc_api.c")
        .include("corefp")
        .flag_if_supported("-std=c11")
        .warnings(true)
        .compile("oneios_nac");

    // Portable C++17 ARM64 engines (linked against the same dual-arch x86;aarch64
    // Unicorn library):
    // - corefp/nac_arm64.cpp (GPL-3.0-or-later, from tiann/iauth@88c16e9 +
    //   WindySha/iOSStore@9883225 MIT): macOS 27.0.1 AppleAccount ARM64 NAC engine;
    // - corefp/android_sap_arm64.cpp (MIT, from UniXNU/AppleAuthStore@ceacc01):
    //   Android arm64-v8a libCoreFP.so + libstoreapi.so SAP v1 engine.
    println!("cargo:rerun-if-changed=corefp/nac_arm64.cpp");
    println!("cargo:rerun-if-changed=corefp/nac_arm64.h");
    let mut nac_arm64_cc = cc::Build::new();
    nac_arm64_cc
        .cpp(true)
        .file("corefp/nac_arm64.cpp")
        .include("corefp")
        .flag_if_supported("-std=c++17")
        .warnings(true);
    if target.contains("apple") {
        nac_arm64_cc.flag_if_supported("-fblocks");
    }
    nac_arm64_cc.compile("oneios_nac_arm64");

    println!("cargo:rerun-if-changed=corefp/android_sap_arm64.cpp");
    println!("cargo:rerun-if-changed=corefp/android_sap_arm64.h");
    cc::Build::new()
        .cpp(true)
        .file("corefp/android_sap_arm64.cpp")
        .include("corefp")
        .flag_if_supported("-std=c++17")
        .warnings(true)
        .compile("oneios_android_sap");

    println!("cargo:rustc-check-cfg=cfg(has_corefp_helper)");
    if target.contains("aarch64") && target.contains("apple") {
        println!("cargo:rustc-cfg=has_corefp_helper");
        for f in [
            "corefp_helper/elf_loader.h",
            "corefp_helper/elf_loader.c",
            "corefp_helper/bionic_shim.h",
            "corefp_helper/bionic_shim.c",
            "corefp_helper/corefp_ipc.h",
            "corefp_helper/corefp_ipc.c",
            "corefp_helper/x18_trampoline.h",
            "corefp_helper/x18_trampoline.S",
        ] {
            println!("cargo:rerun-if-changed={f}");
        }
        cc::Build::new()
            .file("corefp_helper/elf_loader.c")
            .file("corefp_helper/bionic_shim.c")
            .file("corefp_helper/corefp_ipc.c")
            .file("corefp_helper/x18_trampoline.S")
            .include("corefp_helper")
            .flag_if_supported("-std=c11")
            .warnings(false)
            .compile("oneios_corefp_helper");
    }
}
