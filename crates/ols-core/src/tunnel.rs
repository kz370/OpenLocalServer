//! Public tunnels (§56–60): a local site reachable from the internet for a while, for
//! webhooks, OAuth callbacks and showing work to someone.
//!
//! Safety first (§59, §140):
//! - a tunnel only ever starts when asked (never at app start; a manifest must say
//!   `autostart: true`, and even then the first exposure needs a confirmation);
//! - the first start of each tunnel asks for an explicit "yes, make this public";
//! - databases, caches, mail and debugger ports are refused as targets unless the tunnel
//!   explicitly allows internal targets;
//! - provider tokens live in the Secrets Manager, reach the provider through environment
//!   variables (never the command line), and are scrubbed from the tunnel's log;
//! - optional access control (a username and password) is enforced by our own inspector
//!   proxy, so it works with every provider.
//!
//! Each provider is a [`TunnelProvider`]: how to find its program, how to start it for a
//! local port, and how to spot the public URL in its output. Every tunnel points the
//! provider at its own [`crate::inspector::Inspector`], which forwards to the site and
//! records the traffic (§110).

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};

use crate::app::Inner;
use crate::error::CoreError;
use crate::inspector::{Inspector, RecordedRequest, Target};
use crate::paths::AppPaths;
use crate::process::{ProcessId, ProcessSpec, RestartPolicy};

/// Ports that are never a tunnel target by default: databases, caches, mail, debuggers.
const INTERNAL_PORTS: &[(u16, &str)] = &[
    (3306, "MariaDB"),
    (5432, "PostgreSQL"),
    (27017, "MongoDB"),
    (6379, "Redis"),
    (1025, "Mailpit SMTP"),
    (8025, "Mailpit"),
    (9003, "Xdebug"),
    (9000, "PHP-FPM"),
];
const PUBLIC_ADDRESS_TIMEOUT_MS: u64 = 60_000;
const PUBLIC_ADDRESS_TIMEOUT: &str = "The provider has not reported a public address after 60 seconds. Open Logs for details, then stop and try again.";

fn err(msg: impl Into<String>) -> CoreError {
    CoreError::TunnelError(msg.into())
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TunnelConfig {
    pub id: String,
    #[serde(default)]
    pub project_id: Option<String>,
    pub name: String,
    /// cloudflare, ngrok, localtunnel.
    pub provider: String,
    /// The local site: "https://shop.test" or "http://127.0.0.1:8000".
    pub target: String,
    /// Username for the optional access control; its password is a secret.
    #[serde(default)]
    pub auth_user: Option<String>,
    /// Allow a database / cache / mail / debugger port as the target (off by default).
    #[serde(default)]
    pub allow_internal: bool,
    /// For a named Cloudflare tunnel: the public hostname configured in its dashboard.
    #[serde(default)]
    pub public_hostname: Option<String>,
    /// Set once the user confirmed that this tunnel makes the site public.
    #[serde(default)]
    pub acknowledged: bool,
    /// Reconnect a named Cloudflare tunnel after the supervised process exits.
    #[serde(default)]
    pub autostart: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderInfo {
    pub id: String,
    pub name: String,
    /// Found on this computer (its path), or `None` with `install_hint`.
    pub path: Option<String>,
    pub install_hint: String,
    /// Takes an account token (ngrok, a named Cloudflare tunnel).
    pub uses_token: bool,
    pub token_saved: bool,
    pub note: String,
    /// True when OLS can download and verify this provider automatically.
    #[serde(default)]
    pub installable: bool,
    /// Latest built-in/known catalog version available for one-click install.
    #[serde(default)]
    pub available_version: Option<String>,
    /// True when an OLS-managed binary is installed under `runtimes/`.
    #[serde(default)]
    pub installed_by_ols: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TunnelStatus {
    pub config: TunnelConfig,
    /// stopped, needs_confirmation, starting, connected, failed.
    pub state: String,
    pub public_url: Option<String>,
    pub started_ms: Option<u64>,
    pub requests: usize,
    pub last_request_ms: Option<u64>,
    pub latency_ms: Option<u64>,
    pub error: Option<String>,
    pub inspector_port: Option<u16>,
    pub has_password: bool,
    /// A warning for the confirmation dialog (what exactly becomes public).
    pub exposure: String,
}

// ------------------------------------------------------------------------ providers

/// §56's interface. `authenticate` is the token in the Secrets Manager; `create` is the
/// saved [`TunnelConfig`]; start / stop / status / public URL / logs go through the
/// process the command starts.
pub trait TunnelProvider: Send + Sync {
    fn id(&self) -> &'static str;
    fn name(&self) -> &'static str;
    fn program(&self) -> &'static str;
    fn install_hint(&self) -> &'static str;
    fn uses_token(&self) -> bool {
        false
    }
    fn note(&self) -> &'static str {
        ""
    }
    /// Arguments and environment to expose `127.0.0.1:port`.
    fn command(
        &self,
        port: u16,
        token: Option<&str>,
        config: &TunnelConfig,
    ) -> (Vec<String>, Vec<(String, String)>);
    /// The public URL, found in the program's output.
    fn find_url(&self, line: &str) -> Option<String>;
    /// Common install folders to look in besides PATH.
    fn known_paths(&self) -> Vec<PathBuf> {
        Vec::new()
    }
}

fn url_matching(line: &str, suffix: &str) -> Option<String> {
    static URL: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let re = URL.get_or_init(|| regex::Regex::new(r"https://[A-Za-z0-9.-]+").unwrap());
    re.find_iter(line)
        .map(|m| m.as_str().to_string())
        .find(|u| u.ends_with(suffix) || u.contains(&format!("{suffix}/")))
}

struct Cloudflare;
impl TunnelProvider for Cloudflare {
    fn id(&self) -> &'static str {
        "cloudflare"
    }
    fn name(&self) -> &'static str {
        "Cloudflare Tunnel"
    }
    fn program(&self) -> &'static str {
        "cloudflared"
    }
    fn install_hint(&self) -> &'static str {
        "Click Install to download cloudflared automatically, or run: winget install --id Cloudflare.cloudflared"
    }
    fn uses_token(&self) -> bool {
        true
    }
    fn note(&self) -> &'static str {
        "No account needed: a random trycloudflare.com address. Save a tunnel token for a named tunnel with your own hostname."
    }
    fn command(
        &self,
        port: u16,
        token: Option<&str>,
        config: &TunnelConfig,
    ) -> (Vec<String>, Vec<(String, String)>) {
        let url = format!("http://127.0.0.1:{port}");
        match token {
            // A named tunnel: its token goes in TUNNEL_TOKEN, never on the command line.
            Some(t)
                if config
                    .public_hostname
                    .as_deref()
                    .is_some_and(|h| !h.is_empty()) =>
            {
                (
                    vec!["tunnel".into(), "--no-autoupdate".into(), "run".into()],
                    vec![("TUNNEL_TOKEN".into(), t.into())],
                )
            }
            // Quick tunnels use `tunnel --url`; `run` is only for a named tunnel.
            _ => (
                vec![
                    "tunnel".into(),
                    "--no-autoupdate".into(),
                    "--url".into(),
                    url,
                ],
                vec![],
            ),
        }
    }
    fn find_url(&self, line: &str) -> Option<String> {
        url_matching(line, ".trycloudflare.com").filter(|u| !u.contains("api.trycloudflare.com"))
    }
    fn known_paths(&self) -> Vec<PathBuf> {
        vec![
            PathBuf::from(r"C:\Program Files (x86)\cloudflared\cloudflared.exe"),
            PathBuf::from(r"C:\Program Files\cloudflared\cloudflared.exe"),
        ]
    }
}

