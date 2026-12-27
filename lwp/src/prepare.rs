use crate::config::{profile_values, Config};
use crate::monitor::{self, MonitorInfo};
use crate::paths;
use crate::state::WallpaperInfo;
use anyhow::{anyhow, bail, Context, Result};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::UNIX_EPOCH;

const RENDITION_VERSION: &str = "1";

#[derive(Clone, Debug)]
pub struct PrepareOptions {
    pub profile: String,
    pub fps_cap: u32,
    pub crf: u32,
    pub fit: String,
    pub dim: f64,
}

#[derive(Clone, Debug)]
pub enum Progress {
    Status(String),
    Percent(f64),
}

impl PrepareOptions {
    /// Resolve CLI/GUI options against the stored config: profile preset first,
    /// then explicit fps/crf/fit/dim overrides.
    pub fn from_sources(
        profile: Option<&str>,
        fps: Option<u32>,
        crf: Option<u32>,
        fit: Option<&str>,
        dim: Option<f64>,
        cfg: &Config,
    ) -> Result<Self> {
        let wanted = profile.unwrap_or(&cfg.profile);
        let (pf, pc) = profile_values(wanted).unwrap_or((cfg.fps_cap, cfg.crf));
        let fps_overridden = fps.map(|f| f != pf).unwrap_or(false);
        let crf_overridden = crf.map(|c| c != pc).unwrap_or(false);
        let fps_cap = fps.unwrap_or(pf);
        let crf = crf.unwrap_or(pc);
        let fit = fit.unwrap_or(&cfg.fit).to_string();
        let dim = dim.unwrap_or(cfg.dim);
        let is_preset = profile_values(wanted).is_some() && !fps_overridden && !crf_overridden;
        let profile_name = if is_preset { wanted.to_string() } else { "custom".to_string() };
        Self::new(profile_name, fps_cap, crf, fit, dim)
    }

    pub fn new(profile: String, fps_cap: u32, crf: u32, fit: String, dim: f64) -> Result<Self> {
        if !(1..=120).contains(&fps_cap) {
            bail!("fps must be between 1 and 120");
        }
        if crf > 51 {
            bail!("crf must be between 0 and 51");
        }
        match fit.as_str() {
            "cover" | "contain" => {}
            _ => bail!("fit must be `cover` or `contain`"),
        }
        if !(0.0..=0.6).contains(&dim) {
            bail!("dim must be between 0.0 and 0.6");
        }
        Ok(Self { profile, fps_cap, crf, fit, dim })
    }

    pub fn from_wallpaper(w: &WallpaperInfo) -> Result<Self> {
        let fps = if w.fps > 0.0 { w.fps.max(1.0).round() as u32 } else { 30 };
        Self::new(
            if w.profile.is_empty() { "custom".into() } else { w.profile.clone() },
            fps,
            if w.crf == 0 { 23 } else { w.crf },
            if w.fit.is_empty() { "cover".into() } else { w.fit.clone() },
            w.dim,
        )
    }
}

pub fn is_still_image(path: &Path) -> bool {
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    matches!(ext.as_str(), "jpg" | "jpeg" | "png" | "bmp" | "tif" | "tiff" | "webp")
}

#[derive(Deserialize)]
struct ProbeOut {
    #[serde(default)]
    streams: Vec<ProbeStream>,
    format: Option<ProbeFormat>,
}

#[derive(Deserialize, Default)]
struct ProbeStream {
    width: Option<u32>,
    height: Option<u32>,
    avg_frame_rate: Option<String>,
    r_frame_rate: Option<String>,
    duration: Option<String>,
}

#[derive(Deserialize, Default)]
struct ProbeFormat {
    duration: Option<String>,
}

struct SourceProbe {
    fps: f64,
    duration: f64,
}

fn parse_rate(s: &str) -> Option<f64> {
    if let Some((n, d)) = s.split_once('/') {
        let n: f64 = n.parse().ok()?;
        let d: f64 = d.parse().ok()?;
        if d > 0.0 && n > 0.0 {
            Some(n / d)
        } else {
            None
        }
    } else {
        s.parse::<f64>().ok().filter(|v| *v > 0.0)
    }
}

