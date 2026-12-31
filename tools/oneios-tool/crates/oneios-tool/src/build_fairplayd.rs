//! `oneios-tool build guest fairplayd`: the on-device offline FairPlay IPA decrypt
//! daemon `oneios-fairplayd` (loopback `127.0.0.1:6968`).
//!
//! It cross-compiles, for the pinned non-PAC `arm64-apple-ios<min>` target (the
//! same slice type iauth's `idroid-fairplayd` uses):
//!   1. the iOSStore `fairplay/*.cpp` + `fairplay/current/*.cpp` and the needed
//!      `core/*.cpp` subset from the `userland/fairplay/iOSStore` submodule into a
//!      cached static library `liboneios_fairplay_engine.a` (`out/fairplayd/deps`),
//!   2. `userland/fairplay/oneios_fairplayd.mm`, linked against that library plus
//!      Foundation, zlib and pthread,
//! then ad-hoc signs the executable (`com.oneios.fairplayd`).
//!
//! The engine is the pinned MIT iOSStore submodule (gitlink `9883225`); no Apple
//! files are needed. The submodule lives at `userland/fairplay/iOSStore`:
//! `git submodule update --init userland/fairplay/iOSStore`.
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use clap::Args;
use oneios_common::job;
use oneios_ios::macho::MachO;
use rayon::prelude::*;

use super::{build_jobs, checked, output_text, IosEnv, Result};

/// The iOSStore FairPlay engine sources (`userland/fairplay/iOSStore/app/src/main/cpp/<rel>`),
/// relative to the submodule's cpp root. Kept explicit and checked against the tree by a unit test.
pub const FAIRPLAY_SOURCES: &[&str] = &[
    "fairplay/current/class.cpp",
    "fairplay/current/current.cpp",
    "fairplay/current/outer.cpp",
    "fairplay/current/state.cpp",
    "fairplay/current/tags.cpp",
    "fairplay/current/tree.cpp",
    "fairplay/fairplay.cpp",
    "fairplay/fairplay_authorization.cpp",
    "fairplay/fairplay_codesign.cpp",
    "fairplay/fairplay_common.cpp",
    "fairplay/fairplay_credential.cpp",
    "fairplay/fairplay_decrypt.cpp",
    "fairplay/fairplay_ipa.cpp",
    "fairplay/fairplay_key.cpp",
    "fairplay/fairplay_key_tables.cpp",
    "fairplay/fairplay_licenses.cpp",
    "fairplay/fairplay_macho.cpp",
    "fairplay/fairplay_page.cpp",
    "fairplay/fairplay_recovery_diagnostics.cpp",
    "fairplay/fairplay_recovery_output.cpp",
    "fairplay/fairplay_scinfo.cpp",
    "fairplay/fairplay_supf.cpp",
];

/// The core helpers the FairPlay engine links against (`userland/fairplay/iOSStore/app/src/main/cpp/core`).
pub const CORE_SOURCES: &[&str] = &[
    "core/bytes.cpp",
    "core/compress.cpp",
    "core/crypto.cpp",
    "core/crypto_aes.cpp",
    "core/crypto_p256.cpp",
    "core/crypto_rsa.cpp",
    "core/der.cpp",
    "core/error.cpp",
    "core/fmt.cpp",
    "core/fs.cpp",
    "core/io.cpp",
    "core/json.cpp",
    "core/operation.cpp",
    "core/plist.cpp",
    "core/strings.cpp",
    "core/timeutil.cpp",
    "core/zip.cpp",
];

/// Path of the pinned iOSStore engine root inside the `userland/fairplay/iOSStore` submodule.
pub const IOSSTORE_CPP_DIR: &str = "userland/fairplay/iOSStore/app/src/main/cpp";

const ENGINE_LIB_NAME: &str = "liboneios_fairplay_engine.a";
const SIGN_IDENTIFIER: &str = "com.oneios.fairplayd";

