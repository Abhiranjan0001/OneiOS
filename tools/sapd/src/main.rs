//! sapd: the App Store's action signature, made on the phone.
//!
//! The phone binary: listens on `127.0.0.1:8099` and signs the AMS Mescal
//! requests the store daemons send, so the storefront/catalog/Today/Weather
//! chain can carry a real `X-Apple-ActionSignature` (docs/sapd.md).
//!
//! Subcommands:
//!   sapd serve                        the HTTP service (default)
//!   sapd assets fetch [--flavor F] DIR
//!       --flavor macos (default): download + verify the four pinned x86-64
//!           CoreFP/CommerceKit files into DIR/Library/Caches/ipatool/sap AND
//!           the AOSKit x86-64 NAC slice into DIR/fp-engines (the build-time
//!           fetch; also the phone's fallback when its cache is missing).
//!       --flavor android: verify the staged arm64-v8a Apple Music SAP engines
//!           (libCoreFP.so + libstoreapi.so) already placed in DIR/fp-engines by
//!           `oneios-tool build guest sapd --flavor android` (which downloads
//!           and extracts them; sapd does not download the APK).
//!       With no --flavor, only the four CoreFP files are fetched (the original
//!           default behaviour, unchanged).
//!   sapd nac-image status [--state-dir DIR]
//!       Report whether the no-Mac arm64 AppleAccount (macOS 27.0.1 26A434) is
//!       available: a verified cache in the state dir, or a verified staged copy
//!       in an fp-engines directory. Prints the pins (SHA-256, size, IPSW).
//!   sapd nac-image fetch [--state-dir DIR]
//!       Make the arm64 AppleAccount available (cache -> staged -> live IPSW
//!       extract) and verify it. The live IPSW extract back-half is not yet
//!       ported into sapd (ipsw.rs); until then this stages/verifies an existing
//!       copy and reports exactly what is missing.
//!   sapd --help
//!
//! Build: oneios-tool build guest sapd (host and aarch64-apple-ios). No Python,
//! no Apple code in the tree: the Apple files and Unicorn live in git-ignored out/.

use std::path::{Path, PathBuf};

use sapd::service::Service;
use sapd::signer::Config;

const USAGE: &str = "usage: sapd [serve] | sapd assets fetch [--flavor macos|android] DIR | \
                     sapd nac-image status|fetch [--state-dir DIR] | sapd --help";

/// The sapd-home override the reference uses on the phone: `$SAPD_HOME`, or the
/// binary's sibling `sapd-home` when it holds the asset cache. On the phone the
/// boot job forces HOME=/var/mobile, so sapd sets its own HOME to find the
/// shipped cache (read-only). On the host the same override lets a build fetch
/// into the build directory.
fn home_override() -> Option<PathBuf> {
    if let Some(h) = std::env::var_os("SAPD_HOME") {
        if !h.is_empty() {
            return Some(PathBuf::from(h));
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        let home = exe.parent()?.join("sapd-home");
        if home.join("Library/Caches/ipatool/sap").is_dir() {
            return Some(home);
        }
    }
    None
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        None | Some("serve") => serve(),
        Some("assets") if args.get(1).map(String::as_str) == Some("fetch") => {
            assets_fetch_cmd(&args[2..]);
        }
        Some("nac-image") => {
            nac_image_cmd(&args[1..]);
        }
        Some("--help" | "-h") => {
            println!("{USAGE}");
        }
        Some(other) => {
            eprintln!("sapd: unknown command {other}\n{USAGE}");
            std::process::exit(2);
        }
    }
}

fn serve() {
    let home = home_override();
    let service = Service::new(Config::oneios(), home);
    if let Err(e) = service.serve() {
        eprintln!("sapd: {e:#}");
        std::process::exit(1);
    }
}

fn assets_fetch_cmd(args: &[String]) {
    let mut flavor: Option<sapd::engines::Flavor> = None;
    let mut dir: Option<&str> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--flavor" => {
                let Some(value) = args.get(i + 1) else {
                    eprintln!("{USAGE}");
                    std::process::exit(2);
                };
                match sapd::engines::Flavor::parse(value) {
                    Ok(f) => flavor = Some(f),
                    Err(e) => {
                        eprintln!("sapd: {e:#}\n{USAGE}");
                        std::process::exit(2);
                    }
                }
                i += 2;
            }
            other if other.starts_with("--") => {
                eprintln!("sapd: unknown option {other}\n{USAGE}");
                std::process::exit(2);
            }
            other => {
                dir = Some(other);
                i += 1;
            }
        }
    }
    let Some(dir) = dir else {
        eprintln!("{USAGE}");
        std::process::exit(2);
    };
    let dir = Path::new(dir);

    let result = match flavor {
        // No --flavor: the original behaviour (the four CoreFP files only).
        None => fetch_corefp(dir),
        Some(sapd::engines::Flavor::Macos) => fetch_corefp(dir).and_then(|_| fetch_aoskit(dir)),
        Some(sapd::engines::Flavor::Android) => verify_android(dir),
    };
    if let Err(e) = result {
        eprintln!("sapd: fetch failed: {e:#}");
        std::process::exit(1);
    }
}

