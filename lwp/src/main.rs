use anyhow::{bail, Context, Result};
use clap::{Args, Parser, Subcommand};
use lwp::config;
use lwp::ipc::{self, Request, StatusInfo};
use lwp::paths;
use lwp::prepare::{self, PrepareOptions, Progress};
use lwp::state;
use lwp::{cache, daemon, monitor, sys, xfce};
use std::fs;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[derive(Parser)]
#[command(
    name = "lwp",
    version,
    about = "Lightweight display-matched live wallpaper for XFCE (X11). Run without arguments to open the GUI."
)]
struct Cli {
    #[command(subcommand)]
    cmd: Option<Cmd>,
}

#[derive(Subcommand)]
enum Cmd {
    /// Prepare and start a live wallpaper (video, GIF or still image)
    Set(SetArgs),
    /// Pause video playback
    Pause,
    /// Resume video playback
    Resume,
    /// Stop the live wallpaper and restore the previous XFCE wallpaper
    Stop,
    /// Show what is playing and cache usage
    Status,
    /// Restore the last saved wallpaper (used at login)
    Restore,
    /// Restore the desktop and clear any stale session state
    Reset,
    /// Open the settings GUI window
    Ui {
        /// Optional wallpaper file to preselect
        file: Option<PathBuf>,
    },
    /// Manage cached, display-matched renditions
    Cache {
        #[command(subcommand)]
        sub: CacheCmd,
    },
    /// Check requirements and current state
    Doctor,
    /// Install autostart entry and application menu shortcut
    Install,
    /// Remove autostart entry and application menu shortcut
    Uninstall,
    #[command(hide = true)]
    Daemon,
}

#[derive(Args)]
struct SetArgs {
    /// Video, GIF or image file
    file: PathBuf,
    /// Preset: eco (24 fps, CRF 27), balanced (30 fps, CRF 23), smooth (60 fps, CRF 22)
    #[arg(long)]
    profile: Option<String>,
    /// Maximum playback frame rate (source fps and display refresh also cap it)
    #[arg(long)]
    fps: Option<u32>,
    /// H.264 quality, lower is better/larger (18-30 typical)
    #[arg(long)]
    crf: Option<u32>,
    /// cover = fill screen (crop), contain = fit with black bars
    #[arg(long)]
    fit: Option<String>,
    /// Darken the wallpaper, 0.0-0.6
    #[arg(long)]
    dim: Option<f64>,
}

#[derive(Subcommand)]
enum CacheCmd {
    /// List cached renditions
    List,
    /// Delete cached renditions except the one in use
    Clean,
    /// Print the cache directory
    Path,
}

fn main() {
    unsafe {
        libc::signal(libc::SIGPIPE, libc::SIG_DFL);
    }
    let cli = Cli::parse();
    let res = match cli.cmd {
        None => cmd_ui(None),
        Some(Cmd::Ui { file }) => cmd_ui(file),
        Some(Cmd::Set(a)) => cmd_set(a),
        Some(Cmd::Pause) => cmd_simple(Request::Pause),
        Some(Cmd::Resume) => cmd_simple(Request::Resume),
        Some(Cmd::Stop) => cmd_stop(),
        Some(Cmd::Status) => cmd_status(),
        Some(Cmd::Restore) => cmd_restore(),
        Some(Cmd::Reset) => cmd_reset(),
        Some(Cmd::Cache { sub }) => cmd_cache(sub),
        Some(Cmd::Doctor) => cmd_doctor(),
        Some(Cmd::Install) => cmd_install(),
        Some(Cmd::Uninstall) => cmd_uninstall(),
        Some(Cmd::Daemon) => daemon::run(),
    };
    if let Err(e) = res {
        eprintln!("error: {e:#}");
        std::process::exit(1);
    }
}

fn cmd_simple(req: Request) -> Result<()> {
    ipc::ensure_daemon()?;
    let resp = ipc::send_request(&req)?;
    if !resp.ok {
        bail!("{}", resp.error.unwrap_or_else(|| "request failed".into()));
    }
    if let Some(m) = resp.message {
        println!("{m}");
    }
    Ok(())
}

