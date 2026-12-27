// SPDX-License-Identifier: Apache-2.0
//! Build Gunyah's external modules with the pinned Ylarod Android DDK archives.
//! Based on the native builder in OneiOS ec859354 and Cris's OneOS build scripts (732c97e).

use super::{checked, copy, need, sha256_file, worker_tool, Ctx, Result};
use oneios_common::job;
use oneios_ios::is_executable;
use rand_core::{OsRng, RngCore};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::env;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::{symlink, DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

const DDK_LFS_BATCH: &str = "https://cnb.cool/Ylarod/ddk-lfs.git/info/lfs/objects/batch";

/// The Git LFS object IDs are the SHA-256 digests of Ylarod/ddk-prebuilts' compressed archives.
struct Pins {
    clang: &'static str,
    kdir_oid: &'static str,
    kdir_size: u64,
    src_oid: &'static str,
    src_size: u64,
    clang_oid: &'static str,
    clang_size: u64,
}

fn pins(kmi: &str) -> Result<Pins> {
    Ok(match kmi {
        "android15-6.6" => Pins {
            clang: "clang-r510928",
            kdir_oid: "4b56f93552c4b99979b1596b27f5729e58f29da1334980545c2836faf02e377b",
            kdir_size: 147_999_042,
            src_oid: "0f3685f60556b74332d3ac9e053790b4f2f3f8dd5962dfc24c202c9c918cda5b",
            src_size: 172_998_543,
            clang_oid: "58ffd5ceca485118209c56b1026baf000b45546f3265b35b91f97725eddea659",
            clang_size: 713_034_553,
        },
        "android14-6.1" => Pins {
            clang: "clang-r487747c",
            kdir_oid: "b253b7f001b86697d9f39e7576a3c198577f55d72fa4d09681aac759ebb58808",
            kdir_size: 116_849_778,
            src_oid: "a0e0d938890dc1ecd6c8676f4342ba295c578296b526ba6a18aeae3135216205",
            src_size: 165_166_621,
            clang_oid: "f4d7d13564b5af75466a94aec2b47ca90f3d173718ce04c396fe3b69b87eab18",
            clang_size: 577_426_253,
        },
        "android16-6.12" => Pins {
            clang: "clang-r536225",
            kdir_oid: "14c9e94e20751b2135c816554d262c2271298840999c3d042072504cb8b41d76",
            kdir_size: 201_548_233,
            src_oid: "c2b6d8e89a27b6663502d37bc4b9d2107f82c7c4a968792c6fdb9214a2b65a63",
            src_size: 183_611_226,
            clang_oid: "46fe912e03a0acda390e206561498362c5e9e10ad2ec244406fa6e5f2dc22656",
            clang_size: 889_388_672,
        },
        _ => return Err(format!("no pinned DDK archives for {kmi}")),
    })
}

pub(super) fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .https_only(true)
        .timeout_connect(Duration::from_secs(30))
        .timeout_read(Duration::from_secs(120))
        .build()
}

/// LFS actions and redirect targets can contain signed URLs. Only report the status or transport category.
fn http_error(error: ureq::Error) -> String {
    match error {
        ureq::Error::Status(status, _) => format!("HTTP {status}"),
        ureq::Error::Transport(error) => error.kind().to_string(),
    }
}

