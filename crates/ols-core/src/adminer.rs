//! On-demand Adminer web database UI (§102 / 2.17.0).
//!
//! Adminer is downloaded as a single SHA-256-verified `adminer.php` file into
//! `runtimes/adminer/<version>/adminer.php` and served on demand over loopback using an
//! installed PHP runtime (`php.exe -S 127.0.0.1:<port> -t ...`).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::app::Inner;
use crate::error::CoreError;
use crate::process::ProcessSpec;
use crate::runtime::RuntimeEvent;

const DEFAULT_ADMINER_PORT: u16 = 18080;
/// Adminer major version the built-in OLS glassy theme and helper JS are verified against.
pub const SUPPORTED_THEME_ADMINER_MAJOR: u32 = 6;
const ADMINER_PLUGIN_RAW_BASE: &str = "https://raw.githubusercontent.com/vrana/adminer/v6.3.4/";
const MAX_PLUGIN_BYTES: u64 = 2 * 1024 * 1024;

fn adminer_auto_token() -> &'static str {
    static TOKEN: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    TOKEN
        .get_or_init(|| {
            let mut buf = [0u8; 32];
            if getrandom::fill(&mut buf).is_err() {
                // Fallback mixes monotonic/wall clock + PID if OS CSPRNG unexpectedly fails.
                let mut h = Sha256::new();
                h.update(std::process::id().to_le_bytes());
                h.update(
                    std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.as_nanos())
                        .unwrap_or(0)
                        .to_le_bytes(),
                );
                let out = h.finalize();
                buf.copy_from_slice(&out);
            }
            let mut hex = String::with_capacity(64);
            for b in buf {
                use std::fmt::Write;
                let _ = write!(&mut hex, "{b:02x}");
            }
            hex
        })
        .as_str()
}

/// Locates a bundled `adminer.php` shipped beside the executable (installer or portable layout).
/// Also checks the repository `vendor/adminer/` directory in dev builds.
pub fn bundled_adminer() -> Option<(String, PathBuf)> {
    let mut candidates = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            // Primary layout: `{app}\data\runtimes\adminer\<version>\adminer.php`
            let bundled_dir = dir.join("data").join("runtimes").join("adminer");
            if let Ok(entries) = std::fs::read_dir(&bundled_dir) {
                let mut found: Vec<(String, PathBuf)> = entries
                    .flatten()
                    .filter_map(|e| {
                        let p = e.path();
                        let php = p.join("adminer.php");
                        if !p.is_dir() || !php.is_file() {
                            return None;
                        }
                        let ver = e.file_name().to_str()?.trim_start_matches('v').to_string();
                        if !ver.is_empty()
                            && ver.bytes().all(|b| {
                                b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'+')
                            })
                        {
                            Some((ver, php))
                        } else {
                            None
                        }
                    })
                    .collect();
                found.sort_by(|a, b| crate::runtime::compare_versions(&b.0, &a.0));
                if let Some(best) = found.into_iter().next() {
                    return Some(best);
                }
            }
            // Backwards-compatible fallbacks for older bundled layouts.
            candidates.push((
                dir.join("resources").join("adminer").join("adminer.php"),
                dir.join("resources").join("adminer").join("version.txt"),
            ));
            candidates.push((
                dir.join("adminer").join("adminer.php"),
                dir.join("adminer").join("version.txt"),
            ));
            candidates.push((dir.join("adminer.php"), dir.join("adminer-version.txt")));
        }
    }
    #[cfg(debug_assertions)]
    {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        candidates.push((
            root.join("vendor").join("adminer").join("adminer.php"),
            root.join("vendor").join("adminer").join("version.txt"),
        ));
    }
    for (php, ver_file) in candidates {
        if !php.is_file() {
            continue;
        }
        let Ok(ver_raw) = std::fs::read_to_string(&ver_file) else {
            continue;
        };
        let ver = ver_raw.trim().trim_start_matches('v').to_string();
        if !ver.is_empty()
            && ver
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'+'))
        {
            return Some((ver, php));
        }
    }
    None
}

fn default_true() -> bool {
    true
}

/// Returns `true` when no version is installed yet or when its major version matches
/// `SUPPORTED_THEME_ADMINER_MAJOR`. Automatically disables the built-in OLS theme on
/// future major Adminer releases (e.g. 7.x) so the UI never breaks.
pub fn is_theme_compatible_with_version(version: Option<&str>) -> bool {
    let Some(ver) = version.map(str::trim).filter(|s| !s.is_empty()) else {
        return true;
    };
    let clean = ver.strip_prefix('v').unwrap_or(ver);
    let Some(major_str) = clean.split(['.', '-', '+']).next() else {
        return true;
    };
    match major_str.parse::<u32>() {
        Ok(major) => major == SUPPORTED_THEME_ADMINER_MAJOR,
        Err(_) => true,
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AdminerStatus {
    pub installed: bool,
    pub version: Option<String>,
    pub available_version: Option<String>,
    pub running_url: Option<String>,
    pub php_available: bool,
    #[serde(default = "default_true")]
    pub theme_compatible: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AdminerPluginEntry {
    pub id: String,
    pub name: String,
    /// `"plugin"` or `"driver"`.
    pub kind: String,
    pub description: String,
    pub filename: String,
    pub installed: bool,
    pub enabled: bool,
    pub custom: bool,
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AdminerPluginsReport {
    pub plugins_dir: String,
    pub adminer_version: Option<String>,
    pub plugins: Vec<AdminerPluginEntry>,
    #[serde(default = "default_true")]
    pub theme_compatible: bool,
}

#[derive(Debug, Clone, Copy)]
struct CatalogPlugin {
    id: &'static str,
    name: &'static str,
    kind: &'static str,
    description: &'static str,
    repo_path: &'static str,
    sha256: &'static str,
    note: Option<&'static str>,
}

const ADMINER_PLUGINS: &[CatalogPlugin] = &[
    // --- Official Plugins (`vrana/adminer` v6.3.4) ---
    CatalogPlugin {
        id: "tables-filter",
        name: "Tables Filter",
        kind: "plugin",
        description: "Filter table and view names directly in the left sidebar.",
        repo_path: "plugins/tables-filter.php",
        sha256: "9827a282f43cf62b3a870ed47f3e2525483e840ccf770432133416092e7468d1",
        note: None,
    },
    CatalogPlugin {
        id: "dark-switcher",
        name: "Dark Mode Switcher",
        kind: "plugin",
        description: "Adds a light/dark appearance toggle in Adminer.",
        repo_path: "plugins/dark-switcher.php",
        sha256: "9a787eb7f4f9002df88458e2ef150b2d712ebf8df222bd73e2f092ca537e5a27",
        note: None,
    },
    CatalogPlugin {
        id: "highlight-codemirror",
        name: "CodeMirror SQL Highlighter",
        kind: "plugin",
        description: "Syntax highlighting and keyword/table autocomplete in SQL queries.",
        repo_path: "plugins/highlight-codemirror.php",
        sha256: "cfe9dd8a30ffaac868fe32b082cf55a3c671040b3fb9f7f855c86ea3fb70ae72",
        note: None,
    },
    CatalogPlugin {
        id: "dump-json",
        name: "Export JSON",
        kind: "plugin",
        description: "Adds JSON export format to database and table dumps.",
        repo_path: "plugins/dump-json.php",
        sha256: "6f89fcc33075d9ec478a78f0327caa5d7123d5434c3e9e67b697b4ccce922b01",
        note: None,
    },
    CatalogPlugin {
        id: "dump-zip",
        name: "Export ZIP",
        kind: "plugin",
        description: "Compress exported dumps as .zip archives.",
        repo_path: "plugins/dump-zip.php",
        sha256: "dcf2affd66e600bce71a036b31989f76d02c762cfcd2d820510a83a19462d12b",
        note: None,
    },
    CatalogPlugin {
        id: "dump-xml",
        name: "Export XML",
        kind: "plugin",
        description: "Export tables and query results to structured XML.",
        repo_path: "plugins/dump-xml.php",
        sha256: "7e9072b40e70088b3d5d61feb3490714bb349500fd4319cfd2bef7ca25163db0",
        note: None,
    },
    CatalogPlugin {
        id: "dump-bz2",
        name: "Export Bzip2",
        kind: "plugin",
        description: "Compress exported dumps as .bz2 archives.",
        repo_path: "plugins/dump-bz2.php",
        sha256: "6c411b4c933f1cbe06ab2b151a3b749c87cc698872cf576471dee2315fb3cc07",
        note: None,
    },
    CatalogPlugin {
        id: "dump-date",
        name: "Dated Dump Filenames",
        kind: "plugin",
        description: "Include the current date and time in exported dump filenames.",
        repo_path: "plugins/dump-date.php",
        sha256: "334c37405bbe8c2baa8747b6a852bb2cbed6db2b080da8949c46ede5b580f04f",
        note: None,
    },
    CatalogPlugin {
        id: "dump-alter",
        name: "Dump Alter Diff",
        kind: "plugin",
        description: "Export schema changes cleanly to sync one database to another.",
        repo_path: "plugins/dump-alter.php",
        sha256: "5077908510da07c0fcbceb8035ece5831ea7b04f501508a3d2f9420a7b69e610",
        note: None,
    },
    CatalogPlugin {
        id: "import-csv",
        name: "Import CSV Table",
        kind: "plugin",
        description: "Create a new table directly from an uploaded CSV file.",
        repo_path: "plugins/import-csv.php",
        sha256: "e6b835f67382877b65a1c6a73a7dda5b981ba152130264835a3c84325d63b250",
        note: None,
    },
    CatalogPlugin {
        id: "row-numbers",
        name: "Row Numbers",
        kind: "plugin",
        description: "Display row numbers alongside query and table select results.",
        repo_path: "plugins/row-numbers.php",
        sha256: "743d0ae63cfc3a4946de7446ec4d8ad37552feded25e9924e14de526b308ff0c",
        note: None,
    },
    CatalogPlugin {
        id: "edit-foreign",
        name: "Edit Foreign Key Picker",
        kind: "plugin",
        description: "Pick related foreign key records from a dropdown in edit forms.",
        repo_path: "plugins/edit-foreign.php",
        sha256: "fca5e0bd13b676b2abff9b0a63aac8bb50135de35aac365631bf987166302041",
        note: None,
    },
    CatalogPlugin {
        id: "select-foreign",
        name: "Select Foreign Labels",
        kind: "plugin",
        description: "Show referenced row titles instead of raw IDs in table listings.",
        repo_path: "plugins/select-foreign.php",
        sha256: "98950343bd02f94808d7107bd7ac77d404a78edc62543bb12299b391bea7b86c",
        note: None,
    },
    CatalogPlugin {
        id: "edit-textarea",
        name: "Textarea for Char/Varchar",
        kind: "plugin",
        description: "Use multi-line textareas for char and varchar columns when editing.",
        repo_path: "plugins/edit-textarea.php",
        sha256: "51f7261558966fa27ccc6e4d357501a9e3768581f505f30f4b178f6a89a2b758",
        note: None,
    },
    CatalogPlugin {
        id: "enum-option",
        name: "Enum Select Dropdown",
        kind: "plugin",
        description: "Render enum columns as dropdown selects instead of radio buttons.",
        repo_path: "plugins/enum-option.php",
        sha256: "1fee6adfbdcad1dc0f62646a46d6d623fe25d1dfefab5b9ef478f8968a207157",
        note: None,
    },
    CatalogPlugin {
        id: "foreign-system",
        name: "System Foreign Links",
        kind: "plugin",
        description: "Link mysql, information_schema, and pg_catalog tables by foreign keys.",
        repo_path: "plugins/foreign-system.php",
        sha256: "a88d7e00ed5710bb209cf27fcce90b1f54605cfd0f9d07089cfc3c12f12fefc6",
        note: None,
    },
    CatalogPlugin {
        id: "table-structure",
        name: "Expanded Table Structure",
        kind: "plugin",
        description: "Show expanded column metadata on the table structure page.",
        repo_path: "plugins/table-structure.php",
        sha256: "6132baa5774174a05e7e97a4c5abea163bfeca13383b4220bad5de5b8cc84b1d",
        note: None,
    },
    CatalogPlugin {
        id: "table-indexes-structure",
        name: "Expanded Index Structure",
        kind: "plugin",
        description: "Show expanded index definitions in table structure views.",
        repo_path: "plugins/table-indexes-structure.php",
        sha256: "494b971e2e3c563e5b3fe5ab33250a6f3fbc18870ae36a07e39957ce6077df7a",
        note: None,
    },
    CatalogPlugin {
        id: "config",
        name: "UI Preferences Cookie",
        kind: "plugin",
        description: "Let users configure Adminer options and persist them in cookies.",
        repo_path: "plugins/config.php",
        sha256: "4e1df11b2040097d6bf9f0400fafd53a946bdb052bbc9c0283c426c3e36419e6",
        note: None,
    },
    // --- Official Driver Plugins (`vrana/adminer` v6.3.4 `plugins/drivers/`) ---
    CatalogPlugin {
        id: "mongo",
        name: "MongoDB Driver",
        kind: "driver",
        description: "Browse MongoDB databases and collections inside Adminer.",
        repo_path: "plugins/drivers/mongo.php",
        sha256: "40fed97d1cbeb1e39e59948c6d1773ea2300daf598a2329fe7341250ae03505",
        note: Some("Requires the PHP mongodb extension enabled on your PHP runtime."),
    },
    CatalogPlugin {
        id: "redis",
        name: "Redis Driver",
        kind: "driver",
        description: "Inspect and edit keys in local or remote Redis servers.",
        repo_path: "plugins/drivers/redis.php",
        sha256: "66cdf4a7d4b6568130e9c46ca84c7635e4d81000cf88ad38e521c165aa34f974",
        note: None,
    },
    CatalogPlugin {
        id: "elastic",
        name: "Elasticsearch Driver",
        kind: "driver",
        description: "Query indices and documents in Elasticsearch over HTTP.",
        repo_path: "plugins/drivers/elastic.php",
        sha256: "7d6d5ae8f293e5f2d5218b64ce5bb95aef567ee6d228f467caac2e98b5a2b851",
        note: None,
    },
    CatalogPlugin {
        id: "clickhouse",
        name: "ClickHouse Driver",
        kind: "driver",
        description: "Connect to ClickHouse analytical SQL databases over HTTP.",
        repo_path: "plugins/drivers/clickhouse.php",
        sha256: "0ce2f8347529d544295c366d52b5c834e3f5bdff703ce4ffd3bf6ed27e990905",
        note: None,
    },
    CatalogPlugin {
        id: "firebird",
        name: "Firebird / InterBase Driver",
        kind: "driver",
        description: "Connect to Firebird and InterBase SQL databases.",
        repo_path: "plugins/drivers/firebird.php",
        sha256: "670fb0363156ceb3fb70859b4f72abc8cee15163e010661af73739a308ba17d9",
        note: Some("Requires the PHP interbase or pdo_firebird extension."),
    },
    CatalogPlugin {
        id: "imap",
        name: "IMAP Mailbox Driver",
        kind: "driver",
        description: "Experimental driver to browse IMAP folders and messages like tables.",
        repo_path: "plugins/drivers/imap.php",
        sha256: "b9e25dabb38ee0cf156cbc55364c651329bb4e940e28b2fa4cde35122c13ff6d",
        note: Some("Requires the PHP imap extension."),
    },
    CatalogPlugin {
        id: "simpledb",
        name: "Amazon SimpleDB Driver",
        kind: "driver",
        description: "Experimental driver for AWS SimpleDB domains and attributes.",
        repo_path: "plugins/drivers/simpledb.php",
        sha256: "d6cf5838ac3d6e666e4f8e6696532e981a59180b024ab36685f9cf91388c6b1e",
        note: Some("Requires PHP curl and simplexml extensions."),
    },
    CatalogPlugin {
        id: "igdb",
        name: "IGDB API Driver",
        kind: "driver",
        description: "Experimental driver for the IGDB game database REST API.",
        repo_path: "plugins/drivers/igdb.php",
        sha256: "b2fa694838d08a38d1acf22cc7ac9e23a13810ad9d560054bd01e5dc67132f3b",
        note: Some("Authenticate using your Twitch Client-ID and Client Secret."),
    },
];

fn latest_available_version() -> Option<String> {
    crate::catalog::builtin_catalog()
        .into_iter()
        .filter(|m| m.id == "adminer")
        .max_by(|a, b| crate::runtime::compare_versions(a.version, b.version))
        .map(|m| m.version.to_string())
}

fn url_encode_component(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for b in raw.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// Builds the Adminer launch URL with connection query parameters pre-filled.
pub fn adminer_url(
    port: u16,
    engine: &str,
    db_port: Option<u16>,
    database: Option<&str>,
    sqlite_path: Option<&str>,
) -> Result<String, CoreError> {
    let base = format!("http://127.0.0.1:{port}/");
    match engine.to_ascii_lowercase().as_str() {
        "mariadb" | "mysql" => {
            let p = db_port.unwrap_or(if engine.eq_ignore_ascii_case("mysql") {
                3307
            } else {
                3306
            });
            let mut url = format!(
                "{base}?server={}&username=root",
                url_encode_component(&format!("127.0.0.1:{p}"))
            );
            if let Some(db) = database.filter(|s| !s.is_empty()) {
                url.push_str("&db=");
                url.push_str(&url_encode_component(db));
            }
            Ok(url)
        }
        "postgres" | "postgresql" | "pgsql" => {
            let p = db_port.unwrap_or(5432);
            let mut url = format!(
                "{base}?pgsql={}&username=postgres",
                url_encode_component(&format!("127.0.0.1:{p}"))
            );
            if let Some(db) = database.filter(|s| !s.is_empty()) {
                url.push_str("&db=");
                url.push_str(&url_encode_component(db));
            }
            Ok(url)
        }
        "sqlite" | "sqlite3" => {
            let mut url = format!("{base}?sqlite=&username=");
            if let Some(path) = sqlite_path.or(database).filter(|s| !s.is_empty()) {
                url.push_str("&db=");
                url.push_str(&url_encode_component(path));
            }
            Ok(url)
        }
        other => Err(CoreError::ServiceError(format!(
            "Adminer does not support '{other}'."
        ))),
    }
}

/// Canonical engine slug for keyring/settings database credentials.
fn db_credential_engine(engine: &str) -> Option<&'static str> {
    match engine.to_ascii_lowercase().as_str() {
        "mariadb" => Some("mariadb"),
        "mysql" => Some("mysql"),
        "postgres" | "postgresql" | "pgsql" => Some("postgres"),
        "mongodb" | "mongo" => Some("mongodb"),
        "redis" => Some("redis"),
        _ => None,
    }
}

/// Default loopback username for each database engine when none is saved.
fn default_db_username(engine: &str) -> &'static str {
    match engine.to_ascii_lowercase().as_str() {
        "mariadb" | "mysql" => "root",
        "postgres" | "postgresql" | "pgsql" => "postgres",
        _ => "",
    }
}

/// Builds the Adminer launch URL with custom username and one-shot loopback auto-login query flags.
/// Passwords are never placed in URLs — they are read from process env seeded via the OS keyring.
fn adminer_url_with_user(
    port: u16,
    engine: &str,
    db_port: Option<u16>,
    database: Option<&str>,
    sqlite_path: Option<&str>,
    username: &str,
) -> Result<String, CoreError> {
    let base = format!("http://127.0.0.1:{port}/");
    let enc_user = url_encode_component(username);
    match engine.to_ascii_lowercase().as_str() {
        "mariadb" | "mysql" => {
            let is_mysql = engine.eq_ignore_ascii_case("mysql");
            let p = db_port.unwrap_or(if is_mysql { 3307 } else { 3306 });
            let slug = if is_mysql { "mysql" } else { "mariadb" };
            let mut url = format!(
                "{base}?server={}&username={enc_user}&ols_auto=1&ols_engine={slug}",
                url_encode_component(&format!("127.0.0.1:{p}"))
            );
            if let Some(db) = database.filter(|s| !s.is_empty()) {
                url.push_str("&db=");
                url.push_str(&url_encode_component(db));
            }
            Ok(url)
        }
        "postgres" | "postgresql" | "pgsql" => {
            let p = db_port.unwrap_or(5432);
            let mut url = format!(
                "{base}?pgsql={}&username={enc_user}&ols_auto=1&ols_engine=postgres",
                url_encode_component(&format!("127.0.0.1:{p}"))
            );
            if let Some(db) = database.filter(|s| !s.is_empty()) {
                url.push_str("&db=");
                url.push_str(&url_encode_component(db));
            }
            Ok(url)
        }
        "sqlite" | "sqlite3" => {
            let mut url = format!("{base}?sqlite=&username=&ols_auto=1&ols_engine=sqlite");
            if let Some(path) = sqlite_path.or(database).filter(|s| !s.is_empty()) {
                url.push_str("&db=");
                url.push_str(&url_encode_component(path));
            }
            Ok(url)
        }
        other => Err(CoreError::ServiceError(format!(
            "Adminer does not support '{other}'."
        ))),
    }
}

/// Strictly allow safe CSS color/dimension characters so persisted settings cannot inject CSS rules.
fn sanitize_css_value(raw: Option<&str>, fallback: &str) -> String {
    let Some(val) = raw
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.len() <= 64)
    else {
        return fallback.to_string();
    };
    let lower = val.to_ascii_lowercase();
    if lower.contains("url(") || lower.contains("expression(") || lower.contains("var(") {
        return fallback.to_string();
    }
    if val.chars().all(|c| {
        c.is_ascii_alphanumeric() || matches!(c, '#' | '(' | ')' | ',' | '.' | '%' | ' ' | '-')
    }) {
        val.to_string()
    } else {
        fallback.to_string()
    }
}

/// Active OLS theme token subset used to render the loopback Adminer glassy stylesheet.
#[derive(Debug, Clone)]
pub struct AdminerThemeTokens {
    pub is_dark: bool,
    pub background: String,
    pub foreground: String,
    pub card: String,
    pub card_foreground: String,
    pub popover: String,
    pub primary: String,
    pub primary_foreground: String,
    pub secondary: String,
    pub secondary_foreground: String,
    pub muted: String,
    pub muted_foreground: String,
    pub accent: String,
    pub border: String,
    pub input: String,
    pub ring: String,
    pub sidebar: String,
    pub sidebar_border: String,
    pub destructive: String,
    pub success: String,
    pub warning: String,
    pub radius: String,
}

impl Default for AdminerThemeTokens {
    fn default() -> Self {
        Self {
            is_dark: true,
            background: "#050B16".into(),
            foreground: "#F8FAFC".into(),
            card: "rgba(11, 20, 38, 0.72)".into(),
            card_foreground: "#F1F5F9".into(),
            popover: "rgba(10, 18, 36, 0.92)".into(),
            primary: "#00E599".into(),
            primary_foreground: "#04120C".into(),
            secondary: "rgba(19, 32, 60, 0.72)".into(),
            secondary_foreground: "#F8FAFC".into(),
            muted: "rgba(18, 30, 56, 0.58)".into(),
            muted_foreground: "#94A3B8".into(),
            accent: "rgba(30, 58, 95, 0.45)".into(),
            border: "rgba(148, 163, 184, 0.16)".into(),
            input: "rgba(13, 23, 44, 0.72)".into(),
            ring: "rgba(0, 229, 153, 0.42)".into(),
            sidebar: "rgba(5, 11, 22, 0.78)".into(),
            sidebar_border: "rgba(148, 163, 184, 0.14)".into(),
            destructive: "#F87171".into(),
            success: "#34D399".into(),
            warning: "#FBBF24".into(),
            radius: "0.5rem".into(),
        }
    }
}

impl AdminerThemeTokens {
    fn from_json(value: &serde_json::Value) -> Self {
        let d = Self::default();
        let get = |k: &str| value.get(k).and_then(|v| v.as_str());
        let is_dark = match get("mode") {
            Some("light") => false,
            Some("dark") => true,
            _ => d.is_dark,
        };
        Self {
            is_dark,
            background: sanitize_css_value(get("background"), &d.background),
            foreground: sanitize_css_value(get("foreground"), &d.foreground),
            card: sanitize_css_value(get("card"), &d.card),
            card_foreground: sanitize_css_value(get("cardForeground"), &d.card_foreground),
            popover: sanitize_css_value(get("popover"), &d.popover),
            primary: sanitize_css_value(get("primary"), &d.primary),
            primary_foreground: sanitize_css_value(get("primaryForeground"), &d.primary_foreground),
            secondary: sanitize_css_value(get("secondary"), &d.secondary),
            secondary_foreground: sanitize_css_value(
                get("secondaryForeground"),
                &d.secondary_foreground,
            ),
            muted: sanitize_css_value(get("muted"), &d.muted),
            muted_foreground: sanitize_css_value(get("mutedForeground"), &d.muted_foreground),
            accent: sanitize_css_value(get("accent"), &d.accent),
            border: sanitize_css_value(get("border"), &d.border),
            input: sanitize_css_value(get("input"), &d.input),
            ring: sanitize_css_value(get("ring"), &d.ring),
            sidebar: sanitize_css_value(get("sidebar"), &d.sidebar),
            sidebar_border: sanitize_css_value(get("sidebarBorder"), &d.sidebar_border),
            destructive: sanitize_css_value(get("destructive"), &d.destructive),
            success: sanitize_css_value(get("success"), &d.success),
            warning: sanitize_css_value(get("warning"), &d.warning),
            radius: sanitize_css_value(get("radius"), &d.radius),
        }
    }
}

/// Renders a modern, high-contrast glassy Adminer stylesheet derived from the active OLS theme tokens.
/// Explicitly overrides Adminer 6's `default.css` and `dark.css` layout, blue palette, sticky bars,
/// and `#lang`/`#menu` positioning so text stays crisp and elements never overlap.
pub fn render_glassy_css(t: &AdminerThemeTokens) -> String {
    let scheme = if t.is_dark { "dark" } else { "light" };
    let glow_a = if t.is_dark { "0.14" } else { "0.10" };
    let glow_b = if t.is_dark { "0.08" } else { "0.06" };
    let table_stripe = if t.is_dark {
        "rgba(255, 255, 255, 0.03)"
    } else {
        "rgba(15, 23, 42, 0.03)"
    };
    let row_hover = if t.is_dark {
        "rgba(255, 255, 255, 0.07)"
    } else {
        "rgba(15, 23, 42, 0.06)"
    };
    let row_checked = "color-mix(in srgb, var(--ols-primary) 16%, transparent)";
    // Mix solid --bg with --fg so sticky table headers, sticky columns, and the bottom dock stay
    // 100% opaque (preventing scrolled row text from bleeding behind them regardless of card alpha).
    let thead_bg = "color-mix(in srgb, var(--bg) 91%, var(--fg))";
    let sticky_cell_bg = "color-mix(in srgb, var(--bg) 95%, var(--fg))";
    let dock_bg = "color-mix(in srgb, var(--bg) 93%, var(--fg))";
    let legend_bg = "color-mix(in srgb, var(--bg) 94%, var(--fg))";
    let thead_shadow = if t.is_dark {
        "0 2px 8px rgba(0, 0, 0, 0.28)"
    } else {
        "0 2px 8px rgba(15, 23, 42, 0.08)"
    };
    let chevron_hex = if t.is_dark { "%23a1a1aa" } else { "%23475569" };
    let logo_variant = if t.is_dark { "dark" } else { "light" };
    let val_char = if t.is_dark { "#6ee7b7" } else { "#047857" };
    let val_date = if t.is_dark { "#93c5fd" } else { "#1d4ed8" };
    let val_enum = if t.is_dark { "#fcd34d" } else { "#b45309" };
    let val_bin = if t.is_dark { "#fca5a5" } else { "#b91c1c" };
    let mark_bg = if t.is_dark {
        "rgba(250, 204, 21, 0.22)"
    } else {
        "rgba(250, 204, 21, 0.35)"
    };
    let shadow_panel = if t.is_dark {
        "0 10px 30px rgba(0, 0, 0, 0.38), inset 0 1px 0 rgba(255, 255, 255, 0.06)"
    } else {
        "0 8px 24px rgba(15, 23, 42, 0.08), inset 0 1px 0 rgba(255, 255, 255, 0.78)"
    };
    let jush_block = if t.is_dark {
        "--text-color:#e2e8f0;--bg-color:rgba(15,23,42,0.55);--border-color:var(--ols-border);--php-color:#fde68a;--string-color:#6ee7b7;--string-plain-color:#86efac;--keyword-color:#93c5fd;--identifier-color:#fca5a5;--value-color:#d8b4fe;--number-color:#5eead4;--attribute-color:#67e8f9;--js-bg-color:rgba(30,58,138,0.28);--css-bg-color:rgba(113,63,18,0.28);--php-bg-color:rgba(124,45,18,0.28);--php-sql-bg-color:rgba(113,63,18,0.28);--mark-bg-color:rgba(250,204,21,0.25);"
    } else {
        "--text-color:#0f172a;--bg-color:rgba(241,245,249,0.8);--border-color:var(--ols-border);--php-color:#7c2d12;--string-color:#047857;--string-plain-color:#15803d;--keyword-color:#1d4ed8;--identifier-color:#b91c1c;--value-color:#7e22ce;--number-color:#0f766e;--attribute-color:#0e7490;--js-bg-color:#eef2ff;--css-bg-color:#fef9c3;--php-bg-color:#fff1f2;--php-sql-bg-color:#fef3c7;--mark-bg-color:rgba(250,204,21,0.35);"
    };
    format!(
        r#"/* Adminer design ols-glassy */
:root {{
  color-scheme: {scheme};
  --bg: {bg};
  --fg: {fg};
  --dim: {muted};
  --lit: {accent};
  --ols-card: {card};
  --ols-card-fg: {card_fg};
  --ols-popover: {popover};
  --ols-primary: {primary};
  --ols-primary-fg: {primary_fg};
  --ols-secondary: {secondary};
  --ols-secondary-fg: {secondary_fg};
  --ols-muted: {muted};
  --ols-muted-fg: {muted_fg};
  --ols-accent: {accent};
  --ols-border: {border};
  --ols-input: {input};
  --ols-ring: {ring};
  --ols-sidebar: {sidebar};
  --ols-sidebar-border: {sidebar_border};
  --ols-destructive: {destructive};
  --ols-success: {success};
  --ols-warning: {warning};
  --ols-radius: {radius};
}}

* {{ box-sizing: border-box; }}

html, body {{
  min-height: 100%;
  min-width: 0;
  margin: 0;
  color: var(--fg);
  background-color: var(--bg);
  background-image:
    radial-gradient(56rem 34rem at 10% -10%, color-mix(in srgb, var(--ols-primary) 13%, transparent), transparent 62%),
    radial-gradient(48rem 30rem at 92% 0%, color-mix(in srgb, var(--ols-muted-fg) 10%, transparent), transparent 60%),
    radial-gradient(44rem 26rem at 52% 100%, color-mix(in srgb, var(--ols-primary) 7%, transparent), transparent 64%);
  background-attachment: fixed;
  font-family: "Inter", "Segoe UI", system-ui, -apple-system, sans-serif;
  font-size: 13.5px;
  line-height: 1.5;
  -webkit-font-smoothing: antialiased;
}}

/* Links */
a, a:link, a:visited {{
  color: var(--ols-primary);
  text-decoration: none;
  transition: opacity 120ms ease, background-color 120ms ease, color 120ms ease;
}}
a:hover, a:focus-visible {{
  color: var(--ols-primary);
  text-decoration: underline;
  text-underline-offset: 2px;
  opacity: 0.92;
}}
button.link {{
  color: var(--ols-primary);
  background: none;
  border: none;
  padding: 0;
}}
button.link:hover {{ color: var(--fg); }}

/* Reset Adminer dark.css inverted blue icon boxes */
.icon {{
  filter: none;
  background-color: var(--ols-muted);
  border: 1px solid var(--ols-border);
  border-radius: 4px;
}}
.icon:hover {{
  background-color: var(--ols-accent);
}}

/* Subtle doc link icons inside headers */
a.jush-help, thead th a[href*="doc"], thead th a[href*="dev.mysql.com"], thead th a[href*="mariadb.com"], thead th a[href*="postgresql.org"], thead th a[href*="sqlite.org"] {{
  opacity: 0.45;
  font-size: 10px;
  margin-inline-start: 4px;
  vertical-align: middle;
  filter: grayscale(1);
}}
a.jush-help:hover, thead th a[href*="doc"]:hover, thead th a[href*="dev.mysql.com"]:hover, thead th a[href*="mariadb.com"]:hover, thead th a[href*="postgresql.org"]:hover, thead th a[href*="sqlite.org"]:hover {{
  opacity: 0.95;
  filter: none;
  text-decoration: none;
}}

/* Scrollbars */
::-webkit-scrollbar {{ width: 9px; height: 9px; }}
::-webkit-scrollbar-track {{ background: transparent; }}
::-webkit-scrollbar-thumb {{
  background: color-mix(in srgb, var(--ols-muted-fg) 32%, transparent);
  border-radius: 999px;
  border: 2px solid transparent;
  background-clip: content-box;
}}
::-webkit-scrollbar-thumb:hover {{
  background: color-mix(in srgb, var(--ols-muted-fg) 54%, transparent);
  background-clip: content-box;
}}

/* Frosted glass sidebar — pin header, DB picker, links, and language footer; scroll only #tables/#logins */
#menu {{
  position: fixed;
  top: 0;
  bottom: 0;
  inset-inline-start: 0;
  width: 248px;
  margin: 0;
  padding: 14px 12px 12px;
  height: 100vh;
  max-height: 100vh;
  display: flex;
  flex-direction: column;
  gap: 8px;
  overflow: hidden;
  color: var(--fg);
  background: var(--ols-sidebar);
  backdrop-filter: blur(22px) saturate(140%);
  -webkit-backdrop-filter: blur(22px) saturate(140%);
  border-inline-end: 1px solid var(--ols-sidebar-border);
  box-shadow: 4px 0 28px rgba(0, 0, 0, {glow_a});
  z-index: 20;
}}

#menu > form {{
  flex-shrink: 0;
}}