fn cmd_set(args: SetArgs) -> Result<()> {
    let cfg = config::load_config();
    let opts = PrepareOptions::from_sources(
        args.profile.as_deref(),
        args.fps,
        args.crf,
        args.fit.as_deref(),
        args.dim,
        &cfg,
    )?;
    let mon = monitor::detect_monitor()?;
    println!("Source  : {}", args.file.display());
    println!(
        "Display : {} ({}x{} @ {:.1} Hz)",
        mon.name, mon.width, mon.height, mon.refresh
    );
    println!(
        "Playback: {}x{} @ <= {} fps, H.264 CRF {}, fit {}",
        mon.width, mon.height, opts.fps_cap, opts.crf, opts.fit
    );

    let mut last_status = String::new();
    let res = prepare::prepare(&args.file, &opts, |p| match p {
        Progress::Status(s) => {
            last_status = s.clone();
            eprint!("\r{:<78}", s);
            let _ = std::io::stderr().flush();
        }
        Progress::Percent(pct) => {
            eprint!("\r{:<78}", format!("{} {:.0}%", last_status, pct));
            let _ = std::io::stderr().flush();
        }
    });
    eprintln!();
    let info = res?;
    let mb = fs::metadata(&info.rendition)
        .map(|m| m.len() as f64 / 1_048_576.0)
        .unwrap_or(0.0);
    if info.kind == "video" {
        println!(
            "Rendition: {} ({}x{} @ {:.2} fps, {:.1} MB)",
            info.rendition, info.width, info.height, info.fps, mb
        );
    } else {
        println!(
            "Rendition: {} ({}x{} image, {:.1} MB)",
            info.rendition, info.width, info.height, mb
        );
    }
    let _ = cache::evict(cfg.cache_max_mb, Some(Path::new(&info.rendition)));

    ipc::ensure_daemon()?;
    let resp = ipc::send_request(&Request::Play { wallpaper: info })?;
    if !resp.ok {
        bail!("{}", resp.error.unwrap_or_else(|| "could not start wallpaper".into()));
    }
    println!("Live wallpaper is on.  lwp pause | lwp resume | lwp stop | lwp status | lwp ui");
    Ok(())
}

fn cmd_stop() -> Result<()> {
    match ipc::send_request(&Request::Stop) {
        Ok(resp) => {
            if !resp.ok {
                bail!("{}", resp.error.unwrap_or_else(|| "stop failed".into()));
            }
            println!("{}", resp.message.unwrap_or_else(|| "Stopped.".into()));
        }
        Err(_) => {
            let st = state::load_state();
            let dirty = !st.saved_backdrop.is_empty()
                || st.runtime.active
                || st.last.is_some()
                || st.runtime.mpv_pid.is_some()
                || st.runtime.shim_pid.is_some();
            if !dirty {
                println!("Live wallpaper is not running.");
            } else {
                daemon::reset_stale_state(true)?;
                println!("Stopped and restored the desktop (daemon was not running).");
            }
        }
    }
    Ok(())
}

fn cmd_reset() -> Result<()> {
    if matches!(ipc::send_request(&Request::Ping), Ok(r) if r.ok) {
        let resp = ipc::send_request(&Request::Stop)?;
        if !resp.ok {
            bail!("{}", resp.error.unwrap_or_else(|| "reset failed".into()));
        }
    } else {
        daemon::reset_stale_state(true)?;
    }
    println!("Desktop restored and wallpaper state cleared.");
    Ok(())
}

fn cmd_restore() -> Result<()> {
    let st = state::load_state();
    let Some(last) = st.last.clone() else {
        println!("No saved wallpaper to restore.");
        return Ok(());
    };
    let mut wp = last;
    if !Path::new(&wp.rendition).is_file() {
        let src = PathBuf::from(&wp.source);
        if !src.is_file() {
            bail!("saved wallpaper source is missing: {}", src.display());
        }
        let opts = PrepareOptions::from_wallpaper(&wp)?;
        wp = prepare::prepare(&src, &opts, |_| {})?;
    }
    ipc::ensure_daemon()?;
    let resp = ipc::send_request(&Request::Play { wallpaper: wp })?;
    if !resp.ok {
        bail!("{}", resp.error.unwrap_or_else(|| "restore failed".into()));
    }
    println!("Restored live wallpaper.");
    Ok(())
}

fn cmd_status() -> Result<()> {
    match ipc::send_request(&Request::Status) {
        Ok(resp) if resp.ok => {
            if let Some(st) = resp.status {
                print_status(&st);
            }
        }
        _ => {
            let st = state::load_state();
            if !st.saved_backdrop.is_empty() || st.runtime.active {
                println!("Live wallpaper: daemon not running");
                println!("Stale desktop session detected — run `lwp reset` to restore your desktop.");
            } else if let Some(w) = &st.last {
                println!("Live wallpaper: stopped");
                println!("Last wallpaper : {}", w.source);
            } else {
                println!("Live wallpaper: stopped");
            }
        }
    }
    Ok(())
}

