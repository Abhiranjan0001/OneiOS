// SPDX-License-Identifier: Apache-2.0
//! `build gunyah host-mods` and `hugepage`: the S25's GKI 6.6 kernel modules.
//!
//! Ported from Cris's build-host-mods.sh and build-gh-hugepage.sh (crisazas/OneOS 732c97e, Apache-2.0). The modules
//! build in the pinned Android DDK container (docker), the only build of the GKI 6.6 headers and clang. Outputs:
//!   out/gunyah/host/mods/{gunyah-host-share,gh-unmovable,udmabuf}-gki-6.6.ko   (the session script insmods them)
//!   out/gunyah/host/ksu/gh-hugepage-reserve/   the KernelSU module of the guest's 2 MiB page pool
//!     (`oneios_gunyah.sh --install-ksu-module` installs it to /data/adb/modules/gh-hugepage-reserve)

use super::{checked, copy, need, patch_files, pin, sha256_file, Ctx, Result, DDK_IMAGE, DDK_KMI};
use oneios_common::job;
use std::fs;
use std::path::Path;
use std::process::Command;

/// One host module: its folder in gunyah_host_mod, its source and the module name the session script loads.
pub(crate) const HOST_MODULES: [(&str, &str, &str); 3] = [
    ("gunyah_host_share/GKI6.6", "gunyah_share_mod.c", "gunyah-host-share-gki-6.6"),
    ("gh_unmovable/GKI6.6", "gh_unmovable.c", "gh-unmovable-gki-6.6"),
    ("udmabuf", "udmabuf.c", "udmabuf-gki-6.6"),
];

