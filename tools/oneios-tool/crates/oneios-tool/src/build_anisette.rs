//! `oneios-tool build guest anisette`: the on-device Anisette / ADI / Store-AMD
//! provider `oneios-anisetted` (loopback `127.0.0.1:6969`) with the in-process
//! offline FairPlay decryptor `fpdec`.
//!
//! A Rust port of AppleAuthStore's `scripts/build-anisetted.py` (no Python per
//! CLAUDE.md). It cross-compiles, for the pinned arm64e iOS target:
//!   1. MbedTLS 3.6.2 `libmbedcrypto.a` (cmake),
//!   2. `apple-auth` v0.1.6 ADI/Store core (pinned commit, with
//!      `apple-auth-store-v1-md.patch` from the AppleAuthStore submodule applied as a separate patch) into
//!      `libapple_auth_adi.a` (MIT),
//!   3. the vendored `userland/anisette/fpdec.c` (`-DUNIXNU_FPDEC_LIBRARY_ONLY`),
//!   4. the vendored `userland/anisette/oneios_anisetted.mm`, linked against the
//!      two static libs plus Foundation and Security,
//! then ad-hoc signs the result with `userland/anisette/entitlements.plist`.
//!
//! The static deps are cached (hashed stamp) under `out/anisette/deps`. The
//! apple-auth clone and the MbedTLS tarball are build-time inputs fetched into
//! git-ignored `out/`; no Apple files are produced or staged here. Works on
//! macOS (xcrun) and on the Linux cross host (`scripts/ios/ios-clang` wrappers +
//! cctools, the same toolchain build_sapd's iOS path uses).
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use clap::Args;
use oneios_common::job;
use rayon::prelude::*;

use super::{build_jobs, checked, output_text, IosEnv, Result};

/// The AppleAuthStore submodule (gitlink `39ff0b8`, PR #12): its `anisetted/` supplies
/// `redwood_fp_enroll.*` and `apple-auth-store-v1-md.patch` at the same pin as the files.
pub const APPLEAUTHSTORE_DIR: &str = "userland/anisette/AppleAuthStore";
const APPLE_AUTH_REPO: &str = "https://github.com/apple-auth/apple-auth.git";
const APPLE_AUTH_TAG: &str = "v0.1.6";
const APPLE_AUTH_COMMIT: &str = "e8d4002c6eb51944d5aa05b0f45d035205939e0b";

const MBEDTLS_URL: &str = "https://github.com/Mbed-TLS/mbedtls/releases/download/mbedtls-3.6.2/mbedtls-3.6.2.tar.bz2";
const MBEDTLS_SHA256: &str = "8b54fb9bcf4d5a7078028e0520acddefb7900b3e66fec7f7175bb5b7d85ccdca";

/// The apple-auth ADI + Store core sources compiled into `libapple_auth_adi.a`.
const APPLE_AUTH_CORE_SOURCES: &[&str] = &[
    "src/adi/core.cpp",
    "src/adi/key_derivation.cpp",
    "src/adi/file_key/mutation.cpp",
    "src/adi/state.cpp",
    "src/adi/otp.cpp",
    "src/adi/mac.cpp",
    "src/adi/android.cpp",
    "src/adi/ios.cpp",
    "src/adi/parameters.cpp",
    "src/adi/provisioning.cpp",
    "src/adi/provisioning/mixer.cpp",
    "src/adi/provisioning/seed.cpp",
    "src/crypto/crypto.cpp",
    "src/store/core.cpp",
];

/// Static-library build of apple-auth needs no symbol-visibility export macros.
const STATIC_EXPORT_H: &str = "#ifndef APPLE_AUTH_EXPORT_H\n#define APPLE_AUTH_EXPORT_H\n#define APPLE_AUTH_EXPORT\n#define APPLE_AUTH_NO_EXPORT\n#define APPLE_AUTH_DEPRECATED\n#define APPLE_AUTH_DEPRECATED_EXPORT\n#define APPLE_AUTH_DEPRECATED_NO_EXPORT\n#endif\n";

#[derive(Args)]
pub struct Options {
    /// Output path for the oneios-anisetted executable (default: out/anisette/oneios-anisetted).
    #[arg(long)]
    out: Option<PathBuf>,
    /// Cache directory for the static dependencies (default: out/anisette/deps).
    #[arg(long)]
    cache_dir: Option<PathBuf>,
    /// Code-signature page size in bytes (4096 or 16384; iOS 27 arm64e defaults to 16384).
    #[arg(long, default_value_t = 16384)]
    pagesize: u32,
    /// Do not ad-hoc sign the output (signing is on by default).
    #[arg(long)]
    no_sign: bool,
    /// Verify apple-auth-store-v1-md.patch applies against a local apple-auth checkout, then exit.
    #[arg(long)]
    self_test_patch: Option<PathBuf>,
}

