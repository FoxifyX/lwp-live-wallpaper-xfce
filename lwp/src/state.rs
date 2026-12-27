use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", content = "value", rename_all = "lowercase")]
pub enum SavedValue {
    Int(i64),
    String(String),
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WallpaperInfo {
    pub source: String,
    pub rendition: String,
    /// "video" or "image"
    pub kind: String,
    pub width: u32,
    pub height: u32,
    #[serde(default)]
    pub fps: f64,
    #[serde(default = "default_fit")]
    pub fit: String,
    #[serde(default)]
    pub dim: f64,
    #[serde(default)]
    pub crf: u32,
    #[serde(default)]
    pub profile: String,
}

fn default_fit() -> String {
    "cover".into()
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct Runtime {
    #[serde(default)]
    pub active: bool,
    #[serde(default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub mpv_pid: Option<u32>,
    #[serde(default)]
    pub shim_pid: Option<u32>,
    #[serde(default)]
    pub window_id: Option<u32>,
    #[serde(default)]
    pub paused: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct State {
    #[serde(default)]
    pub last: Option<WallpaperInfo>,
    /// Original XFCE backdrop xfconf values saved while the engine owns the desktop.
    #[serde(default)]
    pub saved_backdrop: BTreeMap<String, SavedValue>,
    #[serde(default)]
    pub runtime: Runtime,
}

pub fn load_state() -> State {
    let path = crate::paths::state_path();
    match std::fs::read_to_string(&path) {
        Ok(text) => serde_json::from_str(&text).unwrap_or_else(|e| {
            eprintln!("[lwp] warning: ignoring invalid state {}: {e}", path.display());
            State::default()
        }),
        Err(_) => State::default(),
    }
}

pub fn save_state(state: &State) -> Result<()> {
    crate::paths::ensure_dirs()?;
    let path = crate::paths::state_path();
    let tmp = path.with_extension("json.tmp");
    let text = serde_json::to_string_pretty(state)?;
    std::fs::write(&tmp, text).context("write state.json")?;
    std::fs::rename(&tmp, &path).context("rename state.json")?;
    Ok(())
}

impl State {
    pub fn rendition_exists(&self) -> bool {
        self.last
            .as_ref()
            .map(|w| Path::new(&w.rendition).is_file())
            .unwrap_or(false)
    }
}
