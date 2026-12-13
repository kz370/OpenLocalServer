//! Preserve user configuration and installed extensions/packages when replacing an old patch
//! version with a newer patch in the same release line (e.g. PHP 8.3.35 -> 8.3.36).

use std::path::Path;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use super::python_pip;
use super::{validate_version, Tool};
use crate::error::Diagnostic;
use crate::paths::AppPaths;
use crate::runtime::RuntimeManager;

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