/// Every transfer and Kbuild invocation owns a fresh directory, even for concurrent calls in one process.
fn scratch(parent: &Path) -> Result<job::Temp> {
    fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    let dir = parent.join(format!(".ddk-{:016x}", OsRng.next_u64()));
    fs::DirBuilder::new().mode(0o700).create(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    Ok(job::temp(dir))
}

fn save_response(response: ureq::Response, dest: &Path, what: &str, sha256: &str, size: Option<u64>) -> Result<()> {
    if response.status() != 200 {
        return Err(format!("{what}: HTTP {}", response.status()));
    }
    let total = size.or_else(|| response.header("Content-Length")?.parse().ok());
    let progress = job::Progress::new(&format!("download {what}"), "bytes", total.unwrap_or(0));
    let dir = scratch(dest.parent().ok_or("download destination needs a file name")?)?;
    let part = dir.path().join("download");
    let mut file = File::create_new(&part).map_err(|e| format!("{}: {e}", part.display()))?;
    let mut reader = response.into_reader();
    let mut hasher = Sha256::new();
    let mut buf = vec![0; 1 << 20];
    let mut bytes = 0u64;
    loop {
        let n = reader.read(&mut buf).map_err(|e| format!("read {what}: {}", e.kind()))?;
        if n == 0 {
            break;
        }
        bytes += n as u64;
        if bytes > size.unwrap_or(4u64 << 30) {
            return Err(format!("{what}: download is larger than expected"));
        }
        file.write_all(&buf[..n]).map_err(|e| format!("{}: {e}", part.display()))?;
        hasher.update(&buf[..n]);
        progress.add(n as u64);
    }
    if let Some(expected) = size {
        if bytes != expected {
            return Err(format!("{what}: downloaded {bytes} bytes, expected {expected}"));
        }
    }
    let got = format!("{:x}", hasher.finalize());
    if got != sha256 {
        return Err(format!("{what}: SHA-256 {got}, expected {sha256}"));
    }
    file.sync_all().map_err(|e| format!("{}: {e}", part.display()))?;
    fs::rename(&part, dest).map_err(|e| format!("{}: {e}", dest.display()))?;
    progress.finish();
    Ok(())
}

/// Verify local bytes before contacting even the LFS batch service. Each retry can obtain a fresh signed URL.
fn fetch(
    sha256: &str,
    size: Option<u64>,
    dest: &Path,
    what: &str,
    request: impl Fn() -> Result<ureq::Response>,
) -> Result<()> {
    if let Ok(meta) = dest.symlink_metadata() {
        if meta.is_file() && size.is_none_or(|n| meta.len() == n) && sha256_file(dest)? == sha256 {
            return Ok(());
        }
    }
    let mut last = String::new();
    for _ in 0..3 {
        let response = request().map_err(|e| format!("{what}: {e}"));
        match response.and_then(|r| save_response(r, dest, what, sha256, size)) {
            Ok(()) => return Ok(()),
            Err(e) => last = e,
        }
    }
    Err(last)
}

/// Shared with the pinned kapi_check packages.
pub(super) fn download(
    agent: &ureq::Agent,
    url: &str,
    headers: &[(String, String)],
    sha256: &str,
    size: Option<u64>,
    dest: &Path,
    what: &str,
) -> Result<()> {
    fetch(sha256, size, dest, what, || {
        let mut request = agent.get(url);
        for (name, value) in headers {
            request = request.set(name, value);
        }
        request.call().map_err(http_error)
    })
}

fn fetch_lfs(agent: &ureq::Agent, archives: &Path, name: &str, oid: &str, size: u64) -> Result<PathBuf> {
    let dest = archives.join(format!("{name}.tar.zst"));
    fetch(oid, Some(size), &dest, name, || {
        job::step(&format!("DDK LFS {name}"));
        let body = serde_json::json!({
            "operation": "download",
            "transfers": ["basic"],
            "objects": [{"oid": oid, "size": size}],
        });
        let answer = agent
            .post(DDK_LFS_BATCH)
            .set("Accept", "application/vnd.git-lfs+json")
            .set("Content-Type", "application/vnd.git-lfs+json")
            .send_string(&body.to_string())
            .map_err(|e| format!("DDK LFS batch: {}", http_error(e)))?;
        let doc: Value = serde_json::from_reader(answer.into_reader().take(1 << 20))
            .map_err(|_| "invalid DDK LFS batch response")?;
        let action = &doc["objects"][0]["actions"]["download"];
        let url = action["href"].as_str().ok_or_else(|| format!("no LFS download action for {oid}"))?;
        let mut request = agent.get(url);
        if let Some(headers) = action["header"].as_object() {
            for (name, value) in headers {
                request = request.set(name, value.as_str().ok_or("invalid DDK LFS header")?);
            }
        }
        request.call().map_err(http_error)
    })?;
    Ok(dest)
}

fn unpack(archive: &Path, dest: &Path) -> Result<()> {
    job::step(&format!("extract DDK {}", archive.file_name().unwrap_or_default().to_string_lossy()));
    fs::create_dir_all(dest).map_err(|e| format!("{}: {e}", dest.display()))?;
    let file = File::open(archive).map_err(|e| format!("{}: {e}", archive.display()))?;
    let decoder = ruzstd::decoding::StreamingDecoder::new(io::BufReader::new(file))
        .map_err(|e| format!("{}: {e}", archive.display()))?;
    tar::Archive::new(decoder).unpack(dest).map_err(|e| format!("unpack {}: {e}", archive.display()))
}

/// Kbuild checks the resolved source and object directories for whitespace.
fn kbuild_dir(dir: &Path) -> Result<PathBuf> {
    fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let path = fs::canonicalize(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let text = path.to_str().ok_or_else(|| format!("non-UTF-8 Kbuild directory: {}", dir.display()))?;
    if text.chars().any(char::is_whitespace) {
        return Err(format!("Kbuild cannot use whitespace in {text}. Set ONEIOS_GUNYAH_OUT to a path without spaces"));
    }
    Ok(path)
}

/// The binary tree includes the source Makefile and records its original path in auto.conf.cmd.
/// Only rewrite links into /opt/ddk and never walk through a symlink.
fn relocate(root: &Path, kmi: &str) -> Result<()> {
    let kdir = root.join("kdir").join(kmi);
    let prefix = format!("{}/", root.display());
    for name in ["Makefile", "include/config/auto.conf.cmd"] {
        let path = kdir.join(name);
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(e) if name != "Makefile" && e.kind() == io::ErrorKind::NotFound => continue,
            Err(e) => return Err(format!("{}: {e}", path.display())),
        };
        fs::write(&path, text.replace("/opt/ddk/", &prefix)).map_err(|e| format!("{}: {e}", path.display()))?;
    }
    let source = kdir.join("source");
    if let Err(e) = fs::remove_file(&source) {
        if e.kind() != io::ErrorKind::NotFound {
            return Err(format!("{}: {e}", source.display()));
        }
    }
    symlink(root.join("src").join(kmi), &source).map_err(|e| format!("{}: {e}", source.display()))?;
    let mut dirs = vec![root.to_path_buf()];
    while let Some(dir) = dirs.pop() {
        for entry in fs::read_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))? {
            let entry = entry.map_err(|e| format!("{}: {e}", dir.display()))?;
            let kind = entry.file_type().map_err(|e| format!("{}: {e}", entry.path().display()))?;
            if kind.is_dir() {
                dirs.push(entry.path());
            } else if kind.is_symlink() {
                let path = entry.path();
                let target = fs::read_link(&path).map_err(|e| format!("{}: {e}", path.display()))?;
                if let Ok(relative) = target.strip_prefix("/opt/ddk") {
                    fs::remove_file(&path)
                        .and_then(|()| symlink(root.join(relative), &path))
                        .map_err(|e| format!("{}: {e}", path.display()))?;
                }
            }
        }
    }
    Ok(())
}