#menu > form:has(#lang) {{
  order: 99;
  margin-top: auto;
  padding-top: 10px;
  border-top: 1px solid var(--ols-sidebar-border);
}}

/* Keep language selector inside sidebar flow so it never overlaps h1 or breadcrumb */
#lang {{
  position: static !important;
  inset: auto !important;
  margin: 0;
  padding: 2px 2px 0;
  font-size: 11.5px;
  color: var(--ols-muted-fg);
  display: flex;
  align-items: center;
  gap: 6px;
}}
#lang label {{
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  width: 100%;
}}
#lang select {{
  min-width: 0;
  flex: 1 1 auto;
  padding: 4px 8px;
  font-size: 12px;
}}

#menu h1 {{
  flex-shrink: 0;
  margin: 0;
  padding: 10px 12px;
  border-radius: var(--ols-radius);
  background: var(--ols-card);
  border: 1px solid var(--ols-border);
  font-size: 15px;
  font-weight: 700;
  letter-spacing: -0.02em;
  color: var(--fg);
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 6px 8px;
}}

/* Keeps Adminer's official name/logo/version intact with a calm, integrated OLS theme caption */
#menu h1::after {{
  content: "OLS theme";
  display: flex;
  align-items: center;
  flex-basis: 100%;
  margin-top: 8px;
  padding: 8px 2px 0 24px;
  border-top: 1px solid color-mix(in srgb, var(--ols-border) 75%, transparent);
  font-size: 11px;
  font-weight: 500;
  letter-spacing: 0.01em;
  line-height: 1.25;
  color: var(--ols-muted-fg);
  background: url("ols-logo.png?v={logo_variant}") 1px calc(50% + 4px) / 16px 16px no-repeat;
}}

#menu::after {{
  content: "Adminer · styled by OpenLocalServer";
  order: 100;
  flex-shrink: 0;
  font-size: 10.5px;
  color: var(--ols-muted-fg);
  text-align: center;
  padding: 4px 2px 2px;
  opacity: 0.85;
}}

#menu h1 a, #h1 {{
  color: var(--fg) !important;
  background: none !important;
  font-style: normal;
  text-decoration: none;
  display: inline-flex;
  align-items: center;
  gap: 6px;
}}

#menu .version, .version {{
  font-size: 11px;
  font-weight: 500;
  color: var(--ols-muted-fg);
  padding: 2px 7px;
  border-radius: 999px;
  background: var(--ols-muted);
  border: 1px solid var(--ols-border);
  white-space: nowrap;
}}

#menu p, #menu .links, #dbs {{
  margin: 0;
  padding: 8px 0;
  flex-shrink: 0;
  border-bottom: 1px solid var(--ols-sidebar-border);
}}

#menu a, #tables a, #tables span, #logins a {{
  background: transparent !important;
}}

#dbs label {{
  display: flex;
  flex-direction: column;
  gap: 4px;
  font-size: 11.5px;
  color: var(--ols-muted-fg);
}}
#dbs select {{
  width: 100%;
}}

#menu p.links {{
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
  padding: 8px 0;
  background: transparent;
  border: none;
  border-bottom: 1px solid var(--ols-sidebar-border);
  border-radius: 0;
  box-shadow: none;
  backdrop-filter: none;
}}
#menu p.links a {{
  margin: 0;
  padding: 5px 8px;
  font-size: 12px;
  font-weight: 500;
  color: var(--fg);
  border-radius: calc(var(--ols-radius) - 2px);
}}
#menu p.links a:hover, #menu p.links a.active {{
  background: var(--ols-accent) !important;
  color: var(--ols-primary);
  text-decoration: none;
}}

#tables li.ols-row-hidden {{
  display: none !important;
}}

/* Pinned HeidiSQL-style sidebar table search (OLS theme only) */
.ols-sidebar-filter {{
  position: relative;
  display: flex;
  align-items: center;
  gap: 6px;
  flex-shrink: 0;
  margin: 0;
  padding: 2px 0 0;
}}
.ols-sidebar-filter input[type="search"] {{
  width: 100%;
  min-width: 0;
  flex: 1 1 auto;
  height: 28px;
  padding: 3px 9px;
  font-size: 12px;
  border-radius: calc(var(--ols-radius) - 2px);
  background: var(--ols-input);
  color: var(--fg);
  border: 1px solid var(--ols-border);
}}
.ols-sidebar-filter input[type="search"].is-active {{
  border-color: var(--ols-primary);
  box-shadow: 0 0 0 1px color-mix(in srgb, var(--ols-primary) 35%, transparent);
}}
.ols-sidebar-filter .ols-sb-count {{
  flex-shrink: 0;
  font-size: 10.5px;
  font-weight: 600;
  color: var(--ols-primary);
  font-variant-numeric: tabular-nums;
  white-space: nowrap;
}}

#tables, #logins {{
  list-style: none;
  margin: 0;
  flex: 1 1 0;
  min-height: 0;
  /* Override Adminer functions.js menuOver()/menuOut() inline overflow='visible'|'hidden'. */
  overflow-y: auto !important;
  overflow-x: hidden !important;
  overscroll-behavior: contain;
  border-bottom: none;
  padding: 4px 6px 8px 0;
  white-space: normal;
}}

#tables li, #logins li {{
  margin: 1px 0;
  padding: 0;
  flex-shrink: 0;
  border-radius: calc(var(--ols-radius) - 2px);
  display: flex;
  align-items: center;
  gap: 2px;
}}

#tables li a, #logins li a {{
  display: block;
  padding: 4px 8px;
  border-radius: calc(var(--ols-radius) - 2px);
  color: var(--fg);
  font-size: 12.5px;
  font-weight: 450;
  text-decoration: none;
}}

#tables li a.select {{
  flex: 0 0 auto;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 22px;
  height: 22px;
  padding: 0;
  border-radius: 4px;
  color: var(--ols-muted-fg);
  opacity: 0.65;
}}
#tables li a.select:hover {{
  opacity: 1;
  color: var(--ols-primary);
  background: color-mix(in srgb, var(--ols-primary) 14%, transparent) !important;
}}
#tables li a.select svg {{
  width: 12px;
  height: 12px;
}}

#tables li a.structure, #tables li a:last-child, #logins li a {{
  flex: 1 1 auto;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}}

#tables li:hover, #logins li:hover {{
  background: var(--ols-accent);
}}
#tables li a:hover, #logins li a:hover {{
  color: var(--fg);
  text-decoration: none;
}}
#tables li a.active, #menu .active {{
  color: var(--ols-primary) !important;
  font-weight: 600;
  box-shadow: inset 2px 0 0 var(--ols-primary);
}}

html[dir="rtl"] #menu h1::after {{
  padding: 8px 24px 0 2px;
  background-position: calc(100% - 1px) calc(50% + 4px);
}}
html[lang="ar"] #menu h1::after {{
  content: "سمة OLS";
}}
html[lang="ar"] #menu::after {{
  content: "Adminer · بتصميم OpenLocalServer";
}}
html[lang="fa"] #menu h1::after {{
  content: "پوسته OLS";
}}
html[lang="he"] #menu h1::after {{
  content: "ערכת OLS";
}}
html[dir="rtl"] #tables li a.active,
html[dir="rtl"] #menu .active {{
  box-shadow: inset -2px 0 0 var(--ols-primary);
}}
html[dir="rtl"] #tables li a {{
  direction: ltr;
  unicode-bidi: isolate;
  text-align: end;
}}
html[dir="rtl"] select:not([multiple]):not([size]),
html[dir="rtl"] select[size="1"] {{
  padding-right: 9px !important;
  padding-left: 28px !important;
  background-position: left 9px center !important;
}}
html[dir="rtl"] #menu {{
  box-shadow: -4px 0 28px rgba(0, 0, 0, {glow_a});
}}
/* Main content area */
#content {{
  margin: 0;
  margin-inline-start: 248px;
  padding: 64px 24px 56px;
  min-height: 100vh;
  min-width: 0;
  background: transparent;
}}

/* Top glass breadcrumb bar + logout button */
#breadcrumb {{
  position: fixed;
  top: 0;
  inset-inline-start: 248px;
  inset-inline-end: 0;
  height: 48px;
  margin: 0;
  padding-inline: 24px 170px;
  display: flex;
  align-items: center;
  gap: 8px;
  overflow: hidden;
  white-space: nowrap;
  font-size: 12.5px;
  color: var(--ols-muted-fg);
  background: var(--ols-sidebar);
  backdrop-filter: blur(20px) saturate(140%);
  -webkit-backdrop-filter: blur(20px) saturate(140%);
  border-bottom: 1px solid var(--ols-sidebar-border);
  z-index: 15;
}}
#breadcrumb a {{
  color: var(--fg);
  font-weight: 500;
}}
#breadcrumb a:hover {{
  color: var(--ols-primary);
}}

#jump.fixed {{
  position: static;
  padding: 0;
  margin: 0;
  background: transparent;
}}
#jump input[type="search"] {{
  width: 11rem;
  padding: 5px 10px;
  border-radius: 999px;
  background: var(--ols-input);
  border: 1px solid var(--ols-border);
  color: var(--fg);
  font-size: 12px;
}}
#jump-list {{
  background: var(--ols-popover);
  border: 1px solid var(--ols-border);
  border-radius: var(--ols-radius);
  box-shadow: {shadow_panel};
  backdrop-filter: blur(20px);
  color: var(--fg);
  z-index: 40;
}}
#jump-list .current {{
  background: var(--ols-accent);
}}
#jump-list li > small {{
  color: var(--ols-muted-fg);
}}

.logout {{
  position: fixed;
  top: 8px;
  inset-inline-end: 18px;
  margin: 0;
  padding: 0;
  background: transparent !important;
  box-shadow: none !important;
  display: flex;
  align-items: center;
  gap: 10px;
  z-index: 25;
  font-size: 12px;
  color: var(--ols-muted-fg);
}}
.logout #donation {{
  display: inline-flex;
  align-items: center;
  margin-inline-start: 2px;
  text-decoration: none;
}}
.logout input[type="submit"] {{
  padding: 5px 12px;
  font-size: 12px;
  background: var(--ols-secondary) !important;
  color: var(--ols-secondary-fg) !important;
  border: 1px solid var(--ols-border) !important;
  box-shadow: none !important;
}}
.logout input[type="submit"]:hover {{
  border-color: color-mix(in srgb, var(--ols-primary) 55%, var(--ols-border)) !important;
}}

/* Page headings — override Adminer dark.css blue #3c678d banner */
#content h2 {{
  margin: 0 0 10px;
  margin-inline-start: 0;
  padding: 9px 14px;
  font-size: 16px;
  font-weight: 700;
  letter-spacing: -0.02em;
  color: var(--fg);
  background: var(--ols-card);
  border: 1px solid var(--ols-border);
  border-inline-start: 3px solid var(--ols-primary);
  border-radius: var(--ols-radius);
  backdrop-filter: blur(18px) saturate(135%);
  -webkit-backdrop-filter: blur(18px) saturate(135%);
  box-shadow: {shadow_panel};
}}

/* Compact merged header bar (Title + tab links on 1 row) */
.ols-page-header {{
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 8px 14px;
  margin: 0 0 12px;
  padding: 6px 10px 6px 14px;
  background: var(--ols-card);
  border: 1px solid var(--ols-border);
  border-inline-start: 3px solid var(--ols-primary);
  border-radius: var(--ols-radius);
  backdrop-filter: blur(18px) saturate(135%);
  -webkit-backdrop-filter: blur(18px) saturate(135%);
  box-shadow: {shadow_panel};
  flex-shrink: 0;
}}
#content .ols-page-header h2 {{
  margin: 0 !important;
  padding: 0 !important;
  background: transparent !important;
  border: none !important;
  box-shadow: none !important;
  backdrop-filter: none !important;
  -webkit-backdrop-filter: none !important;
  font-size: 15.5px;
}}
#content .ols-page-header p.links {{
  margin: 0 !important;
  padding: 3px !important;
  display: inline-flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 2px;
  background: var(--ols-muted) !important;
  border: 1px solid var(--ols-border) !important;
  border-radius: calc(var(--ols-radius) - 1px) !important;
  box-shadow: none !important;
  backdrop-filter: none !important;
  -webkit-backdrop-filter: none !important;
}}
#content .ols-page-header p.links a {{
  display: inline-flex;
  align-items: center;
  gap: 5px;
  padding: 4px 10px;
  font-size: 12px;
  font-weight: 500;
  color: var(--ols-muted-fg) !important;
  background: transparent !important;
  border: 1px solid transparent !important;
  border-radius: calc(var(--ols-radius) - 3px);
  text-decoration: none !important;
  transition: background-color 120ms ease, color 120ms ease;
}}
#content .ols-page-header p.links a:hover {{
  color: var(--fg) !important;
  background: color-mix(in srgb, var(--fg) 8%, transparent) !important;
}}
#content .ols-page-header p.links a.ols-tab-active {{
  color: var(--ols-primary-fg) !important;
  background: var(--ols-primary) !important;
  font-weight: 600;
  box-shadow: 0 2px 8px color-mix(in srgb, var(--ols-primary) 26%, transparent);
}}
#content .ols-page-header p.links a svg {{
  width: 13px;
  height: 13px;
  flex-shrink: 0;
  opacity: 0.9;
}}

.ols-sr-only {{
  position: absolute !important;
  width: 1px !important;
  height: 1px !important;
  padding: 0 !important;
  margin: -1px !important;
  overflow: hidden !important;
  clip: rect(0, 0, 0, 0) !important;
  white-space: nowrap !important;
  border: 0 !important;
}}

/* Single compact row holding quick filter + Adminer search-in-tables fieldset */
.ols-toolbar-row {{
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 8px 12px;
  margin: 0 0 10px;
  padding: 6px 10px;
  border-radius: var(--ols-radius);
  background: var(--ols-card);
  border: 1px solid var(--ols-border);
  flex-shrink: 0;
}}
.ols-toolbar-row .ols-table-toolbar {{
  flex: 1 1 320px;
  margin: 0;
  padding: 0;
  background: transparent;
  border: none;
  box-shadow: none;
}}
.ols-toolbar-row fieldset {{
  display: flex;
  align-items: center;
  gap: 6px;
  margin: 0;
  padding: 0;
  border: none;
  background: transparent;
  box-shadow: none;
  backdrop-filter: none;
  -webkit-backdrop-filter: none;
}}
.ols-toolbar-row fieldset legend {{
  display: none;
}}
.ols-toolbar-row fieldset > div {{
  display: flex;
  flex-wrap: nowrap;
  align-items: center;
  gap: 6px;
}}
.ols-toolbar-row fieldset input[type="search"],
.ols-toolbar-row fieldset select {{
  height: 28px;
  padding: 2px 8px;
  font-size: 12px;
}}
.ols-toolbar-row fieldset input[type="submit"] {{
  height: 28px;
  padding: 0 11px;
  font-size: 12px;
}}

/* Single slim footer strip for Create table / view / procedure / function / event */
.ols-db-create-bar {{
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 4px 12px;
  margin: 10px 0 0;
  padding: 4px 10px;
  font-size: 12px;
  color: var(--ols-muted-fg);
  background: color-mix(in srgb, var(--ols-card) 75%, transparent);
  border: 1px solid var(--ols-border);
  border-radius: var(--ols-radius);
  flex-shrink: 0;
}}
.ols-db-create-bar a {{
  color: var(--fg);
  font-weight: 500;
  padding: 2px 6px;
  border-radius: 4px;
}}
.ols-db-create-bar a:hover {{
  background: var(--ols-accent);
  color: var(--ols-primary);
  text-decoration: none;
}}
.ols-db-create-bar .ols-create-sep {{
  color: var(--ols-border);
  user-select: none;
}}
.ols-db-create-bar .ols-create-label {{
  font-size: 11px;
  font-weight: 600;
  text-transform: uppercase;
  letter-spacing: 0.04em;
  color: var(--ols-muted-fg);
}}

#content h3 {{
  margin: 18px 0 8px;
  font-size: 13.5px;
  font-weight: 600;
  color: var(--fg);
}}

/* Glass cards & containers */
fieldset, #content table.layout, .scrollable, #content > p.links {{
  background: var(--ols-card);
  color: var(--ols-card-fg);
  backdrop-filter: blur(16px) saturate(135%);
  -webkit-backdrop-filter: blur(16px) saturate(135%);
  border: 1px solid var(--ols-border);
  border-radius: var(--ols-radius);
  box-shadow: {shadow_panel};
}}

fieldset {{
  display: inline-block;
  vertical-align: top;
  margin: 10px 8px 0 0;
  padding: 10px 14px 12px;
  border-color: var(--ols-border);
}}

legend {{
  padding: 1px 7px;
  font-size: 11.5px;
  font-weight: 600;
  color: var(--ols-muted-fg);
  background: {legend_bg};
  border-radius: 4px;
}}
legend a.toggle {{
  color: var(--fg);
}}

#content > p.links, #content p.links {{
  display: inline-flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px;
  padding: 6px 8px;
  margin: 4px 0 12px;
}}

#content fieldset > div,
#content fieldset > div > p,
#content fieldset > div > div {{
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px;
}}
#content fieldset > div > p {{
  margin: 0;
}}
#content fieldset > div > table {{
  flex: 1 1 100%;
}}
#content fieldset legend {{
  margin-bottom: 4px;
}}

#content p.links a {{
  margin: 0;
  padding: 5px 10px;
  border-radius: calc(var(--ols-radius) - 2px);
  color: var(--fg);
  font-size: 12.5px;
  font-weight: 500;
  text-decoration: none;
}}
#content p.links a:hover, #content p.links a.active {{
  background: var(--ols-accent);
  color: var(--ols-primary);
}}

/* Scrollable table wrapper — keeps sticky thead pinned cleanly at top: 0 */
.scrollable {{
  margin: 12px 0 0;
  max-width: 100%;
  max-height: calc(100vh - 210px);
  overflow: auto;
}}
.scrollable > table {{
  width: 100%;
  margin: 0;
  border: none;
  border-radius: 0;
  box-shadow: none;
  background: transparent;
}}
/* True max-content columns with seamless filler + mouse-drag resizing (OLS theme only) */
.scrollable > table.ols-resizable {{
  width: 100%;
  min-width: 100%;
}}
.scrollable > table.ols-resizable.ols-cols-fixed {{
  table-layout: fixed;
  min-width: 100%;
}}
table.ols-resizable:not(.ols-cols-fixed) th.ols-filler,
table.ols-resizable:not(.ols-cols-fixed) td.ols-filler {{
  width: 100%;
}}
table.ols-resizable th.ols-filler,
table.ols-resizable td.ols-filler {{
  padding: 0 !important;
  user-select: none;
  cursor: default;
}}
table.ols-resizable thead th.ols-filler,
table.ols-resizable thead td.ols-filler {{
  border-left: none !important;
}}
table.ols-filler-hidden .ols-filler,
table.ols-filler-hidden .ols-filler-col {{
  display: none;
}}
table.ols-resizable thead th,
table.ols-resizable thead td,
table.ols-resizable tbody td:not(:has(input, select, textarea)),
table.ols-resizable tbody th:not(:has(input, select, textarea)) {{
  white-space: nowrap;
}}
table.ols-resizable.ols-cols-fixed thead th,
table.ols-resizable.ols-cols-fixed thead td,
table.ols-resizable.ols-cols-fixed tbody td:not(:has(input, select, textarea)),
table.ols-resizable.ols-cols-fixed tbody th:not(:has(input, select, textarea)) {{
  overflow: hidden;
  text-overflow: ellipsis;
}}
table.ols-resizable tbody td input:not([type="checkbox"]):not([type="radio"]):not([type="submit"]),
table.ols-resizable tbody td textarea {{
  min-width: 140px;
  max-width: 480px;
  border-color: var(--ols-primary);
  box-shadow: 0 0 0 2px var(--ols-ring);
}}
td.ols-cell-editing,
th.ols-cell-editing {{
  background: color-mix(in srgb, var(--ols-primary) 12%, transparent) !important;
  box-shadow: inset 0 0 0 1px color-mix(in srgb, var(--ols-primary) 50%, transparent);
}}

/* Modals (Edit row & Unsaved changes) with smooth zoom in/out animation */
.ols-modal-backdrop {{
  position: fixed;
  inset: 0;
  z-index: 9999;
  display: flex;
  align-items: center;
  justify-content: center;
  padding: 20px;
  background: rgba(0, 0, 0, 0.56);
  backdrop-filter: blur(6px);
  -webkit-backdrop-filter: blur(6px);
  opacity: 0;
  transition: opacity 190ms cubic-bezier(0.16, 1, 0.3, 1);
}}
.ols-modal-backdrop.is-open {{
  opacity: 1;
}}
.ols-modal-backdrop.is-closing {{
  opacity: 0;
  pointer-events: none;
  transition-duration: 150ms;
}}
.ols-modal {{
  width: 100%;
  max-width: 560px;
  max-height: calc(100vh - 48px);
  display: flex;
  flex-direction: column;
  background: {dock_bg};
  color: var(--fg);
  border: 1px solid var(--ols-border);
  border-radius: calc(var(--ols-radius) + 4px);
  box-shadow: 0 24px 64px rgba(0, 0, 0, 0.55);
  overflow: hidden;
  opacity: 0;
  transform: scale(0.93) translateY(8px);
  transform-origin: center center;
  transition: opacity 200ms cubic-bezier(0.16, 1, 0.3, 1), transform 200ms cubic-bezier(0.16, 1, 0.3, 1);
  will-change: opacity, transform;
}}
.ols-modal-backdrop.is-open .ols-modal {{
  opacity: 1;
  transform: scale(1) translateY(0);
}}
.ols-modal-backdrop.is-closing .ols-modal {{
  opacity: 0;
  transform: scale(0.94) translateY(6px);
  transition-duration: 150ms;
}}
@media (prefers-reduced-motion: reduce) {{
  .ols-modal-backdrop,
  .ols-modal {{
    transition: none !important;
  }}
}}
.ols-modal.is-wide {{
  max-width: 820px;
}}
.ols-modal-head {{
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 14px 18px;
  border-bottom: 1px solid var(--ols-border);
}}
.ols-modal-head svg {{
  width: 18px;
  height: 18px;
  flex-shrink: 0;
  color: var(--ols-warning);
}}
.ols-modal-title {{
  margin: 0;
  font-size: 14.5px;
  font-weight: 700;
  letter-spacing: -0.01em;
  color: var(--fg);
}}
.ols-modal-sub {{
  margin: 2px 0 0;
  font-size: 12px;
  color: var(--ols-muted-fg);
}}
.ols-modal-body {{
  padding: 14px 18px;
  overflow: auto;
  display: flex;
  flex-direction: column;
  gap: 12px;
}}
.ols-diff-grid {{
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 12px;
}}
@media (max-width: 700px) {{
  .ols-diff-grid {{
    grid-template-columns: 1fr;
  }}
}}
.ols-diff-pane {{
  display: flex;
  flex-direction: column;
  min-width: 0;
  border: 1px solid var(--ols-border);
  border-radius: var(--ols-radius);
  background: var(--ols-input);
  overflow: hidden;
}}
.ols-diff-pane.is-prev {{
  border-color: color-mix(in srgb, var(--ols-destructive) 36%, var(--ols-border));
}}
.ols-diff-pane.is-next {{
  border-color: color-mix(in srgb, var(--ols-primary) 45%, var(--ols-border));
}}
.ols-diff-head {{
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  padding: 6px 10px;
  font-size: 11px;
  font-weight: 600;
  text-transform: uppercase;
  letter-spacing: 0.04em;
  border-bottom: 1px solid var(--ols-border);
}}
.ols-diff-pane.is-prev .ols-diff-head {{
  color: var(--ols-destructive);
  background: color-mix(in srgb, var(--ols-destructive) 10%, transparent);
}}
.ols-diff-pane.is-next .ols-diff-head {{
  color: var(--ols-primary);
  background: color-mix(in srgb, var(--ols-primary) 12%, transparent);
}}
.ols-diff-meta {{
  font-size: 10.5px;
  font-weight: 500;
  text-transform: none;
  letter-spacing: 0;
  color: var(--ols-muted-fg);
  font-variant-numeric: tabular-nums;
}}
.ols-diff-pre {{
  margin: 0;
  padding: 10px 12px;
  min-height: 44px;
  max-height: 260px;
  overflow: auto;
  border: none;
  border-radius: 0;
  background: transparent;
  color: var(--fg);
  font-family: "JetBrains Mono", "Cascadia Code", "Fira Code", Consolas, monospace;
  font-size: 12px;
  line-height: 1.5;
  white-space: pre-wrap;
  word-break: break-word;
  overflow-wrap: anywhere;
}}
.ols-diff-pre.is-empty {{
  color: var(--ols-muted-fg);
  font-style: italic;
  font-family: inherit;
}}
.ols-modal-foot {{
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: flex-end;
  gap: 8px;
  padding: 12px 18px;
  border-top: 1px solid var(--ols-border);
  background: color-mix(in srgb, var(--ols-muted) 45%, transparent);
}}
.ols-modal-foot button {{
  display: inline-flex;
  align-items: center;
  gap: 6px;
  height: 30px;
  padding: 0 12px;
  font-size: 12.5px;
  font-weight: 600;
  margin: 0 !important;
}}
.ols-modal-foot button svg {{
  width: 13px;
  height: 13px;
  flex-shrink: 0;
}}
.ols-modal-foot button.ols-btn-discard:hover {{
  border-color: color-mix(in srgb, var(--ols-destructive) 65%, transparent);
  color: var(--ols-destructive);
}}
.ols-modal-foot button.ols-btn-save {{
  background: var(--ols-primary);
  color: var(--ols-primary-fg);
  border-color: transparent;
  box-shadow: 0 4px 12px color-mix(in srgb, var(--ols-primary) 24%, transparent);
}}
.ols-modal-foot button.ols-btn-save:hover {{
  background: var(--ols-primary);
  filter: brightness(1.06);
}}
.ols-modal-foot .ols-modal-foot-left {{
  margin-inline-end: auto;
  display: inline-flex;
  align-items: center;
  gap: 8px;
}}
.ols-modal-foot .ols-modal-link {{
  display: inline-flex;
  align-items: center;
  gap: 5px;
  height: 30px;
  padding: 0 8px;
  font-size: 12px;
  font-weight: 500;
  color: var(--ols-muted-fg);
  background: transparent;
  border: 1px solid transparent;
  text-decoration: none !important;
  border-radius: calc(var(--ols-radius) - 2px);
}}
.ols-modal-foot .ols-modal-link:hover {{
  color: var(--ols-primary);
  background: var(--ols-accent);
  border-color: var(--ols-border);
}}
.ols-modal-close {{
  margin-inline-start: auto;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 28px;
  height: 28px;
  padding: 0;
  border: 1px solid transparent;
  background: transparent;
  color: var(--ols-muted-fg);
  border-radius: calc(var(--ols-radius) - 2px);
}}
.ols-modal-close:hover {{
  color: var(--fg);
  background: var(--ols-accent);
  border-color: var(--ols-border);
}}
.ols-modal-close svg {{
  width: 15px;
  height: 15px;
}}
.ols-edit-form table.layout {{
  width: 100%;
  margin: 0;
  padding: 0;
  background: transparent;
  border: none;
  box-shadow: none;
  border-radius: 0;
}}
.ols-edit-form table.layout tr:not(:last-child) > th,
.ols-edit-form table.layout tr:not(:last-child) > td {{
  border-bottom: 1px solid color-mix(in srgb, var(--ols-border) 55%, transparent) !important;
}}
.ols-edit-form table.layout th {{
  color: var(--ols-muted-fg);
  font-size: 12px;
  font-weight: 600;
  text-align: left;
  white-space: nowrap;
  width: 1%;
  padding: 9px 14px 9px 2px;
  vertical-align: middle;
}}
.ols-edit-form table.layout td {{
  padding: 8px 4px 8px 0;
  vertical-align: middle;
}}
.ols-edit-form table.layout td.function {{
  width: 1%;
  white-space: nowrap;
  padding-right: 8px;
}}
.ols-edit-form table.layout td > input:not([type="checkbox"]):not([type="radio"]):not([type="submit"]),
.ols-edit-form table.layout td > select {{
  min-height: 30px;
  width: 100%;
  max-width: 100%;
  font-size: 12.5px;
}}
.ols-edit-form table.layout td > textarea {{
  width: 100%;
  min-height: 76px;
  font-size: 12.5px;
  resize: vertical;
}}
.ols-edit-form > p:has(input[type="submit"]) {{
  display: none !important;
}}
.ols-modal-status {{
  padding: 18px 4px;
  font-size: 13px;
  color: var(--ols-muted-fg);
  text-align: center;
}}
.ols-modal-foot .ols-modal-foot-left {{
  margin-inline-end: auto;
  display: inline-flex;
  align-items: center;
  gap: 8px;
}}
.ols-modal-foot .ols-modal-link {{
  display: inline-flex;
  align-items: center;
  gap: 5px;
  height: 30px;
  padding: 0 8px;
  font-size: 12px;
  font-weight: 500;
  color: var(--ols-muted-fg);
  background: transparent;
  border: 1px solid transparent;
  text-decoration: none !important;
  border-radius: calc(var(--ols-radius) - 2px);
}}
.ols-modal-foot .ols-modal-link:hover {{
  color: var(--ols-primary);
  background: var(--ols-accent);
  border-color: var(--ols-border);
}}
.ols-modal-close {{
  margin-inline-start: auto;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 28px;
  height: 28px;
  padding: 0;
  border: 1px solid transparent;
  background: transparent;
  color: var(--ols-muted-fg);
  border-radius: calc(var(--ols-radius) - 2px);
}}
.ols-modal-close:hover {{
  color: var(--fg);
  background: var(--ols-accent);
  border-color: var(--ols-border);
}}
.ols-modal-close svg {{
  width: 15px;
  height: 15px;
}}
.ols-edit-form table.layout {{
  width: 100%;
  margin: 0;
  padding: 0;
  background: transparent;
  border: none;
  box-shadow: none;
  border-radius: 0;
}}
.ols-edit-form table.layout tr:not(:last-child) > th,
.ols-edit-form table.layout tr:not(:last-child) > td {{
  border-bottom: 1px solid color-mix(in srgb, var(--ols-border) 55%, transparent) !important;
}}
.ols-edit-form table.layout th {{
  color: var(--ols-muted-fg);
  font-size: 12px;
  font-weight: 600;
  text-align: left;
  white-space: nowrap;
  width: 1%;
  padding: 9px 14px 9px 2px;
  vertical-align: middle;
}}
.ols-edit-form table.layout td {{
  padding: 8px 4px 8px 0;
  vertical-align: middle;
}}
.ols-edit-form table.layout td.function {{
  width: 1%;
  white-space: nowrap;
  padding-right: 8px;
}}
.ols-edit-form table.layout td > input:not([type="checkbox"]):not([type="radio"]):not([type="submit"]),
.ols-edit-form table.layout td > select {{
  min-height: 30px;
  width: 100%;
  max-width: 100%;
  font-size: 12.5px;
}}
.ols-edit-form table.layout td > textarea {{
  width: 100%;
  min-height: 76px;
  font-size: 12.5px;
  resize: vertical;
}}
.ols-edit-form > p:has(input[type="submit"]) {{
  display: none !important;
}}
.ols-modal-status {{
  padding: 18px 4px;
  font-size: 13px;
  color: var(--ols-muted-fg);
  text-align: center;
}}

