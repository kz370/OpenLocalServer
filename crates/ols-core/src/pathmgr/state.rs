//! Persistent state for the Windows PATH version manager (`<data>/pathmgr/state.json`).

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::error::Diagnostic;

pub const STATE_SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Alias {
    pub name: String,
    pub tool: String,
    pub version: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ComposerState {
    /// `"latest"` or `"lts"`.
    pub channel: String,
    #[serde(default)]
    pub version: String,
    pub sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingRemoval {
    pub tool: String,
    pub version: String,
    #[serde(default)]
    pub replaced_by: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PathState {
    #[serde(default = "default_schema")]
    pub schema: u32,
    /// Map of tool id (`"python"`, `"node"`, `"php"`) -> default version string.
    #[serde(default)]
    pub defaults: BTreeMap<String, String>,
    /// User-defined command name aliases (e.g. `php83` -> php 8.3.8).
    #[serde(default)]
    pub aliases: Vec<Alias>,
    #[serde(default)]
    pub composer: Option<ComposerState>,
    #[serde(default)]
    pub system_priority: bool,
    #[serde(default)]
    pub backup_taken: bool,
    /// Old patch versions kept after an update because a process was still using them.
    #[serde(default)]
    pub pending_removals: Vec<PendingRemoval>,
    /// Automatically remove kept old patches once no process is using them.
    #[serde(default = "default_true")]
    pub auto_delete_old_patches: bool,
}

fn default_true() -> bool {
    true
}

fn default_schema() -> u32 {
    STATE_SCHEMA_VERSION
}

impl Default for PathState {
    fn default() -> Self {
        Self {
            schema: STATE_SCHEMA_VERSION,
            defaults: BTreeMap::new(),
            aliases: Vec::new(),
            composer: None,
            system_priority: false,
            backup_taken: false,
            pending_removals: Vec::new(),
            auto_delete_old_patches: true,
        }
    }
}

/// Load `state.json` from `path`. A missing file returns an empty default state.
pub fn load(path: &Path) -> Result<PathState, Diagnostic> {
    if !path.exists() {
        return Ok(PathState::default());
    }
    let raw = std::fs::read_to_string(path).map_err(|e| Diagnostic {
        problem: "Could not read PATH version manager state.".into(),
        cause: format!("{}: {e}", path.display()),
        fix: Some("Check file permissions in the OLS data directory.".into()),
    })?;
    serde_json::from_str(&raw).map_err(|e| Diagnostic {
        problem: "PATH version manager state file is invalid.".into(),
        cause: format!("{}: {e}", path.display()),
        fix: Some(
            "Restore or remove pathmgr/state.json and re-select your default versions.".into(),
        ),
    })
}

/// Atomically write `state.json` (temp file in the same directory, then rename).
pub fn save(path: &Path, state: &PathState) -> Result<(), Diagnostic> {
    let parent = path.parent().ok_or_else(|| Diagnostic {
        problem: "Could not determine parent folder for state.json.".into(),
        cause: path.display().to_string(),
        fix: None,
    })?;
    std::fs::create_dir_all(parent).map_err(|e| Diagnostic {
        problem: "Could not create the pathmgr directory.".into(),
        cause: format!("{}: {e}", parent.display()),
        fix: Some("Check write permissions on the OLS data directory.".into()),
    })?;
    let json = serde_json::to_string_pretty(state).map_err(|e| Diagnostic {
        problem: "Could not serialize PATH version manager state.".into(),
        cause: e.to_string(),
        fix: None,
    })?;
    let tmp = super::unique_tmp_path(parent, "state.json");
    std::fs::write(&tmp, json).map_err(|e| Diagnostic {
        problem: "Could not write temporary state file.".into(),
        cause: format!("{}: {e}", tmp.display()),
        fix: Some("Check free disk space and write permissions.".into()),
    })?;
    if let Err(e) = std::fs::rename(&tmp, path) {
        // On Windows, rename can occasionally fail if target is being read; remove + retry once.
        let _ = std::fs::remove_file(path);
        std::fs::rename(&tmp, path).map_err(|_| {
            let _ = std::fs::remove_file(&tmp);
            Diagnostic {
                problem: "Could not update state.json.".into(),
                cause: format!("{}: {e}", path.display()),
                fix: Some("Close other OLS processes and try again.".into()),
            }
        })?;
    }
    Ok(())
}
