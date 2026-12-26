//! One-click MCP client configuration (§37 / 2.17.0).
//!
//! Locates `ols-mcp.exe` beside the running OLS executable (or on `PATH`) and merges an
//! `"ols"` server entry into popular AI client configuration files without disturbing
//! other configured MCP servers.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::app::Inner;
use crate::error::CoreError;

const MCP_BIN_NAME: &str = if cfg!(windows) {
    "ols-mcp.exe"
} else {
    "ols-mcp"
};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McpClientStatus {
    pub id: String,
    pub name: String,
    pub config_path: String,
    pub detected: bool,
    pub configured: bool,
    pub needs_update: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parse_error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McpClientPreview {
    pub client_id: String,
    pub client_name: String,
    pub config_path: String,
    pub before_json: String,
    pub after_json: String,
    pub includes_secret: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warning: Option<String>,
}

struct ClientSpec {
    id: &'static str,
    name: &'static str,
    root_key: &'static str,
    include_stdio_type: bool,
    config_path: PathBuf,
    probe_dir: PathBuf,
}

fn appdata_dir() -> Option<PathBuf> {
    std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .or_else(|| directories::BaseDirs::new().map(|b| b.config_dir().to_path_buf()))
}

fn home_dir() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(PathBuf::from))
        .or_else(|| directories::BaseDirs::new().map(|b| b.home_dir().to_path_buf()))
}

fn client_specs() -> Vec<ClientSpec> {
    let mut specs = Vec::new();
    if let Some(appdata) = appdata_dir() {
        let claude_dir = appdata.join("Claude");
        specs.push(ClientSpec {
            id: "claude_desktop",
            name: "Claude Desktop",
            root_key: "mcpServers",
            include_stdio_type: false,
            config_path: claude_dir.join("claude_desktop_config.json"),
            probe_dir: claude_dir,
        });
        let vscode_dir = appdata.join("Code").join("User");
        specs.push(ClientSpec {
            id: "vscode",
            name: "VS Code",
            root_key: "servers",
            include_stdio_type: true,
            config_path: vscode_dir.join("mcp.json"),
            probe_dir: appdata.join("Code"),
        });
    }
    if let Some(home) = home_dir() {
        let cursor_dir = home.join(".cursor");
        specs.push(ClientSpec {
            id: "cursor",
            name: "Cursor",
            root_key: "mcpServers",
            include_stdio_type: false,
            config_path: cursor_dir.join("mcp.json"),
            probe_dir: cursor_dir,
        });
        let windsurf_dir = home.join(".codeium").join("windsurf");
        specs.push(ClientSpec {
            id: "windsurf",
            name: "Windsurf",
            root_key: "mcpServers",
            include_stdio_type: false,
            config_path: windsurf_dir.join("mcp_config.json"),
            probe_dir: windsurf_dir,
        });
        let claude_code_cfg = home.join(".claude.json");
        specs.push(ClientSpec {
            id: "claude_code",
            name: "Claude Code",
            root_key: "mcpServers",
            include_stdio_type: false,
            config_path: claude_code_cfg,
            probe_dir: home.join(".claude"),
        });
    }
    specs
}

/// Locates `ols-mcp.exe` beside the current executable or on `PATH`.
pub fn find_mcp_binary() -> Option<PathBuf> {
    let me = std::env::current_exe()
        .ok()
        .and_then(|p| std::fs::canonicalize(p).ok());
    let is_not_me = |p: &Path| match std::fs::canonicalize(p) {
        Ok(c) => me.as_deref() != Some(c.as_path()),
        Err(_) => true,
    };
    if let Ok(exe) = std::env::current_exe() {
        let beside = exe.with_file_name(MCP_BIN_NAME);
        if beside.is_file() && is_not_me(&beside) {
            return Some(beside);
        }
    }
    std::env::var_os("PATH").and_then(|p| {
        std::env::split_paths(&p)
            .map(|d| d.join(MCP_BIN_NAME))
            .find(|f| f.is_file() && is_not_me(f))
    })
}

