//! Pure functions for manipulating Windows PATH strings without touching the OS.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// A directory on PATH that shadows one of the OLS-managed executables.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shadow {
    pub dir: String,
    pub tool: String,
    /// `true` when the entry is a 0-byte Windows App Execution Alias stub under `WindowsApps`.
    pub alias_stub: bool,
}

/// Normalize a single PATH entry for case-insensitive, trailing-slash-insensitive comparison.
pub fn normalize(entry: &str) -> String {
    let trimmed = entry.trim();
    let trimmed = trimmed.trim_end_matches(['\\', '/']);
    // Preserve bare drive root like "C:" -> "c:\" isn't needed for compare keys, lowercase suffices.
    trimmed.to_ascii_lowercase()
}

/// Split a `;`-delimited Windows PATH string into non-empty entries, preserving each entry byte-for-byte.
pub fn split_entries(path: &str) -> Vec<&str> {
    path.split(';').filter(|e| !e.trim().is_empty()).collect()
}

/// Join PATH entries back together with `;`.
pub fn join_entries<S: AsRef<str>>(entries: &[S]) -> String {
    entries
        .iter()
        .map(|s| s.as_ref())
        .collect::<Vec<_>>()
        .join(";")
}

/// Remove any entry matching `ours` (case-insensitive, trailing slash ignored), then prepend `ours`
/// in order. Unrelated entries (including `%VAR%` entries) stay byte-for-byte in original order.
pub fn prepend_unique(path: &str, ours: &[PathBuf]) -> String {
    let our_keys: Vec<String> = ours
        .iter()
        .map(|p| normalize(&p.to_string_lossy()))
        .collect();
    let mut result: Vec<String> = ours
        .iter()
        .map(|p| p.to_string_lossy().to_string())
        .collect();
    for entry in split_entries(path) {
        let key = normalize(entry);
        if !our_keys.iter().any(|k| k == &key) {
            result.push(entry.to_string());
        }
    }
    join_entries(&result)
}

/// Remove only entries matching `ours`, preserving everything else byte-for-byte in original order.
pub fn remove_ours(path: &str, ours: &[PathBuf]) -> String {
    let our_keys: Vec<String> = ours
        .iter()
        .map(|p| normalize(&p.to_string_lossy()))
        .collect();
    let result: Vec<String> = split_entries(path)
        .into_iter()
        .filter(|entry| {
            let key = normalize(entry);
            !our_keys.iter().any(|k| k == &key)
        })
        .map(|s| s.to_string())
        .collect();
    join_entries(&result)
}

/// Returns `true` when every path in `ours` is present in `path`.
pub fn contains_all(path: &str, ours: &[PathBuf]) -> bool {
    let existing: Vec<String> = split_entries(path).into_iter().map(normalize).collect();
    ours.iter()
        .all(|p| existing.contains(&normalize(&p.to_string_lossy())))
}

/// Returns `true` when every path in `ours` is present AND appears at the front of `path`
/// before any other entry.
pub fn contains_all_first(path: &str, ours: &[PathBuf]) -> bool {
    let existing: Vec<String> = split_entries(path).into_iter().map(normalize).collect();
    if existing.len() < ours.len() {
        return false;
    }
    ours.iter()
        .enumerate()
        .all(|(i, p)| existing.get(i) == Some(&normalize(&p.to_string_lossy())))
}

/// Scan `entries` for directories containing `<tool>.exe`, ignoring `ignore_dirs`.
/// `WindowsApps` 0-byte Python stubs are reported with `alias_stub = true`.
pub fn find_shadowing(
    entries: &[&str],
    tools: &[(&str, &str)],
    ignore_dirs: &[PathBuf],
) -> Vec<Shadow> {
    let ignore_keys: Vec<String> = ignore_dirs
        .iter()
        .map(|p| normalize(&p.to_string_lossy()))
        .collect();
    let mut out = Vec::new();
    for raw in entries {
        let dir_str = raw.trim();
        if dir_str.is_empty() {
            continue;
        }
        let key = normalize(dir_str);
        if ignore_keys.iter().any(|k| k == &key) {
            continue;
        }
        let dir = Path::new(dir_str);
        let is_windows_apps = key.contains("windowsapps");
        for &(tool, exe) in tools {
            let candidate = dir.join(exe);
            if let Ok(meta) = std::fs::metadata(&candidate) {
                let alias_stub = is_windows_apps && tool == "python" && meta.len() == 0;
                out.push(Shadow {
                    dir: dir_str.to_string(),
                    tool: tool.to_string(),
                    alias_stub,
                });
            }
        }
    }
    out
}

/// Registry value kind helper: preserve `ExpandSz` if original was `ExpandSz` OR if the new value
/// contains `%`, otherwise preserve the original kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RegKind {
    Sz,
    ExpandSz,
}

pub fn choose_reg_kind(original: RegKind, new_value: &str) -> RegKind {
    if original == RegKind::ExpandSz || new_value.contains('%') {
        RegKind::ExpandSz
    } else {
        original
    }
}
