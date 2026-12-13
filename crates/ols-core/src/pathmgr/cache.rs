//! Safe app-cache scanner and cleaner for OLS (never touches databases, active runtimes,
//! certificates, secrets, or the original PATH backup).

use std::path::Path;
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};

use super::{composer_dir, pathmgr_dir, state, state_file};
use crate::error::Diagnostic;
use crate::paths::AppPaths;

const OLD_LOG_AGE: Duration = Duration::from_secs(7 * 24 * 60 * 60);

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CacheFileEntry {
    pub name: String,
    pub bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CacheItem {
    pub id: String,
    pub label: String,
    pub description: String,
    pub bytes: u64,
    pub files: u64,
    pub default_selected: bool,
    #[serde(default)]
    pub entries: Vec<CacheFileEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CacheScanReport {
    pub items: Vec<CacheItem>,
    pub total_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CacheCleanReport {
    pub freed_bytes: u64,
    pub removed_files: u64,
    pub warnings: Vec<String>,
}

/// Measure `(bytes, file_count)` under `dir` without following symlinks/junctions.
fn dir_size(dir: &Path) -> (u64, u64) {
    let Ok(meta) = std::fs::symlink_metadata(dir) else {
        return (0, 0);
    };
    if meta.file_type().is_symlink() {
        return (0, 0);
    }
    if meta.is_file() {
        return (meta.len(), 1);
    }
    if !meta.is_dir() {
        return (0, 0);
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return (0, 0);
    };
    let mut bytes = 0u64;
    let mut files = 0u64;
    for entry in entries.flatten() {
        let p = entry.path();
        let Ok(m) = std::fs::symlink_metadata(&p) else {
            continue;
        };
        if m.file_type().is_symlink() {
            continue;
        }
        if m.is_file() {
            bytes += m.len();
            files += 1;
        } else if m.is_dir() {
            let (b, f) = dir_size(&p);
            bytes += b;
            files += f;
        }
    }
    (bytes, files)
}

fn delete_contents(dir: &Path, warnings: &mut Vec<String>) -> (u64, u64) {
    if !dir.is_dir() {
        return (0, 0);
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return (0, 0);
    };
    let mut freed = 0u64;
    let mut removed = 0u64;
    for entry in entries.flatten() {
        let p = entry.path();
        let Ok(m) = std::fs::symlink_metadata(&p) else {
            continue;
        };
        if m.file_type().is_symlink() {
            continue;
        }
        if m.is_file() {
            let sz = m.len();
            match std::fs::remove_file(&p) {
                Ok(()) => {
                    freed += sz;
                    removed += 1;
                }
                Err(e) => warnings.push(format!("{}: {e}", p.display())),
            }
        } else if m.is_dir() {
            let (b, f) = dir_size(&p);
            match std::fs::remove_dir_all(&p) {
                Ok(()) => {
                    freed += b;
                    removed += f;
                }
                Err(e) => warnings.push(format!("{}: {e}", p.display())),
            }
        }
    }
    (freed, removed)
}

fn find_temp_files(root: &Path, out: &mut Vec<(std::path::PathBuf, u64)>) {
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        let Ok(m) = std::fs::symlink_metadata(&p) else {
            continue;
        };
        if m.file_type().is_symlink() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        if m.is_file() && (name.contains(".tmp.") || name.starts_with(".ols-get-pip-")) {
            out.push((p, m.len()));
        } else if m.is_dir() && !name.eq_ignore_ascii_case("current") {
            find_temp_files(&p, out);
        }
    }
}

fn find_old_logs(logs_dir: &Path) -> Vec<(std::path::PathBuf, u64)> {
    let Ok(entries) = std::fs::read_dir(logs_dir) else {
        return Vec::new();
    };
    let cutoff = SystemTime::now()
        .checked_sub(OLD_LOG_AGE)
        .unwrap_or(SystemTime::UNIX_EPOCH);
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let p = entry.path();
        let Ok(m) = std::fs::symlink_metadata(&p) else {
            continue;
        };
        if !m.is_file() {
            continue;
        }
        if m.modified().ok().is_some_and(|t| t < cutoff) {
            out.push((p, m.len()));
        }
    }
    out
}

fn unused_composer_phars(paths: &AppPaths) -> Vec<(std::path::PathBuf, u64)> {
    let active_file = state::load(&state_file(paths))
        .ok()
        .and_then(|s| s.composer)
        .map(|c| {
            if c.channel == "lts" {
                "composer-lts.phar"
            } else {
                "composer-latest.phar"
            }
        });
    let dir = composer_dir(paths);
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with("composer-") && name.ends_with(".phar") {
            if active_file == Some(name.as_str()) {
                continue;
            }
            if let Ok(m) = std::fs::symlink_metadata(entry.path()) {
                if m.is_file() {
                    out.push((entry.path(), m.len()));
                }
            }
        }
    }
    out
}

fn webview_cache_dirs(paths: &AppPaths) -> Vec<std::path::PathBuf> {
    let base = paths
        .data_dir()
        .join("webview-vm")
        .join("EBWebView")
        .join("Default");
    vec![
        base.join("Cache"),
        base.join("Code Cache"),
        base.join("GPUCache"),
    ]
}

fn list_dir_entries(dir: &Path) -> Vec<CacheFileEntry> {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in rd.flatten() {
        let p = entry.path();
        let Ok(m) = std::fs::symlink_metadata(&p) else {
            continue;
        };
        if m.file_type().is_symlink() {
            continue;
        }
        let (bytes, _) = dir_size(&p);
        out.push(CacheFileEntry {
            name: entry.file_name().to_string_lossy().to_string(),
            bytes,
        });
    }
    out.sort_by(|a, b| b.bytes.cmp(&a.bytes));
    out
}