/* Inline SQL preview & in-place editor bar on select= pages */
#content p:has(> code.sql) {{
  display: inline-flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px;
  margin: 0;
  line-height: 1;
}}
#content p:has(> code.sql) > code.sql {{
  display: inline-flex;
  align-items: center;
  height: 26px;
  padding: 0 9px;
  line-height: 1;
  cursor: text;
}}
#content p:has(> code.sql) > span.time {{
  display: inline-flex;
  align-items: center;
  height: 26px;
  line-height: 1;
}}
#content p:has(> code.sql) > a.hover {{
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 26px;
  height: 26px;
  padding: 0;
  line-height: 1;
  border-radius: calc(var(--ols-radius) - 2px);
  background: var(--ols-secondary);
  border: 1px solid var(--ols-border);
  color: var(--ols-primary);
  text-decoration: none !important;
  flex-shrink: 0;
}}
#content p:has(> code.sql) > a.hover svg {{
  width: 13px;
  height: 13px;
  flex-shrink: 0;
}}
#content p:has(> code.sql) > a.hover:hover {{
  background: var(--ols-accent);
  border-color: color-mix(in srgb, var(--ols-primary) 50%, var(--ols-border));
}}
.ols-inline-sql {{
  display: flex;
  flex-wrap: nowrap;
  align-items: center;
  gap: 8px;
  width: 100%;
  padding: 5px 7px 5px 11px;
  margin: 0;
  background: var(--ols-card);
  border: 1px solid var(--ols-border);
  border-radius: var(--ols-radius);
  backdrop-filter: blur(16px) saturate(135%);
  -webkit-backdrop-filter: blur(16px) saturate(135%);
  box-shadow: {shadow_panel};
  transition: border-color 120ms ease, box-shadow 120ms ease;
}}
.ols-inline-sql:focus-within {{
  border-color: color-mix(in srgb, var(--ols-primary) 70%, var(--ols-border));
  box-shadow: 0 0 0 2px color-mix(in srgb, var(--ols-primary) 18%, transparent), {shadow_panel};
}}
.ols-inline-sql > svg.ols-inline-sql-lead {{
  width: 14px;
  height: 14px;
  flex-shrink: 0;
  color: var(--ols-primary);
  opacity: 0.85;
}}
.ols-inline-sql textarea {{
  flex: 1 1 auto;
  min-width: 180px;
  height: 30px;
  min-height: 30px;
  max-height: 180px;
  resize: none;
  overflow-y: auto;
  border: none !important;
  background: transparent !important;
  box-shadow: none !important;
  font-size: 12.5px;
  line-height: 1.5;
  padding: 5px 2px;
  color: var(--fg);
}}
.ols-inline-sql .ols-inline-sql-actions {{
  display: inline-flex;
  align-items: center;
  gap: 6px;
  flex-shrink: 0;
  padding-inline-start: 8px;
  border-inline-start: 1px solid color-mix(in srgb, var(--ols-border) 70%, transparent);
}}
.ols-inline-sql button,
.ols-inline-sql a {{
  display: inline-flex;
  align-items: center;
  gap: 5px;
  height: 28px;
  padding: 0 10px;
  font-size: 12px;
  font-weight: 600;
  line-height: 1;
  border-radius: calc(var(--ols-radius) - 2px);
  box-sizing: border-box;
  margin: 0 !important;
  white-space: nowrap;
  text-decoration: none !important;
}}
.ols-inline-sql button svg,
.ols-inline-sql a svg {{
  width: 13px;
  height: 13px;
  flex-shrink: 0;
}}
.ols-inline-sql button[type="submit"] {{
  background: var(--ols-primary);
  color: var(--ols-primary-fg);
  border-color: transparent;
  padding: 0 11px;
}}
.ols-inline-sql button[type="submit"]:hover {{
  background: var(--ols-primary);
  filter: brightness(1.06);
}}
.ols-inline-sql a {{
  background: transparent;
  border: 1px solid transparent;
  color: var(--ols-muted-fg);
  font-weight: 500;
  padding: 0 9px;
}}
.ols-inline-sql a:hover {{
  color: var(--ols-primary);
  border-color: var(--ols-border);
  background: var(--ols-accent);
}}
table.ols-resizable thead tr:first-child > th,
table.ols-resizable thead tr:first-child > td {{
  position: relative;
}}
.ols-col-resizer {{
  position: absolute;
  top: 0;
  inset-inline-end: -3px;
  width: 8px;
  height: 100%;
  cursor: col-resize;
  z-index: 10;
  touch-action: none;
  background: transparent;
}}
.ols-col-resizer::after {{
  content: "";
  position: absolute;
  top: 6px;
  bottom: 6px;
  left: 3px;
  width: 2px;
  border-radius: 1px;
  background: transparent;
  transition: background-color 120ms ease;
}}
th:hover > .ols-col-resizer::after,
td:hover > .ols-col-resizer::after,
.ols-col-resizer:hover::after,
.ols-col-resizer.is-dragging::after {{
  background: color-mix(in srgb, var(--ols-primary) 75%, transparent);
}}
body.ols-resizing,
body.ols-resizing * {{
  cursor: col-resize !important;
  user-select: none !important;
}}
.scrollable thead {{
  position: sticky;
  top: 0;
  z-index: 7;
}}

/* Data tables — no overflow:hidden so sticky thead pins cleanly with zero gap/clipping */
table {{
  margin: 12px 0 0;
  border-collapse: separate;
  border-spacing: 0;
  color: var(--ols-card-fg);
  background: var(--ols-card);
  border: 1px solid var(--ols-border);
  border-radius: var(--ols-radius);
  box-shadow: {shadow_panel};
}}
table, td, th, .column {{
  border-color: var(--ols-border);
}}

table.layout {{
  padding: 12px 16px;
}}
table.layout th, table.layout td {{
  border: none !important;
  background: transparent !important;
  padding: 6px 10px;
}}
#content #form table.layout {{
  width: 100%;
  max-width: 960px;
  margin: 0;
  padding: 6px 14px;
}}
#content #form table.layout tr:not(:last-child) > th,
#content #form table.layout tr:not(:last-child) > td {{
  border-bottom: 1px solid color-mix(in srgb, var(--ols-border) 55%, transparent) !important;
}}
#content #form table.layout th {{
  color: var(--ols-muted-fg);
  font-size: 12px;
  font-weight: 600;
  text-align: left;
  white-space: nowrap;
  width: 1%;
  padding: 10px 16px 10px 4px;
  vertical-align: middle;
}}
#content #form table.layout td {{
  padding: 9px 10px 9px 0;
  vertical-align: middle;
}}
#content #form table.layout td.function {{
  width: 1%;
  white-space: nowrap;
  padding-right: 10px;
}}
#content #form table.layout td.function select {{
  height: 30px;
  min-width: 108px;
  font-size: 12px;
}}
#content #form table.layout td > input:not([type="checkbox"]):not([type="radio"]):not([type="submit"]),
#content #form table.layout td > select {{
  min-height: 30px;
  font-size: 12.5px;
}}
#content #form table.layout td > textarea {{
  width: 100%;
  min-height: 68px;
  font-size: 12.5px;
}}
#content #form > p:has(input[type="submit"]) {{
  display: inline-flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px;
  margin: 12px 0 0;
  padding: 8px 12px;
  background: var(--ols-card);
  border: 1px solid var(--ols-border);
  border-radius: var(--ols-radius);
  backdrop-filter: blur(16px) saturate(135%);
  -webkit-backdrop-filter: blur(16px) saturate(135%);
  box-shadow: {shadow_panel};
}}
#content #form > p:has(input[type="submit"]) > input[type="submit"] {{
  height: 30px;
  padding: 0 14px;
  font-size: 12.5px;
  margin: 0 !important;
}}
#content #form > p:has(input[type="submit"]) > input[type="submit"]:first-of-type {{
  background: var(--ols-primary);
  color: var(--ols-primary-fg);
  border-color: transparent;
  font-weight: 600;
  box-shadow: 0 4px 12px color-mix(in srgb, var(--ols-primary) 24%, transparent);
}}
#content #form > p:has(input[type="submit"]) > input[type="submit"]:first-of-type:hover {{
  filter: brightness(1.06);
}}
#content #form > p:has(input[type="submit"]) > input[type="submit"][name="delete"]:hover {{
  border-color: color-mix(in srgb, var(--ols-destructive) 65%, transparent);
  color: var(--ols-destructive);
}}

/* Full Query tab (?sql=) glass editor card */
#content #form:not(.ols-inline-sql):has(textarea[name="query"]) {{
  display: flex;
  flex-direction: column;
  gap: 10px;
  padding: 14px;
  background: var(--ols-card);
  border: 1px solid var(--ols-border);
  border-radius: var(--ols-radius);
  backdrop-filter: blur(16px) saturate(135%);
  -webkit-backdrop-filter: blur(16px) saturate(135%);
  box-shadow: {shadow_panel};
}}
#content #form:not(.ols-inline-sql):has(textarea[name="query"]) textarea[name="query"] {{
  width: 100%;
  min-height: 180px;
  padding: 12px 14px;
  font-size: 13px;
  line-height: 1.5;
  resize: vertical;
}}
#content #form:not(.ols-inline-sql):has(textarea[name="query"]) > p:has(input[type="submit"]) {{
  margin: 0;
  padding: 0;
  background: transparent;
  border: none;
  box-shadow: none;
  backdrop-filter: none;
  -webkit-backdrop-filter: none;
}}
#content #history {{
  display: flex;
  flex-direction: column;
  gap: 6px;
  margin-top: 8px;
}}
#content #history > div {{
  padding: 6px 10px;
  border-radius: calc(var(--ols-radius) - 2px);
  background: color-mix(in srgb, var(--ols-muted) 65%, transparent);
  border: 1px solid var(--ols-border);
}}

thead {{
  position: sticky;
  top: 48px;
  z-index: 7;
}}
thead th,
thead td,
thead td.hover,
thead tr:hover td.hover {{
  background: {thead_bg} !important;
  background-clip: padding-box;
  color: var(--ols-muted-fg);
  font-size: 11px;
  font-weight: 600;
  text-transform: uppercase;
  letter-spacing: 0.04em;
  border: none !important;
  border-bottom: 1px solid var(--ols-border) !important;
  padding: 9px 12px;
  text-align: start;
  box-shadow: none;
}}
thead tr:last-child > th,
thead tr:last-child > td,
thead tr:last-child > td.hover {{
  box-shadow: {thead_shadow};
}}

/* Fast per-column table search (OLS theme only) */
.ols-table-toolbar {{
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px;
  margin: 10px 0 10px;
  padding: 6px 10px;
  border-radius: var(--ols-radius);
  background: var(--ols-card);
  border: 1px solid var(--ols-border);
  flex-shrink: 0;
}}
.ols-table-toolbar + .scrollable,
.ols-table-toolbar + table,
.ols-toolbar-row + .scrollable,
.ols-toolbar-row + table {{
  margin-top: 0;
}}
.ols-table-toolbar input[type="search"] {{
  flex: 1 1 200px;
  max-width: 300px;
  height: 28px;
  padding: 3px 10px;
  font-size: 12px;
  border-radius: calc(var(--ols-radius) - 2px);
}}
.ols-table-toolbar .ols-search-meta {{
  font-size: 11.5px;
  font-weight: 500;
  color: var(--ols-muted-fg);
  font-variant-numeric: tabular-nums;
  white-space: nowrap;
}}
.ols-table-toolbar .ols-search-meta.is-filtered {{
  color: var(--ols-primary);
  font-weight: 600;
}}
.ols-table-toolbar .ols-search-btn {{
  height: 28px;
  padding: 0 10px;
  font-size: 11.5px;
  font-weight: 550;
  border-radius: calc(var(--ols-radius) - 2px);
  background: var(--ols-secondary);
  color: var(--ols-secondary-fg);
  border: 1px solid var(--ols-border);
  cursor: pointer;
}}
.ols-table-toolbar .ols-search-btn:hover {{
  border-color: color-mix(in srgb, var(--ols-primary) 50%, var(--ols-border));
  background: var(--ols-accent);
}}
.ols-table-toolbar .ols-search-btn[aria-pressed="true"] {{
  border-color: color-mix(in srgb, var(--ols-primary) 45%, var(--ols-border));
  color: var(--ols-primary);
}}
thead tr.ols-col-filter th,
thead tr.ols-col-filter td {{
  padding: 3px 6px !important;
  text-transform: none !important;
  letter-spacing: 0 !important;
  font-weight: 400 !important;
  background: {thead_bg} !important;
}}
thead tr.ols-col-filter.is-hidden {{
  display: none;
}}
thead tr.ols-col-filter input[type="search"] {{
  width: 100%;
  min-width: 0;
  height: 22px;
  padding: 1px 6px;
  font-size: 11.5px;
  font-weight: 400;
  text-transform: none;
  border-radius: 4px;
  background: var(--ols-input);
  color: var(--fg);
  border: 1px solid var(--ols-border);
}}
thead tr.ols-col-filter input[type="search"].is-active {{
  border-color: var(--ols-primary);
  box-shadow: 0 0 0 1px color-mix(in srgb, var(--ols-primary) 35%, transparent);
}}
tbody tr.ols-row-hidden {{
  display: none !important;
}}
thead tr:first-child > :first-child {{
  border-top-left-radius: calc(var(--ols-radius) - 1px);
}}
thead tr:first-child > :last-child {{
  border-top-right-radius: calc(var(--ols-radius) - 1px);
}}
tbody tr:last-child > :first-child {{
  border-bottom-left-radius: calc(var(--ols-radius) - 1px);
}}
tbody tr:last-child > :last-child {{
  border-bottom-right-radius: calc(var(--ols-radius) - 1px);
}}
.scrollable table thead tr:first-child > :first-child,
.scrollable table thead tr:first-child > :last-child,
.scrollable table tbody tr:last-child > :first-child,
.scrollable table tbody tr:last-child > :last-child {{
  border-radius: 0;
}}
thead th a, thead td a {{
  color: var(--fg) !important;
  font-weight: 600;
  text-decoration: none;
}}
thead th a:hover, thead td a:hover {{
  color: var(--ols-primary) !important;
}}

td, tbody th {{
  padding: 5px 10px;
  border-width: 0 0 1px 0;
  border-style: solid;
  border-color: color-mix(in srgb, var(--ols-border) 62%, transparent);
  background: transparent;
  color: var(--ols-card-fg);
}}
table > :first-child > :first-child > td,
table > :first-child > :first-child > th {{
  border-top-width: 0;
}}
td:first-child, th:first-child {{
  border-inline-start-width: 0;
}}

tbody th, th.sticky {{
  background: {sticky_cell_bg};
  color: var(--fg);
  font-weight: 500;
}}

.odds tbody tr,
.odds tbody tr td,
.odds tbody tr th {{
  background: transparent;
}}
.odds tbody tr:nth-child(2n),
.odds tbody tr:nth-child(2n) td,
.odds tbody tr:nth-child(2n) th,
tbody tr.odd td {{
  background: {table_stripe};
}}
tbody tr:last-child td,
tbody tr:last-child th {{
  border-bottom-width: 0;
}}

tbody tr:hover td,
tbody tr:hover th,
#edit-fields tbody tr:hover td,
#edit-fields tbody tr:hover th {{
  background: {row_hover} !important;
}}

.js .checkable .checked td,
.js .checkable .checked th,
.js .checkable .checked:hover td,
.js .checkable .checked:hover th,
tr.checked td {{
  background: {row_checked} !important;
  color: var(--fg) !important;
}}
.js .checkable .checked a {{
  color: var(--ols-primary) !important;
}}

tbody td.check {{
  white-space: nowrap;
  vertical-align: middle;
}}
tbody td.check input[type="checkbox"] {{
  vertical-align: middle;
  margin: 0;
}}
tbody td a.edit,
tbody a.edit[data-ols-icon="1"] {{
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 22px;
  height: 22px;
  padding: 0;
  margin-inline-end: 6px;
  border-radius: 4px;
  color: var(--ols-muted-fg);
  vertical-align: middle;
  text-decoration: none !important;
  transition: color 120ms ease, background-color 120ms ease;
}}
tbody td a.edit:hover,
tbody a.edit[data-ols-icon="1"]:hover {{
  color: var(--ols-primary);
  background: color-mix(in srgb, var(--ols-primary) 14%, transparent) !important;
}}
tbody td a.edit svg,
tbody a.edit[data-ols-icon="1"] svg {{
  width: 13px;
  height: 13px;
  flex-shrink: 0;
}}

tbody td.hover,
tbody tr:hover td.hover,
.js .checkable tbody tr.checked td.hover {{
  background: transparent !important;
  border-bottom-width: 0;
}}
/* Keep pinned left pen-icon + checkbox column opaque on horizontal scroll so cell text never bleeds behind it */
tbody td.check.sticky,
tbody td.hover.check.sticky {{
  background: {sticky_cell_bg} !important;
  z-index: 4;
}}
.odds tbody tr:nth-child(2n) td.check.sticky,
.odds tbody tr:nth-child(2n) td.hover.check.sticky,
tbody tr.odd td.check.sticky,
tbody tr.odd td.hover.check.sticky {{
  background: color-mix(in srgb, var(--bg) 92%, var(--fg)) !important;
}}
tbody tr:hover td.check.sticky,
tbody tr:hover td.hover.check.sticky {{
  background: color-mix(in srgb, var(--bg) 88%, var(--fg)) !important;
}}
.js .checkable tbody tr.checked td.check.sticky,
.js .checkable tbody tr.checked td.hover.check.sticky,
tr.checked td.check.sticky,
tr.checked td.hover.check.sticky {{
  background: color-mix(in srgb, var(--ols-primary) 20%, var(--bg)) !important;
}}

/* Sticky glass action footer (Selected / Move to another database) */
.footer {{
  position: sticky;
  bottom: 10px;
  z-index: 8;
  margin: 16px 0 0;
  margin-inline-end: 0;
  padding: 0;
  box-shadow: none;
  background: transparent;
}}
.footer > div {{
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px 12px;
  max-width: 100%;
  padding: 7px 12px;
  background: {dock_bg};
  backdrop-filter: blur(22px) saturate(145%);
  -webkit-backdrop-filter: blur(22px) saturate(145%);
  border: 1px solid var(--ols-border);
  border-radius: var(--ols-radius);
  box-shadow: {shadow_panel};
}}
.footer fieldset {{
  display: inline-flex;
  flex-direction: row;
  flex-wrap: nowrap;
  flex-shrink: 0;
  align-items: center;
  gap: 7px;
  margin: 0;
  padding: 0;
  border: none;
  border-radius: 0;
  background: transparent;
  box-shadow: none;
  backdrop-filter: none;
  -webkit-backdrop-filter: none;
  vertical-align: middle;
}}
.footer fieldset + fieldset {{
  padding-inline-start: 12px;
  border-inline-start: 1px solid color-mix(in srgb, var(--ols-border) 70%, transparent);
}}
@media (max-width: 1120px) {{
  .footer fieldset + fieldset {{
    padding-inline-start: 0;
    border-inline-start: none;
  }}
}}
#content .footer legend,
.footer legend {{
  /* float:inline-start disables Chromium's rendered-legend block layout in both LTR and RTL. */
  float: inline-start !important;
  display: inline-flex;
  align-items: center;
  gap: 5px;
  height: 28px;
  line-height: 1;
  padding: 0;
  margin: 0 !important;
  background: transparent;
  font-size: 11.5px;
  font-weight: 600;
  color: var(--ols-muted-fg);
  white-space: nowrap;
  flex-shrink: 0;
}}
#content .footer legend a,
.footer legend a {{
  display: inline-flex;
  align-items: center;
  gap: 4px;
  height: 28px;
  line-height: 1;
  text-decoration: none !important;
  color: var(--fg);
}}
#content .footer legend a:hover,
.footer legend a:hover {{
  color: var(--ols-primary);
}}
#content .footer fieldset > div,
.footer fieldset > div {{
  display: inline-flex;
  flex-wrap: nowrap;
  align-items: center;
  gap: 6px;
  min-height: 28px;
  margin: 0;
}}
.footer label {{
  display: inline-flex;
  align-items: center;
  gap: 6px;
  height: 28px;
  line-height: 1;
  margin: 0;
  font-size: 12px;
  color: var(--fg);
  white-space: nowrap;
  cursor: pointer;
}}
.footer input[type="checkbox"] {{
  margin: 0;
  width: 14px;
  height: 14px;
  flex-shrink: 0;
}}
.footer a {{
  display: inline-flex;
  align-items: center;
  height: 28px;
  line-height: 1;
}}
.footer input[type="submit"],
.footer button,
.footer select {{
  height: 28px;
  padding: 0 10px;
  font-size: 12px;
  line-height: 1;
  margin: 0;
  box-sizing: border-box;
  vertical-align: middle;
}}
.footer input[type="submit"].default {{
  box-shadow: 0 2px 8px color-mix(in srgb, var(--ols-primary) 20%, transparent);
}}
.footer .ols-btn-wrap {{
  position: relative;
  display: inline-flex;
  align-items: center;
  height: 28px;
  margin: 0;
  flex-shrink: 0;
}}
.footer .ols-btn-wrap > svg {{
  position: absolute;
  inset-inline-start: 9px;
  top: 50%;
  transform: translateY(-50%);
  width: 13px;
  height: 13px;
  z-index: 2;
  pointer-events: none;
  color: var(--ols-secondary-fg);
  opacity: 0.88;
  transition: color 120ms ease, opacity 120ms ease;
}}
.footer .ols-btn-wrap:active > svg {{
  transform: translateY(calc(-50% + 1px));
}}
.footer .ols-btn-wrap > input[type="submit"] {{
  padding-inline-start: 26px !important;
  padding-inline-end: 10px !important;
}}
.footer .ols-btn-wrap:has(input.default) > svg {{
  color: var(--ols-primary-fg) !important;
  opacity: 1;
}}
.footer .ols-btn-wrap:has(input:disabled) > svg {{
  opacity: 0.4;
}}
.footer .ols-btn-wrap.ols-btn-primary:not(:has(input.default)) > svg {{
  color: var(--ols-primary);
}}
.footer .ols-btn-wrap.ols-btn-primary:hover:not(:has(input:disabled)):not(:has(input.default)) > svg {{
  color: var(--ols-primary);
  opacity: 1;
}}
.footer .ols-btn-wrap.ols-btn-danger:not(:has(input.default)):hover:not(:has(input:disabled)) > svg {{
  color: var(--ols-destructive);
  opacity: 1;
}}
.footer .ols-btn-wrap.ols-btn-danger > input[type="submit"]:not(.default):hover:not(:disabled) {{
  border-color: color-mix(in srgb, var(--ols-destructive) 65%, transparent);
  color: var(--ols-destructive);
}}

/* Consistent inline spacing when Adminer renders adjacent buttons/inputs outside flex rows */
input[type="submit"] + input[type="submit"],
input[type="submit"] + button,
button + input[type="submit"],
button + button,
select + input[type="submit"],
input + input[type="submit"],
input[type="submit"] + select,
input[type="submit"] + label,
label + input[type="submit"] {{
  margin-inline-start: 6px;
}}
.footer fieldset > div > *,
#content fieldset > div > *,
#content p.links > *,
#menu p.links > * {{
  margin-inline-start: 0;
}}

/* Value type colors with readable contrast */
.char {{ color: {val_char}; }}
.date {{ color: {val_date}; }}
.enum {{ color: {val_enum}; }}
.binary {{ color: {val_bin}; }}
.time {{ color: var(--ols-muted-fg); }}
mark {{ background: {mark_bg}; color: var(--fg); padding: 0 3px; border-radius: 3px; }}
:target {{ background: var(--ols-accent); color: var(--fg); }}

/* Unified sleek select= query bar (Select / Search / Sort / Limit / Text length / Action) */
.ols-select-bar {{
  display: flex;
  flex-wrap: wrap;
  align-items: flex-end;
  gap: 10px 12px;
  width: 100%;
  margin: 0 0 10px;
  padding: 10px 14px;
  background: var(--ols-card);
  border: 1px solid var(--ols-border);
  border-radius: var(--ols-radius);
  backdrop-filter: blur(16px) saturate(135%);
  -webkit-backdrop-filter: blur(16px) saturate(135%);
  box-shadow: {shadow_panel};
  flex-shrink: 0;
}}
.ols-select-bar > fieldset {{
  display: flex;
  flex-direction: column;
  flex: 0 1 auto;
  min-width: 0;
  gap: 0;
  margin: 0 !important;
  padding-inline: 0 12px !important;
  border: none !important;
  border-inline-end: 1px solid color-mix(in srgb, var(--ols-border) 70%, transparent) !important;
  border-radius: 0 !important;
  background: transparent !important;
  box-shadow: none !important;
  backdrop-filter: none !important;
  -webkit-backdrop-filter: none !important;
  vertical-align: bottom;
}}
.ols-select-bar > fieldset:has(input[name="limit"]),
.ols-select-bar > fieldset:has(input[name="text_length"]),
.ols-select-bar > fieldset:has(input[type="submit"]) {{
  flex: 0 0 auto;
}}
.ols-select-bar > fieldset:has(input[name^="where["]),
.ols-select-bar > fieldset:has(input[type="search"]) {{
  flex: 1 1 240px;
  min-width: 0;
}}
.ols-select-bar > fieldset:last-of-type {{
  border-inline-end: none !important;
  padding-inline-end: 0 !important;
}}
.ols-select-bar > fieldset > legend {{
  float: none !important;
  display: block;
  padding: 0 !important;
  margin: 0 0 6px 0 !important;
  background: transparent !important;
  font-size: 10px !important;
  font-weight: 600 !important;
  text-transform: uppercase;
  letter-spacing: 0.05em;
  color: var(--ols-muted-fg) !important;
  line-height: 1.25;
  white-space: nowrap;
}}
.ols-select-bar > fieldset > div,
.ols-select-bar > fieldset > div > div,
.ols-select-bar > fieldset > div > p {{
  display: flex;
  flex-wrap: nowrap;
  align-items: center;
  gap: 6px;
  min-width: 0;
  margin: 0 !important;
  padding: 0 !important;
  min-height: 30px;
}}
.ols-select-bar select {{
  min-width: 0;
  max-width: 148px;
  text-overflow: ellipsis;
}}
.ols-select-bar select[name*="[op]"] {{
  max-width: 96px;
  flex-shrink: 0;
}}
.ols-select-bar input[name*="[val]"] {{
  flex: 1 1 90px;
  min-width: 68px;
  width: 100%;
}}
.ols-select-bar select,
.ols-select-bar input[type="text"],
.ols-select-bar input[type="search"],
.ols-select-bar input[type="number"],
.ols-select-bar input[type="submit"],
.ols-select-bar button {{
  height: 30px;
  font-size: 12px;
  margin: 0 !important;
  box-sizing: border-box;
}}
@media (min-width: 1080px) {{
  .ols-select-bar {{
    flex-wrap: nowrap;
  }}
}}
@media (max-width: 1079px) {{
  .ols-select-bar > fieldset {{
    border-inline-end: none !important;
    padding-inline-end: 0 !important;
  }}
}}
.ols-select-bar label {{
  display: inline-flex;
  align-items: center;
  gap: 5px;
  font-size: 12px;
  color: var(--ols-muted-fg);
  white-space: nowrap;
}}
.ols-select-bar input[type="submit"] {{
  background: var(--ols-primary) !important;
  color: var(--ols-primary-fg) !important;
  border-color: transparent !important;
  font-weight: 600;
  padding: 0 14px;
  box-shadow: 0 4px 12px color-mix(in srgb, var(--ols-primary) 24%, transparent);
}}
.ols-select-bar input[type="submit"]:hover {{
  filter: brightness(1.06);
}}

/* Prevent truncation in Limit (50/100/10000) and Text length (100) numeric inputs */
input.size,
input[name="limit"],
input[name="text_length"] {{
  width: 72px !important;
  min-width: 72px !important;
  padding: 4px 8px !important;
  text-align: center;
  font-variant-numeric: tabular-nums;
}}

/* Inputs, selects, textareas */
input, select, textarea {{
  color: var(--fg);
  background: var(--ols-input);
  border: 1px solid var(--ols-border);
  border-radius: calc(var(--ols-radius) - 2px);
  padding: 5px 9px;
  font-family: inherit;
  font-size: 12.5px;
  outline: none;
  transition: border-color 120ms ease, box-shadow 120ms ease, background-color 120ms ease;
}}
select:not([multiple]):not([size]),
select[size="1"] {{
  appearance: none;
  -webkit-appearance: none;
  padding-right: 28px !important;
  background-image: url("data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' width='12' height='12' viewBox='0 0 24 24' fill='none' stroke='{chevron_hex}' stroke-width='2.4' stroke-linecap='round' stroke-linejoin='round'%3E%3Cpolyline points='6 9 12 15 18 9'/%3E%3C/svg%3E") !important;
  background-repeat: no-repeat !important;
  background-position: right 9px center !important;
  background-size: 12px 12px !important;
  cursor: pointer;
}}
input[type="checkbox"], input[type="radio"] {{
  accent-color: var(--ols-primary);
  cursor: pointer;
}}
input:focus, select:focus, textarea:focus {{
  border-color: var(--ols-primary);
  box-shadow: 0 0 0 2px var(--ols-ring);
}}

textarea, code, pre, .jush {{
  font-family: "JetBrains Mono", "Cascadia Code", "Fira Code", Consolas, monospace;
}}
pre, code {{
  background: var(--ols-muted);
  border: 1px solid var(--ols-border);
  border-radius: calc(var(--ols-radius) - 2px);
  padding: 2px 6px;
  color: var(--fg);
}}
pre {{
  padding: 10px 12px;
  overflow: auto;
}}
pre.jush {{
  background: var(--ols-card);
}}
.jush {{{jush_block}}}

/* Buttons — calm secondary glass by default, primary only on explicit primary actions */
input[type="submit"], button {{
  cursor: pointer;
  padding: 6px 12px;
  border-radius: calc(var(--ols-radius) - 2px);
  border: 1px solid var(--ols-border);
  background: var(--ols-secondary);
  color: var(--ols-secondary-fg);
  font-weight: 550;
  font-size: 12.5px;
  transition: transform 90ms ease, border-color 120ms ease, background-color 120ms ease;
}}
input[type="submit"]:hover, button:hover {{
  border-color: color-mix(in srgb, var(--ols-primary) 50%, var(--ols-border));
  background: var(--ols-accent);
}}
input[type="submit"]:active:not(:disabled), button:active:not(:disabled) {{
  transform: translateY(1px);
}}
input[type="submit"]:disabled, button:disabled {{
  opacity: 0.45;
  cursor: not-allowed;
}}
input[type="submit"]:disabled:hover, button:disabled:hover {{
  border-color: var(--ols-border);
  background: var(--ols-secondary);
}}

input[type="submit"].default,
#form table.layout input[type="submit"],
.sql-footer input[type="submit"],
input[type="submit"][name="search"] {{
  background: var(--ols-primary);
  color: var(--ols-primary-fg);
  border-color: transparent;
  font-weight: 600;
  box-shadow: 0 4px 14px color-mix(in srgb, var(--ols-primary) 24%, transparent);
}}
input[type="submit"].default:hover,
#form table.layout input[type="submit"]:hover,
.sql-footer input[type="submit"]:hover,
input[type="submit"][name="search"]:hover {{
  background: var(--ols-primary);
  filter: brightness(1.06);
}}

input[type="submit"][name="drop"]:hover,
input[type="submit"][name="truncate"]:hover {{
  border-color: color-mix(in srgb, var(--ols-destructive) 65%, transparent);
  color: var(--ols-destructive);
}}

/* Status messages */
.message {{
  padding: 10px 14px;
  border-radius: var(--ols-radius);
  background: color-mix(in srgb, var(--ols-success) 13%, var(--ols-card));
  border: 1px solid color-mix(in srgb, var(--ols-success) 40%, transparent);
  color: var(--fg);
  backdrop-filter: blur(12px);
}}
.error {{
  padding: 10px 14px;
  border-radius: var(--ols-radius);
  background: color-mix(in srgb, var(--ols-destructive) 13%, var(--ols-card));
  border: 1px solid color-mix(in srgb, var(--ols-destructive) 42%, transparent);
  color: var(--fg);
  backdrop-filter: blur(12px);
}}
.error b, .error pre code, .message table {{
  background: transparent;
  color: var(--fg);
}}

#help {{
  background: var(--ols-popover);
  border: 1px solid var(--ols-border);
  border-radius: calc(var(--ols-radius) - 2px);
  color: var(--fg);
  box-shadow: {shadow_panel};
}}
.column {{
  background: var(--ols-popover);
  color: var(--fg);
  border-color: var(--ols-border);
}}

#foot {{
  color: var(--ols-muted-fg);
  font-size: 12px;
}}

/* Centered modern Login card (OLS theme only) */
#content:has(.ols-login-card) {{
  min-height: 100vh;
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  padding: 58px 20px 28px;
}}
.ols-login-card {{
  width: 100%;
  max-width: 440px;
  padding: 26px 26px 22px;
  background: var(--ols-card);
  border: 1px solid var(--ols-border);
  border-radius: calc(var(--ols-radius) + 6px);
  backdrop-filter: blur(22px) saturate(145%);
  -webkit-backdrop-filter: blur(22px) saturate(145%);
  box-shadow: 0 24px 60px rgba(0, 0, 0, 0.34);
}}
.ols-login-head {{
  display: flex;
  align-items: center;
  gap: 12px;
  margin-bottom: 18px;
}}
.ols-login-icon {{
  width: 38px;
  height: 38px;
  border-radius: var(--ols-radius);
  display: inline-flex;
  align-items: center;
  justify-content: center;
  flex-shrink: 0;
  color: var(--ols-primary);
  background: color-mix(in srgb, var(--ols-primary) 14%, transparent);
  border: 1px solid color-mix(in srgb, var(--ols-primary) 32%, transparent);
}}
.ols-login-icon svg {{
  width: 19px;
  height: 19px;
}}
#content .ols-login-card h2 {{
  margin: 0 !important;
  padding: 0 !important;
  border: none !important;
  background: transparent !important;
  box-shadow: none !important;
  backdrop-filter: none !important;
  -webkit-backdrop-filter: none !important;
  font-size: 18px;
  line-height: 1.2;
}}
.ols-login-sub {{
  margin: 3px 0 0;
  font-size: 12px;
  color: var(--ols-muted-fg);
}}
.ols-login-card .error,
.ols-login-card .message {{
  margin: 0 0 14px;
  font-size: 12.5px;
}}
.ols-login-card form {{
  display: flex;
  flex-direction: column;
  gap: 12px;
  margin: 0;
}}
.ols-login-card table.layout {{
  width: 100%;
  margin: 0 !important;
  padding: 0 !important;
  background: transparent !important;
  border: none !important;
  box-shadow: none !important;
  border-radius: 0 !important;
}}
.ols-login-card table.layout tbody {{
  display: flex;
  flex-direction: column;
  gap: 11px;
}}
.ols-login-card table.layout tr {{
  display: flex;
  flex-direction: column;
  gap: 5px;
}}
.ols-login-card table.layout th,
.ols-login-card table.layout td {{
  display: block;
  width: 100% !important;
  padding: 0 !important;
  text-align: start !important;
  border: none !important;
  background: transparent !important;
}}
.ols-login-card table.layout th {{
  font-size: 12px;
  font-weight: 600;
  color: var(--ols-muted-fg);
}}
.ols-login-card table.layout input:not([type="checkbox"]):not([type="radio"]):not([type="submit"]),
.ols-login-card table.layout select {{
  width: 100%;
  height: 36px;
  font-size: 13px;
  box-sizing: border-box;
}}
.ols-server-port-row {{
  display: grid;
  grid-template-columns: minmax(0, 1fr) 96px;
  gap: 8px;
  width: 100%;
}}
.ols-server-port-row input.ols-port-input {{
  text-align: center;
  font-variant-numeric: tabular-nums;
}}
.ols-login-card form > p {{
  display: flex;
  flex-direction: column;
  align-items: stretch;
  gap: 10px;
  margin: 6px 0 0 !important;
  padding: 0 !important;
  background: transparent !important;
  border: none !important;
  box-shadow: none !important;
  backdrop-filter: none !important;
  -webkit-backdrop-filter: none !important;
}}
.ols-login-card form > p input[type="submit"] {{
  width: 100%;
  height: 38px;
  font-size: 13.5px;
  font-weight: 650;
  margin: 0 !important;
  background: var(--ols-primary) !important;
  color: var(--ols-primary-fg) !important;
  border-color: transparent !important;
  box-shadow: 0 6px 18px color-mix(in srgb, var(--ols-primary) 28%, transparent);
}}
.ols-login-card form > p input[type="submit"]:hover {{
  filter: brightness(1.06);
}}
.ols-login-card form > p label {{
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: 6px;
  margin: 0 !important;
  font-size: 12px;
  color: var(--ols-muted-fg);
  cursor: pointer;
}}

