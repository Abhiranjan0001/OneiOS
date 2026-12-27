//! `oneios-tool mcp`: the phone's screen as a Model Context Protocol server.
//!
//! Screen actions run the `oneios-tool` binary beside it (`phone screenshot`, `phone inject tap/power/swipe`);
//! `set_serial` pins one adb serial for every later call. The binary is found through `ONEIOS_TOOL`, else beside
//! this executable (`target/release/oneios-tool`), else the error says so. No build commands: the phone does the
//! work, this server only frames it.
//!
//! A supervised copy of this binary reads text from a private pipe and uses the native keyboard link.

use serde_json::{json, Value};
use std::io::{self, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, ExitStatus, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant, SystemTime};

pub const PROTOCOL_VERSION: &str = "2024-11-05";
const CALL_TIMEOUT: Duration = Duration::from_secs(120);
const MAX_OUTPUT: u64 = 1024 * 1024;
const MAX_TEXT: usize = 128;
const TEXT_WORKER_SERIAL: &str = "ONEIOS_MCP_TEXT_WORKER_SERIAL";

/// The server's state: the tool binary override (tests, `ONEIOS_TOOL`) and the pinned adb serial.
#[derive(Default)]
pub struct Server {
    pub tool: Option<PathBuf>,
    pub serial: Option<String>,
}

impl Server {
    /// One input line, one output line (None for a notification's silence).
    pub fn handle_line(&mut self, line: &str) -> Option<String> {
        let msg: Value = match serde_json::from_str(line) {
            Ok(v) => v,
            Err(e) => return Some(error_response(Value::Null, -32700, &format!("parse error: {e}"))),
        };
        let id = msg.get("id").cloned().unwrap_or(Value::Null);
        let has_id = msg.get("id").is_some();
        let method = msg.get("method").and_then(Value::as_str).unwrap_or("");
        // Notifications never execute tools or produce responses.
        if !has_id && !method.is_empty() {
            return None;
        }
        let params = msg.get("params").cloned().unwrap_or(Value::Null);
        let result = match method {
            "initialize" => json!({
                "protocolVersion": PROTOCOL_VERSION,
                "capabilities": { "tools": {} },
                "serverInfo": { "name": "oneios-mcp", "version": env!("CARGO_PKG_VERSION") },
            }),
            "ping" => json!({}),
            "tools/list" => json!({ "tools": tool_defs() }),
            "tools/call" => match call_tool(self, &params) {
                Ok(v) => v,
                Err(text) => json!({ "content": [{ "type": "text", "text": text }], "isError": true }),
            },
            _ if method.starts_with("notifications/") => return None,
            _ => {
                if !has_id {
                    return None;
                }
                return Some(error_response(id, -32601, &format!("method not found: {method}")));
            }
        };
        if !has_id {
            return None;
        }
        Some(json!({ "jsonrpc": "2.0", "id": id, "result": result }).to_string())
    }

    fn resolve_tool(&self) -> Result<PathBuf, String> {
        if let Some(t) = &self.tool {
            return Ok(t.clone());
        }
        if let Ok(t) = std::env::var("ONEIOS_TOOL") {
            if !t.is_empty() {
                return Ok(PathBuf::from(t));
            }
        }
        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent() {
                let beside = dir.join("oneios-tool");
                if beside.is_file() {
                    return Ok(beside);
                }
            }
        }
        Err("oneios-tool not found: set ONEIOS_TOOL or build it (cargo build --release --manifest-path tools/oneios-tool/Cargo.toml)".to_string())
    }

    fn phone(&self, sub: &[&str]) -> Result<(Command, Vec<String>), String> {
        let tool = self.resolve_tool()?;
        let mut args = vec!["phone".to_string()];
        if let Some(s) = &self.serial {
            args.push("--serial".to_string());
            args.push(s.clone());
        }
        args.extend(sub.iter().map(|s| s.to_string()));
        let mut cmd = Command::new(&tool);
        cmd.args(&args);
        Ok((cmd, args))
    }
}

/// Serve newline-delimited MCP JSON-RPC on standard input and output.
pub fn serve() -> std::io::Result<()> {
    use std::io::BufRead;
    let stdin = std::io::stdin();
    if let Some(serial) = std::env::var_os(TEXT_WORKER_SERIAL) {
        let serial = serial.to_str().ok_or_else(|| io::Error::other("invalid keyboard worker serial"))?;
        let text = read_text_frame(stdin.lock())?;
        return oneios_phone::send_text((!serial.is_empty()).then_some(serial), &text)
            .map_err(|e| io::Error::other(format!("typing: {e}")));
    }
    let mut server = Server::default();
    let mut stdout = std::io::stdout().lock();
    for line in stdin.lock().lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        if let Some(response) = server.handle_line(&line) {
            writeln!(stdout, "{response}")?;
            stdout.flush()?;
        }
    }
    Ok(())
}

