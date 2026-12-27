use std::path::PathBuf;

pub fn home() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/tmp"))
}

fn xdg_dir(var: &str, fallback: PathBuf) -> PathBuf {
    match std::env::var_os(var) {
        Some(v) if !v.is_empty() => PathBuf::from(v),
        _ => fallback,
    }
}

pub fn config_dir() -> PathBuf {
    xdg_dir("XDG_CONFIG_HOME", home().join(".config")).join("live-wallpaper")
}

pub fn cache_dir() -> PathBuf {
    xdg_dir("XDG_CACHE_HOME", home().join(".cache")).join("live-wallpaper")
}

pub fn runtime_dir() -> PathBuf {
    let uid = unsafe { libc::getuid() };
    xdg_dir("XDG_RUNTIME_DIR", PathBuf::from(format!("/tmp/lwp-{uid}"))).join("live-wallpaper")
}

pub fn state_path() -> PathBuf {
    config_dir().join("state.json")
}

pub fn config_path() -> PathBuf {
    config_dir().join("config.toml")
}

pub fn renditions_dir() -> PathBuf {
    cache_dir().join("renditions")
}

pub fn socket_path() -> PathBuf {
    runtime_dir().join("daemon.sock")
}

pub fn mpv_socket_path() -> PathBuf {
    runtime_dir().join("mpv.sock")
}

pub fn daemon_log_path() -> PathBuf {
    cache_dir().join("daemon.log")
}

pub fn mpv_log_path() -> PathBuf {
    cache_dir().join("mpv.log")
}

pub fn transcode_log_path() -> PathBuf {
    cache_dir().join("ffmpeg.log")
}

pub fn ensure_dirs() -> std::io::Result<()> {
    std::fs::create_dir_all(config_dir())?;
    std::fs::create_dir_all(renditions_dir())?;
    std::fs::create_dir_all(runtime_dir())?;
    Ok(())
}

/// Locate liblwp-xfdesktop-shim.so in the usual places.
pub fn shim_path() -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(p) = std::env::var_os("LWP_SHIM_PATH") {
        candidates.push(PathBuf::from(p));
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("liblwp-xfdesktop-shim.so"));
            if let Some(parent) = dir.parent() {
                candidates.push(parent.join("lib/live-wallpaper/liblwp-xfdesktop-shim.so"));
            }
        }
    }
    candidates.push(home().join(".local/lib/live-wallpaper/liblwp-xfdesktop-shim.so"));
    candidates.push(PathBuf::from(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../shim/liblwp-xfdesktop-shim.so"
    )));
    candidates.into_iter().find(|p| p.is_file())
}