/* Small screens */
@media (min-width: 801px) {{
  /* Fit table pages tightly to the viewport so rows scroll inside .scrollable with zero page scroll. */
  body:has(#content .scrollable) {{
    overflow: hidden;
  }}
  #content:has(.scrollable) {{
    height: 100vh;
    max-height: 100vh;
    padding: 56px 18px 10px;
    display: flex;
    flex-direction: column;
    gap: 10px;
    overflow-y: auto;
  }}
  #content:has(.scrollable) > h2,
  #content:has(.scrollable) > .ols-page-header,
  #content:has(.scrollable) > p.links {{
    margin: 0 !important;
  }}
  #content:has(.scrollable) > * {{
    flex-shrink: 0;
  }}
  #content:has(.scrollable) > p.links,
  #content:has(.scrollable) form > fieldset {{
    align-self: flex-start;
  }}
  #content:has(.scrollable) > div:has(.scrollable),
  #content:has(.scrollable) > form:has(.scrollable) {{
    flex: 1 1 0;
    min-height: 0;
    display: flex;
    flex-direction: column;
    gap: 10px;
  }}
  #content:has(.scrollable) > div:has(.scrollable) > form:has(.scrollable) {{
    flex: 1 1 0;
    min-height: 0;
    display: flex;
    flex-direction: column;
    gap: 10px;
  }}
  #content:has(.scrollable) .scrollable {{
    flex: 1 1 0;
    min-height: 140px;
    max-height: none;
    margin: 0;
    overflow: auto;
  }}
  #content:has(.scrollable) .ols-table-toolbar,
  #content:has(.scrollable) .ols-toolbar-row,
  #content:has(.scrollable) .ols-select-bar,
  #content:has(.scrollable) .ols-db-create-bar,
  #content:has(.scrollable) form > .footer {{
    margin: 0 !important;
  }}
  #content:has(.scrollable) form > .footer {{
    flex-shrink: 0;
    position: static;
  }}
}}

@media (max-width: 800px) {{
  #menu {{
    position: static;
    width: 100%;
    height: auto;
    max-height: none;
    overflow: visible;
    border-inline-end: none;
    border-bottom: 1px solid var(--ols-sidebar-border);
    box-shadow: 0 4px 20px rgba(0, 0, 0, {glow_b});
  }}
  #tables, #logins {{
    max-height: 45vh;
  }}
  #breadcrumb {{
    position: static;
    inset-inline-start: 0;
    padding: 0 16px;
  }}
  .logout {{
    position: static;
    padding: 8px 16px;
    justify-content: flex-end;
    border-bottom: 1px solid var(--ols-sidebar-border);
  }}
  #content {{
    margin-inline-start: 0 !important;
    padding: 16px 16px 40px;
  }}
  thead {{
    top: 0;
  }}
}}
"#,
        bg = t.background,
        fg = t.foreground,
        card = t.card,
        card_fg = t.card_foreground,
        popover = t.popover,
        primary = t.primary,
        primary_fg = t.primary_foreground,
        secondary = t.secondary,
        secondary_fg = t.secondary_foreground,
        muted = t.muted,
        muted_fg = t.muted_foreground,
        accent = t.accent,
        border = t.border,
        input = t.input,
        ring = t.ring,
        sidebar = t.sidebar,
        sidebar_border = t.sidebar_border,
        destructive = t.destructive,
        success = t.success,
        warning = t.warning,
        radius = t.radius,
    )
}