fn error_response(id: Value, code: i64, message: &str) -> String {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } }).to_string()
}

fn call_tool(server: &mut Server, params: &Value) -> Result<Value, String> {
    let name = params.get("name").and_then(Value::as_str).ok_or("missing tool name")?;
    let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
    match name {
        "set_serial" => {
            match args.get("serial") {
                None | Some(Value::Null) => server.serial = None,
                Some(Value::String(s)) if !s.trim().is_empty() => server.serial = Some(s.trim().to_string()),
                Some(_) => return Err("serial: a non-empty string or null".to_string()),
            }
            Ok(text_result(format!(
                "serial pinned: {}",
                server.serial.clone().unwrap_or_else(|| "default adb selection".to_string())
            )))
        }
        "screenshot" => server.screenshot(&args),
        "tap" => {
            let (x, y) = xy(&args)?;
            server.tap(x, y, &args)
        }
        "type" => {
            let t = type_text(&args)?;
            server.type_text(&t, &args)
        }
        "power_button" => server.power_button(&args),
        "swipe" => {
            let g = swipe(&args)?;
            server.swipe(&g, &args)
        }
        "seq" => server.seq(&args),
        other => Err(format!("unknown tool: {other}")),
    }
}

fn text_result(text: String) -> Value {
    json!({ "content": [{ "type": "text", "text": text }] })
}

/// The action's own output, plus the screenshot when the call asked for one.
fn with_screenshot(server: &Server, args: &Value, mut base: Value, action_text: String) -> Result<Value, String> {
    if args.get("screenshot").and_then(Value::as_bool) == Some(true) {
        let shot = server.screenshot(&json!({}))?;
        let mut texts = vec![json!({ "type": "text", "text": action_text })];
        if let Some(items) = shot.get("content").and_then(Value::as_array) {
            texts.extend(items.clone());
        }
        base["content"] = Value::Array(texts);
    } else {
        base["content"] = json!([{ "type": "text", "text": action_text }]);
    }
    Ok(base)
}

impl Server {
    fn screenshot(&self, _args: &Value) -> Result<Value, String> {
        let nanos = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        let path = std::env::temp_dir().join(format!("oneios-mcp-{nanos}.png"));
        let path_str = path.to_string_lossy().to_string();
        let (mut cmd, _) = self.phone(&["screenshot", "--out", &path_str])?;
        let (status, out, err) = run_child(&mut cmd)?;
        if !status.success() {
            return Err(failure(&status, &out, &err));
        }
        let data = std::fs::read(&path).map_err(|e| format!("reading {}: {e}", path.display()))?;
        Ok(json!({ "content": [
            { "type": "text", "text": format!("saved to {}", path.display()) },
            { "type": "image", "data": base64(&data), "mimeType": "image/png" },
        ] }))
    }

    fn tap(&self, x: f64, y: f64, args: &Value) -> Result<Value, String> {
        let (mut cmd, _) = self.phone(&["inject", "tap", &fmt(x), &fmt(y)])?;
        let (status, out, err) = run_child(&mut cmd)?;
        if !status.success() {
            return Err(failure(&status, &out, &err));
        }
        with_screenshot(self, args, json!({}), output_text(&out, &err))
    }

    fn type_text(&self, text: &str, args: &Value) -> Result<Value, String> {
        // adb can stall during discovery, preflight or delivery. Supervise all
        // of it, so a timed-out thread cannot type into a later session.
        let mut worker = text_worker(self.serial.as_deref()).map_err(|e| format!("keyboard worker: {e}"))?;
        run_text(&mut worker, text, CALL_TIMEOUT)?;
        with_screenshot(self, args, json!({}), "Sent key events. Check the field before submitting.".into())
    }

    fn power_button(&self, args: &Value) -> Result<Value, String> {
        let (mut cmd, _) = self.phone(&["inject", "power"])?;
        let (status, out, err) = run_child(&mut cmd)?;
        if !status.success() {
            return Err(failure(&status, &out, &err));
        }
        with_screenshot(self, args, json!({}), output_text(&out, &err))
    }