fn read_json_object(path: &Path) -> Result<(String, Map<String, Value>), String> {
    if !path.exists() {
        return Ok(("{}".to_string(), Map::new()));
    }
    let raw = std::fs::read_to_string(path)
        .map_err(|e| format!("Could not read {}: {e}", path.display()))?;
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(("{}".to_string(), Map::new()));
    }
    let val: Value = serde_json::from_str(trimmed)
        .map_err(|e| format!("Invalid JSON in {}: {e}", path.display()))?;
    let obj = val
        .as_object()
        .cloned()
        .ok_or_else(|| format!("{} must contain a top-level JSON object.", path.display()))?;
    Ok((raw, obj))
}

fn build_server_entry(
    binary: &Path,
    include_stdio_type: bool,
    token: Option<&str>,
) -> Map<String, Value> {
    let mut entry = Map::new();
    if include_stdio_type {
        entry.insert("type".into(), Value::String("stdio".into()));
    }
    entry.insert(
        "command".into(),
        Value::String(binary.display().to_string()),
    );
    entry.insert("args".into(), Value::Array(Vec::new()));
    if let Some(tok) = token.filter(|t| !t.trim().is_empty()) {
        let mut env = Map::new();
        env.insert(
            "OLS_MCP_TOKEN".into(),
            Value::String(tok.trim().to_string()),
        );
        entry.insert("env".into(), Value::Object(env));
    }
    entry
}

fn merge_client_config(
    mut root: Map<String, Value>,
    root_key: &str,
    entry: Map<String, Value>,
) -> Result<Map<String, Value>, String> {
    let servers_val = root
        .entry(root_key.to_string())
        .or_insert_with(|| Value::Object(Map::new()));
    let servers = servers_val
        .as_object_mut()
        .ok_or_else(|| format!("The \"{root_key}\" field must be a JSON object."))?;
    servers.insert("ols".into(), Value::Object(entry));
    Ok(root)
}

fn remove_client_entry(
    mut root: Map<String, Value>,
    root_key: &str,
) -> Result<Map<String, Value>, String> {
    if let Some(servers_val) = root.get_mut(root_key) {
        let servers = servers_val
            .as_object_mut()
            .ok_or_else(|| format!("The \"{root_key}\" field must be a JSON object."))?;
        servers.remove("ols");
    }
    Ok(root)
}

fn status_for_spec(
    spec: &ClientSpec,
    binary: Option<&Path>,
    expected_token: Option<&str>,
) -> McpClientStatus {
    let detected = spec.config_path.is_file() || spec.probe_dir.is_dir();
    if !spec.config_path.is_file() {
        return McpClientStatus {
            id: spec.id.into(),
            name: spec.name.into(),
            config_path: spec.config_path.display().to_string(),
            detected,
            configured: false,
            needs_update: false,
            parse_error: None,
        };
    }

    match read_json_object(&spec.config_path) {
        Ok((_, root)) => {
            let existing = root
                .get(spec.root_key)
                .and_then(Value::as_object)
                .and_then(|m| m.get("ols"))
                .and_then(Value::as_object);
            let Some(entry) = existing else {
                return McpClientStatus {
                    id: spec.id.into(),
                    name: spec.name.into(),
                    config_path: spec.config_path.display().to_string(),
                    detected,
                    configured: false,
                    needs_update: false,
                    parse_error: None,
                };
            };

            let needs_update = if let Some(bin) = binary {
                let desired = build_server_entry(bin, spec.include_stdio_type, expected_token);
                entry != &desired
            } else {
                false
            };

            McpClientStatus {
                id: spec.id.into(),
                name: spec.name.into(),
                config_path: spec.config_path.display().to_string(),
                detected,
                configured: true,
                needs_update,
                parse_error: None,
            }
        }
        Err(e) => McpClientStatus {
            id: spec.id.into(),
            name: spec.name.into(),
            config_path: spec.config_path.display().to_string(),
            detected,
            configured: false,
            needs_update: false,
            parse_error: Some(e),
        },
    }
}