struct Ngrok;
impl TunnelProvider for Ngrok {
    fn id(&self) -> &'static str {
        "ngrok"
    }
    fn name(&self) -> &'static str {
        "ngrok"
    }
    fn program(&self) -> &'static str {
        "ngrok"
    }
    fn install_hint(&self) -> &'static str {
        "Install it with: winget install --id ngrok.ngrok, then save your authtoken here."
    }
    fn uses_token(&self) -> bool {
        true
    }
    fn note(&self) -> &'static str {
        "Needs a free ngrok account; its authtoken is kept in Windows Credential Manager."
    }
    fn command(
        &self,
        port: u16,
        token: Option<&str>,
        _config: &TunnelConfig,
    ) -> (Vec<String>, Vec<(String, String)>) {
        let env = token
            .map(|t| vec![("NGROK_AUTHTOKEN".to_string(), t.to_string())])
            .unwrap_or_default();
        (
            vec![
                "http".into(),
                format!("127.0.0.1:{port}"),
                "--log".into(),
                "stdout".into(),
                "--log-format".into(),
                "logfmt".into(),
            ],
            env,
        )
    }
    fn find_url(&self, line: &str) -> Option<String> {
        url_matching(line, ".ngrok-free.app")
            .or_else(|| url_matching(line, ".ngrok.app"))
            .or_else(|| url_matching(line, ".ngrok.io"))
            .or_else(|| url_matching(line, ".ngrok-free.dev"))
    }
    fn known_paths(&self) -> Vec<PathBuf> {
        std::env::var_os("LOCALAPPDATA")
            .map(|d| vec![PathBuf::from(d).join(r"Microsoft\WinGet\Links\ngrok.exe")])
            .unwrap_or_default()
    }
}

struct LocalTunnel;
impl TunnelProvider for LocalTunnel {
    fn id(&self) -> &'static str {
        "localtunnel"
    }
    fn name(&self) -> &'static str {
        "LocalTunnel"
    }
    fn program(&self) -> &'static str {
        "npx"
    }
    fn install_hint(&self) -> &'static str {
        "Runs through npx, so it needs Node.js (install it on the Runtimes page)."
    }
    fn note(&self) -> &'static str {
        "No account; visitors see a reminder page on first visit (loca.lt)."
    }
    fn command(
        &self,
        port: u16,
        _token: Option<&str>,
        _config: &TunnelConfig,
    ) -> (Vec<String>, Vec<(String, String)>) {
        (
            vec![
                "--yes".into(),
                "localtunnel".into(),
                "--port".into(),
                port.to_string(),
                "--local-host".into(),
                "127.0.0.1".into(),
            ],
            vec![],
        )
    }
    fn find_url(&self, line: &str) -> Option<String> {
        url_matching(line, ".loca.lt")
    }
}

/// For tests: "connects" at once, with the inspector itself as the public URL.
struct Mock;
impl TunnelProvider for Mock {
    fn id(&self) -> &'static str {
        "mock"
    }
    fn name(&self) -> &'static str {
        "Test provider"
    }
    fn program(&self) -> &'static str {
        ""
    }
    fn install_hint(&self) -> &'static str {
        ""
    }
    fn command(
        &self,
        _port: u16,
        _token: Option<&str>,
        _config: &TunnelConfig,
    ) -> (Vec<String>, Vec<(String, String)>) {
        (vec![], vec![])
    }
    fn find_url(&self, _line: &str) -> Option<String> {
        None
    }
}

pub fn providers() -> Vec<Box<dyn TunnelProvider>> {
    vec![Box::new(Cloudflare), Box::new(Ngrok), Box::new(LocalTunnel)]
}

fn provider(id: &str) -> Option<Box<dyn TunnelProvider>> {
    if id == "mock" {
        return Some(Box::new(Mock));
    }
    providers().into_iter().find(|p| p.id() == id)
}

fn token_key(provider: &str) -> String {
    format!("tunnel.{provider}.token")
}