    fn swipe(&self, g: &(f64, f64, f64, f64, u32, u32), args: &Value) -> Result<Value, String> {
        let (x1, y1, x2, y2, steps, ms) = *g;
        let (mut cmd, _) = self.phone(&[
            "inject",
            "swipe",
            &fmt(x1),
            &fmt(y1),
            &fmt(x2),
            &fmt(y2),
            "--steps",
            &steps.to_string(),
            "--ms",
            &ms.to_string(),
        ])?;
        let (status, out, err) = run_child(&mut cmd)?;
        if !status.success() {
            return Err(failure(&status, &out, &err));
        }
        with_screenshot(self, args, json!({}), output_text(&out, &err))
    }

    fn seq(&self, args: &Value) -> Result<Value, String> {
        let steps = args.get("steps").and_then(Value::as_array).ok_or("steps: an array of steps is required")?;
        if steps.is_empty() {
            return Err("steps: at least one step".to_string());
        }
        let mut texts: Vec<Value> = Vec::new();
        let mut images: Vec<Value> = Vec::new();
        for (i, step) in steps.iter().enumerate() {
            let tool =
                step.get("tool").and_then(Value::as_str).ok_or_else(|| format!("step {i}: a tool name is required"))?;
            let result = match tool {
                "tap" => {
                    let (x, y) = xy(step).map_err(|e| format!("step {i}: {e}"))?;
                    self.tap(x, y, step)
                }
                "type" => {
                    let t = type_text(step).map_err(|e| format!("step {i}: {e}"))?;
                    self.type_text(&t, step)
                }
                "power_button" => self.power_button(step),
                "swipe" => {
                    let g = swipe(step).map_err(|e| format!("step {i}: {e}"))?;
                    self.swipe(&g, step)
                }
                "screenshot" => self.screenshot(step),
                other => return Err(format!("step {i}: unknown tool {other}")),
            };
            let result = result.map_err(|e| format!("step {i} ({tool}): {e}"))?;
            if let Some(items) = result.get("content").and_then(Value::as_array) {
                for item in items {
                    match item.get("type").and_then(Value::as_str) {
                        Some("image") => images.push(item.clone()),
                        _ => texts.push(item.clone()),
                    }
                }
            }
        }
        if args.get("screenshot").and_then(Value::as_bool) == Some(true) {
            let shot = self.screenshot(&json!({}))?;
            if let Some(items) = shot.get("content").and_then(Value::as_array) {
                for item in items {
                    match item.get("type").and_then(Value::as_str) {
                        Some("image") => images.push(item.clone()),
                        _ => texts.push(item.clone()),
                    }
                }
            }
        }
        let mut content = texts;
        content.extend(images);
        Ok(json!({ "content": content }))
    }
}

fn output_text(out: &[u8], err: &[u8]) -> String {
    let out = String::from_utf8_lossy(out).trim().to_string();
    let err = String::from_utf8_lossy(err).trim().to_string();
    match (out.is_empty(), err.is_empty()) {
        (true, true) => "done".to_string(),
        (false, true) => out,
        (true, false) => err,
        (false, false) => format!("{out}\n{err}"),
    }
}

fn failure(status: &ExitStatus, out: &[u8], err: &[u8]) -> String {
    let text = output_text(out, err);
    if text == "done" {
        format!("failed with {status}")
    } else {
        format!("failed with {status}: {text}")
    }
}

fn xy(args: &Value) -> Result<(f64, f64), String> {
    let num = |key: &str| -> Result<f64, String> {
        let v = args.get(key).and_then(Value::as_f64).ok_or_else(|| format!("{key}: a number is required"))?;
        if !(0.0..=100.0).contains(&v) {
            return Err(format!("{key}: {v} is outside 0..100 (percent of the screen)"));
        }
        Ok(v)
    };
    Ok((num("x")?, num("y")?))
}

fn type_text(args: &Value) -> Result<String, String> {
    let t = args.get("text").and_then(Value::as_str).ok_or("text: a string is required")?;
    validate_text(t)?;
    Ok(t.to_string())
}

fn validate_text(t: &str) -> Result<(), String> {
    if t.is_empty() || t.len() > MAX_TEXT {
        return Err(format!("text: 1 to {MAX_TEXT} characters"));
    }
    if !t.bytes().all(|b| (0x20..=0x7e).contains(&b)) {
        return Err("text: printable US ASCII only, one line, no newline".to_string());
    }
    Ok(())
}