struct DdkTree {
    kdir: PathBuf,
    clang_bin: Option<PathBuf>,
    // Hold the branch lock through Kbuild so a second worker cannot replace a tree in use.
    _lock: File,
}

/// Reuse ec859354's cache layout and stamp. Allow different KMIs to prepare and build independently.
fn ddk_tree(out: &Path, kmi: &str) -> Result<DdkTree> {
    let pin = pins(kmi)?;
    let base = kbuild_dir(&out.join("ddk"))?;
    let lock_path = base.join(format!("{kmi}.lock"));
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(&lock_path)
        .map_err(|e| format!("{}: {e}", lock_path.display()))?;
    lock.lock().map_err(|e| format!("lock {}: {e}", lock_path.display()))?;

    let native = cfg!(target_arch = "aarch64");
    let root = base.join(kmi);
    let src = root.join("src").join(kmi);
    let kdir = root.join("kdir").join(kmi);
    let clang_bin = (!native).then(|| root.join("clang").join(pin.clang).join("bin"));
    let marker = base.join(format!("{kmi}.ready"));
    let stamp = format!(
        "kdir {}\nsrc {}\nclang {}\nnative {native}\npath {}\n",
        pin.kdir_oid,
        pin.src_oid,
        if native { "native" } else { pin.clang_oid },
        base.display()
    );
    let complete = || {
        src.join("Makefile").is_file()
            && kdir.join("Makefile").is_file()
            && fs::read_link(kdir.join("source")).is_ok_and(|target| target == src)
            && clang_bin
                .as_ref()
                .is_none_or(|bin| is_executable(&bin.join("clang")) && is_executable(&bin.join("llvm-strip")))
    };
    if fs::read_to_string(&marker).ok().as_deref() != Some(&stamp) || !complete() {
        let archives = base.join("archives");
        let agent = agent();
        let build_archive = fetch_lfs(&agent, &archives, &format!("kdir-{kmi}"), pin.kdir_oid, pin.kdir_size)?;
        let src_archive = fetch_lfs(&agent, &archives, &format!("src-{kmi}"), pin.src_oid, pin.src_size)?;
        let clang_archive = clang_bin
            .as_ref()
            .map(|_| fetch_lfs(&agent, &archives, pin.clang, pin.clang_oid, pin.clang_size))
            .transpose()?;

        // A failed download leaves the old tree alone. An interrupted extraction can never have a ready marker.
        if marker.exists() {
            fs::remove_file(&marker).map_err(|e| format!("{}: {e}", marker.display()))?;
        }
        if root.exists() {
            fs::remove_dir_all(&root).map_err(|e| format!("{}: {e}", root.display()))?;
        }
        unpack(&src_archive, &root.join("src"))?;
        unpack(&build_archive, &root.join("kdir"))?;
        if let Some(clang) = clang_archive {
            unpack(&clang, &root.join("clang"))?;
        }
        relocate(&root, kmi)?;
        if !complete() {
            return Err(format!("incomplete DDK for {kmi} under {}", root.display()));
        }
        fs::write(&marker, stamp).map_err(|e| format!("{}: {e}", marker.display()))?;
    }
    Ok(DdkTree { kdir, clang_bin, _lock: lock })
}

