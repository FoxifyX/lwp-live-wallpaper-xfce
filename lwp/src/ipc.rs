use crate::paths;
use crate::state::WallpaperInfo;
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::fs::OpenOptions;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum Request {
    Ping,
    Play { wallpaper: WallpaperInfo },
    Pause,
    Resume,
    Stop,
    Status,
    Shutdown,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct StatusInfo {
    pub active: bool,
    pub kind: Option<String>,
    pub paused: bool,
    pub source: Option<String>,
    pub rendition: Option<String>,
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub mpv_pid: Option<u32>,
    pub shim_pid: Option<u32>,
    pub daemon_pid: u32,
    pub compositing: bool,
    pub cache_files: usize,
    pub cache_bytes: u64,
    pub last_source: Option<String>,
    pub message: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Response {
    pub ok: bool,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub status: Option<StatusInfo>,
    #[serde(default)]
    pub message: Option<String>,
}

impl Response {
    pub fn ok() -> Self {
        Self { ok: true, ..Default::default() }
    }
    pub fn err(msg: impl Into<String>) -> Self {
        Self { ok: false, error: Some(msg.into()), ..Default::default() }
    }
}

pub fn send_request(req: &Request) -> Result<Response> {
    let sock = paths::socket_path();
    let mut stream = UnixStream::connect(&sock)
        .with_context(|| format!("cannot connect to daemon socket {}", sock.display()))?;
    stream.set_read_timeout(Some(Duration::from_secs(20)))?;
    stream.set_write_timeout(Some(Duration::from_secs(5)))?;
    let mut line = serde_json::to_string(req)?;
    line.push('\n');
    stream.write_all(line.as_bytes())?;
    stream.flush()?;
    let mut reader = BufReader::new(stream);
    let mut resp = String::new();
    reader.read_line(&mut resp).context("read daemon response")?;
    if resp.trim().is_empty() {
        bail!("daemon closed the connection without responding");
    }
    Ok(serde_json::from_str(resp.trim()).context("parse daemon response")?)
}

pub fn daemon_reachable() -> bool {
    matches!(send_request(&Request::Ping), Ok(r) if r.ok)
}

/// Start the daemon if it is not already running, and wait for its socket.
pub fn ensure_daemon() -> Result<()> {
    if daemon_reachable() {
        return Ok(());
    }
    paths::ensure_dirs()?;
    let exe = find_lwp_bin()?;
    let log_path = paths::daemon_log_path();
    let log = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log_path)
        .with_context(|| format!("open {}", log_path.display()))?;
    let log_err = log.try_clone()?;
    let mut cmd = Command::new(&exe);
    cmd.arg("daemon")
        .stdin(Stdio::null())
        .stdout(Stdio::from(log))
        .stderr(Stdio::from(log_err));
    crate::sys::detach(&mut cmd);
    cmd.spawn().with_context(|| format!("spawn {}", exe.display()))?;

    let start = Instant::now();
    loop {
        if daemon_reachable() {
            return Ok(());
        }
        if start.elapsed() > Duration::from_secs(6) {
            let tail = crate::sys::tail_file(&log_path, 800);
            bail!(
                "daemon did not start within 6s{}",
                if tail.is_empty() { String::new() } else { format!(": {tail}") }
            );
        }
        std::thread::sleep(Duration::from_millis(80));
    }
}

fn find_lwp_bin() -> Result<PathBuf> {
    if let Some(p) = std::env::var_os("LWP_BIN") {
        let p = PathBuf::from(p);
        if p.is_file() {
            return Ok(p);
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if exe.file_name().map(|n| n == "lwp").unwrap_or(false) {
            return Ok(exe);
        }
        if let Some(dir) = exe.parent() {
            let cand = dir.join("lwp");
            if cand.is_file() {
                return Ok(cand);
            }
        }
    }
    if let Some(p) = crate::sys::which("lwp") {
        return Ok(p);
    }
    bail!("could not locate the `lwp` binary (set LWP_BIN or add it to PATH)")
}