fn text_worker(serial: Option<&str>) -> io::Result<Command> {
    // Never route text to an external ONEIOS_TOOL override. Only the child
    // receives this marker, and an empty serial keeps the normal adb selection.
    let mut cmd = Command::new(std::env::current_exe()?);
    cmd.arg("mcp").env(TEXT_WORKER_SERIAL, serial.unwrap_or_default());
    Ok(cmd)
}

fn text_pipe(text: &str) -> io::Result<io::PipeReader> {
    validate_text(text).map_err(io::Error::other)?;
    let (reader, mut writer) = io::pipe()?;
    // This entire frame fits in an empty pipe before we start the child.
    // The leading NUL also keeps ordinary JSON input out of the worker.
    writer.write_all(&[0, text.len() as u8])?;
    writer.write_all(text.as_bytes())?;
    Ok(reader)
}

fn read_text_frame(input: impl Read) -> io::Result<String> {
    let mut frame = Vec::new();
    input.take((MAX_TEXT + 3) as u64).read_to_end(&mut frame)?;
    let [0, len, bytes @ ..] = frame.as_slice() else {
        return Err(io::Error::other("invalid keyboard frame"));
    };
    if bytes.len() != usize::from(*len) {
        return Err(io::Error::other("invalid keyboard frame"));
    }
    let text = std::str::from_utf8(bytes).map_err(|_| io::Error::other("invalid keyboard frame"))?;
    validate_text(text).map_err(io::Error::other)?;
    Ok(text.to_owned())
}

fn run_text(cmd: &mut Command, text: &str, timeout: Duration) -> Result<(), String> {
    let input = text_pipe(text).map_err(|e| format!("keyboard pipe: {e}"))?;
    let (status, _, err) = run_child_with_timeout(cmd, input.into(), timeout)?;
    if !status.success() {
        return Err(failure(&status, &[], &err));
    }
    Ok(())
}

fn swipe(args: &Value) -> Result<(f64, f64, f64, f64, u32, u32), String> {
    let (x1, y1) = xy_at(args, "x1", "y1")?;
    let (x2, y2) = xy_at(args, "x2", "y2")?;
    let steps = args.get("steps").and_then(Value::as_u64).unwrap_or(12);
    let ms = args.get("ms").and_then(Value::as_u64).unwrap_or(200);
    if !(1..=1000).contains(&steps) {
        return Err("steps: 1 to 1000".to_string());
    }
    if !(1..=60_000).contains(&ms) {
        return Err("ms: 1 to 60000".to_string());
    }
    Ok((x1, y1, x2, y2, steps as u32, ms as u32))
}

fn xy_at(args: &Value, x: &str, y: &str) -> Result<(f64, f64), String> {
    let num = |key: &str| -> Result<f64, String> {
        let v = args.get(key).and_then(Value::as_f64).ok_or_else(|| format!("{key}: a number is required"))?;
        if !(0.0..=100.0).contains(&v) {
            return Err(format!("{key}: {v} is outside 0 to 100"));
        }
        Ok(v)
    };
    Ok((num(x)?, num(y)?))
}

fn fmt(v: f64) -> String {
    v.to_string()
}

// Observe the exit without reaping. The caller owns the only Child and reserves
// the process group leader's PID until the timeout can no longer fire.
fn wait_for_exit(pid: libc::pid_t) -> io::Result<()> {
    let mut info = std::mem::MaybeUninit::<libc::siginfo_t>::uninit();
    loop {
        // SAFETY: waitid writes to a valid siginfo_t. Only its return code is used.
        let rc =
            unsafe { libc::waitid(libc::P_PID, pid as libc::id_t, info.as_mut_ptr(), libc::WEXITED | libc::WNOWAIT) };
        if rc == 0 {
            return Ok(());
        }
        let err = io::Error::last_os_error();
        if err.kind() != io::ErrorKind::Interrupted {
            return Err(err);
        }
    }
}

// A writer can outlive the command, even outside its process group. Block in
// the kernel for each read with the remaining budget, never probe periodically.
struct TimedPipe<R> {
    pipe: R,
    deadline: Instant,
}

impl<R: Read + AsRawFd> Read for TimedPipe<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let remaining = self.deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(io::ErrorKind::TimedOut.into());
        }
        let millis = (remaining.as_millis() + 1).min(i32::MAX as u128) as i32;
        let mut fd = libc::pollfd { fd: self.pipe.as_raw_fd(), events: libc::POLLIN, revents: 0 };
        // SAFETY: fd borrows the pipe for this call. We own its only read end,
        // so no other reader can consume the data before the following read.
        match unsafe { libc::poll(&mut fd, 1, millis) } {
            -1 => Err(io::Error::last_os_error()),
            0 => Err(io::ErrorKind::TimedOut.into()),
            _ => self.pipe.read(buf),
        }
    }
}

