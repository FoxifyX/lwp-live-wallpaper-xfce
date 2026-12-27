use crate::config::{self, Config};
use crate::ipc::{Request, Response, StatusInfo};
use crate::monitor::MonitorInfo;
use crate::paths;
use crate::state::{self, Runtime, State, WallpaperInfo};
use crate::x11::DesktopWindow;
use crate::{cache, mpv, sys, xfce};
use anyhow::{bail, Context, Result};
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::Child;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

pub fn run() -> Result<()> {
    paths::ensure_dirs()?;
    let stop = Arc::new(AtomicBool::new(false));
    for sig in [
        signal_hook::consts::SIGTERM,
        signal_hook::consts::SIGINT,
        signal_hook::consts::SIGHUP,
    ] {
        signal_hook::flag::register(sig, stop.clone())?;
    }

    let sock = paths::socket_path();
    let _ = fs::remove_file(&sock);
    let listener = UnixListener::bind(&sock).with_context(|| format!("bind {}", sock.display()))?;
    listener.set_nonblocking(true)?;

    let mut daemon = Daemon::new()?;
    eprintln!("[lwp] daemon started (pid {})", std::process::id());
    while !stop.load(Ordering::Relaxed) {
        daemon.reap();
        match listener.accept() {
            Ok((stream, _)) => {
                if let Err(e) = daemon.handle(stream) {
                    eprintln!("[lwp] request error: {e:#}");
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(40));
            }
            Err(e) => {
                eprintln!("[lwp] accept error: {e}");
                std::thread::sleep(Duration::from_millis(100));
            }
        }
    }
    let _ = fs::remove_file(&sock);
    daemon.shutdown();
    eprintln!("[lwp] daemon stopped");
    Ok(())
}

struct Daemon {
    cfg: Config,
    state: State,
    window: Option<DesktopWindow>,
    mpv: Option<Child>,
    xfdesktop: Option<Child>,
    shim_active: bool,
}

impl Daemon {
    fn new() -> Result<Self> {
        let cfg = config::load_config();
        let state = state::load_state();
        let mut d = Self {
            cfg,
            state,
            window: None,
            mpv: None,
            xfdesktop: None,
            shim_active: false,
        };
        d.recover_stale();
        Ok(d)
    }

    fn anything_active(&self) -> bool {
        self.state.runtime.active
            || !self.state.saved_backdrop.is_empty()
            || self.window.is_some()
            || self.mpv.is_some()
            || self.shim_active
    }

    /// Clean up after an unclean daemon exit (crash / killed) before serving requests.
    fn recover_stale(&mut self) {
        let stale = !self.state.saved_backdrop.is_empty()
            || self.state.runtime.active
            || self.state.runtime.mpv_pid.is_some()
            || self.state.runtime.shim_pid.is_some();
        if !stale {
            return;
        }
        eprintln!("[lwp] cleaning up stale desktop session from a previous run");
        if let Some(pid) = self.state.runtime.mpv_pid {
            if sys::proc_comm(pid).as_deref() == Some("mpv") {
                sys::terminate_pid(pid, Duration::from_millis(800));
            }
        }
        if let Some(pid) = self.state.runtime.shim_pid {
            if sys::proc_comm(pid).as_deref() == Some("xfdesktop") {
                sys::terminate_pid(pid, Duration::from_millis(800));
            }
        }
        if !self.state.saved_backdrop.is_empty() {
            if let Err(e) = xfce::restore_backdrop(&self.state.saved_backdrop) {
                eprintln!("[lwp] restore error: {e:#}");
            }
        }
        xfce::kill_all_xfdesktop(Duration::from_millis(1500));
        match xfce::spawn_xfdesktop(None) {
            Ok(c) => self.xfdesktop = Some(c),
            Err(e) => eprintln!("[lwp] could not start xfdesktop: {e:#}"),
        }
        std::thread::sleep(Duration::from_millis(450));
        self.state.saved_backdrop.clear();
        self.state.runtime = Runtime::default();
        let _ = state::save_state(&self.state);
    }

    fn reap(&mut self) {
        let mut changed = false;
        let xf_exited = self
            .xfdesktop
            .as_mut()
            .map(|c| matches!(c.try_wait(), Ok(Some(_))))
            .unwrap_or(false);
        if xf_exited {
            self.xfdesktop = None;
        }
        let mpv_exited = self
            .mpv
            .as_mut()
            .map(|c| matches!(c.try_wait(), Ok(Some(_))))
            .unwrap_or(false);
        if mpv_exited {
            self.mpv = None;
            if self.state.runtime.mpv_pid.is_some() {
                self.state.runtime.mpv_pid = None;
                changed = true;
            }
        }
        if changed {
            let _ = state::save_state(&self.state);
        }
    }