/// Fast, zero-dependency, XSS-safe per-column table search script loaded only when the OLS theme
/// is active. Pre-indexes lowercase row text lazily, only checks active columns, batches visibility
/// changes inside `requestAnimationFrame` with diff-only DOM writes, and adapts debounce by row count.
pub const OLS_TABLE_SEARCH_JS: &str = r#"(function () {
  'use strict';
  if (window.__olsTableSearchReady) return;
  window.__olsTableSearchReady = true;

  var STOP = function (e) { e.stopPropagation(); };
  var globalInputs = [];
  var isRtl = (document.documentElement.getAttribute('dir') || '').toLowerCase() === 'rtl';
  var rawLang = (document.documentElement.getAttribute('lang') || 'en').toLowerCase();
  var lang = rawLang.split('-')[0];
  // Compact tuple order matches I18N_KEYS so 21 Adminer languages stay small and zero-dependency.
  var I18N_KEYS = [
    'filterTables','quickSearch','quickSearchAria','filterCol','filterPlaceholder',
    'hideColFilters','showColFilters','clear','rows','rowsFiltered',
    'viewData','viewDataTitle','query','queryTitle','tables','importTab',
    'showStructure','alterTable','newItem','run','runTitle','cancel','save','del',
    'editSql','queryTab','editTitle','editRow','editSub','openFullPage','loadingRow',
    'unsavedChanges','unsavedSub','unsavedSubGeneric','previous','yourEdit','empty',
    'keepEditing','discard','signInTitle','signInSub','serverHost','portLabel',
    'resizeTip','confirmDelete'
  ];
  var I18N_DATA = {
    en: ['Filter tables… (Alt+T)','Quick search all columns… (Alt+/)','Quick search all columns','Filter {col}','Filter…','Hide column filters','Column filters','Clear','{n} rows','{shown} / {total} rows','View data','Browse rows in {table}','Query','Open SQL query editor','Tables','Import','Show structure','Alter table','New item','Run','Run query (Ctrl+Enter)','Cancel','Save','Delete','Edit SQL query','Query tab','Edit: {table}','Edit row','Modify row fields and save without leaving this table.','Open full page','Loading row…','Unsaved changes','You modified "{col}". Save or discard your edit before leaving this row.','Save or discard your edit before leaving this row.','Previous','Your edit','(empty)','Keep editing','Discard','Sign in to Adminer','Enter your server, port, and database credentials.','Server host','Port','Drag to resize · Double-click to reset columns','Delete this row?'],
    ar: ['تصفية الجداول… (Alt+T)','بحث سريع في كل الأعمدة… (Alt+/)','بحث سريع في كل الأعمدة','تصفية {col}','تصفية…','إخفاء فلاتر الأعمدة','فلاتر الأعمدة','مسح','{n} صف','{shown} / {total} صف','عرض البيانات','عرض الصفوف في {table}','استعلام','فتح محرر استعلام SQL','الجداول','استيراد','عرض البنية','تعديل الجدول','سجل جديد','تشغيل','تشغيل الاستعلام (Ctrl+Enter)','إلغاء','حفظ','حذف','تعديل استعلام SQL','تبويب الاستعلام','تعديل: {table}','تعديل السجل','عدّل الحقول واحفظ دون مغادرة الجدول.','فتح الصفحة الكاملة','جارٍ تحميل السجل…','تغييرات غير محفوظة','لقد عدّلت "{col}". احفظ أو تجاهل التعديل قبل مغادرة هذا الصف.','احفظ أو تجاهل التعديل قبل مغادرة هذا الصف.','السابق','تعديلك','(فارغ)','متابعة التعديل','تجاهل','تسجيل الدخول إلى Adminer','أدخل الخادم والمنفذ وبيانات قاعدة البيانات.','عنوان الخادم','المنفذ','اسحب لتغيير العرض · انقر مرتين لإعادة الضبط','هل تريد حذف هذا السجل؟'],
    fa: ['فیلتر جدول‌ها… (Alt+T)','جستجوی سریع در همه ستون‌ها… (Alt+/)','جستجوی سریع در همه ستون‌ها','فیلتر {col}','فیلتر…','پنهان کردن فیلتر ستون‌ها','فیلتر ستون‌ها','پاک کردن','{n} ردیف','{shown} / {total} ردیف','نمایش داده‌ها','مرور ردیف‌ها در {table}','پرس‌وجو','باز کردن ویرایشگر SQL','جدول‌ها','ورود داده','نمایش ساختار','ویرایش جدول','رکورد جدید','اجرا','اجرای پرس‌وجو (Ctrl+Enter)','لغو','ذخیره','حذف','ویرایش SQL','تب پرس‌وجو','ویرایش: {table}','ویرایش ردیف','فیلدها را بدون خروج از جدول ویرایش و ذخیره کنید.','باز کردن صفحه کامل','در حال بارگذاری…','تغییرات ذخیره‌نشده','شما "{col}" را تغییر دادید. پیش از خروج ذخیره یا لغو کنید.','پیش از خروج تغییرات را ذخیره یا لغو کنید.','قبلی','ویرایش شما','(خالی)','ادامه ویرایش','دور انداختن','ورود به Adminer','سرور، پورت و اطلاعات ورود را وارد کنید.','آدرس سرور','پورت','برای تغییر اندازه بکشید · دوبار کلیک برای بازنشانی','این ردیف حذف شود؟'],
    he: ['סנן טבלאות… (Alt+T)','חיפוש מהיר בכל העמודות… (Alt+/)','חיפוש מהיר בכל העמודות','סנן {col}','סנן…','הסתר מסנני עמודות','מסנני עמודות','נקה','{n} שורות','{shown} / {total} שורות','הצג נתונים','עיין בשורות ב-{table}','שאילתה','פתח עורך SQL','טבלאות','ייבוא','הצג מבנה','שנה טבלה','רשומה חדשה','הרץ','הרץ שאילתה (Ctrl+Enter)','ביטול','שמור','מחק','ערוך SQL','לשונית שאילתה','ערוך: {table}','ערוך שורה','ערוך שדות ושמור מבלי לעזוב את הטבלה.','פתח עמוד מלא','טוען שורה…','שינויים שלא נשמרו','שינית את "{col}". שמור או בטל לפני המעבר.','שמור או בטל שינויים לפני המעבר.','קודם','העריכה שלך','(ריק)','המשך עריכה','בטל שינויים','כניסה ל-Adminer','הזן שרת, פורט ופרטי גישה.','שרת','פורט','גרור לשינוי רוחב · לחיצה כפולה לאיפוס','למחוק שורה זו?'],
    fr: ['Filtrer les tables… (Alt+T)','Recherche rapide… (Alt+/)','Recherche rapide','Filtrer {col}','Filtrer…','Masquer les filtres','Filtres','Effacer','{n} lignes','{shown} / {total} lignes','Afficher','Parcourir {table}','Requête','Éditeur SQL','Tables','Importer','Structure','Modifier','Nouveau','Exécuter','Exécuter (Ctrl+Enter)','Annuler','Enregistrer','Supprimer','Modifier SQL','Onglet Requête','Modifier : {table}','Modifier la ligne','Modifiez et enregistrez sans quitter la table.','Ouvrir en pleine page','Chargement…','Modifications non enregistrées','Vous avez modifié « {col} ». Enregistrez ou ignorez.','Enregistrez ou ignorez vos modifications.','Précédent','Votre édition','(vide)','Continuer','Ignorer','Connexion à Adminer','Saisissez le serveur, le port et vos identifiants.','Serveur','Port','Glisser pour redimensionner · Double-clic pour réinitialiser','Supprimer cette ligne ?'],
    de: ['Tabellen filtern… (Alt+T)','Schnellsuche… (Alt+/)','Schnellsuche','{col} filtern','Filtern…','Filter ausblenden','Spaltenfilter','Leeren','{n} Zeilen','{shown} / {total} Zeilen','Daten anzeigen','Zeilen in {table}','Abfrage','SQL-Editor öffnen','Tabellen','Importieren','Struktur','Tabelle ändern','Neuer Eintrag','Ausführen','Ausführen (Ctrl+Enter)','Abbrechen','Speichern','Löschen','SQL bearbeiten','Abfrage-Tab','Bearbeiten: {table}','Zeile bearbeiten','Felder direkt hier ändern und speichern.','Vollbild öffnen','Lädt…','Ungespeicherte Änderungen','"{col}" wurde geändert. Speichern oder verwerfen?','Änderungen speichern oder verwerfen?','Vorher','Ihre Änderung','(leer)','Weiter bearbeiten','Verwerfen','Bei Adminer anmelden','Server, Port und Zugangsdaten eingeben.','Server','Port','Ziehen zum Skalieren · Doppelklick zum Zurücksetzen','Diese Zeile löschen?'],
    es: ['Filtrar tablas… (Alt+T)','Búsqueda rápida… (Alt+/)','Búsqueda rápida','Filtrar {col}','Filtrar…','Ocultar filtros','Filtros','Limpiar','{n} filas','{shown} / {total} filas','Ver datos','Ver filas de {table}','Consulta','Editor SQL','Tablas','Importar','Estructura','Alterar tabla','Nuevo','Ejecutar','Ejecutar (Ctrl+Enter)','Cancelar','Guardar','Eliminar','Editar SQL','Pestaña Consulta','Editar: {table}','Editar fila','Edite y guarde sin salir de la tabla.','Abrir página completa','Cargando…','Cambios sin guardar','Modificaste "{col}". Guarda o descarta antes de salir.','Guarda o descarta los cambios antes de salir.','Anterior','Tu edición','(vacío)','Seguir editando','Descartar','Iniciar sesión en Adminer','Ingresa servidor, puerto y credenciales.','Servidor','Puerto','Arrastrar para redimensionar · Doble clic para restablecer','¿Eliminar esta fila?'],
    pt: ['Filtrar tabelas… (Alt+T)','Pesquisa rápida… (Alt+/)','Pesquisa rápida','Filtrar {col}','Filtrar…','Ocultar filtros','Filtros','Limpar','{n} linhas','{shown} / {total} linhas','Ver dados','Ver linhas em {table}','Consulta','Editor SQL','Tabelas','Importar','Estrutura','Alterar tabela','Novo','Executar','Executar (Ctrl+Enter)','Cancelar','Salvar','Excluir','Editar SQL','Aba Consulta','Editar: {table}','Editar linha','Edite e salve sem sair da tabela.','Abrir página inteira','Carregando…','Alterações não salvas','Você alterou "{col}". Salve ou descarte antes de sair.','Salve ou descarte antes de sair.','Anterior','Sua edição','(vazio)','Continuar editando','Descartar','Entrar no Adminer','Informe servidor, porta e credenciais.','Servidor','Porta','Arraste para redimensionar · Duplo clique para redefinir','Excluir esta linha?'],
    it: ['Filtra tabelle… (Alt+T)','Ricerca rapida… (Alt+/)','Ricerca rapida','Filtra {col}','Filtra…','Nascondi filtri','Filtri','Pulisci','{n} righe','{shown} / {total} righe','Vedi dati','Sfoglia {table}','Query','Editor SQL','Tabelle','Importa','Struttura','Modifica','Nuovo','Esegui','Esegui (Ctrl+Enter)','Annulla','Salva','Elimina','Modifica SQL','Scheda Query','Modifica: {table}','Modifica riga','Modifica e salva senza lasciare la tabella.','Apri pagina intera','Caricamento…','Modifiche non salvate','Hai modificato "{col}". Salva o scarta prima di uscire.','Salva o scarta le modifiche prima di uscire.','Precedente','La tua modifica','(vuoto)','Continua','Scarta','Accedi ad Adminer','Inserisci server, porta e credenziali.','Server','Porta','Trascina per ridimensionare · Doppio clic per ripristinare','Eliminare questa riga?'],
    nl: ['Tabellen filteren… (Alt+T)','Snel zoeken… (Alt+/)','Snel zoeken','Filter {col}','Filter…','Filters verbergen','Filters','Wissen','{n} rijen','{shown} / {total} rijen','Gegevens','Bekijk {table}','Query','SQL-editor','Tabellen','Importeren','Structuur','Wijzigen','Nieuw','Uitvoeren','Uitvoeren (Ctrl+Enter)','Annuleren','Opslaan','Verwijderen','SQL bewerken','Query-tabblad','Bewerken: {table}','Rij bewerken','Bewerk en sla op zonder de tabel te verlaten.','Volledige pagina','Laden…','Niet-opgeslagen wijzigingen','Je hebt "{col}" gewijzigd. Opslaan of negeren?','Opslaan of negeren voordat je doorgaat?','Vorige','Jouw wijziging','(leeg)','Doorgaan','Negeren','Aanmelden bij Adminer','Voer server, poort en gegevens in.','Server','Poort','Sleep om aan te passen · Dubbelklik om te resetten','Deze rij verwijderen?'],
    ru: ['Фильтр таблиц… (Alt+T)','Быстрый поиск… (Alt+/)','Быстрый поиск','Фильтр {col}','Фильтр…','Скрыть фильтры','Фильтры','Очистить','{n} строк','{shown} / {total} строк','Данные','Просмотр {table}','Запрос','Редактор SQL','Таблицы','Импорт','Структура','Изменить','Создать','Выполнить','Выполнить (Ctrl+Enter)','Отмена','Сохранить','Удалить','Изменить SQL','Вкладка Запрос','Изменить: {table}','Редактировать строку','Измените поля и сохраните без ухода со страницы.','Открыть отдельно','Загрузка…','Несохранённые изменения','Вы изменили «{col}». Сохранить или отменить?','Сохраните или отмените изменения.','Было','Стало','(пусто)','Продолжить','Отменить','Вход в Adminer','Укажите сервер, порт и учётные данные.','Сервер','Порт','Потяните для ширины · Двойной клик — сброс','Удалить эту строку?'],
    uk: ['Фільтр таблиць… (Alt+T)','Швидкий пошук… (Alt+/)','Швидкий пошук','Фільтр {col}','Фільтр…','Сховати фільтри','Фільтри','Очистити','{n} рядків','{shown} / {total} рядків','Дані','Перегляд {table}','Запит','Редактор SQL','Таблиці','Імпорт','Структура','Змінити','Новий','Виконати','Виконати (Ctrl+Enter)','Скасувати','Зберегти','Видалити','Редагувати SQL','Вкладка Запит','Редагувати: {table}','Редагувати рядок','Змініть поля і збережіть тут же.','Відкрити окремо','Завантаження…','Незбережені зміни','Ви змінили «{col}». Зберегти чи скасувати?','Збережіть чи скасуйте зміни.','Було','Стало','(порожньо)','Продовжити','Скасувати','Вхід до Adminer','Вкажіть сервер, порт і дані входу.','Сервер','Порт','Тягніть для ширини · Подвійний клік — скидання','Видалити цей рядок?'],
    tr: ['Tabloları filtrele… (Alt+T)','Hızlı arama… (Alt+/)','Hızlı arama','{col} filtrele','Filtrele…','Filtreleri gizle','Filtreler','Temizle','{n} satır','{shown} / {total} satır','Verileri gör','{table} satırları','Sorgu','SQL düzenleyici','Tablolar','İçe aktar','Yapı','Değiştir','Yeni','Çalıştır','Çalıştır (Ctrl+Enter)','İptal','Kaydet','Sil','SQL düzenle','Sorgu sekmesi','Düzenle: {table}','Satırı düzenle','Tablodan ayrılmadan düzenleyip kaydedin.','Tam sayfa aç','Yükleniyor…','Kaydedilmemiş değişiklikler','"{col}" alanını değiştirdiniz. Kaydedilsin mi?','Devam etmeden önce kaydedin veya vazgeçin.','Önceki','Düzenlemeniz','(boş)','Düzenlemeye devam','Vazgeç','Adminer Girişi','Sunucu, port ve giriş bilgilerini girin.','Sunucu','Port','Boyutlandırmak için sürükle · Sıfırlamak için çift tıkla','Bu satır silinsin mi?'],
    pl: ['Filtruj tabele… (Alt+T)','Szybkie wyszukiwanie… (Alt+/)','Szybkie wyszukiwanie','Filtruj {col}','Filtruj…','Ukryj filtry','Filtry','Wyczyść','{n} wierszy','{shown} / {total} wierszy','Pokaż dane','Wiersze w {table}','Zapytanie','Edytor SQL','Tabele','Importuj','Struktura','Zmień','Nowy','Uruchom','Uruchom (Ctrl+Enter)','Anuluj','Zapisz','Usuń','Edytuj SQL','Karta Zapytanie','Edytuj: {table}','Edytuj wiersz','Edytuj i zapisz bez opuszczania tabeli.','Otwórz pełną stronę','Ładowanie…','Niezapisane zmiany','Zmodyfikowano "{col}". Zapisać czy odrzucić?','Zapisz lub odrzuć zmiany przed wyjściem.','Poprzednio','Twoja zmiana','(puste)','Edytuj dalej','Odrzuć','Logowanie do Adminer','Podaj serwer, port i dane logowania.','Serwer','Port','Przeciągnij aby zmienić · Kliknij dwukrotnie aby zresetować','Usunąć ten wiersz?'],
    id: ['Filter tabel… (Alt+T)','Pencarian cepat… (Alt+/)','Pencarian cepat','Filter {col}','Filter…','Sembunyikan filter','Filter kolom','Hapus','{n} baris','{shown} / {total} baris','Lihat data','Jelajahi {table}','Kueri','Editor SQL','Tabel','Impor','Struktur','Ubah tabel','Baru','Jalankan','Jalankan (Ctrl+Enter)','Batal','Simpan','Hapus','Edit SQL','Tab Kueri','Edit: {table}','Edit baris','Ubah dan simpan tanpa meninggalkan tabel.','Buka halaman penuh','Memuat…','Perubahan belum disimpan','Anda mengubah "{col}". Simpan atau buang?','Simpan atau buang perubahan sebelum keluar.','Sebelumnya','Editan Anda','(kosong)','Lanjut mengedit','Buang','Masuk ke Adminer','Masukkan server, port, dan kredensial.','Host server','Port','Seret untuk ubah ukuran · Klik ganda untuk reset','Hapus baris ini?'],
    vi: ['Lọc bảng… (Alt+T)','Tìm nhanh… (Alt+/)','Tìm nhanh','Lọc {col}','Lọc…','Ẩn bộ lọc','Bộ lọc','Xóa','{n} dòng','{shown} / {total} dòng','Xem dữ liệu','Duyệt {table}','Truy vấn','Trình sửa SQL','Bảng','Nhập','Cấu trúc','Sửa bảng','Mới','Chạy','Chạy (Ctrl+Enter)','Hủy','Lưu','Xóa','Sửa SQL','Tab Truy vấn','Sửa: {table}','Sửa dòng','Sửa và lưu ngay tại bảng này.','Mở trang đầy đủ','Đang tải…','Thay đổi chưa lưu','Bạn đã sửa "{col}". Lưu hay bỏ thay đổi?','Lưu hoặc bỏ thay đổi trước khi rời đi.','Trước đó','Chỉnh sửa','(trống)','Tiếp tục sửa','Bỏ thay đổi','Đăng nhập Adminer','Nhập máy chủ, cổng và thông tin đăng nhập.','Máy chủ','Cổng','Kéo để đổi cỡ · Nhấp đúp để đặt lại','Xóa dòng này?'],
    zh: ['筛选数据表… (Alt+T)','快速搜索所有列… (Alt+/)','快速搜索所有列','筛选 {col}','筛选…','隐藏列筛选','列筛选','清除','{n} 行','{shown} / {total} 行','查看数据','浏览 {table}','查询','打开 SQL 编辑器','数据表','导入','结构','修改表','新建','运行','运行查询 (Ctrl+Enter)','取消','保存','删除','编辑 SQL','查询标签页','编辑：{table}','编辑行','在此直接修改并保存，无需离开当前表。','打开完整页面','正在加载…','未保存的更改','你修改了“{col}”。离开前要保存还是放弃？','离开前要保存还是放弃更改？','原值','当前修改','(空)','继续编辑','放弃','登录 Adminer','输入服务器、端口和数据库凭据。','服务器地址','端口','拖动调整列宽 · 双击重置','确定删除这一行吗？'],
    'zh-tw': ['篩選資料表… (Alt+T)','快速搜尋所有欄… (Alt+/)','快速搜尋所有欄','篩選 {col}','篩選…','隱藏欄篩選','欄篩選','清除','{n} 列','{shown} / {total} 列','檢視資料','瀏覽 {table}','查詢','開啟 SQL 編輯器','資料表','匯入','結構','修改表','新增','執行','執行查詢 (Ctrl+Enter)','取消','儲存','刪除','編輯 SQL','查詢分頁','編輯：{table}','編輯列','在此直接修改並儲存，無需離開目前資料表。','開啟完整頁面','載入中…','未儲存的變更','你修改了「{col}」。離開前要儲存還是捨棄？','離開前要儲存還是捨棄變更？','原值','目前修改','(空)','繼續編輯','捨棄','登入 Adminer','輸入伺服器、連接埠與資料庫憑證。','伺服器位址','連接埠','拖曳調整欄寬 · 連按兩下重設','確定刪除此列嗎？'],
    ja: ['テーブルを絞り込み… (Alt+T)','全列をクイック検索… (Alt+/)','全列をクイック検索','{col} を絞り込み','絞り込み…','列フィルタを隠す','列フィルタ','クリア','{n} 行','{shown} / {total} 行','データ表示','{table} の行を表示','クエリ','SQL エディタを開く','テーブル','インポート','構造','テーブル変更','新規','実行','実行 (Ctrl+Enter)','キャンセル','保存','削除','SQL を編集','クエリタブ','編集: {table}','行を編集','このテーブルのまま編集・保存できます。','フルページで開く','読み込み中…','未保存の変更','「{col}」が変更されています。保存または破棄しますか？','移動する前に保存または破棄してください。','変更前','編集内容','(空)','編集を続ける','破棄','Adminer にログイン','サーバー、ポート、認証情報を入力してください。','サーバー','ポート','ドラッグで幅調整 · ダブルクリックでリセット','この行を削除しますか？'],
    ko: ['테이블 필터… (Alt+T)','전체 열 빠른 검색… (Alt+/)','전체 열 빠른 검색','{col} 필터','필터…','열 필터 숨기기','열 필터','지우기','{n}행','{shown} / {total}행','데이터 보기','{table} 행 보기','쿼리','SQL 편집기 열기','테이블','가져오기','구조','테이블 변경','새 항목','실행','실행 (Ctrl+Enter)','취소','저장','삭제','SQL 편집','쿼리 탭','편집: {table}','행 편집','테이블을 벗어나지 않고 수정·저장하세요.','전체 페이지 열기','불러오는 중…','저장되지 않은 변경사항','"{col}" 항목을 수정했습니다. 저장하거나 버리시겠습니까?','이동하기 전에 저장하거나 버리세요.','이전 값','수정 내용','(비어 있음)','계속 편집','버리기','Adminer 로그인','서버, 포트 및 인증 정보를 입력하세요.','서버 호스트','포트','드래그로 너비 조절 · 더블클릭으로 초기화','이 행을 삭제할까요?'],
    hi: ['तालिकाएँ फ़िल्टर करें… (Alt+T)','सभी कॉलम खोजें… (Alt+/)','सभी कॉलम खोजें','{col} फ़िल्टर करें','फ़िल्टर…','कॉलम फ़िल्टर छिपाएँ','कॉलम फ़िल्टर','साफ़ करें','{n} पंक्तियाँ','{shown} / {total} पंक्तियाँ','डेटा देखें','{table} की पंक्तियाँ','क्वेरी','SQL संपादक खोलें','तालिकाएँ','आयात','संरचना','तालिका बदलें','नया','चलाएँ','चलाएँ (Ctrl+Enter)','रद्द करें','सहेजें','हटाएँ','SQL संपादित करें','क्वेरी टैब','संपादित करें: {table}','पंक्ति संपादित करें','तालिका छोड़े बिना बदलें और सहेजें।','पूरा पृष्ठ खोलें','लोड हो रहा है…','असहेजे परिवर्तन','आपने "{col}" बदला है। आगे बढ़ने से पहले सहेजें या छोड़ें।','आगे बढ़ने से पहले सहेजें या छोड़ें।','पिछला','आपका संपादन','(खाली)','संपादन जारी रखें','छोड़ दें','Adminer में लॉगिन करें','सर्वर, पोर्ट और विवरण दर्ज करें।','सर्वर होस्ट','पोर्ट','चौड़ाई बदलने के लिए खींचें · रीसेट के लिए डबल-क्लिक करें','क्या इस पंक्ति को हटाएँ?']
  };
  var activeDict = I18N_DATA[rawLang] || I18N_DATA[lang] || I18N_DATA.en;
  var hasExactLocale = Boolean(I18N_DATA[rawLang] || I18N_DATA[lang]);
  function t(key, vars) {
    var i = I18N_KEYS.indexOf(key);
    var s = i >= 0 ? (activeDict[i] || I18N_DATA.en[i] || key) : key;
    if (vars) {
      for (var k in vars) {
        if (Object.prototype.hasOwnProperty.call(vars, k)) {
          s = s.replace('{' + k + '}', String(vars[k]));
        }
      }
    }
    return s;
  }

  function isSummaryRow(row, isCheckable) {
    if (row.querySelector('[id^="sum-"]')) return true;
    if (isCheckable) {
      var first = row.cells && row.cells[0];
      if (first && first.classList.contains('hover') && !first.querySelector('input[type="checkbox"]')) {
        return true;
      }
    }
    return false;
  }

  function cleanLabel(cell) {
    if (!cell) return '';
    var clone = cell.cloneNode(true);
    var junk = clone.querySelectorAll('script, style, .hidden, .ols-col-resizer');
    for (var i = 0; i < junk.length; i++) junk[i].remove();
    var text = (clone.textContent || '').replace(/\s+/g, ' ').trim();
    text = text.replace(/\s*[\u{1F4D6}]\s*$/u, '').replace(/\s*[\u2191\u2193=\u2195]+\s*/g, ' ').replace(/\s+/g, ' ').trim();
    return text;
  }

  function isEditableTable(table, tbody) {
    var id = (table.id || '').toLowerCase();
    if (id === 'edit-fields' || id === 'foreign-keys' || id === 'indexes') return true;
    var qs = window.location.search || '';
    if (/[?&](edit|create|indexes|foreign|trigger|dump|user|database)=/.test(qs) && !/[?&]select=/.test(qs)) {
      return true;
    }
    if (tbody.querySelector('input[name^="fields["], select[name^="fields["], textarea[name^="fields["]')) {
      return true;
    }
    var inputs = tbody.querySelectorAll('input[type="text"], input:not([type]), select, textarea');
    if (inputs.length >= tbody.rows.length && tbody.rows.length >= 2) {
      return true;
    }
    return false;
  }

  var SVG_NS = 'http://www.w3.org/2000/svg';
  var ICONS = {
    data: [['rect', { x: 3, y: 4, width: 18, height: 16, rx: 2 }], ['path', { d: 'M3 10h18M9 4v16' }]],
    structure: [['rect', { x: 3, y: 3, width: 18, height: 18, rx: 2 }], ['path', { d: 'M3 9h18M3 15h18M12 9v12' }]],
    edit: [['path', { d: 'M12 20h9' }], ['path', { d: 'M16.5 3.5a2.1 2.1 0 0 1 3 3L7 19l-4 1 1-4Z' }]],
    plus: [['rect', { x: 3, y: 3, width: 18, height: 18, rx: 2 }], ['path', { d: 'M12 8v8M8 12h8' }]],
    schema: [['circle', { cx: 6, cy: 6, r: 2.5 }], ['circle', { cx: 18, cy: 6, r: 2.5 }], ['circle', { cx: 12, cy: 18, r: 2.5 }], ['path', { d: 'M8.5 6h7M7.2 8.2l3.6 7.6M16.8 8.2l-3.6 7.6' }]],
    shield: [['path', { d: 'M12 22s8-4 8-10V5l-8-3-8 3v7c0 6 8 10 8 10Z' }]],
    code: [['path', { d: 'm16 18 6-6-6-6M8 6l-6 6 6 6' }]],
    clock: [['circle', { cx: 12, cy: 12, r: 9 }], ['path', { d: 'M12 7v5l3 2' }]],
    activity: [['path', { d: 'M22 12h-4l-3 9L9 3l-3 9H2' }]],
    sliders: [['path', { d: 'M4 21v-7M4 10V3M12 21v-9M12 8V3M20 21v-5M20 12V3M1 14h6M9 8h6M17 16h6' }]],
    db: [['ellipse', { cx: 12, cy: 5, rx: 8, ry: 3 }], ['path', { d: 'M4 5v14c0 1.7 3.6 3 8 3s8-1.3 8-3V5M4 12c0 1.7 3.6 3 8 3s8-1.3 8-3' }]],
    terminal: [['polyline', { points: '4 17 10 11 4 5' }], ['line', { x1: 12, y1: 19, x2: 20, y2: 19 }]],
    upload: [['path', { d: 'M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4' }], ['polyline', { points: '17 8 12 3 7 8' }], ['line', { x1: 12, y1: 3, x2: 12, y2: 15 }]],
    download: [['path', { d: 'M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4' }], ['polyline', { points: '7 10 12 15 17 10' }], ['line', { x1: 12, y1: 15, x2: 12, y2: 3 }]],
    save: [['path', { d: 'M19 21H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h11l5 5v11a2 2 0 0 1-2 2Z' }], ['polyline', { points: '17 21 17 13 7 13 7 21' }], ['polyline', { points: '7 3 7 8 15 8' }]],
    copy: [['rect', { x: 9, y: 9, width: 13, height: 13, rx: 2 }], ['path', { d: 'M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1' }]],
    trash: [['path', { d: 'M3 6h18' }], ['path', { d: 'M19 6v14a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V6' }], ['path', { d: 'M8 6V4a2 2 0 0 1 2-2h4a2 2 0 0 1 2 2v2' }]],
    arrowRight: [['line', { x1: 5, y1: 12, x2: 19, y2: 12 }], ['polyline', { points: '12 5 19 12 12 19' }]],
    check: [['polyline', { points: '20 6 9 17 4 12' }]],
    wrench: [['path', { d: 'M14.7 6.3a1 1 0 0 0 0 1.4l1.6 1.6a1 1 0 0 0 1.4 0l3.77-3.77a6 6 0 0 1-7.94 7.94l-6.91 6.91a2.12 2.12 0 0 1-3-3l6.91-6.91a6 6 0 0 1 7.94-7.94l-3.76 3.76Z' }]],
    zap: [['polygon', { points: '13 2 3 14 12 14 11 22 21 10 12 10 13 2' }]],
    play: [['polygon', { points: '6 4 20 12 6 20 6 4' }]],
    x: [['line', { x1: 18, y1: 6, x2: 6, y2: 18 }], ['line', { x1: 6, y1: 6, x2: 18, y2: 18 }]]
  };

  function makeIcon(key) {
    var parts = ICONS[key];
    if (!parts) return null;
    var svg = document.createElementNS(SVG_NS, 'svg');
    svg.setAttribute('viewBox', '0 0 24 24');
    svg.setAttribute('fill', 'none');
    svg.setAttribute('stroke', 'currentColor');
    svg.setAttribute('stroke-width', '2');
    svg.setAttribute('stroke-linecap', 'round');
    svg.setAttribute('stroke-linejoin', 'round');
    svg.setAttribute('aria-hidden', 'true');
    for (var i = 0; i < parts.length; i++) {
      var el = document.createElementNS(SVG_NS, parts[i][0]);
      var attrs = parts[i][1];
      for (var k in attrs) {
        if (Object.prototype.hasOwnProperty.call(attrs, k)) el.setAttribute(k, String(attrs[k]));
      }
      svg.appendChild(el);
    }
    return svg;
  }

  function hasParam(href, key) {
    return new RegExp('[?&]' + key + '=').test(href || '');
  }

  function buildBaseParams(params) {
    var base = new URLSearchParams();
    var keep = ['server', 'pgsql', 'mongo', 'redis', 'sqlite', 'elastic', 'clickhouse', 'username', 'db', 'ns'];
    for (var i = 0; i < keep.length; i++) {
      var k = keep[i];
      if (params.has(k)) base.set(k, params.get(k) || '');
    }
    return base;
  }

  function iconKeyForTab(a) {
    var href = a.getAttribute('href') || '';
    var txt = (a.textContent || '').toLowerCase().trim();
    if (hasParam(href, 'sql') || txt === 'query' || txt.indexOf('sql command') !== -1) return 'terminal';
    if (hasParam(href, 'import') || txt === 'import') return 'upload';
    if (hasParam(href, 'select') || txt.indexOf('view data') !== -1) return 'data';
    if (hasParam(href, 'table') || txt.indexOf('structure') !== -1) return 'structure';
    if (hasParam(href, 'create') || hasParam(href, 'database') || txt.indexOf('alter') !== -1) return 'edit';
    if (hasParam(href, 'edit') || txt.indexOf('new ') !== -1 || txt.indexOf('create') !== -1) return 'plus';
    if (hasParam(href, 'schema') || txt.indexOf('schema') !== -1) return 'schema';
    if (hasParam(href, 'privileges') || txt.indexOf('privilege') !== -1) return 'shield';
    if (href.indexOf('#routines') !== -1 || txt.indexOf('routine') !== -1) return 'code';
    if (href.indexOf('#events') !== -1 || txt.indexOf('event') !== -1) return 'clock';
    if (hasParam(href, 'processlist') || hasParam(href, 'status')) return 'activity';
    if (hasParam(href, 'variables')) return 'sliders';
    return 'db';
  }

  function decorateHeaderTabs() {
    var links = document.querySelector('#content .ols-page-header p.links');
    if (!links) return;
    var params = new URLSearchParams(window.location.search || '');
    var hash = window.location.hash || '';
    var anchors = links.querySelectorAll('a');
    var activeAnchor = null;

    // Clear any stale Adminer bold/active styling so strictly ONE tab is highlighted.
    for (var i = 0; i < anchors.length; i++) {
      var a = anchors[i];
      a.classList.remove('active', 'ols-tab-active', 'ols-tab-data');
      var href = a.getAttribute('href') || '';
      if (!activeAnchor) {
        if (params.has('sql') && !params.has('import') && hasParam(href, 'sql')) activeAnchor = a;
        else if (params.has('import') && hasParam(href, 'import')) activeAnchor = a;
        else if (params.has('select') && hasParam(href, 'select')) activeAnchor = a;
        else if (params.has('table') && !params.has('select') && hasParam(href, 'table')) activeAnchor = a;
        else if (params.has('create') && hasParam(href, 'create')) activeAnchor = a;
        else if (params.has('edit') && hasParam(href, 'edit')) activeAnchor = a;
        else if (params.has('schema') && hasParam(href, 'schema')) activeAnchor = a;
        else if (params.has('database') && hasParam(href, 'database')) activeAnchor = a;
        else if (params.has('privileges') && hasParam(href, 'privileges')) activeAnchor = a;
        else if (params.has('processlist') && hasParam(href, 'processlist')) activeAnchor = a;
        else if (params.has('variables') && hasParam(href, 'variables')) activeAnchor = a;
        else if (params.has('status') && hasParam(href, 'status')) activeAnchor = a;
        else if (hash && href.indexOf(hash) !== -1) activeAnchor = a;
        else if (a.dataset.olsTab === 'tables' && params.has('db') && !params.has('sql') && !params.has('import')) activeAnchor = a;
      }
      if (!a.querySelector('svg')) {
        var icon = makeIcon(iconKeyForTab(a));
        if (icon) a.insertBefore(icon, a.firstChild);
      }
    }
    if (activeAnchor) activeAnchor.classList.add('ols-tab-active');
  }

  function currentTable(params) {
    return params.get('table')
      || params.get('create')
      || params.get('select')
      || params.get('edit')
      || params.get('indexes')
      || params.get('foreign')
      || params.get('trigger')
      || params.get('ols_table')
      || '';
  }

  function ensureViewDataTab() {
    var params = new URLSearchParams(window.location.search || '');
    var table = currentTable(params);
    if (!table) return;
    var baseParams = buildBaseParams(params);
    var makeUrl = function (action) {
      var p = new URLSearchParams(baseParams.toString());
      p.set(action, table);
      return '?' + p.toString();
    };
    var links = document.querySelector('#content .ols-page-header p.links, #content > p.links');
    if (!links) {
      var title = document.getElementById('title') || document.querySelector('#content > h2');
      var content = document.getElementById('content');
      if (!title || !content) return;
      links = document.createElement('p');
      links.className = 'links';
      var structA = document.createElement('a');
      structA.href = makeUrl('table');
      structA.textContent = t('showStructure');
      var alterA = document.createElement('a');
      alterA.href = makeUrl('create');
      alterA.textContent = t('alterTable');
      var newA = document.createElement('a');
      newA.href = makeUrl('edit');
      newA.textContent = t('newItem');
      links.appendChild(structA);
      links.appendChild(alterA);
      links.appendChild(newA);
      var header = title.parentElement;
      if (!header || !header.classList.contains('ols-page-header')) {
        header = document.createElement('div');
        header.className = 'ols-page-header';
        content.insertBefore(header, title);
        header.appendChild(title);
      }
      header.appendChild(links);
    }
    var existing = links.querySelector('a[href*="select="]');
    if (existing) {
      if (hasExactLocale) existing.textContent = t('viewData');
      if (links.firstElementChild !== existing) {
        links.insertBefore(existing, links.firstElementChild);
      }
      return;
    }
    var a = document.createElement('a');
    a.href = makeUrl('select');
    a.textContent = t('viewData');
    a.title = t('viewDataTitle', { table: table });
    links.insertBefore(a, links.firstElementChild);
  }

  function ensureQueryTab() {
    var params = new URLSearchParams(window.location.search || '');
    if (!params.has('db') && !params.has('ns') && !params.has('sql') && !params.has('import')) return;
    var baseParams = buildBaseParams(params);
    var table = currentTable(params);
    var sqlQs = baseParams.toString();
    var sqlUrl = '?' + sqlQs + (sqlQs ? '&' : '') + 'sql=' + (table ? '&ols_table=' + encodeURIComponent(table) : '');
    var importUrl = '?' + sqlQs + (sqlQs ? '&' : '') + 'import=' + (table ? '&ols_table=' + encodeURIComponent(table) : '');
    var tablesUrl = '?' + sqlQs;

    var links = document.querySelector('#content .ols-page-header p.links, #content > p.links');
    if (!links) {
      if (!params.has('sql') && !params.has('import')) return;
      var title = document.getElementById('title') || document.querySelector('#content > h2');
      var content = document.getElementById('content');
      if (!title || !content) return;
      links = document.createElement('p');
      links.className = 'links';
      if (params.has('db')) {
        var tablesA = document.createElement('a');
        tablesA.href = tablesUrl;
        tablesA.textContent = t('tables');
        tablesA.dataset.olsTab = 'tables';
        links.appendChild(tablesA);
      }
      var queryA = document.createElement('a');
      queryA.href = sqlUrl;
      queryA.textContent = t('query');
      queryA.title = t('queryTitle');
      links.appendChild(queryA);
      var importA = document.createElement('a');
      importA.href = importUrl;
      importA.textContent = t('importTab');
      links.appendChild(importA);
      var header = title.parentElement;
      if (!header || !header.classList.contains('ols-page-header')) {
        header = document.createElement('div');
        header.className = 'ols-page-header';
        content.insertBefore(header, title);
        header.appendChild(title);
      }
      header.appendChild(links);
      return;
    }

    var anchors = links.querySelectorAll('a');
    for (var i = 0; i < anchors.length; i++) {
      if (hasParam(anchors[i].getAttribute('href') || '', 'sql')) return;
    }
    var qLink = document.createElement('a');
    qLink.href = sqlUrl;
    qLink.textContent = t('query');
    qLink.title = t('queryTitle');
    var viewData = null;
    for (var j = 0; j < anchors.length; j++) {
      if (hasParam(anchors[j].getAttribute('href') || '', 'select')) {
        viewData = anchors[j];
        break;
      }
    }
    if (viewData) {
      links.insertBefore(qLink, viewData.nextSibling);
    } else {
      links.insertBefore(qLink, links.firstElementChild);
    }
  }

  function enhanceFooterButtons() {
    var btns = document.querySelectorAll('.footer input[type="submit"]');
    for (var i = 0; i < btns.length; i++) {
      var btn = btns[i];
      if (btn.parentElement && btn.parentElement.classList.contains('ols-btn-wrap')) continue;
      var name = (btn.getAttribute('name') || '').toLowerCase();
      var val = (btn.getAttribute('value') || '').toLowerCase();
      var id = (btn.getAttribute('id') || '').toLowerCase();
      var iconKey = '';
      var extraCls = '';

      if (id === 'save' || name === 'save' || val === 'save') {
        iconKey = 'save';
        extraCls = 'ols-btn-primary';
      } else if (name === 'edit' || val === 'edit') {
        iconKey = 'edit';
      } else if (name === 'clone' || val === 'clone') {
        iconKey = 'copy';
      } else if (name === 'delete' || name === 'drop' || name === 'truncate' || val === 'delete' || val === 'drop' || val === 'truncate') {
        iconKey = 'trash';
        extraCls = 'ols-btn-danger';
      } else if (name === 'export' || val === 'export') {
        iconKey = 'download';
      } else if (name === 'move' || val === 'move') {
        iconKey = 'arrowRight';
      } else if (name === 'copy' || val === 'copy') {
        iconKey = 'copy';
      } else if (name === 'optimize' || val === 'optimize') {
        iconKey = 'zap';
      } else if (name === 'check' || val === 'check') {
        iconKey = 'check';
      } else if (name === 'repair' || val === 'repair') {
        iconKey = 'wrench';
      } else if (val === 'analyze' || val === 'vacuum') {
        iconKey = 'activity';
      }

      if (!iconKey) continue;
      var icon = makeIcon(iconKey);
      if (!icon) continue;
      var wrap = document.createElement('span');
      wrap.className = 'ols-btn-wrap' + (extraCls ? ' ' + extraCls : '');
      btn.parentNode.insertBefore(wrap, btn);
      wrap.appendChild(icon);
      wrap.appendChild(btn);
    }
    syncSelectedFooterButtons();
  }

  function syncSelectedFooterButtons() {
    var ids = ['selected', 'selected3'];
    var apply = function (span) {
      var fs = span.closest('fieldset');
      if (!fs) return;
      var txt = (span.textContent || '').trim();
      var m = /\d+/.exec(txt);
      var count = m ? parseInt(m[0], 10) : 0;
      var allCb = document.querySelector('input[name="all"]');
      if (allCb && allCb.checked) count = Math.max(count, 1);
      var disabled = count === 0;
      var controls = fs.querySelectorAll('input[type="submit"], button');
      for (var c = 0; c < controls.length; c++) {
        controls[c].disabled = disabled;
      }
    };

    for (var i = 0; i < ids.length; i++) {
      var span = document.getElementById(ids[i]);
      if (!span) continue;
      apply(span);
      if (span.dataset.olsObs === '1') continue;
      span.dataset.olsObs = '1';
      (function (el) {
        if (window.MutationObserver) {
          var obs = new MutationObserver(function () { apply(el); });
          obs.observe(el, { childList: true, characterData: true, subtree: true });
        }
        document.addEventListener('change', function (e) {
          if (e.target && e.target.type === 'checkbox') {
            setTimeout(function () { apply(el); }, 0);
          }
        });
      })(span);
    }
  }

  function buildColumnIndex(headerRow, tbody, isCheckable) {
    var rows = tbody.rows;
    var dataRows = [];
    for (var r = 0; r < rows.length; r++) {
      var tr = rows[r];
      if (isSummaryRow(tr, isCheckable)) continue;
      dataRows.push(tr);
    }
    var colCount = 0;
    for (var h = 0; h < headerRow.cells.length; h++) {
      colCount += headerRow.cells[h].colSpan || 1;
    }
    var count = dataRows.length;
    var cache = new Array(count);
    var combined = new Array(count);
    for (var i = 0; i < count; i++) {
      var cells = dataRows[i].cells;
      var vals = new Array(colCount);
      var pos = 0;
      var all = '';
      for (var c = 0; c < cells.length; c++) {
        var td = cells[c];
        var span = td.colSpan || 1;
        var txt = (td.textContent || '').toLowerCase();
        if (all.length > 0 && txt.length > 0) all += ' ';
        all += txt;
        for (var s = 0; s < span && pos < colCount; s++) {
          vals[pos++] = txt;
        }
      }
      while (pos < colCount) vals[pos++] = '';
      cache[i] = vals;
      combined[i] = all;
    }
    return { rows: dataRows, cells: cache, all: combined, totalRows: rows.length, vis: new Uint8Array(count).fill(1) };
  }

  function enhanceTable(table) {
    if (table.dataset.olsSearch === '1') return;
    if (table.classList.contains('layout')) return;
    var thead = table.tHead;
    var tbody = table.tBodies && table.tBodies[0];
    if (!thead || !tbody || thead.rows.length === 0) return;
    if (tbody.rows.length < 2) return;
    if (isEditableTable(table, tbody)) return;
    var headerRow = thead.rows[0];
    if (!headerRow || headerRow.cells.length < 2) return;
    table.dataset.olsSearch = '1';

    var isCheckable = table.classList.contains('checkable');
    var anchor = table.parentElement && table.parentElement.classList.contains('scrollable')
      ? table.parentElement
      : table;

    var toolbar = document.createElement('div');
    toolbar.className = 'ols-table-toolbar';
    toolbar.addEventListener('click', STOP);
    toolbar.addEventListener('dblclick', STOP);

    var quickInput = document.createElement('input');
    quickInput.type = 'search';
    quickInput.placeholder = t('quickSearch');
    quickInput.setAttribute('aria-label', t('quickSearchAria'));
    globalInputs.push(quickInput);

    var toggleBtn = document.createElement('button');
    toggleBtn.type = 'button';
    toggleBtn.className = 'ols-search-btn';
    toggleBtn.setAttribute('aria-pressed', 'true');
    toggleBtn.textContent = t('hideColFilters');

    var clearBtn = document.createElement('button');
    clearBtn.type = 'button';
    clearBtn.className = 'ols-search-btn';
    clearBtn.textContent = t('clear');
    clearBtn.hidden = true;

    var meta = document.createElement('span');
    meta.className = 'ols-search-meta';

    toolbar.appendChild(quickInput);
    toolbar.appendChild(toggleBtn);
    toolbar.appendChild(clearBtn);
    toolbar.appendChild(meta);
    anchor.parentNode.insertBefore(toolbar, anchor);

    var filterRow = document.createElement('tr');
    filterRow.className = 'ols-col-filter';
    filterRow.addEventListener('click', STOP);
    filterRow.addEventListener('dblclick', STOP);

    var colInputs = [];
    var colOffset = 0;
    for (var i = 0; i < headerRow.cells.length; i++) {
      var hc = headerRow.cells[i];
      var span = hc.colSpan || 1;
      var td = document.createElement('th');
      if (span > 1) td.colSpan = span;
      var isCheckboxCol = hc.classList.contains('hover') || (hc.querySelector('input[type="checkbox"]') && cleanLabel(hc) === '');
      if (!isCheckboxCol) {
        var label = cleanLabel(hc);
        var inp = document.createElement('input');
        inp.type = 'search';
        inp.placeholder = label ? t('filterCol', { col: label }) : t('filterPlaceholder');
        inp.setAttribute('aria-label', label ? t('filterCol', { col: label }) : t('filterPlaceholder'));
        inp.dataset.col = String(colOffset);
        inp.addEventListener('click', STOP);
        inp.addEventListener('dblclick', STOP);
        td.appendChild(inp);
        colInputs.push({ col: colOffset, input: inp });
      }
      filterRow.appendChild(td);
      colOffset += span;
    }
    thead.appendChild(filterRow);

    var idx = null;
    var raf = 0;
    var timer = 0;

    function updateMeta(shown, total, active) {
      if (active) {
        meta.textContent = t('rowsFiltered', { shown: shown, total: total });
        meta.classList.add('is-filtered');
        clearBtn.hidden = false;
      } else {
        meta.textContent = t('rows', { n: total });
        meta.classList.remove('is-filtered');
        clearBtn.hidden = true;
      }
    }

    function runFilter() {
      raf = 0;
      if (!idx || idx.totalRows !== tbody.rows.length) {
        idx = buildColumnIndex(headerRow, tbody, isCheckable);
      }
      var globalQ = quickInput.value.trim().toLowerCase();
      var activeCols = [];
      for (var c = 0; c < colInputs.length; c++) {
        var entry = colInputs[c];
        var v = entry.input.value.trim().toLowerCase();
        if (v.length > 0) {
          activeCols.push({ col: entry.col, q: v });
          entry.input.classList.add('is-active');
        } else {
          entry.input.classList.remove('is-active');
        }
      }
      var hasFilter = globalQ.length > 0 || activeCols.length > 0;
      var rows = idx.rows;
      var cells = idx.cells;
      var all = idx.all;
      var vis = idx.vis;
      var shown = 0;
      var n = rows.length;
      var acLen = activeCols.length;
      for (var r = 0; r < n; r++) {
        var match = true;
        if (hasFilter) {
          if (globalQ.length > 0 && all[r].indexOf(globalQ) === -1) {
            match = false;
          } else if (acLen > 0) {
            var rCells = cells[r];
            for (var k = 0; k < acLen; k++) {
              var f = activeCols[k];
              if (rCells[f.col].indexOf(f.q) === -1) {
                match = false;
                break;
              }
            }
          }
        }
        var nextV = match ? 1 : 0;
        if (vis[r] !== nextV) {
          vis[r] = nextV;
          rows[r].classList.toggle('ols-row-hidden', !match);
        }
        if (match) shown++;
      }
      updateMeta(shown, n, hasFilter);
    }

    function schedule() {
      var count = tbody.rows.length;
      var wait = count > 1500 ? 120 : count > 300 ? 60 : 0;
      if (timer) clearTimeout(timer);
      if (wait === 0) {
        if (!raf) raf = requestAnimationFrame(runFilter);
      } else {
        timer = setTimeout(function () {
          timer = 0;
          if (!raf) raf = requestAnimationFrame(runFilter);
        }, wait);
      }
    }

    function clearAll() {
      quickInput.value = '';
      for (var c = 0; c < colInputs.length; c++) colInputs[c].input.value = '';
      schedule();
    }

    function onKey(e) {
      if (e.key === 'Escape' && e.target.value) {
        e.preventDefault();
        e.stopPropagation();
        e.target.value = '';
        schedule();
      }
    }

    quickInput.addEventListener('input', schedule);
    quickInput.addEventListener('keydown', onKey);
    for (var j = 0; j < colInputs.length; j++) {
      colInputs[j].input.addEventListener('input', schedule);
      colInputs[j].input.addEventListener('keydown', onKey);
    }
    clearBtn.addEventListener('click', clearAll);
    toggleBtn.addEventListener('click', function () {
      var hide = !filterRow.classList.contains('is-hidden');
      filterRow.classList.toggle('is-hidden', hide);
      toggleBtn.setAttribute('aria-pressed', hide ? 'false' : 'true');
      toggleBtn.textContent = hide ? t('showColFilters') : t('hideColFilters');
    });

    // Show initial row count without scanning cell text (lazy index builds on first keystroke).
    var initial = 0;
    for (var x = 0; x < tbody.rows.length; x++) {
      if (!isSummaryRow(tbody.rows[x], isCheckable)) initial++;
    }
    if (/[?&]select=/.test(window.location.search)) {
      meta.title = 'Filters visible rows on this page (Adminer paginates with LIMIT 50 by default). Use Search above to query all rows in the database.';
    }
    updateMeta(initial, initial, false);
  }

  var sidebarFilterInput = null;

  function enhanceSidebarTablesFilter() {
    var list = document.getElementById('tables');
    if (!list || list.dataset.olsFilter === '1') return;
    var items = list.querySelectorAll(':scope > li');
    if (items.length === 0) return;
    list.dataset.olsFilter = '1';

    // Clicking a table name opens View data directly; left icon link opens Show structure.
    var params = new URLSearchParams(window.location.search || '');
    var activeTable = currentTable(params);
    for (var s = 0; s < items.length; s++) {
      var li = items[s];
      var selLink = li.querySelector('a.select');
      var nameLink = li.querySelector('a.structure, a.view') || li.querySelector('a:last-of-type');
      if (selLink && nameLink && selLink !== nameLink) {
        var viewHref = selLink.getAttribute('href');
        var structHref = nameLink.getAttribute('href');
        if (viewHref && structHref) {
          nameLink.setAttribute('href', viewHref);
          nameLink.setAttribute('title', 'View data: ' + (nameLink.textContent || '').trim());
          selLink.setAttribute('href', structHref);
          selLink.setAttribute('title', 'Show structure');
          selLink.textContent = '';
          var sIcon = makeIcon('structure');
          if (sIcon) selLink.appendChild(sIcon);
        }
      }
      if (nameLink) {
        var nm = (nameLink.textContent || '').trim();
        var isCur = activeTable && nm === activeTable;
        nameLink.classList.toggle('active', Boolean(isCur));
        if (selLink) selLink.classList.remove('active');
      }
    }

    if (items.length < 2) return;

    var wrap = document.createElement('div');
    wrap.className = 'ols-sidebar-filter';
    wrap.addEventListener('click', STOP);

    var inp = document.createElement('input');
    inp.type = 'search';
    inp.placeholder = t('filterTables');
    inp.setAttribute('aria-label', t('filterTables'));
    sidebarFilterInput = inp;

    var countBadge = document.createElement('span');
    countBadge.className = 'ols-sb-count';
    countBadge.hidden = true;

    wrap.appendChild(inp);
    wrap.appendChild(countBadge);
    list.parentNode.insertBefore(wrap, list);

    var names = null;
    var vis = null;
    var raf = 0;

    function buildIndex() {
      var n = items.length;
      names = new Array(n);
      vis = new Uint8Array(n).fill(1);
      for (var i = 0; i < n; i++) {
        var links = items[i].querySelectorAll('a, span');
        var nameEl = links.length > 1 ? links[links.length - 1] : links[0];
        var label = (nameEl ? nameEl.textContent : items[i].textContent || '').trim();
        if (nameEl && !nameEl.getAttribute('title') && label) {
          nameEl.setAttribute('title', label);
        }
        names[i] = label.toLowerCase();
      }
    }

    function applyFilter() {
      raf = 0;
      if (!names) buildIndex();
      var q = inp.value.trim().toLowerCase();
      var active = q.length > 0;
      inp.classList.toggle('is-active', active);
      var shown = 0;
      var n = items.length;
      for (var i = 0; i < n; i++) {
        var match = !active || names[i].indexOf(q) !== -1;
        var nv = match ? 1 : 0;
        if (vis[i] !== nv) {
          vis[i] = nv;
          items[i].classList.toggle('ols-row-hidden', !match);
        }
        if (match) shown++;
      }
      if (active) {
        countBadge.textContent = shown + '/' + n;
        countBadge.hidden = false;
      } else {
        countBadge.hidden = true;
      }
    }

    inp.addEventListener('input', function () {
      if (!raf) raf = requestAnimationFrame(applyFilter);
    });
    inp.addEventListener('keydown', function (e) {
      if (e.key === 'Escape' && inp.value) {
        e.preventDefault();
        e.stopPropagation();
        inp.value = '';
        if (!raf) raf = requestAnimationFrame(applyFilter);
      }
    });
  }

  function compactDatabaseChrome() {
    var content = document.getElementById('content');
    if (!content) return;

    // 1. Merge #title + immediately following p.links into one sleek horizontal header row.
    var title = document.getElementById('title');
    if (title && !title.parentElement.classList.contains('ols-page-header')) {
      var links = null;
      var cursor = title.nextElementSibling;
      while (cursor && (cursor.id === 'ajaxstatus' || cursor.tagName === 'SCRIPT')) {
        cursor = cursor.nextElementSibling;
      }
      if (cursor && cursor.tagName === 'P' && cursor.classList.contains('links')) {
        links = cursor;
      }
      if (!links) {
        links = content.querySelector(':scope > p.links');
      }
      if (links) {
        var header = document.createElement('div');
        header.className = 'ols-page-header';
        content.insertBefore(header, title);
        header.appendChild(title);
        header.appendChild(links);
      }
    }

    // 2. Fold empty Routines/Events/Create links (no tables inside) into one slim footer strip.
    var mainDiv = null;
    for (var i = 0; i < content.children.length; i++) {
      var ch = content.children[i];
      if (ch.tagName === 'DIV' && ch.querySelector('.scrollable')) {
        mainDiv = ch;
        break;
      }
    }
    if (!mainDiv) return;

    var mainHeading = mainDiv.querySelector(':scope > h3');
    if (mainHeading) mainHeading.classList.add('ols-sr-only');

    var createItems = [];
    var createLinks = mainDiv.querySelector(':scope > p.links');
    if (createLinks) {
      var anchors = Array.prototype.slice.call(createLinks.querySelectorAll('a'));
      if (anchors.length > 0) {
        createItems.push({ label: '', links: anchors });
        createLinks.remove();
      }
    }

    var sibling = mainDiv.nextElementSibling;
    while (sibling) {
      var cur = sibling;
      sibling = sibling.nextElementSibling;
      if (cur.tagName !== 'DIV') continue;
      if (cur.querySelector('table')) continue;
      var h = cur.querySelector(':scope > h3');
      var p = cur.querySelector(':scope > p.links');
      if (h && p) {
        var sLinks = Array.prototype.slice.call(p.querySelectorAll('a'));
        if (sLinks.length > 0) {
          createItems.push({ label: (h.textContent || '').trim(), links: sLinks });
          cur.remove();
        }
      }
    }

    if (createItems.length > 0) {
      var bar = document.createElement('div');
      bar.className = 'ols-db-create-bar';
      for (var g = 0; g < createItems.length; g++) {
        if (g > 0) {
          var sep = document.createElement('span');
          sep.className = 'ols-create-sep';
          sep.textContent = '|';
          bar.appendChild(sep);
        }
        var group = createItems[g];
        if (group.label) {
          var lbl = document.createElement('span');
          lbl.className = 'ols-create-label';
          lbl.textContent = group.label + ':';
          bar.appendChild(lbl);
        }
        for (var a = 0; a < group.links.length; a++) {
          bar.appendChild(group.links[a]);
        }
      }
      mainDiv.appendChild(bar);
    }
  }

  function compactSelectBar() {
    var form = document.getElementById('form');
    if (!form || form.querySelector(':scope > .ols-select-bar')) return;
    var fieldsets = [];
    for (var i = 0; i < form.children.length; i++) {
      var ch = form.children[i];
      if (ch.tagName === 'FIELDSET') {
        fieldsets.push(ch);
      } else if (ch.classList && ch.classList.contains('scrollable')) {
        break;
      } else if (ch.tagName === 'P' && fieldsets.length > 0) {
        break;
      }
    }
    if (fieldsets.length < 2) return;
    var bar = document.createElement('div');
    bar.className = 'ols-select-bar';
    form.insertBefore(bar, fieldsets[0]);
    for (var f = 0; f < fieldsets.length; f++) {
      bar.appendChild(fieldsets[f]);
    }
    var limitInput = bar.querySelector('input[name="limit"]');
    if (limitInput) {
      limitInput.setAttribute('min', '1');
      limitInput.setAttribute('max', '10000');
      limitInput.setAttribute('maxlength', '5');
      limitInput.setAttribute('title', 'Max safe value: 10000 rows per page');
    }
  }

  function colWidthStorageKey() {
    var params = new URLSearchParams(window.location.search || '');
    var db = params.get('db') || params.get('ns') || '';
    var target = params.get('select') || params.get('table') || (params.has('sql') ? '__sql__' : '__db__');
    return 'ols.colw2.' + db + '.' + target;
  }

  function loadSavedWidths(key) {
    try {
      var raw = window.localStorage.getItem(key);
      if (!raw) return null;
      var parsed = JSON.parse(raw);
      return parsed && typeof parsed === 'object' ? parsed : null;
    } catch (_e) {
      return null;
    }
  }

  function saveWidths(key, map) {
    try {
      if (!map || Object.keys(map).length === 0) {
        window.localStorage.removeItem(key);
      } else {
        window.localStorage.setItem(key, JSON.stringify(map));
      }
    } catch (_e) {
      // ignore storage quota / privacy mode errors
    }
  }

  function enableResizableColumns(table) {
    if (table.dataset.olsResize === '1') return;
    if (table.classList.contains('layout')) return;
    var thead = table.tHead;
    var tbody = table.tBodies && table.tBodies[0];
    if (!thead || !tbody || thead.rows.length === 0) return;
    if (isEditableTable(table, tbody)) return;
    var headerRow = thead.rows[0];
    if (!headerRow || headerRow.cells.length < 2) return;
    table.dataset.olsResize = '1';
    table.classList.add('ols-resizable');

    // Add a seamless trailing filler column only when the table is narrower than its container
    // so narrow tables keep crisp max-content data columns while header, filter bar, zebra stripes,
    // borders, and hover fill the full card width without adding empty scroll space to wide tables.
    var hostScroller = table.parentElement && table.parentElement.classList.contains('scrollable')
      ? table.parentElement
      : null;
    if (hostScroller && !headerRow.querySelector(':scope > .ols-filler')) {
      table.style.width = 'max-content';
      var needsFiller = table.offsetWidth < hostScroller.clientWidth - 2;
      table.style.width = '';
      if (needsFiller) {
        for (var hr = 0; hr < thead.rows.length; hr++) {
          var fth = document.createElement('th');
          fth.className = 'ols-filler';
          fth.setAttribute('aria-hidden', 'true');
          thead.rows[hr].appendChild(fth);
        }
        for (var br = 0; br < tbody.rows.length; br++) {
          var ftd = document.createElement('td');
          ftd.className = 'ols-filler';
          ftd.setAttribute('aria-hidden', 'true');
          tbody.rows[br].appendChild(ftd);
        }
      }
    }

    var storageKey = colWidthStorageKey();
    var cols = [];
    var cells = headerRow.cells;

    function ensureColGroup() {
      var existing = table.querySelector(':scope > colgroup');
      if (existing && cols.length > 0) return;
      if (existing) existing.remove();
      var cg = document.createElement('colgroup');
      cols = [];
      for (var c = 0; c < cells.length; c++) {
        var isFiller = cells[c].classList.contains('ols-filler');
        var span = cells[c].colSpan || 1;
        for (var s = 0; s < span; s++) {
          var col = document.createElement('col');
          if (isFiller) col.className = 'ols-filler-col';
          cg.appendChild(col);
          cols.push(col);
        }
      }
      table.insertBefore(cg, table.firstChild);
    }

    function snapshotWidths() {
      ensureColGroup();
      var total = 0;
      var colIdx = 0;
      for (var c = 0; c < cells.length; c++) {
        var isFiller = cells[c].classList.contains('ols-filler');
        var span = cells[c].colSpan || 1;
        if (isFiller) {
          for (var sf = 0; sf < span; sf++) {
            cols[colIdx].style.width = '';
            colIdx++;
          }
          continue;
        }
        var w = Math.max(44, Math.round(cells[c].getBoundingClientRect().width));
        var per = Math.round(w / span);
        for (var s = 0; s < span; s++) {
          cols[colIdx].style.width = per + 'px';
          total += per;
          colIdx++;
        }
      }
      table.classList.add('ols-cols-fixed');
      var scroller = table.parentElement && table.parentElement.classList.contains('scrollable')
        ? table.parentElement.clientWidth
        : 0;
      var hideFiller = scroller > 0 && total >= scroller - 2;
      table.classList.toggle('ols-filler-hidden', hideFiller);
      table.style.width = (hideFiller ? total : Math.max(scroller, total)) + 'px';
    }

    function updateTotalWidth() {
      var total = 0;
      for (var i = 0; i < cols.length; i++) {
        if (cols[i].classList.contains('ols-filler-col')) continue;
        total += parseFloat(cols[i].style.width) || 0;
      }
      var scroller = table.parentElement && table.parentElement.classList.contains('scrollable')
        ? table.parentElement.clientWidth
        : 0;
      if (total > 0) {
        var rounded = Math.round(total);
        var hideFiller = scroller > 0 && rounded >= scroller - 2;
        table.classList.toggle('ols-filler-hidden', hideFiller);
        table.style.width = (hideFiller ? rounded : Math.max(scroller, rounded)) + 'px';
      }
    }

    function resetAll() {
      saveWidths(storageKey, null);
      table.classList.remove('ols-cols-fixed', 'ols-filler-hidden');
      table.style.width = '';
      var cg = table.querySelector(':scope > colgroup');
      if (cg) cg.remove();
      cols = [];
    }

    function currentMap() {
      var map = {};
      var idx = 0;
      for (var c = 0; c < cells.length; c++) {
        var span = cells[c].colSpan || 1;
        var lbl = cleanLabel(cells[c]);
        if (lbl && cols[idx]) {
          var w = parseFloat(cols[idx].style.width);
          if (w > 0) map[lbl] = Math.round(w);
        }
        idx += span;
      }
      return map;
    }

    // Restore saved widths on reload if present.
    var saved = loadSavedWidths(storageKey);
    if (saved) {
      var hasMatch = false;
      for (var r = 0; r < cells.length; r++) {
        var lbl0 = cleanLabel(cells[r]);
        if (lbl0 && typeof saved[lbl0] === 'number') {
          hasMatch = true;
          break;
        }
      }
      if (hasMatch) {
        snapshotWidths();
        var colIdx = 0;
        for (var r2 = 0; r2 < cells.length; r2++) {
          var span2 = cells[r2].colSpan || 1;
          var lbl2 = cleanLabel(cells[r2]);
          if (lbl2 && typeof saved[lbl2] === 'number' && span2 === 1) {
            cols[colIdx].style.width = Math.max(44, Math.min(1600, saved[lbl2])) + 'px';
          }
          colIdx += span2;
        }
        updateTotalWidth();
      }
    }

    var dragMoved = false;
    var suppressClick = function (ev) {
      if (dragMoved) {
        ev.preventDefault();
        ev.stopPropagation();
        dragMoved = false;
      }
    };
    headerRow.addEventListener('click', suppressClick, true);

    var runningIdx = 0;
    for (var i = 0; i < cells.length; i++) {
      var cell = cells[i];
      var span = cell.colSpan || 1;
      var colStart = runningIdx;
      runningIdx += span;
      if (span !== 1) continue;
      if (cell.classList.contains('ols-filler')) continue;
      var isChk = cell.classList.contains('hover') || (cell.querySelector('input[type="checkbox"]') && cleanLabel(cell) === '');
      if (isChk) continue;

      (function (hc, cIdx) {
        var handle = document.createElement('span');
        handle.className = 'ols-col-resizer';
        handle.title = t('resizeTip');
        handle.addEventListener('click', STOP);
        handle.addEventListener('dblclick', function (e) {
          e.preventDefault();
          e.stopPropagation();
          resetAll();
        });
        handle.addEventListener('mousedown', function (e) {
          if (e.button !== 0) return;
          e.preventDefault();
          e.stopPropagation();
          if (!table.classList.contains('ols-cols-fixed')) snapshotWidths();
          var col = cols[cIdx];
          if (!col) return;
          var startX = e.clientX;
          var startW = parseFloat(col.style.width) || hc.getBoundingClientRect().width;
          var raf = 0;
          var nextW = startW;
          dragMoved = false;
          handle.classList.add('is-dragging');
          document.body.classList.add('ols-resizing');

          function apply() {
            raf = 0;
            col.style.width = Math.round(nextW) + 'px';
            updateTotalWidth();
          }

          function onMove(mv) {
            var dx = (mv.clientX - startX) * (isRtl ? -1 : 1);
            if (Math.abs(dx) > 2) dragMoved = true;
            nextW = Math.max(44, Math.min(1600, startW + dx));
            if (!raf) raf = requestAnimationFrame(apply);
          }

          function onUp() {
            document.removeEventListener('mousemove', onMove);
            document.removeEventListener('mouseup', onUp);
            handle.classList.remove('is-dragging');
            document.body.classList.remove('ols-resizing');
            if (raf) {
              cancelAnimationFrame(raf);
              apply();
            }
            if (dragMoved) {
              saveWidths(storageKey, currentMap());
              setTimeout(function () { dragMoved = false; }, 0);
            }
          }

          document.addEventListener('mousemove', onMove);
          document.addEventListener('mouseup', onUp);
        });
        hc.appendChild(handle);
      })(cell, colStart);
    }
  }

  function showAnimatedModal(backdrop) {
    document.body.appendChild(backdrop);
    requestAnimationFrame(function () {
      requestAnimationFrame(function () {
        if (backdrop.dataset.olsClosing !== '1') {
          backdrop.classList.add('is-open');
        }
      });
    });
  }

  function hideAnimatedModal(backdrop, onDone) {
    if (backdrop.dataset.olsClosing === '1') return;
    backdrop.dataset.olsClosing = '1';
    backdrop.classList.remove('is-open');
    backdrop.classList.add('is-closing');
    var reduce = window.matchMedia && window.matchMedia('(prefers-reduced-motion: reduce)').matches;
    var finish = function () {
      backdrop.remove();
      if (onDone) onDone();
    };
    if (reduce) {
      finish();
    } else {
      setTimeout(finish, 160);
    }
  }

  function openRowEditModal(href) {
    var targetUrl = null;
    try {
      targetUrl = new URL(href, window.location.href);
      if (targetUrl.origin !== window.location.origin) {
        window.location.href = href;
        return;
      }
    } catch (_e) {
      window.location.href = href;
      return;
    }

    var params = new URLSearchParams(window.location.search || '');
    var tbl = currentTable(params);

    var backdrop = document.createElement('div');
    backdrop.className = 'ols-modal-backdrop';

    var modal = document.createElement('div');
    modal.className = 'ols-modal is-wide';
    modal.setAttribute('role', 'dialog');
    modal.setAttribute('aria-modal', 'true');
    modal.setAttribute('aria-label', tbl ? 'Edit row in ' + tbl : 'Edit row');

    var head = document.createElement('div');
    head.className = 'ols-modal-head';
    var editIcon = makeIcon('edit');
    if (editIcon) head.appendChild(editIcon);
    var headText = document.createElement('div');
    var title = document.createElement('h3');
    title.className = 'ols-modal-title';
    title.textContent = tbl ? t('editTitle', { table: tbl }) : t('editRow');
    var sub = document.createElement('p');
    sub.className = 'ols-modal-sub';
    sub.textContent = t('editSub');
    headText.appendChild(title);
    headText.appendChild(sub);
    var closeBtn = document.createElement('button');
    closeBtn.type = 'button';
    closeBtn.className = 'ols-modal-close';
    closeBtn.setAttribute('aria-label', 'Close');
    var xIconTop = makeIcon('x');
    if (xIconTop) closeBtn.appendChild(xIconTop);
    head.appendChild(headText);
    head.appendChild(closeBtn);

    var body = document.createElement('div');
    body.className = 'ols-modal-body';
    var loading = document.createElement('div');
    loading.className = 'ols-modal-status';
    loading.textContent = t('loadingRow');
    body.appendChild(loading);

    var foot = document.createElement('div');
    foot.className = 'ols-modal-foot';
    var footLeft = document.createElement('div');
    footLeft.className = 'ols-modal-foot-left';
    var fullLink = document.createElement('button');
    fullLink.type = 'button';
    fullLink.className = 'ols-modal-link';
    fullLink.textContent = t('openFullPage');
    fullLink.addEventListener('click', function () {
      window.location.href = targetUrl.href;
    });
    var cancelBtn = document.createElement('button');
    cancelBtn.type = 'button';
    var xIconFoot = makeIcon('x');
    if (xIconFoot) cancelBtn.appendChild(xIconFoot);
    cancelBtn.appendChild(document.createTextNode(t('cancel')));
    var saveBtn = document.createElement('button');
    saveBtn.type = 'button';
    saveBtn.className = 'ols-btn-save';
    saveBtn.disabled = true;
    var sIcon = makeIcon('save');
    if (sIcon) saveBtn.appendChild(sIcon);
    saveBtn.appendChild(document.createTextNode(t('save')));

    foot.appendChild(footLeft);
    foot.appendChild(fullLink);
    foot.appendChild(cancelBtn);
    foot.appendChild(saveBtn);

    modal.appendChild(head);
    modal.appendChild(body);
    modal.appendChild(foot);
    backdrop.appendChild(modal);
    showAnimatedModal(backdrop);

    var closed = false;
    var adoptedForm = null;
    var postUrl = targetUrl.href;

    var closeModal = function (onDone) {
      if (closed) return;
      closed = true;
      document.removeEventListener('keydown', onKey, true);
      hideAnimatedModal(backdrop, onDone);
    };
    var onKey = function (ke) {
      if (ke.key === 'Escape') {
        ke.preventDefault();
        ke.stopPropagation();
        closeModal();
      } else if ((ke.key === 's' || ke.key === 'S') && (ke.ctrlKey || ke.metaKey) && adoptedForm && !saveBtn.disabled) {
        ke.preventDefault();
        ke.stopPropagation();
        submitAction(null);
      }
    };
    closeBtn.addEventListener('click', function () { closeModal(); });
    cancelBtn.addEventListener('click', function () { closeModal(); });
    backdrop.addEventListener('click', function (be) {
      if (be.target === backdrop) closeModal();
    });
    document.addEventListener('keydown', onKey, true);

    var showError = function (nodeOrMsg) {
      var oldErr = body.querySelector(':scope > .error');
      if (oldErr) oldErr.remove();
      var el;
      if (typeof nodeOrMsg === 'string') {
        el = document.createElement('p');
        el.className = 'error';
        el.textContent = nodeOrMsg;
      } else {
        el = document.importNode(nodeOrMsg, true);
      }
      body.insertBefore(el, body.firstChild);
      body.scrollTop = 0;
    };

    var submitAction = function (extraPair) {
      if (!adoptedForm) return;
      var fd = new FormData(adoptedForm);
      if (extraPair) fd.append(extraPair[0], extraPair[1]);
      saveBtn.disabled = true;
      cancelBtn.disabled = true;
      var origLabel = saveBtn.lastChild;
      var prevText = origLabel ? origLabel.textContent : 'Save';
      if (origLabel) origLabel.textContent = extraPair && extraPair[0] === 'delete' ? 'Deleting…' : 'Saving…';

      fetch(postUrl, {
        method: 'POST',
        credentials: 'same-origin',
        body: fd
      }).then(function (res) {
        return res.text().then(function (html) { return { ok: res.ok, html: html }; });
      }).then(function (out) {
        if (closed) return;
        var doc = new DOMParser().parseFromString(out.html, 'text/html');
        var err = doc.querySelector('#content .error');
        if (err || !out.ok) {
          showError(err || 'Could not save changes. Please review the values and try again.');
          saveBtn.disabled = false;
          cancelBtn.disabled = false;
          if (origLabel) origLabel.textContent = prevText;
          return;
        }
        closeModal();
        window.location.reload();
      }).catch(function () {
        if (closed) return;
        showError('Network error while saving row. Please try again.');
        saveBtn.disabled = false;
        cancelBtn.disabled = false;
        if (origLabel) origLabel.textContent = prevText;
      });
    };

    saveBtn.addEventListener('click', function () { submitAction(null); });

    fetch(targetUrl.href, { credentials: 'same-origin' })
      .then(function (res) {
        if (!res.ok) throw new Error('HTTP ' + res.status);
        return res.text();
      })
      .then(function (html) {
        if (closed) return;
        var doc = new DOMParser().parseFromString(html, 'text/html');
        var remoteForm = doc.querySelector('#content form#form') || doc.querySelector('#form');
        if (!remoteForm || !remoteForm.querySelector('table.layout')) {
          closeModal();
          window.location.href = targetUrl.href;
          return;
        }
        var scripts = remoteForm.querySelectorAll('script');
        for (var s = 0; s < scripts.length; s++) scripts[s].remove();
        var rawAction = remoteForm.getAttribute('action');
        if (rawAction) {
          try { postUrl = new URL(rawAction, targetUrl.href).href; } catch (_e) { /* keep targetUrl */ }
        }
        var remoteDel = remoteForm.querySelector('input[type="submit"][name="delete"]');
        adoptedForm = document.importNode(remoteForm, true);
        adoptedForm.classList.add('ols-edit-form');
        adoptedForm.addEventListener('submit', function (se) {
          se.preventDefault();
          submitAction(null);
        });
        body.replaceChildren(adoptedForm);
        saveBtn.disabled = false;

        if (remoteDel) {
          var delBtn = document.createElement('button');
          delBtn.type = 'button';
          delBtn.className = 'ols-btn-discard';
          var tIcon = makeIcon('trash');
          if (tIcon) delBtn.appendChild(tIcon);
          delBtn.appendChild(document.createTextNode(t('del')));
          delBtn.addEventListener('click', function () {
            if (!window.confirm(t('confirmDelete'))) return;
            submitAction(['delete', remoteDel.getAttribute('value') || 'Delete']);
          });
          footLeft.appendChild(delBtn);
        }

        var firstInput = adoptedForm.querySelector('table.layout input:not([type="hidden"]):not([disabled]), table.layout textarea:not([disabled]), table.layout select:not([disabled])');
        if (firstInput && firstInput.focus) firstInput.focus();
      })
      .catch(function () {
        if (closed) return;
        closeModal();
        window.location.href = targetUrl.href;
      });
  }

  function enhanceRowEditLinks() {
    var links = document.querySelectorAll('#content table tbody a.edit');
    for (var i = 0; i < links.length; i++) {
      var a = links[i];
      if (a.dataset.olsIcon === '1') continue;
      var icon = makeIcon('edit');
      if (!icon) continue;
      var label = (a.textContent || '').trim() || 'Edit';
      a.dataset.olsIcon = '1';
      if (!a.getAttribute('title')) a.setAttribute('title', label + ' row');
      if (!a.getAttribute('aria-label')) a.setAttribute('aria-label', label + ' row');
      a.textContent = '';
      a.appendChild(icon);
      if (/[?&]select=/.test(window.location.search || '')) {
        a.addEventListener('click', function (e) {
          if (e.button !== 0 || e.ctrlKey || e.metaKey || e.shiftKey || e.altKey) return;
          e.preventDefault();
          e.stopPropagation();
          openRowEditModal(this.href);
        });
      }
    }

    // Also open the same modal when exactly 1 row is checked and footer "Edit" is clicked.
    var footerEdit = document.querySelector('.footer input[type="submit"][name="edit"]');
    if (footerEdit && footerEdit.dataset.olsModal !== '1' && /[?&]select=/.test(window.location.search || '')) {
      footerEdit.dataset.olsModal = '1';
      footerEdit.addEventListener('click', function (e) {
        var checked = document.querySelectorAll('#content table tbody input[name="check[]"]:checked');
        if (checked.length !== 1) return;
        var row = checked[0].closest('tr');
        var rowEdit = row ? row.querySelector('a.edit') : null;
        if (!rowEdit) return;
        e.preventDefault();
        e.stopPropagation();
        openRowEditModal(rowEdit.href);
      });
    }
  }

  function enhanceInlineSqlBar() {
    if (!/[?&]select=/.test(window.location.search || '')) return;
    var codes = document.querySelectorAll('#content p > code.sql');
    for (var i = 0; i < codes.length; i++) {
      var code = codes[i];
      var p = code.parentElement;
      if (!p || p.dataset.olsInlineSql === '1') continue;
      var editLink = p.querySelector('a[href*="sql="]');
      if (!editLink) continue;
      p.dataset.olsInlineSql = '1';
      if (!editLink.querySelector('svg')) {
        var editIcon = makeIcon('edit');
        if (editIcon) {
          editLink.setAttribute('title', t('editSql'));
          editLink.setAttribute('aria-label', t('editSql'));
          editLink.textContent = '';
          editLink.appendChild(editIcon);
        }
      }

      (function (bar, sqlCode, link) {
        var openEditor = function (e) {
          if (e) {
            e.preventDefault();
            e.stopPropagation();
          }
          if (bar.nextElementSibling && bar.nextElementSibling.classList.contains('ols-inline-sql')) {
            return;
          }
          var params = new URLSearchParams(window.location.search || '');
          var base = buildBaseParams(params);
          var tbl = currentTable(params);
          var qs = base.toString();
          var actionUrl = '?' + qs + (qs ? '&' : '') + 'sql=' + (tbl ? '&ols_table=' + encodeURIComponent(tbl) : '');
          // Never embed raw SQL query text (may contain passwords/secrets) inside href previews or history.
          var fullUrl = actionUrl;

          var form = document.createElement('form');
          form.className = 'ols-inline-sql';
          form.method = 'post';
          form.action = actionUrl;

          var leadIcon = makeIcon('terminal');
          if (leadIcon) {
            leadIcon.classList.add('ols-inline-sql-lead');
            form.appendChild(leadIcon);
          }

          var ta = document.createElement('textarea');
          ta.name = 'query';
          ta.rows = 1;
          ta.value = (sqlCode.textContent || '').trim();
          ta.setAttribute('aria-label', 'Edit SQL query');
          ta.title = 'Ctrl+Enter to run · Escape to cancel';

          var autoGrow = function () {
            ta.style.height = '30px';
            if (ta.scrollHeight > 30) {
              ta.style.height = Math.min(180, ta.scrollHeight) + 'px';
            }
          };
          ta.addEventListener('input', autoGrow);

          var tokenEl = document.querySelector('input[name="token"]');
          if (tokenEl && tokenEl.value) {
            var tok = document.createElement('input');
            tok.type = 'hidden';
            tok.name = 'token';
            tok.value = tokenEl.value;
            form.appendChild(tok);
          }

          var actions = document.createElement('div');
          actions.className = 'ols-inline-sql-actions';

          var runBtn = document.createElement('button');
          runBtn.type = 'submit';
          runBtn.title = t('runTitle');
          var runIcon = makeIcon('play');
          if (runIcon) runBtn.appendChild(runIcon);
          runBtn.appendChild(document.createTextNode(t('run')));

          var cancelBtn = document.createElement('button');
          cancelBtn.type = 'button';
          cancelBtn.title = t('cancel') + ' (Esc)';
          var cancelIcon = makeIcon('x');
          if (cancelIcon) cancelBtn.appendChild(cancelIcon);
          cancelBtn.appendChild(document.createTextNode(t('cancel')));

          var tabLink = document.createElement('a');
          tabLink.href = fullUrl;
          tabLink.title = t('queryTitle');
          var tabIcon = makeIcon('terminal');
          if (tabIcon) tabLink.appendChild(tabIcon);
          tabLink.appendChild(document.createTextNode(t('queryTab')));

          var closeEditor = function () {
            form.remove();
            bar.hidden = false;
          };

          cancelBtn.addEventListener('click', closeEditor);
          ta.addEventListener('keydown', function (ke) {
            if (ke.key === 'Escape') {
              ke.preventDefault();
              ke.stopPropagation();
              closeEditor();
            } else if (ke.key === 'Enter' && (ke.ctrlKey || ke.metaKey)) {
              ke.preventDefault();
              ke.stopPropagation();
              runBtn.click();
            }
          });

          actions.appendChild(runBtn);
          actions.appendChild(cancelBtn);
          actions.appendChild(tabLink);
          form.appendChild(ta);
          form.appendChild(actions);

          bar.hidden = true;
          bar.parentNode.insertBefore(form, bar.nextSibling);
          autoGrow();
          ta.focus();
          ta.setSelectionRange(ta.value.length, ta.value.length);
        };

        link.addEventListener('click', openEditor);
        sqlCode.addEventListener('dblclick', openEditor);
      })(p, code, editLink);
    }
  }

  function enableDoubleClickEdit(table) {
    if (table.dataset.olsDblEdit === '1') return;
    if (!/[?&]select=/.test(window.location.search || '')) return;
    var tbody = table.tBodies && table.tBodies[0];
    if (!tbody || isEditableTable(table, tbody)) return;
    table.dataset.olsDblEdit = '1';

    var activeEdit = null;
    var pendingEdit = null;
    var modalOpen = false;

    function editorInside(td) {
      return td.querySelector('input:not([type="hidden"]), textarea, select');
    }

    function readEditorValue(ed) {
      if (!ed) return '';
      if (ed.type === 'checkbox') return ed.checked ? 'true' : 'false';
      return typeof ed.value === 'string' ? ed.value : '';
    }

    function columnLabelFor(td) {
      var thead = table.tHead;
      if (!thead || !thead.rows || thead.rows.length === 0) return '';
      var hr = thead.rows[0];
      var cell = hr.cells && hr.cells[td.cellIndex];
      return cleanLabel(cell);
    }

    function formatCompareValue(raw) {
      if (raw === null || raw === undefined || raw === '') {
        return { text: t('empty'), empty: true, meta: '' };
      }
      var s = String(raw);
      var trimmed = s.trim();
      var isJson = false;
      if (trimmed.length > 1 && s.length <= 200000 && ((trimmed[0] === '{' && trimmed[trimmed.length - 1] === '}') || (trimmed[0] === '[' && trimmed[trimmed.length - 1] === ']'))) {
        try {
          var parsed = JSON.parse(trimmed);
          s = JSON.stringify(parsed, null, 2);
          isJson = true;
        } catch (_e) {
          // leave raw string as-is
        }
      }
      var parts = [];
      if (isJson) parts.push('JSON');
      if (s.length > 80 || isJson) parts.push(s.length.toLocaleString() + ' chars');
      return { text: s, empty: false, meta: parts.join(' · ') };
    }

    function hasUnsavedChange() {
      if (!activeEdit || activeEdit.initVal === null) return false;
      var ed = editorInside(activeEdit.td);
      if (!ed) return false;
      return readEditorValue(ed) !== activeEdit.initVal;
    }

    function openUnsavedModal(editState, currentVal, onDiscard, onSave) {
      if (modalOpen) return;
      modalOpen = true;

      var prevFmt = formatCompareValue(editState.initVal);
      var nextFmt = formatCompareValue(currentVal);
      var isLong = prevFmt.text.length > 60 || nextFmt.text.length > 60 || prevFmt.text.indexOf('\n') !== -1 || nextFmt.text.indexOf('\n') !== -1;

      var backdrop = document.createElement('div');
      backdrop.className = 'ols-modal-backdrop';

      var modal = document.createElement('div');
      modal.className = 'ols-modal' + (isLong ? ' is-wide' : '');
      modal.setAttribute('role', 'dialog');
      modal.setAttribute('aria-modal', 'true');
      modal.setAttribute('aria-label', 'Unsaved changes');

      var head = document.createElement('div');
      head.className = 'ols-modal-head';
      var warnIcon = makeIcon('edit');
      if (warnIcon) head.appendChild(warnIcon);
      var headText = document.createElement('div');
      var title = document.createElement('h3');
      title.className = 'ols-modal-title';
      title.textContent = t('unsavedChanges');
      var sub = document.createElement('p');
      sub.className = 'ols-modal-sub';
      sub.textContent = editState.colName
        ? t('unsavedSub', { col: editState.colName })
        : t('unsavedSubGeneric');
      headText.appendChild(title);
      headText.appendChild(sub);
      head.appendChild(headText);

      var body = document.createElement('div');
      body.className = 'ols-modal-body';
      var grid = document.createElement('div');
      grid.className = 'ols-diff-grid';

      var makePane = function (label, cls, fmt) {
        var pane = document.createElement('div');
        pane.className = 'ols-diff-pane ' + cls;
        var ph = document.createElement('div');
        ph.className = 'ols-diff-head';
        var pl = document.createElement('span');
        pl.textContent = label;
        ph.appendChild(pl);
        if (fmt.meta) {
          var pm = document.createElement('span');
          pm.className = 'ols-diff-meta';
          pm.textContent = fmt.meta;
          ph.appendChild(pm);
        }
        var pre = document.createElement('pre');
        pre.className = 'ols-diff-pre' + (fmt.empty ? ' is-empty' : '');
        pre.textContent = fmt.text;
        pane.appendChild(ph);
        pane.appendChild(pre);
        return pane;
      };

      grid.appendChild(makePane(t('previous'), 'is-prev', prevFmt));
      grid.appendChild(makePane(t('yourEdit'), 'is-next', nextFmt));
      body.appendChild(grid);

      var foot = document.createElement('div');
      foot.className = 'ols-modal-foot';

      var keepBtn = document.createElement('button');
      keepBtn.type = 'button';
      var keepIcon = makeIcon('x');
      if (keepIcon) keepBtn.appendChild(keepIcon);
      keepBtn.appendChild(document.createTextNode(t('keepEditing')));

      var discardBtn = document.createElement('button');
      discardBtn.type = 'button';
      discardBtn.className = 'ols-btn-discard';
      var trashIcon = makeIcon('trash');
      if (trashIcon) discardBtn.appendChild(trashIcon);
      discardBtn.appendChild(document.createTextNode(t('discard')));

      var saveBtn = document.createElement('button');
      saveBtn.type = 'button';
      saveBtn.className = 'ols-btn-save';
      var saveIcon = makeIcon('save');
      if (saveIcon) saveBtn.appendChild(saveIcon);
      saveBtn.appendChild(document.createTextNode(t('save')));

      var closeModal = function (refocus, onDone) {
        if (backdrop.dataset.olsClosing === '1') return;
        document.removeEventListener('keydown', onModalKey, true);
        hideAnimatedModal(backdrop, function () {
          modalOpen = false;
          if (refocus && activeEdit && activeEdit.td.isConnected) {
            var ed = editorInside(activeEdit.td);
            if (ed && ed.focus) ed.focus();
          }
          if (onDone) onDone();
        });
      };

      var onModalKey = function (ke) {
        if (ke.key === 'Escape') {
          ke.preventDefault();
          ke.stopPropagation();
          closeModal(true);
        } else if ((ke.key === 's' || ke.key === 'S') && (ke.ctrlKey || ke.metaKey)) {
          ke.preventDefault();
          ke.stopPropagation();
          closeModal(false);
          onSave();
        } else if (ke.key === 'Enter' && (ke.ctrlKey || ke.metaKey)) {
          ke.preventDefault();
          ke.stopPropagation();
          closeModal(false);
          onSave();
        }
      };

      keepBtn.addEventListener('click', function () { closeModal(true); });
      discardBtn.addEventListener('click', function () {
        closeModal(false, onDiscard);
      });
      saveBtn.addEventListener('click', function () {
        closeModal(false);
        onSave();
      });
      backdrop.addEventListener('click', function (be) {
        if (be.target === backdrop) closeModal(true);
      });
      document.addEventListener('keydown', onModalKey, true);

      foot.appendChild(keepBtn);
      foot.appendChild(discardBtn);
      foot.appendChild(saveBtn);
      modal.appendChild(head);
      modal.appendChild(body);
      modal.appendChild(foot);
      backdrop.appendChild(modal);
      showAnimatedModal(backdrop);
      saveBtn.focus();
    }

    function triggerNativeSave() {
      var saveBtn = document.getElementById('save');
      if (saveBtn) {
        saveBtn.disabled = false;
        saveBtn.click();
      }
    }

    function discardActiveEdit() {
      if (!activeEdit) return;
      var cur = activeEdit;
      activeEdit = null;
      pendingEdit = null;
      cur.td.classList.remove('ols-cell-editing');
      if (cur.td.isConnected) {
        var frag = document.createDocumentFragment();
        for (var i = 0; i < cur.origNodes.length; i++) {
          frag.appendChild(cur.origNodes[i].cloneNode(true));
        }
        cur.td.replaceChildren(frag);
      }
      var saveBtn = document.getElementById('save');
      if (saveBtn && !tbody.querySelector('input[name^="val["], textarea[name^="val["], select[name^="val["]')) {
        saveBtn.disabled = true;
      }
    }

    function requestLeaveEdit(onContinue) {
      if (!activeEdit) {
        if (onContinue) onContinue();
        return;
      }
      if (!hasUnsavedChange()) {
        discardActiveEdit();
        if (onContinue) onContinue();
        return;
      }
      var ed = editorInside(activeEdit.td);
      var currentVal = readEditorValue(ed);
      openUnsavedModal(
        activeEdit,
        currentVal,
        function () {
          discardActiveEdit();
          if (onContinue) onContinue();
        },
        triggerNativeSave
      );
    }

    function beginSnapshot(td) {
      if (activeEdit && activeEdit.td === td) return;
      if (editorInside(td)) return;
      var clones = [];
      for (var i = 0; i < td.childNodes.length; i++) {
        clones.push(td.childNodes[i].cloneNode(true));
      }
      pendingEdit = {
        td: td,
        origNodes: clones,
        initVal: null,
        colName: columnLabelFor(td)
      };
    }

    function promoteIfOpened(td) {
      if (!pendingEdit || pendingEdit.td !== td) return;
      var ed = editorInside(td);
      if (!ed) {
        pendingEdit = null;
        return;
      }
      pendingEdit.initVal = readEditorValue(ed);
      activeEdit = pendingEdit;
      pendingEdit = null;
      td.classList.add('ols-cell-editing');
      if (ed.focus) ed.focus();
    }

    function openCellEditor(td) {
      beginSnapshot(td);
      setTimeout(function () {
        if (editorInside(td)) {
          promoteIfOpened(td);
          return;
        }
        try {
          var sel = window.getSelection && window.getSelection();
          if (sel) sel.removeAllRanges();
        } catch (_e) {
          // ignore
        }
        td.dispatchEvent(new MouseEvent('click', {
          bubbles: true,
          cancelable: true,
          view: window,
          ctrlKey: true
        }));
        setTimeout(function () { promoteIfOpened(td); }, 0);
      }, 0);
    }

    // Capture phase ensures we check unsaved edits BEFORE Adminer handles row click / link / checkbox.
    tbody.addEventListener('click', function (e) {
      if (modalOpen) return;
      var target = e.target;
      if (!target || !target.closest) return;
      if (activeEdit && activeEdit.td.contains(target)) return;
      if (!(e.ctrlKey || e.metaKey)) {
        if (activeEdit) {
          if (hasUnsavedChange()) {
            e.preventDefault();
            e.stopPropagation();
            requestLeaveEdit(null);
          } else {
            discardActiveEdit();
          }
        }
        return;
      }
      if (target.closest('a, input, textarea, select, button, label, td.hover, td.check, .ols-filler')) return;
      var td = target.closest('td, th');
      if (!td || !tbody.contains(td)) return;
      if (activeEdit && activeEdit.td !== td) {
        if (hasUnsavedChange()) {
          e.preventDefault();
          e.stopPropagation();
          requestLeaveEdit(function () { openCellEditor(td); });
          return;
        }
        discardActiveEdit();
      }
      beginSnapshot(td);
      setTimeout(function () { promoteIfOpened(td); }, 0);
    }, true);

    tbody.addEventListener('dblclick', function (e) {
      if (modalOpen) return;
      var target = e.target;
      if (!target || !target.closest) return;
      if (target.closest('a, input, textarea, select, button, label, td.hover, td.check, .ols-filler')) return;
      var td = target.closest('td, th');
      if (!td || !tbody.contains(td)) return;
      if (activeEdit && activeEdit.td !== td) {
        e.preventDefault();
        e.stopPropagation();
        requestLeaveEdit(function () { openCellEditor(td); });
        return;
      }
      openCellEditor(td);
    }, true);

    // Clicking anywhere outside the active cell, modal, & footer prompts if changed (or discards if clean).
    document.addEventListener('click', function (e) {
      if (!activeEdit || modalOpen) return;
      var target = e.target;
      if (!target || !target.closest) return;
      if (activeEdit.td.contains(target)) return;
      if (target.closest('.footer, .ols-modal-backdrop')) return;
      if (hasUnsavedChange()) {
        e.preventDefault();
        e.stopPropagation();
        requestLeaveEdit(null);
      } else {
        discardActiveEdit();
      }
    }, true);

    // Enter saves single-line edits (Ctrl+Enter for textarea, Ctrl+S anywhere); Escape/Tab checks unsaved changes.
    tbody.addEventListener('keydown', function (e) {
      if (modalOpen) return;
      if (!activeEdit || !activeEdit.td.contains(e.target)) return;
      if (e.isComposing) return;
      if (e.key === 'Escape' || e.key === 'Tab') {
        if (hasUnsavedChange()) {
          e.preventDefault();
          e.stopPropagation();
          requestLeaveEdit(null);
        } else {
          if (e.key === 'Escape') {
            e.preventDefault();
            e.stopPropagation();
          }
          discardActiveEdit();
        }
        return;
      }
      var tag = (e.target.tagName || '').toLowerCase();
      var isCtrlS = (e.key === 's' || e.key === 'S') && (e.ctrlKey || e.metaKey);
      var saveShortcut = isCtrlS || (tag === 'textarea'
        ? (e.key === 'Enter' && (e.ctrlKey || e.metaKey))
        : (e.key === 'Enter' && !e.shiftKey));
      if (!saveShortcut) return;
      e.preventDefault();
      e.stopPropagation();
      if (!hasUnsavedChange()) {
        discardActiveEdit();
        return;
      }
      triggerNativeSave();
    }, true);
  }

  function scrubSensitiveUrl() {
    if (!window.history || !window.history.replaceState) return;
    var qs = window.location.search;
    if (!qs || qs.length < 2) return;
    var params = new URLSearchParams(qs);
    var changed = false;
    var dropKeys = [];
    var sensitiveKey = /(password|passwd|pwd|secret|token|api[_-]?key|access[_-]?token|auth\[password\]|ols_auto|ols_engine)/i;
    var sensitiveSql = /(password|passwd|pwd|secret|token|identified\s+by|api[_-]?key|bearer)/i;
    params.forEach(function (val, key) {
      if (sensitiveKey.test(key)) {
        dropKeys.push(key);
      } else if (key === 'sql' && val && sensitiveSql.test(val)) {
        params.set('sql', '');
        changed = true;
      }
    });
    for (var i = 0; i < dropKeys.length; i++) {
      params.delete(dropKeys[i]);
      changed = true;
    }
    if (!changed) return;
    var nextQs = params.toString();
    var clean = window.location.pathname + (nextQs ? '?' + nextQs : '') + (window.location.hash || '');
    try {
      window.history.replaceState(null, '', clean);
    } catch (_e) {
      // ignore
    }
  }

  function enhanceLoginPage() {
    var serverInput = document.querySelector('#content form input[name="auth[server]"]');
    if (!serverInput) return;
    var form = serverInput.closest('form');
    var content = document.getElementById('content');
    if (!form || !content || content.querySelector('.ols-login-card')) return;

    var card = document.createElement('div');
    card.className = 'ols-login-card';

    var head = document.createElement('div');
    head.className = 'ols-login-head';
    var iconWrap = document.createElement('span');
    iconWrap.className = 'ols-login-icon';
    var dbIcon = makeIcon('db');
    if (dbIcon) iconWrap.appendChild(dbIcon);
    var textWrap = document.createElement('div');
    var h2 = document.getElementById('title') || content.querySelector(':scope > h2');
    if (h2) {
      h2.textContent = t('signInTitle');
      textWrap.appendChild(h2);
    }
    var sub = document.createElement('p');
    sub.className = 'ols-login-sub';
    sub.textContent = t('signInSub');
    textWrap.appendChild(sub);
    head.appendChild(iconWrap);
    head.appendChild(textWrap);
    card.appendChild(head);

    var notices = content.querySelectorAll(':scope > .error, :scope > .message');
    for (var n = 0; n < notices.length; n++) card.appendChild(notices[n]);
    card.appendChild(form);
    content.insertBefore(card, content.firstChild);

    // Split Adminer's single "host:port" input into dedicated Host + Port fields.
    var driverSelect = form.querySelector('select[name="auth[driver]"]');
    var defaultPortFor = function (drv) {
      var d = (drv || '').toLowerCase();
      if (d === 'pgsql') return '5432';
      if (d === 'mongo') return '27017';
      if (d === 'redis') return '6379';
      if (d === 'mssql') return '1433';
      return '3306';
    };

    var row = document.createElement('div');
    row.className = 'ols-server-port-row';
    var hostInput = document.createElement('input');
    hostInput.type = 'text';
    hostInput.placeholder = '127.0.0.1';
    hostInput.autocomplete = 'off';
    hostInput.setAttribute('aria-label', t('serverHost'));

    var portInput = document.createElement('input');
    portInput.type = 'text';
    portInput.inputMode = 'numeric';
    portInput.maxLength = 5;
    portInput.className = 'ols-port-input';
    portInput.autocomplete = 'off';
    portInput.setAttribute('aria-label', t('portLabel'));
    portInput.title = 'Database port (e.g. 3315 for MariaDB, 3307 for MySQL, 5432 for PostgreSQL)';

    var splitHostPort = function (raw) {
      var s = (raw || '').trim();
      var m = /^(\[[^\]]+\]|[^:]+):(\d{1,5})$/.exec(s);
      if (m) return { host: m[1], port: m[2] };
      return { host: s, port: '' };
    };

    var initial = splitHostPort(serverInput.value);
    hostInput.value = initial.host;
    portInput.value = initial.port;
    portInput.placeholder = defaultPortFor(driverSelect ? driverSelect.value : 'server');

    var syncServerField = function () {
      var h = hostInput.value.trim();
      var p = portInput.value.replace(/\D+/g, '').slice(0, 5);
      if (p !== portInput.value) portInput.value = p;
      if (p && Number(p) > 65535) {
        p = '65535';
        portInput.value = p;
      }
      var hostOut = h || (p ? '127.0.0.1' : '');
      serverInput.value = hostOut ? (p ? hostOut + ':' + p : hostOut) : '';
    };

    hostInput.addEventListener('input', function () {
      var parsed = splitHostPort(hostInput.value);
      if (parsed.port) {
        hostInput.value = parsed.host;
        portInput.value = parsed.port;
      }
      syncServerField();
    });
    portInput.addEventListener('input', syncServerField);
    if (driverSelect) {
      driverSelect.addEventListener('change', function () {
        portInput.placeholder = defaultPortFor(driverSelect.value);
      });
    }
    form.addEventListener('submit', syncServerField);

    serverInput.type = 'hidden';
    row.appendChild(hostInput);
    row.appendChild(portInput);
    serverInput.parentNode.insertBefore(row, serverInput);
  }

  function scan() {
    scrubSensitiveUrl();
    enhanceLoginPage();
    compactDatabaseChrome();
    ensureViewDataTab();
    ensureQueryTab();
    decorateHeaderTabs();
    compactSelectBar();
    enhanceInlineSqlBar();
    enhanceFooterButtons();
    enhanceRowEditLinks();
    enhanceSidebarTablesFilter();
    var tables = document.querySelectorAll('#content table');
    for (var i = 0; i < tables.length; i++) {
      enhanceTable(tables[i]);
      enableResizableColumns(tables[i]);
      enableDoubleClickEdit(tables[i]);
    }

    // 3. Place the quick-search toolbar and Adminer's search-in-tables fieldset on ONE row inside the same <form>.
    var toolbars = document.querySelectorAll('#content form > .ols-table-toolbar');
    for (var t = 0; t < toolbars.length; t++) {
      var tb = toolbars[t];
      var form = tb.parentElement;
      if (!form || form.querySelector(':scope > .ols-toolbar-row')) continue;
      var fs = tb.previousElementSibling;
      if (fs && fs.tagName === 'FIELDSET' && fs.querySelector('input[name="search"]')) {
        var row = document.createElement('div');
        row.className = 'ols-toolbar-row';
        form.insertBefore(row, fs);
        row.appendChild(tb);
        row.appendChild(fs);
      }
    }
  }

  document.addEventListener('keydown', function (e) {
    if (e.altKey && (e.key === '/' || e.code === 'Slash') && globalInputs.length > 0) {
      e.preventDefault();
      globalInputs[0].focus();
      globalInputs[0].select();
    } else if (e.altKey && (e.key === 't' || e.key === 'T' || e.code === 'KeyT') && sidebarFilterInput) {
      e.preventDefault();
      sidebarFilterInput.focus();
      sidebarFilterInput.select();
    }
  });

  if (document.readyState === 'loading') {
    document.addEventListener('DOMContentLoaded', scan);
  } else {
    scan();
  }
})();
"#;