fn capture(pipe: impl Read + AsRawFd, deadline: Instant, name: &str) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    TimedPipe { pipe, deadline }
        .take(MAX_OUTPUT + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("reading {name}: {e}"))?;
    if bytes.len() as u64 > MAX_OUTPUT {
        return Err(format!("phone command exceeded the {name} limit of {MAX_OUTPUT} bytes"));
    }
    Ok(bytes)
}

fn run_child(cmd: &mut Command) -> Result<(ExitStatus, Vec<u8>, Vec<u8>), String> {
    run_child_with_timeout(cmd, Stdio::null(), CALL_TIMEOUT)
}

fn run_child_with_timeout(
    cmd: &mut Command,
    stdin: Stdio,
    timeout: Duration,
) -> Result<(ExitStatus, Vec<u8>, Vec<u8>), String> {
    cmd.process_group(0).stdin(stdin).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = cmd.spawn().map_err(|e| format!("spawning: {e}"))?;
    cmd.stdin(Stdio::null());
    let deadline = Instant::now() + timeout;
    let pid = child.id() as libc::pid_t;
    let stdout = child.stdout.take().expect("piped stdout");
    let stderr = child.stderr.take().expect("piped stderr");
    let output = std::thread::scope(|scope| {
        let out = scope.spawn(move || capture(stdout, deadline, "stdout"));
        let err = scope.spawn(move || capture(stderr, deadline, "stderr"));
        let (tx, rx) = mpsc::channel();
        scope.spawn(move || {
            let _ = tx.send(wait_for_exit(pid));
        });
        let collect = || -> Result<_, String> {
            let out = out.join().map_err(|_| "stdout reader failed")??;
            let err = err.join().map_err(|_| "stderr reader failed")??;
            Ok((out, err))
        };
        let result = match rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            Ok(Ok(())) => collect(),
            // If another reaper owns the status, this PID is no longer ours to signal.
            Ok(Err(error)) if error.raw_os_error() == Some(libc::ECHILD) => return Err(format!("wait: {error}")),
            Ok(Err(error)) => Err(format!("waiting for exit: {error}")),
            Err(mpsc::RecvTimeoutError::Timeout) => Err(format!("the phone command timed out ({timeout:?})")),
            Err(mpsc::RecvTimeoutError::Disconnected) => Err("phone command waiter failed".to_string()),
        };
        if result.is_err() {
            // SAFETY: process_group(0) created this group. Its leader remains
            // unreaped until after this scope, including while waiting for EOF.
            unsafe { libc::kill(-pid, libc::SIGKILL) };
        }
        result
    });
    let status = child.wait().map_err(|e| format!("wait: {e}"))?;
    let (out, err) = output?;
    Ok((status, out, err))
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn base64(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b = [chunk[0], chunk.get(1).copied().unwrap_or(0), chunk.get(2).copied().unwrap_or(0)];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        out.push(B64[(n >> 18) as usize & 63] as char);
        out.push(B64[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 { B64[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if chunk.len() > 2 { B64[n as usize & 63] as char } else { '=' });
    }
    out
}

fn shot_flag() -> Value {
    json!({ "screenshot": { "type": "boolean", "description": "Capture the screen after the action and return the image with the result" } })
}

fn tool_defs() -> Vec<Value> {
    let coords = json!({
        "x": { "type": "number", "description": "X in percent of the screen (0 to 100)" },
        "y": { "type": "number", "description": "Y in percent of the screen (0 to 100)" },
    });
    vec![
        json!({
            "name": "screenshot",
            "description": "The phone's screen as a PNG image (native takeover: the guest's standard iOS screenshot)",
            "inputSchema": { "type": "object", "properties": {}, "required": [] },
        }),
        json!({
            "name": "tap",
            "description": "One tap at X Y (percent of the screen) in the live iOS session",
            "inputSchema": { "type": "object", "properties": merge(coords, shot_flag()), "required": ["x", "y"] },
        }),
        json!({
            "name": "type",
            "description": "Type one line of printable US ASCII (1 to 128 characters) into the focused iOS field; never sends Return",
            "inputSchema": {
                "type": "object",
                "properties": merge(json!({ "text": { "type": "string", "description": "The line to type" } }), shot_flag()),
                "required": ["text"],
            },
        }),
        json!({
            "name": "power_button",
            "description": "Press and release the guest's power key once (takeover only)",
            "inputSchema": { "type": "object", "properties": shot_flag(), "required": [] },
        }),
        json!({
            "name": "swipe",
            "description": "A swipe from X1 Y1 to X2 Y2 (percent) in steps moves over ms milliseconds",
            "inputSchema": {
                "type": "object",
                "properties": merge(json!({
                    "x1": { "type": "number" }, "y1": { "type": "number" },
                    "x2": { "type": "number" }, "y2": { "type": "number" },
                    "steps": { "type": "integer", "description": "Default 12" },
                    "ms": { "type": "integer", "description": "Default 200" },
                }), shot_flag()),
                "required": ["x1", "y1", "x2", "y2"],
            },
        }),
        json!({
            "name": "seq",
            "description": "Run computer-use steps in order; the sequence stops at the first failing step",
            "inputSchema": {
                "type": "object",
                "properties": merge(json!({
                    "steps": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "properties": merge(json!({
                                "tool": { "enum": ["tap", "type", "power_button", "swipe", "screenshot"] },
                                "x": { "type": "number" }, "y": { "type": "number" },
                                "text": { "type": "string" },
                                "x1": { "type": "number" }, "y1": { "type": "number" },
                                "x2": { "type": "number" }, "y2": { "type": "number" },
                                "steps": { "type": "integer" }, "ms": { "type": "integer" },
                                "screenshot": { "type": "boolean" },
                            }), json!({})),
                            "required": ["tool"],
                        },
                    },
                    "screenshot": { "type": "boolean", "description": "Capture the screen after the last step" },
                }), json!({})),
                "required": ["steps"],
            },
        }),
        json!({
            "name": "set_serial",
            "description": "Pin the phone's adb serial for every later call of this server; null returns to the default selection",
            "inputSchema": {
                "type": "object",
                "properties": { "serial": { "type": ["string", "null"], "description": "The adb serial (adb devices -l), or null to clear" } },
                "required": ["serial"],
            },
        }),
    ]
}