fn print_status(st: &StatusInfo) {
    if st.active {
        println!(
            "Live wallpaper : running{}",
            if st.paused { " (paused)" } else { "" }
        );
        println!("Type           : {}", st.kind.clone().unwrap_or_default());
        println!("Source         : {}", st.source.clone().unwrap_or_default());
        println!("Rendition      : {}", st.rendition.clone().unwrap_or_default());
        if st.fps > 0.0 {
            println!(
                "Playback       : {}x{} @ {:.2} fps (display-matched, 1:1 pixels)",
                st.width, st.height, st.fps
            );
        } else {
            println!("Playback       : {}x{} still image", st.width, st.height);
        }
        println!(
            "MPV pid        : {}",
            st.mpv_pid.map(|p| p.to_string()).unwrap_or_else(|| "-".into())
        );
        println!("Daemon pid     : {}", st.daemon_pid);
    } else {
        println!("Live wallpaper : stopped");
        if let Some(s) = &st.last_source {
            println!("Last wallpaper : {s}");
        }
    }
    println!(
        "Compositing    : {}",
        if st.compositing {
            "enabled"
        } else {
            "DISABLED (required for video wallpaper)"
        }
    );
    println!(
        "Cache          : {} file(s), {:.1} MB",
        st.cache_files,
        st.cache_bytes as f64 / 1_048_576.0
    );
}

fn cmd_cache(sub: CacheCmd) -> Result<()> {
    match sub {
        CacheCmd::List => {
            let mut items = cache::list_renditions();
            items.sort_by_key(|(_, _, t)| *t);
            let (n, bytes) = cache::total_size();
            for (p, size, _) in items {
                println!("{:>8.1} MB  {}", size as f64 / 1_048_576.0, p.display());
            }
            println!(
                "{} file(s), {:.1} MB total in {}",
                n,
                bytes as f64 / 1_048_576.0,
                paths::renditions_dir().display()
            );
        }
        CacheCmd::Clean => {
            let st = state::load_state();
            let keep = st.last.as_ref().map(|w| PathBuf::from(&w.rendition));
            let (n, freed) = cache::clean(keep.as_deref())?;
            println!("Removed {n} file(s), freed {:.1} MB.", freed as f64 / 1_048_576.0);
        }
        CacheCmd::Path => println!("{}", paths::renditions_dir().display()),
    }
    Ok(())
}

fn find_gui_bin() -> Result<PathBuf> {
    if let Some(p) = std::env::var_os("LWP_GUI_BIN") {
        let p = PathBuf::from(p);
        if p.is_file() {
            return Ok(p);
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if exe.file_name().map(|n| n == "lwp-gui").unwrap_or(false) {
            return Ok(exe);
        }
        if let Some(dir) = exe.parent() {
            let cand = dir.join("lwp-gui");
            if cand.is_file() {
                return Ok(cand);
            }
        }
    }
    sys::which("lwp-gui").context("`lwp-gui` not found; build/install it first (`make install`)")
}

fn cmd_ui(file: Option<PathBuf>) -> Result<()> {
    let gui = find_gui_bin()?;
    paths::ensure_dirs()?;
    let log_path = paths::cache_dir().join("gui.log");
    let log = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log_path)
        .with_context(|| format!("open {}", log_path.display()))?;
    let log_err = log.try_clone()?;
    let mut cmd = Command::new(&gui);
    if let Some(f) = file {
        cmd.arg(f);
    }
    cmd.stdin(Stdio::null())
        .stdout(Stdio::from(log))
        .stderr(Stdio::from(log_err));
    sys::detach(&mut cmd);
    cmd.spawn().with_context(|| format!("start {}", gui.display()))?;
    println!("Opened Live Wallpaper settings.");
    Ok(())
}