impl Options {
    pub fn with_out(out: Option<PathBuf>) -> Self {
        Self { out, cache_dir: None, pagesize: 16384, no_sign: false, self_test_patch: None }
    }
}

struct Tooling {
    ar: PathBuf,
    ranlib: PathBuf,
    /// A C / C++ compiler pair that cmake and clang++ can call with -target/-isysroot baked in.
    cc: PathBuf,
    cxx: PathBuf,
    /// Whether to archive with `libtool -static` (macOS) or `<ar> rcs` (Linux llvm-ar).
    use_libtool: bool,
}

impl Tooling {
    /// Build compiler wrappers under `work/bin` so cmake records a stable, target-pinned
    /// compiler (mirrors build_sapd's iOS Unicorn path). On macOS the wrappers call xcrun
    /// clang; on Linux they call the host clang the same way `scripts/ios/ios-clang` does.
    fn prepare(ios: &IosEnv, work: &Path) -> Result<Self> {
        let bin = work.join("bin");
        fs::create_dir_all(&bin)?;
        let darwin = ios.host == "Darwin";
        let (base_clang, base_clangxx, ar, ranlib) = if darwin {
            let clang =
                output_text(Command::new("xcrun").args(["--sdk", "iphoneos", "--find", "clang"]), "find clang")?;
            let clangxx =
                output_text(Command::new("xcrun").args(["--sdk", "iphoneos", "--find", "clang++"]), "find clang++")?;
            let ar = output_text(Command::new("xcrun").args(["--sdk", "iphoneos", "--find", "ar"]), "find ar")?;
            let ranlib =
                output_text(Command::new("xcrun").args(["--sdk", "iphoneos", "--find", "ranlib"]), "find ranlib")?;
            (clang, clangxx, PathBuf::from(ar), PathBuf::from(ranlib))
        } else {
            let clang = ios.clang.to_string_lossy().into_owned();
            // The C++ driver sits next to the C one (clang -> clang++, clang-NN -> clang++-NN).
            let clangxx = if let Some(name) = ios.clang.file_name().and_then(|n| n.to_str()) {
                ios.clang.with_file_name(name.replacen("clang", "clang++", 1)).to_string_lossy().into_owned()
            } else {
                format!("{clang}++")
            };
            (clang, clangxx, PathBuf::from("/usr/bin/llvm-ar"), PathBuf::from("/usr/bin/llvm-ranlib"))
        };
        let write = |name: &str, driver: &str| -> Result<PathBuf> {
            let path = bin.join(name);
            fs::write(
                &path,
                format!(
                    "#!/bin/sh\nexec \"{driver}\" -target \"{target}\" -isysroot \"{sdk}\" -Qunused-arguments \"$@\"\n",
                    target = ios.target,
                    sdk = ios.sdk.display(),
                ),
            )?;
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755))?;
            Ok(path)
        };
        let cc = write("cc", &base_clang)?;
        let cxx = write("c++", &base_clangxx)?;
        Ok(Self { ar, ranlib, cc, cxx, use_libtool: darwin })
    }
}

