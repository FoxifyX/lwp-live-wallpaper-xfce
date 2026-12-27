# lwp — Lightweight Live Wallpaper for XFCE

Play any high-resolution video, GIF or still image as your XFCE desktop wallpaper **without burning CPU, GPU or RAM** scaling 4K footage every frame on an older laptop.

`lwp` pre-renders your source video **once** to your exact screen resolution, caches it, and plays only that tiny display-matched copy on the XFCE desktop layer with hardware decoding where available.

---

## ✨ Features

- 🎞️ **Video wallpapers** — MP4, MKV, WebM, MOV, AVI and anything else `ffmpeg` can decode
- 🖼️ **Still images & GIFs** — `jpg`, `jpeg`, `png`, `bmp`, `tif`, `tiff`, `webp`, GIF
- ⚡ **Low resource usage** — source video is rendered once to exact screen size; only the small 1:1 copy plays
- 🧠 **Content-addressed cache** — renditions are hashed by source + options in `~/.cache/live-wallpaper/renditions/`, reused across restarts and automatically evicted above a configurable limit
- 🖥️ **Hardware decoding** — plays through `mpv` with VA-API where available
- 🎛️ **Quality presets** — `eco` (24 fps, CRF 27), `balanced` (30 fps, CRF 23, default), `smooth` (60 fps, CRF 22)
- 🔧 **Fine-grained control** — max FPS, CRF quality, `cover` (crop to fill) or `contain` (letterbox), wallpaper dimming (0.0–0.6)
- 🖥️ **Monitor-aware** — detects primary monitor resolution and refresh rate via `xrandr`
- 🪟 **GTK3 settings GUI** — file chooser, presets, sliders, live status, progress bar, Apply / Pause / Resume / Stop / Clear cache
- 💻 **Full CLI** — scriptable equivalent of every GUI action
- 🔄 **Autostart** — restores the last wallpaper automatically at login
- 📋 **Application menu entry** — **Live Wallpaper** under Settings/Utility
- 🧩 **Proper desktop integration** — keeps XFCE desktop icons, right-click menu and panel working; transparent `xfdesktop` through a tiny `LD_PRELOAD` shim while the video plays
- ⏯️ **Pause / resume** video playback
- 🩺 **Built-in diagnostics** — `lwp doctor` checks dependencies, shim, compositing, VA-API, stale state and daemon status
- ♻️ **Safe cleanup** — Stop / Reset restores your previous XFCE wallpaper and repairs stale sessions after crashes or power loss

---

## 📋 Requirements

- X11 session with **XFCE 4** (tested on Debian 13, XFCE 4.20, xfdesktop 4.20.1)
- **XFWM compositing enabled** — Window Manager Tweaks → Compositor (required for video wallpapers; still images work without it)
- Runtime tools: `ffmpeg`, `ffprobe`, `mpv`, `xrandr`, `xfconf-query`, `xfdesktop`
- Build tools: Rust toolchain (`cargo`, `rustc`), C compiler, `pkg-config`, GTK 3 development headers

> **Note:** v1 supports **X11 + XFCE only** and a **single monitor** (primary monitor detected via `xrandr`).

---

## 📥 Download & Install

### 1. Install system dependencies

**Debian / Ubuntu / Linux Mint:**

```sh
sudo apt update
sudo apt install ffmpeg mpv x11-xserver-utils xfconf xfdesktop4 \
    build-essential pkg-config libgtk-3-dev git curl
```

**Arch Linux:**

```sh
sudo pacman -S ffmpeg mpv xorg-xrandr xfconf xfdesktop \
    base-devel pkg-config gtk3 git curl
```

**Fedora:**

```sh
sudo dnf install ffmpeg mpv xrandr xfconf xfdesktop \
    gcc pkgconf-pkg-config gtk3-devel git curl
```

Install Rust if you don't already have it:

```sh
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
source "$HOME/.cargo/env"
```

### 2. Download the source

Clone the repository (replace with your repository URL):

```sh
git clone https://github.com/FoxifyX/lwp-live-wallpaper-xfce.git
cd <your-repo>/Live-Wallpaper
```