#[derive(Args)]
pub struct Options {
    /// Output path for the oneios-fairplayd executable (default: out/fairplayd/oneios-fairplayd).
    #[arg(long)]
    out: Option<PathBuf>,
    /// Cache directory for the static engine library (default: out/fairplayd/deps).
    #[arg(long)]
    cache_dir: Option<PathBuf>,
    /// Do not ad-hoc sign the output (signing is on by default).
    #[arg(long)]
    no_sign: bool,
}

impl Options {
    pub fn with_out(out: Option<PathBuf>) -> Self {
        Self { out, cache_dir: None, no_sign: false }
    }
}

/// Every source path (relative to the vendor root) in the engine static library.
pub fn engine_sources() -> Vec<&'static str> {
    FAIRPLAY_SOURCES.iter().chain(CORE_SOURCES).copied().collect()
}

/// The non-PAC arm64 target string for a given minimum iOS version.
pub fn arm64_target(min: &str) -> String {
    format!("arm64-apple-ios{min}")
}

/// The cache stamp content: target, compiler identity and source digests, so a
/// changed source, compiler or target rebuilds the library.
fn cache_stamp(ios: &IosEnv, target: &str, fp_dir: &Path) -> Result<String> {
    let compiler = Command::new(&ios.clang).arg("--version").output()?;
    let compiler_version =
        format!("{}{}", String::from_utf8_lossy(&compiler.stdout), String::from_utf8_lossy(&compiler.stderr));
    let mut stamp = format!("target={target}\ncompiler={compiler_version}\n");
    for rel in engine_sources() {
        let bytes = fs::read(fp_dir.join(rel)).map_err(|e| format!("fairplayd: read {rel}: {e}"))?;
        stamp.push_str(&format!("{rel} {}\n", oneios_common::sha256_hex(&bytes)));
    }
    Ok(stamp)
}

pub fn build(root: &Path, opts: &Options) -> Result<PathBuf> {
    let fp_dir = root.join("userland/fairplay");
    let engine_dir = root.join(IOSSTORE_CPP_DIR);
    let mm = fp_dir.join("oneios_fairplayd.mm");
    if !mm.is_file() {
        return Err(format!("fairplayd: missing {}", mm.display()).into());
    }
    if !engine_dir.join("fairplay/fairplay_api.h").is_file() {
        return Err(
            "fairplayd: iOSStore submodule is not checked out: git submodule update --init userland/fairplay/iOSStore"
                .into(),
        );
    }
    for rel in engine_sources() {
        if !engine_dir.join(rel).is_file() {
            return Err(format!("fairplayd: missing iOSStore source {rel}").into());
        }
    }

    let jobs = build_jobs();
    let ios = IosEnv::load(root)?;
    let target = arm64_target(&ios.min);
    let cache = opts.cache_dir.clone().unwrap_or_else(|| root.join("out/fairplayd/deps"));
    fs::create_dir_all(&cache)?;
    let out = opts.out.clone().unwrap_or_else(|| root.join("out/fairplayd/oneios-fairplayd"));
    if let Some(parent) = out.parent() {
        fs::create_dir_all(parent)?;
    }

    let lib = cache.join(ENGINE_LIB_NAME);
    let stamp_path = cache.join("stamp.txt");
    let want_stamp = cache_stamp(&ios, &target, &engine_dir)?;
    let ready = lib.is_file() && fs::read_to_string(&stamp_path).map(|s| s == want_stamp).unwrap_or(false);
    if !ready {
        build_engine_lib(root, &ios, &engine_dir, &target, &cache, &lib, jobs)?;
        fs::write(&stamp_path, want_stamp)?;
    }

    job::step("fairplayd compile");
    let mut cxx = Command::new(root.join("scripts/ios/ios-clang++"));
    cxx.current_dir(root)
        .args([
            "-std=c++20",
            "-O2",
            "-g0",
            "-fobjc-arc",
            "-Wall",
            "-Wextra",
            "-Wno-unused-function",
            "-Wno-deprecated-declarations",
        ])
        .arg("-I")
        .arg(&engine_dir)
        .arg(&mm)
        .arg(&lib)
        .args(["-framework", "Foundation", "-lz", "-lpthread"])
        .arg("-o")
        .arg(&out);
    ios.apply(&mut cxx).env("IOS_TARGET", &target);
    checked(&mut cxx, "compile and link oneios-fairplayd")?;
    fs::set_permissions(&out, fs::Permissions::from_mode(0o755))?;

    // Verify the linked executable is a non-PAC arm64 iOS Mach-O.
    let data = fs::read(&out)?;
    let macho = MachO::parse(&data)?;
    if macho.arch() != "arm64" {
        return Err(format!("fairplayd: did not produce an arm64 executable (got {})", macho.arch()).into());
    }
    match macho.build_version() {
        Some((platform, _, _)) if platform == 2 => {}
        other => return Err(format!("fairplayd: executable is not an iOS Mach-O (build version {other:?})").into()),
    }

    if !opts.no_sign {
        sign(root, &ios, &out)?;
    }
    println!("fairplayd: built {}", out.display());
    Ok(out)
}