/// Renders the loopback-only PHP wrapper that loads the verified `adminer.php`,
/// loads persisted `adminer-plugins/` (both plugins and driver plugins), applies the
/// optional OLS glassy stylesheet, and permits passwordless or keyring-backed loopback
/// auto-login strictly for local databases.
pub fn render_wrapper_php(adminer_php_path: &Path) -> String {
    let escaped = adminer_php_path
        .display()
        .to_string()
        .replace('\\', "\\\\")
        .replace('\'', "\\'");
    format!(
        r#"<?php
// Generated by OpenLocalServer for Adminer. Do not edit.
// Never leak PHP warnings or local filesystem paths into the browser UI.
ini_set('display_errors', '0');
$remote = $_SERVER['REMOTE_ADDR'] ?? '';
if ($remote !== '127.0.0.1' && $remote !== '::1') {{
    http_response_code(403);
    exit('Loopback access only.');
}}

// One-shot loopback auto-login seeded via process env from the OS keyring (never in URLs or files).
$olsHost = (string) ($_SERVER['HTTP_HOST'] ?? '');
$olsHostOk = $olsHost !== '' && preg_match('/^(127\.0\.0\.1|localhost|\[::1\])(:\d+)?$/i', $olsHost) === 1;
$olsExpectedToken = (string) (getenv('OLS_AUTO_TOKEN') ?: '');
$olsProvidedToken = (string) ($_GET['ols_token'] ?? '');
$olsTokenOk = $olsExpectedToken !== '' && $olsProvidedToken !== '' && hash_equals($olsExpectedToken, $olsProvidedToken);
if (
    $olsHostOk
    && $olsTokenOk
    && ($_SERVER['REQUEST_METHOD'] ?? '') === 'GET'
    && isset($_GET['ols_auto'])
    && isset($_GET['username'])
    && !isset($_GET['logout'])
) {{
    $olsAllowed = ['mariadb', 'mysql', 'postgres', 'mongodb', 'redis', 'sqlite'];
    $olsEngine = strtolower((string) ($_GET['ols_engine'] ?? ''));
    if (in_array($olsEngine, $olsAllowed, true)) {{
        $olsDriver = null;
        foreach (['server', 'pgsql', 'mongo', 'redis', 'sqlite'] as $cand) {{
            if (array_key_exists($cand, $_GET)) {{
                $olsDriver = $cand;
                break;
            }}
        }}
        if ($olsDriver !== null) {{
            $olsServer = trim((string) $_GET[$olsDriver]);
            $olsUser = (string) $_GET['username'];
            $olsLocal = $olsDriver === 'sqlite'
                || $olsServer === ''
                || preg_match('/^(127\.0\.0\.1|localhost|\[::1\])(:\d{{1,5}})?$/i', $olsServer) === 1;
            if ($olsLocal) {{
                $olsEnvPw = $olsEngine === 'sqlite' ? false : getenv('OLS_DB_PW_' . strtoupper($olsEngine));
                $olsPw = is_string($olsEnvPw) ? $olsEnvPw : '';
                if (session_status() === PHP_SESSION_NONE) {{
                    session_cache_limiter('');
                    session_name('adminer_sid');
                    session_set_cookie_params([
                        'lifetime' => 0,
                        'path' => '/',
                        'domain' => '',
                        'secure' => false,
                        'httponly' => true,
                        'samesite' => 'lax',
                    ]);
                    session_start();
                }}
                $existing = $_SESSION['pwds'][$olsDriver][$olsServer][$olsUser] ?? null;
                if ($existing !== false) {{
                    $_SESSION['pwds'][$olsDriver][$olsServer][$olsUser] = $olsPw;
                    if (!isset($_SESSION['db'][$olsDriver][$olsServer][$olsUser])) {{
                        $_SESSION['db'][$olsDriver][$olsServer][$olsUser] = [];
                    }}
                }}
                // Close before requiring adminer.php so its session ini_set() calls do not warn.
                session_write_close();
            }}
        }}
    }}
}}

function adminer_object() {{
    return new class(null) extends \Adminer\Plugins {{
        public function css() {{
            $res = parent::css();
            $olsCss = __DIR__ . '/ols-glassy.css';
            if (is_file($olsCss)) {{
                $hash = crc32((string) file_get_contents($olsCss));
                // Returning 'light' prevents Adminer from loading its built-in blue dark.css;
                // ols-glassy.css sets color-scheme explicitly from the active OLS theme.
                $res['ols-glassy.css?v=' . $hash] = 'light';
            }}
            return $res;
        }}
        public function head($dark = null) {{
            $res = parent::head($dark);
            $olsJs = __DIR__ . '/ols-table-search.js';
            if (is_file($olsJs)) {{
                $hash = crc32((string) file_get_contents($olsJs));
                echo \Adminer\script_src('ols-table-search.js?v=' . $hash, true);
            }}
            return $res;
        }}
        public function sqlUrlLength() {{
            // Keep executed SQL queries (which may contain passwords/secrets) out of URLs and browser history.
            return 0;
        }}
        public function selectLimitProcess() {{
            if (isset($_GET['limit'])) {{
                return intval($_GET['limit']);
            }}
            $olsLimit = __DIR__ . '/ols-select-limit.txt';
            if (is_file($olsLimit)) {{
                $n = (int) trim((string) file_get_contents($olsLimit));
                if ($n >= 1 && $n <= 10000) {{
                    return $n;
                }}
            }}
            return parent::selectLimitProcess();
        }}
        public function login($login, $password) {{
            $driver = (string) ($_POST['auth']['driver'] ?? '');
            $server = trim((string) ($_POST['auth']['server']
                ?? ($_GET['server']
                ?? ($_GET['pgsql']
                ?? ($_GET['mongo']
                ?? ($_GET['redis']
                ?? ($_GET['elastic']
                ?? ($_GET['clickhouse'] ?? ''))))))));
            $isLocal = $server === '' || preg_match('/^(127\.0\.0\.1|localhost|\[::1\])(:\d{{1,5}})?$/i', $server) === 1;
            if ($password === '' && ($isLocal || $driver === 'sqlite')) {{
                return true;
            }}
            return parent::login($login, $password);
        }}
    }};
}}

chdir(__DIR__);
require '{escaped}';
"#
    )
}

