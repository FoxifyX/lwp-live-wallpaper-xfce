use anyhow::{bail, Context, Result};
use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

pub fn spawn(win: u32, file: &Path, sock: &Path, log_path: &Path, hwdec: &str) -> Result<Child> {
    let _ = fs::remove_file(sock);
    let log = OpenOptions::new()
        .create(true)
        .append(true)
        .open(log_path)
        .with_context(|| format!("open {}", log_path.display()))?;
    let log_err = log.try_clone()?;
    let mut cmd = Command::new("mpv");
    cmd.args([
        "--no-config",
        "--load-scripts=no",
        "--no-audio",
        "--loop-file=inf",
        "--vo=gpu",
        "--keepaspect=no",
        "--video-unscaled=yes",
        "--panscan=0",
        "--cache=no",
        "--demuxer-readahead-secs=1",
        "--demuxer-max-bytes=4MiB",
        "--input-default-bindings=no",
        "--input-vo-keyboard=no",
        "--osc=no",
        "--osd-level=0",
        "--stop-screensaver=no",
        "--no-terminal",
        "--msg-level=all=error",
    ]);
    if !hwdec.is_empty() && hwdec != "no" && hwdec != "none" {
        cmd.arg(format!("--hwdec={hwdec}"));
    }
    cmd.arg(format!("--wid={win}"));
    cmd.arg(format!("--input-ipc-server={}", sock.display()));
    cmd.arg(file);
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::from(log_err));
    cmd.spawn().context("failed to start mpv (is it installed?)")
}

pub fn wait_ready(child: &mut Child, sock: &Path, timeout: Duration) -> Result<()> {
    let start = Instant::now();
    loop {
        if let Ok(Some(status)) = child.try_wait() {
            let tail = crate::sys::tail_file(&crate::paths::mpv_log_path(), 900);
            bail!(
                "mpv exited early ({status}){}",
                if tail.is_empty() { String::new() } else { format!(": {tail}") }
            );
        }
        if UnixStream::connect(sock).is_ok() {
            return Ok(());
        }
        if start.elapsed() >= timeout {
            let _ = child.kill();
            let _ = child.wait();
            bail!("mpv did not become ready within {:.1}s", timeout.as_secs_f32());
        }
        std::thread::sleep(Duration::from_millis(40));
    }
}

fn send(sock: &Path, value: serde_json::Value) -> Result<()> {
    let mut stream = UnixStream::connect(sock)
        .with_context(|| format!("connect to mpv IPC socket {}", sock.display()))?;
    stream.set_write_timeout(Some(Duration::from_millis(800)))?;
    stream.set_read_timeout(Some(Duration::from_millis(800)))?;
    let mut line = serde_json::to_string(&value)?;
    line.push('\n');
    stream.write_all(line.as_bytes())?;
    stream.flush()?;
    let mut buf = [0u8; 512];
    let _ = stream.read(&mut buf);
    Ok(())
}

pub fn loadfile(sock: &Path, file: &Path) -> Result<()> {
    send(sock, serde_json::json!({"command": ["loadfile", file.to_string_lossy(), "replace"]}))
}

pub fn set_pause(sock: &Path, paused: bool) -> Result<()> {
    send(sock, serde_json::json!({"command": ["set_property", "pause", paused]}))
}

pub fn quit(sock: &Path) -> Result<()> {
    send(sock, serde_json::json!({"command": ["quit"]}))
}