fn build_engine_lib(
    root: &Path,
    ios: &IosEnv,
    fp_dir: &Path,
    target: &str,
    cache: &Path,
    out_lib: &Path,
    jobs: usize,
) -> Result<()> {
    job::step("fairplayd engine");
    let work = cache.join(format!(".work-{}", std::process::id()));
    if work.exists() {
        fs::remove_dir_all(&work)?;
    }
    fs::create_dir_all(&work)?;
    let _cleanup = job::temp(work.clone());
    let obj_dir = work.join("obj");
    fs::create_dir_all(&obj_dir)?;

    let sources = engine_sources();
    let pool = rayon::ThreadPoolBuilder::new().num_threads(jobs.max(1)).build()?;
    let objs: std::result::Result<Vec<PathBuf>, String> = pool.install(|| {
        sources
            .par_iter()
            .map(|rel| {
                let source = fp_dir.join(rel);
                let obj = obj_dir.join(format!("{}.o", rel.replace('/', "_")));
                let mut cmd = Command::new(root.join("scripts/ios/ios-clang++"));
                cmd.current_dir(root)
                    .args([
                        "-std=c++20",
                        "-O2",
                        "-g0",
                        "-fPIC",
                        "-Wall",
                        "-Wextra",
                        "-Wno-unused-parameter",
                        "-Wno-missing-field-initializers",
                        "-I",
                    ])
                    .arg(fp_dir)
                    .arg("-c")
                    .arg(&source)
                    .arg("-o")
                    .arg(&obj);
                ios.apply(&mut cmd).env("IOS_TARGET", target);
                checked(&mut cmd, &format!("compile {rel}")).map_err(|e| e.to_string())?;
                Ok(obj)
            })
            .collect()
    });
    let objs = objs?;

    if let Some(parent) = out_lib.parent() {
        fs::create_dir_all(parent)?;
    }
    let _ = fs::remove_file(out_lib);
    if cfg!(target_os = "macos") {
        let mut cmd = Command::new("libtool");
        cmd.arg("-static").arg("-o").arg(out_lib).args(&objs);
        checked(&mut cmd, "archive liboneios_fairplay_engine.a")?;
    } else {
        let ar = ios.cctools.join("ar");
        let ar = if oneios_ios::is_executable(&ar) { ar } else { PathBuf::from("/usr/bin/llvm-ar") };
        let mut cmd = Command::new(ar);
        cmd.arg("rcs").arg(out_lib).args(&objs);
        checked(&mut cmd, "archive liboneios_fairplay_engine.a")?;
    }
    Ok(())
}