fn write_with_backup(path: &Path, content: &str) -> Result<(), CoreError> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| {
            CoreError::failed_fix(
                format!("Could not create folder {}", parent.display()),
                e.to_string(),
                "Check folder permissions and try again.",
            )
        })?;
    }
    if path.exists() {
        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let backup = path.with_file_name(format!(
            "{}.bak.{ts}",
            path.file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("mcp-config")
        ));
        std::fs::copy(path, &backup).map_err(|e| {
            CoreError::failed_fix(
                format!("Could not back up {}", path.display()),
                e.to_string(),
                "Check permissions on the client config folder.",
            )
        })?;
    }
    let tmp = path.with_file_name(format!(
        "{}.tmp.{}",
        path.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("mcp-config"),
        std::process::id()
    ));
    std::fs::write(&tmp, content).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        CoreError::failed_fix(
            format!("Could not write temporary config {}", tmp.display()),
            e.to_string(),
            "Check disk space and folder permissions.",
        )
    })?;
    if let Err(e) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(CoreError::failed_fix(
            format!("Could not save {}", path.display()),
            e.to_string(),
            "Close any editor locking the file and try again.",
        ));
    }
    Ok(())
}

impl Inner {
    fn mcp_auth_token_for_setup(&self, include_token: bool) -> Result<Option<String>, CoreError> {
        let auth_enabled = self.setting_bool("mcp.auth.enabled", false);
        if !auth_enabled || !include_token {
            return Ok(None);
        }
        let token = crate::secrets::get_secret("mcp.auth.token")
            .map_err(|e| {
                CoreError::failed_fix(
                    "Could not read the MCP token from the OS credential store",
                    e,
                    "Re-save your MCP token in Settings → MCP and try again.",
                )
            })?
            .filter(|t| !t.trim().is_empty());
        if token.is_none() {
            return Err(CoreError::failed_fix(
                "MCP authentication is enabled, but no token is saved",
                "The AI client config needs the bearer token when MCP authentication is turned on.",
                "Generate and save a token in Settings → MCP, or uncheck including the token.",
            ));
        }
        Ok(token)
    }

    pub fn list_mcp_clients(&self) -> (Option<String>, Vec<McpClientStatus>) {
        let binary = find_mcp_binary();
        let auth_enabled = self.setting_bool("mcp.auth.enabled", false);
        let token = if auth_enabled {
            crate::secrets::get_secret("mcp.auth.token")
                .ok()
                .flatten()
                .filter(|t| !t.trim().is_empty())
        } else {
            None
        };
        let clients = client_specs()
            .into_iter()
            .map(|spec| status_for_spec(&spec, binary.as_deref(), token.as_deref()))
            .collect();
        (binary.map(|p| p.display().to_string()), clients)
    }

    pub fn preview_mcp_client_setup(
        &self,
        client_id: &str,
        include_token: bool,
    ) -> Result<McpClientPreview, CoreError> {
        let binary = find_mcp_binary().ok_or_else(|| {
            CoreError::failed_fix(
                "ols-mcp.exe was not found",
                "Could not find ols-mcp.exe next to OLS or on PATH.",
                "Reinstall OLS or add the OLS folder containing ols-mcp.exe to PATH.",
            )
        })?;
        let spec = client_specs()
            .into_iter()
            .find(|s| s.id == client_id)
            .ok_or_else(|| CoreError::ServiceError(format!("unknown MCP client '{client_id}'")))?;
        let token = self.mcp_auth_token_for_setup(include_token)?;
        let (before_json, existing_map) = read_json_object(&spec.config_path).map_err(|e| {
            CoreError::failed_fix(
                format!("{} cannot be updated safely", spec.name),
                e,
                "Fix the JSON syntax error in that config file first so existing entries are not lost.",
            )
        })?;
        let entry = build_server_entry(&binary, spec.include_stdio_type, token.as_deref());
        let merged = merge_client_config(existing_map, spec.root_key, entry).map_err(|e| {
            CoreError::failed_fix(
                format!("{} config has an unexpected layout", spec.name),
                e,
                "Fix the root servers object in that config file and try again.",
            )
        })?;
        let after_json = serde_json::to_string_pretty(&merged)
            .map_err(|e| CoreError::ServiceError(e.to_string()))?
            + "\n";
        let includes_secret = token.is_some();
        let warning = includes_secret.then(|| {
            "Saving this config writes your OLS_MCP_TOKEN in plaintext to the AI client's JSON file on disk."
                .to_string()
        });
        Ok(McpClientPreview {
            client_id: spec.id.into(),
            client_name: spec.name.into(),
            config_path: spec.config_path.display().to_string(),
            before_json,
            after_json,
            includes_secret,
            warning,
        })
    }