/// Runs in the DDK container: one out-of-tree module from /src into /out (Cris's build_mod).
const DDK_MODULE: &str = r#"set -e
K=/opt/ddk/kdir/$(ls /opt/ddk/kdir)
PATH=$(ls -d /opt/ddk/clang/clang-*)/bin:$PATH
export PATH
B=/tmp/build; mkdir -p "$B"
cp "/src/${SRCFILE}" "$B/${MOD}.c"
cp /src/*.h "$B/" 2>/dev/null || true
printf "obj-m += %s.o\n" "$MOD" > "$B/Makefile"
make -C "$K" -j"$JOBS" M="$B" ARCH=arm64 LLVM=1 LLVM_IAS=1 modules
llvm-strip -d "$B/${MOD}.ko"
cp "$B/${MOD}.ko" "/out/${MOD}.ko""#;

/// Runs in Debian arm64: the static kapi_check of gh-hugepage-reserve (Cris's build-gh-hugepage.sh).
const KAPI_CHECK: &str = r#"set -e
apt-get update -qq >/dev/null
apt-get install -y -qq --no-install-recommends gcc libbpf-dev libelf-dev zlib1g-dev libzstd-dev >/dev/null
gcc -O2 -Wall -I/src/abi /src/abi/kapi_check.c -lbpf -lelf -lz -lzstd -static -o /out/kapi_check
strip /out/kapi_check"#;

/// Cris's settings for the S25: 768 MiB kept for Android, One UI's CMA capped at 2 GiB.
const HUGEPAGE_SETTINGS: &str = "system_reserve_mb=768\npool_want_with_cma=2048\ncma_reservoir_floor_mb=1536\n";

pub(super) fn docker() -> Command {
    Command::new(std::env::var_os("DOCKER").unwrap_or_else(|| "docker".into()))
}

fn volume(from: &Path, to: &str, read_only: bool) -> String {
    format!("{}:{to}{}", from.display(), if read_only { ":ro" } else { "" })
}

pub(crate) fn host_mods(ctx: &Ctx) -> Result<()> {
    let src = ctx.out.join("src/gunyah_host_mod");
    super::fetch(&pin("gunyah_host_mod"), &src, &ctx.log("fetch-gunyah_host_mod"))?;
    super::git(&src, &["checkout", "-q", "--", "."])?;
    for file in patch_files(&ctx.root, &["host-mods"])? {
        let path = file.to_string_lossy().into_owned();
        super::git(&src, &["apply", &path])?;
    }
    let out = ctx.host().join("mods");
    fs::create_dir_all(&out).map_err(|e| format!("{}: {e}", out.display()))?;
    for (dir, source, module) in HOST_MODULES {
        job::step(&format!("{module}.ko ({DDK_KMI} DDK)"));
        crate::build_ikernel::logged(
            docker()
                .args(["run", "--rm", "--cpus"])
                .arg(ctx.jobs.to_string())
                .args(["-e", &format!("JOBS={}", ctx.jobs), "-v"])
                .arg(volume(&src.join(dir), "/src", true))
                .arg("-v")
                .arg(volume(&out, "/out", false))
                .args(["-e", &format!("MOD={module}"), "-e", &format!("SRCFILE={source}"), DDK_IMAGE])
                .args(["bash", "-lc", DDK_MODULE]),
            &ctx.log(module),
            &format!("{module}.ko"),
            |_| {},
        )?;
        need(&out.join(format!("{module}.ko")), "the DDK build")?;
    }
    let mut sums = String::new();
    for (_, _, module) in HOST_MODULES {
        let name = format!("{module}.ko");
        sums.push_str(&format!("{}  {name}\n", sha256_file(&out.join(&name))?));
    }
    fs::write(out.join("SHA256SUMS"), sums).map_err(|e| format!("{}: {e}", out.display()))?;
    println!("host-mods: {}", out.display());
    Ok(())
}

/// Copies every file of FROM into TO (the module's package/module folder), folders included.
fn copy_tree(from: &Path, to: &Path) -> Result<()> {
    for entry in fs::read_dir(from).map_err(|e| format!("{}: {e}", from.display()))?.flatten() {
        let (path, target) = (entry.path(), to.join(entry.file_name()));
        if path.is_dir() {
            fs::create_dir_all(&target).map_err(|e| format!("{}: {e}", target.display()))?;
            copy_tree(&path, &target)?;
        } else {
            copy(&path, &target)?;
        }
    }
    Ok(())
}

pub(crate) fn hugepage(ctx: &Ctx) -> Result<()> {
    let src = ctx.out.join("src/gh-hugepage-reserve");
    super::fetch(&pin("gh-hugepage-reserve"), &src, &ctx.log("fetch-gh-hugepage-reserve"))?;
    let abi = src.join("abi");
    if abi.join("gen_kapi.awk").is_file() && abi.join("kapi_abi.tsv").is_file() {
        let header = fs::File::create(abi.join("kapi_abi.gen.h")).map_err(|e| format!("{}: {e}", abi.display()))?;
        checked(
            Command::new("awk").arg("-f").arg(abi.join("gen_kapi.awk")).arg(abi.join("kapi_abi.tsv")).stdout(header),
            "gen_kapi.awk",
        )?;
    }
    let work = ctx.work("gh-hugepage-reserve");
    let ko_dir = work.join("ko");
    fs::create_dir_all(&ko_dir).map_err(|e| format!("{}: {e}", ko_dir.display()))?;
    job::step(&format!("gh_hugepage_reserve.ko ({DDK_KMI} DDK)"));
    crate::build_ikernel::logged(
        docker()
            .args(["run", "--rm", "--cpus"])
            .arg(ctx.jobs.to_string())
            .arg("-v")
            .arg(volume(&src, "/src", true))
            .arg("-v")
            .arg(volume(&ko_dir, "/out_gh_hugepage_reserve", false))
            .args([DDK_IMAGE, "sh", "/src/docker_exec.sh", "gh_hugepage_reserve.c:gh_hugepage_reserve"]),
        &ctx.log("gh-hugepage-reserve"),
        "gh_hugepage_reserve.ko",
        |_| {},
    )?;
    let ko = ko_dir.join(format!("{DDK_KMI}.ko"));
    need(&ko, "the DDK build")?;
    if abi.join("kapi_check.c").is_file() {
        job::step("kapi_check (Debian arm64)");
        crate::build_ikernel::logged(
            docker()
                .args(["run", "--rm", "--platform", "linux/arm64", "-v"])
                .arg(volume(&src, "/src", true))
                .arg("-v")
                .arg(volume(&work, "/out", false))
                .args(["debian:bookworm", "bash", "-c", KAPI_CHECK]),
            &ctx.log("kapi_check"),
            "kapi_check",
            |_| {},
        )?;
    }
    let module = ctx.host().join("ksu/gh-hugepage-reserve");
    let _ = fs::remove_dir_all(&module);
    fs::create_dir_all(&module).map_err(|e| format!("{}: {e}", module.display()))?;
    copy_tree(&src.join("package/module"), &module)?;
    copy(&src.join("package/module.prop"), &module.join("module.prop"))?;
    copy(&ko, &module.join("gh_hugepage_reserve.ko"))?;
    if work.join("kapi_check").is_file() {
        copy(&work.join("kapi_check"), &module.join("kapi_check"))?;
    }
    fs::write(module.join("settings.prop"), HUGEPAGE_SETTINGS).map_err(|e| format!("{}: {e}", module.display()))?;
    println!("hugepage: {}", module.display());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_session_script_loads_these_modules() {
        let script = include_str!("../../../../../../runtime/scripts/oneios_gunyah.sh");
        for (_, _, module) in HOST_MODULES {
            assert!(script.contains(&format!("mods/{module}.ko")), "{module}");
        }
        for name in crate::build_package::GUNYAH_HOST_FILES.iter().filter(|n| n.starts_with("mods/")) {
            assert!(HOST_MODULES.iter().any(|(_, _, m)| *name == format!("mods/{m}.ko")), "{name}");
        }
    }
}