fn sign(root: &Path, ios: &IosEnv, binary: &Path) -> Result<()> {
    job::step("fairplayd sign");
    match oneios_ios::sign::allocator(root)
        .ok()
        .or_else(|| ldid_adjacent_allocator(ios))
        .filter(|p| oneios_ios::is_executable(p))
    {
        Some(allocator) => {
            let path = binary.to_str().ok_or("fairplayd: output path is not valid UTF-8")?;
            let signed = oneios_ios::sign::sign(path, SIGN_IDENTIFIER, None, &allocator)?;
            let line = signed.line();
            if !line.contains("arm64 pages=4096") {
                return Err(format!("fairplayd: unexpected signature line: {line}").into());
            }
            println!("fairplayd: signed {line}");
        }
        None => match find_ldid(ios) {
            Some(ldid) => {
                checked(Command::new(&ldid).arg("-S").arg(binary), "sign oneios-fairplayd with ldid")?;
                println!("fairplayd: signed with ldid");
            }
            None => {
                return Err(
                    "fairplayd: no codesign_allocate or ldid found (run scripts/setup/ios-toolchain.sh --ld, or pass --no-sign)".into()
                )
            }
        },
    }
    let signed_bytes = fs::read(binary)?;
    let slices = oneios_tweaks::macho::describe(&signed_bytes)
        .map_err(|e| format!("fairplayd: {} failed Mach-O signature verification: {e}", binary.display()))?;
    if slices.iter().any(|slice| slice.arch != "arm64" || slice.cdhash.len() != 40) {
        return Err(format!("fairplayd: {} is not a signed arm64 Mach-O with a valid CDHash", binary.display()).into());
    }
    Ok(())
}

fn ldid_adjacent_allocator(ios: &IosEnv) -> Option<PathBuf> {
    let candidate = ios.cctools.join("codesign_allocate");
    oneios_ios::is_executable(&candidate).then_some(candidate)
}

fn find_ldid(ios: &IosEnv) -> Option<PathBuf> {
    std::env::split_paths(&std::env::var_os("PATH")?)
        .map(|dir| dir.join("ldid"))
        .find(|path| oneios_ios::is_executable(path))
        .or_else(|| {
            let bundled = ios.cctools.join("ldid");
            oneios_ios::is_executable(&bundled).then_some(bundled)
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    fn repo_root() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(4).unwrap().to_path_buf()
    }

    #[test]
    fn engine_source_list_matches_vendored_tree() {
        let fp_dir = repo_root().join(IOSSTORE_CPP_DIR);
        assert!(
            fp_dir.is_dir(),
            "missing {} (git submodule update --init userland/fairplay/iOSStore)",
            fp_dir.display()
        );
        let mut on_disk = BTreeSet::new();
        for dir in ["fairplay", "core"] {
            let base = fp_dir.join(dir);
            let mut stack = vec![base];
            while let Some(d) = stack.pop() {
                for entry in fs::read_dir(&d).unwrap() {
                    let path = entry.unwrap().path();
                    if path.is_dir() {
                        stack.push(path);
                    } else if path.extension().is_some_and(|e| e == "cpp") {
                        on_disk.insert(path.strip_prefix(&fp_dir).unwrap().to_string_lossy().replace('\\', "/"));
                    }
                }
            }
        }
        let listed: BTreeSet<String> = engine_sources().into_iter().map(str::to_owned).collect();
        // Every listed source exists in the pinned iOSStore submodule, and every FairPlay engine .cpp
        // (fairplay/ and fairplay/current/) is compiled; the core subset is a subset of iOSStore's core.
        let missing: Vec<&String> = listed.difference(&on_disk).collect();
        assert!(missing.is_empty(), "build_fairplayd sources missing from iOSStore: {missing:?}");
        let fairplay: BTreeSet<String> = on_disk.iter().filter(|p| p.starts_with("fairplay/")).cloned().collect();
        let listed_fp: BTreeSet<String> = listed.iter().filter(|p| p.starts_with("fairplay/")).cloned().collect();
        assert_eq!(listed_fp, fairplay, "every iOSStore fairplay/ engine source must be compiled");
    }

    #[test]
    fn paths_and_target() {
        assert_eq!(arm64_target("27.0"), "arm64-apple-ios27.0");
        assert_eq!(arm64_target("16.5"), "arm64-apple-ios16.5");
        let sources = engine_sources();
        assert!(sources.contains(&"fairplay/fairplay_authorization.cpp"));
        assert!(sources.contains(&"core/plist.cpp"));
        assert!(sources.iter().any(|s| s.starts_with("fairplay/current/")));
        assert_eq!(sources.len(), FAIRPLAY_SOURCES.len() + CORE_SOURCES.len());
    }
}
