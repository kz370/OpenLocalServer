//! Version Manager runtime plugins & enable/disable registry.
//!
//! Reuses `crate::plugin::PluginManifest` (`parse` + `validate`) so users can enable/disable
//! built-in runtimes (`python`, `node`, `php`), official YAML plugins (`go`, `bun`, `java`,
//! `dotnet`), and their own custom `.yaml` plugins — with duplicate prevention, HTTPS +
//! mandatory SHA-256 verification, and safe removal.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::pathmgr_dir;
use crate::catalog::OwnedManifest;
use crate::error::Diagnostic;
use crate::paths::AppPaths;
use crate::plugin::PluginManifest;
use crate::runtime::RuntimeManager;

pub const MAX_PLUGIN_YAML_BYTES: usize = 64 * 1024;

const CORE_RUNTIMES: &[(&str, &str, &str)] = &[
    (
        "python",
        "Python",
        "Managed Python embeddable builds with optional pip support.",
    ),
    (
        "node",
        "Node.js",
        "Managed Node.js builds with npm and npx companion aliases.",
    ),
    (
        "php",
        "PHP",
        "Managed PHP NTS builds with automatic Composer (latest or 2.2 LTS).",
    ),
];

const OFFICIAL_PLUGINS: &[(&str, &str)] = &[
    ("go", include_str!("../../catalog/plugins/go.yaml")),
    ("bun", include_str!("../../catalog/plugins/bun.yaml")),
    ("java", include_str!("../../catalog/plugins/java.yaml")),
    ("dotnet", include_str!("../../catalog/plugins/dotnet.yaml")),
];

pub const OLS_CLI_TOOLS: &[(&str, &str, &str)] = &[
    ("git", "Git", "Portable Git command-line tools (git.exe)."),
    ("sqlite", "SQLite", "SQLite CLI (sqlite3.exe)."),
    ("k6", "k6", "Load testing CLI (k6.exe)."),
    ("caddy", "Caddy", "Caddy web server CLI (caddy.exe)."),
    ("nginx", "Nginx", "Nginx web server CLI (nginx.exe)."),
    ("mariadb", "MariaDB", "MariaDB database server & CLI."),
    ("mysql", "MySQL", "MySQL database server & CLI."),
    (
        "postgres",
        "PostgreSQL",
        "PostgreSQL database server & psql CLI.",
    ),
    ("mongodb", "MongoDB", "MongoDB database server."),
    ("redis", "Redis", "Redis server & redis-cli."),
    ("apache", "Apache", "Apache HTTP Server."),
    ("memcached", "Memcached", "Memcached server."),
    ("mailpit", "Mailpit", "Mailpit local SMTP & web UI."),
];