fn probe_source(path: &Path) -> Result<SourceProbe> {
    let out = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-show_entries",
            "stream=width,height,avg_frame_rate,r_frame_rate,duration:format=duration",
            "-of",
            "json",
        ])
        .arg(path)
        .stdin(Stdio::null())
        .output()
        .context("failed to run ffprobe")?;
    if !out.status.success() {
        bail!("ffprobe failed: {}", String::from_utf8_lossy(&out.stderr).trim());
    }
    let parsed: ProbeOut = serde_json::from_slice(&out.stdout).context("could not parse ffprobe output")?;
    let s = parsed.streams.into_iter().next().ok_or_else(|| anyhow!("no video stream found"))?;
    if s.width.is_none() || s.height.is_none() {
        bail!("source has no video dimensions");
    }
    let avg = s.avg_frame_rate.as_deref().and_then(parse_rate);
    let r = s.r_frame_rate.as_deref().and_then(parse_rate);
    let fps = avg.or(r).unwrap_or(30.0);
    let duration = s
        .duration
        .as_deref()
        .and_then(|d| d.parse::<f64>().ok())
        .filter(|d| *d > 0.0)
        .or_else(|| {
            parsed
                .format
                .as_ref()
                .and_then(|f| f.duration.as_deref())
                .and_then(|d| d.parse::<f64>().ok())
                .filter(|d| *d > 0.0)
        })
        .unwrap_or(0.0);
    Ok(SourceProbe { fps, duration })
}

fn sha256_hex(parts: &[String]) -> String {
    let mut h = Sha256::new();
    for p in parts {
        h.update(p.as_bytes());
        h.update([0u8]);
    }
    let digest = h.finalize();
    let mut out = String::with_capacity(digest.len() * 2);
    for b in digest {
        use std::fmt::Write as _;
        let _ = write!(out, "{b:02x}");
    }
    out
}

fn fit_filter(fit: &str, w: u32, h: u32) -> String {
    match fit {
        "contain" => format!(
            "scale={w}:{h}:force_original_aspect_ratio=decrease:flags=lanczos,pad={w}:{h}:(ow-iw)/2:(oh-ih)/2:color=black"
        ),
        _ => format!(
            "scale={w}:{h}:force_original_aspect_ratio=increase:flags=lanczos,crop={w}:{h}"
        ),
    }
}

fn dim_filter(dim: f64) -> Option<String> {
    if dim > 0.0001 {
        Some(format!("eq=brightness=-{dim:.3}"))
    } else {
        None
    }
}

/// Build (or return from cache) the display-matched rendition for `source`.
pub fn prepare<F: FnMut(Progress)>(
    source: &Path,
    opts: &PrepareOptions,
    mut progress: F,
) -> Result<WallpaperInfo> {
    paths::ensure_dirs().context("create cache/config directories")?;
    for tool in ["ffmpeg", "ffprobe", "xrandr"] {
        crate::sys::need_command(tool)?;
    }
    let src = fs::canonicalize(source).with_context(|| format!("cannot find source {}", source.display()))?;
    if !src.is_file() {
        bail!("not a file: {}", src.display());
    }
    let mon = monitor::detect_monitor()?;
    if mon.width == 0 || mon.height == 0 {
        bail!("invalid monitor resolution");
    }
    let md = fs::metadata(&src)?;
    let size = md.len();
    let mtime_ns = md
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    if is_still_image(&src) {
        prepare_image(&src, &mon, opts, size, mtime_ns, &mut progress)
    } else {
        prepare_video(&src, &mon, opts, size, mtime_ns, &mut progress)
    }
}