fn password_key(id: &str) -> String {
    format!("tunnel.{id}.password")
}

/// `Basic <base64(user:pass)>`, what the inspector expects.
fn basic_auth(user: &str, pass: &str) -> String {
    const T: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let input = format!("{user}:{pass}").into_bytes();
    let mut out = String::new();
    for chunk in input.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = (b[0] as u32) << 16 | (b[1] as u32) << 8 | b[2] as u32;
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(T[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    format!("Basic {out}")
}

/// Finds a program on PATH (with `.exe` / `.cmd`), then in its usual install folders.
fn find_program(name: &str, extra: &[PathBuf]) -> Option<PathBuf> {
    if name.is_empty() {
        return None;
    }
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        for ext in ["exe", "cmd", "bat"] {
            let p = dir.join(format!("{name}.{ext}"));
            if p.is_file() {
                return Some(p);
            }
        }
    }
    extra.iter().find(|p| p.is_file()).cloned()
}

// ------------------------------------------------------------------------ store + manager

struct Live {
    inspector: Inspector,
    process: Option<ProcessId>,
    provider: String,
    started_ms: u64,
    public_url: Option<String>,
    latency_ms: Option<u64>,
    error: Option<String>,
    /// Secret values to scrub from the log.
    secrets: Vec<String>,
}

pub struct TunnelManager {
    paths: AppPaths,
    configs: Mutex<Vec<TunnelConfig>>,
    live: Mutex<HashMap<String, Live>>,
    /// Tunnels being started right now. A second start of the same tunnel waits for the
    /// first instead of launching a second provider (see `begin_start`).
    starting: Mutex<std::collections::HashSet<String>>,
    started: std::sync::Condvar,
    runtime: Arc<tokio::runtime::Runtime>,
}

/// Held for the whole of one `start_tunnel`; dropping it lets a waiting start go on.
struct StartGuard<'a> {
    mgr: &'a TunnelManager,
    id: String,
}

impl Drop for StartGuard<'_> {
    fn drop(&mut self) {
        self.mgr
            .starting
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&self.id);
        self.mgr.started.notify_all();
    }
}

impl TunnelManager {
    /// One start per tunnel at a time. A start that arrives while another runs waits for
    /// it, then sees the tunnel already live and only reports its status.
    fn begin_start(&self, id: &str) -> StartGuard<'_> {
        let mut starting = self.starting.lock().unwrap_or_else(|e| e.into_inner());
        while starting.contains(id) {
            starting = self
                .started
                .wait(starting)
                .unwrap_or_else(|e| e.into_inner());
        }
        starting.insert(id.to_string());
        StartGuard {
            mgr: self,
            id: id.to_string(),
        }
    }
    pub fn new(paths: &AppPaths) -> Self {
        let loaded: Vec<TunnelConfig> = crate::db::load_docs(paths, "tunnels").unwrap_or_default();
        let mut configs: Vec<TunnelConfig> = Vec::new();
        let mut seen = std::collections::HashSet::new();
        let mut had_dups = false;
        for c in loaded {
            let prov = c.provider.trim().to_ascii_lowercase();
            let site = tunnel_site_key(&c);
            if seen.insert((site, prov)) {
                configs.push(c);
            } else {
                had_dups = true;
            }
        }
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("ols-inspector")
            .enable_all()
            .build()
            .expect("failed to start the tunnel runtime");
        let mgr = Self {
            paths: paths.clone(),
            configs: Mutex::new(configs),
            live: Mutex::new(HashMap::new()),
            starting: Mutex::new(std::collections::HashSet::new()),
            started: std::sync::Condvar::new(),
            runtime: Arc::new(runtime),
        };
        if had_dups {
            let _ = mgr.persist(&mgr.configs.lock().unwrap());
        }
        mgr
    }

    fn persist(&self, configs: &[TunnelConfig]) -> Result<(), CoreError> {
        let refs: Vec<(String, &TunnelConfig)> =
            configs.iter().map(|c| (c.id.clone(), c)).collect();
        crate::db::save_docs(&self.paths, "tunnels", &refs)
    }

    pub fn any_running(&self) -> bool {
        !self.live.lock().unwrap().is_empty()
    }
}

/// Host and port of a target URL, for the safety checks.
fn parse_target(target: &str) -> Result<reqwest::Url, CoreError> {
    let url = reqwest::Url::parse(target.trim()).map_err(|_| {
        err(format!(
            "\"{target}\" is not a URL like https://shop.test or http://127.0.0.1:8000"
        ))
    })?;
    if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none() {
        return Err(err("the target must be an http:// or https:// address"));
    }
    Ok(url)
}

