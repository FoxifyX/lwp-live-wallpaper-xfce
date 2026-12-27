use anyhow::Result;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

pub fn list_renditions() -> Vec<(PathBuf, u64, SystemTime)> {
    let dir = crate::paths::renditions_dir();
    let mut out = Vec::new();
    if let Ok(rd) = fs::read_dir(&dir) {
        for ent in rd.flatten() {
            let path = ent.path();
            if !path.is_file() {
                continue;
            }
            let Ok(md) = ent.metadata() else { continue };
            let mtime = md.modified().unwrap_or(SystemTime::UNIX_EPOCH);
            out.push((path, md.len(), mtime));
        }
    }
    out
}

pub fn total_size() -> (usize, u64) {
    let items = list_renditions();
    (items.len(), items.iter().map(|(_, s, _)| *s).sum())
}

/// Delete oldest cached renditions until the cache is under `max_mb`.
pub fn evict(max_mb: u64, keep: Option<&Path>) -> Result<u64> {
    let max_bytes = max_mb.saturating_mul(1024 * 1024);
    let mut items = list_renditions();
    let mut total: u64 = items.iter().map(|(_, s, _)| *s).sum();
    if total <= max_bytes {
        return Ok(0);
    }
    items.sort_by_key(|(_, _, t)| *t);
    let mut freed = 0u64;
    for (path, size, _) in items {
        if total <= max_bytes {
            break;
        }
        if let Some(k) = keep {
            if path == k {
                continue;
            }
        }
        if fs::remove_file(&path).is_ok() {
            total = total.saturating_sub(size);
            freed += size;
        }
    }
    Ok(freed)
}

/// Remove every cached rendition except `keep`.
pub fn clean(keep: Option<&Path>) -> Result<(usize, u64)> {
    let mut removed = 0usize;
    let mut freed = 0u64;
    for (path, size, _) in list_renditions() {
        if let Some(k) = keep {
            if path == k {
                continue;
            }
        }
        if fs::remove_file(&path).is_ok() {
            removed += 1;
            freed += size;
        }
    }
    Ok((removed, freed))
}
