//! One-click Laravel Reverb WebSockets setup (2.17.0).
//!
//! Wires `.env` variables, adds `/app` and `/apps` WebSocket proxy mappings to the
//! project's primary domain, and manages a supervised `php artisan reverb:start` worker.

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::app::Inner;
use crate::domain::ProxyMapping;
use crate::envfile;
use crate::error::CoreError;
use crate::workers::{worker_id, Worker};

const DEFAULT_REVERB_PORT: u16 = 8080;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReverbStatus {
    pub is_laravel: bool,
    pub package_installed: bool,
    pub has_worker: bool,
    pub worker_running: bool,
    pub worker_id: Option<String>,
    pub proxy_configured: bool,
    pub env_configured: bool,
    pub port: u16,
    pub host: String,
    pub scheme: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub domain_hostname: Option<String>,
}

fn random_alnum(len: usize) -> String {
    const CHARS: &[u8] = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
    let mut bytes = vec![0u8; len];
    getrandom::fill(&mut bytes).expect("the operating system random number generator failed");
    bytes
        .into_iter()
        .map(|b| CHARS[(b as usize) % CHARS.len()] as char)
        .collect()
}

fn random_digits(len: usize) -> String {
    let mut bytes = vec![0u8; len];
    getrandom::fill(&mut bytes).expect("the operating system random number generator failed");
    let mut s: String = bytes
        .into_iter()
        .enumerate()
        .map(|(i, b)| {
            let d = if i == 0 { (b % 9) + 1 } else { b % 10 };
            char::from(b'0' + d)
        })
        .collect();
    if s.is_empty() {
        s.push('1');
    }
    s
}

fn composer_has_reverb(project_path: &Path) -> bool {
    let Ok(raw) = std::fs::read_to_string(project_path.join("composer.json")) else {
        return false;
    };
    let Ok(json) = serde_json::from_str::<serde_json::Value>(&raw) else {
        return false;
    };
    json.pointer("/require/laravel~1reverb").is_some()
        || json.pointer("/require-dev/laravel~1reverb").is_some()
}

fn read_env_map(project_path: &Path) -> std::collections::HashMap<String, String> {
    let raw = std::fs::read_to_string(project_path.join(".env")).unwrap_or_default();
    envfile::parse(&raw)
        .into_iter()
        .map(|e| (e.key, e.value))
        .collect()
}

fn upsert_reverb_mappings(mappings: &mut Vec<ProxyMapping>, local_port: u16) {
    let upstream = format!("http://127.0.0.1:{local_port}");
    for path in ["/app", "/apps"] {
        if let Some(m) = mappings.iter_mut().find(|m| m.path == path) {
            m.upstream = upstream.clone();
        } else {
            mappings.push(ProxyMapping {
                path: path.into(),
                upstream: upstream.clone(),
            });
        }
    }
}

fn remove_reverb_mappings(mappings: &mut Vec<ProxyMapping>) -> bool {
    let before = mappings.len();
    mappings.retain(|m| m.path != "/app" && m.path != "/apps");
    mappings.len() != before
}

struct ReverbEnvArgs<'a> {
    local_port: u16,
    public_host: &'a str,
    public_port: u16,
    scheme: &'a str,
    app_id: &'a str,
    app_key: &'a str,
    app_secret: &'a str,
}

fn apply_reverb_env(existing: &str, cfg: &ReverbEnvArgs<'_>) -> Result<String, String> {
    let mut text = existing.to_string();
    let local_port_s = cfg.local_port.to_string();
    let public_port_s = cfg.public_port.to_string();
    let pairs = [
        ("BROADCAST_CONNECTION", "reverb"),
        ("REVERB_APP_ID", cfg.app_id),
        ("REVERB_APP_KEY", cfg.app_key),
        ("REVERB_APP_SECRET", cfg.app_secret),
        ("REVERB_HOST", cfg.public_host),
        ("REVERB_PORT", public_port_s.as_str()),
        ("REVERB_SCHEME", cfg.scheme),
        ("REVERB_SERVER_HOST", "127.0.0.1"),
        ("REVERB_SERVER_PORT", local_port_s.as_str()),
        ("VITE_REVERB_APP_KEY", "${REVERB_APP_KEY}"),
        ("VITE_REVERB_HOST", "${REVERB_HOST}"),
        ("VITE_REVERB_PORT", "${REVERB_PORT}"),
        ("VITE_REVERB_SCHEME", "${REVERB_SCHEME}"),
    ];
    for (k, v) in pairs {
        text = envfile::set(&text, k, v)?;
    }
    Ok(text)
}