/// Derives a normalized identity string for the site that this tunnel serves.
/// Handles target URLs with local hostnames (e.g. `http://gymos.test`),
/// target URLs with 127.0.0.1 where the site name is in `name` (e.g. `Broadcast gymos.test`),
/// `public_hostname`, `project_id`, or generated slug.
pub fn tunnel_site_key(t: &TunnelConfig) -> String {
    // 1. If project_id is present and not empty
    if let Some(ref p) = t.project_id {
        let p_clean = p.trim().to_ascii_lowercase();
        if !p_clean.is_empty() {
            return format!("project:{p_clean}");
        }
    }
    // 2. Check target host
    if let Ok(u) = parse_target(&t.target) {
        if let Some(h) = u.host_str() {
            let h_clean = h.trim().to_ascii_lowercase();
            if !matches!(
                h_clean.as_str(),
                "127.0.0.1" | "localhost" | "::1" | "[::1]"
            ) && !h_clean.is_empty()
            {
                return format!("host:{h_clean}");
            }
        }
    }
    // 3. Check name (e.g. "Broadcast gymos.test" -> "gymos.test")
    let name_clean = t
        .name
        .trim()
        .strip_prefix("Broadcast ")
        .or_else(|| t.name.trim().strip_prefix("broadcast "))
        .unwrap_or(t.name.trim())
        .trim()
        .to_ascii_lowercase();
    if !name_clean.is_empty()
        && name_clean != "tunnel"
        && !matches!(name_clean.as_str(), "127.0.0.1" | "localhost")
    {
        return format!("host:{name_clean}");
    }
    // 4. Check public_hostname
    if let Some(ref ph) = t.public_hostname {
        let ph_clean = ph.trim().to_ascii_lowercase();
        if !ph_clean.is_empty() {
            return format!("host:{ph_clean}");
        }
    }
    // 5. Check id prefix (e.g. "broadcast-gymos-test-1234" -> "gymos-test")
    let id_clean = t.id.trim().to_ascii_lowercase();
    let stripped_id = id_clean.strip_prefix("broadcast-").unwrap_or(&id_clean);
    if let Some((prefix, _)) = stripped_id.rsplit_once('-') {
        if !prefix.is_empty() && prefix != "tunnel" {
            return format!("slug:{prefix}");
        }
    }

    // Fallback: full normalized target
    format!(
        "target:{}",
        t.target.trim().trim_end_matches('/').to_ascii_lowercase()
    )
}

pub fn is_same_site(a: &TunnelConfig, b: &TunnelConfig) -> bool {
    let key_a = tunnel_site_key(a);
    let key_b = tunnel_site_key(b);
    if key_a == key_b {
        return true;
    }
    // Direct project_id match
    if let (Some(pa), Some(pb)) = (&a.project_id, &b.project_id) {
        if !pa.trim().is_empty() && pa.trim().eq_ignore_ascii_case(pb.trim()) {
            return true;
        }
    }
    // Check if one's key is a slug of the other's host (e.g. "slug:gymos-test" and "host:gymos.test")
    let norm = |k: &str| k.replace(['.', '-', '_', ':'], "");
    if !key_a.is_empty() && !key_b.is_empty() && norm(&key_a) == norm(&key_b) {
        return true;
    }
    false
}

impl Inner {
    pub fn tunnel_providers(&self) -> Vec<ProviderInfo> {
        let cf_catalog_version = crate::catalog::builtin_catalog()
            .into_iter()
            .filter(|m| m.id == "cloudflared")
            .max_by(|a, b| crate::runtime::compare_versions(a.version, b.version))
            .map(|m| m.version.to_string());
        let cf_managed = !self.runtimes.installed_versions("cloudflared").is_empty();
        providers()
            .into_iter()
            .map(|p| {
                let is_cf = p.id() == "cloudflare";
                ProviderInfo {
                    id: p.id().into(),
                    name: p.name().into(),
                    path: self
                        .provider_program(p.as_ref())
                        .map(|x| x.display().to_string()),
                    install_hint: p.install_hint().into(),
                    uses_token: p.uses_token(),
                    token_saved: p.uses_token()
                        && crate::secrets::get_secret(&token_key(p.id()))
                            .ok()
                            .flatten()
                            .is_some(),
                    note: p.note().into(),
                    installable: is_cf,
                    available_version: is_cf.then(|| cf_catalog_version.clone()).flatten(),
                    installed_by_ols: is_cf && cf_managed,
                }
            })
            .collect()
    }

    fn provider_program(&self, p: &dyn TunnelProvider) -> Option<PathBuf> {
        if let Some(c) = self
            .custom_installs
            .lock()
            .unwrap()
            .resolve(p.program(), None)
        {
            return Some(PathBuf::from(&c.path));
        }
        if p.id() == "cloudflare" {
            for version in self.runtimes.installed_versions("cloudflared") {
                if let Some(bin) = self.runtimes.binary_path("cloudflared", &version) {
                    return Some(bin);
                }
            }
        }
        find_program(p.program(), &p.known_paths())
    }

    pub fn tunnels_for(&self, project_id: &str) -> Vec<TunnelConfig> {
        self.tunnels
            .configs
            .lock()
            .unwrap()
            .iter()
            .filter(|t| t.project_id.as_deref() == Some(project_id))
            .cloned()
            .collect()
    }

    /// What starting this tunnel would expose, in words, for the confirmation dialog.
    fn exposure(&self, c: &TunnelConfig) -> String {
        let project = c
            .project_id
            .as_ref()
            .and_then(|p| self.projects.lock().unwrap().get(p))
            .map(|p| format!(" ({})", p.name))
            .unwrap_or_default();
        format!("Anyone with the public address will be able to open {}{project}. Only start it while you need it, and stop it when you are done.", c.target)
    }

    fn check_target(&self, c: &TunnelConfig) -> Result<(), CoreError> {
        let url = parse_target(&c.target)?;
        let host = url.host_str().unwrap_or_default().to_ascii_lowercase();
        let port = url.port_or_known_default().unwrap_or(80);
        let local = matches!(host.as_str(), "127.0.0.1" | "localhost" | "::1" | "[::1]");
        if local && !c.allow_internal {
            if let Some((_, what)) = INTERNAL_PORTS.iter().find(|(p, _)| *p == port) {
                return Err(err(format!("port {port} is {what}. Databases, caches, mail and debuggers are never made public unless the tunnel allows internal targets.")));
            }
        }
        if !local && self.domains.lock().unwrap().get(&host).is_none() {
            return Err(err(format!(
                "{host} is not one of your sites. Tunnels point at your own sites or 127.0.0.1."
            )));
        }
        Ok(())
    }

