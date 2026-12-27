use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct Config {
    pub profile: String,
    pub fps_cap: u32,
    pub crf: u32,
    pub fit: String,
    pub dim: f64,
    pub cache_max_mb: u64,
    pub hwdec: String,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            profile: "balanced".into(),
            fps_cap: 30,
            crf: 23,
            fit: "cover".into(),
            dim: 0.0,
            cache_max_mb: 1024,
            hwdec: "vaapi".into(),
        }
    }
}

pub fn load_config() -> Config {
    let path = crate::paths::config_path();
    match std::fs::read_to_string(&path) {
        Ok(text) => toml::from_str(&text).unwrap_or_else(|e| {
            eprintln!("[lwp] warning: ignoring invalid config {}: {e}", path.display());
            Config::default()
        }),
        Err(_) => Config::default(),
    }
}

pub fn profile_values(name: &str) -> Option<(u32, u32)> {
    match name {
        "eco" => Some((24, 27)),
        "balanced" => Some((30, 23)),
        "smooth" => Some((60, 22)),
        _ => None,
    }
}

pub fn save_config(cfg: &Config) -> Result<()> {
    crate::paths::ensure_dirs()?;
    let text = toml::to_string_pretty(cfg)?;
    std::fs::write(crate::paths::config_path(), text).context("write config.toml")
}