impl Inner {
    pub fn reverb_status(&self, project_id: &str) -> Result<ReverbStatus, CoreError> {
        let project = self.ensure_project_available(project_id)?;
        let root = Path::new(&project.path);
        let is_laravel = root.join("artisan").is_file();
        let package_installed = composer_has_reverb(root);

        let workers = self.worker_statuses(Some(project_id));
        let reverb_worker = workers.into_iter().find(|w| {
            w.worker.name.eq_ignore_ascii_case("reverb")
                || w.worker.command.contains("reverb:start")
        });
        let has_worker = reverb_worker.is_some();
        let worker_running = reverb_worker.as_ref().is_some_and(|w| w.running > 0);
        let wid = reverb_worker.as_ref().map(|w| w.worker.id.clone());

        let domain = self
            .domains
            .lock()
            .unwrap()
            .list()
            .into_iter()
            .find(|d| d.project_id.as_deref() == Some(project_id));
        let proxy_configured = domain
            .as_ref()
            .is_some_and(|d| d.blocks.mappings.iter().any(|m| m.path == "/app"));

        let env = read_env_map(root);
        let port = env
            .get("REVERB_SERVER_PORT")
            .and_then(|p| p.parse::<u16>().ok())
            .unwrap_or(DEFAULT_REVERB_PORT);
        let host = env
            .get("REVERB_HOST")
            .cloned()
            .or_else(|| domain.as_ref().map(|d| d.hostname.clone()))
            .unwrap_or_else(|| "127.0.0.1".into());
        let scheme = env.get("REVERB_SCHEME").cloned().unwrap_or_else(|| {
            if domain.as_ref().is_some_and(|d| d.https) {
                "https".into()
            } else {
                "http".into()
            }
        });
        let app_id = env.get("REVERB_APP_ID").filter(|s| !s.is_empty()).cloned();
        let env_configured = env
            .get("BROADCAST_CONNECTION")
            .is_some_and(|v| v == "reverb")
            && app_id.is_some();

        Ok(ReverbStatus {
            is_laravel,
            package_installed,
            has_worker,
            worker_running,
            worker_id: wid,
            proxy_configured,
            env_configured,
            port,
            host,
            scheme,
            app_id,
            domain_hostname: domain.map(|d| d.hostname),
        })
    }

    pub fn setup_reverb(
        &self,
        project_id: &str,
        requested_port: Option<u16>,
        install_package: bool,
    ) -> Result<ReverbStatus, CoreError> {
        let project = self.ensure_project_available(project_id)?;
        let root = Path::new(&project.path);
        if !root.join("artisan").is_file() {
            return Err(CoreError::failed_fix(
                "Not a Laravel project",
                format!("No artisan script was found in {}.", root.display()),
                "Laravel Reverb can only be configured for Laravel projects.",
            ));
        }

        if !composer_has_reverb(root) {
            if !install_package {
                return Err(CoreError::failed_fix(
                    "laravel/reverb is not installed in this project",
                    "composer.json does not require laravel/reverb yet.",
                    "Enable package installation or run `composer require laravel/reverb` first.",
                ));
            }
            let args = vec![
                "require".into(),
                "laravel/reverb".into(),
                "--no-interaction".into(),
            ];
            let (executable, full_args, env) =
                self.project_program("composer", &args, Some(project_id))?;
            let out = crate::exec::run_capture(
                &executable,
                &full_args,
                Some(root),
                &env,
                std::time::Duration::from_secs(180),
            );
            if !out.success() {
                return Err(CoreError::failed_fix(
                    "Could not install laravel/reverb",
                    out.combined(),
                    "Check Composer output and ensure your PHP version matches the project's requirements.",
                ));
            }
        }

        let env = read_env_map(root);
        let existing_port = env
            .get("REVERB_SERVER_PORT")
            .and_then(|p| p.parse::<u16>().ok());
        let local_port = match requested_port.or(existing_port) {
            Some(p) if p > 0 => p,
            _ => crate::port::next_available_port(DEFAULT_REVERB_PORT).ok_or_else(|| {
                CoreError::failed_fix(
                    "No free port available for Laravel Reverb",
                    "Could not find an available port starting at 8080.",
                    "Specify a custom port and try again.",
                )
            })?,
        };

        let domain = self
            .domains
            .lock()
            .unwrap()
            .list()
            .into_iter()
            .find(|d| d.project_id.as_deref() == Some(project_id));
        let (public_host, public_port, scheme) = match &domain {
            Some(d) if d.https => (d.hostname.clone(), 443, "https".to_string()),
            Some(d) => (d.hostname.clone(), 80, "http".to_string()),
            None => ("127.0.0.1".to_string(), local_port, "http".to_string()),
        };

        let app_id = env
            .get("REVERB_APP_ID")
            .filter(|s| !s.is_empty())
            .cloned()
            .unwrap_or_else(|| random_digits(6));
        let app_key = env
            .get("REVERB_APP_KEY")
            .filter(|s| !s.is_empty())
            .cloned()
            .unwrap_or_else(|| random_alnum(20));
        let app_secret = env
            .get("REVERB_APP_SECRET")
            .filter(|s| !s.is_empty())
            .cloned()
            .unwrap_or_else(|| random_alnum(32));

        let env_path = root.join(".env");
        let existing_env = std::fs::read_to_string(&env_path).unwrap_or_default();
        let next_env = apply_reverb_env(
            &existing_env,
            &ReverbEnvArgs {
                local_port,
                public_host: &public_host,
                public_port,
                scheme: &scheme,
                app_id: &app_id,
                app_key: &app_key,
                app_secret: &app_secret,
            },
        )
        .map_err(CoreError::ServiceError)?;
        std::fs::write(&env_path, next_env).map_err(|e| {
            CoreError::failed_fix(
                "Could not update .env for Laravel Reverb",
                e.to_string(),
                "Check write permissions on the project's .env file.",
            )
        })?;

        if let Some(mut d) = domain {
            upsert_reverb_mappings(&mut d.blocks.mappings, local_port);
            self.update_domain(d)?;
            self.reconcile()?;
        }

        let wid = worker_id(project_id, "reverb");
        let worker = Worker {
            id: wid.clone(),
            project_id: project_id.to_string(),
            name: "reverb".into(),
            command: format!("php artisan reverb:start --host=127.0.0.1 --port={local_port}"),
            count: 1,
            timeout_secs: None,
            memory_mb: None,
            max_retries: 5,
            restart: true,
            autostart: true,
        };
        self.save_worker(worker)?;
        self.restart_worker(&wid)?;

        tracing::info!(project = %project_id, port = local_port, "configured Laravel Reverb");
        self.reverb_status(project_id)
    }