fn cmd_doctor() -> Result<()> {
    let mut critical_fail = false;
    {
        let mut report = |ok: bool, critical: bool, text: String| {
            println!(
                "[{}] {}",
                if ok {
                    "ok"
                } else if critical {
                    "!!"
                } else {
                    ".."
                },
                text
            );
            if !ok && critical {
                critical_fail = true;
            }
        };

        for tool in ["ffmpeg", "ffprobe", "mpv", "xrandr", "xfconf-query", "xfdesktop"] {
            match sys::which(tool) {
                Some(p) => report(true, true, format!("{tool}: {}", p.display())),
                None => report(false, true, format!("{tool}: MISSING (required)")),
            }
        }
        match paths::shim_path() {
            Some(p) => report(true, true, format!("xfdesktop shim: {}", p.display())),
            None => report(false, true, "xfdesktop shim: not found (run `make install`)".into()),
        }
        let comp = xfce::compositing_enabled();
        report(
            comp,
            true,
            if comp {
                "XFWM compositing: enabled".into()
            } else {
                "XFWM compositing: disabled (required for video; enable in Window Manager Tweaks → Compositor)".into()
            },
        );
        match monitor::detect_monitor() {
            Ok(m) => report(
                true,
                true,
                format!(
                    "display: {} ({}x{} @ {:.1} Hz)",
                    m.name, m.width, m.height, m.refresh
                ),
            ),
            Err(e) => report(false, true, format!("display: {e:#}")),
        }
        let vaapi = Path::new("/dev/dri/renderD128").exists();
        report(
            vaapi,
            false,
            if vaapi {
                "VA-API render node: /dev/dri/renderD128 present".into()
            } else {
                "VA-API render node: /dev/dri/renderD128 missing (software decode fallback may be needed)".into()
            },
        );
        match paths::ensure_dirs() {
            Ok(()) => report(
                true,
                true,
                format!("cache dir: {} ({} file(s))", paths::cache_dir().display(), cache::total_size().0),
            ),
            Err(e) => report(false, true, format!("cache dir: {e}")),
        }
        match ipc::send_request(&Request::Status) {
            Ok(resp) if resp.ok => {
                let st = resp.status.unwrap_or_default();
                report(
                    true,
                    false,
                    format!(
                        "daemon: running (pid {}), wallpaper {}",
                        st.daemon_pid,
                        if st.active { "active" } else { "idle" }
                    ),
                );
            }
            _ => report(true, false, "daemon: not running (starts on demand)".into()),
        }
        let st = state::load_state();
        if !st.saved_backdrop.is_empty() && !matches!(ipc::send_request(&Request::Ping), Ok(r) if r.ok) {
            report(
                false,
                false,
                "stale desktop session in state.json — run `lwp reset` to restore your desktop".into(),
            );
        }
        if let Some(ver) = xfdesktop_version() {
            report(true, false, format!("xfdesktop: {ver}"));
        }
    }
    if critical_fail {
        bail!("some required checks failed");
    }
    Ok(())
}

fn xfdesktop_version() -> Option<String> {
    let out = Command::new("xfdesktop").arg("--version").output().ok()?;
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let line = text.lines().map(str::trim).find(|l| l.starts_with("This is xfdesktop"))?;
    Some(line.to_string())
}

fn quote_path(p: &Path) -> String {
    let s = p.display().to_string();
    if s.contains(' ') || s.contains('"') {
        format!("\"{}\"", s.replace('"', "\\\""))
    } else {
        s
    }
}

fn autostart_path() -> PathBuf {
    paths::home().join(".config/autostart/live-wallpaper.desktop")
}

fn app_entry_path() -> PathBuf {
    paths::home().join(".local/share/applications/lwp.desktop")
}

fn write_executable(path: &Path, contents: &str, mode: u32) -> Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).with_context(|| format!("create {}", dir.display()))?;
    }
    fs::write(path, contents).with_context(|| format!("write {}", path.display()))?;
    fs::set_permissions(path, fs::Permissions::from_mode(mode))?;
    Ok(())
}

fn cmd_install() -> Result<()> {
    let exe = std::env::current_exe().context("determine lwp binary path")?;
    let gui = find_gui_bin().unwrap_or_else(|_| exe.parent().map(|d| d.join("lwp-gui")).unwrap_or_else(|| PathBuf::from("lwp-gui")));

    let autostart = format!(
        "[Desktop Entry]\nType=Application\nName=Live Wallpaper (restore)\nComment=Restore the lightweight live wallpaper\nExec={} restore\nTerminal=false\nNoDisplay=true\nX-GNOME-Autostart-enabled=true\nOnlyShowIn=XFCE;\n",
        quote_path(&exe)
    );
    write_executable(&autostart_path(), &autostart, 0o644)?;

    let entry = format!(
        "[Desktop Entry]\nType=Application\nName=Live Wallpaper\nComment=Lightweight live wallpaper for XFCE\nExec={} ui\nIcon=preferences-desktop-wallpaper\nTerminal=false\nStartupNotify=true\nCategories=Settings;Utility;\n",
        quote_path(&exe)
    );
    write_executable(&app_entry_path(), &entry, 0o644)?;

    println!("Installed autostart entry: {}", autostart_path().display());
    println!("Installed app menu entry : {}", app_entry_path().display());
    println!("GUI binary               : {}", gui.display());
    Ok(())
}

fn cmd_uninstall() -> Result<()> {
    for p in [autostart_path(), app_entry_path()] {
        if p.exists() {
            fs::remove_file(&p).with_context(|| format!("remove {}", p.display()))?;
            println!("Removed {}", p.display());
        }
    }
    Ok(())
}