    pub fn save_tunnel(&self, mut c: TunnelConfig) -> Result<TunnelConfig, CoreError> {
        if provider(&c.provider).is_none() {
            return Err(err(format!("unknown tunnel provider \"{}\"", c.provider)));
        }
        self.check_target(&c)?;
        if c.name.trim().is_empty() {
            c.name = parse_target(&c.target)?
                .host_str()
                .unwrap_or("tunnel")
                .to_string();
        }
        if c.id.is_empty() {
            c.id = format!(
                "{}-{}",
                crate::domain::slugify(&c.name),
                &format!("{:x}", now_ms())[6..]
            );
        }
        let mut configs = self.tunnels.configs.lock().unwrap();

        // Enforce: A site can only have at most one tunnel instance per provider
        let duplicate = configs.iter().find(|x| {
            x.id != c.id && x.provider.eq_ignore_ascii_case(&c.provider) && is_same_site(x, &c)
        });
        if let Some(dup) = duplicate {
            let prov_name = provider(&c.provider)
                .map(|p| p.name())
                .unwrap_or(&c.provider);
            return Err(err(format!(
                "This site already has a {prov_name} tunnel (\"{dup_name}\"). A site can only have one tunnel per provider.",
                dup_name = dup.name
            )));
        }

        match configs.iter_mut().find(|x| x.id == c.id) {
            Some(x) => {
                // Changing where a tunnel points needs the confirmation again.
                if x.target != c.target || x.provider != c.provider {
                    c.acknowledged = false;
                } else {
                    c.acknowledged = c.acknowledged || x.acknowledged;
                }
                *x = c.clone();
            }
            None => {
                c.acknowledged = false;
                configs.push(c.clone());
            }
        }
        self.tunnels.persist(&configs)?;
        Ok(c)
    }

    pub fn remove_tunnel(&self, id: &str) -> Result<(), CoreError> {
        self.stop_tunnel(id);
        let mut configs = self.tunnels.configs.lock().unwrap();
        configs.retain(|t| t.id != id);
        self.tunnels.persist(&configs)?;
        let _ = crate::secrets::delete_secret(&password_key(id));
        Ok(())
    }

    pub fn set_tunnel_password(&self, id: &str, password: Option<&str>) -> Result<(), CoreError> {
        match password.filter(|p| !p.is_empty()) {
            Some(p) => crate::secrets::set_secret(&password_key(id), p).map_err(err),
            None => crate::secrets::delete_secret(&password_key(id)).map_err(err),
        }
    }

    pub fn set_tunnel_token(
        &self,
        provider_id: &str,
        token: Option<&str>,
    ) -> Result<(), CoreError> {
        match token.filter(|t| !t.trim().is_empty()) {
            Some(t) => crate::secrets::set_secret(&token_key(provider_id), t.trim()).map_err(err),
            None => crate::secrets::delete_secret(&token_key(provider_id)).map_err(err),
        }
    }

    /// Starts a tunnel. The first time, `confirm_exposure` must be true (§59: warn before
    /// first exposure); otherwise the status comes back as `needs_confirmation`.
    pub fn start_tunnel(
        &self,
        id: &str,
        confirm_exposure: bool,
    ) -> Result<TunnelStatus, CoreError> {
        // Checked and inserted under one guard: two starts never both launch a provider.
        let _starting = self.tunnels.begin_start(id);
        let mut c = self
            .tunnels
            .configs
            .lock()
            .unwrap()
            .iter()
            .find(|t| t.id == id)
            .cloned()
            .ok_or_else(|| err(format!("no tunnel \"{id}\"")))?;
        if self.tunnels.live.lock().unwrap().contains_key(id) {
            return self.tunnel_status(id);
        }
        if !c.acknowledged {
            if !confirm_exposure {
                let mut s = self.tunnel_status(id)?;
                s.state = "needs_confirmation".into();
                return Ok(s);
            }
            c.acknowledged = true;
            let mut configs = self.tunnels.configs.lock().unwrap();
            if let Some(x) = configs.iter_mut().find(|x| x.id == id) {
                x.acknowledged = true;
            }
            self.tunnels.persist(&configs)?;
        }
        self.check_target(&c)?;
        let p = provider(&c.provider)
            .ok_or_else(|| err(format!("unknown tunnel provider \"{}\"", c.provider)))?;

        // The inspector sits between the provider and the site.
        let url = parse_target(&c.target)?;
        let host = url.host_str().unwrap_or_default().to_string();
        let cfg = self.web_config();
        let domain_match = {
            let doms = self.domains.lock().unwrap();
            doms.get(&host).or_else(|| {
                c.project_id.as_deref().and_then(|pid| {
                    doms.list()
                        .into_iter()
                        .find(|d| d.project_id.as_deref() == Some(pid))
                })
            })
        };
        let actual_host = domain_match
            .as_ref()
            .map(|d| d.hostname.clone())
            .unwrap_or_else(|| host.clone());
        let ours =
            domain_match.is_some() || self.domains.lock().unwrap().get(&actual_host).is_some();
        let resolve = ours.then(|| {
            std::net::SocketAddr::from((
                [127, 0, 0, 1],
                if url.scheme() == "https" {
                    cfg.https_port()
                } else {
                    cfg.http_port()
                },
            ))
        });
        let target_host = if ours {
            actual_host.clone()
        } else {
            host.clone()
        };
        let base = if ours {
            format!("{}://{actual_host}", url.scheme())
        } else {
            c.target.trim_end_matches('/').to_string()
        };
        let ca = std::fs::read(self.certs.ca_info().cert_path).ok();
        let mut inspector = Inspector::start(
            self.tunnels.runtime.clone(),
            Target {
                base,
                host: target_host,
            },
            resolve,
            ca,
        )
        .map_err(err)?;
        let password = crate::secrets::get_secret(&password_key(id)).ok().flatten();
        let mut secrets = Vec::new();
        if let (Some(user), Some(pass)) = (
            c.auth_user.as_deref().filter(|u| !u.is_empty()),
            password.as_deref(),
        ) {
            inspector.require_auth(basic_auth(user, pass));
            secrets.push(pass.to_string());
        }

        let token = if p.uses_token() {
            crate::secrets::get_secret(&token_key(p.id())).map_err(err)?
        } else {
            None
        };
        if c.provider == "cloudflare"
            && c.public_hostname.as_deref().is_some_and(|h| !h.is_empty())
            && token.is_none()
        {
            return Err(err("a named Cloudflare tunnel needs its saved tunnel token. Add it in Tunnels → Providers."));
        }
        if c.provider == "ngrok" && token.is_none() {
            return Err(err(
                "ngrok needs your authtoken. Save it in the tunnel's provider settings first.",
            ));
        }
        if let Some(t) = &token {
            secrets.push(t.clone());
        }
        let (args, env) = p.command(inspector.port, token.as_deref(), &c);
        let process = if c.provider == "mock" {
            None
        } else {
            let (exe, args, mut env_all) = if c.provider == "localtunnel" {
                let (exe, full, env2) =
                    self.project_program("npx", &args, c.project_id.as_deref())?;
                (exe, full, env2)
            } else {
                let exe = self.provider_program(p.as_ref()).ok_or_else(|| {
                    err(format!("{} was not found. {}", p.name(), p.install_hint()))
                })?;
                (exe, args, Vec::new())
            };
            env_all.extend(env);
            Some(
                self.supervisor.start(ProcessSpec {
                    name: format!("Tunnel: {} ({})", c.name, p.name()),
                    executable: exe.display().to_string(),
                    args,
                    cwd: None,
                    env: env_all,
                    restart: (c.autostart
                        && c.provider == "cloudflare"
                        && c.public_hostname.is_some())
                    .then_some(RestartPolicy {
                        max_retries: 10,
                        delay_ms: 5000,
                    }),
                }),
            )
        };
        let public_url = if c.provider == "mock" {
            Some(format!("http://127.0.0.1:{}", inspector.port))
        } else {
            c.public_hostname
                .clone()
                .filter(|h| !h.is_empty() && token.is_some())
                .map(|h| format!("https://{h}"))
        };
        tracing::info!(tunnel = %c.name, provider = %c.provider, target = %c.target, "tunnel started");
        self.tunnels.live.lock().unwrap().insert(
            id.to_string(),
            Live {
                inspector,
                process,
                provider: c.provider.clone(),
                started_ms: now_ms(),
                public_url,
                latency_ms: None,
                error: None,
                secrets,
            },
        );
        self.tunnel_status(id)
    }