fn fetch_corefp(dir: &Path) -> sapd::Result<()> {
    eprintln!("sapd: verifying Apple SAP assets in {}", dir.display());
    // Reuse a complete, digest-verified cache. `load` downloads only when the
    // cache is absent or invalid, and writes a newly downloaded bundle back.
    sapd::assets::load(Some(dir))?;
    let cache = sapd::assets::cache_directory(Some(dir));
    eprintln!("sapd: four Apple SAP (CoreFP) assets verified and cached in {}", cache.display());
    Ok(())
}

fn fetch_aoskit(dir: &Path) -> sapd::Result<()> {
    eprintln!("sapd: fetching + verifying the AOSKit x86-64 NAC slice");
    let staged = sapd::engines::fetch_aoskit(Some(dir))?;
    eprintln!("sapd: AOSKit NAC slice verified and staged at {}", staged.display());
    Ok(())
}

fn verify_android(dir: &Path) -> sapd::Result<()> {
    eprintln!("sapd: verifying staged Android (arm64-v8a) SAP engines under {}", dir.display());
    let found = sapd::engines::verify_android_engines(Some(dir))?;
    eprintln!("sapd: Android SAP engines verified (ELF64 AArch64 + SAP exports) in {}", found.display());
    Ok(())
}

/// `sapd nac-image status|fetch [--state-dir DIR]`: the no-Mac arm64 AppleAccount source.
fn nac_image_cmd(args: &[String]) {
    use sapd::ipsw;
    let mut sub: Option<&str> = None;
    let mut state_dir: Option<PathBuf> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--state-dir" => {
                let Some(value) = args.get(i + 1) else {
                    eprintln!("{USAGE}");
                    std::process::exit(2);
                };
                state_dir = Some(PathBuf::from(value));
                i += 2;
            }
            other if other.starts_with("--") => {
                eprintln!("sapd: unknown option {other}\n{USAGE}");
                std::process::exit(2);
            }
            other if sub.is_none() => {
                sub = Some(other);
                i += 1;
            }
            other => {
                eprintln!("sapd: unexpected argument {other}\n{USAGE}");
                std::process::exit(2);
            }
        }
    }
    // Default state dir: the on-device Anisette provider's dir (where the NAC identity lives too).
    let state_dir = state_dir.unwrap_or_else(|| PathBuf::from(sapd::nac::ADI_STATE_DIR));
    eprintln!(
        "sapd nac-image: AppleAccount {} ({} B) sha256={}",
        ipsw::APPLE_ACCOUNT_BUILD,
        ipsw::APPLE_ACCOUNT_SIZE,
        ipsw::APPLE_ACCOUNT_SHA256
    );
    eprintln!("sapd nac-image: pinned IPSW {}", ipsw::IPSW_URL);
    let home = home_override();
    match sub {
        Some("status") => match ipsw::load_cached(&state_dir) {
            Ok(Some(_)) => {
                eprintln!("sapd nac-image: verified cache present at {}", ipsw::cache_path(&state_dir).display())
            }
            Ok(None) => {
                if sapd::ipsw::load_staged(home.as_deref()).is_some() {
                    eprintln!("sapd nac-image: verified staged copy present in an fp-engines dir (not yet cached)");
                } else {
                    eprintln!("sapd nac-image: NOT available (no verified cache or staged copy)");
                    std::process::exit(1);
                }
            }
            Err(e) => {
                eprintln!("sapd nac-image: cache invalid: {e:#}");
                std::process::exit(1);
            }
        },
        Some("fetch") => match ipsw::ensure_appleaccount(&state_dir, home.as_deref()) {
            Ok(_) => eprintln!(
                "sapd nac-image: arm64 AppleAccount available and verified at {}",
                ipsw::cache_path(&state_dir).display()
            ),
            Err(e) => {
                eprintln!("sapd nac-image: not available: {e:#}");
                std::process::exit(1);
            }
        },
        _ => {
            eprintln!("{USAGE}");
            std::process::exit(2);
        }
    }
}