fn copy_includes(dir: &Path, dest: &Path) -> Result<()> {
    for entry in fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))? {
        let entry = entry.map_err(|e| format!("{}: {e}", dir.display()))?;
        let path = entry.path();
        if matches!(path.extension().and_then(|e| e.to_str()), Some("h" | "inc")) {
            copy(&path, &dest.join(entry.file_name()))?;
        }
    }
    Ok(())
}

fn stage_module(source: &Path, name: &str, build: &Path) -> Result<()> {
    if !name.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_')
        || !name.bytes().all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
    {
        return Err(format!("invalid Kbuild module name {name:?}"));
    }
    let dir = source.parent().ok_or("expected a module .c file")?;
    copy(source, &build.join(format!("{name}.c")))?;
    copy_includes(dir, build)?;
    let mut makefile = format!("obj-m += {name}.o\n");
    if name == "gh_hugepage_reserve" {
        // The unity source includes parts/*.c.inc and the ABI header generated by the hugepage caller.
        for subdir in ["parts", "abi"] {
            copy_includes(&dir.join(subdir), &build.join(subdir))?;
        }
        need(&build.join("abi/kapi_abi.gen.h"), "generate the hugepage ABI header before building modules")?;
        makefile.push_str("ccflags-y += -Wno-missing-prototypes -Wno-unused-function\n");
    }
    fs::write(build.join("Makefile"), makefile).map_err(|e| format!("{}: {e}", build.display()))
}

// These DDKs enable module BTF, but a native host may lack Kbuild's final metadata tool.
fn btf_make_args(has_pahole: bool) -> &'static [&'static str] {
    if has_pahole {
        &[]
    } else {
        &["CONFIG_DEBUG_INFO_BTF_MODULES="]
    }
}

