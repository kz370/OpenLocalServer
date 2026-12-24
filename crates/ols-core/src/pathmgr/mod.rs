//! Windows PATH Version Manager for Python, Node.js, PHP, and Composer.
//!
//! Exposes stable junction directories (`<data>/pathmgr/current/{python,node,php}`),
//! `<data>/pathmgr/aliases`, and `<data>/pathmgr/composer` on the user PATH so switching
//! default versions only retargets a junction and keeps working when OLS is closed.

pub mod alias;
pub mod cache;
pub mod composer;
pub mod envstore;
pub mod junction;
pub mod lock;
pub mod migrate;
pub mod pathstr;
pub mod plugins;
pub mod python_pip;
pub mod state;

#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

/// Generate a collision-free temporary file path inside `dir` for atomic renames.
pub(super) fn unique_tmp_path(dir: &Path, name: &str) -> PathBuf {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    dir.join(format!(".{name}.tmp.{}.{n}", std::process::id()))
}

use serde::{Deserialize, Serialize};

use crate::error::Diagnostic;
use crate::paths::AppPaths;
use crate::runtime::RuntimeManager;

pub use envstore::{is_elevated, EnvScope, EnvStore, MemEnvStore, WinRegistryEnvStore};
pub use pathstr::{RegKind, Shadow};
pub use state::{Alias, ComposerState, PathState, PendingRemoval};

pub const SETTING_MCP_WRITE: &str = "pathmgr.mcp_write.enabled";

/// Supported PATH-managed runtime families.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tool {
    Python,
    Node,
    Php,
}

impl Tool {
    pub fn parse(raw: &str) -> Result<Self, Diagnostic> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "python" => Ok(Tool::Python),
            "node" => Ok(Tool::Node),
            "php" => Ok(Tool::Php),
            other => Err(Diagnostic {
                problem: format!("Unsupported runtime \"{other}\"."),
                cause: "The PATH version manager only manages python, node, and php.".into(),
                fix: Some("Specify one of: python, node, php.".into()),
            }),
        }
    }

    pub fn id(&self) -> &'static str {
        match self {
            Tool::Python => "python",
            Tool::Node => "node",
            Tool::Php => "php",
        }
    }

    pub fn exe(&self) -> &'static str {
        match self {
            Tool::Python => "python.exe",
            Tool::Node => "node.exe",
            Tool::Php => "php.exe",
        }
    }

    pub fn display_name(&self) -> &'static str {
        match self {
            Tool::Python => "Python",
            Tool::Node => "Node.js",
            Tool::Php => "PHP",
        }
    }

    pub const ALL: [Tool; 3] = [Tool::Python, Tool::Node, Tool::Php];
}

/// Validate a version string against `^[0-9A-Za-z._+-]{1,40}$`.
pub fn validate_version(version: &str) -> Result<String, Diagnostic> {
    let trimmed = version.trim();
    let ok = !trimmed.is_empty()
        && trimmed.len() <= 40
        && trimmed
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '+' | '-'));
    if !ok || trimmed.contains("..") {
        return Err(Diagnostic {
            problem: format!("Invalid version string \"{trimmed}\"."),
            cause: "Version strings must be 1–40 characters of letters, digits, '.', '_', '+', or '-' without '..'.".into(),
            fix: Some("Choose a version listed by OLS.".into()),
        });
    }
    Ok(trimmed.to_string())
}

pub fn pathmgr_dir(paths: &AppPaths) -> PathBuf {
    paths.data_dir().join("pathmgr")
}

pub fn current_dir(paths: &AppPaths) -> PathBuf {
    pathmgr_dir(paths).join("current")
}

pub fn aliases_dir(paths: &AppPaths) -> PathBuf {
    pathmgr_dir(paths).join("aliases")
}

pub fn composer_dir(paths: &AppPaths) -> PathBuf {
    pathmgr_dir(paths).join("composer")
}

pub fn backups_dir(paths: &AppPaths) -> PathBuf {
    pathmgr_dir(paths).join("backups")
}

pub fn state_file(paths: &AppPaths) -> PathBuf {
    pathmgr_dir(paths).join("state.json")
}

/// The fixed directories OLS places on PATH in priority order.
pub fn managed_path_entries(paths: &AppPaths) -> Vec<PathBuf> {
    let cur = current_dir(paths);
    vec![
        cur.join("python"),
        cur.join("python").join("Scripts"),
        cur.join("node"),
        cur.join("php"),
        aliases_dir(paths),
        composer_dir(paths),
    ]
}