fn prepare_image<F: FnMut(Progress)>(
    src: &Path,
    mon: &MonitorInfo,
    opts: &PrepareOptions,
    size: u64,
    mtime_ns: u128,
    progress: &mut F,
) -> Result<WallpaperInfo> {
    let key = sha256_hex(&[
        RENDITION_VERSION.into(),
        "image".into(),
        src.to_string_lossy().into_owned(),
        size.to_string(),
        mtime_ns.to_string(),
        mon.width.to_string(),
        mon.height.to_string(),
        opts.fit.clone(),
        format!("{:.3}", opts.dim),
    ]);
    let out = paths::renditions_dir().join(format!("{key}.jpg"));
    if out.is_file() && fs::metadata(&out).map(|m| m.len() > 0).unwrap_or(false) {
        progress(Progress::Status("Using cached image".into()));
        return Ok(WallpaperInfo {
            source: src.to_string_lossy().into_owned(),
            rendition: out.to_string_lossy().into_owned(),
            kind: "image".into(),
            width: mon.width,
            height: mon.height,
            fps: 0.0,
            fit: opts.fit.clone(),
            dim: opts.dim,
            crf: opts.crf,
            profile: opts.profile.clone(),
        });
    }

    progress(Progress::Status(format!("Resizing image for {}x{}...", mon.width, mon.height)));
    let mut vf = fit_filter(&opts.fit, mon.width, mon.height);
    if let Some(d) = dim_filter(opts.dim) {
        vf.push(',');
        vf.push_str(&d);
    }
    let tmp = paths::renditions_dir().join(format!("{key}.part-{}.jpg", std::process::id()));
    let output = Command::new("ffmpeg")
        .args(["-hide_banner", "-nostdin", "-y", "-loglevel", "error", "-i"])
        .arg(src)
        .args(["-vf", &vf, "-frames:v", "1", "-q:v", "2"])
        .arg(&tmp)
        .stdin(Stdio::null())
        .output()
        .context("failed to run ffmpeg (image)")?;
    if !output.status.success() {
        let _ = fs::remove_file(&tmp);
        bail!("ffmpeg failed preparing image: {}", String::from_utf8_lossy(&output.stderr).trim());
    }
    fs::rename(&tmp, &out).context("save cached image")?;
    progress(Progress::Percent(100.0));
    Ok(WallpaperInfo {
        source: src.to_string_lossy().into_owned(),
        rendition: out.to_string_lossy().into_owned(),
        kind: "image".into(),
        width: mon.width,
        height: mon.height,
        fps: 0.0,
        fit: opts.fit.clone(),
        dim: opts.dim,
        crf: opts.crf,
        profile: opts.profile.clone(),
    })
}

