//! SSH access to the running guest through a temporary ADB forward.

use crate::adb::Adb;
use anyhow::{bail, Context, Result};
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::IsTerminal;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicI32, Ordering};

const GUEST_SSH_PORT: u16 = 2222;
const ONEINSTALLER: &str = "/var/jb/bin/oneinstaller";

#[derive(clap::Subcommand)]
pub enum CommandArgs {
    /// Upload and install a local IPA using OneInstaller
    Install {
        /// Local IPA archive
        ipa: PathBuf,
        /// Replace a conflicting installation
        #[arg(long)]
        force: bool,
        /// Use installd instead of OneInstaller's default custom method
        #[arg(long)]
        installd: bool,
    },
    /// Uninstall a OneInstaller-managed app by bundle identifier
    #[command(alias = "remove")]
    Uninstall {
        /// App bundle identifier
        bundle_id: String,
        /// Use installd instead of the default custom method
        #[arg(long)]
        installd: bool,
    },
}

pub enum Request {
    Oneinstaller(CommandArgs),
    Shell(Vec<String>),
}

struct Forward<'a> {
    adb: &'a Adb,
    port: u16,
}

impl<'a> Forward<'a> {
    fn open(adb: &'a Adb) -> Result<Self> {
        // ADB asks the OS for an unused ephemeral port and returns its number.
        // --no-rebind also prevents replacing an existing forward.
        let out = adb
            .adb()
            .args(["forward", "--no-rebind", "tcp:0", &format!("tcp:{GUEST_SSH_PORT}")])
            .output()
            .context("creating the ADB SSH forward")?;
        if !out.status.success() {
            bail!("ADB SSH forward failed: {}", String::from_utf8_lossy(&out.stderr).trim());
        }
        let port = String::from_utf8_lossy(&out.stdout)
            .trim()
            .parse::<u16>()
            .ok()
            .filter(|p| *p != 0)
            .context("ADB did not return the allocated SSH port")?;
        Ok(Self { adb, port })
    }
}

impl Drop for Forward<'_> {
    fn drop(&mut self) {
        let removed = self.adb.adb().args(["forward", "--remove", &format!("tcp:{}", self.port)]).output();
        if !matches!(removed, Ok(ref out) if out.status.success()) {
            eprintln!(
                "Could not remove ADB forward tcp:{}; remove it with adb -s {} forward --remove tcp:{}",
                self.port, self.adb.serial, self.port
            );
        }
    }
}

// Forward termination signals to SSH, then let the forward's guard clean up.
static SSH_PID: AtomicI32 = AtomicI32::new(0);
static SIGNAL: AtomicI32 = AtomicI32::new(0);

extern "C" fn interrupt(signal: libc::c_int) {
    SIGNAL.store(signal, Ordering::SeqCst);
    let pid = SSH_PID.load(Ordering::SeqCst);
    if pid > 0 {
        // kill is async-signal-safe.
        unsafe { libc::kill(pid, libc::SIGTERM) };
    }
}

struct Signals {
    int: libc::sighandler_t,
    term: libc::sighandler_t,
}

impl Signals {
    fn install() -> Self {
        SIGNAL.store(0, Ordering::SeqCst);
        // Restore the previous handlers when the SSH session is finished.
        unsafe {
            Self {
                int: libc::signal(libc::SIGINT, interrupt as *const () as libc::sighandler_t),
                term: libc::signal(libc::SIGTERM, interrupt as *const () as libc::sighandler_t),
            }
        }
    }
}

impl Drop for Signals {
    fn drop(&mut self) {
        unsafe {
            libc::signal(libc::SIGINT, self.int);
            libc::signal(libc::SIGTERM, self.term);
        }
    }
}

fn host_key_alias(serial: &str) -> Result<String> {
    if let Some(alias) = std::env::var("ONEIOS_SSH_HOST_KEY_ALIAS").ok().filter(|s| !s.is_empty()) {
        if !alias.bytes().all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c)) {
            bail!("ONEIOS_SSH_HOST_KEY_ALIAS must contain only ASCII letters, digits, dots, underscores or hyphens");
        }
        return Ok(alias);
    }
    let hash = format!("{:x}", Sha256::digest(serial.as_bytes()));
    Ok(format!("oneios-{}", &hash[..16]))
}

fn quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

fn valid_bundle_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 255
        && !id.starts_with('-')
        && id.bytes().all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
}

fn installer_check() -> String {
    format!("if [ ! -x {ONEINSTALLER} ]; then echo 'OneInstaller is required: {ONEINSTALLER} is missing' >&2; exit 42; fi; ")
}