Or download the ZIP from GitHub (**Code → Download ZIP**), extract it and open the `Live-Wallpaper` folder.

### 3. Build and install

```sh
make            # builds lwp, lwp-gui and the xfdesktop shim (release)
make install    # installs to ~/.local + app menu entry + autostart
```

`make install` places:

| Path | Purpose |
| --- | --- |
| `~/.local/bin/lwp` | CLI + daemon |
| `~/.local/bin/lwp-gui` | GTK3 settings GUI |
| `~/.local/lib/live-wallpaper/liblwp-xfdesktop-shim.so` | Transparent xfdesktop shim |
| `~/.local/share/applications/lwp.desktop` | Menu entry: **Live Wallpaper** |
| `~/.config/autostart/live-wallpaper.desktop` | Restores wallpaper at login |

Make sure `~/.local/bin` is in your `PATH` (most desktops already include it).

### 4. Verify the installation

```sh
lwp doctor
```

This checks for missing tools, the shim, compositing, VA-API, stale state and daemon status.

### Uninstall

```sh
make uninstall
```

> Removes `lwp`, `lwp-gui`, the shim and the desktop/autostart entries. Cache and config remain in `~/.cache/live-wallpaper` and `~/.config/live-wallpaper` — delete those manually if desired.

---

## 🚀 Quick Start

### Use the GUI

- Open **Live Wallpaper** from the application menu, or run:

```sh
lwp ui
```

Pick a video, GIF or image, choose options and press **Apply**.

### Use the CLI

```sh
lwp set ~/Videos/wallpaper.mp4                  # prepare + play
lwp set wallpaper.mp4 --profile eco             # lighter: 24 fps, CRF 27
lwp set wallpaper.mp4 --profile smooth          # smoother: 60 fps, CRF 22
lwp set photo.jpg                               # still image as XFCE wallpaper
lwp pause                                       # pause playback
lwp resume                                      # resume playback
lwp stop                                        # stop and restore previous wallpaper
lwp status                                      # current wallpaper + cache usage
lwp reset                                       # restore desktop and clear stale state
lwp cache list | lwp cache clean | lwp cache path
lwp doctor                                      # health check
```

---

## 🛠️ CLI Reference

```text
lwp                                 Open the settings GUI
lwp ui [file]                       Open the GUI, optionally preselecting a file
lwp set <file> [options]            Prepare and start a video, GIF or still image
lwp pause | lwp resume              Pause / resume video playback
lwp stop                            Stop and restore the previous XFCE wallpaper
lwp status                          Show what is playing and cache usage
lwp restore                         Restart the last saved wallpaper (used at login)
lwp reset                           Restore the desktop and clear stale state
lwp cache list|clean|path           Manage cached renditions
lwp doctor                          Check dependencies and current state
lwp install | lwp uninstall         Add/remove autostart and menu entries
```

### Options for `lwp set`

| Option | Values | Description |
| --- | --- | --- |
| `--profile` | `eco` \| `balanced` \| `smooth` | Preset for max FPS and CRF (default `balanced`) |
| `--fps N` | integer | Cap playback FPS (also capped by source FPS and display refresh) |
| `--crf N` | integer | H.264 quality; lower is better/larger (default `23`) |
| `--fit` | `cover` \| `contain` | Fill screen with cropping, or fit with black bars |
| `--dim` | `0.0`–`0.6` | Darken the wallpaper |

Profiles:

- **eco** — 24 fps, CRF 27 (lowest CPU/disk)
- **balanced** — 30 fps, CRF 23 (default)
- **smooth** — 60 fps, CRF 22 (highest quality)

---

## 🖥️ GUI

The GTK3 GUI exposes everything the CLI does:

- File chooser for video, GIF or image
- Preset selector, max FPS, CRF, fit mode and dim slider
- **Apply**, **Pause/Resume**, **Stop**, **Clear cache** buttons
- Live status text and preparation progress bar

Launch it with `lwp ui` or the **Live Wallpaper** menu entry.

---

## ⚙️ How It Works