pub fn build(root: &Path, opts: &Options) -> Result<PathBuf> {
    let ani_dir = root.join("userland/anisette");
    let aas_dir = root.join(APPLEAUTHSTORE_DIR);
    let patch = aas_dir.join("anisetted/apple-auth-store-v1-md.patch");
    if !patch.is_file() {
        return Err(format!(
            "anisette: missing {} (git submodule update --init {APPLEAUTHSTORE_DIR})",
            patch.display()
        )
        .into());
    }

    if let Some(checkout) = &opts.self_test_patch {
        let checkout = checkout.canonicalize()?;
        checked(
            Command::new("git").arg("-C").arg(&checkout).args(["apply", "--check"]).arg(&patch),
            "verify apple-auth-store-v1-md.patch",
        )?;
        for rel in APPLE_AUTH_CORE_SOURCES {
            if !checkout.join(rel).is_file() {
                return Err(format!("anisette: apple-auth checkout lacks core source {rel}").into());
            }
        }
        println!("anisette: apple-auth-store-v1-md.patch and {} core sources verified", APPLE_AUTH_CORE_SOURCES.len());
        return Ok(checkout);
    }

    let mm = ani_dir.join("oneios_anisetted.mm");
    let fpdec = ani_dir.join("fpdec.c");
    let enroll_dir = aas_dir.join("anisetted");
    let enroll_src = enroll_dir.join("redwood_fp_enroll.cpp");
    for p in [&mm, &fpdec, &enroll_src] {
        if !p.is_file() {
            return Err(format!("anisette: missing {}", p.display()).into());
        }
    }

    if opts.pagesize != 4096 && opts.pagesize != 16384 {
        return Err(format!("anisette: --pagesize must be 4096 or 16384, not {}", opts.pagesize).into());
    }
    let jobs = build_jobs();
    let ios = IosEnv::load(root)?;
    if !ios.target.starts_with("arm64e-") {
        return Err(format!("anisette: {}: the daemon must be an arm64e iOS target", ios.target).into());
    }
    let cache = opts.cache_dir.clone().unwrap_or_else(|| root.join("out/anisette/deps"));
    fs::create_dir_all(&cache)?;
    let deps = ensure_static_deps(root, &ios, &cache, &patch, jobs)?;

    let out = opts.out.clone().unwrap_or_else(|| root.join("out/anisette/oneios-anisetted"));
    if let Some(parent) = out.parent() {
        fs::create_dir_all(parent)?;
    }

    job::step("anisette compile");
    let fpdec_obj = out.with_file_name("fpdec.o");
    let mut cc = Command::new(root.join("scripts/ios/ios-clang"));
    cc.current_dir(root)
        .args(["-std=c11", "-O2", "-g0", "-Wall", "-Wextra", "-Wno-unused-function", "-DUNIXNU_FPDEC_LIBRARY_ONLY"])
        .arg("-I")
        .arg(&ani_dir)
        .arg("-c")
        .arg(&fpdec)
        .arg("-o")
        .arg(&fpdec_obj);
    ios.apply(&mut cc);
    checked(&mut cc, "compile fpdec.c")?;

    let enroll_obj = out.with_file_name("redwood_fp_enroll.o");
    let mut ecxx = Command::new(root.join("scripts/ios/ios-clang++"));
    ecxx.current_dir(root)
        .args(["-std=c++20", "-O2", "-g0", "-Wall", "-Wextra", "-Wno-unused-function"])
        .arg("-I")
        .arg(&enroll_dir)
        .arg("-I")
        .arg(&deps.mbed_inc)
        .arg("-c")
        .arg(&enroll_src)
        .arg("-o")
        .arg(&enroll_obj);
    ios.apply(&mut ecxx);
    checked(&mut ecxx, "compile redwood_fp_enroll.cpp")?;

    let mut cxx = Command::new(root.join("scripts/ios/ios-clang++"));
    cxx.current_dir(root)
        .args(["-std=c++20", "-O2", "-g0", "-fobjc-arc", "-Wall", "-Wextra", "-Wno-unused-function"])
        .args(["-Wno-deprecated-declarations", "-DAPPLE_AUTH_STATIC_DEFINE"])
        .arg("-I")
        .arg(&ani_dir)
        .arg("-I")
        .arg(&enroll_dir)
        .arg("-I")
        .arg(&deps.aa_inc)
        .arg("-I")
        .arg(&deps.mbed_inc)
        .arg(&mm)
        .arg(&fpdec_obj)
        .arg(&enroll_obj)
        .arg(&deps.aa_lib)
        .arg(&deps.mbed_lib)
        .args(["-framework", "Foundation", "-framework", "Security"])
        .arg("-o")
        .arg(&out);
    ios.apply(&mut cxx);
    checked(&mut cxx, "compile and link oneios-anisetted")?;
    let _ = fs::remove_file(&fpdec_obj);
    let _ = fs::remove_file(&enroll_obj);
    fs::set_permissions(&out, fs::Permissions::from_mode(0o755))?;

    if !opts.no_sign {
        sign(root, &ios, &out, &ani_dir.join("entitlements.plist"), opts.pagesize)?;
    }
    println!("anisette: built {}", out.display());
    Ok(out)
}

struct Deps {
    aa_lib: PathBuf,
    mbed_lib: PathBuf,
    aa_inc: PathBuf,
    mbed_inc: PathBuf,
}