    fn handle(&mut self, mut stream: UnixStream) -> Result<()> {
        stream.set_read_timeout(Some(Duration::from_secs(10)))?;
        stream.set_write_timeout(Some(Duration::from_secs(10)))?;
        let mut reader = BufReader::new(stream.try_clone()?);
        let mut line = String::new();
        reader.read_line(&mut line)?;
        if line.trim().is_empty() {
            return Ok(());
        }
        let req: Request = serde_json::from_str(line.trim()).context("invalid request JSON")?;
        let resp = self.dispatch(req);
        let mut out = serde_json::to_string(&resp)?;
        out.push('\n');
        stream.write_all(out.as_bytes())?;
        stream.flush()?;
        Ok(())
    }

    fn dispatch(&mut self, req: Request) -> Response {
        match req {
            Request::Ping => Response::ok(),
            Request::Play { wallpaper } => match self.play(wallpaper) {
                Ok(msg) => Response {
                    ok: true,
                    message: Some(msg),
                    status: Some(self.status_info()),
                    ..Default::default()
                },
                Err(e) => {
                    let msg = format!("{e:#}");
                    eprintln!("[lwp] play failed: {msg}");
                    if self.anything_active() {
                        if let Err(e2) = self.stop_internal(true) {
                            eprintln!("[lwp] cleanup after failed play: {e2:#}");
                        }
                    }
                    Response {
                        ok: false,
                        error: Some(msg),
                        status: Some(self.status_info()),
                        ..Default::default()
                    }
                }
            },
            Request::Pause => self.pause_response(true),
            Request::Resume => self.pause_response(false),
            Request::Stop => {
                let was_active = self.anything_active();
                match self.stop_internal(true) {
                Ok(()) => Response {
                    ok: true,
                    message: Some(
                        if was_active {
                            "Live wallpaper stopped; previous XFCE wallpaper restored."
                        } else {
                            "Live wallpaper is not running."
                        }
                        .into(),
                    ),
                    status: Some(self.status_info()),
                    ..Default::default()
                },
                Err(e) => Response {
                    ok: false,
                    error: Some(format!("{e:#}")),
                    status: Some(self.status_info()),
                    ..Default::default()
                },
                }
            }
            Request::Status => Response {
                ok: true,
                status: Some(self.status_info()),
                ..Default::default()
            },
            Request::Shutdown => {
                self.shutdown();
                std::process::exit(0);
            }
        }
    }

    fn pause_response(&mut self, paused: bool) -> Response {
        match self.set_paused(paused) {
            Ok(msg) => Response {
                ok: true,
                message: Some(msg),
                status: Some(self.status_info()),
                ..Default::default()
            },
            Err(e) => Response {
                ok: false,
                error: Some(format!("{e:#}")),
                status: Some(self.status_info()),
                ..Default::default()
            },
        }
    }

    fn set_paused(&mut self, paused: bool) -> Result<String> {
        if !self.state.runtime.active || self.state.runtime.kind.as_deref() != Some("video") {
            return Ok(if paused {
                "Nothing to pause (no video wallpaper is playing).".into()
            } else {
                "Nothing to resume.".into()
            });
        }
        let alive = self
            .mpv
            .as_mut()
            .map(|c| matches!(c.try_wait(), Ok(None)))
            .unwrap_or(false);
        if !alive {
            bail!("mpv is not running");
        }
        mpv::set_pause(&paths::mpv_socket_path(), paused)?;
        self.state.runtime.paused = paused;
        state::save_state(&self.state)?;
        Ok(if paused { "Paused.".into() } else { "Resumed.".into() })
    }

    fn play(&mut self, wp: WallpaperInfo) -> Result<String> {
        if !Path::new(&wp.rendition).is_file() {
            bail!("cached rendition not found: {}", wp.rendition);
        }
        match wp.kind.as_str() {
            "video" => {
                if !xfce::compositing_enabled() {
                    bail!("XFWM compositing is disabled; enable it in Settings → Window Manager Tweaks → Compositor");
                }
            }
            "image" => {}
            other => bail!("unknown wallpaper kind `{other}`"),
        }
        if !crate::sys::command_exists("xfdesktop") {
            bail!("`xfdesktop` was not found in PATH; this app targets XFCE sessions");
        }
        if self.state.saved_backdrop.is_empty() {
            let saved = xfce::capture_backdrop()?;
            if saved.is_empty() {
                eprintln!("[lwp] warning: no XFCE backdrop xfconf settings were captured");
            }
            self.state.saved_backdrop = saved;
            state::save_state(&self.state)?;
        }
        if wp.kind == "video" {
            self.play_video(&wp)?;
        } else {
            self.play_image(&wp)?;
        }
        self.state.last = Some(wp.clone());
        self.state.runtime.active = true;
        self.state.runtime.kind = Some(wp.kind.clone());
        state::save_state(&self.state)?;
        let what = if wp.kind == "video" {
            format!("video {}x{} @ {:.0} fps", wp.width, wp.height, wp.fps)
        } else {
            format!("image {}x{}", wp.width, wp.height)
        };
        Ok(format!("Playing {} ({what})", wp.source))
    }