/// Compile one external module and publish it at the caller's chosen .ko path only after stripping succeeds.
pub(super) fn build_module(ctx: &Ctx, ddk: &super::Ddk, source: &Path, name: &str, output: &Path) -> Result<()> {
    if !cfg!(any(target_os = "linux", target_os = "android"))
        || !cfg!(any(target_arch = "x86_64", target_arch = "aarch64"))
    {
        return Err("native Gunyah DDK builds require x86_64 or arm64 Linux or Android".into());
    }
    let make = worker_tool("make").ok_or("Gunyah DDK needs make in PATH")?;
    if cfg!(target_arch = "aarch64") {
        for tool in
            ["clang", "ld.lld", "llvm-ar", "llvm-nm", "llvm-objcopy", "llvm-objdump", "llvm-readelf", "llvm-strip"]
        {
            worker_tool(tool).ok_or_else(|| format!("Gunyah DDK on arm64 needs {tool} in PATH"))?;
        }
    }
    let build = scratch(&kbuild_dir(&ctx.work("ddk"))?)?;
    stage_module(source, name, build.path())?;
    let tree = ddk_tree(&ctx.out, ddk.kmi)?;
    let original = env::var_os("PATH").unwrap_or_default();
    let path = env::join_paths(tree.clang_bin.iter().cloned().chain(env::split_paths(&original)))
        .map_err(|e| format!("DDK PATH: {e}"))?;
    let has_pahole = env::split_paths(&path).any(|dir| is_executable(&dir.join("pahole")));
    let label = format!("{name}.ko ({} DDK)", ddk.kmi);
    let log = if name == "gh_hugepage_reserve" {
        ctx.log(&format!("gh-hugepage-reserve-{}", ddk.gki))
    } else {
        ctx.log(name)
    };
    job::step(&label);
    crate::build_ikernel::logged(
        Command::new(make)
            .arg("-C")
            .arg(&tree.kdir)
            .arg(format!("M={}", build.path().display()))
            .args(["ARCH=arm64", "LLVM=1", "LLVM_IAS=1", "modules"])
            .args(btf_make_args(has_pahole))
            .arg(format!("-j{}", ctx.jobs))
            .env("PATH", &path)
            .env("JOBS", ctx.jobs.to_string()),
        &log,
        &label,
        |_| {},
    )?;
    let ko = build.path().join(format!("{name}.ko"));
    need(&ko, "the DDK build")?;
    checked(Command::new("llvm-strip").env("PATH", path).arg("-d").arg(&ko), &format!("llvm-strip {name}"))?;

    let publish = scratch(output.parent().ok_or("module output needs a file name")?)?;
    let tmp = publish.path().join("module.ko");
    copy(&ko, &tmp)?;
    fs::rename(&tmp, output).map_err(|e| format!("{}: {e}", output.display()))
}

#[cfg(test)]
mod tests {
    use super::super::DDKS;
    use super::*;

    #[test]
    fn module_btf_only_needs_overriding_without_pahole() {
        assert!(btf_make_args(true).is_empty());
        assert_eq!(btf_make_args(false), &["CONFIG_DEBUG_INFO_BTF_MODULES="]);
    }

    #[test]
    fn every_kmi_has_an_archive_size_and_digest_for_each_part() {
        for ddk in &DDKS {
            let pin = pins(ddk.kmi).unwrap();
            assert!(pin.clang.starts_with("clang-r"));
            for (oid, size) in
                [(pin.kdir_oid, pin.kdir_size), (pin.src_oid, pin.src_size), (pin.clang_oid, pin.clang_size)]
            {
                assert_eq!(oid.len(), 64, "{}", ddk.kmi);
                assert!(oid.bytes().all(|b| b.is_ascii_hexdigit()));
                assert!(size > 1_000_000);
            }
        }
        assert!(pins("unknown").is_err());
    }

