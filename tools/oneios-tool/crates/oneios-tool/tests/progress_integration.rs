//! End-to-end integration tests for `akcode-progress` wiring in `oneios-tool`:
//! - AK Code loopback HTTP POST emission + clean agent milestone lines on stderr + clean stdout
//! - Suppression under `--progress json`, `--progress off`, `--quiet`, `--json`, and `AKCODE_PROGRESS=0`

use std::io::Read;
use std::net::TcpListener;
use std::path::PathBuf;
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::thread;

fn tool() -> String {
    env!("CARGO_BIN_EXE_oneios-tool").to_owned()
}

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("oneios-progress-it-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

struct LoopbackSink {
    url: String,
    requests: Arc<Mutex<Vec<String>>>,
    stop: Arc<std::sync::atomic::AtomicBool>,
    addr: std::net::SocketAddr,
    handle: Option<thread::JoinHandle<()>>,
}

impl LoopbackSink {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let reqs_bg = requests.clone();
        let stop_bg = stop.clone();
        let handle = thread::spawn(move || {
            for stream in listener.incoming() {
                if stop_bg.load(std::sync::atomic::Ordering::SeqCst) {
                    break;
                }
                let Ok(mut stream) = stream else { break };
                let _ = stream.set_read_timeout(Some(std::time::Duration::from_millis(500)));
                let mut body = String::new();
                let _ = stream.read_to_string(&mut body);
                if !body.is_empty() {
                    reqs_bg.lock().unwrap().push(body);
                }
            }
        });
        Self {
            url: format!("http://127.0.0.1:{}/api/progress", addr.port()),
            requests,
            stop,
            addr,
            handle: Some(handle),
        }
    }

    fn take_requests(mut self) -> Vec<String> {
        self.stop.store(true, std::sync::atomic::Ordering::SeqCst);
        let _ = std::net::TcpStream::connect(self.addr);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
        self.requests.lock().unwrap().clone()
    }
}

#[test]
fn emits_akcode_http_and_agent_milestones_without_polluting_stdout() {
    let out_dir = temp_dir("akcode-http");
    let sink = LoopbackSink::start();

    let output = Command::new(tool())
        .current_dir(repo_root())
        .env("AKCODE_PROGRESS_URL", &sink.url)
        .env("AKCODE_PROGRESS_TOKEN", "test-secret-token")
        .env("T3CODE_THREAD_ID", "thread-42")
        .env_remove("AKCODE_PROGRESS")
        .args(["build", "gsi", "assets", "--out"])
        .arg(&out_dir)
        .output()
        .unwrap();

    let requests = sink.take_requests();
    let _ = std::fs::remove_dir_all(&out_dir);

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "stderr: {stderr}");
    assert!(stdout.contains("wrote Treble init assets"), "stdout: {stdout}");
    assert!(!stdout.contains("[oneios progress]"), "stdout must stay clean: {stdout}");
    assert!(!stdout.contains("\x1b]9;4;"), "stdout must not contain OSC: {stdout}");

    assert!(stderr.contains("[oneios progress]"), "stderr must emit agent milestones: {stderr}");
    assert!(stderr.contains("| done"), "stderr must emit done milestone: {stderr}");
    assert!(!stderr.contains("\x1b]9;4;"), "piped stderr must not emit raw OSC 9;4: {stderr}");

    assert!(!requests.is_empty(), "expected AK Code loopback HTTP progress POSTs");
    assert!(
        requests.iter().any(|r| {
            r.contains("Authorization: Bearer test-secret-token")
                && r.contains("\"state\":\"completed\"")
                && r.contains("\"lanes\":[")
                && r.contains("\"pid\":")
                && r.contains("\"groupId\":\"oneios-tool\"")
                && r.contains("\"threadId\":\"thread-42\"")
        }),
        "expected AK Code v2 payload with bearer token, lanes, pid, groupId, threadId, and completed state, got: {requests:?}"
    );
}

struct SuppressCase<'a> {
    label: &'a str,
    args: &'a [&'a str],
    extra_env: &'a [(&'a str, &'a str)],
}

#[test]
fn suppresses_akcode_and_agent_milestones_for_json_off_quiet_and_env() {
    let out_dir = temp_dir("suppressed");
    let cases = [
        SuppressCase {
            label: "progress-json",
            args: &["build", "--progress", "json", "gsi", "assets", "--out"],
            extra_env: &[],
        },
        SuppressCase {
            label: "progress-off",
            args: &["build", "--progress", "off", "gsi", "assets", "--out"],
            extra_env: &[],
        },
        SuppressCase { label: "quiet", args: &["--quiet", "build", "gsi", "assets", "--out"], extra_env: &[] },
        SuppressCase {
            label: "env-off",
            args: &["build", "gsi", "assets", "--out"],
            extra_env: &[("AKCODE_PROGRESS", "0")],
        },
    ];

    for case in &cases {
        let dir = out_dir.join(case.label);
        let sink = LoopbackSink::start();
        let mut cmd = Command::new(tool());
        cmd.current_dir(repo_root())
            .env("AKCODE_PROGRESS_URL", &sink.url)
            .env("T3CODE_THREAD_ID", "thread-42")
            .env_remove("AKCODE_PROGRESS");
        for (k, v) in case.extra_env {
            cmd.env(k, v);
        }
        let output = cmd.args(case.args).arg(&dir).output().unwrap();
        let requests = sink.take_requests();
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{} failed: {stderr}", case.label);
        assert!(!stderr.contains("[oneios progress]"), "{} emitted agent milestone: {stderr}", case.label);
        assert!(!stderr.contains("\x1b]9;4;"), "{} emitted OSC: {stderr}", case.label);
        assert!(requests.is_empty(), "{} emitted HTTP progress: {requests:?}", case.label);
        if case.label == "progress-json" {
            assert!(stderr.contains("@@BUILD_PROGRESS "), "progress-json must keep @@BUILD_PROGRESS: {stderr}");
        }
    }
    let _ = std::fs::remove_dir_all(&out_dir);
}

#[test]
fn json_stdout_commands_stay_pure_json_under_akcode_env() {
    let sink = LoopbackSink::start();
    let output = Command::new(tool())
        .current_dir(repo_root())
        .env("AKCODE_PROGRESS_URL", &sink.url)
        .env("T3CODE_THREAD_ID", "thread-42")
        .env_remove("AKCODE_PROGRESS")
        .args(["switches", "--json"])
        .output()
        .unwrap();
    let requests = sink.take_requests();
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "stderr: {stderr}");
    let parsed: serde_json::Value = serde_json::from_str(&stdout).expect("stdout must be valid JSON");
    assert!(parsed.is_object(), "expected JSON object");
    assert!(!stderr.contains("[oneios progress]"), "stderr: {stderr}");
    assert!(requests.is_empty(), "expected no HTTP progress for --json command: {requests:?}");
}