    pub fn stop_tunnel(&self, id: &str) {
        if let Some(live) = self.tunnels.live.lock().unwrap().remove(id) {
            if let Some(p) = live.process {
                self.supervisor.stop(p);
            }
            tracing::info!(tunnel = %id, "tunnel stopped");
        }
    }

    pub fn stop_all_tunnels(&self) {
        let ids: Vec<String> = self.tunnels.live.lock().unwrap().keys().cloned().collect();
        for id in ids {
            self.stop_tunnel(&id);
        }
    }

    /// Reads the provider's output for the public URL and notices a provider that quit.
    fn refresh_live(&self, id: &str) {
        let mut live = self.tunnels.live.lock().unwrap();
        let Some(l) = live.get_mut(id) else { return };
        let Some(pid) = l.process else { return };
        let Some(p) = provider(&l.provider) else {
            return;
        };
        if l.public_url.is_none() {
            l.public_url = self
                .supervisor
                .recent_output(pid)
                .iter()
                .rev()
                .find_map(|line| p.find_url(line));
            if l.public_url.is_some() && l.error.as_deref() == Some(PUBLIC_ADDRESS_TIMEOUT) {
                l.error = None;
            } else if l.public_url.is_none()
                && l.error.is_none()
                && now_ms().saturating_sub(l.started_ms) >= PUBLIC_ADDRESS_TIMEOUT_MS
            {
                l.error = Some(PUBLIC_ADDRESS_TIMEOUT.into());
            }
        }
        if !self.supervisor.is_alive(pid) && l.error.is_none() {
            let last = self
                .supervisor
                .recent_output(pid)
                .into_iter()
                .rev()
                .find(|x| !x.trim().is_empty())
                .unwrap_or_default();
            let mut msg = format!("{} stopped: {last}", p.name());
            for s in &l.secrets {
                msg = msg.replace(s.as_str(), "[redacted]");
            }
            l.error = Some(msg);
        }
    }

    pub fn tunnel_status(&self, id: &str) -> Result<TunnelStatus, CoreError> {
        let c = self
            .tunnels
            .configs
            .lock()
            .unwrap()
            .iter()
            .find(|t| t.id == id)
            .cloned()
            .ok_or_else(|| err(format!("no tunnel \"{id}\"")))?;
        self.refresh_live(id);
        let has_password = c.auth_user.as_deref().is_some_and(|u| !u.is_empty())
            && crate::secrets::get_secret(&password_key(id))
                .ok()
                .flatten()
                .is_some();
        let exposure = self.exposure(&c);
        let live = self.tunnels.live.lock().unwrap();
        Ok(match live.get(id) {
            Some(l) => TunnelStatus {
                state: if l.error.is_some() {
                    "failed"
                } else if l.public_url.is_some() {
                    "connected"
                } else {
                    "starting"
                }
                .into(),
                public_url: l.public_url.clone(),
                started_ms: Some(l.started_ms),
                requests: l.inspector.count(),
                last_request_ms: l.inspector.last_request_ms(),
                latency_ms: l.latency_ms,
                error: l.error.clone(),
                inspector_port: Some(l.inspector.port),
                has_password,
                exposure,
                config: c,
            },
            None => TunnelStatus {
                state: "stopped".into(),
                public_url: None,
                started_ms: None,
                requests: 0,
                last_request_ms: None,
                latency_ms: None,
                error: None,
                inspector_port: None,
                has_password,
                exposure,
                config: c,
            },
        })
    }