fn merge(a: Value, b: Value) -> Value {
    let mut a = a;
    if let (Value::Object(m), Value::Object(n)) = (&mut a, b) {
        for (k, v) in n {
            m.insert(k, v);
        }
    }
    a
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exit_notification_preserves_the_child_for_its_owner() {
        let mut child = Command::new("/bin/sh").args(["-c", "exit 7"]).spawn().unwrap();
        wait_for_exit(child.id() as libc::pid_t).unwrap();
        assert_eq!(child.wait().unwrap().code(), Some(7));
    }

    #[test]
    fn timeout_stops_descendants_holding_output_after_the_leader_exits() {
        use std::os::fd::OwnedFd;
        use std::os::unix::net::UnixStream;
        let (control, input) = UnixStream::pair().unwrap();
        let mut cmd = Command::new("/bin/sh");
        // The background reader keeps both output streams and fd 3 open.
        cmd.args(["-c", "exec 3<&0; printf ready >&3; (read -r line <&3) & exit 0"]);
        let err =
            run_child_with_timeout(&mut cmd, OwnedFd::from(input).into(), Duration::from_millis(500)).unwrap_err();
        assert!(err.contains("timed out"), "{err}");
        // EOF requires the grandchild to be gone.
        let reply = capture(control, Instant::now() + Duration::from_secs(2), "control").unwrap();
        assert_eq!(reply, b"ready");
    }

    #[test]
    fn reader_deadline_does_not_depend_on_killing_the_writer() {
        let (reader, _keep_open) = io::pipe().unwrap();
        let err = capture(reader, Instant::now() + Duration::from_millis(100), "held pipe").unwrap_err();
        assert!(err.contains("timed out"), "{err}");
    }

    #[test]
    fn capture_rejects_excess_output() {
        let (reader, mut writer) = io::pipe().unwrap();
        std::thread::scope(|scope| {
            scope.spawn(move || writer.write_all(&vec![b'x'; MAX_OUTPUT as usize + 1]).unwrap());
            let err = capture(reader, Instant::now() + Duration::from_secs(5), "stdout").unwrap_err();
            assert!(err.contains("stdout limit"), "{err}");
        });
    }

    #[test]
    fn closing_both_outputs_does_not_bypass_the_timeout() {
        let (input, _keep_open) = io::pipe().unwrap();
        let mut cmd = Command::new("/bin/sh");
        cmd.args(["-c", "exec 1>&- 2>&-; read -r line"]);
        let err = run_child_with_timeout(&mut cmd, input.into(), Duration::from_millis(250)).unwrap_err();
        assert!(err.contains("timed out"), "{err}");
    }

    #[test]
    fn commands_get_eof_and_keep_output_and_exit_status_separate() {
        let mut cmd = Command::new("/bin/sh");
        cmd.args(["-c", "if read -r line; then exit 1; fi; printf out; printf err >&2; exit 7"]);
        let (status, out, err) = run_child(&mut cmd).unwrap();
        assert_eq!(status.code(), Some(7));
        assert_eq!(out, b"out");
        assert_eq!(err, b"err");
    }

    fn fake_tool(dir: &std::path::Path) -> PathBuf {
        let path = dir.join("oneios-tool");
        std::fs::write(
            &path,
            "#!/bin/sh\nout=''\nprev=''\nfor a in \"$@\"; do\n  [ \"$prev\" = --out ] && out=\"$a\"\n  prev=\"$a\"\ndone\necho \"args:$*\"\n[ -n \"$out\" ] && printf '\\211PNG\\r\\n\\032\\n' > \"$out\"\nexit 0\n",
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        path
    }

    fn server(dir: &std::path::Path) -> Server {
        Server { tool: Some(fake_tool(dir)), serial: None }
    }

    fn call(server: &mut Server, name: &str, args: Value) -> Value {
        let line =
            json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": name, "arguments": args } })
                .to_string();
        let resp: Value = serde_json::from_str(&server.handle_line(&line).unwrap()).unwrap();
        assert!(resp.get("error").is_none(), "unexpected error: {resp}");
        resp["result"].clone()
    }

    fn text_of(result: &Value) -> String {
        result["content"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|c| c["type"] == "text")
            .map(|c| c["text"].as_str().unwrap().to_string())
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn initialize_and_tools_list() {
        let mut s = Server::default();
        let init: Value = serde_json::from_str(
            &s.handle_line(
                r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2024-11-05"}}"#,
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(init["result"]["protocolVersion"], "2024-11-05");
        assert_eq!(init["result"]["serverInfo"]["name"], "oneios-mcp");
        assert_eq!(init["result"]["capabilities"]["tools"], json!({}));
        assert!(s.handle_line(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#).is_none());
        let list: Value =
            serde_json::from_str(&s.handle_line(r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#).unwrap()).unwrap();
        let names: Vec<&str> =
            list["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
        assert_eq!(names, ["screenshot", "tap", "type", "power_button", "swipe", "seq", "set_serial"]);
    }

    #[test]
    fn unknown_method_and_bad_json() {
        let mut s = Server::default();
        let r: Value =
            serde_json::from_str(&s.handle_line(r#"{"jsonrpc":"2.0","id":9,"method":"nope"}"#).unwrap()).unwrap();
        assert_eq!(r["error"]["code"], -32601);
        let r: Value = serde_json::from_str(&s.handle_line("{not json").unwrap()).unwrap();
        assert_eq!(r["error"]["code"], -32700);
    }

    #[test]
    fn notifications_do_not_run_tools_and_unknown_versions_fall_back() {
        let mut s = Server::default();
        assert!(s
            .handle_line(r#"{"jsonrpc":"2.0","method":"tools/call","params":{"name":"set_serial","arguments":{"serial":"other"}}}"#)
            .is_none());
        assert!(s.serial.is_none());
        let reply: Value = serde_json::from_str(
            &s.handle_line(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"unknown"}}"#)
                .unwrap(),
        )
        .unwrap();
        assert_eq!(reply["result"]["protocolVersion"], PROTOCOL_VERSION);
    }

    #[test]
    fn tap_passes_percent_coordinates_and_serial() {
        let dir = std::env::temp_dir().join(format!("oneios-mcp-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut s = server(&dir);
        let r = call(&mut s, "tap", json!({ "x": 50, "y": 25 }));
        assert!(text_of(&r).contains("args:phone inject tap 50 25"), "{}", text_of(&r));
        s.serial = Some("RFCN90abc".to_string());
        let r = call(&mut s, "tap", json!({ "x": 10, "y": 90 }));
        assert!(text_of(&r).contains("args:phone --serial RFCN90abc inject tap 10 90"), "{}", text_of(&r));
    }

    #[test]
    fn set_serial_pins_and_clears() {
        let dir = std::env::temp_dir().join(format!("oneios-mcp-serial-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut s = server(&dir);
        let r = call(&mut s, "set_serial", json!({ "serial": "emulator-5554" }));
        assert!(text_of(&r).contains("emulator-5554"));
        assert_eq!(s.serial.as_deref(), Some("emulator-5554"));
        let r = call(&mut s, "set_serial", json!({ "serial": null }));
        assert!(text_of(&r).contains("default"));
        assert_eq!(s.serial, None);
    }

    #[test]
    fn text_worker_keeps_the_pinned_serial_and_reads_only_a_private_frame() {
        let cmd = text_worker(Some("serial-11")).unwrap();
        assert_eq!(cmd.get_program(), std::env::current_exe().unwrap());
        assert_eq!(cmd.get_args().collect::<Vec<_>>(), ["mcp"]);
        assert_eq!(cmd.get_envs().collect::<Vec<_>>(), [(TEXT_WORKER_SERIAL.as_ref(), Some("serial-11".as_ref()))]);
        let cmd = text_worker(None).unwrap();
        assert_eq!(cmd.get_envs().collect::<Vec<_>>(), [(TEXT_WORKER_SERIAL.as_ref(), Some("".as_ref()))]);
        let text = " $ '\"\\ ".repeat(16);
        assert_eq!(read_text_frame(text_pipe(&text).unwrap()).unwrap(), text);
        let max = "x".repeat(MAX_TEXT);
        assert_eq!(read_text_frame(text_pipe(&max).unwrap()).unwrap(), max);
        assert!(text_pipe(&"x".repeat(MAX_TEXT + 1)).is_err());
    }

    #[test]
    fn invalid_keyboard_frames_fail_without_echoing_input() {
        for frame in [&b"{}"[..], b"\0\x07secret", b"\0\x05secret", b"\0\x07secret\n", b"\0\0"] {
            assert!(!read_text_frame(frame).unwrap_err().to_string().contains("secret"));
        }
    }

    #[test]
    fn text_delivery_cannot_outlive_the_command_deadline() {
        let mut cmd = Command::new("/bin/sh");
        cmd.args(["-c", "kill -STOP $$"]);
        let err = run_text(&mut cmd, "private", Duration::from_millis(250)).unwrap_err();
        assert!(err.contains("timed out"), "{err}");
        assert!(!err.contains("private"));
    }

    #[test]
    fn type_validates_without_contacting_the_phone() {
        let dir = std::env::temp_dir().join(format!("oneios-mcp-type-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut s = server(&dir);
        let bad = call(&mut s, "type", json!({ "text": "x".repeat(200) }));
        assert_eq!(bad["isError"], true);
        let bad = call(&mut s, "type", json!({ "text": "héllo" }));
        assert_eq!(bad["isError"], true);
        assert_eq!(type_text(&json!({ "text": "abc 123" })).unwrap(), "abc 123");
    }

    #[test]
    fn screenshot_returns_image_content() {
        let dir = std::env::temp_dir().join(format!("oneios-mcp-shot-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut s = server(&dir);
        let r = call(&mut s, "screenshot", json!({}));
        let items = r["content"].as_array().unwrap();
        assert_eq!(items[0]["type"], "text");
        assert_eq!(items[1]["type"], "image");
        assert_eq!(items[1]["mimeType"], "image/png");
        assert_eq!(items[1]["data"], base64(b"\x89PNG\r\n\x1a\n"));
    }

    #[test]
    fn seq_runs_steps_in_order_and_stops_on_failure() {
        let dir = std::env::temp_dir().join(format!("oneios-mcp-seq-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut s = server(&dir);
        let r = call(
            &mut s,
            "seq",
            json!({ "steps": [
                { "tool": "tap", "x": 10, "y": 20 },
                { "tool": "screenshot" },
                { "tool": "power_button" },
            ] }),
        );
        let text = text_of(&r);
        assert!(text.contains("args:phone inject tap 10 20"), "{text}");
        assert!(text.contains("args:phone inject power"), "{text}");
        assert!(r["content"].as_array().unwrap().iter().any(|c| c["type"] == "image"));
        let bad = call(&mut s, "seq", json!({ "steps": [{ "tool": "tap" }] }));
        assert_eq!(bad["isError"], true);
        assert!(text_of(&bad).contains("step 0"));
    }

    #[test]
    fn base64_matches_the_standard() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foob"), "Zm9vYg==");
        assert_eq!(base64(&[0xff, 0x00, 0xab]), "/wCr");
    }
}