fn sanitize_plugin_id(raw: &str) -> Result<String, CoreError> {
    let trimmed = raw.trim();
    let base = trimmed
        .strip_suffix(".php.disabled")
        .or_else(|| trimmed.strip_suffix(".php"))
        .unwrap_or(trimmed);
    if base.is_empty()
        || base.len() > 64
        || base.contains("..")
        || base.contains('/')
        || base.contains('\\')
        || base.contains(':')
        || !base
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphanumeric())
        || !base
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
    {
        return Err(CoreError::failed_fix(
            "Invalid plugin filename",
            format!("'{raw}' is not a valid Adminer plugin identifier."),
            "Use letters, numbers, hyphens, or underscores ending in .php.",
        ));
    }
    Ok(base.to_string())
}

fn verify_sha256_bytes(expected_hex: &str, bytes: &[u8]) -> Result<(), CoreError> {
    let mut h = Sha256::new();
    h.update(bytes);
    let actual = crate::crypto::to_hex(&h.finalize());
    if !actual.eq_ignore_ascii_case(expected_hex) {
        return Err(CoreError::failed_fix(
            "Plugin integrity verification failed",
            format!("SHA-256 mismatch.\nExpected: {expected_hex}\nGot: {actual}"),
            "Retry the download or inspect your network proxy.",
        ));
    }
    Ok(())
}

fn looks_like_driver_plugin(source: &str) -> bool {
    source.contains("SqlDriver::$drivers") || source.contains("add_driver(")
}

fn is_scalar_or_nullable_type_token(tok: &str) -> bool {
    let parts: Vec<&str> = tok.split('|').collect();
    if parts.is_empty() {
        return false;
    }
    if parts.len() == 1 {
        let single = parts[0];
        if single == "?array" {
            return true;
        }
        let stripped = single.strip_prefix('?').unwrap_or(single);
        if single.starts_with('?') && stripped == "array" {
            return true;
        }
        return matches!(
            stripped,
            "string"
                | "int"
                | "bool"
                | "float"
                | "mixed"
                | "iterable"
                | "object"
                | "false"
                | "true"
                | "null"
        );
    }
    parts.iter().all(|part| {
        let stripped = part.strip_prefix('?').unwrap_or(part);
        matches!(
            stripped,
            "string"
                | "int"
                | "bool"
                | "float"
                | "mixed"
                | "iterable"
                | "object"
                | "false"
                | "true"
                | "null"
                | "array"
        )
    })
}

fn strip_scalar_param_types(params: &str) -> String {
    let bytes = params.as_bytes();
    let mut out = String::with_capacity(params.len());
    let mut i = 0usize;
    let n = bytes.len();
    let mut in_str: Option<u8> = None;

    while i < n {
        let b = bytes[i];
        if let Some(q) = in_str {
            let start = i;
            if b == b'\\' && i + 1 < n {
                let ch_len = params[i + 1..].chars().next().map_or(1, char::len_utf8);
                i += 1 + ch_len;
            } else {
                if b == q {
                    in_str = None;
                }
                i += params[i..].chars().next().map_or(1, char::len_utf8);
            }
            out.push_str(&params[start..i]);
            continue;
        }

        if b == b'\'' || b == b'"' {
            in_str = Some(b);
            out.push(b as char);
            i += 1;
            continue;
        }

        let prev_ok = i == 0
            || !bytes[i - 1].is_ascii_alphanumeric()
                && bytes[i - 1] != b'_'
                && bytes[i - 1] != b'$'
                && bytes[i - 1] != b'\\';
        if prev_ok && (b == b'?' || b.is_ascii_alphabetic()) {
            let mut end = i;
            while end < n {
                let c = bytes[end];
                if c.is_ascii_alphanumeric() || c == b'_' || c == b'|' || c == b'?' {
                    end += 1;
                } else {
                    break;
                }
            }
            let tok = &params[i..end];
            if is_scalar_or_nullable_type_token(tok) {
                let mut ws = end;
                while ws < n && bytes[ws].is_ascii_whitespace() {
                    ws += 1;
                }
                if ws > end {
                    let after = &params[ws..];
                    if after.starts_with('$')
                        || after.starts_with("&$")
                        || after.starts_with("...$")
                    {
                        // Skip the incompatible type hint + its trailing whitespace, keeping `$var`.
                        i = ws;
                        continue;
                    }
                }
            }
        }

        let ch_len = params[i..].chars().next().map_or(1, char::len_utf8);
        out.push_str(&params[i..i + ch_len]);
        i += ch_len;
    }

    out
}