fn default_auto_delete() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AliasStatus {
    pub name: String,
    pub tool: String,
    pub version: String,
    pub broken: bool,
    #[serde(default)]
    pub warning: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ComposerPhpInfo {
    /// Active default PHP version invoked via `current/php/php.exe`.
    pub version: String,
    /// Directory containing the `php.ini` loaded by Composer, when present.
    #[serde(default)]
    pub ini_dir: Option<String>,
    /// True when the backing `php.exe` and `php.ini` exist and no conflicting global `PHPRC` remains.
    pub healthy: bool,
    /// Set when a global `PHPRC` overrides or conflicts with the active PHP version.
    #[serde(default)]
    pub phprc_override: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PathStatus {
    pub defaults: BTreeMap<String, Option<String>>,
    pub aliases: Vec<AliasStatus>,
    pub composer: Option<ComposerState>,
    #[serde(default)]
    pub composer_php: Option<ComposerPhpInfo>,
    #[serde(default)]
    pub phprc_warning: Option<String>,
    #[serde(default)]
    pub pending_removals: Vec<PendingRemoval>,
    #[serde(default = "default_auto_delete")]
    pub auto_delete_old_patches: bool,
    pub path_ok: bool,
    pub system_priority: bool,
    pub shadowed: Vec<Shadow>,
    pub managed_dirs: Vec<String>,
}

pub struct PathMgr {
    paths: AppPaths,
    store: Box<dyn EnvStore>,
    rt: Arc<RuntimeManager>,
}

impl PathMgr {
    pub fn new(paths: AppPaths, store: Box<dyn EnvStore>, rt: Arc<RuntimeManager>) -> Self {
        Self { paths, store, rt }
    }

    /// Construct a `PathMgr` backed by the real Windows registry.
    pub fn system(paths: AppPaths, rt: Arc<RuntimeManager>) -> Self {
        Self::new(paths, Box::new(WinRegistryEnvStore), rt)
    }

    pub fn paths(&self) -> &AppPaths {
        &self.paths
    }

    pub fn rt(&self) -> &Arc<RuntimeManager> {
        &self.rt
    }

    fn state_path(&self) -> PathBuf {
        state_file(&self.paths)
    }

    fn our_entries(&self) -> Vec<PathBuf> {
        managed_path_entries(&self.paths)
    }

    /// Only the managed PATH entries that currently exist on disk, so we never add dead
    /// folders (such as `current\python` when no default Python is selected) to PATH.
    fn active_entries(&self) -> Vec<PathBuf> {
        self.our_entries()
            .into_iter()
            .filter(|p| p.exists())
            .collect()
    }

    fn tool_runtimes_dir(&self, tool: Tool) -> PathBuf {
        self.paths.runtimes_dir().join(tool.id())
    }

    fn junction_path(&self, tool: Tool) -> PathBuf {
        current_dir(&self.paths).join(tool.id())
    }

    fn php_ini_junction_path(&self) -> PathBuf {
        current_dir(&self.paths).join("php-ini")
    }

    /// Ensure `services/php/<version>/php.ini` (and its managed runtime mirror) exist and
    /// `pathmgr/current/php-ini` points at `services/php/<version>`.
    fn ensure_php_ini_ready(&self, version: &str) -> Result<PathBuf, Diagnostic> {
        let services_php = self.paths.services_dir().join("php");
        let target = services_php.join(version);
        if self.rt.binary_path("php", version).is_some() {
            let supervisor = Arc::new(crate::process::ProcessSupervisor::new());
            let pools = crate::php::PhpPools::new(self.paths.clone(), self.rt.clone(), supervisor);
            if let Err(e) = pools.write_ini(version) {
                tracing::warn!(version = %version, error = %e, "could not generate php.ini for default PHP");
            }
        }
        if target.is_dir() {
            junction::retarget(&self.php_ini_junction_path(), &target, &services_php)?;
        }
        Ok(target)
    }

    /// If `raw` points inside an OLS-managed `<data>/services/php/<version>`, return `<version>`.
    /// Checks both this install's data directory and other OLS installs (e.g. an installed app
    /// alongside a dev build) so stale `PHPRC` values from another OLS root are still cleared.
    /// Never matches files at the root of `services/php/` or unrelated user folders.
    fn extract_ols_php_ini_version(&self, raw: &str) -> Option<String> {
        let root = self
            .paths
            .services_dir()
            .join("php")
            .to_string_lossy()
            .replace('\\', "/")
            .trim_end_matches('/')
            .to_ascii_lowercase();
        let cleaned = raw
            .trim()
            .trim_matches('"')
            .replace('\\', "/")
            .trim_end_matches('/')
            .to_ascii_lowercase();
        let prefix = format!("{root}/");
        if let Some(rest) = cleaned.strip_prefix(&prefix) {
            let seg = rest.split('/').next()?.trim();
            if seg.is_empty()
                || seg.eq_ignore_ascii_case("ols-dumps.php")
                || seg.eq_ignore_ascii_case("ols-prepend.php")
            {
                return None;
            }
            return Some(seg.to_string());
        }

        // Also match another OLS install's `<data>/services/php/<version>` directory.
        let path = Path::new(raw.trim().trim_matches('"'));
        let ver = path.file_name()?.to_string_lossy().trim().to_string();
        if ver.is_empty()
            || ver.eq_ignore_ascii_case("ols-dumps.php")
            || ver.eq_ignore_ascii_case("ols-prepend.php")
        {
            return None;
        }
        let php_dir = path.parent()?;
        if !php_dir
            .file_name()
            .is_some_and(|n| n.eq_ignore_ascii_case("php"))
        {
            return None;
        }
        let services_dir = php_dir.parent()?;
        if !services_dir
            .file_name()
            .is_some_and(|n| n.eq_ignore_ascii_case("services"))
        {
            return None;
        }
        let data_dir = services_dir.parent()?;
        let has_ols_marker = data_dir.join("app.db").is_file()
            || data_dir.join("pathmgr").is_dir()
            || php_dir.join("ols-prepend.php").is_file();
        let has_ols_ini = std::fs::read_to_string(path.join("php.ini"))
            .ok()
            .is_some_and(|s| s.starts_with("; Generated by OLS"));
        if has_ols_marker || has_ols_ini {
            return Some(ver);
        }
        None
    }

    /// Clear any User-level `PHPRC` pointing inside OLS's `services/php/<version>` so global
    /// `PHPRC` can never pin PHP/Composer to a deleted or mismatched version.
    /// Returns `(warning, override)` when a System-level or un-clearable `PHPRC` still conflicts.
    fn heal_global_phprc(&self, default_php: Option<&str>) -> (Option<String>, Option<String>) {
        let mut warning = None;
        let mut phprc_override = None;

        if let Ok(Some((user_phprc, _))) = self.store.read_var(EnvScope::User, "PHPRC") {
            let trimmed = user_phprc.trim();
            if !trimmed.is_empty() {
                if let Some(ver) = self.extract_ols_php_ini_version(trimmed) {
                    match self.store.delete_var(EnvScope::User, "PHPRC") {
                        Ok(true) => {
                            self.store.broadcast();
                            tracing::info!(
                                stale_version = %ver,
                                phprc = %trimmed,
                                "cleared OLS-managed user PHPRC so PHP versions stay isolated"
                            );
                        }
                        Ok(false) => {}
                        Err(e) => {
                            phprc_override = Some(trimmed.to_string());
                            warning = Some(format!(
                                "User environment variable PHPRC points to \"{trimmed}\", and OLS could not clear it ({}). Remove PHPRC from User Environment Variables.",
                                e.cause
                            ));
                        }
                    }
                } else if !Path::new(trimmed).is_dir() {
                    phprc_override = Some(trimmed.to_string());
                    warning = Some(format!(
                        "User environment variable PHPRC points to missing folder \"{trimmed}\". Remove or update it so PHP and Composer load the right php.ini."
                    ));
                } else if default_php.is_some() {
                    phprc_override = Some(trimmed.to_string());
                }
            }
        }

        if let Ok(Some((sys_phprc, _))) = self.store.read_var(EnvScope::System, "PHPRC") {
            let trimmed = sys_phprc.trim();
            if !trimmed.is_empty() {
                let is_ols = self.extract_ols_php_ini_version(trimmed);
                if is_ols.is_some() && self.store.can_edit_system() {
                    if let Ok(true) = self.store.delete_var(EnvScope::System, "PHPRC") {
                        self.store.broadcast();
                        tracing::info!(
                            phprc = %trimmed,
                            "cleared OLS-managed system PHPRC while elevated"
                        );
                    }
                } else {
                    let mismatched = is_ols
                        .as_deref()
                        .is_some_and(|v| default_php.is_none_or(|d| !v.eq_ignore_ascii_case(d)));
                    if mismatched || !Path::new(trimmed).is_dir() {
                        phprc_override = Some(trimmed.to_string());
                        warning = Some(format!(
                            "System environment variable PHPRC points to \"{trimmed}\", which overrides PHP and Composer. Remove it from System Environment Variables (requires Administrator)."
                        ));
                    } else if is_ols.is_none() && default_php.is_some() && phprc_override.is_none()
                    {
                        phprc_override = Some(trimmed.to_string());
                    }
                }
            }
        }

        (warning, phprc_override)
    }

    /// Read current PATH manager status, self-healing missing alias shims when target exists,
    /// and flushing any pending patch removals whose processes have exited.
    pub fn status(&self) -> Result<PathStatus, Diagnostic> {
        if migrate::has_auto_delete_candidates(&self.paths, &self.rt) {
            let _ = migrate::flush_pending_removals(&self.paths, self.rt.clone());
        }
        let mut st = state::load(&self.state_path())?;
        let mut defaults = BTreeMap::new();
        for tool in Tool::ALL {
            let mut active = st.defaults.get(tool.id()).cloned();
            if active.is_none() {
                if let Ok(Some(target)) = junction::read_target(&self.junction_path(tool)) {
                    if let Some(ver) = target.file_name().map(|n| n.to_string_lossy().to_string()) {
                        active = Some(ver);
                    }
                }
            }
            defaults.insert(tool.id().to_string(), active);
        }

        let our_dirs = self.our_entries();
        let active_dirs = self.active_entries();
        let check_dirs = if active_dirs.is_empty() {
            &our_dirs
        } else {
            &active_dirs
        };
        let (user_path, _) = self
            .store
            .read(EnvScope::User)
            .unwrap_or_else(|_| (String::new(), RegKind::ExpandSz));
        let (sys_path, _) = self
            .store
            .read(EnvScope::System)
            .unwrap_or_else(|_| (String::new(), RegKind::ExpandSz));
        let path_ok = pathstr::contains_all(&user_path, check_dirs)
            || pathstr::contains_all_first(&sys_path, check_dirs);

        let sys_entries = pathstr::split_entries(&sys_path);
        let tools_spec = [
            ("python", "python.exe"),
            ("node", "node.exe"),
            ("php", "php.exe"),
        ];
        let shadowed = if pathstr::contains_all_first(&sys_path, check_dirs) {
            Vec::new()
        } else {
            pathstr::find_shadowing(&sys_entries, &tools_spec, &our_dirs)
        };

        let a_dir = aliases_dir(&self.paths);
        let mut alias_statuses = Vec::new();
        let mut combined_entries: Vec<&str> = Vec::new();
        combined_entries.extend(sys_entries.iter().copied());
        let user_entries = pathstr::split_entries(&user_path);
        combined_entries.extend(user_entries.iter().copied());

        for a in &st.aliases {
            let bin_dir = Tool::parse(&a.tool)
                .ok()
                .and_then(|t| self.rt.bin_dir(t.id(), &a.version));
            let broken = bin_dir.is_none();
            if let Some(dir) = &bin_dir {
                let (cmd_p, sh_p) = alias::shim_paths(&a_dir, &a.name);
                if !cmd_p.exists() || !sh_p.exists() {
                    if let Ok(t) = Tool::parse(&a.tool) {
                        let _ = alias::write_shims(&a_dir, &a.name, dir, t.exe());
                        if t == Tool::Node {
                            let _ = alias::write_node_companion_shims(&a_dir, &a.name, dir);
                        }
                    }
                } else if a.tool == Tool::Php.id() {
                    let stale = std::fs::read_to_string(&cmd_p)
                        .map(|c| !c.contains("PHPRC="))
                        .unwrap_or(true)
                        || std::fs::read_to_string(&sh_p)
                            .map(|c| !c.contains("unset PHPRC"))
                            .unwrap_or(true);
                    if stale {
                        if let Ok(_guard) = lock::acquire() {
                            let _ = alias::write_shims(&a_dir, &a.name, dir, Tool::Php.exe());
                        }
                    }
                } else if a.tool == Tool::Node.id() {
                    for (comp, cmd_exe, _) in alias::node_companion_names(&a.name) {
                        let (c_cmd, c_sh) = alias::shim_paths(&a_dir, &comp);
                        if dir.join(cmd_exe).is_file() && (!c_cmd.exists() || !c_sh.exists()) {
                            let _ = alias::write_node_companion_shims(&a_dir, &a.name, dir);
                            break;
                        }
                    }
                }
            }
            let warning = alias::check_path_collision(&a.name, &combined_entries, &our_dirs);
            alias_statuses.push(AliasStatus {
                name: a.name.clone(),
                tool: a.tool.clone(),
                version: a.version.clone(),
                broken,
                warning,
            });
        }

        let default_php = defaults
            .get("php")
            .and_then(|v| v.as_deref())
            .map(str::to_string);
        if let Some(ref php_ver) = default_php {
            let ini_dir = self.paths.services_dir().join("php").join(php_ver);
            let rt_dir = self.rt.install_dir("php", php_ver);
            let need_ini_write = !ini_dir.join("php.ini").is_file()
                || (rt_dir.join("php.exe").is_file() && !rt_dir.join("php.ini").is_file());
            let need_junction = junction::read_target(&self.php_ini_junction_path())
                .ok()
                .flatten()
                .and_then(|t| t.file_name().map(|n| n.to_string_lossy().to_string()))
                .as_deref()
                != Some(php_ver.as_str());
            if need_ini_write || need_junction {
                let _ = self.ensure_php_ini_ready(php_ver);
            }
        }

        // Fill in the real Composer version if an older state stored only "latest" / "lts",
        // and self-heal stale Composer shims so they always isolate PHPRC.
        if let Some(ref mut comp) = st.composer {
            let channel = if comp.channel == "lts" {
                composer::ComposerChannel::Lts22
            } else {
                composer::ComposerChannel::Latest
            };
            let comp_dir = composer_dir(&self.paths);
            if composer::shims_need_refresh(&comp_dir, channel) {
                if let Ok(_guard) = lock::acquire() {
                    let _ = composer::write_shims(&comp_dir, channel);
                }
            }
            if comp.version.is_empty() || comp.version == "latest" || comp.version == "lts" {
                if let Some(ref php_ver) = default_php {
                    if let Some(php_exe) = self.rt.binary_path("php", php_ver) {
                        let phar = comp_dir.join(channel.phar_filename());
                        if let Some(real_ver) = composer::detect_version(&php_exe, &phar) {
                            comp.version = real_ver;
                            let _ = state::save(&self.state_path(), &st);
                        }
                    }
                }
            }
        }

        let (phprc_warning, phprc_override) = self.heal_global_phprc(default_php.as_deref());
        let composer_php = if st.composer.is_some() {
            default_php.as_deref().map(|php_ver| {
                let ini_path = self.paths.services_dir().join("php").join(php_ver);
                let ini_exists = ini_path.join("php.ini").is_file();
                let exe_exists = self.rt.binary_path("php", php_ver).is_some();
                ComposerPhpInfo {
                    version: php_ver.to_string(),
                    ini_dir: ini_exists.then(|| ini_path.to_string_lossy().to_string()),
                    healthy: exe_exists && ini_exists && phprc_override.is_none(),
                    phprc_override: phprc_override.clone(),
                }
            })
        } else {
            None
        };

        // Sync system_priority flag if state disagrees with actual HKLM state.
        if st.system_priority && !pathstr::contains_all_first(&sys_path, check_dirs) {
            st.system_priority = false;
        }

        Ok(PathStatus {
            defaults,
            aliases: alias_statuses,
            composer: st.composer,
            composer_php,
            phprc_warning,
            pending_removals: st.pending_removals,
            auto_delete_old_patches: st.auto_delete_old_patches,
            path_ok,
            system_priority: st.system_priority,
            shadowed,
            managed_dirs: our_dirs
                .into_iter()
                .map(|p| p.to_string_lossy().to_string())
                .collect(),
        })
    }

    /// Idempotently place only existing OLS directories on the user PATH and prune dead ones.
    /// Skips adding duplicates when System PATH already has active OLS entries first.
    /// Broadcasts `WM_SETTINGCHANGE` only if the PATH string actually changed.
    pub fn ensure_path_entries(&self) -> Result<bool, Diagnostic> {
        let our_dirs = self.our_entries();
        let active_dirs = self.active_entries();
        let to_add = if active_dirs.is_empty() {
            &our_dirs
        } else {
            &active_dirs
        };
        if let Ok((sys_cur, _)) = self.store.read(EnvScope::System) {
            if pathstr::contains_all_first(&sys_cur, to_add) {
                return Ok(false);
            }
        }
        let (current, kind) = self.store.read(EnvScope::User)?;
        let cleaned = pathstr::remove_ours(&current, &our_dirs);
        let updated = pathstr::prepend_unique(&cleaned, to_add);
        if updated == current {
            return Ok(false);
        }
        let _ = envstore::backup_once(&backups_dir(&self.paths), self.store.as_ref(), false)?;
        self.store.write(EnvScope::User, &updated, kind)?;
        self.store.broadcast();
        Ok(true)
    }

    /// Repair OLS's managed entries on the user PATH even when no default is currently set.
    pub fn repair_path(&self) -> Result<PathStatus, Diagnostic> {
        let _guard = lock::acquire()?;
        self.ensure_path_entries()?;
        self.status()
    }

    /// Copy user configuration and extra extensions/packages from an old patch to a new patch.
    pub fn migrate_patch_state(
        &self,
        tool: Tool,
        old_version: &str,
        new_version: &str,
    ) -> Result<migrate::MigrationReport, Diagnostic> {
        migrate::migrate_patch_state(&self.paths, self.rt.clone(), tool, old_version, new_version)
    }

    pub fn replace_patch(
        &self,
        tool: Tool,
        old_version: &str,
        new_version: &str,
        sites: Vec<String>,
    ) -> Result<migrate::PatchReplaceOutcome, Diagnostic> {
        migrate::replace_patch(
            &self.paths,
            self.rt.clone(),
            self,
            tool,
            old_version,
            new_version,
            sites,
        )
    }

    pub fn flush_pending_removals(&self) -> Vec<String> {
        migrate::flush_pending_removals(&self.paths, self.rt.clone())
    }

    /// Persist whether kept old patches should be auto-deleted once no process uses them.
    /// Enabling this immediately flushes any idle pending removals.
    pub fn set_auto_delete_old_patches(&self, enabled: bool) -> Result<PathStatus, Diagnostic> {
        let _guard = lock::acquire()?;
        let mut st = state::load(&self.state_path())?;
        st.auto_delete_old_patches = enabled;
        state::save(&self.state_path(), &st)?;
        drop(_guard);
        self.status()
    }

    /// Enable `site-packages` and install `pip` into an OLS-managed Python version.
    pub fn ensure_python_pip(&self, version: &str) -> Result<(), Diagnostic> {
        let version = validate_version(version)?;
        let py_dir = self
            .rt
            .bin_dir("python", &version)
            .ok_or_else(|| Diagnostic {
                problem: format!("Python {version} is not installed."),
                cause: "pip can only be installed into an installed OLS-managed Python version."
                    .into(),
                fix: Some("Install this Python version first.".into()),
            })?;
        python_pip::install_pip(&py_dir, &self.rt)
    }

    /// Set the default version for `tool` (junction retarget + ensure PATH + Composer if PHP).
    pub fn set_default(&self, tool: Tool, version: &str) -> Result<PathStatus, Diagnostic> {
        let _guard = lock::acquire()?;
        let version = validate_version(version)?;
        let installed = self.rt.installed_versions(tool.id());
        if !installed.iter().any(|v| v == &version) {
            return Err(Diagnostic {
                problem: format!("{} {version} is not installed.", tool.display_name()),
                cause: "Only installed OLS-managed versions can be set as default.".into(),
                fix: Some("Install this version first, then click \"Set as default\".".into()),
            });
        }

        let target = self.rt.version_dir(tool.id(), &version);
        let allowed_parent = self.tool_runtimes_dir(tool);
        junction::retarget(&self.junction_path(tool), &target, &allowed_parent)?;

        self.ensure_path_entries()?;

        let mut st = state::load(&self.state_path())?;
        st.defaults.insert(tool.id().to_string(), version.clone());
        st.backup_taken = true;

        if tool == Tool::Php {
            let _ = self.ensure_php_ini_ready(&version);
            let _ = self.heal_global_phprc(Some(&version));
            if let Some(php_bin_dir) = self.rt.bin_dir("php", &version) {
                composer::check_php_openssl(&php_bin_dir, &version)?;
                let channel = composer::choose_channel(&version);
                let comp_dir = composer_dir(&self.paths);
                let mut comp_state =
                    composer::ensure_phar(&comp_dir, &self.rt, channel, st.composer.as_ref())?;
                if let Some(php_exe) = self.rt.binary_path("php", &version) {
                    let phar = comp_dir.join(channel.phar_filename());
                    if let Some(real_ver) = composer::detect_version(&php_exe, &phar) {
                        comp_state.version = real_ver;
                    }
                }
                composer::write_shims(&comp_dir, channel)?;
                st.composer = Some(comp_state);
            }
        }

        state::save(&self.state_path(), &st)?;
        self.status()
    }

    /// Clear the default version for `tool` (removes junction; keeps PATH entry).
    pub fn clear_default(&self, tool: Tool) -> Result<PathStatus, Diagnostic> {
        let _guard = lock::acquire()?;
        junction::remove_junction(&self.junction_path(tool))?;
        let mut st = state::load(&self.state_path())?;
        st.defaults.remove(tool.id());
        if tool == Tool::Php {
            let _ = junction::remove_junction(&self.php_ini_junction_path());
            composer::remove_shims(&composer_dir(&self.paths))?;
            st.composer = None;
        }
        state::save(&self.state_path(), &st)?;
        let _ = self.ensure_path_entries();
        self.status()
    }

    /// Create or re-point a custom command name alias pinned to an installed version.
    pub fn set_alias(
        &self,
        name: &str,
        tool: Tool,
        version: &str,
    ) -> Result<PathStatus, Diagnostic> {
        let _guard = lock::acquire()?;
        let valid_name = alias::validate_name(name)?;
        let version = validate_version(version)?;
        let bin_dir = self
            .rt
            .bin_dir(tool.id(), &version)
            .ok_or_else(|| Diagnostic {
                problem: format!("{} {version} is not installed.", tool.display_name()),
                cause: "Aliases can only point to installed OLS-managed versions.".into(),
                fix: Some("Install this version first, then add a command name.".into()),
            })?;

        self.ensure_path_entries()?;
        alias::write_shims(&aliases_dir(&self.paths), &valid_name, &bin_dir, tool.exe())?;
        if tool == Tool::Node {
            alias::write_node_companion_shims(&aliases_dir(&self.paths), &valid_name, &bin_dir)?;
        }

        let mut st = state::load(&self.state_path())?;
        let lower = valid_name.to_ascii_lowercase();
        st.aliases.retain(|a| a.name.to_ascii_lowercase() != lower);
        st.aliases.push(Alias {
            name: valid_name,
            tool: tool.id().to_string(),
            version,
        });
        st.aliases.sort_by(|a, b| {
            a.name
                .to_ascii_lowercase()
                .cmp(&b.name.to_ascii_lowercase())
        });
        state::save(&self.state_path(), &st)?;
        self.status()
    }

    /// Remove a command name alias and its shims.
    pub fn remove_alias(&self, name: &str) -> Result<PathStatus, Diagnostic> {
        let _guard = lock::acquire()?;
        let mut st = state::load(&self.state_path())?;
        let lower = name.trim().to_ascii_lowercase();
        let removed: Vec<Alias> = st
            .aliases
            .iter()
            .filter(|a| a.name.to_ascii_lowercase() == lower)
            .cloned()
            .collect();
        for a in &removed {
            alias::remove_shims(&aliases_dir(&self.paths), &a.name)?;
            if a.tool == Tool::Node.id() {
                let _ = alias::remove_node_companion_shims(&aliases_dir(&self.paths), &a.name);
            }
        }
        // Also clean up if caller passed exact name even if state was out of sync.
        if removed.is_empty() {
            let _ = alias::remove_shims(&aliases_dir(&self.paths), name.trim());
        }
        st.aliases.retain(|a| a.name.to_ascii_lowercase() != lower);
        state::save(&self.state_path(), &st)?;
        self.status()
    }

    pub fn list_aliases(&self) -> Result<Vec<Alias>, Diagnostic> {
        let st = state::load(&self.state_path())?;
        Ok(st.aliases)
    }

    /// Return `"default"` and/or alias names that depend on `(tool, version)`.
    pub fn dependents(&self, tool: Tool, version: &str) -> Result<Vec<String>, Diagnostic> {
        let st = state::load(&self.state_path())?;
        let mut deps = Vec::new();
        if st.defaults.get(tool.id()).map(String::as_str) == Some(version) {
            deps.push("default".to_string());
        }
        for a in &st.aliases {
            if a.tool == tool.id() && a.version == version {
                deps.push(a.name.clone());
            }
        }
        Ok(deps)
    }

    /// Remove an installed version safely:
    /// - Refuses if it is currently the default version.
    /// - Refuses if aliases point to it unless `remove_aliases == true`.
    pub fn remove_version(
        &self,
        tool: Tool,
        version: &str,
        remove_aliases: bool,
    ) -> Result<PathStatus, Diagnostic> {
        let _guard = lock::acquire()?;
        let version = validate_version(version)?;
        let st = state::load(&self.state_path())?;

        if st.defaults.get(tool.id()).map(String::as_str) == Some(version.as_str()) {
            return Err(Diagnostic {
                problem: format!(
                    "Cannot remove {} {version} because it is the default version.",
                    tool.display_name()
                ),
                cause: "Removing the active default would break plain commands on your PATH."
                    .into(),
                fix: Some("Set another version as default (or clear the default) first.".into()),
            });
        }

        let matching_aliases: Vec<String> = st
            .aliases
            .iter()
            .filter(|a| a.tool == tool.id() && a.version == version)
            .map(|a| a.name.clone())
            .collect();

        if !matching_aliases.is_empty() && !remove_aliases {
            return Err(Diagnostic {
                problem: format!(
                    "{} {version} is used by command name(s): {}.",
                    tool.display_name(),
                    matching_aliases.join(", ")
                ),
                cause: "Removing this version would break those commands.".into(),
                fix: Some(
                    "Confirm removal with remove_aliases=true to delete those command names too."
                        .into(),
                ),
            });
        }

        if remove_aliases && !matching_aliases.is_empty() {
            let mut next = st;
            for name in &matching_aliases {
                alias::remove_shims(&aliases_dir(&self.paths), name)?;
                if tool == Tool::Node {
                    let _ = alias::remove_node_companion_shims(&aliases_dir(&self.paths), name);
                }
            }
            next.aliases
                .retain(|a| !(a.tool == tool.id() && a.version == version));
            state::save(&self.state_path(), &next)?;
        }

        if let Err(e) = self.rt.remove(tool.id(), &version) {
            let friendly = migrate::friendly_remove_error(tool, &version, &e);
            return Err(Diagnostic {
                problem: friendly,
                cause: format!("{} {version} could not be deleted.", tool.display_name()),
                fix: Some("Stop any site or process using this runtime and try again.".into()),
            });
        }

        migrate::clear_pending_removal(&self.paths, tool, &version);
        if tool == Tool::Php {
            crate::php::cleanup_removed_ini_dir(&self.paths, &version);
        }

        self.status()
    }

    /// Prepend existing OLS entries to the system PATH (HKLM), prune dead OLS entries,
    /// and remove duplicate copies from the user PATH (HKCU). Requires elevation.
    pub fn apply_system_priority(&self) -> Result<PathStatus, Diagnostic> {
        let _guard = lock::acquire()?;
        let our_dirs = self.our_entries();
        let active_dirs = self.active_entries();
        let to_add = if active_dirs.is_empty() {
            &our_dirs
        } else {
            &active_dirs
        };
        let (current, kind) = self.store.read(EnvScope::System)?;
        let cleaned = pathstr::remove_ours(&current, &our_dirs);
        let updated = pathstr::prepend_unique(&cleaned, to_add);
        let _ = envstore::backup_once(&backups_dir(&self.paths), self.store.as_ref(), true)?;
        let mut changed = false;
        if updated != current {
            self.store.write(EnvScope::System, &updated, kind)?;
            changed = true;
        }
        if let Ok((user_cur, user_kind)) = self.store.read(EnvScope::User) {
            let user_updated = pathstr::remove_ours(&user_cur, &our_dirs);
            if user_updated != user_cur && !user_updated.trim().is_empty() {
                self.store.write(EnvScope::User, &user_updated, user_kind)?;
                changed = true;
            }
        }
        if changed {
            self.store.broadcast();
        }
        let mut st = state::load(&self.state_path())?;
        st.system_priority = true;
        st.backup_taken = true;
        state::save(&self.state_path(), &st)?;
        self.status()
    }

    /// Remove an OLS-managed `PHPRC` entry from the system environment (HKLM).
    /// Requires elevation. Never deletes an unrelated custom `PHPRC`.
    pub fn clear_system_phprc(&self) -> Result<PathStatus, Diagnostic> {
        let _guard = lock::acquire()?;
        if let Ok(Some((sys_phprc, _))) = self.store.read_var(EnvScope::System, "PHPRC") {
            let trimmed = sys_phprc.trim();
            if !trimmed.is_empty() && self.extract_ols_php_ini_version(trimmed).is_some() {
                if self.store.delete_var(EnvScope::System, "PHPRC")? {
                    self.store.broadcast();
                    tracing::info!(
                        phprc = %trimmed,
                        "cleared OLS-managed system PHPRC"
                    );
                }
            }
        }
        self.status()
    }

    /// Remove OLS's managed entries from the system PATH (HKLM) and restore existing
    /// OLS entries on the user PATH (HKCU) so commands keep working. Requires elevation.
    pub fn revert_system_priority(&self) -> Result<PathStatus, Diagnostic> {
        let _guard = lock::acquire()?;
        let our_dirs = self.our_entries();
        let active_dirs = self.active_entries();
        let to_add = if active_dirs.is_empty() {
            &our_dirs
        } else {
            &active_dirs
        };
        let (current, kind) = self.store.read(EnvScope::System)?;
        let updated = pathstr::remove_ours(&current, &our_dirs);
        let mut changed = false;
        if updated != current {
            self.store.write(EnvScope::System, &updated, kind)?;
            changed = true;
        }
        if let Ok((user_cur, user_kind)) = self.store.read(EnvScope::User) {
            let cleaned = pathstr::remove_ours(&user_cur, &our_dirs);
            let user_updated = pathstr::prepend_unique(&cleaned, to_add);
            if user_updated != user_cur {
                self.store.write(EnvScope::User, &user_updated, user_kind)?;
                changed = true;
            }
        }
        if changed {
            self.store.broadcast();
        }
        let mut st = state::load(&self.state_path())?;
        st.system_priority = false;
        state::save(&self.state_path(), &st)?;
        self.status()
    }

    /// Remove ONLY OLS's entries from user PATH (and system PATH if `include_system` is true).
    /// Installed runtimes on disk are left untouched.
    pub fn revert_all(&self, include_system: bool) -> Result<(), Diagnostic> {
        let _guard = lock::acquire()?;
        let our_dirs = self.our_entries();
        let mut changed = false;

        if let Ok((user_cur, user_kind)) = self.store.read(EnvScope::User) {
            let updated = pathstr::remove_ours(&user_cur, &our_dirs);
            if updated != user_cur && !updated.trim().is_empty() {
                self.store.write(EnvScope::User, &updated, user_kind)?;
                changed = true;
            }
        }

        if include_system {
            if let Ok((sys_cur, sys_kind)) = self.store.read(EnvScope::System) {
                let updated = pathstr::remove_ours(&sys_cur, &our_dirs);
                if updated != sys_cur && !updated.trim().is_empty() {
                    self.store.write(EnvScope::System, &updated, sys_kind)?;
                    changed = true;
                }
            }
        }

        if changed {
            self.store.broadcast();
        }

        let mut st = state::load(&self.state_path()).unwrap_or_default();
        if include_system {
            st.system_priority = false;
        }
        let _ = state::save(&self.state_path(), &st);
        Ok(())
    }

    /// Resolve a target directory for `olsc run <alias | tool@version> -- <cmd> ...`.
    pub fn resolve_run_target(&self, spec: &str) -> Result<(Tool, String, PathBuf), Diagnostic> {
        let trimmed = spec.trim();
        if let Some((tool_str, ver_prefix)) = trimmed.split_once('@') {
            let tool = Tool::parse(tool_str)?;
            let installed = self.rt.installed_versions(tool.id());
            let exact = installed.iter().find(|v| v.as_str() == ver_prefix);
            let chosen = if let Some(v) = exact {
                v.clone()
            } else {
                let matches: Vec<&String> = installed
                    .iter()
                    .filter(|v| v.starts_with(ver_prefix))
                    .collect();
                match matches.as_slice() {
                    [only] => (*only).clone(),
                    [] => {
                        return Err(Diagnostic {
                            problem: format!("No installed {} version matches \"{ver_prefix}\".", tool.display_name()),
                            cause: format!("Installed versions: {}", if installed.is_empty() { "none".into() } else { installed.join(", ") }),
                            fix: Some(format!("Install a matching version with `olsc version install {} <version>`.", tool.id())),
                        });
                    }
                    many => {
                        let list = many
                            .iter()
                            .map(|s| s.as_str())
                            .collect::<Vec<_>>()
                            .join(", ");
                        return Err(Diagnostic {
                            problem: format!(
                                "Version prefix \"{ver_prefix}\" is ambiguous for {}.",
                                tool.display_name()
                            ),
                            cause: format!("Multiple installed versions match: {list}"),
                            fix: Some("Specify the full version number.".into()),
                        });
                    }
                }
            };
            let bin_dir = self
                .rt
                .bin_dir(tool.id(), &chosen)
                .ok_or_else(|| Diagnostic {
                    problem: format!(
                        "{} {chosen} binary directory was not found.",
                        tool.display_name()
                    ),
                    cause: "The runtime installation may be incomplete.".into(),
                    fix: Some("Reinstall this version.".into()),
                })?;
            Ok((tool, chosen, bin_dir))
        } else {
            let st = state::load(&self.state_path())?;
            let lower = trimmed.to_ascii_lowercase();
            let a = st
                .aliases
                .iter()
                .find(|a| a.name.to_ascii_lowercase() == lower)
                .ok_or_else(|| Diagnostic {
                    problem: format!("Unknown alias or version spec \"{trimmed}\"."),
                    cause: "No alias with that name exists in pathmgr/state.json.".into(),
                    fix: Some(
                        "Use `<tool>@<version>` (e.g. php@8.3) or add an alias first.".into(),
                    ),
                })?;
            let tool = Tool::parse(&a.tool)?;
            let bin_dir = self
                .rt
                .bin_dir(tool.id(), &a.version)
                .ok_or_else(|| Diagnostic {
                    problem: format!("Alias \"{}\" points to a missing installation.", a.name),
                    cause: format!(
                        "{} {} is no longer installed.",
                        tool.display_name(),
                        a.version
                    ),
                    fix: Some("Reinstall that version or remove the alias.".into()),
                })?;
            Ok((tool, a.version.clone(), bin_dir))
        }
    }
}

/// Read whether MCP is allowed to perform PATH version manager write operations.
/// Defaults to `true`.
pub fn is_mcp_write_enabled(paths: &AppPaths) -> bool {
    crate::db::load_settings(paths)
        .ok()
        .and_then(|s| s.get(SETTING_MCP_WRITE).and_then(|v| v.as_bool()))
        .unwrap_or(true)
}

/// Persist whether MCP is allowed to perform PATH version manager write operations.
pub fn set_mcp_write_enabled(paths: &AppPaths, enabled: bool) -> Result<(), Diagnostic> {
    crate::db::save_setting(paths, SETTING_MCP_WRITE, &serde_json::Value::Bool(enabled))
        .map_err(|e| Diagnostic::from(&e))
}

/// Helper for tests or internal callers checking a path is under `root`.
#[allow(dead_code)]
pub(crate) fn _check_exists(p: &Path) -> bool {
    p.exists()
}
