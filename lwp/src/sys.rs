use anyhow::{bail, Context, Result};
use std::io::Read;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

pub fn proc_comm(pid: u32) -> Option<String> {
    std::fs::read_to_string(format!("/proc/{pid}/comm"))
        .ok()
        .map(|s| s.trim().to_string())
}

pub fn proc_alive(pid: u32) -> bool {
    if !Path::new(&format!("/proc/{pid}")).exists() {
        return false;
    }
    unsafe { libc::kill(pid as i32, 0) == 0 }
}

/// All processes of the current user whose /proc/<pid>/comm equals `comm`.
pub fn find_procs_by_comm(comm: &str) -> Vec<u32> {
    let uid = unsafe { libc::getuid() };
    let mut pids = Vec::new();
    if let Ok(rd) = std::fs::read_dir("/proc") {
        for ent in rd.flatten() {
            let name = ent.file_name();
            let name = name.to_string_lossy();
            let Ok(pid) = name.parse::<u32>() else { continue };
            if let Ok(meta) = std::fs::metadata(format!("/proc/{pid}")) {
                if meta.uid() != uid {
                    continue;
                }
            }
            if let Ok(c) = std::fs::read_to_string(format!("/proc/{pid}/comm")) {
                if c.trim() == comm {
                    pids.push(pid);
                }
            }
        }
    }
    pids.sort_unstable();
    pids
}

pub fn kill_signal(pid: u32, sig: i32) -> bool {
    unsafe { libc::kill(pid as i32, sig) == 0 }
}

pub fn wait_pid_gone(pid: u32, timeout: Duration) -> bool {
    let start = Instant::now();
    while start.elapsed() < timeout {
        if !proc_alive(pid) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    !proc_alive(pid)
}

pub fn terminate_pid(pid: u32, timeout: Duration) {
    if !proc_alive(pid) {
        return;
    }
    let _ = kill_signal(pid, libc::SIGTERM);
    if !wait_pid_gone(pid, timeout) {
        let _ = kill_signal(pid, libc::SIGKILL);
        let _ = wait_pid_gone(pid, Duration::from_millis(500));
    }
}

/// Terminate every current-user process with the given comm, waiting for exit.
pub fn stop_procs_by_comm(comm: &str, timeout: Duration) {
    let pids = find_procs_by_comm(comm);
    if pids.is_empty() {
        return;
    }
    for pid in &pids {
        let _ = kill_signal(*pid, libc::SIGTERM);
    }
    let start = Instant::now();
    loop {
        let remaining: Vec<u32> = pids.iter().copied().filter(|p| proc_alive(*p)).collect();
        if remaining.is_empty() {
            return;
        }
        if start.elapsed() >= timeout {
            for pid in remaining {
                let _ = kill_signal(pid, libc::SIGKILL);
            }
            std::thread::sleep(Duration::from_millis(120));
            return;
        }
        std::thread::sleep(Duration::from_millis(30));
    }
}

pub fn run_capture(program: &str, args: &[&str]) -> Result<Output> {
    Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .with_context(|| format!("failed to run {program}"))
}

pub fn which(program: &str) -> Option<PathBuf> {
    if program.contains('/') {
        let p = PathBuf::from(program);
        return p.is_file().then_some(p);
    }
    let paths = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&paths) {
        let cand = dir.join(program);
        if cand.is_file() {
            return Some(cand);
        }
    }
    None
}

/// Give the child its own session so it survives the parent (used for the daemon and GUI).
pub fn detach(cmd: &mut Command) {
    use std::os::unix::process::CommandExt;
    unsafe {
        cmd.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }
}

pub fn tail_file(path: &Path, max_chars: usize) -> String {
    let Ok(mut f) = std::fs::File::open(path) else {
        return String::new();
    };
    let mut buf = String::new();
    let _ = f.read_to_string(&mut buf);
    let trimmed = buf.trim();
    if trimmed.len() <= max_chars {
        trimmed.to_string()
    } else {
        trimmed[trimmed.len() - max_chars..].to_string()
    }
}

pub fn command_exists(name: &str) -> bool {
    which(name).is_some()
}

pub fn need_command(name: &str) -> Result<()> {
    if !command_exists(name) {
        bail!("required tool `{name}` was not found in PATH");
    }
    Ok(())
}

pub fn reap_child(child: &mut Option<Child>) {
    if let Some(c) = child.as_mut() {
        if let Ok(Some(_)) = c.try_wait() {
            *child = None;
        }
    }
}