pub fn is_ols_cli_tool(id: &str) -> bool {
    let lower = id.trim().to_ascii_lowercase();
    OLS_CLI_TOOLS.iter().any(|(tid, _, _)| *tid == lower)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LocalRuntimeEntry {
    pub id: String,
    pub name: String,
    pub version: String,
    pub bin_dir: String,
    pub binary: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VmPluginConfig {
    /// Core runtimes (`python`, `node`, `php`) disabled by the user.
    #[serde(default)]
    pub disabled_core: Vec<String>,
    /// Official, OLS CLI tool, local, or custom plugin IDs enabled in the Version Manager sidebar.
    #[serde(default)]
    pub enabled_plugins: Vec<String>,
    /// User-registered local folder runtimes (no YAML or download required).
    #[serde(default)]
    pub local_runtimes: Vec<LocalRuntimeEntry>,
}

impl Default for VmPluginConfig {
    fn default() -> Self {
        Self {
            disabled_core: Vec::new(),
            enabled_plugins: Vec::new(),
            local_runtimes: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VmRuntimeEntry {
    pub id: String,
    pub name: String,
    pub description: String,
    /// `"core"`, `"official"`, or `"custom"`.
    pub source: String,
    pub enabled: bool,
    pub removable: bool,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub plugin_version: String,
    #[serde(default)]
    pub versions: Vec<String>,
    #[serde(default)]
    pub installed: Vec<String>,
    #[serde(default)]
    pub raw_yaml: Option<String>,
}

pub fn plugins_dir(paths: &AppPaths) -> PathBuf {
    pathmgr_dir(paths).join("plugins")
}

pub fn config_file(paths: &AppPaths) -> PathBuf {
    pathmgr_dir(paths).join("plugins.json")
}

pub fn load_config(paths: &AppPaths) -> VmPluginConfig {
    let p = config_file(paths);
    std::fs::read_to_string(&p)
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

pub fn save_config(paths: &AppPaths, cfg: &VmPluginConfig) -> Result<(), Diagnostic> {
    let parent = pathmgr_dir(paths);
    std::fs::create_dir_all(&parent).map_err(|e| Diagnostic {
        problem: "Could not create pathmgr directory.".into(),
        cause: format!("{}: {e}", parent.display()),
        fix: Some("Check write permissions on the OLS data directory.".into()),
    })?;
    let json = serde_json::to_string_pretty(cfg).map_err(|e| Diagnostic {
        problem: "Could not serialize plugin settings.".into(),
        cause: e.to_string(),
        fix: None,
    })?;
    let dest = config_file(paths);
    let tmp = super::unique_tmp_path(&parent, "plugins.json");
    std::fs::write(&tmp, json).map_err(|e| Diagnostic {
        problem: "Could not save plugin settings.".into(),
        cause: format!("{}: {e}", tmp.display()),
        fix: None,
    })?;
    if std::fs::rename(&tmp, &dest).is_err() {
        let _ = std::fs::remove_file(&dest);
        std::fs::rename(&tmp, &dest).map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            Diagnostic {
                problem: "Could not update plugin settings.".into(),
                cause: format!("{}: {e}", dest.display()),
                fix: None,
            }
        })?;
    }
    Ok(())
}

fn validate_plugin_id(id: &str) -> Result<String, Diagnostic> {
    let trimmed = id.trim();
    let ok = !trimmed.is_empty()
        && trimmed.len() <= 40
        && trimmed
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphanumeric())
        && trimmed
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'));
    if !ok {
        return Err(Diagnostic {
            problem: format!("Invalid plugin id \"{trimmed}\"."),
            cause: "Plugin id must be 1–40 ASCII letters, digits, '-' or '_'.".into(),
            fix: Some("Example: flutter, ruby, postgres-cli.".into()),
        });
    }
    Ok(trimmed.to_ascii_lowercase())
}

fn load_custom_manifests(paths: &AppPaths) -> Vec<(PluginManifest, String)> {
    let dir = plugins_dir(paths);
    let Ok(rd) = std::fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in rd.flatten() {
        let p = entry.path();
        let ext = p
            .extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_ascii_lowercase());
        if !matches!(ext.as_deref(), Some("yaml") | Some("yml")) {
            continue;
        }
        let Ok(raw) = std::fs::read_to_string(&p) else {
            continue;
        };
        if raw.len() > MAX_PLUGIN_YAML_BYTES {
            continue;
        }
        if let Ok(m) = PluginManifest::parse(&raw) {
            if m.validate().is_ok() && !m.contributes.runtimes.is_empty() {
                out.push((m, raw));
            }
        }
    }
    out.sort_by(|a, b| {
        a.0.name
            .to_ascii_lowercase()
            .cmp(&b.0.name.to_ascii_lowercase())
    });
    out
}

fn installed_plugin_versions(paths: &AppPaths, manifest: &PluginManifest) -> Vec<String> {
    let mut found = Vec::new();
    for rt in &manifest.contributes.runtimes {
        let exe = paths
            .runtimes_dir()
            .join(&rt.id)
            .join(&rt.version)
            .join(&rt.binary);
        if exe.is_file() && !found.contains(&rt.version) {
            found.push(rt.version.clone());
        }
    }
    found
}

/// List all core runtimes, official YAML plugins, and custom YAML plugins.
pub fn list_entries(paths: &AppPaths, rt: &RuntimeManager) -> Vec<VmRuntimeEntry> {
    let cfg = load_config(paths);
    let mut out = Vec::new();

    for &(id, name, desc) in CORE_RUNTIMES {
        let enabled = !cfg.disabled_core.iter().any(|d| d.eq_ignore_ascii_case(id));
        out.push(VmRuntimeEntry {
            id: id.into(),
            name: name.into(),
            description: desc.into(),
            source: "core".into(),
            enabled,
            removable: false,
            author: "OpenLocalServer".into(),
            plugin_version: env!("CARGO_PKG_VERSION").into(),
            versions: Vec::new(),
            installed: rt.installed_versions(id),
            raw_yaml: None,
        });
    }

    for &(_id, raw) in OFFICIAL_PLUGINS {
        if let Ok(m) = PluginManifest::parse(raw) {
            let enabled = cfg
                .enabled_plugins
                .iter()
                .any(|e| e.eq_ignore_ascii_case(&m.id));
            let versions: Vec<String> = m
                .contributes
                .runtimes
                .iter()
                .map(|r| r.version.clone())
                .collect();
            let installed = installed_plugin_versions(paths, &m);
            out.push(VmRuntimeEntry {
                id: m.id,
                name: m.name,
                description: m.description,
                source: "official".into(),
                enabled,
                removable: false,
                author: m.author,
                plugin_version: m.version,
                versions,
                installed,
                raw_yaml: Some(raw.to_string()),
            });
        }
    }

    for &(id, name, desc) in OLS_CLI_TOOLS {
        let enabled = cfg
            .enabled_plugins
            .iter()
            .any(|e| e.eq_ignore_ascii_case(id));
        out.push(VmRuntimeEntry {
            id: id.into(),
            name: name.into(),
            description: desc.into(),
            source: "ols".into(),
            enabled,
            removable: false,
            author: "OpenLocalServer".into(),
            plugin_version: env!("CARGO_PKG_VERSION").into(),
            versions: Vec::new(),
            installed: rt.installed_versions(id),
            raw_yaml: None,
        });
    }

    for local in &cfg.local_runtimes {
        let enabled = cfg
            .enabled_plugins
            .iter()
            .any(|e| e.eq_ignore_ascii_case(&local.id));
        let exists = Path::new(&local.bin_dir).join(&local.binary).is_file();
        out.push(VmRuntimeEntry {
            id: local.id.clone(),
            name: local.name.clone(),
            description: format!("Local folder: {}", local.bin_dir),
            source: "local".into(),
            enabled,
            removable: true,
            author: "Local".into(),
            plugin_version: local.version.clone(),
            versions: vec![local.version.clone()],
            installed: if exists {
                vec![local.version.clone()]
            } else {
                Vec::new()
            },
            raw_yaml: None,
        });
    }

    for (m, raw) in load_custom_manifests(paths) {
        let enabled = cfg
            .enabled_plugins
            .iter()
            .any(|e| e.eq_ignore_ascii_case(&m.id));
        let versions: Vec<String> = m
            .contributes
            .runtimes
            .iter()
            .map(|r| r.version.clone())
            .collect();
        let installed = installed_plugin_versions(paths, &m);
        out.push(VmRuntimeEntry {
            id: m.id,
            name: m.name,
            description: m.description,
            source: "custom".into(),
            enabled,
            removable: true,
            author: m.author,
            plugin_version: m.version,
            versions,
            installed,
            raw_yaml: Some(raw),
        });
    }

    out
}

/// Enable or disable any runtime/plugin (`core`, `official`, or `custom`).
pub fn set_enabled(
    paths: &AppPaths,
    id: &str,
    enabled: bool,
    rt: &RuntimeManager,
) -> Result<Vec<VmRuntimeEntry>, Diagnostic> {
    let lower = id.trim().to_ascii_lowercase();
    let mut cfg = load_config(paths);

    if CORE_RUNTIMES.iter().any(|(cid, _, _)| *cid == lower) {
        cfg.disabled_core
            .retain(|d| d.to_ascii_lowercase() != lower);
        if !enabled {
            cfg.disabled_core.push(lower);
        }
    } else {
        let exists = OFFICIAL_PLUGINS.iter().any(|(pid, _)| *pid == lower)
            || is_ols_cli_tool(&lower)
            || cfg
                .local_runtimes
                .iter()
                .any(|l| l.id.eq_ignore_ascii_case(&lower))
            || load_custom_manifests(paths)
                .iter()
                .any(|(m, _)| m.id.eq_ignore_ascii_case(&lower));
        if !exists {
            return Err(Diagnostic {
                problem: format!("Runtime plugin \"{id}\" was not found."),
                cause: "It is not a built-in runtime, official plugin, or installed custom plugin."
                    .into(),
                fix: Some("Add the plugin YAML first.".into()),
            });
        }
        cfg.enabled_plugins
            .retain(|e| e.to_ascii_lowercase() != lower);
        if enabled {
            cfg.enabled_plugins.push(lower);
        }
    }

    save_config(paths, &cfg)?;
    Ok(list_entries(paths, rt))
}

/// Validate and install a custom YAML runtime plugin, rejecting duplicates and unsafe manifests.
pub fn add_custom_yaml(
    paths: &AppPaths,
    yaml_text: &str,
    rt: &RuntimeManager,
) -> Result<VmRuntimeEntry, Diagnostic> {
    if yaml_text.len() > MAX_PLUGIN_YAML_BYTES {
        return Err(Diagnostic {
            problem: "Plugin YAML is too large.".into(),
            cause: format!(
                "Maximum allowed size is {} KB.",
                MAX_PLUGIN_YAML_BYTES / 1024
            ),
            fix: Some("Keep plugin manifests compact and declarative.".into()),
        });
    }
    let manifest = PluginManifest::parse(yaml_text).map_err(|e| Diagnostic {
        problem: "Invalid plugin YAML.".into(),
        cause: e,
        fix: Some("Check the YAML syntax and required fields (id, name, version, permissions, contributes.runtimes).".into()),
    })?;
    manifest.validate().map_err(|e| Diagnostic {
        problem: "Plugin manifest failed validation.".into(),
        cause: e,
        fix: Some("Ensure every runtime uses HTTPS, includes a valid 64-char SHA-256 checksum, and lists required permissions.".into()),
    })?;

    if manifest.contributes.runtimes.is_empty() {
        return Err(Diagnostic {
            problem: "Plugin does not declare any runtimes.".into(),
            cause: "`contributes.runtimes` is empty.".into(),
            fix: Some(
                "Add at least one runtime entry with id, name, version, url, sha256, and binary."
                    .into(),
            ),
        });
    }

    let id = validate_plugin_id(&manifest.id)?;

    // Prevent duplicates against core runtimes, official plugins, and existing custom plugins.
    let existing = list_entries(paths, rt);
    if existing.iter().any(|e| e.id.eq_ignore_ascii_case(&id)) {
        return Err(Diagnostic {
            problem: format!("Duplicate runtime id \"{id}\"."),
            cause:
                "A built-in runtime, official plugin, or custom plugin with this id already exists."
                    .into(),
            fix: Some("Choose a unique id or remove the existing custom plugin first.".into()),
        });
    }

    // Check contributed runtime IDs do not collide with core runtimes.
    for contrib in &manifest.contributes.runtimes {
        if CORE_RUNTIMES
            .iter()
            .any(|(cid, _, _)| cid.eq_ignore_ascii_case(&contrib.id))
        {
            return Err(Diagnostic {
                problem: format!(
                    "Plugin cannot override built-in runtime \"{}\".",
                    contrib.id
                ),
                cause: "Built-in runtimes (python, node, php) are managed natively by OLS.".into(),
                fix: Some("Use a unique runtime id in your plugin YAML.".into()),
            });
        }
    }

    let dir = plugins_dir(paths);
    std::fs::create_dir_all(&dir).map_err(|e| Diagnostic {
        problem: "Could not create plugins folder.".into(),
        cause: format!("{}: {e}", dir.display()),
        fix: Some("Check write permissions on the OLS data directory.".into()),
    })?;
    let dest = dir.join(format!("{id}.yaml"));
    let tmp = super::unique_tmp_path(&dir, &format!("{id}.yaml"));
    std::fs::write(&tmp, yaml_text).map_err(|e| Diagnostic {
        problem: "Could not write plugin YAML file.".into(),
        cause: format!("{}: {e}", tmp.display()),
        fix: None,
    })?;
    std::fs::rename(&tmp, &dest).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        Diagnostic {
            problem: "Could not save plugin YAML file.".into(),
            cause: format!("{}: {e}", dest.display()),
            fix: None,
        }
    })?;

    // Auto-enable newly added custom plugin so it appears in the sidebar immediately.
    let mut cfg = load_config(paths);
    if !cfg
        .enabled_plugins
        .iter()
        .any(|e| e.eq_ignore_ascii_case(&id))
    {
        cfg.enabled_plugins.push(id.clone());
        save_config(paths, &cfg)?;
    }

    list_entries(paths, rt)
        .into_iter()
        .find(|e| e.id.eq_ignore_ascii_case(&id))
        .ok_or_else(|| Diagnostic {
            problem: "Plugin was saved but could not be reloaded.".into(),
            cause: id,
            fix: None,
        })
}