    fn play_video(&mut self, wp: &WallpaperInfo) -> Result<()> {
        xfce::apply_video_transparent(&self.state.saved_backdrop)?;

        let need_window = match &self.window {
            Some(w) => w.width != wp.width || w.height != wp.height,
            None => true,
        };
        let mut recreated = false;
        if need_window {
            if self.window.is_some() {
                self.stop_video_parts();
            }
            let mon = MonitorInfo {
                name: "lwp".into(),
                width: wp.width,
                height: wp.height,
                refresh: 60.0,
                x: 0,
                y: 0,
            };
            self.window = Some(DesktopWindow::create(&mon)?);
            recreated = true;
        }
        let win_id = self.window.as_ref().expect("window exists").win;

        // xfdesktop must be (re)started after the host window is mapped so that it
        // stacks above the video window while both are DESKTOP-layer windows.
        let xf_alive = self
            .xfdesktop
            .as_mut()
            .map(|c| matches!(c.try_wait(), Ok(None)))
            .unwrap_or(false);
        if !self.shim_active || !xf_alive || recreated {
            if let Some(mut c) = self.xfdesktop.take() {
                let _ = c.kill();
                let _ = c.wait();
            }
            xfce::kill_all_xfdesktop(Duration::from_millis(1500));
            let shim = paths::shim_path()
                .context("xfdesktop shim library not found; run `make install` first")?;
            let child = xfce::spawn_xfdesktop(Some(&shim))?;
            self.state.runtime.shim_pid = Some(child.id());
            self.xfdesktop = Some(child);
            self.shim_active = true;
            std::thread::sleep(Duration::from_millis(700));
        }

        let sock = paths::mpv_socket_path();
        let rend = PathBuf::from(&wp.rendition);
        let mpv_alive = self
            .mpv
            .as_mut()
            .map(|c| matches!(c.try_wait(), Ok(None)))
            .unwrap_or(false);
        if mpv_alive && sock.exists() {
            mpv::loadfile(&sock, &rend).context("tell mpv to play the new rendition")?;
            mpv::set_pause(&sock, false).context("resume mpv")?;
            self.state.runtime.mpv_pid = self.mpv.as_ref().map(|c| c.id());
            self.state.runtime.paused = false;
        } else {
            if let Some(mut c) = self.mpv.take() {
                let _ = c.kill();
                let _ = c.wait();
            }
            let child = mpv::spawn(
                win_id,
                &rend,
                &sock,
                &paths::mpv_log_path(),
                &self.cfg.hwdec,
            )?;
            self.state.runtime.mpv_pid = Some(child.id());
            self.state.runtime.paused = false;
            self.mpv = Some(child);
            mpv::wait_ready(self.mpv.as_mut().unwrap(), &sock, Duration::from_secs(5))?;
        }
        self.state.runtime.window_id = Some(win_id);
        Ok(())
    }

    fn play_image(&mut self, wp: &WallpaperInfo) -> Result<()> {
        self.stop_video_parts();
        let xf_alive = self
            .xfdesktop
            .as_mut()
            .map(|c| matches!(c.try_wait(), Ok(None)))
            .unwrap_or(false);
        if self.shim_active || !xf_alive {
            self.restart_plain_xfdesktop()?;
        }
        xfce::apply_image_backdrop(&self.state.saved_backdrop, &wp.rendition)?;
        std::thread::sleep(Duration::from_millis(300));
        self.state.runtime.mpv_pid = None;
        self.state.runtime.window_id = None;
        self.state.runtime.shim_pid = None;
        self.state.runtime.paused = false;
        Ok(())
    }

    fn stop_video_parts(&mut self) {
        let sock = paths::mpv_socket_path();
        if self.mpv.is_some() {
            let _ = mpv::quit(&sock);
            if let Some(mut c) = self.mpv.take() {
                for _ in 0..24 {
                    if let Ok(Some(_)) = c.try_wait() {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(25));
                }
                let _ = c.kill();
                let _ = c.wait();
            }
        }
        let _ = fs::remove_file(&sock);
        if let Some(w) = self.window.take() {
            drop(w);
            std::thread::sleep(Duration::from_millis(80));
        }
    }

