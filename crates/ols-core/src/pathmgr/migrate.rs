//! Preserve user configuration and installed extensions/packages when replacing an old patch
//! version with a newer patch in the same release line (e.g. PHP 8.3.35 -> 8.3.36).

use std::path::Path;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use super::python_pip;
use super::state::PendingRemoval;
use super::{lock, state, state_file, validate_version, PathMgr, Tool};
use crate::error::Diagnostic;
use crate::paths::AppPaths;
use crate::runtime::RuntimeManager;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunningProcess {
    pub pid: u32,
    pub name: String,
    pub exe: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RuntimeUsage {
    #[serde(default)]
    pub running: Vec<RunningProcess>,
    #[serde(default)]
    pub sites: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PatchReplaceOutcome {
    pub tool: String,
    pub old_version: String,
    pub new_version: String,
    /// True when the old version folder was deleted cleanly.
    pub removed: bool,
    /// True when the old version was kept and marked "Pending removal".
    pub pending_removal: bool,
    /// OS processes still running from the old folder (if kept).
    #[serde(default)]
    pub running: Vec<RunningProcess>,
    /// Site hostnames configured to use the old version (if any).
    #[serde(default)]
    pub sites: Vec<String>,
    /// Friendly user-facing message when the old version was kept or removal failed.
    #[serde(default)]
    pub note: Option<String>,
    #[serde(default)]
    pub copied_items: Vec<String>,
    #[serde(default)]
    pub warnings: Vec<String>,
}

/// Returns `true` when `exe` is strictly inside `dir`, matching by full normalized path
/// (never by filename alone) so other PHP versions running in parallel never collide.
pub fn exe_path_in_dir(exe: &Path, dir: &Path) -> bool {
    let norm = |p: &Path| {
        let mut s = p.to_string_lossy().replace('/', "\\");
        while s.ends_with('\\') {
            s.pop();
        }
        s.to_ascii_lowercase()
    };
    let dir_norm = norm(dir);
    if dir_norm.is_empty() {
        return false;
    }
    let exe_norm = norm(exe);
    exe_norm
        .strip_prefix(&dir_norm)
        .is_some_and(|rest| rest.starts_with('\\'))
}

/// Find live OS processes whose executable path is strictly inside `dir`.
pub fn find_running_in_dir(dir: &Path) -> Vec<RunningProcess> {
    use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

    let mut sys = System::new();
    sys.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing().with_exe(UpdateKind::OnlyIfNotSet),
    );
    let mut found: Vec<RunningProcess> = sys
        .processes()
        .iter()
        .filter_map(|(pid, proc_info)| {
            let exe = proc_info.exe()?;
            if !exe_path_in_dir(exe, dir) {
                return None;
            }
            Some(RunningProcess {
                pid: pid.as_u32(),
                name: proc_info.name().to_string_lossy().to_string(),
                exe: exe.to_string_lossy().to_string(),
            })
        })
        .collect();
    found.sort_by_key(|p| p.pid);
    found
}

/// Translate raw OS delete failures into a plain-English user message with no OS error codes.
pub fn friendly_remove_error(tool: Tool, version: &str, raw: &str) -> String {
    let lower = raw.to_ascii_lowercase();
    if lower.contains("being used by another process")
        || lower.contains("os error 32")
        || lower.contains("os error 5")
        || lower.contains("access is denied")
        || lower.contains("permission denied")
    {
        format!(
            "{} {version} is still in use and was kept until stopped.",
            tool.display_name()
        )
    } else if lower.contains("not installed") || lower.contains("cannot find the path") {
        format!(
            "{} {version} has already been removed.",
            tool.display_name()
        )
    } else {
        format!(
            "{} {version} could not be removed right now and was marked pending removal.",
            tool.display_name()
        )
    }
}

/// Record `(tool, version)` as pending removal in `state.json`. Idempotent.
pub fn mark_pending_removal(
    paths: &AppPaths,
    tool: Tool,
    version: &str,
    replaced_by: Option<&str>,
) {
    let sp = state_file(paths);
    let Ok(_guard) = lock::acquire() else {
        return;
    };
    let Ok(mut st) = state::load(&sp) else {
        return;
    };
    if let Some(existing) = st
        .pending_removals
        .iter_mut()
        .find(|p| p.tool == tool.id() && p.version == version)
    {
        if replaced_by.is_some() {
            existing.replaced_by = replaced_by.map(str::to_string);
        }
    } else {
        st.pending_removals.push(PendingRemoval {
            tool: tool.id().to_string(),
            version: version.to_string(),
            replaced_by: replaced_by.map(str::to_string),
        });
    }
    let _ = state::save(&sp, &st);
}

/// Remove `(tool, version)` from `pending_removals` in `state.json` if present.
pub fn clear_pending_removal(paths: &AppPaths, tool: Tool, version: &str) {
    let sp = state_file(paths);
    let Ok(_guard) = lock::acquire() else {
        return;
    };
    let Ok(mut st) = state::load(&sp) else {
        return;
    };
    let before = st.pending_removals.len();
    st.pending_removals
        .retain(|p| !(p.tool == tool.id() && p.version == version));
    if st.pending_removals.len() != before {
        let _ = state::save(&sp, &st);
    }
}

fn branch_key_for_tool(tool: Tool, version: &str) -> String {
    let core = version.trim().trim_start_matches(['v', 'V']);
    let core = core.split('-').next().unwrap_or(core);
    let mut parts = core.split('.');
    let major = parts.next().unwrap_or(core);
    match tool {
        Tool::Node => major.to_string(),
        Tool::Python | Tool::Php => match parts.next() {
            Some(minor) => format!("{major}.{minor}"),
            None => major.to_string(),
        },
    }
}

/// Find older installed patches superseded by a strictly newer installed patch in the same
/// release line (Node `major`, Python/PHP `major.minor`).
pub fn find_superseded_installed(rt: &RuntimeManager) -> Vec<(Tool, String, String)> {
    let mut out = Vec::new();
    for tool in Tool::ALL {
        let installed = rt.installed_versions(tool.id());
        if installed.len() < 2 {
            continue;
        }
        let mut newest_by_branch: std::collections::BTreeMap<String, String> =
            std::collections::BTreeMap::new();
        for v in &installed {
            let key = branch_key_for_tool(tool, v);
            let replace = newest_by_branch.get(&key).is_none_or(|cur| {
                crate::runtime::compare_versions(v, cur) == std::cmp::Ordering::Greater
            });
            if replace {
                newest_by_branch.insert(key, v.clone());
            }
        }
        for v in installed {
            let key = branch_key_for_tool(tool, &v);
            if let Some(newest) = newest_by_branch.get(&key) {
                if crate::runtime::compare_versions(newest, &v) == std::cmp::Ordering::Greater {
                    out.push((tool, v, newest.clone()));
                }
            }
        }
    }
    out
}

/// Returns `true` when there are pending removals OR duplicate-branch installed patches
/// worth checking (cheap check so `status()` avoids calling `sysinfo` on idle polls).
pub fn has_auto_delete_candidates(paths: &AppPaths, rt: &RuntimeManager) -> bool {
    let sp = state_file(paths);
    let Ok(st) = state::load(&sp) else {
        return false;
    };
    if !st.auto_delete_old_patches {
        return false;
    }
    if !st.pending_removals.is_empty() {
        return true;
    }
    find_superseded_installed(rt)
        .into_iter()
        .any(|(tool, ver, _)| {
            let is_default = st.defaults.get(tool.id()).map(String::as_str) == Some(ver.as_str());
            let has_alias = st
                .aliases
                .iter()
                .any(|a| a.tool == tool.id() && a.version == ver);
            !is_default && !has_alias
        })
}

/// Try to remove any old patches marked "Pending removal" AND any unreferenced idle older
/// patches superseded by a newer patch in the same release line, once no process is using
/// them and no alias or default still points at them.
/// Returns removed `<tool>@<version>` IDs.
pub fn flush_pending_removals(paths: &AppPaths, rt: Arc<RuntimeManager>) -> Vec<String> {
    let sp = state_file(paths);
    let Ok(st) = state::load(&sp) else {
        return Vec::new();
    };
    if !st.auto_delete_old_patches {
        return Vec::new();
    }

    let mut removed_ids = Vec::new();
    let mut kept = Vec::new();
    let mut changed = false;

    for entry in st.pending_removals {
        let Ok(tool) = Tool::parse(&entry.tool) else {
            changed = true;
            continue;
        };
        let Ok(ver) = validate_version(&entry.version) else {
            changed = true;
            continue;
        };
        let dir = rt.version_dir(tool.id(), &ver);
        if !dir.exists() {
            if tool == Tool::Php {
                crate::php::cleanup_removed_ini_dir(paths, &ver);
            }
            changed = true;
            continue;
        }
        // Never remove a version still referenced by a default or alias.
        let is_default = st.defaults.get(tool.id()).map(String::as_str) == Some(ver.as_str());
        let has_alias = st
            .aliases
            .iter()
            .any(|a| a.tool == tool.id() && a.version == ver);
        if is_default || has_alias {
            kept.push(entry);
            continue;
        }
        if !find_running_in_dir(&dir).is_empty() {
            kept.push(entry);
            continue;
        }
        if rt.remove(tool.id(), &ver).is_ok() {
            if tool == Tool::Php {
                crate::php::cleanup_removed_ini_dir(paths, &ver);
            }
            removed_ids.push(format!("{}@{ver}", tool.id()));
            changed = true;
        } else {
            kept.push(entry);
        }
    }

    if changed {
        if let Ok(_guard) = lock::acquire() {
            if let Ok(mut latest) = state::load(&sp) {
                latest.pending_removals = kept;
                let _ = state::save(&sp, &latest);
            }
        }
    }

    // Also migrate and remove unreferenced idle older patches superseded by a newer patch
    // in the same release line (never touches defaults, aliased versions, or running ones).
    if let Ok(latest) = state::load(&sp) {
        if latest.auto_delete_old_patches {
            for (tool, old_v, new_v) in find_superseded_installed(&rt) {
                let id = format!("{}@{old_v}", tool.id());
                if removed_ids.contains(&id) {
                    continue;
                }
                let is_default =
                    latest.defaults.get(tool.id()).map(String::as_str) == Some(old_v.as_str());
                let has_alias = latest
                    .aliases
                    .iter()
                    .any(|a| a.tool == tool.id() && a.version == old_v);
                if is_default || has_alias {
                    continue;
                }
                let old_dir = rt.version_dir(tool.id(), &old_v);
                if !old_dir.exists() || !find_running_in_dir(&old_dir).is_empty() {
                    continue;
                }
                // Preserve any user overrides/extensions before deleting.
                let _ = migrate_patch_state(paths, rt.clone(), tool, &old_v, &new_v);
                if rt.remove(tool.id(), &old_v).is_ok() {
                    if tool == Tool::Php {
                        crate::php::cleanup_removed_ini_dir(paths, &old_v);
                    }
                    clear_pending_removal(paths, tool, &old_v);
                    removed_ids.push(id);
                }
            }
        }
    }

    removed_ids
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MigrationReport {
    pub tool: String,
    pub from: String,
    pub to: String,
    pub copied_items: Vec<String>,
    pub warnings: Vec<String>,
}

fn copy_file_if_missing(src: &Path, dst: &Path) -> Result<bool, Diagnostic> {
    if !src.is_file() || dst.exists() {
        return Ok(false);
    }
    if let Some(parent) = dst.parent() {
        std::fs::create_dir_all(parent).map_err(|e| Diagnostic {
            problem: "Could not create destination folder during patch migration.".into(),
            cause: format!("{}: {e}", parent.display()),
            fix: Some("Check write permissions on the OLS data directory.".into()),
        })?;
    }
    std::fs::copy(src, dst).map_err(|e| Diagnostic {
        problem: "Could not copy configuration file during patch migration.".into(),
        cause: format!("{} -> {}: {e}", src.display(), dst.display()),
        fix: Some("Check file permissions and try again.".into()),
    })?;
    Ok(true)
}

fn copy_dir_missing(src: &Path, dst: &Path, skip_names: &[&str]) -> Result<usize, Diagnostic> {
    if !src.is_dir() {
        return Ok(0);
    }
    std::fs::create_dir_all(dst).map_err(|e| Diagnostic {
        problem: "Could not create destination directory during patch migration.".into(),
        cause: format!("{}: {e}", dst.display()),
        fix: Some("Check write permissions on the OLS data directory.".into()),
    })?;
    let mut count = 0usize;
    let entries = std::fs::read_dir(src).map_err(|e| Diagnostic {
        problem: "Could not read source directory during patch migration.".into(),
        cause: format!("{}: {e}", src.display()),
        fix: None,
    })?;
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if skip_names
            .iter()
            .any(|s| s.eq_ignore_ascii_case(name.as_str()))
        {
            continue;
        }
        let s_path = entry.path();
        let d_path = dst.join(&name);
        if s_path.is_dir() {
            count += copy_dir_missing(&s_path, &d_path, &[])?;
        } else if s_path.is_file() && copy_file_if_missing(&s_path, &d_path)? {
            count += 1;
        }
    }
    Ok(count)
}

/// Migrate user configuration and extra extensions/packages from `old_version` to `new_version`.
/// Never overwrites files that already exist in `new_version`.
pub fn migrate_patch_state(
    paths: &AppPaths,
    rt: Arc<RuntimeManager>,
    tool: Tool,
    old_version: &str,
    new_version: &str,
) -> Result<MigrationReport, Diagnostic> {
    let old_v = validate_version(old_version)?;
    let new_v = validate_version(new_version)?;
    if old_v == new_v {
        return Ok(MigrationReport {
            tool: tool.id().into(),
            from: old_v,
            to: new_v,
            ..Default::default()
        });
    }

    let mut report = MigrationReport {
        tool: tool.id().into(),
        from: old_v.clone(),
        to: new_v.clone(),
        ..Default::default()
    };

    match tool {
        Tool::Php => {
            let old_ini = paths.services_dir().join("php").join(&old_v);
            let new_ini = paths.services_dir().join("php").join(&new_v);
            for file in ["extensions.json", "overrides.ini", "xdebug.json"] {
                if copy_file_if_missing(&old_ini.join(file), &new_ini.join(file))? {
                    report.copied_items.push(file.to_string());
                }
            }
            let conf_count =
                copy_dir_missing(&old_ini.join("conf.d"), &new_ini.join("conf.d"), &[])?;
            if conf_count > 0 {
                report
                    .copied_items
                    .push(format!("conf.d ({conf_count} file(s))"));
            }

            // Copy any extra PECL extension DLLs missing from the new patch build.
            let old_ext = paths.runtimes_dir().join("php").join(&old_v).join("ext");
            let new_ext = paths.runtimes_dir().join("php").join(&new_v).join("ext");
            let ext_count = copy_dir_missing(&old_ext, &new_ext, &[])?;
            if ext_count > 0 {
                report
                    .copied_items
                    .push(format!("ext ({ext_count} extra DLL(s))"));
            }

            // Regenerate php.ini using existing PhpPools logic when new runtime is present.
            let new_php_exe = paths
                .runtimes_dir()
                .join("php")
                .join(&new_v)
                .join("php.exe");
            if new_php_exe.is_file() {
                let supervisor = Arc::new(crate::process::ProcessSupervisor::new());
                let pools = crate::php::PhpPools::new(paths.clone(), rt, supervisor);
                match pools.write_ini(&new_v) {
                    Ok(_) => report.copied_items.push("php.ini (regenerated)".into()),
                    Err(e) => report
                        .warnings
                        .push(format!("Could not regenerate php.ini for {new_v}: {e}")),
                }
            }
        }
        Tool::Python => {
            let old_dir = paths.runtimes_dir().join("python").join(&old_v);
            let new_dir = paths.runtimes_dir().join("python").join(&new_v);
            let old_site = old_dir.join("Lib").join("site-packages");
            if old_site.is_dir() {
                let _ = python_pip::enable_site_packages(&new_dir)?;
                let site_count =
                    copy_dir_missing(&old_site, &new_dir.join("Lib").join("site-packages"), &[])?;
                if site_count > 0 {
                    report
                        .copied_items
                        .push(format!("Lib/site-packages ({site_count} file(s))"));
                }
                let scripts_count =
                    copy_dir_missing(&old_dir.join("Scripts"), &new_dir.join("Scripts"), &[])?;
                if scripts_count > 0 {
                    report
                        .copied_items
                        .push(format!("Scripts ({scripts_count} file(s))"));
                }
            }
        }
        Tool::Node => {
            let old_nm = paths
                .runtimes_dir()
                .join("node")
                .join(&old_v)
                .join("node_modules");
            let new_nm = paths
                .runtimes_dir()
                .join("node")
                .join(&new_v)
                .join("node_modules");
            // Keep the new Node's own npm & corepack; copy any extra global packages.
            let nm_count = copy_dir_missing(&old_nm, &new_nm, &["npm", "corepack"])?;
            if nm_count > 0 {
                report
                    .copied_items
                    .push(format!("node_modules ({nm_count} file(s))"));
            }
        }
    }

    Ok(report)
}

/// Shared patch replacement flow used by both the main app and OLS Version Manager:
/// 1. Verify `new_version` is installed so aliases/default can never point at a missing folder.
/// 2. Copy settings & extensions (`migrate_patch_state`).
/// 3. Re-point any aliases referencing `old_version` and move the default if `old_version` was default.
/// 4. Check live OS processes inside `old_version`'s folder by full path:
///    - Nothing running -> remove `old_version` and clean stale PHP ini files.
///    - Something running (or removal fails) -> keep `old_version`, mark it "Pending removal",
///      and return a friendly non-error outcome.
///
/// Stopping running services is never performed silently here; callers that explicitly
/// confirmed stopping must stop them before calling `replace_patch`.
pub fn replace_patch(
    paths: &AppPaths,
    rt: Arc<RuntimeManager>,
    mgr: &PathMgr,
    tool: Tool,
    old_version: &str,
    new_version: &str,
    sites: Vec<String>,
) -> Result<PatchReplaceOutcome, Diagnostic> {
    let old_v = validate_version(old_version)?;
    let new_v = validate_version(new_version)?;
    if old_v == new_v {
        return Ok(PatchReplaceOutcome {
            tool: tool.id().into(),
            old_version: old_v,
            new_version: new_v,
            sites,
            ..Default::default()
        });
    }

    // Refuse to move aliases or default unless the new version is actually installed.
    if rt.binary_path(tool.id(), &new_v).is_none() {
        return Err(Diagnostic {
            problem: format!("{} {new_v} is not installed.", tool.display_name()),
            cause: "Cannot replace an older patch before the new version finishes installing."
                .into(),
            fix: Some("Wait for the install to complete, then try updating again.".into()),
        });
    }

    // Step 1: Copy settings & extensions.
    let report = migrate_patch_state(paths, rt.clone(), tool, &old_v, &new_v)?;

    // Step 2: Move aliases pointing at `old_v` and switch default if `old_v` was default.
    let st = state::load(&state_file(paths))?;
    let aliases_to_move: Vec<String> = st
        .aliases
        .iter()
        .filter(|a| a.tool == tool.id() && a.version == old_v)
        .map(|a| a.name.clone())
        .collect();
    for name in aliases_to_move {
        mgr.set_alias(&name, tool, &new_v)?;
    }
    if st.defaults.get(tool.id()).map(String::as_str) == Some(old_v.as_str()) {
        mgr.set_default(tool, &new_v)?;
    }

    // Step 3: Check running processes inside the old folder by full executable path.
    let old_dir = rt.version_dir(tool.id(), &old_v);
    let running = find_running_in_dir(&old_dir);
    if !running.is_empty() {
        mark_pending_removal(paths, tool, &old_v, Some(&new_v));
        let note = format!(
            "Installed {} {new_v}. {old_v} is still running and was kept until stopped.",
            tool.display_name()
        );
        return Ok(PatchReplaceOutcome {
            tool: tool.id().into(),
            old_version: old_v,
            new_version: new_v,
            removed: false,
            pending_removal: true,
            running,
            sites,
            note: Some(note),
            copied_items: report.copied_items,
            warnings: report.warnings,
        });
    }

    // If the old directory is already gone, clean up metadata and finish cleanly.
    if !old_dir.exists() {
        if tool == Tool::Php {
            crate::php::cleanup_removed_ini_dir(paths, &old_v);
        }
        clear_pending_removal(paths, tool, &old_v);
        return Ok(PatchReplaceOutcome {
            tool: tool.id().into(),
            old_version: old_v,
            new_version: new_v,
            removed: true,
            pending_removal: false,
            running: Vec::new(),
            sites,
            note: None,
            copied_items: report.copied_items,
            warnings: report.warnings,
        });
    }

    // Step 4: Remove the old patch folder; if deletion fails, mark pending removal gracefully.
    match rt.remove(tool.id(), &old_v) {
        Ok(()) => {
            if tool == Tool::Php {
                crate::php::cleanup_removed_ini_dir(paths, &old_v);
            }
            clear_pending_removal(paths, tool, &old_v);
            Ok(PatchReplaceOutcome {
                tool: tool.id().into(),
                old_version: old_v,
                new_version: new_v,
                removed: true,
                pending_removal: false,
                running: Vec::new(),
                sites,
                note: None,
                copied_items: report.copied_items,
                warnings: report.warnings,
            })
        }
        Err(raw_err) => {
            mark_pending_removal(paths, tool, &old_v, Some(&new_v));
            let note = friendly_remove_error(tool, &old_v, &raw_err);
            Ok(PatchReplaceOutcome {
                tool: tool.id().into(),
                old_version: old_v,
                new_version: new_v,
                removed: false,
                pending_removal: true,
                running: Vec::new(),
                sites,
                note: Some(note),
                copied_items: report.copied_items,
                warnings: report.warnings,
            })
        }
    }
}