/// Register a local folder runtime (no YAML or download required).
pub fn add_local_runtime(
    paths: &AppPaths,
    raw_id: &str,
    name: &str,
    version: &str,
    bin_dir: &str,
    binary: &str,
    rt: &RuntimeManager,
) -> Result<VmRuntimeEntry, Diagnostic> {
    let id = validate_plugin_id(raw_id)?;
    let trimmed_name = name.trim();
    if trimmed_name.is_empty() {
        return Err(Diagnostic {
            problem: "Runtime name is required.".into(),
            cause: "The name field was empty.".into(),
            fix: Some("Enter a display name such as Flutter or PostgreSQL CLI.".into()),
        });
    }
    let ver = super::validate_version(version)?;
    let dir_path = Path::new(bin_dir.trim());
    if !dir_path.is_dir() {
        return Err(Diagnostic {
            problem: "The selected folder does not exist.".into(),
            cause: dir_path.display().to_string(),
            fix: Some("Choose a valid folder containing the runtime executable.".into()),
        });
    }
    let exe_name = binary.trim();
    if exe_name.is_empty() || exe_name.contains(['/', '\\']) || exe_name.contains("..") {
        return Err(Diagnostic {
            problem: "Invalid executable filename.".into(),
            cause: format!("\"{exe_name}\" must be a plain filename."),
            fix: Some("Enter just the filename, e.g. flutter.bat or go.exe.".into()),
        });
    }
    if !dir_path.join(exe_name).is_file() {
        return Err(Diagnostic {
            problem: format!("Could not find \"{exe_name}\" inside the selected folder."),
            cause: dir_path.join(exe_name).display().to_string(),
            fix: Some("Check the executable name and folder path.".into()),
        });
    }

    let existing = list_entries(paths, rt);
    if existing.iter().any(|e| e.id.eq_ignore_ascii_case(&id)) {
        return Err(Diagnostic {
            problem: format!("Duplicate runtime id \"{id}\"."),
            cause: "A runtime or plugin with this id already exists.".into(),
            fix: Some("Choose a unique id or remove the existing custom entry first.".into()),
        });
    }

    let mut cfg = load_config(paths);
    cfg.local_runtimes.push(LocalRuntimeEntry {
        id: id.clone(),
        name: trimmed_name.to_string(),
        version: ver,
        bin_dir: dir_path.display().to_string(),
        binary: exe_name.to_string(),
    });
    if !cfg
        .enabled_plugins
        .iter()
        .any(|e| e.eq_ignore_ascii_case(&id))
    {
        cfg.enabled_plugins.push(id.clone());
    }
    save_config(paths, &cfg)?;

    list_entries(paths, rt)
        .into_iter()
        .find(|e| e.id.eq_ignore_ascii_case(&id))
        .ok_or_else(|| Diagnostic {
            problem: "Local runtime was saved but could not be reloaded.".into(),
            cause: id,
            fix: None,
        })
}