    pub fn prune_duplicate_tunnels(&self) {
        let mut to_remove = Vec::new();
        {
            let configs = self.tunnels.configs.lock().unwrap();
            let mut seen: std::collections::HashSet<(String, String)> =
                std::collections::HashSet::new();
            for c in configs.iter() {
                let site = tunnel_site_key(c);
                let prov = c.provider.trim().to_ascii_lowercase();
                if !seen.insert((site, prov)) {
                    to_remove.push(c.id.clone());
                }
            }
        }
        for id in to_remove {
            let _ = self.remove_tunnel(&id);
        }
    }

    pub fn list_tunnels(&self) -> Vec<TunnelStatus> {
        self.prune_duplicate_tunnels();
        let ids: Vec<String> = self
            .tunnels
            .configs
            .lock()
            .unwrap()
            .iter()
            .map(|t| t.id.clone())
            .collect();
        ids.iter()
            .filter_map(|id| self.tunnel_status(id).ok())
            .collect()
    }

    /// §60 latency: one request through the public URL, timed.
    pub fn check_tunnel(&self, id: &str) -> Result<TunnelStatus, CoreError> {
        let url = self
            .tunnel_status(id)?
            .public_url
            .ok_or_else(|| err("the tunnel has no public address yet"))?;
        let started = std::time::Instant::now();
        let ok = self.runtimes.fetch(&url).is_ok();
        let ms = started.elapsed().as_millis() as u64;
        if let Some(l) = self.tunnels.live.lock().unwrap().get_mut(id) {
            l.latency_ms = ok.then_some(ms);
        }
        if !ok {
            return Err(err(format!("{url} did not answer through the provider")));
        }
        self.tunnel_status(id)
    }

    /// The provider's output, with tokens and passwords scrubbed (§59, §141).
    pub fn tunnel_log(&self, id: &str) -> Vec<String> {
        let live = self.tunnels.live.lock().unwrap();
        let Some(l) = live.get(id) else {
            return vec!["The tunnel is not running.".into()];
        };
        let Some(p) = l.process else { return vec![] };
        self.supervisor
            .recent_output(p)
            .into_iter()
            .map(|line| {
                let mut line = crate::logging::redact_value("line", &line);
                for s in &l.secrets {
                    line = line.replace(s.as_str(), "[redacted]");
                }
                line
            })
            .collect()
    }

    fn with_inspector<T>(
        &self,
        id: &str,
        f: impl FnOnce(&Inspector) -> Result<T, String>,
    ) -> Result<T, CoreError> {
        let live = self.tunnels.live.lock().unwrap();
        let l = live
            .get(id)
            .ok_or_else(|| err("the tunnel is not running"))?;
        f(&l.inspector).map_err(err)
    }

    pub fn tunnel_requests(&self, id: &str) -> Result<Vec<RecordedRequest>, CoreError> {
        self.with_inspector(id, |i| Ok(i.requests()))
    }

    pub fn clear_tunnel_requests(&self, id: &str) -> Result<(), CoreError> {
        self.with_inspector(id, |i| {
            i.clear();
            Ok(())
        })
    }

    pub fn replay_tunnel_request(
        &self,
        id: &str,
        request_id: u64,
    ) -> Result<RecordedRequest, CoreError> {
        // The inspector is used outside the lock: a replay can take a while.
        let inspector_port = self.with_inspector(id, |i| Ok(i.port))?;
        let _ = inspector_port;
        let live = self.tunnels.live.lock().unwrap();
        let l = live
            .get(id)
            .ok_or_else(|| err("the tunnel is not running"))?;
        l.inspector.replay(request_id).map_err(err)
    }

    pub fn send_tunnel_test(
        &self,
        id: &str,
        method: &str,
        path: &str,
        headers: &[(String, String)],
        body: &str,
    ) -> Result<RecordedRequest, CoreError> {
        let live = self.tunnels.live.lock().unwrap();
        let l = live
            .get(id)
            .ok_or_else(|| err("start the tunnel first; test requests go through its inspector"))?;
        l.inspector
            .send_test(method, path, headers, body)
            .map_err(err)
    }

