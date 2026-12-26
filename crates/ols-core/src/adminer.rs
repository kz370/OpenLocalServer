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
const ADMINER_PLUGIN_RAW_BASE: &str = "https://raw.githubusercontent.com/vrana/adminer/v6.3.4/";
const MAX_PLUGIN_BYTES: u64 = 2 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AdminerStatus {
    pub installed: bool,
    pub version: Option<String>,
    pub available_version: Option<String>,
    pub running_url: Option<String>,
    pub php_available: bool,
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

/// Renders the loopback-only PHP wrapper that loads the verified `adminer.php`,
/// loads persisted `adminer-plugins/` (both plugins and driver plugins), and permits
/// passwordless or keyring-backed loopback auto-login strictly for local databases.
pub fn render_wrapper_php(adminer_php_path: &Path) -> String {
    let escaped = adminer_php_path
        .display()
        .to_string()
        .replace('\\', "\\\\")
        .replace('\'', "\\'");
    format!(
        r#"<?php
// Generated by OpenLocalServer for Adminer. Do not edit.
$remote = $_SERVER['REMOTE_ADDR'] ?? '';
if ($remote !== '127.0.0.1' && $remote !== '::1') {{
    http_response_code(403);
    exit('Loopback access only.');
}}

// One-shot loopback auto-login seeded via process env from the OS keyring (never in URLs or files).
$olsHost = (string) ($_SERVER['HTTP_HOST'] ?? '');
$olsHostOk = $olsHost === '' || preg_match('/^(127\.0\.0\.1|localhost)(:\d+)?$/i', $olsHost) === 1;
if (
    $olsHostOk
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
            $olsServer = (string) $_GET[$olsDriver];
            $olsUser = (string) $_GET['username'];
            $olsLocal = $olsDriver === 'sqlite'
                || $olsServer === ''
                || preg_match('/^(127\.0\.0\.1|localhost)(:\d+)?$/i', $olsServer) === 1;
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
                }}
                // Close before requiring adminer.php so its session ini_set() calls do not warn.
                session_write_close();
            }}
        }}
    }}
}}

function adminer_object() {{
    return new class(null) extends \Adminer\Plugins {{
        public function login($login, $password) {{
            $driver = (string) ($_POST['auth']['driver'] ?? '');
            $server = (string) ($_POST['auth']['server']
                ?? ($_GET['server']
                ?? ($_GET['pgsql']
                ?? ($_GET['mongo']
                ?? ($_GET['redis']
                ?? ($_GET['elastic']
                ?? ($_GET['clickhouse'] ?? '')))))));
            $isLocal = $server === '' || preg_match('/^(127\.0\.0\.1|localhost)(:\d+)?$/i', $server) === 1;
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
            format!("SHA-256 mismatch (expected {expected_hex}, got {actual})."),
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
            let _ = std::fs::write(&path, normalized.as_bytes());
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

    AdminerPluginsReport {
        plugins_dir: plugins_dir.display().to_string(),
        adminer_version,
        plugins,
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
            let bytes = resp.bytes().await.map_err(|e| {
                CoreError::failed_fix(
                    format!("Failed to read Adminer plugin '{name}'"),
                    e.to_string(),
                    "Try again later.",
                )
            })?;
            Ok(bytes.to_vec())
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
        AdminerStatus {
            installed,
            version: installed.then_some(version).flatten(),
            available_version: latest_available_version(),
            running_url,
            php_available: self.resolve_php_for_adminer().is_some(),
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

        let (cred_env, env_hash) = self.build_adminer_credential_env();
        let old_pid_to_stop = {
            let mut guard = self.adminer_server.lock().unwrap();
            let mut hash_guard = self.adminer_env_hash.lock().unwrap();
            if let Some((pid, port)) = *guard {
                if self.supervisor.is_alive(pid) {
                    if hash_guard.as_deref() == Some(env_hash.as_str()) {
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
        }

        let php_exe = self.resolve_php_for_adminer().ok_or_else(|| {
            CoreError::failed_fix(
                "PHP is required to run Adminer",
                "Adminer is a PHP web application, and no PHP runtime is installed or configured.",
                "Install a PHP version from the Runtimes page, then open Adminer again.",
            )
        })?;

        let port = crate::port::next_available_port(DEFAULT_ADMINER_PORT).ok_or_else(|| {
            CoreError::failed_fix(
                "No free port available for Adminer",
                "Could not find an available loopback port starting at 18080.",
                "Close unused local servers and try again.",
            )
        })?;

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
            env: cred_env,
            restart: None,
        });

        let started = Instant::now();
        while started.elapsed() < Duration::from_secs(5) {
            if !self.supervisor.is_alive(pid) {
                return Err(CoreError::failed_fix(
                    "Adminer failed to start",
                    "The local PHP built-in server exited before listening.",
                    "Open Logs for PHP output and ensure your selected PHP version runs properly.",
                ));
            }
            if !crate::port::port_is_free(port) {
                *self.adminer_server.lock().unwrap() = Some((pid, port));
                *self.adminer_env_hash.lock().unwrap() = Some(env_hash);
                return Ok(port);
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        *self.adminer_server.lock().unwrap() = Some((pid, port));
        *self.adminer_env_hash.lock().unwrap() = Some(env_hash);
        Ok(port)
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
        assert!(php.contains("session_write_close();"));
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