fn prepare_video<F: FnMut(Progress)>(
    src: &Path,
    mon: &MonitorInfo,
    opts: &PrepareOptions,
    size: u64,
    mtime_ns: u128,
    progress: &mut F,
) -> Result<WallpaperInfo> {
    progress(Progress::Status("Probing source video...".into()));
    let probe = probe_source(src)?;
    let raw_fps = probe.fps.min(opts.fps_cap as f64);
    let play_fps = (raw_fps * 1000.0).round() / 1000.0;
    let play_fps = if play_fps <= 0.0 { opts.fps_cap as f64 } else { play_fps };

    let key = sha256_hex(&[
        RENDITION_VERSION.into(),
        "video".into(),
        src.to_string_lossy().into_owned(),
        size.to_string(),
        mtime_ns.to_string(),
        mon.width.to_string(),
        mon.height.to_string(),
        format!("{play_fps:.3}"),
        opts.crf.to_string(),
        opts.fit.clone(),
        format!("{:.3}", opts.dim),
    ]);
    let out = paths::renditions_dir().join(format!("{key}.mp4"));
    if out.is_file() && fs::metadata(&out).map(|m| m.len() > 0).unwrap_or(false) {
        progress(Progress::Status("Using cached rendition".into()));
        return Ok(WallpaperInfo {
            source: src.to_string_lossy().into_owned(),
            rendition: out.to_string_lossy().into_owned(),
            kind: "video".into(),
            width: mon.width,
            height: mon.height,
            fps: play_fps,
            fit: opts.fit.clone(),
            dim: opts.dim,
            crf: opts.crf,
            profile: opts.profile.clone(),
        });
    }

    let mut vf = fit_filter(&opts.fit, mon.width, mon.height);
    if let Some(d) = dim_filter(opts.dim) {
        vf.push(',');
        vf.push_str(&d);
    }
    vf.push_str(&format!(",fps={play_fps:.3},format=yuv420p"));
    let gop = ((play_fps * 2.0).ceil() as u32).max(2);
    let tmp = paths::renditions_dir().join(format!("{key}.part-{}.mp4", std::process::id()));

    progress(Progress::Status(format!(
        "Transcoding to {}x{} @ {:.0} fps (H.264, CRF {})...",
        mon.width, mon.height, play_fps, opts.crf
    )));

    let log_path = paths::transcode_log_path();
    let log = fs::File::create(&log_path).with_context(|| format!("create {}", log_path.display()))?;
    let mut cmd = Command::new("ffmpeg");
    cmd.args(["-hide_banner", "-nostdin", "-y", "-loglevel", "error", "-i"])
        .arg(src)
        .args([
            "-an",
            "-sn",
            "-dn",
            "-vf",
            &vf,
            "-c:v",
            "libx264",
            "-preset",
            "medium",
            "-crf",
            &opts.crf.to_string(),
            "-profile:v",
            "main",
            "-pix_fmt",
            "yuv420p",
            "-g",
            &gop.to_string(),
            "-movflags",
            "+faststart",
            "-progress",
            "pipe:1",
            "-nostats",
        ])
        .arg(&tmp)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::from(log));
    let mut child = cmd.spawn().context("failed to start ffmpeg")?;
    let total_us = if probe.duration > 0.0 { probe.duration * 1_000_000.0 } else { 0.0 };
    if let Some(stdout) = child.stdout.take() {
        let reader = BufReader::new(stdout);
        for line in reader.lines().map_while(Result::ok) {
            if let Some(v) = line
                .strip_prefix("out_time_us=")
                .or_else(|| line.strip_prefix("out_time_ms="))
            {
                if let Ok(us) = v.trim().parse::<f64>() {
                    if total_us > 0.0 {
                        progress(Progress::Percent((us / total_us * 100.0).clamp(0.0, 100.0)));
                    }
                }
            } else if line.starts_with("progress=end") {
                progress(Progress::Percent(100.0));
            }
        }
    }
    let status = child.wait().context("wait for ffmpeg")?;
    if !status.success() {
        let _ = fs::remove_file(&tmp);
        bail!(
            "ffmpeg failed (exit {:?}): {}",
            status.code(),
            crate::sys::tail_file(&log_path, 1200)
        );
    }
    if !tmp.is_file() {
        bail!("ffmpeg finished but produced no output file");
    }
    fs::rename(&tmp, &out).context("save cached rendition")?;
    progress(Progress::Percent(100.0));

    Ok(WallpaperInfo {
        source: src.to_string_lossy().into_owned(),
        rendition: out.to_string_lossy().into_owned(),
        kind: "video".into(),
        width: mon.width,
        height: mon.height,
        fps: play_fps,
        fit: opts.fit.clone(),
        dim: opts.dim,
        crf: opts.crf,
        profile: opts.profile.clone(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rates_parse() {
        assert!((parse_rate("30000/1001").unwrap() - 29.970).abs() < 0.01);
        assert_eq!(parse_rate("60/1"), Some(60.0));
        assert_eq!(parse_rate("0/0"), None);
        assert_eq!(parse_rate("25"), Some(25.0));
    }

    #[test]
    fn filter_contains_target_resolution() {
        let f = fit_filter("cover", 1366, 768);
        assert!(f.contains("scale=1366:768"));
        assert!(f.contains("crop=1366:768"));
        let c = fit_filter("contain", 1366, 768);
        assert!(c.contains("pad=1366:768"));
    }

    #[test]
    fn options_validate() {
        assert!(PrepareOptions::new("x".into(), 0, 23, "cover".into(), 0.0).is_err());
        assert!(PrepareOptions::new("x".into(), 30, 60, "cover".into(), 0.0).is_err());
        assert!(PrepareOptions::new("x".into(), 30, 23, "stretch".into(), 0.0).is_err());
        assert!(PrepareOptions::new("x".into(), 30, 23, "cover".into(), 0.9).is_err());
        assert!(PrepareOptions::new("x".into(), 30, 23, "cover".into(), 0.0).is_ok());
    }
}