/// Scan all cleanable OLS app caches and return sizes + counts.
pub fn scan_app_cache(paths: &AppPaths) -> CacheScanReport {
    let mut items = Vec::new();

    // 1. Download archive cache
    let (dl_bytes, dl_files) = dir_size(&paths.cache_dir());
    let dl_entries = list_dir_entries(&paths.cache_dir());
    items.push(CacheItem {
        id: "downloads".into(),
        label: "Downloaded runtime archives".into(),
        description: "Cached zip downloads and partial transfers in cache/ (safe to re-download)."
            .into(),
        bytes: dl_bytes,
        files: dl_files,
        default_selected: dl_bytes > 0,
        entries: dl_entries,
    });

    // 2. Unused Composer phars
    let unused_phars = unused_composer_phars(paths);
    let phar_bytes: u64 = unused_phars.iter().map(|(_, s)| *s).sum();
    let phar_entries: Vec<CacheFileEntry> = unused_phars
        .iter()
        .map(|(p, s)| CacheFileEntry {
            name: p
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default(),
            bytes: *s,
        })
        .collect();
    items.push(CacheItem {
        id: "composer_unused".into(),
        label: "Unused Composer archives".into(),
        description: "Old Composer .phar files not used by the current default PHP.".into(),
        bytes: phar_bytes,
        files: unused_phars.len() as u64,
        default_selected: phar_bytes > 0,
        entries: phar_entries,
    });

    // 3. WebView2 cache (Version Manager window)
    let mut wv_bytes = 0u64;
    let mut wv_files = 0u64;
    for d in webview_cache_dirs(paths) {
        let (b, f) = dir_size(&d);
        wv_bytes += b;
        wv_files += f;
    }
    items.push(CacheItem {
        id: "webview_vm".into(),
        label: "Version Manager WebView cache".into(),
        description: "Temporary browser cache files used by the Version Manager window.".into(),
        bytes: wv_bytes,
        files: wv_files,
        default_selected: false,
        entries: Vec::new(),
    });

    // 4. Old logs (> 7 days)
    let old_logs = find_old_logs(&paths.logs_dir());
    let log_bytes: u64 = old_logs.iter().map(|(_, s)| *s).sum();
    let log_entries: Vec<CacheFileEntry> = old_logs
        .iter()
        .map(|(p, s)| CacheFileEntry {
            name: p
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default(),
            bytes: *s,
        })
        .collect();
    items.push(CacheItem {
        id: "old_logs".into(),
        label: "Old log files (7+ days)".into(),
        description: "Rotated log files older than 7 days in logs/.".into(),
        bytes: log_bytes,
        files: old_logs.len() as u64,
        default_selected: log_bytes > 0,
        entries: log_entries,
    });

    // 5. Leftover temp files
    let mut temps = Vec::new();
    find_temp_files(&pathmgr_dir(paths), &mut temps);
    let tmp_bytes: u64 = temps.iter().map(|(_, s)| *s).sum();
    let tmp_entries: Vec<CacheFileEntry> = temps
        .iter()
        .map(|(p, s)| CacheFileEntry {
            name: p
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default(),
            bytes: *s,
        })
        .collect();
    items.push(CacheItem {
        id: "temp_files".into(),
        label: "Leftover temporary files".into(),
        description: "Interrupted .tmp.* files left inside pathmgr/.".into(),
        bytes: tmp_bytes,
        files: temps.len() as u64,
        default_selected: tmp_bytes > 0,
        entries: tmp_entries,
    });

    let total_bytes = items.iter().map(|i| i.bytes).sum();
    CacheScanReport { items, total_bytes }
}

/// Delete only the selected allow-listed cache item IDs.
pub fn clean_app_cache(
    paths: &AppPaths,
    item_ids: &[String],
) -> Result<CacheCleanReport, Diagnostic> {
    let mut freed_bytes = 0u64;
    let mut removed_files = 0u64;
    let mut warnings = Vec::new();

    for id in item_ids {
        match id.as_str() {
            "downloads" => {
                let (b, f) = delete_contents(&paths.cache_dir(), &mut warnings);
                freed_bytes += b;
                removed_files += f;
            }
            "composer_unused" => {
                for (p, sz) in unused_composer_phars(paths) {
                    match std::fs::remove_file(&p) {
                        Ok(()) => {
                            freed_bytes += sz;
                            removed_files += 1;
                        }
                        Err(e) => warnings.push(format!("{}: {e}", p.display())),
                    }
                }
            }
            "webview_vm" => {
                for d in webview_cache_dirs(paths) {
                    let (b, f) = delete_contents(&d, &mut warnings);
                    freed_bytes += b;
                    removed_files += f;
                }
            }
            "old_logs" => {
                for (p, sz) in find_old_logs(&paths.logs_dir()) {
                    match std::fs::remove_file(&p) {
                        Ok(()) => {
                            freed_bytes += sz;
                            removed_files += 1;
                        }
                        Err(e) => warnings.push(format!("{}: {e}", p.display())),
                    }
                }
            }
            "temp_files" => {
                let mut temps = Vec::new();
                find_temp_files(&pathmgr_dir(paths), &mut temps);
                for (p, sz) in temps {
                    match std::fs::remove_file(&p) {
                        Ok(()) => {
                            freed_bytes += sz;
                            removed_files += 1;
                        }
                        Err(e) => warnings.push(format!("{}: {e}", p.display())),
                    }
                }
            }
            other => {
                return Err(Diagnostic {
                    problem: format!("Unknown cache category \"{other}\"."),
                    cause: "Only allow-listed OLS cache categories can be cleaned.".into(),
                    fix: None,
                });
            }
        }
    }

    Ok(CacheCleanReport {
        freed_bytes,
        removed_files,
        warnings,
    })
}