/// Remove a custom YAML plugin or local folder runtime (built-ins and official plugins cannot be removed).
pub fn remove_custom(
    paths: &AppPaths,
    id: &str,
    rt: &RuntimeManager,
) -> Result<Vec<VmRuntimeEntry>, Diagnostic> {
    let lower = validate_plugin_id(id)?;
    if CORE_RUNTIMES.iter().any(|(cid, _, _)| *cid == lower)
        || OFFICIAL_PLUGINS.iter().any(|(pid, _)| *pid == lower)
        || is_ols_cli_tool(&lower)
    {
        return Err(Diagnostic {
            problem: format!("Cannot remove built-in runtime/plugin \"{id}\"."),
            cause: "Only user-added custom YAML plugins and local runtimes can be deleted.".into(),
            fix: Some("Disable it instead using the toggle switch.".into()),
        });
    }

    let dir = plugins_dir(paths);
    for ext in ["yaml", "yml"] {
        let p = dir.join(format!("{lower}.{ext}"));
        if p.is_file() {
            std::fs::remove_file(&p).map_err(|e| Diagnostic {
                problem: format!("Could not delete plugin \"{id}\"."),
                cause: format!("{}: {e}", p.display()),
                fix: None,
            })?;
        }
    }

    let mut cfg = load_config(paths);
    cfg.local_runtimes
        .retain(|l| l.id.to_ascii_lowercase() != lower);
    cfg.enabled_plugins
        .retain(|e| e.to_ascii_lowercase() != lower);
    save_config(paths, &cfg)?;
    Ok(list_entries(paths, rt))
}