/// Normalizes parameter type hints on Adminer plugins/drivers so they match compiled `adminer.php`
/// where base classes (`SqlDb`, `SqlDriver`, `Adminer`) strip scalar/nullable parameter types.
pub fn normalize_compiled_plugin_php(source: &str) -> String {
    let bytes = source.as_bytes();
    let mut out = String::with_capacity(source.len());
    let mut i = 0usize;
    let n = bytes.len();

    while i < n {
        let Some(rel) = source[i..].find("function") else {
            out.push_str(&source[i..]);
            break;
        };
        let fn_pos = i + rel;
        let boundary_before = fn_pos == 0
            || (!bytes[fn_pos - 1].is_ascii_alphanumeric() && bytes[fn_pos - 1] != b'_');
        let after_fn = fn_pos + "function".len();
        let ws_after = after_fn < n && bytes[after_fn].is_ascii_whitespace();
        if !boundary_before || !ws_after {
            out.push_str(&source[i..after_fn]);
            i = after_fn;
            continue;
        }

        let mut cur = after_fn;
        while cur < n && bytes[cur].is_ascii_whitespace() {
            cur += 1;
        }
        let name_start = cur;
        while cur < n && (bytes[cur].is_ascii_alphanumeric() || bytes[cur] == b'_') {
            cur += 1;
        }
        if cur == name_start {
            out.push_str(&source[i..cur]);
            i = cur;
            continue;
        }
        while cur < n && bytes[cur].is_ascii_whitespace() {
            cur += 1;
        }
        if cur >= n || bytes[cur] != b'(' {
            out.push_str(&source[i..cur]);
            i = cur;
            continue;
        }

        let params_start = cur + 1;
        out.push_str(&source[i..params_start]);

        let mut j = params_start;
        let mut depth = 1usize;
        let mut in_str: Option<u8> = None;
        while j < n && depth > 0 {
            let b = bytes[j];
            if let Some(q) = in_str {
                if b == b'\\' && j + 1 < n {
                    let ch_len = source[j + 1..].chars().next().map_or(1, char::len_utf8);
                    j += 1 + ch_len;
                    continue;
                }
                if b == q {
                    in_str = None;
                }
            } else if b == b'\'' || b == b'"' {
                in_str = Some(b);
            } else if b == b'(' {
                depth += 1;
            } else if b == b')' {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            j += source[j..].chars().next().map_or(1, char::len_utf8);
        }

        let params = &source[params_start..j];
        out.push_str(&strip_scalar_param_types(params));
        i = j;
    }

    out
}

fn normalize_existing_plugins_in_dir(plugins_dir: &Path) {
    let Ok(entries) = std::fs::read_dir(plugins_dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let file_name = entry.file_name();
        let Some(name) = file_name.to_str() else {
            continue;
        };
        if !(name.ends_with(".php") || name.ends_with(".php.disabled")) {
            continue;
        }
        let Ok(raw) = std::fs::read_to_string(&path) else {
            continue;
        };
        let normalized = normalize_compiled_plugin_php(&raw);
        if normalized != raw {
            let tmp = path.with_extension("php.ols-tmp");
            if std::fs::write(&tmp, normalized.as_bytes()).is_ok()
                && std::fs::rename(&tmp, &path).is_err()
            {
                let _ = std::fs::remove_file(&tmp);
            }
        }
    }
}

fn format_custom_name(id: &str) -> String {
    id.split(['-', '_', '.'])
        .filter(|s| !s.is_empty())
        .map(|word| {
            let mut chars = word.chars();
            match chars.next() {
                Some(first) => format!("{}{}", first.to_ascii_uppercase(), chars.as_str()),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn list_plugins_in_dir(
    plugins_dir: &Path,
    adminer_version: Option<String>,
) -> AdminerPluginsReport {
    let mut active_files = BTreeSet::new();
    let mut disabled_files = BTreeSet::new();

    if let Ok(entries) = std::fs::read_dir(plugins_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let Some(name) = entry.file_name().to_str().map(str::to_string) else {
                continue;
            };
            if let Some(id) = name.strip_suffix(".php") {
                active_files.insert(id.to_string());
            } else if let Some(id) = name.strip_suffix(".php.disabled") {
                disabled_files.insert(id.to_string());
            }
        }
    }

    let mut plugins = Vec::new();
    let mut catalog_ids = BTreeSet::new();

    for item in ADMINER_PLUGINS {
        catalog_ids.insert(item.id.to_string());
        let enabled = active_files.contains(item.id);
        let installed = enabled || disabled_files.contains(item.id);
        plugins.push(AdminerPluginEntry {
            id: item.id.to_string(),
            name: item.name.to_string(),
            kind: item.kind.to_string(),
            description: item.description.to_string(),
            filename: format!("{}.php", item.id),
            installed,
            enabled,
            custom: false,
            note: item.note.map(str::to_string),
        });
    }

    let mut custom_ids: BTreeSet<String> = active_files
        .union(&disabled_files)
        .filter(|id| !catalog_ids.contains(*id))
        .cloned()
        .collect();

    for id in std::mem::take(&mut custom_ids) {
        let enabled = active_files.contains(&id);
        let file_path = if enabled {
            plugins_dir.join(format!("{id}.php"))
        } else {
            plugins_dir.join(format!("{id}.php.disabled"))
        };
        let snippet = std::fs::read(&file_path)
            .map(|bytes| {
                let end = bytes.len().min(8192);
                String::from_utf8_lossy(&bytes[..end]).into_owned()
            })
            .unwrap_or_default();
        let kind = if looks_like_driver_plugin(&snippet) {
            "driver"
        } else {
            "plugin"
        };
        plugins.push(AdminerPluginEntry {
            id: id.clone(),
            name: format_custom_name(&id),
            kind: kind.to_string(),
            description: if kind == "driver" {
                "Custom user driver plugin stored in adminer-plugins.".into()
            } else {
                "Custom user plugin stored in adminer-plugins.".into()
            },
            filename: format!("{id}.php"),
            installed: true,
            enabled,
            custom: true,
            note: Some("User-added plugin (preserved across Adminer updates).".into()),
        });
    }

    let theme_compatible = is_theme_compatible_with_version(adminer_version.as_deref());
    AdminerPluginsReport {
        plugins_dir: plugins_dir.display().to_string(),
        adminer_version,
        plugins,
        theme_compatible,
    }
}

fn ensure_path_inside_dir(dir: &Path, candidate: &Path) -> Result<(), CoreError> {
    let name = candidate
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| CoreError::ServiceError("Invalid plugin path".into()))?;
    if candidate.parent() != Some(dir) || name.contains("..") {
        return Err(CoreError::ServiceError(
            "Refusing plugin operation outside adminer-plugins directory.".into(),
        ));
    }
    Ok(())
}

fn download_plugin_bytes(url: &str, plugin_name: &str) -> Result<Vec<u8>, CoreError> {
    let url = url.to_string();
    let name = plugin_name.to_string();
    std::thread::spawn(move || {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| CoreError::ServiceError(e.to_string()))?;
        rt.block_on(async move {
            let client = reqwest::Client::builder()
                .timeout(Duration::from_secs(20))
                .user_agent("OpenLocalServer")
                .build()
                .map_err(|e| CoreError::ServiceError(e.to_string()))?;
            let resp = client.get(&url).send().await.map_err(|e| {
                CoreError::failed_fix(
                    format!("Failed to download Adminer plugin '{name}'"),
                    e.to_string(),
                    "Check your internet connection or GitHub access and try again.",
                )
            })?;
            if !resp.status().is_success() {
                return Err(CoreError::failed_fix(
                    format!("Failed to download Adminer plugin '{name}'"),
                    format!("Server returned HTTP {}.", resp.status()),
                    "Try again later or import the .php file manually.",
                ));
            }
            if resp
                .content_length()
                .is_some_and(|len| len > MAX_PLUGIN_BYTES)
            {
                return Err(CoreError::failed_fix(
                    format!("Adminer plugin '{name}' is too large"),
                    format!(
                        "Plugin exceeds the {} MB safety limit.",
                        MAX_PLUGIN_BYTES / (1024 * 1024)
                    ),
                    "Verify the plugin source before installing.",
                ));
            }
            use futures_util::StreamExt;
            let mut stream = resp.bytes_stream();
            let mut out = Vec::new();
            while let Some(chunk) = stream.next().await {
                let chunk = chunk.map_err(|e| {
                    CoreError::failed_fix(
                        format!("Failed to read Adminer plugin '{name}'"),
                        e.to_string(),
                        "Try again later.",
                    )
                })?;
                if (out.len() as u64).saturating_add(chunk.len() as u64) > MAX_PLUGIN_BYTES {
                    return Err(CoreError::failed_fix(
                        format!("Adminer plugin '{name}' is too large"),
                        format!(
                            "Plugin exceeds the {} MB safety limit.",
                            MAX_PLUGIN_BYTES / (1024 * 1024)
                        ),
                        "Verify the plugin source before installing.",
                    ));
                }
                out.extend_from_slice(&chunk);
            }
            Ok(out)
        })
    })
    .join()
    .map_err(|_| CoreError::ServiceError("Plugin download worker failed".into()))?
}

impl Inner {
    fn resolve_php_for_adminer(&self) -> Option<PathBuf> {
        let managed = self.runtimes.installed_versions("php");
        let preferred = self
            .settings
            .lock()
            .unwrap()
            .get("runtime.php.global")
            .and_then(|v| v.as_str().map(str::to_string));
        if let Some(v) = preferred.filter(|v| managed.contains(v)) {
            if let Some(bin) = self.runtimes.binary_path("php", &v) {
                return Some(bin);
            }
        }
        for v in &managed {
            if let Some(bin) = self.runtimes.binary_path("php", v) {
                return Some(bin);
            }
        }
        if let Some(c) = self.custom_installs.lock().unwrap().resolve("php", None) {
            let p = PathBuf::from(&c.path);
            if p.is_file() {
                return Some(p);
            }
        }
        crate::runtime::detect_system_install("php").map(|s| PathBuf::from(s.path))
    }

    /// Copies the bundled Adminer file into `runtimes/adminer/<version>/adminer.php` once per
    /// bundled version when no equal or newer version is already installed. Never overwrites or
    /// downgrades a version the user installed on demand from Runtimes, and respects removal
    /// after a bundled version has already been seeded once.
    pub(crate) fn seed_bundled_adminer_if_needed(&self) {
        let Some((bundled_ver, bundled_path)) = bundled_adminer() else {
            return;
        };
        let last_seeded = crate::app::lock(&self.settings)
            .get("adminer.bundled_seeded_version")
            .and_then(|v| v.as_str().map(str::to_string));
        if let Some(prev) = last_seeded.as_deref() {
            if crate::runtime::compare_versions(prev, &bundled_ver) != std::cmp::Ordering::Less {
                return;
            }
        }
        let installed = self.runtimes.installed_versions("adminer");
        let has_equal_or_newer = installed
            .iter()
            .any(|v| crate::runtime::compare_versions(v, &bundled_ver) != std::cmp::Ordering::Less);
        if !has_equal_or_newer {
            if let Err(err) = self.copy_bundled_adminer_to_runtimes(&bundled_ver, &bundled_path) {
                tracing::warn!(error = %err, version = %bundled_ver, "failed to seed bundled Adminer into runtimes");
                return;
            }
        }
        let _ = crate::app::lock(&self.settings).set(
            "adminer.bundled_seeded_version",
            serde_json::json!(bundled_ver),
        );
    }

    fn copy_bundled_adminer_to_runtimes(
        &self,
        version: &str,
        src: &Path,
    ) -> Result<PathBuf, std::io::Error> {
        let dest_dir = self.runtimes.version_dir("adminer", version);
        std::fs::create_dir_all(&dest_dir)?;
        let dest = dest_dir.join("adminer.php");
        // In portable installs the bundled copy already sits at the runtime destination path.
        if dest.is_file() {
            if let (Ok(a), Ok(b)) = (std::fs::canonicalize(src), std::fs::canonicalize(&dest)) {
                if a == b {
                    return Ok(dest);
                }
            }
        }
        let tmp = dest_dir.join(format!("adminer.php.tmp-{}", std::process::id()));
        std::fs::copy(src, &tmp)?;
        if let Err(e) = std::fs::rename(&tmp, &dest) {
            let _ = std::fs::remove_file(&dest);
            if let Err(e2) = std::fs::rename(&tmp, &dest) {
                let _ = std::fs::remove_file(&tmp);
                return Err(if e2.kind() == std::io::ErrorKind::NotFound {
                    e
                } else {
                    e2
                });
            }
        }
        Ok(dest)
    }

    fn ensure_adminer_installed(&self) -> Result<(String, PathBuf), CoreError> {
        if let Some(v) = self
            .runtimes
            .installed_versions("adminer")
            .into_iter()
            .next()
        {
            if let Some(p) = self.runtimes.binary_path("adminer", &v) {
                return Ok((v, p));
            }
        }
        if let Some((bundled_ver, bundled_path)) = bundled_adminer() {
            if let Ok(dest) = self.copy_bundled_adminer_to_runtimes(&bundled_ver, &bundled_path) {
                let _ = crate::app::lock(&self.settings).set(
                    "adminer.bundled_seeded_version",
                    serde_json::json!(&bundled_ver),
                );
                return Ok((bundled_ver, dest));
            }
            return Ok((bundled_ver, bundled_path));
        }
        let version = latest_available_version().ok_or_else(|| {
            CoreError::ServiceError("No Adminer version is available in the catalog.".into())
        })?;
        let mut events = self.runtimes.subscribe();
        self.runtimes.install("adminer", &version);
        let started = Instant::now();
        loop {
            if started.elapsed() > Duration::from_secs(120) {
                return Err(CoreError::failed_fix(
                    "Timed out downloading Adminer",
                    format!("Adminer {version} did not finish downloading within 2 minutes."),
                    "Check your internet connection and try again.",
                ));
            }
            match events.blocking_recv() {
                Ok(RuntimeEvent::Installed { id, version: v, .. })
                    if id == "adminer" && v == version =>
                {
                    let p = self
                        .runtimes
                        .binary_path("adminer", &version)
                        .ok_or_else(|| {
                            CoreError::ServiceError(
                                "Adminer installed but file was missing.".into(),
                            )
                        })?;
                    return Ok((version, p));
                }
                Ok(RuntimeEvent::Failed {
                    id,
                    version: v,
                    message,
                }) if id == "adminer" && v == version => {
                    return Err(CoreError::failed_fix(
                        "Failed to download Adminer",
                        message,
                        "Check your internet connection or GitHub access and try again.",
                    ));
                }
                Ok(RuntimeEvent::Cancelled { id, version: v })
                    if id == "adminer" && v == version =>
                {
                    return Err(CoreError::ServiceError(
                        "Adminer download was cancelled.".into(),
                    ));
                }
                Ok(_) => {}
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
                Err(tokio::sync::broadcast::error::RecvError::Closed) => {
                    return Err(CoreError::ServiceError(
                        "Runtime installer channel closed unexpectedly.".into(),
                    ));
                }
            }
        }
    }

    pub fn adminer_status(&self) -> AdminerStatus {
        let version = self
            .runtimes
            .installed_versions("adminer")
            .into_iter()
            .next();
        let installed = version
            .as_deref()
            .and_then(|v| self.runtimes.binary_path("adminer", v))
            .is_some();
        let running_url = {
            let mut guard = self.adminer_server.lock().unwrap();
            match *guard {
                Some((pid, port)) if self.supervisor.is_alive(pid) => {
                    Some(format!("http://127.0.0.1:{port}/"))
                }
                Some(_) => {
                    *guard = None;
                    None
                }
                None => None,
            }
        };
        let installed_ver = installed.then_some(version).flatten();
        let theme_compatible = is_theme_compatible_with_version(installed_ver.as_deref());
        AdminerStatus {
            installed,
            version: installed_ver,
            available_version: latest_available_version(),
            running_url,
            php_available: self.resolve_php_for_adminer().is_some(),
            theme_compatible,
        }
    }

    pub fn adminer_plugins_dir(&self) -> PathBuf {
        self.paths
            .services_dir()
            .join("adminer")
            .join("adminer-plugins")
    }

    fn ensure_adminer_plugins_dir(&self) -> Result<PathBuf, CoreError> {
        let dir = self.adminer_plugins_dir();
        std::fs::create_dir_all(&dir).map_err(|e| {
            CoreError::failed_fix(
                "Could not prepare Adminer plugins folder",
                e.to_string(),
                "Check write permissions in the OLS services folder.",
            )
        })?;
        Ok(dir)
    }

    fn sync_adminer_wrapper_if_installed(&self) {
        let Some(version) = self
            .runtimes
            .installed_versions("adminer")
            .into_iter()
            .next()
        else {
            return;
        };
        let Some(adminer_php) = self.runtimes.binary_path("adminer", &version) else {
            return;
        };
        let serve_dir = self.paths.services_dir().join("adminer");
        if std::fs::create_dir_all(&serve_dir).is_ok() {
            let _ = std::fs::write(
                serve_dir.join("index.php"),
                render_wrapper_php(&adminer_php),
            );
        }
    }

    pub fn list_adminer_plugins(&self) -> AdminerPluginsReport {
        if let Ok(dir) = self.ensure_adminer_plugins_dir() {
            normalize_existing_plugins_in_dir(&dir);
        }
        let plugins_dir = self.adminer_plugins_dir();
        let adminer_version = self
            .runtimes
            .installed_versions("adminer")
            .into_iter()
            .find(|v| self.runtimes.binary_path("adminer", v).is_some());
        list_plugins_in_dir(&plugins_dir, adminer_version)
    }

    pub fn install_adminer_plugin(&self, id: &str) -> Result<AdminerPluginsReport, CoreError> {
        let clean_id = sanitize_plugin_id(id)?;
        let item = ADMINER_PLUGINS
            .iter()
            .find(|p| p.id == clean_id)
            .ok_or_else(|| {
                CoreError::failed_fix(
                    "Unknown Adminer plugin",
                    format!("'{clean_id}' is not in the built-in Adminer plugin catalog."),
                    "Use 'Import .php' to add custom third-party plugins or drivers.",
                )
            })?;

        let url = format!("{ADMINER_PLUGIN_RAW_BASE}{}", item.repo_path);
        let bytes = download_plugin_bytes(&url, item.name)?;
        verify_sha256_bytes(item.sha256, &bytes)?;
        let normalized = normalize_compiled_plugin_php(&String::from_utf8_lossy(&bytes));

        let dir = self.ensure_adminer_plugins_dir()?;
        let target = dir.join(format!("{}.php", item.id));
        let disabled = dir.join(format!("{}.php.disabled", item.id));
        let tmp = dir.join(format!("{}.php.tmp", item.id));
        ensure_path_inside_dir(&dir, &target)?;

        std::fs::write(&tmp, normalized.as_bytes()).map_err(|e| {
            CoreError::failed_fix(
                "Could not save Adminer plugin",
                e.to_string(),
                "Check write permissions in the OLS services folder.",
            )
        })?;
        std::fs::rename(&tmp, &target).map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            CoreError::failed_fix(
                "Could not finalize Adminer plugin",
                e.to_string(),
                "Check write permissions in the OLS services folder.",
            )
        })?;
        if disabled.exists() {
            let _ = std::fs::remove_file(disabled);
        }
        self.sync_adminer_wrapper_if_installed();
        Ok(self.list_adminer_plugins())
    }

    pub fn set_adminer_plugin_enabled(
        &self,
        id: &str,
        enabled: bool,
    ) -> Result<AdminerPluginsReport, CoreError> {
        let clean_id = sanitize_plugin_id(id)?;
        let dir = self.ensure_adminer_plugins_dir()?;
        let active = dir.join(format!("{clean_id}.php"));
        let disabled = dir.join(format!("{clean_id}.php.disabled"));
        ensure_path_inside_dir(&dir, &active)?;
        ensure_path_inside_dir(&dir, &disabled)?;

        if enabled {
            if !active.is_file() {
                if disabled.is_file() {
                    std::fs::rename(&disabled, &active).map_err(|e| {
                        CoreError::failed_fix(
                            "Could not enable Adminer plugin",
                            e.to_string(),
                            "Check file permissions or whether another program locked the file.",
                        )
                    })?;
                } else {
                    return Err(CoreError::failed_fix(
                        "Plugin is not installed",
                        format!("'{clean_id}.php' is not present in adminer-plugins."),
                        "Install or import the plugin first.",
                    ));
                }
            }
        } else if active.is_file() {
            std::fs::rename(&active, &disabled).map_err(|e| {
                CoreError::failed_fix(
                    "Could not disable Adminer plugin",
                    e.to_string(),
                    "Check file permissions or whether another program locked the file.",
                )
            })?;
        } else if !disabled.is_file() {
            return Err(CoreError::failed_fix(
                "Plugin is not installed",
                format!("'{clean_id}.php' is not present in adminer-plugins."),
                "Install or import the plugin first.",
            ));
        }
        self.sync_adminer_wrapper_if_installed();
        Ok(self.list_adminer_plugins())
    }

    pub fn import_adminer_plugin(
        &self,
        source_path: &str,
    ) -> Result<AdminerPluginsReport, CoreError> {
        let src = PathBuf::from(source_path.trim());
        let meta = std::fs::metadata(&src).map_err(|e| {
            CoreError::failed_fix(
                "Plugin file not found",
                format!("Could not read '{}': {e}", src.display()),
                "Choose an existing .php Adminer plugin or driver file.",
            )
        })?;
        if !meta.is_file() {
            return Err(CoreError::failed_fix(
                "Invalid plugin selection",
                "Selected path is not a regular file.",
                "Choose a .php plugin file.",
            ));
        }
        if meta.len() > MAX_PLUGIN_BYTES {
            return Err(CoreError::failed_fix(
                "Plugin file is too large",
                format!(
                    "Maximum supported plugin size is {} MB.",
                    MAX_PLUGIN_BYTES / (1024 * 1024)
                ),
                "Verify you selected the single-file Adminer plugin .php script.",
            ));
        }
        if !src
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("php"))
        {
            return Err(CoreError::failed_fix(
                "Only .php files can be imported",
                format!("'{}' does not have a .php extension.", src.display()),
                "Select a valid Adminer .php plugin or driver file.",
            ));
        }
        let stem = src.file_stem().and_then(|s| s.to_str()).unwrap_or_default();
        let clean_id = sanitize_plugin_id(stem)?;
        let bytes = std::fs::read(&src).map_err(|e| CoreError::ServiceError(e.to_string()))?;
        let head = String::from_utf8_lossy(&bytes[..bytes.len().min(512)]);
        if !head.trim_start_matches('\u{feff}').contains("<?php") && !head.contains("<?") {
            return Err(CoreError::failed_fix(
                "File does not appear to be a PHP plugin",
                format!("'{}' does not start with a PHP opening tag.", src.display()),
                "Choose a valid Adminer plugin PHP file.",
            ));
        }

        let dir = self.ensure_adminer_plugins_dir()?;
        let target = dir.join(format!("{clean_id}.php"));
        let disabled = dir.join(format!("{clean_id}.php.disabled"));
        let tmp = dir.join(format!("{clean_id}.php.tmp"));
        ensure_path_inside_dir(&dir, &target)?;
        let normalized = normalize_compiled_plugin_php(&String::from_utf8_lossy(&bytes));

        std::fs::write(&tmp, normalized.as_bytes())
            .map_err(|e| CoreError::ServiceError(e.to_string()))?;
        std::fs::rename(&tmp, &target).map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            CoreError::ServiceError(e.to_string())
        })?;
        if disabled.exists() {
            let _ = std::fs::remove_file(disabled);
        }
        self.sync_adminer_wrapper_if_installed();
        Ok(self.list_adminer_plugins())
    }

    pub fn remove_adminer_plugin(&self, id: &str) -> Result<AdminerPluginsReport, CoreError> {
        let clean_id = sanitize_plugin_id(id)?;
        let dir = self.adminer_plugins_dir();
        for name in [
            format!("{clean_id}.php"),
            format!("{clean_id}.php.disabled"),
        ] {
            let p = dir.join(name);
            ensure_path_inside_dir(&dir, &p)?;
            if p.is_file() {
                std::fs::remove_file(&p).map_err(|e| {
                    CoreError::failed_fix(
                        "Could not remove Adminer plugin",
                        e.to_string(),
                        "Check write permissions in the OLS services folder.",
                    )
                })?;
            }
        }
        self.sync_adminer_wrapper_if_installed();
        Ok(self.list_adminer_plugins())
    }

    fn build_adminer_credential_env(&self) -> (Vec<(String, String)>, String) {
        let mut env = Vec::new();
        let mut hasher = Sha256::new();
        for engine in ["mariadb", "mysql", "postgres", "mongodb", "redis"] {
            let user = self.saved_db_username(engine);
            let pw = if !user.is_empty() {
                crate::secrets::get_secret(&format!("db.{engine}.{user}"))
                    .ok()
                    .flatten()
                    .filter(|s| !s.is_empty())
            } else {
                None
            }
            .or_else(|| {
                crate::secrets::get_secret(&format!("db.{engine}.password"))
                    .ok()
                    .flatten()
                    .filter(|s| !s.is_empty())
            });
            if let Some(pw) = pw {
                let key = format!("OLS_DB_PW_{}", engine.to_ascii_uppercase());
                hasher.update(key.as_bytes());
                hasher.update(b"=");
                hasher.update(pw.as_bytes());
                hasher.update(b"\n");
                env.push((key, pw));
            }
        }
        (env, format!("{:x}", hasher.finalize()))
    }

    fn saved_db_username(&self, engine: &str) -> String {
        let canonical = db_credential_engine(engine).unwrap_or(engine);
        let key = format!("database.credentials.{canonical}.username");
        self.settings
            .lock()
            .unwrap()
            .get(&key)
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| default_db_username(canonical).to_string())
    }

    pub(crate) fn adminer_select_limit(&self) -> u32 {
        self.settings
            .lock()
            .unwrap()
            .get("adminer.select_limit")
            .and_then(|v| v.as_u64())
            .and_then(|n| u32::try_from(n).ok())
            .filter(|n| (1..=10000).contains(n))
            .unwrap_or(50)
    }

    pub(crate) fn sync_adminer_select_limit_if_present(&self) {
        let serve_dir = self.paths.services_dir().join("adminer");
        if serve_dir.join("index.php").is_file() {
            self.sync_adminer_select_limit(&serve_dir);
        }
    }

    pub(crate) fn sync_adminer_select_limit(&self, serve_dir: &Path) {
        let limit_path = serve_dir.join("ols-select-limit.txt");
        let limit = self.adminer_select_limit();
        if let Err(err) = std::fs::write(&limit_path, limit.to_string()) {
            tracing::warn!(error = %err, path = %limit_path.display(), "failed to write Adminer default select limit");
        }
    }

    pub(crate) fn adminer_configured_port(&self) -> u16 {
        self.settings
            .lock()
            .unwrap()
            .get("adminer.port")
            .and_then(|v| v.as_u64())
            .and_then(|n| u16::try_from(n).ok())
            .filter(|p| *p >= 1024)
            .unwrap_or(DEFAULT_ADMINER_PORT)
    }

    pub(crate) fn adminer_autostart_enabled(&self) -> bool {
        self.settings
            .lock()
            .unwrap()
            .get("adminer.autostart")
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
    }

    fn installed_adminer_path(&self) -> Option<PathBuf> {
        let v = self
            .runtimes
            .installed_versions("adminer")
            .into_iter()
            .next()?;
        self.runtimes.binary_path("adminer", &v)
    }

    pub(crate) fn validate_adminer_port(&self, port: u16) -> Result<(), CoreError> {
        if port < 1024 {
            return Err(CoreError::failed_fix(
                "Invalid Adminer port",
                format!("Port {port} is reserved (must be between 1024 and 65535)."),
                "Choose a port between 1024 and 65535 (default: 18080).",
            ));
        }
        let current_adminer_port = {
            let guard = self.adminer_server.lock().unwrap();
            guard
                .filter(|(pid, _)| self.supervisor.is_alive(*pid))
                .map(|(_, p)| p)
        };
        if current_adminer_port == Some(port) {
            return Ok(());
        }
        for svc in self.services.list() {
            if svc.port == Some(port) {
                return Err(CoreError::failed_fix(
                    format!("Port {port} is already assigned"),
                    format!("{} is configured to use port {port}.", svc.name),
                    "Pick a different port for Adminer.",
                ));
            }
        }
        if !crate::port::port_is_free(port) {
            return Err(CoreError::failed_fix(
                format!("Port {port} is already in use"),
                format!("Another application is currently listening on 127.0.0.1:{port}."),
                "Close that app or choose another free port for Adminer.",
            ));
        }
        Ok(())
    }

    pub(crate) fn stop_adminer_server(&self) {
        let pid = {
            let mut guard = self.adminer_server.lock().unwrap();
            let mut hash_guard = self.adminer_env_hash.lock().unwrap();
            *hash_guard = None;
            guard.take().map(|(pid, _)| pid)
        };
        if let Some(pid) = pid {
            self.supervisor.stop(pid);
        }
    }

    pub(crate) fn adminer_service_status(&self) -> Option<crate::service::ServiceStatus> {
        let version = self
            .runtimes
            .installed_versions("adminer")
            .into_iter()
            .next()?;
        self.runtimes.binary_path("adminer", &version)?;
        let (running, active_port) = {
            let guard = self.adminer_server.lock().unwrap();
            match *guard {
                Some((pid, port)) if self.supervisor.is_alive(pid) => (true, port),
                _ => (false, self.adminer_configured_port()),
            }
        };
        let state = if running {
            crate::service::ServiceState::Running
        } else {
            crate::service::ServiceState::Stopped
        };
        let desired_state = if running || self.adminer_autostart_enabled() {
            crate::service::DesiredState::Running
        } else {
            crate::service::DesiredState::Stopped
        };
        Some(crate::service::ServiceStatus {
            id: "adminer".into(),
            name: "Adminer".into(),
            installed: true,
            running,
            state,
            desired_state,
            port: Some(active_port),
            original_port: None,
            port_status: None,
            kind: "database".into(),
            category: Some("database".into()),
            connection: Some(format!("http://127.0.0.1:{active_port}/")),
            healthy: running.then_some(true),
            version: Some(version),
            sites: None,
            log_source: None,
            sleeping: false,
        })
    }

    pub(crate) fn start_adminer_if_installed(&self) -> Result<Option<u16>, CoreError> {
        let Some(adminer_php) = self.installed_adminer_path() else {
            return Ok(None);
        };
        self.ensure_adminer_server(&adminer_php).map(Some)
    }

    pub(crate) fn restart_adminer_if_running(&self) -> Result<(), CoreError> {
        let desired_port = self.adminer_configured_port();
        let needs_restart = {
            let guard = self.adminer_server.lock().unwrap();
            matches!(*guard, Some((pid, port)) if self.supervisor.is_alive(pid) && port != desired_port)
        };
        if needs_restart {
            let _ = self.start_adminer_if_installed()?;
        }
        Ok(())
    }

    pub(crate) fn sync_adminer_theme_if_present(&self) {
        let serve_dir = self.paths.services_dir().join("adminer");
        if serve_dir.join("index.php").is_file() {
            self.sync_adminer_theme_css(&serve_dir);
            self.sync_adminer_select_limit(&serve_dir);
        }
    }

    pub(crate) fn sync_adminer_theme_css(&self, serve_dir: &Path) {
        const OLS_LOGO_LIGHT_PNG: &[u8] = include_bytes!("../../../src-tauri/icons/32x32.png");
        const OLS_LOGO_DARK_PNG: &[u8] = include_bytes!("../../../src-tauri/icons/dark/32x32.png");
        let css_path = serve_dir.join("ols-glassy.css");
        let logo_path = serve_dir.join("ols-logo.png");
        let js_path = serve_dir.join("ols-table-search.js");
        let theme_choice = self
            .settings
            .lock()
            .unwrap()
            .get("adminer.theme")
            .and_then(|v| v.as_str())
            .unwrap_or("ols-glassy")
            .to_string();
        let installed_ver = self
            .runtimes
            .installed_versions("adminer")
            .into_iter()
            .next();
        if !is_theme_compatible_with_version(installed_ver.as_deref()) {
            tracing::warn!(
                version = ?installed_ver,
                supported_major = SUPPORTED_THEME_ADMINER_MAJOR,
                "OLS Adminer theme paused because installed Adminer major version changed"
            );
            let _ = std::fs::remove_file(&css_path);
            let _ = std::fs::remove_file(&logo_path);
            let _ = std::fs::remove_file(&js_path);
            return;
        }
        if theme_choice.eq_ignore_ascii_case("classic") {
            let _ = std::fs::remove_file(&css_path);
            let _ = std::fs::remove_file(&logo_path);
            let _ = std::fs::remove_file(&js_path);
            return;
        }
        let tokens = self
            .settings
            .lock()
            .unwrap()
            .get("adminer.theme_tokens")
            .map(AdminerThemeTokens::from_json)
            .unwrap_or_default();
        let logo_bytes = if tokens.is_dark {
            OLS_LOGO_DARK_PNG
        } else {
            OLS_LOGO_LIGHT_PNG
        };
        if let Err(err) = std::fs::write(&logo_path, logo_bytes) {
            tracing::warn!(error = %err, path = %logo_path.display(), "failed to write Adminer OLS logo");
        }
        if let Err(err) = std::fs::write(&css_path, render_glassy_css(&tokens)) {
            tracing::warn!(error = %err, path = %css_path.display(), "failed to write Adminer OLS theme CSS");
        }
        if let Err(err) = std::fs::write(&js_path, OLS_TABLE_SEARCH_JS) {
            tracing::warn!(error = %err, path = %js_path.display(), "failed to write Adminer OLS table search JS");
        }
    }

    fn ensure_adminer_server(&self, adminer_php: &Path) -> Result<u16, CoreError> {
        let serve_dir = self.paths.services_dir().join("adminer");
        std::fs::create_dir_all(&serve_dir).map_err(|e| {
            CoreError::failed_fix(
                "Could not prepare Adminer runtime folder",
                e.to_string(),
                "Check write permissions in the OLS services folder.",
            )
        })?;
        if let Ok(plugins_dir) = self.ensure_adminer_plugins_dir() {
            normalize_existing_plugins_in_dir(&plugins_dir);
        }
        let index_path = serve_dir.join("index.php");
        std::fs::write(&index_path, render_wrapper_php(adminer_php)).map_err(|e| {
            CoreError::failed_fix(
                "Could not write Adminer wrapper",
                e.to_string(),
                "Check write permissions in the OLS services folder.",
            )
        })?;
        self.sync_adminer_theme_css(&serve_dir);
        self.sync_adminer_select_limit(&serve_dir);

        let desired_port = self.adminer_configured_port();
        let (cred_env, env_hash) = self.build_adminer_credential_env();
        let old_pid_to_stop = {
            let mut guard = self.adminer_server.lock().unwrap();
            let mut hash_guard = self.adminer_env_hash.lock().unwrap();
            if let Some((pid, port)) = *guard {
                if self.supervisor.is_alive(pid) {
                    if hash_guard.as_deref() == Some(env_hash.as_str()) && port == desired_port {
                        return Ok(port);
                    }
                    *guard = None;
                    *hash_guard = None;
                    Some(pid)
                } else {
                    *guard = None;
                    *hash_guard = None;
                    None
                }
            } else {
                None
            }
        };
        if let Some(pid) = old_pid_to_stop {
            self.supervisor.stop(pid);
            let wait = Instant::now();
            while self.supervisor.is_alive(pid) && wait.elapsed() < Duration::from_secs(2) {
                std::thread::sleep(Duration::from_millis(50));
            }
        }

        let php_exe = self.resolve_php_for_adminer().ok_or_else(|| {
            CoreError::failed_fix(
                "PHP is required to run Adminer",
                "Adminer is a PHP web application, and no PHP runtime is installed or configured.",
                "Install a PHP version from the Runtimes page, then open Adminer again.",
            )
        })?;

        let port = if crate::port::port_is_free(desired_port) {
            desired_port
        } else {
            let fallback = crate::port::next_available_port(desired_port).ok_or_else(|| {
                CoreError::failed_fix(
                    "No free port available for Adminer",
                    format!(
                        "Could not find an available loopback port starting at {desired_port}."
                    ),
                    "Close unused local servers or pick another Adminer port.",
                )
            })?;
            tracing::warn!(
                configured = desired_port,
                fallback,
                "configured Adminer port is busy; falling back to next free port"
            );
            fallback
        };

        let mut proc_env = cred_env;
        proc_env.push(("OLS_AUTO_TOKEN".into(), adminer_auto_token().to_string()));
        let pid = self.supervisor.start(ProcessSpec {
            name: "Adminer".into(),
            executable: php_exe.display().to_string(),
            args: vec![
                "-S".into(),
                format!("127.0.0.1:{port}"),
                "-t".into(),
                serve_dir.display().to_string(),
            ],
            cwd: Some(serve_dir.display().to_string()),
            env: proc_env,
            restart: None,
        });

        let started = Instant::now();
        while started.elapsed() < Duration::from_secs(15) {
            if !self.supervisor.is_alive(pid) {
                return Err(CoreError::failed_fix(
                    "Adminer failed to start",
                    "The local PHP built-in server exited before listening.",
                    "Open Logs for PHP output and ensure your selected PHP version runs properly.",
                ));
            }
            if !crate::port::port_is_free(port) {
                *crate::app::lock(&self.adminer_server) = Some((pid, port));
                *crate::app::lock(&self.adminer_env_hash) = Some(env_hash);
                return Ok(port);
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        self.supervisor.stop(pid);
        Err(CoreError::failed_fix(
            "Adminer timed out while starting",
            format!("The local PHP server did not start listening on 127.0.0.1:{port} within 15 seconds."),
            "Check Logs for PHP errors or try restarting Adminer on a different port.",
        ))
    }

    /// Downloads Adminer if needed, starts the loopback PHP server, and opens the target
    /// database in the user's default browser.
    pub fn open_adminer(
        &self,
        engine: &str,
        database: Option<&str>,
        path: Option<&str>,
    ) -> Result<String, CoreError> {
        let (_version, adminer_php) = self.ensure_adminer_installed()?;
        let port = self.ensure_adminer_server(&adminer_php)?;
        let db_port = self.services.effective_port(engine);
        let username = self.saved_db_username(engine);
        let enc_user = url_encode_component(&username);
        let url = match engine.to_ascii_lowercase().as_str() {
            "mongodb" | "mongo" => {
                if !self.adminer_plugins_dir().join("mongo.php").is_file() {
                    return Err(CoreError::failed_fix(
                        "MongoDB driver plugin is not enabled for Adminer",
                        "Adminer requires the optional mongo.php driver plugin to connect to MongoDB.",
                        "Open Runtimes -> Adminer -> Plugins & drivers and install/enable MongoDB Driver.",
                    ));
                }
                let p = db_port.unwrap_or(27017);
                let mut u = format!(
                    "http://127.0.0.1:{port}/?mongo={}&username={enc_user}&ols_auto=1&ols_engine=mongodb",
                    url_encode_component(&format!("127.0.0.1:{p}"))
                );
                if let Some(db) = database.filter(|s| !s.is_empty()) {
                    u.push_str("&db=");
                    u.push_str(&url_encode_component(db));
                }
                u
            }
            "redis" => {
                if !self.adminer_plugins_dir().join("redis.php").is_file() {
                    return Err(CoreError::failed_fix(
                        "Redis driver plugin is not enabled for Adminer",
                        "Adminer requires the optional redis.php driver plugin to connect to Redis.",
                        "Open Runtimes -> Adminer -> Plugins & drivers and install/enable Redis Driver.",
                    ));
                }
                let p = db_port.unwrap_or(6379);
                format!(
                    "http://127.0.0.1:{port}/?redis={}&username={enc_user}&ols_auto=1&ols_engine=redis",
                    url_encode_component(&format!("127.0.0.1:{p}"))
                )
            }
            _ => adminer_url_with_user(port, engine, db_port, database, path, &username)?,
        };
        let url = if url.contains("ols_auto=1") {
            format!("{url}&ols_token={}", adminer_auto_token())
        } else {
            url
        };
        self.open_url(&url)?;
        Ok(url)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_engine_specific_adminer_urls() {
        assert_eq!(
            adminer_url(18080, "mariadb", Some(3306), Some("shop"), None).unwrap(),
            "http://127.0.0.1:18080/?server=127.0.0.1%3A3306&username=root&db=shop"
        );
        assert_eq!(
            adminer_url(18080, "mysql", Some(3307), Some("app"), None).unwrap(),
            "http://127.0.0.1:18080/?server=127.0.0.1%3A3307&username=root&db=app"
        );
        assert_eq!(
            adminer_url(18080, "postgres", Some(5432), Some("pg"), None).unwrap(),
            "http://127.0.0.1:18080/?pgsql=127.0.0.1%3A5432&username=postgres&db=pg"
        );
        assert_eq!(
            adminer_url(18080, "sqlite", None, None, Some(r"C:\db\app.sqlite")).unwrap(),
            "http://127.0.0.1:18080/?sqlite=&username=&db=C%3A%5Cdb%5Capp.sqlite"
        );
        assert!(adminer_url(18080, "redis", None, None, None).is_err());
    }

    #[test]
    fn wrapper_php_enforces_loopback_and_extends_plugins() {
        let php = render_wrapper_php(Path::new(r"C:\OLS\runtimes\adminer\6.3.4\adminer.php"));
        assert!(php.contains("127.0.0.1"));
        assert!(php.contains("::1"));
        assert!(php.contains("HTTP_HOST"));
        assert!(php.contains("ols_auto"));
        assert!(php.contains("OLS_AUTO_TOKEN"));
        assert!(php.contains("hash_equals"));
        assert!(php.contains("$olsHost !== ''"));
        assert!(php.contains("session_write_close();"));
        assert!(php.contains("ols-glassy.css"));
        assert!(php.contains("public function css()"));
        assert!(php.contains("ols-table-search.js"));
        assert!(php.contains("public function head($dark = null)"));
        assert!(php.contains("public function selectLimitProcess()"));
        assert!(php.contains("ols-select-limit.txt"));
        assert!(php.contains("OLS_DB_PW_"));
        assert!(php.contains(r"C:\\OLS\\runtimes\\adminer\\6.3.4\\adminer.php"));
        assert!(php.contains("function adminer_object()"));
        assert!(php.contains("extends \\Adminer\\Plugins"));
        assert!(php.contains("public function login($login, $password)"));
        assert!(!php.contains("function login(string"));
    }

    #[test]
    fn adminer_url_with_user_encodes_username_and_adds_auto_login() {
        assert_eq!(
            adminer_url_with_user(18080, "mysql", Some(3307), Some("app"), None, "dev user")
                .unwrap(),
            "http://127.0.0.1:18080/?server=127.0.0.1%3A3307&username=dev%20user&ols_auto=1&ols_engine=mysql&db=app"
        );
        assert_eq!(
            adminer_url_with_user(
                18080,
                "postgres",
                Some(5432),
                None,
                None,
                "pgadmin_local"
            )
            .unwrap(),
            "http://127.0.0.1:18080/?pgsql=127.0.0.1%3A5432&username=pgadmin_local&ols_auto=1&ols_engine=postgres"
        );
    }

    #[test]
    fn glassy_css_uses_theme_tokens_and_rejects_css_injection() {
        let tokens = AdminerThemeTokens::from_json(&serde_json::json!({
            "mode": "dark",
            "background": "#0A1020",
            "primary": "red; } body { display: none",
            "card": "rgba(10, 16, 32, 0.72)",
            "radius": "url(https://evil.test/x)"
        }));
        let css = render_glassy_css(&tokens);
        assert!(css.contains("/* Adminer design ols-glassy */"));
        assert!(css.contains("--bg: #0A1020;"));
        assert!(css.contains("backdrop-filter: blur("));
        assert!(css.contains("content: \"OLS theme\";"));
        assert!(css.contains("ols-logo.png"));
        assert!(css.contains("Adminer · styled by OpenLocalServer"));
        assert!(!css.contains("red; }"));
        assert!(!css.contains("body { display: none"));
        assert!(!css.contains("evil.test"));
        assert!(OLS_TABLE_SEARCH_JS.contains("ols-col-filter"));
        assert!(OLS_TABLE_SEARCH_JS.contains("ols-sidebar-filter"));
        assert!(OLS_TABLE_SEARCH_JS.contains("ensureViewDataTab"));
        assert!(OLS_TABLE_SEARCH_JS.contains("isEditableTable"));
        assert!(!OLS_TABLE_SEARCH_JS.contains("innerHTML"));
    }

    #[test]
    fn theme_compatibility_guards_major_version_changes() {
        assert!(is_theme_compatible_with_version(None));
        assert!(is_theme_compatible_with_version(Some("6.3.4")));
        assert!(is_theme_compatible_with_version(Some("v6.9.1")));
        assert!(!is_theme_compatible_with_version(Some("7.0.0")));
        assert!(!is_theme_compatible_with_version(Some("5.4.0")));
    }

    #[test]
    fn sanitize_and_verify_plugin_inputs() {
        assert_eq!(
            sanitize_plugin_id("tables-filter").unwrap(),
            "tables-filter"
        );
        assert_eq!(
            sanitize_plugin_id("tables-filter.php.disabled").unwrap(),
            "tables-filter"
        );
        assert!(sanitize_plugin_id("../evil.php").is_err());
        assert!(sanitize_plugin_id("sub/dir.php").is_err());
        assert!(sanitize_plugin_id(".hidden").is_err());

        assert!(verify_sha256_bytes(
            "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824",
            b"hello"
        )
        .is_ok());
        assert!(verify_sha256_bytes("0000", b"hello").is_err());
    }

    #[test]
    fn lists_catalog_and_custom_plugins_and_drivers() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("adminer-plugins");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("tables-filter.php"), "<?php // active").unwrap();
        std::fs::write(dir.join("mongo.php.disabled"), "<?php // disabled driver").unwrap();
        std::fs::write(
            dir.join("my-custom-driver.php"),
            "<?php\nSqlDriver::$drivers['custom'] = 'Custom';",
        )
        .unwrap();

        let report = list_plugins_in_dir(&dir, Some("6.3.4".into()));
        let tf = report
            .plugins
            .iter()
            .find(|p| p.id == "tables-filter")
            .unwrap();
        assert!(tf.installed && tf.enabled && !tf.custom && tf.kind == "plugin");

        let mongo = report.plugins.iter().find(|p| p.id == "mongo").unwrap();
        assert!(mongo.installed && !mongo.enabled && !mongo.custom && mongo.kind == "driver");

        let custom = report
            .plugins
            .iter()
            .find(|p| p.id == "my-custom-driver")
            .unwrap();
        assert!(custom.installed && custom.enabled && custom.custom && custom.kind == "driver");
    }

    #[test]
    fn normalizes_driver_parameter_types_for_compiled_adminer() {
        let raw = r#"<?php
class Db extends SqlDb {
    function attach(array $server, string $username, #[\SensitiveParameter] string $password): string {
        return '';
    }
}
class Driver extends SqlDriver {
    function operators(?array $tableStatus): array { return []; }
    function select(string $table, array $select, array $where, array $group, array $order = [], int $limit = 1, ?int $page = 0, bool $print = false): Result {
        return new Result();
    }
}
"#;
        let normalized = normalize_compiled_plugin_php(raw);
        assert!(normalized.contains(
            "function attach(array $server, $username, #[\\SensitiveParameter] $password): string"
        ));
        assert!(normalized.contains("function operators($tableStatus): array"));
        assert!(normalized.contains(
            "function select($table, array $select, array $where, array $group, array $order = [], $limit = 1, $page = 0, $print = false): Result"
        ));
    }
}