    /// For setup (§73.12): finds or creates the project's tunnel and starts it. A tunnel
    /// that was never confirmed is left for the user to confirm on the Tunnels page.
    pub fn start_tunnel_for(
        &self,
        project_id: Option<&str>,
        provider_id: &str,
        target: &str,
        confirm: bool,
    ) -> Result<TunnelStatus, CoreError> {
        let existing = self
            .tunnels
            .configs
            .lock()
            .unwrap()
            .iter()
            .find(|t| {
                t.project_id.as_deref() == project_id
                    && t.provider == provider_id
                    && t.target == target
            })
            .cloned();
        let c = match existing {
            Some(c) => c,
            None => self.save_tunnel(TunnelConfig {
                id: String::new(),
                project_id: project_id.map(str::to_string),
                name: String::new(),
                provider: provider_id.into(),
                target: target.into(),
                auth_user: None,
                allow_internal: false,
                public_hostname: None,
                acknowledged: false,
                autostart: false,
            })?,
        };
        self.start_tunnel(&c.id, confirm)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command::Core;

    fn core() -> (Core, crate::test_support::IsolatedHome) {
        let home = crate::test_support::isolated_home();
        let settings = crate::settings::SettingsService::load(&home.paths).unwrap();
        (Core::new(settings, home.paths.clone()), home)
    }

    fn config(target: &str) -> TunnelConfig {
        TunnelConfig {
            id: String::new(),
            project_id: None,
            name: "t".into(),
            provider: "mock".into(),
            target: target.into(),
            auth_user: None,
            allow_internal: false,
            public_hostname: None,
            acknowledged: false,
            autostart: false,
        }
    }

    #[test]
    fn basic_auth_matches_the_standard_encoding() {
        assert_eq!(
            basic_auth("Aladdin", "open sesame"),
            "Basic QWxhZGRpbjpvcGVuIHNlc2FtZQ=="
        );
        assert_eq!(basic_auth("a", "b"), "Basic YTpi");
    }

    #[test]
    fn providers_find_their_public_urls() {
        assert_eq!(
            Cloudflare.find_url("INF |  https://calm-sea-12.trycloudflare.com  |"),
            Some("https://calm-sea-12.trycloudflare.com".into())
        );
        assert_eq!(
            Cloudflare.find_url(
                "INF Requesting new quick tunnel from https://api.trycloudflare.com/tunnel"
            ),
            None
        );
        assert_eq!(
            Cloudflare.find_url("see https://www.cloudflare.com/website-terms/"),
            None
        );
        assert_eq!(
            Ngrok.find_url("t=1 lvl=info msg=\"started tunnel\" url=https://ab12.ngrok-free.app"),
            Some("https://ab12.ngrok-free.app".into())
        );
        assert_eq!(
            LocalTunnel.find_url("your url is: https://silly-cat.loca.lt"),
            Some("https://silly-cat.loca.lt".into())
        );
    }

    #[test]
    fn provider_tokens_never_reach_the_command_line() {
        let mut cfg = config("http://127.0.0.1:1");
        cfg.public_hostname = Some("test.example.com".into());
        let (args, env) = Cloudflare.command(5000, Some("sekrit"), &cfg);
        assert!(!args.iter().any(|a| a.contains("sekrit")));
        assert_eq!(
            env,
            vec![("TUNNEL_TOKEN".to_string(), "sekrit".to_string())]
        );
        let (args, env) = Ngrok.command(5000, Some("sekrit"), &config("http://127.0.0.1:1"));
        assert!(!args.iter().any(|a| a.contains("sekrit")) && env[0].0 == "NGROK_AUTHTOKEN");
    }

    #[test]
    fn databases_and_unknown_hosts_are_refused_as_targets() {
        let (core, _home) = core();
        let i = core.inner();
        assert!(i
            .save_tunnel(config("http://127.0.0.1:3306"))
            .unwrap_err()
            .to_string()
            .contains("MariaDB"));
        assert!(
            i.save_tunnel(config("https://example.com")).is_err(),
            "only our own sites or loopback"
        );
        let mut ok = config("http://127.0.0.1:3306");
        ok.allow_internal = true;
        assert!(i.save_tunnel(ok).is_ok(), "an explicit opt-in allows it");
    }

    #[test]
    fn a_tunnel_needs_confirmation_before_its_first_exposure_and_stays_stoppable() {
        let (core, _home) = core();
        let i = core.inner();
        let c = i.save_tunnel(config("http://127.0.0.1:8123")).unwrap();
        assert!(!c.acknowledged);
        let s = i.start_tunnel(&c.id, false).unwrap();
        assert_eq!(s.state, "needs_confirmation");
        assert!(!i.tunnels.any_running(), "nothing started silently");

        let s = i.start_tunnel(&c.id, true).unwrap();
        assert_eq!(s.state, "connected");
        assert!(s.public_url.is_some());
        i.stop_tunnel(&c.id);
        assert_eq!(i.tunnel_status(&c.id).unwrap().state, "stopped");
        // Confirmed once: the next start needs no second confirmation.
        assert_eq!(i.start_tunnel(&c.id, false).unwrap().state, "connected");
        i.stop_all_tunnels();

        // Pointing it elsewhere asks again.
        let mut moved = i.tunnel_status(&c.id).unwrap().config;
        moved.target = "http://127.0.0.1:8124".into();
        assert!(!i.save_tunnel(moved).unwrap().acknowledged);
    }

    /// Two starts of one tunnel at the same moment (a double click, autostart plus a click)
    /// must give one running tunnel. The check and the insert were separate steps, so each
    /// start launched its own provider and the second replaced the first in the live
    /// table, leaving that first provider running with nothing able to stop it.
    #[test]
    fn concurrent_starts_of_one_tunnel_start_it_once() {
        let (core, _home) = core();
        let c = core
            .inner()
            .save_tunnel(config("http://127.0.0.1:8125"))
            .unwrap();
        let n = 8;
        let barrier = Arc::new(std::sync::Barrier::new(n));
        let handles: Vec<_> = (0..n)
            .map(|_| {
                let (inner, barrier, id) = (core.inner().clone(), barrier.clone(), c.id.clone());
                std::thread::spawn(move || {
                    barrier.wait();
                    inner.start_tunnel(&id, true).unwrap().public_url
                })
            })
            .collect();
        let urls: std::collections::BTreeSet<Option<String>> =
            handles.into_iter().map(|h| h.join().unwrap()).collect();
        assert_eq!(
            urls.len(),
            1,
            "every start reports the same, single tunnel: {urls:?}"
        );
        assert!(urls.iter().next().unwrap().is_some());
        core.inner().stop_all_tunnels();
        assert!(!core.inner().tunnels.any_running());
    }

    #[test]
    fn cloudflare_provider_uses_ols_managed_binary_and_reports_installable() {
        let (core, home) = core();
        let i = core.inner();
        let cf_dir = home
            .paths
            .runtimes_dir()
            .join("cloudflared")
            .join("2026.12.2");
        std::fs::create_dir_all(&cf_dir).unwrap();
        let exe = cf_dir.join("cloudflared.exe");
        std::fs::write(&exe, b"stub").unwrap();

        let providers = i.tunnel_providers();
        let cf = providers.iter().find(|p| p.id == "cloudflare").unwrap();
        assert!(cf.installable);
        assert!(cf.available_version.is_some());
        assert!(cf.installed_by_ols);
        assert_eq!(cf.path.as_deref(), Some(exe.to_string_lossy().as_ref()));
    }
}