fn find_runtime_manifest(
    paths: &AppPaths,
    plugin_id: &str,
    version: &str,
) -> Result<OwnedManifest, Diagnostic> {
    let lower = plugin_id.trim().to_ascii_lowercase();
    let manifest = OFFICIAL_PLUGINS
        .iter()
        .find(|(id, _)| *id == lower)
        .and_then(|(_, raw)| PluginManifest::parse(raw).ok())
        .or_else(|| {
            load_custom_manifests(paths)
                .into_iter()
                .find(|(m, _)| m.id.eq_ignore_ascii_case(&lower))
                .map(|(m, _)| m)
        })
        .ok_or_else(|| Diagnostic {
            problem: format!("Plugin \"{plugin_id}\" was not found."),
            cause: "Could not locate its YAML manifest.".into(),
            fix: None,
        })?;
    manifest
        .contributes
        .runtimes
        .into_iter()
        .find(|r| r.version == version)
        .ok_or_else(|| Diagnostic {
            problem: format!("{plugin_id} {version} is not listed in its plugin YAML."),
            cause: "Version not found in manifest.".into(),
            fix: None,
        })
}

/// Download, SHA-256 verify, and extract a single version declared by an official or custom plugin.
pub fn install_plugin_version(
    paths: &AppPaths,
    rt: &RuntimeManager,
    plugin_id: &str,
    version: &str,
) -> Result<PathBuf, Diagnostic> {
    let m = find_runtime_manifest(paths, plugin_id, version)?;
    if m.sha256.len() != 64 || !m.sha256.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(Diagnostic {
            problem: format!("Plugin {plugin_id} {version} is missing a valid SHA-256 checksum."),
            cause: "OLS requires a 64-character SHA-256 digest for every downloaded runtime."
                .into(),
            fix: Some("Update the plugin YAML with the vendor's published SHA-256.".into()),
        });
    }

    let bytes = rt.fetch_with_timeout(&m.url, 300).map_err(|e| Diagnostic {
        problem: format!("Could not download {plugin_id} {version}."),
        cause: format!("{}: {e}", m.url),
        fix: Some("Check your internet connection and the plugin URL.".into()),
    })?;

    let actual_sha = format!("{:x}", Sha256::digest(&bytes));
    if actual_sha != m.sha256.to_ascii_lowercase() {
        return Err(Diagnostic {
            problem: format!("{plugin_id} {version} failed SHA-256 verification."),
            cause: format!("Expected {}, got {actual_sha}.", m.sha256),
            fix: Some("Nothing was extracted. Verify the plugin YAML checksum.".into()),
        });
    }

    let cache_dir = paths.cache_dir();
    std::fs::create_dir_all(&cache_dir).map_err(|e| Diagnostic {
        problem: "Could not create cache folder.".into(),
        cause: e.to_string(),
        fix: None,
    })?;
    let tmp_zip = cache_dir.join(format!("plugin-{}-{}.zip", m.id, m.version));
    std::fs::write(&tmp_zip, &bytes).map_err(|e| Diagnostic {
        problem: "Could not write downloaded archive.".into(),
        cause: e.to_string(),
        fix: None,
    })?;

    let dest = paths.runtimes_dir().join(&m.id).join(&m.version);
    let scratch = paths.runtimes_dir().join(&m.id).join(format!(
        ".install-{}-{}",
        m.version,
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&scratch);
    std::fs::create_dir_all(&scratch).map_err(|e| Diagnostic {
        problem: format!("Could not create staging folder for {plugin_id} {version}."),
        cause: e.to_string(),
        fix: Some("Check write permissions in the OLS runtimes folder.".into()),
    })?;
    let res = crate::runtime::extract_zip(&tmp_zip, &scratch, &m.archive_root);
    let _ = std::fs::remove_file(&tmp_zip);
    if let Err(e) = res {
        let _ = std::fs::remove_dir_all(&scratch);
        return Err(Diagnostic {
            problem: format!("Could not extract {plugin_id} {version}."),
            cause: e.to_string(),
            fix: Some("Check disk space and that the archive is a valid zip.".into()),
        });
    }
    let backup = paths.runtimes_dir().join(&m.id).join(format!(
        ".backup-{}-{}",
        m.version,
        std::process::id()
    ));
    let had_dest = dest.exists();
    if had_dest {
        let _ = std::fs::remove_dir_all(&backup);
        std::fs::rename(&dest, &backup).map_err(|e| {
            let _ = std::fs::remove_dir_all(&scratch);
            Diagnostic {
                problem: format!("Could not replace existing {plugin_id} {version}."),
                cause: e.to_string(),
                fix: Some("Close programs using this runtime and retry.".into()),
            }
        })?;
    }
    if let Err(e) = std::fs::rename(&scratch, &dest) {
        if had_dest {
            let _ = std::fs::rename(&backup, &dest);
        }
        let _ = std::fs::remove_dir_all(&scratch);
        return Err(Diagnostic {
            problem: format!("Could not finalize {plugin_id} {version}."),
            cause: e.to_string(),
            fix: Some("Close programs using this runtime and retry.".into()),
        });
    }
    if had_dest {
        let _ = std::fs::remove_dir_all(&backup);
    }

    Ok(dest)
}

/// Remove an installed plugin runtime version from disk.
pub fn remove_plugin_version(
    paths: &AppPaths,
    plugin_id: &str,
    version: &str,
) -> Result<(), Diagnostic> {
    let m = find_runtime_manifest(paths, plugin_id, version)?;
    let dest = paths.runtimes_dir().join(&m.id).join(&m.version);
    if dest.exists() {
        std::fs::remove_dir_all(&dest).map_err(|e| Diagnostic {
            problem: format!("Could not remove {plugin_id} {version}."),
            cause: format!("{}: {e}", dest.display()),
            fix: Some("Close any terminal using this runtime and try again.".into()),
        })?;
    }
    Ok(())
}

/// Check if a file path is valid for reading YAML.
#[allow(dead_code)]
pub fn is_yaml_path(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "yaml" | "yml"))
}