fn ensure_static_deps(root: &Path, ios: &IosEnv, cache: &Path, patch: &Path, jobs: usize) -> Result<Deps> {
    let mbed_lib = cache.join("libmbedcrypto.a");
    let aa_lib = cache.join("libapple_auth_adi.a");
    let mbed_inc = cache.join("mbed-include");
    let aa_inc = cache.join("aa-include");
    let stamp = cache.join("stamp.txt");
    let want = deps_stamp(&ios.target, &fs::read(patch)?, APPLE_AUTH_CORE_SOURCES);
    let ready = mbed_lib.is_file()
        && aa_lib.is_file()
        && mbed_inc.join("mbedtls/md.h").is_file()
        && aa_inc.join("apple_auth/core.hpp").is_file()
        && fs::read_to_string(&stamp).map(|s| s == want).unwrap_or(false);
    if ready {
        return Ok(Deps { aa_lib, mbed_lib, aa_inc, mbed_inc });
    }

    let work = cache.join(format!(".work-{}", std::process::id()));
    if work.exists() {
        fs::remove_dir_all(&work)?;
    }
    fs::create_dir_all(&work)?;
    let _cleanup = job::temp(work.clone());
    let tooling = Tooling::prepare(ios, &work)?;

    build_mbedcrypto(root, ios, &tooling, &work, &mbed_lib, &mbed_inc, jobs)?;
    build_apple_auth(&tooling, &work, &mbed_inc, patch, &aa_lib, &aa_inc, jobs)?;

    fs::write(&stamp, want)?;
    Ok(Deps { aa_lib, mbed_lib, aa_inc, mbed_inc })
}