1. **Preparation** (`prepare.rs`) — hashes the source file plus options, then renders a cached rendition with `ffmpeg` (only if it doesn't exist yet) using the detected monitor size and refresh rate. Video becomes an exact-screen H.264 file; images become a scaled JPEG.
2. **Daemon** (`daemon.rs`) — runs in the background and receives requests over a Unix socket in `$XDG_RUNTIME_DIR/live-wallpaper/`.
   - Saves current `xfce4-desktop` backdrop settings to `~/.config/live-wallpaper/state.json`.
   - Creates a managed full-screen X11 window of type `_NET_WM_WINDOW_TYPE_DESKTOP` under `xfdesktop`, and attaches `mpv` to it (`--wid`, `--video-unscaled=yes`, `--hwdec=vaapi`).
   - Restarts `xfdesktop` with a small `LD_PRELOAD` shim enabling an RGBA visual on its desktop window, so the video shows through while icons, right-click menu and stacking remain normal XFCE behavior.
3. **Still images** skip `mpv` and the shim — the cached JPEG is set as the regular XFCE wallpaper.
4. **Stop / reset / shutdown** — kills the video window and `mpv`, restores saved `xfce4-desktop` properties and restarts plain `xfdesktop`. Stale sessions after crashes are repaired automatically or with `lwp reset`.

### xfdesktop shim note

Stock xfdesktop 4.20 does not use an ARGB visual for its desktop window, so a transparent `color-style` alone does not reveal a window underneath. The shim intercepts `gtk_window_set_type_hint` and, for `GDK_WINDOW_TYPE_HINT_DESKTOP`, enables `gdk_screen_get_rgba_visual` + `gtk_widget_set_app_paintable(TRUE)` without changing the window type. The desktop stays a proper bottom-layer desktop window with icons and menu intact, and the video behind it shows through transparent areas.

---

## 📁 Files & Paths

| Path | Purpose |
| --- | --- |
| `~/.config/live-wallpaper/config.toml` | Default profile/fit/dim settings |
| `~/.config/live-wallpaper/state.json` | Saved XFCE backdrop values and session state |
| `~/.cache/live-wallpaper/renditions/` | Cached display-matched renditions |
| `~/.cache/live-wallpaper/{daemon,mpv,ffmpeg,gui}.log` | Logs |
| `$XDG_RUNTIME_DIR/live-wallpaper/{daemon,mpv}.sock` | Control sockets |

---

## 🩹 Troubleshooting

- **Black screen or no video** — ensure XFWM compositing is enabled and run `lwp doctor`.
- **Desktop looks wrong after a crash/reboot** — run `lwp reset && lwp stop`.
- **Missing shim / dependencies** — run `lwp doctor` and install whatever it reports.
- **Cache growing** — use `lwp cache list` / `lwp cache clean`; old renditions are evicted above `cache_max_mb` in `config.toml`.
- **Brief flicker when starting/stopping video** — normal; `xfdesktop` restarts briefly to load the shim.
- **Logs** — inspect `~/.cache/live-wallpaper/{daemon,mpv,ffmpeg,gui}.log`.

---

## 🗂️ Project Layout

```text
Live-Wallpaper/
├── Cargo.toml            workspace
├── Makefile
├── lwp/                  core library + CLI + daemon
│   └── src/
│       ├── main.rs       CLI subcommands
│       ├── daemon.rs     background daemon and lifecycle
│       ├── prepare.rs    ffprobe/ffmpeg pre-rendering and cache
│       ├── xfce.rs       xfconf backdrop save/restore, xfdesktop control
│       ├── x11.rs        managed DESKTOP window
│       ├── mpv.rs        mpv process + IPC
│       ├── monitor.rs    xrandr display detection
│       ├── cache.rs      rendition cache management
│       ├── config.rs     config file
│       ├── state.rs      persistent session state
│       ├── ipc.rs        Unix-socket JSON protocol
│       ├── paths.rs      XDG paths, shim lookup
│       └── sys.rs        process helpers
├── lwp-gui/              GTK3 settings GUI
└── shim/                 LD_PRELOAD xfdesktop shim
```

---

## 📄 License

No license has been specified yet. Add a `LICENSE` file before distributing or accepting contributions.