fn install_script(force: bool, installd: bool, size: u64) -> String {
    let flags = format!("{}{}", if force { " --force" } else { "" }, if installd { " --installd" } else { "" });
    format!(
        "set -eu; {}d=$(mktemp -d /tmp/oneinstaller.XXXXXXXXXX); \
         trap 'rm -rf \"$d\"' 0; trap 'exit 130' HUP INT TERM; \
         cat > \"$d/app.ipa\"; [ \"$(wc -c < \"$d/app.ipa\")\" -eq {size} ] || {{ echo 'Incomplete IPA upload' >&2; exit 1; }}; \
         {ONEINSTALLER} install{flags} \"$d/app.ipa\"",
        installer_check()
    )
}

fn ssh_script(script: &str) -> String {
    format!("sh -c {}", quote(script))
}

pub fn run(serial: Option<&str>, request: Request) -> Result<i32> {
    // Validate local inputs before opening a forward or contacting the guest.
    let installer = matches!(&request, Request::Oneinstaller(_));
    let shell = matches!(&request, Request::Shell(_));
    let mut upload = None;
    let remote = match request {
        Request::Oneinstaller(CommandArgs::Install { ipa, force, installd }) => {
            if !ipa.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("ipa")) || !ipa.is_file() {
                bail!("expected a local .ipa file: {}", ipa.display());
            }
            let file = File::open(&ipa).with_context(|| format!("opening {}", ipa.display()))?;
            let size = file.metadata().context("reading IPA size")?.len();
            upload = Some(file);
            Some(ssh_script(&install_script(force, installd, size)))
        }
        Request::Oneinstaller(CommandArgs::Uninstall { bundle_id, installd }) => {
            if !valid_bundle_id(&bundle_id) {
                bail!("invalid bundle identifier: {bundle_id}");
            }
            let flag = if installd { " --installd" } else { "" };
            Some(ssh_script(&format!(
                "set -eu; {}exec {ONEINSTALLER} uninstall{flag} {}",
                installer_check(),
                quote(&bundle_id)
            )))
        }
        Request::Shell(args) if args.is_empty() => None,
        Request::Shell(args) => Some(args.iter().map(|arg| quote(arg)).collect::<Vec<_>>().join(" ")),
    };
    let adb = Adb::connect(serial)?;
    let alias = host_key_alias(&adb.serial)?;
    let _signals = Signals::install();
    let forward = Forward::open(&adb)?;
    if SIGNAL.load(Ordering::SeqCst) != 0 {
        return Ok(128 + SIGNAL.load(Ordering::SeqCst));
    }
    let ssh = std::env::var_os("SSH").filter(|s| !s.is_empty()).unwrap_or_else(|| "ssh".into());
    let mut cmd = Command::new(ssh);
    cmd.args(["-p", &forward.port.to_string(), "-o", &format!("HostKeyAlias={alias}"), "-o", "ConnectTimeout=10"]);
    if shell {
        // Trust the first key for this stable alias without prompting. A changed
        // key still fails verification.
        cmd.args(["-o", "StrictHostKeyChecking=accept-new"]);
    }
    // An interactive terminal needs a PTY. Piped input and IPA bytes must remain unmodified.
    if remote.is_none() && std::io::stdin().is_terminal() {
        cmd.arg("-tt");
    } else {
        cmd.arg("-T");
    }
    cmd.arg("root@127.0.0.1");
    if let Some(remote) = remote {
        cmd.arg(remote);
    }
    if let Some(file) = upload {
        cmd.stdin(Stdio::from(file));
    } else if installer {
        cmd.stdin(Stdio::null());
    }
    let mut child = cmd.spawn().context("starting SSH (install OpenSSH or set SSH to its executable)")?;
    SSH_PID.store(child.id() as i32, Ordering::SeqCst);
    if SIGNAL.load(Ordering::SeqCst) != 0 {
        unsafe { libc::kill(child.id() as i32, libc::SIGTERM) };
    }
    let status = child.wait().context("waiting for SSH");
    SSH_PID.store(0, Ordering::SeqCst);
    let status = status?;
    let signal = SIGNAL.load(Ordering::SeqCst);
    Ok(if signal != 0 { 128 + signal } else { status.code().unwrap_or(1) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shell_quoting_and_identifiers() {
        assert_eq!(quote("a'b"), "'a'\\''b'");
        assert!(valid_bundle_id("org.example.App-1"));
        for id in ["", "-x", "a;id", "a b", "a'b"] {
            assert!(!valid_bundle_id(id));
        }
    }

    #[test]
    fn install_uses_oneinstaller_and_cleans_up() {
        let script = install_script(true, true, 123);
        assert!(script.contains("/var/jb/bin/oneinstaller install --force --installd"));
        assert!(script.contains("trap 'rm -rf"));
        assert!(script.contains("cat >"));
        assert!(script.contains("-eq 123"));
        assert!(!install_script(false, false, 0).contains(" --installd"));
    }
}