    pub fn remove_reverb(&self, project_id: &str) -> Result<ReverbStatus, CoreError> {
        let _ = self.ensure_project_available(project_id)?;
        for w in self.worker_statuses(Some(project_id)) {
            if w.worker.name.eq_ignore_ascii_case("reverb")
                || w.worker.command.contains("reverb:start")
            {
                self.remove_worker(&w.worker.id)?;
            }
        }
        let domains: Vec<_> = self
            .domains
            .lock()
            .unwrap()
            .list()
            .into_iter()
            .filter(|d| d.project_id.as_deref() == Some(project_id))
            .collect();
        let mut changed = false;
        for mut d in domains {
            if remove_reverb_mappings(&mut d.blocks.mappings) {
                self.update_domain(d)?;
                changed = true;
            }
        }
        if changed {
            self.reconcile()?;
        }
        self.reverb_status(project_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reverb_env_sets_broadcast_and_vite_vars_without_dropping_others() {
        let existing = "APP_NAME=Shop\nDB_CONNECTION=mysql\n";
        let out = apply_reverb_env(
            existing,
            &ReverbEnvArgs {
                local_port: 8080,
                public_host: "shop.test",
                public_port: 443,
                scheme: "https",
                app_id: "123456",
                app_key: "key123",
                app_secret: "sec456",
            },
        )
        .unwrap();
        assert!(out.contains("APP_NAME=Shop"));
        assert!(out.contains("BROADCAST_CONNECTION=reverb"));
        assert!(out.contains("REVERB_HOST=shop.test"));
        assert!(out.contains("REVERB_PORT=443"));
        assert!(out.contains("REVERB_SCHEME=https"));
        assert!(out.contains("REVERB_SERVER_PORT=8080"));
        assert!(out.contains("VITE_REVERB_APP_KEY=\"${REVERB_APP_KEY}\""));
    }

    #[test]
    fn reverb_mappings_upsert_and_remove_cleanly() {
        let mut mappings = vec![ProxyMapping {
            path: "/custom".into(),
            upstream: "http://127.0.0.1:9000".into(),
        }];
        upsert_reverb_mappings(&mut mappings, 8081);
        assert_eq!(mappings.len(), 3);
        assert!(mappings
            .iter()
            .any(|m| m.path == "/app" && m.upstream == "http://127.0.0.1:8081"));
        assert!(mappings
            .iter()
            .any(|m| m.path == "/apps" && m.upstream == "http://127.0.0.1:8081"));

        assert!(remove_reverb_mappings(&mut mappings));
        assert_eq!(mappings.len(), 1);
        assert_eq!(mappings[0].path, "/custom");
    }
}
