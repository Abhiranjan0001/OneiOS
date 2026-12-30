//! A single Settings sign-in attempt on the tested native S24 Ultra layout.

use super::{save, snap, Host};
use crate::{
    adb::{Adb, STAGE},
    pulllog, session,
    session::{Gesture, Step},
    typing,
};
use anyhow::{ensure, Context, Result};
use std::fs::{self, DirBuilder, File};
use std::io::Read;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::time::SystemTime;
use zeroize::Zeroizing;

#[derive(clap::Subcommand)]
pub enum Command {
    /// Submit one deliberately incorrect password for your test account (S24 Ultra).
    Run {
        /// New private directory for the attempt's timestamps and logs.
        out: PathBuf,
    },
    /// Collect just this attempt's Apple Account logs after Settings reports the result.
    Collect {
        /// Directory from the `run` command.
        out: PathBuf,
        /// Read the final traces after returning from this same session.
        #[arg(long)]
        stopped: bool,
    },
}

pub(super) fn execute(serial: Option<&str>, command: Command) -> Result<()> {
    let adb = Adb::connect(serial)?;
    match command {
        Command::Run { out } => run(&adb, &out),
        Command::Collect { out, stopped } => collect(&adb, &out, stopped),
    }
}

fn session_key(adb: &Adb) -> Result<String> {
    adb.need_root()?;
    let path = format!("{STAGE}/session/xnuhost.pid");
    let marker = adb.root_ok(&format!("stat -c %Y {path} && cat {path}\n"), "identifying the test boot")?;
    let fields: Vec<_> = marker.split_whitespace().collect();
    let [started, pid] = fields[..] else { anyhow::bail!("invalid phone session marker") };
    ensure!(started.parse::<u64>()? > 0 && pid.parse::<u32>()? > 0, "invalid phone session marker");
    Ok(format!("{started} {pid}"))
}

fn run(adb: &Adb, out: &Path) -> Result<()> {
    ensure!(!out.try_exists()?, "choose a new Apple Account test output directory");
    let model = adb.shell("getprop ro.product.model")?;
    ensure!(
        model.ok() && Host::of(model.out.trim()) == Some(Host::S24Ultra),
        "this Settings sequence is calibrated for the S24 Ultra"
    );
    let key = session_key(adb)?;
    typing::run(Some(&adb.serial), true, false, false)?;
    println!("In Settings > Apple Account > Sign in Manually, focus the empty email field on the phone.");
    let email = typing::test_account_email()?;
    let mut password = Zeroizing::new(vec![0; 20]);
    File::open("/dev/urandom")?.read_exact(&mut password)?;
    for byte in password.iter_mut() {
        *byte = b'a' + *byte % 26;
    }

    DirBuilder::new().mode(0o700).create(out).with_context(|| format!("creating {}", out.display()))?;
    let clock = adb.shell("date -u +%Y-%m-%dT%H:%M:%SZ")?;
    ensure!(clock.ok() && !clock.out.trim().is_empty(), "could not read the phone's UTC clock");
    ensure!(session_key(adb)? == key, "the iKernel session changed before the test");
    save(out, "attempt.txt", &format!("{key}\n{}\n", clock.out.trim()))?;
    typing::submit_text(&adb.serial, email)?;
    session::inject_seq(adb, &[Step::Wait(1500), Step::Gesture(Gesture::Tap { x: 46.0, y: 45.0 }), Step::Wait(250)])?;
    ensure!(session_key(adb)? == key, "the iKernel session changed during the test");
    typing::submit_text(&adb.serial, password)?;
    println!(
        "Submitted one test attempt. After Settings responds, collect with `phone benchmark apple-account collect {}`.",
        out.display()
    );
    Ok(())
}

fn collect(adb: &Adb, out: &Path, stopped: bool) -> Result<()> {
    let marker = fs::read_to_string(out.join("attempt.txt")).context("reading this test's attempt marker")?;
    let (key, since) = marker.split_once('\n').context("invalid Apple Account test marker")?;
    ensure!(session_key(adb)? == key, "this test belongs to a different iKernel session");
    let stamp = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH)?.as_nanos();
    let capture = out.join(format!("capture-{stamp}"));
    pulllog::pull_apple_account(
        adb,
        capture.to_str().context("non-UTF8 test path")?,
        Some(since.trim()),
        stopped,
        false,
        None,
    )?;
    save(&capture, "xnuhost.log", &snap(adb)?)?;
    println!("Test logs saved in {}.", capture.display());
    Ok(())
}
