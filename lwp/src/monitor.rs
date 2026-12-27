use anyhow::{bail, Context, Result};
use std::process::Command;

#[derive(Clone, Debug)]
pub struct MonitorInfo {
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub refresh: f64,
    pub x: i32,
    pub y: i32,
}

/// Detect the current display geometry from `xrandr --current`.
/// For multi-monitor setups the first connected output with an active mode is used.
pub fn detect_monitor() -> Result<MonitorInfo> {
    let out = Command::new("xrandr")
        .arg("--current")
        .output()
        .context("failed to run xrandr (is DISPLAY set?)")?;
    if !out.status.success() {
        bail!("xrandr failed: {}", String::from_utf8_lossy(&out.stderr).trim());
    }
    let text = String::from_utf8_lossy(&out.stdout);
    parse_xrandr(&text).context("no connected monitor with an active mode found in xrandr output")
}

pub fn parse_xrandr(text: &str) -> Option<MonitorInfo> {
    let lines: Vec<&str> = text.lines().collect();
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        if line.contains(" connected") {
            let tokens: Vec<&str> = line.split_whitespace().collect();
            let name = tokens.first().copied().unwrap_or("").to_string();
            let mut geometry = None;
            for tok in &tokens {
                if let Some(g) = parse_geometry(tok) {
                    geometry = Some(g);
                    break;
                }
            }
            if let Some((w, h, x, y)) = geometry {
                let mut refresh = 60.0;
                let want = format!("{w}x{h}");
                let mut j = i + 1;
                while j < lines.len() {
                    let l = lines[j];
                    if !(l.starts_with(' ') || l.starts_with('\t')) {
                        break;
                    }
                    let parts: Vec<&str> = l.split_whitespace().collect();
                    if parts.first() == Some(&want.as_str()) && parts.iter().any(|p| p.contains('*')) {
                        for p in &parts[1..] {
                            if p.contains('*') {
                                let num: String = p
                                    .chars()
                                    .take_while(|c| c.is_ascii_digit() || *c == '.')
                                    .collect();
                                if let Ok(r) = num.parse::<f64>() {
                                    refresh = r;
                                }
                                break;
                            }
                        }
                        break;
                    }
                    j += 1;
                }
                return Some(MonitorInfo {
                    name,
                    width: w,
                    height: h,
                    refresh,
                    x,
                    y,
                });
            }
        }
        i += 1;
    }
    None
}

/// Parse a token like `1366x768+0+0`.
fn parse_geometry(tok: &str) -> Option<(u32, u32, i32, i32)> {
    let plus = tok.find('+')?;
    let (wh, rest) = tok.split_at(plus);
    let (w, h) = wh.split_once('x')?;
    let w: u32 = w.parse().ok()?;
    let h: u32 = h.parse().ok()?;
    let rest = &rest[1..];
    let (x, y) = rest.split_once('+')?;
    let x: i32 = x.parse().ok()?;
    let y: i32 = y.parse().ok()?;
    Some((w, h, x, y))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_typical_xrandr() {
        let sample = "Screen 0: minimum 320 x 200, current 1366 x 768, maximum 16384 x 16384\n\
eDP-1 connected primary 1366x768+0+0 (normal left inverted right x axis y axis) 309mm x 173mm\n\
   1366x768      60.06*+\n\
   1280x720      60.00    59.99\n\
HDMI-1 disconnected (normal left inverted right x axis y axis)\n";
        let mon = parse_xrandr(sample).unwrap();
        assert_eq!(mon.name, "eDP-1");
        assert_eq!((mon.width, mon.height), (1366, 768));
        assert_eq!((mon.x, mon.y), (0, 0));
        assert!((mon.refresh - 60.06).abs() < 0.001);
    }
}