    #[test]
    fn downloads_are_verified_before_publication_and_cache_hits_stay_offline() {
        let dir = scratch(&env::temp_dir()).unwrap();
        let dest = dir.path().join("archive");
        let hash = oneios_common::sha256_hex(b"good");
        fs::write(&dest, b"old!").unwrap();
        let receive =
            |body| save_response(ureq::Response::new(200, "OK", body).unwrap(), &dest, "test", &hash, Some(4));
        assert!(receive("bad!").unwrap_err().contains("SHA-256"));
        assert!(receive("bad").is_err());
        assert!(receive("longer").is_err());
        assert_eq!(fs::read(&dest).unwrap(), b"old!");
        std::thread::scope(|scope| {
            scope.spawn(|| receive("good").unwrap());
            scope.spawn(|| receive("good").unwrap());
        });
        fetch(&hash, Some(4), &dest, "test", || panic!("network on cache hit")).unwrap();
        assert_eq!(fs::read(&dest).unwrap(), b"good");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn failed_requests_do_not_print_credentials() {
        let dir = scratch(&env::temp_dir()).unwrap();
        let url = "http://user:password@example.invalid/archive?signature=secret";
        let err = download(&agent(), url, &[], "", None, &dir.path().join("test"), "archive").unwrap_err();
        assert!(err.contains("archive"));
        assert!(!err.contains("password") && !err.contains("secret") && !err.contains("example.invalid"));
    }

    #[test]
    fn relocate_updates_kbuild_paths_without_following_links() {
        let dir = scratch(&env::temp_dir()).unwrap();
        let root = dir.path();
        let kmi = "android15-6.6";
        let kdir = root.join("kdir").join(kmi);
        let src = root.join("src").join(kmi);
        fs::create_dir_all(kdir.join("include/config")).unwrap();
        fs::create_dir_all(&src).unwrap();
        fs::write(kdir.join("Makefile"), "include /opt/ddk/src/android15-6.6/Makefile\n").unwrap();
        fs::write(kdir.join("include/config/auto.conf.cmd"), "/opt/ddk/kdir/android15-6.6").unwrap();
        symlink("/opt/ddk/src/android15-6.6", kdir.join("source")).unwrap();
        symlink("/opt/ddk/clang/clang-r510928", src.join("compiler")).unwrap();
        symlink("../relative", src.join("relative")).unwrap();
        relocate(root, kmi).unwrap();
        let makefile = fs::read_to_string(kdir.join("Makefile")).unwrap();
        assert_eq!(makefile, format!("include {}/Makefile\n", src.display()));
        assert_eq!(fs::read_to_string(kdir.join("include/config/auto.conf.cmd")).unwrap(), kdir.to_str().unwrap());
        assert_eq!(fs::read_link(kdir.join("source")).unwrap(), src);
        assert_eq!(fs::read_link(src.join("compiler")).unwrap(), root.join("clang/clang-r510928"));
        assert_eq!(fs::read_link(src.join("relative")).unwrap(), Path::new("../relative"));
    }

    #[test]
    fn kbuild_rejects_whitespace_even_via_a_symlink() {
        let dir = scratch(&env::temp_dir()).unwrap();
        let alias = dir.path().join("alias");
        fs::create_dir(dir.path().join("with spaces")).unwrap();
        symlink("with spaces", &alias).unwrap();
        assert!(kbuild_dir(&alias).unwrap_err().contains("ONEIOS_GUNYAH_OUT"));
    }

    #[test]
    fn stage_host_headers_and_hugepage_unity_sources() {
        let dir = scratch(&env::temp_dir()).unwrap();
        let src = dir.path().join("module.c");
        fs::write(&src, "/* source */").unwrap();
        fs::write(dir.path().join("share.h"), "/* header */").unwrap();
        let host = scratch(dir.path()).unwrap();
        stage_module(&src, "host-gki-6.6", host.path()).unwrap();
        assert!(host.path().join("host-gki-6.6.c").is_file());
        assert!(host.path().join("share.h").is_file());
        assert_eq!(fs::read_to_string(host.path().join("Makefile")).unwrap(), "obj-m += host-gki-6.6.o\n");
        assert!(stage_module(&src, "../bad", host.path()).is_err());
        fs::create_dir(dir.path().join("parts")).unwrap();
        fs::create_dir(dir.path().join("abi")).unwrap();
        fs::write(dir.path().join("parts/pool.c.inc"), "/* part */").unwrap();
        fs::write(dir.path().join("abi/kapi_abi.gen.h"), "/* ABI */").unwrap();
        let huge = scratch(dir.path()).unwrap();
        stage_module(&src, "gh_hugepage_reserve", huge.path()).unwrap();
        assert!(huge.path().join("parts/pool.c.inc").is_file());
        assert!(huge.path().join("abi/kapi_abi.gen.h").is_file());
        assert!(fs::read_to_string(huge.path().join("Makefile")).unwrap().contains("-Wno-unused-function"));
    }
}
