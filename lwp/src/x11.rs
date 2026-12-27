use anyhow::{Context, Result};
use x11rb::connection::Connection;
use x11rb::protocol::xproto::*;
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

use crate::monitor::MonitorInfo;

/// A managed fullscreen X11 window of type DESKTOP that hosts mpv's video output.
pub struct DesktopWindow {
    conn: RustConnection,
    pub win: Window,
    pub width: u32,
    pub height: u32,
}

fn intern(conn: &RustConnection, name: &str) -> Result<Atom> {
    Ok(conn.intern_atom(false, name.as_bytes())?.reply()?.atom)
}

impl DesktopWindow {
    pub fn create(mon: &MonitorInfo) -> Result<Self> {
        let (conn, screen_num) = x11rb::connect(None).context("cannot connect to X11 display")?;
        let root = conn.setup().roots[screen_num].root;
        let win = conn.generate_id()?;
        conn.create_window(
            x11rb::COPY_FROM_PARENT as u8,
            win,
            root,
            mon.x as i16,
            mon.y as i16,
            mon.width as u16,
            mon.height as u16,
            0,
            WindowClass::INPUT_OUTPUT,
            x11rb::COPY_FROM_PARENT as u32,
            &CreateWindowAux::new().background_pixel(0),
        )?;

        let atom_type = intern(&conn, "_NET_WM_WINDOW_TYPE")?;
        let atom_desktop = intern(&conn, "_NET_WM_WINDOW_TYPE_DESKTOP")?;
        conn.change_property32(PropMode::REPLACE, win, atom_type, AtomEnum::ATOM, &[atom_desktop])?;

        let atom_state = intern(&conn, "_NET_WM_STATE")?;
        let sticky = intern(&conn, "_NET_WM_STATE_STICKY")?;
        let skip_taskbar = intern(&conn, "_NET_WM_STATE_SKIP_TASKBAR")?;
        let skip_pager = intern(&conn, "_NET_WM_STATE_SKIP_PAGER")?;
        conn.change_property32(
            PropMode::REPLACE,
            win,
            atom_state,
            AtomEnum::ATOM,
            &[sticky, skip_taskbar, skip_pager],
        )?;

        let atom_desktop_num = intern(&conn, "_NET_WM_DESKTOP")?;
        conn.change_property32(
            PropMode::REPLACE,
            win,
            atom_desktop_num,
            AtomEnum::CARDINAL,
            &[0xFFFF_FFFF],
        )?;

        let atom_pid = intern(&conn, "_NET_WM_PID")?;
        conn.change_property32(
            PropMode::REPLACE,
            win,
            atom_pid,
            AtomEnum::CARDINAL,
            &[std::process::id()],
        )?;

        let atom_utf8 = intern(&conn, "UTF8_STRING")?;
        let atom_name = intern(&conn, "_NET_WM_NAME")?;
        conn.change_property8(PropMode::REPLACE, win, atom_name, atom_utf8, b"lwp-wallpaper")?;
        conn.change_property8(PropMode::REPLACE, win, AtomEnum::WM_NAME, AtomEnum::STRING, b"lwp-wallpaper")?;
        conn.change_property8(
            PropMode::REPLACE,
            win,
            AtomEnum::WM_CLASS,
            AtomEnum::STRING,
            b"lwp-wallpaper\0Lwp-wallpaper\0",
        )?;

        conn.map_window(win)?;
        conn.flush()?;
        // Give xfwm4 a moment to place/reparent the window before mpv attaches.
        std::thread::sleep(std::time::Duration::from_millis(250));
        Ok(Self {
            conn,
            win,
            width: mon.width,
            height: mon.height,
        })
    }
}

impl Drop for DesktopWindow {
    fn drop(&mut self) {
        let _ = self.conn.destroy_window(self.win);
        let _ = self.conn.flush();
    }
}
