//! On-demand local directory space scanner (invoked only on explicit user action, never polled).

use anyhow::{anyhow, Result};
use chrono::Utc;
use lumen_core::{DiskScanEntry, DiskScanResult};
use std::path::Path;

const MAX_FILES_WALK: usize = 250_000;

pub fn scan_local_dir(host_id: &str, target: &str) -> Result<DiskScanResult> {
    let root = Path::new(target);
    if !root.exists() {
        return Err(anyhow!("Path does not exist: {target}"));
    }

    let mut entries = Vec::new();
    let mut visited = 0_usize;
    let rd = std::fs::read_dir(root)?;

    for item in rd.flatten() {
        let p = item.path();
        let name = item.file_name().to_string_lossy().to_string();
        let Ok(meta) = std::fs::symlink_metadata(&p) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        let is_dir = meta.is_dir();
        let size_bytes = if is_dir {
            dir_size_bounded(&p, &mut visited)
        } else {
            meta.len()
        };
        entries.push(DiskScanEntry {
            path: p.to_string_lossy().to_string(),
            name,
            size_bytes,
            pct_of_parent: 0.0,
            is_dir,
        });
    }

    entries.sort_by(|a, b| b.size_bytes.cmp(&a.size_bytes));
    let total_bytes: u64 = entries.iter().map(|e| e.size_bytes).sum();
    for e in &mut entries {
        e.pct_of_parent = if total_bytes > 0 {
            (((e.size_bytes as f64 / total_bytes as f64) * 1000.0).round() / 10.0) as f32
        } else {
            0.0
        };
    }
    entries.truncate(30);

    Ok(DiskScanResult {
        host_id: host_id.to_string(),
        path: target.to_string(),
        total_bytes,
        scanned_at_ms: Utc::now().timestamp_millis(),
        cached: false,
        entries,
    })
}

fn dir_size_bounded(dir: &Path, visited: &mut usize) -> u64 {
    let mut total = 0_u64;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(cur) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&cur) else {
            continue;
        };
        for entry in rd.flatten() {
            *visited += 1;
            if *visited > MAX_FILES_WALK {
                return total;
            }
            let Ok(meta) = std::fs::symlink_metadata(entry.path()) else {
                continue;
            };
            if meta.file_type().is_symlink() {
                continue;
            }
            if meta.is_dir() {
                stack.push(entry.path());
            } else {
                total = total.saturating_add(meta.len());
            }
        }
    }
    total
}