fn build_mbedcrypto(
    root: &Path,
    ios: &IosEnv,
    tooling: &Tooling,
    work: &Path,
    out_lib: &Path,
    out_inc: &Path,
    jobs: usize,
) -> Result<()> {
    job::step("anisette mbedcrypto");
    for tool in ["cmake", "tar", "curl"] {
        require_tool(tool)?;
    }
    let tarball = root.join("out/mbedtls-3.6.2.tar.bz2");
    if !tarball.is_file() {
        download(MBEDTLS_URL, &tarball)?;
    }
    verify_sha(&tarball, MBEDTLS_SHA256)?;
    let src_root = work.join("mbedtls-src");
    fs::create_dir_all(&src_root)?;
    checked(Command::new("tar").arg("-xjf").arg(&tarball).arg("-C").arg(&src_root), "extract MbedTLS")?;
    let mut subdirs = fs::read_dir(&src_root)?.filter_map(|e| e.ok().map(|e| e.path())).filter(|p| p.is_dir());
    let mbed_dir = subdirs.next().ok_or("anisette: empty MbedTLS tarball")?;
    if subdirs.next().is_some() {
        return Err("anisette: unexpected MbedTLS tarball layout".into());
    }

    let build = work.join("mbedtls-build");
    let c_flags = format!("-target {} -isysroot {} -Os -fstack-protector-strong", ios.target, ios.sdk.display());
    let mut configure = Command::new("cmake");
    configure
        .arg("-S")
        .arg(&mbed_dir)
        .arg("-B")
        .arg(&build)
        .args([
            "-DCMAKE_BUILD_TYPE=Release",
            "-DCMAKE_SYSTEM_NAME=Darwin",
            "-DCMAKE_SYSTEM_PROCESSOR=arm64",
            "-DCMAKE_TRY_COMPILE_TARGET_TYPE=STATIC_LIBRARY",
            "-DCMAKE_OSX_ARCHITECTURES=arm64e",
            "-DCMAKE_OSX_DEPLOYMENT_TARGET=",
            "-DENABLE_TESTING=OFF",
            "-DENABLE_PROGRAMS=OFF",
            "-DUSE_SHARED_MBEDTLS_LIBRARY=OFF",
            "-DUSE_STATIC_MBEDTLS_LIBRARY=ON",
            "-DMBEDTLS_FATAL_WARNINGS=OFF",
        ])
        .arg(format!("-DCMAKE_C_COMPILER={}", tooling.cc.display()))
        .arg(format!("-DCMAKE_AR={}", tooling.ar.display()))
        .arg(format!("-DCMAKE_RANLIB={}", tooling.ranlib.display()))
        .arg(format!("-DCMAKE_OSX_SYSROOT={}", ios.sdk.display()))
        .arg(format!("-DCMAKE_C_FLAGS={c_flags}"));
    if which("ninja").is_some() {
        configure.args(["-G", "Ninja"]);
    }
    checked(&mut configure, "configure MbedTLS")?;
    checked(
        Command::new("cmake")
            .arg("--build")
            .arg(&build)
            .args(["--target", "mbedcrypto", "--parallel"])
            .arg(jobs.to_string()),
        "build mbedcrypto",
    )?;
    let built = build.join("library/libmbedcrypto.a");
    if !built.is_file() {
        return Err(format!("anisette: mbedcrypto build produced no {}", built.display()).into());
    }
    if let Some(parent) = out_lib.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::copy(&built, out_lib)?;
    if out_inc.exists() {
        fs::remove_dir_all(out_inc)?;
    }
    copy_tree(&mbed_dir.join("include"), out_inc)?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn build_apple_auth(
    tooling: &Tooling,
    work: &Path,
    mbed_inc: &Path,
    patch: &Path,
    out_lib: &Path,
    out_inc: &Path,
    jobs: usize,
) -> Result<()> {
    job::step("anisette apple-auth");
    require_tool("git")?;
    let src = work.join("apple-auth-src");
    checked(
        Command::new("git").args(["clone", "--depth", "1", "--branch", APPLE_AUTH_TAG, APPLE_AUTH_REPO]).arg(&src),
        "clone apple-auth",
    )?;
    let head = output_text(Command::new("git").arg("-C").arg(&src).args(["rev-parse", "HEAD"]), "apple-auth HEAD")?;
    if head != APPLE_AUTH_COMMIT {
        return Err(format!("anisette: apple-auth {APPLE_AUTH_TAG} is {head}, not the pin {APPLE_AUTH_COMMIT}").into());
    }
    checked(Command::new("git").arg("-C").arg(&src).arg("apply").arg(patch), "apply apple-auth-store-v1-md.patch")?;

    let gen_inc = work.join("apple-auth-gen-inc");
    fs::create_dir_all(gen_inc.join("apple_auth"))?;
    fs::write(gen_inc.join("apple_auth/export.h"), STATIC_EXPORT_H)?;

    let obj_dir = work.join("apple-auth-obj");
    fs::create_dir_all(&obj_dir)?;
    let includes = [src.join("include"), gen_inc.clone(), src.join("src"), mbed_inc.to_path_buf()];
    let pool = rayon::ThreadPoolBuilder::new().num_threads(jobs.max(1)).build()?;
    let objs: std::result::Result<Vec<PathBuf>, String> = pool.install(|| {
        APPLE_AUTH_CORE_SOURCES
            .par_iter()
            .map(|rel| {
                let source = src.join(rel);
                if !source.is_file() {
                    return Err(format!("anisette: apple-auth source {rel} is missing"));
                }
                let obj = obj_dir.join(format!("{}.o", rel.replace('/', "_")));
                let mut cmd = Command::new(&tooling.cxx);
                cmd.args(["-std=c++20", "-O2", "-g0", "-DAPPLE_AUTH_STATIC_DEFINE"]);
                for inc in &includes {
                    cmd.arg("-I").arg(inc);
                }
                cmd.arg("-c").arg(&source).arg("-o").arg(&obj);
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
    if tooling.use_libtool {
        require_tool("libtool")?;
        let mut cmd = Command::new("libtool");
        cmd.arg("-static").arg("-o").arg(out_lib).args(&objs);
        checked(&mut cmd, "archive libapple_auth_adi.a")?;
    } else {
        let mut cmd = Command::new(&tooling.ar);
        cmd.arg("rcs").arg(out_lib).args(&objs);
        checked(&mut cmd, "archive libapple_auth_adi.a")?;
    }

    if out_inc.exists() {
        fs::remove_dir_all(out_inc)?;
    }
    copy_tree(&src.join("include/apple_auth"), &out_inc.join("apple_auth"))?;
    fs::copy(gen_inc.join("apple_auth/export.h"), out_inc.join("apple_auth/export.h"))?;
    Ok(())
}

fn sign(root: &Path, ios: &IosEnv, binary: &Path, entitlements: &Path, pagesize: u32) -> Result<()> {
    job::step("anisette sign");
    let ent = fs::read(entitlements).map_err(|e| format!("read {}: {e}", entitlements.display()))?;
    match oneios_ios::sign::allocator(root)
        .ok()
        .or_else(|| ldid_adjacent_allocator(ios))
        .filter(|p| oneios_ios::is_executable(p))
    {
        Some(allocator) => {
            let path = binary.to_str().ok_or("anisette: output path is not valid UTF-8")?;
            let signed = oneios_ios::sign::sign(path, "com.oneios.anisetted", Some(&ent), &allocator)?;
            let line = signed.line();
            // Record the page size we built for; OneiOS's signer governs the actual CS page size.
            println!("anisette: signed (requested pagesize={pagesize}) {line}");
        }
        None => match find_ldid(ios) {
            Some(ldid) => {
                checked(
                    Command::new(&ldid).arg(format!("-S{}", entitlements.display())).arg(binary),
                    "sign oneios-anisetted with ldid",
                )?;
                println!("anisette: signed with ldid (requested pagesize={pagesize})");
            }
            None => {
                return Err("anisette: no codesign_allocate or ldid found (run scripts/setup/ios-toolchain.sh --ld, or pass --no-sign)".into())
            }
        },
    }
    Ok(())
}

fn ldid_adjacent_allocator(ios: &IosEnv) -> Option<PathBuf> {
    let candidate = ios.cctools.join("codesign_allocate");
    oneios_ios::is_executable(&candidate).then_some(candidate)
}

fn find_ldid(ios: &IosEnv) -> Option<PathBuf> {
    which("ldid").or_else(|| {
        let bundled = ios.cctools.join("ldid");
        oneios_ios::is_executable(&bundled).then_some(bundled)
    })
}

fn which(name: &str) -> Option<PathBuf> {
    std::env::split_paths(&std::env::var_os("PATH")?)
        .map(|dir| dir.join(name))
        .find(|path| oneios_ios::is_executable(path))
}

fn require_tool(name: &str) -> Result<PathBuf> {
    which(name).ok_or_else(|| format!("anisette: no {name} in PATH").into())
}

fn download(url: &str, output: &Path) -> Result<()> {
    require_tool("curl")?;
    if let Some(parent) = output.parent() {
        fs::create_dir_all(parent)?;
    }
    // Download to a per-process temp and publish only on success, so a failed or
    // interrupted fetch never leaves a truncated file for the next build.
    let part = job::temp(output.with_extension(format!("part.{}", std::process::id())));
    job::step("anisette download");
    checked(Command::new("curl").args(["-fL", "--retry", "3", url, "-o"]).arg(part.path()), "download pinned input")?;
    fs::rename(part.path(), output)?;
    part.keep();
    Ok(())
}

fn verify_sha(path: &Path, expected: &str) -> Result<()> {
    let actual = oneios_common::sha256_hex(&fs::read(path)?);
    if actual != expected {
        return Err(format!("anisette: {} failed SHA-256: expected {expected}, got {actual}", path.display()).into());
    }
    Ok(())
}

fn copy_tree(from: &Path, to: &Path) -> Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let dst = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_tree(&entry.path(), &dst)?;
        } else {
            fs::copy(entry.path(), &dst)?;
        }
    }
    Ok(())
}

fn deps_stamp(ios_target: &str, patch: &[u8], sources: &[&str]) -> String {
    format!(
        "{}:{}:{}:{}:{}\n",
        ios_target,
        APPLE_AUTH_COMMIT,
        MBEDTLS_SHA256,
        oneios_common::sha256_hex(patch),
        oneios_common::sha256_hex(sources.join("\n").as_bytes())
    )
}

#[cfg(test)]
mod tests {
    use super::{deps_stamp, APPLE_AUTH_CORE_SOURCES};

    #[test]
    fn apple_auth_core_sources_include_every_platform() {
        // src/adi/core.cpp dispatches to each platform's generate_*_otp and
        // decode_*_device_key; dropping one leaves undefined symbols at link time.
        for required in [
            "src/adi/core.cpp",
            "src/adi/otp.cpp",
            "src/adi/mac.cpp",
            "src/adi/android.cpp",
            "src/adi/ios.cpp",
            "src/store/core.cpp",
        ] {
            assert!(APPLE_AUTH_CORE_SOURCES.contains(&required), "missing apple-auth source {required}");
        }
    }

    #[test]
    fn deps_stamp_changes_with_source_list() {
        // A cached libapple_auth_adi.a from an older source list must be rebuilt.
        let base = deps_stamp("arm64e-apple-ios27.0", b"patch", APPLE_AUTH_CORE_SOURCES);
        let without_ios: Vec<&str> =
            APPLE_AUTH_CORE_SOURCES.iter().copied().filter(|s| *s != "src/adi/ios.cpp").collect();
        assert_ne!(base, deps_stamp("arm64e-apple-ios27.0", b"patch", &without_ios));
    }
}