    pub fn apply_mcp_client_setup(
        &self,
        client_id: &str,
        include_token: bool,
    ) -> Result<(Option<String>, Vec<McpClientStatus>), CoreError> {
        let preview = self.preview_mcp_client_setup(client_id, include_token)?;
        tracing::info!(
            command = "apply_mcp_client_setup",
            client_id = %client_id,
            includes_secret = preview.includes_secret
        );
        write_with_backup(Path::new(&preview.config_path), &preview.after_json)?;
        Ok(self.list_mcp_clients())
    }

    pub fn remove_mcp_client_setup(
        &self,
        client_id: &str,
    ) -> Result<(Option<String>, Vec<McpClientStatus>), CoreError> {
        let spec = client_specs()
            .into_iter()
            .find(|s| s.id == client_id)
            .ok_or_else(|| CoreError::ServiceError(format!("unknown MCP client '{client_id}'")))?;
        if spec.config_path.is_file() {
            let (_, existing_map) = read_json_object(&spec.config_path).map_err(|e| {
                CoreError::failed_fix(
                    format!("{} cannot be updated safely", spec.name),
                    e,
                    "Fix the JSON syntax error in that config file first.",
                )
            })?;
            let updated = remove_client_entry(existing_map, spec.root_key).map_err(|e| {
                CoreError::failed_fix(
                    format!("{} config has an unexpected layout", spec.name),
                    e,
                    "Fix the servers object in that config file and try again.",
                )
            })?;
            let text = serde_json::to_string_pretty(&updated)
                .map_err(|e| CoreError::ServiceError(e.to_string()))?
                + "\n";
            tracing::info!(command = "remove_mcp_client_setup", client_id = %client_id);
            write_with_backup(&spec.config_path, &text)?;
        }
        Ok(self.list_mcp_clients())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merge_creates_and_preserves_existing_servers() {
        let existing: Map<String, Value> = serde_json::from_str(
            r#"{
                "theme": "dark",
                "mcpServers": {
                    "other": { "command": "npx", "args": ["foo"] }
                }
            }"#,
        )
        .unwrap();
        let entry = build_server_entry(Path::new(r"C:\OLS\ols-mcp.exe"), false, None);
        let merged = merge_client_config(existing, "mcpServers", entry).unwrap();
        assert_eq!(merged["theme"], "dark");
        assert!(merged["mcpServers"]["other"].is_object());
        assert_eq!(
            merged["mcpServers"]["ols"]["command"],
            r"C:\OLS\ols-mcp.exe"
        );
        assert!(merged["mcpServers"]["ols"].get("env").is_none());
    }

    #[test]
    fn vscode_uses_servers_and_stdio_type_with_env_token() {
        let entry = build_server_entry(Path::new(r"C:\OLS\ols-mcp.exe"), true, Some("sekrit"));
        let merged = merge_client_config(Map::new(), "servers", entry).unwrap();
        assert_eq!(merged["servers"]["ols"]["type"], "stdio");
        assert_eq!(merged["servers"]["ols"]["env"]["OLS_MCP_TOKEN"], "sekrit");
        assert!(merged["servers"]["ols"]["args"]
            .as_array()
            .unwrap()
            .is_empty());
    }

    #[test]
    fn malformed_json_is_refused_and_valid_updates_keep_backup() {
        let dir = tempfile::tempdir().unwrap();
        let bad = dir.path().join("bad.json");
        std::fs::write(&bad, "{ not json").unwrap();
        assert!(read_json_object(&bad).is_err());

        let good = dir.path().join("mcp.json");
        std::fs::write(&good, r#"{"mcpServers":{"a":{"command":"x"}}}"#).unwrap();
        write_with_backup(&good, r#"{"mcpServers":{"a":{"command":"x"},"ols":{}}}"#).unwrap();
        let has_bak = std::fs::read_dir(dir.path())
            .unwrap()
            .flatten()
            .any(|e| e.file_name().to_string_lossy().contains(".bak."));
        assert!(has_bak, "backup file must be created before overwrite");
    }

    #[test]
    fn remove_deletes_only_ols_entry() {
        let existing: Map<String, Value> = serde_json::from_str(
            r#"{"mcpServers":{"other":{"command":"x"},"ols":{"command":"y"}}}"#,
        )
        .unwrap();
        let updated = remove_client_entry(existing, "mcpServers").unwrap();
        assert!(updated["mcpServers"].get("ols").is_none());
        assert!(updated["mcpServers"].get("other").is_some());
    }
}