    fn restart_plain_xfdesktop(&mut self) -> Result<()> {
        if let Some(mut c) = self.xfdesktop.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
        xfce::kill_all_xfdesktop(Duration::from_millis(1500));
        let child = xfce::spawn_xfdesktop(None)?;
        self.xfdesktop = Some(child);
        self.shim_active = false;
        std::thread::sleep(Duration::from_millis(500));
        Ok(())
    }

    fn stop_internal(&mut self, clear_last: bool) -> Result<()> {
        if !self.anything_active() {
            if clear_last && self.state.last.is_some() {
                self.state.last = None;
                state::save_state(&self.state)?;
            }
            return Ok(());
        }
        self.stop_video_parts();
        if let Some(mut c) = self.xfdesktop.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
        xfce::kill_all_xfdesktop(Duration::from_millis(1500));

        let mut deferred_err: Option<anyhow::Error> = None;
        if !self.state.saved_backdrop.is_empty() {
            if let Err(e) = xfce::restore_backdrop(&self.state.saved_backdrop) {
                deferred_err = Some(e);
            }
        }
        match xfce::spawn_xfdesktop(None) {
            Ok(c) => self.xfdesktop = Some(c),
            Err(e) => {
                if deferred_err.is_none() {
                    deferred_err = Some(e);
                } else {
                    eprintln!("[lwp] xfdesktop restart error: {e:#}");
                }
            }
        }
        std::thread::sleep(Duration::from_millis(500));
        self.shim_active = false;
        self.state.saved_backdrop.clear();
        self.state.runtime = Runtime::default();
        if clear_last {
            self.state.last = None;
        }
        state::save_state(&self.state)?;
        match deferred_err {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }

    fn status_info(&self) -> StatusInfo {
        let (files, bytes) = cache::total_size();
        let active = self.state.runtime.active && self.state.last.is_some();
        let wp = self.state.last.as_ref();
        StatusInfo {
            active,
            kind: if active { self.state.runtime.kind.clone() } else { None },
            paused: active && self.state.runtime.paused,
            source: if active { wp.map(|w| w.source.clone()) } else { None },
            rendition: if active { wp.map(|w| w.rendition.clone()) } else { None },
            width: if active { wp.map(|w| w.width).unwrap_or(0) } else { 0 },
            height: if active { wp.map(|w| w.height).unwrap_or(0) } else { 0 },
            fps: if active { wp.map(|w| w.fps).unwrap_or(0.0) } else { 0.0 },
            mpv_pid: if active { self.state.runtime.mpv_pid } else { None },
            shim_pid: if active { self.state.runtime.shim_pid } else { None },
            daemon_pid: std::process::id(),
            compositing: xfce::compositing_enabled(),
            cache_files: files,
            cache_bytes: bytes,
            last_source: wp.map(|w| w.source.clone()),
            message: None,
        }
    }

    fn shutdown(&mut self) {
        if self.anything_active() {
            if let Err(e) = self.stop_internal(false) {
                eprintln!("[lwp] shutdown cleanup error: {e:#}");
            }
        } else {
            // Leave the normal xfdesktop running; just detach our handle.
            drop(self.xfdesktop.take());
        }
    }
}

/// Restore the desktop without a running daemon (used by `lwp stop`/`lwp reset`
/// if the daemon is gone but state.json still describes an active session).
pub fn reset_stale_state(clear_last: bool) -> Result<()> {
    let mut st = state::load_state();
    let mut desktop_touched = false;
    if let Some(pid) = st.runtime.mpv_pid {
        if sys::proc_comm(pid).as_deref() == Some("mpv") {
            sys::terminate_pid(pid, Duration::from_millis(800));
            desktop_touched = true;
        }
    }
    if let Some(pid) = st.runtime.shim_pid {
        if sys::proc_comm(pid).as_deref() == Some("xfdesktop") {
            sys::terminate_pid(pid, Duration::from_millis(800));
            desktop_touched = true;
        }
    }
    if !st.saved_backdrop.is_empty() {
        xfce::restore_backdrop(&st.saved_backdrop)?;
        desktop_touched = true;
    }
    if desktop_touched || st.runtime.active || !xfce::xfdesktop_running() {
        xfce::kill_all_xfdesktop(Duration::from_millis(1500));
        let _child = xfce::spawn_xfdesktop(None)?;
        std::thread::sleep(Duration::from_millis(450));
    }
    st.saved_backdrop.clear();
    st.runtime = Runtime::default();
    if clear_last {
        st.last = None;
    }
    state::save_state(&st)?;
    Ok(())
}
