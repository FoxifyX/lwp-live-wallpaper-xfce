use crate::state::SavedValue;
use anyhow::{bail, Context, Result};
use std::collections::BTreeMap;
use std::fs::OpenOptions;
use std::path::Path;
use std::process::{Child, Command, Output, Stdio};
use std::time::Duration;

const CHANNEL: &str = "xfce4-desktop";

fn xfconf(args: &[&str]) -> Result<Output> {
    Command::new("xfconf-query")
        .args(args)
        .stdin(Stdio::null())
        .output()
        .context("failed to run xfconf-query")
}

pub fn compositing_enabled() -> bool {
    match xfconf(&["-c", "xfwm4", "-p", "/general/use_compositing"]) {
        Ok(out) if out.status.success() => String::from_utf8_lossy(&out.stdout).trim() == "true",
        _ => false,
    }
}

pub fn xfconf_list() -> Result<Vec<String>> {
    let out = xfconf(&["-c", CHANNEL, "-l"])?;
    if !out.status.success() {
        bail!("xfconf-query -l failed: {}", String::from_utf8_lossy(&out.stderr).trim());
    }
    Ok(String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty())
        .collect())
}

pub fn xfconf_get(key: &str) -> Result<Option<String>> {
    let out = xfconf(&["-c", CHANNEL, "-p", key])?;
    if out.status.success() {
        Ok(Some(String::from_utf8_lossy(&out.stdout).trim().to_string()))
    } else {
        Ok(None)
    }
}

pub fn xfconf_set(key: &str, value: &SavedValue) -> Result<()> {
    let out = match value {
        SavedValue::Int(v) => xfconf(&["-c", CHANNEL, "-p", key, "-t", "int", "-s", &v.to_string()])?,
        SavedValue::String(v) => xfconf(&["-c", CHANNEL, "-p", key, "-t", "string", "-s", v])?,
    };
    if !out.status.success() {
        bail!(
            "xfconf-query set {} failed: {}",
            key,
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(())
}

/// Remember every backdrop setting that the wallpaper engine may modify so it
/// can be restored exactly when the wallpaper is stopped.
pub fn capture_backdrop() -> Result<BTreeMap<String, SavedValue>> {
    let mut map = BTreeMap::new();
    for k in xfconf_list()? {
        if !k.starts_with("/backdrop/") {
            continue;
        }
        if k.ends_with("/color-style") || k.ends_with("/image-style") {
            if let Some(v) = xfconf_get(&k)? {
                if let Ok(n) = v.parse::<i64>() {
                    map.insert(k, SavedValue::Int(n));
                }
            }
        } else if k.ends_with("/last-image") || k.ends_with("/image-path") {
            if let Some(v) = xfconf_get(&k)? {
                map.insert(k, SavedValue::String(v));
            }
        }
    }
    Ok(map)
}

/// Make xfdesktop's background fully transparent (requires the RGBA shim).
pub fn apply_video_transparent(saved: &BTreeMap<String, SavedValue>) -> Result<()> {
    for k in saved.keys() {
        if k.ends_with("/color-style") {
            xfconf_set(k, &SavedValue::Int(3))?;
        } else if k.ends_with("/image-style") {
            xfconf_set(k, &SavedValue::Int(0))?;
        }
    }
    Ok(())
}

/// Ask xfdesktop to show the cached, display-sized image directly.
pub fn apply_image_backdrop(saved: &BTreeMap<String, SavedValue>, rendition: &str) -> Result<()> {
    for k in saved.keys() {
        if k.ends_with("/last-image") || k.ends_with("/image-path") {
            xfconf_set(k, &SavedValue::String(rendition.to_string()))?;
        } else if k.ends_with("/image-style") {
            xfconf_set(k, &SavedValue::Int(5))?;
        } else if k.ends_with("/color-style") {
            xfconf_set(k, &SavedValue::Int(0))?;
        }
    }
    Ok(())
}

pub fn restore_backdrop(saved: &BTreeMap<String, SavedValue>) -> Result<()> {
    let mut errors = Vec::new();
    for (k, v) in saved {
        if let Err(e) = xfconf_set(k, v) {
            errors.push(format!("{k}: {e:#}"));
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        bail!("failed to restore some backdrop settings: {}", errors.join("; "))
    }
}

pub fn xfdesktop_running() -> bool {
    !crate::sys::find_procs_by_comm("xfdesktop").is_empty()
}

pub fn kill_all_xfdesktop(timeout: Duration) {
    crate::sys::stop_procs_by_comm("xfdesktop", timeout);
}

/// Spawn an xfdesktop; with `shim` set it loads the RGBA transparent-backdrop shim.
pub fn spawn_xfdesktop(shim: Option<&Path>) -> Result<Child> {
    let mut cmd = Command::new("xfdesktop");
    if let Some(p) = shim {
        cmd.env("LD_PRELOAD", p);
    }
    let log_path = crate::paths::cache_dir().join("xfdesktop.log");
    let log = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log_path)
        .with_context(|| format!("open {}", log_path.display()))?;
    let log_err = log.try_clone()?;
    cmd.stdin(Stdio::null())
        .stdout(Stdio::from(log))
        .stderr(Stdio::from(log_err));
    cmd.spawn().context("failed to start xfdesktop")
}
