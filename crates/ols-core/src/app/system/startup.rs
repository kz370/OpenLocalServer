use std::path::Path;
use std::sync::Arc;

use crate::app::*;
use crate::command::{Core, CoreCommand};
use crate::error::CoreError;
use crate::service::DesiredState;

/// Waits before the second and third attempt at a service that did not start with the app.
/// The usual causes right after sign-in (a port not yet released, a busy disk) pass on
/// their own; anything still failing after the third attempt needs the user.
#[cfg(not(test))]
const AUTOSTART_RETRY_GAPS: [std::time::Duration; 2] = [
    std::time::Duration::from_secs(3),
    std::time::Duration::from_secs(10),
];
#[cfg(test)]
const AUTOSTART_RETRY_GAPS: [std::time::Duration; 2] = [std::time::Duration::ZERO; 2];

/// Runs one round per gap over what is still failing, and returns what never succeeded.
/// `settled` answers `true` when an item needs no further attempt.
fn retry_in_rounds<T>(
    mut pending: Vec<T>,
    gaps: &[std::time::Duration],
    mut settled: impl FnMut(&T) -> bool,
) -> Vec<T> {
    for gap in gaps {
        if pending.is_empty() {
            break;
        }
        std::thread::sleep(*gap);
        pending.retain(|item| !settled(item));
    }
    pending
}

impl Inner {
    pub(crate) fn project_skips(&self) -> Vec<SkipEntry> {
        self.skip_entries(PROJECT_SKIP)
    }

    /// Explicitly adding a folder again clears a previous removal.
    pub(crate) fn clear_project_skip(&self, path: &str) -> Result<(), CoreError> {
        self.remove_skip(PROJECT_SKIP, path)
    }

    /// §53 health chain for one site.
    pub fn startup_settings(&self) -> StartupSettings {
        // Read first: `web_config` takes the same settings lock, so it cannot be called
        // while the guard below is held.
        let default_web = self.web_config().default_server.clone();
        let s = self.settings.lock().unwrap();
        let b = |k: &str, d: bool| s.get(k).and_then(|v| v.as_bool()).unwrap_or(d);
        let mut services: Vec<String> = s
            .get("startup.services")
            .and_then(|v| v.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|x| x.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        // The old "start the web server with the app" switch is gone (§121). A user who
        // had it on meant "my sites answer after a restart", so that intent is carried
        // over once: the default web server joins the autostart list, which now applies
        // the config before starting it.
        if b("startup.web", false)
            && !services
                .iter()
                .any(|id| crate::web::SERVER_IDS.contains(&id.as_str()))
        {
            services.push(default_web);
        }
        StartupSettings {
            with_windows: registry_run_value().is_some(),
            start_minimized: b("startup.minimized", true),
            autostart_services: services,
            notifications: b("notifications.enabled", true),
            close_to_tray: b("startup.close_to_tray", true),
        }
    }

    pub fn set_startup_settings(&self, new: StartupSettings) -> Result<(), CoreError> {
        {
            let mut s = self.settings.lock().unwrap();
            s.set("startup.minimized", serde_json::json!(new.start_minimized))?;
            s.set(
                "startup.services",
                serde_json::json!(new.autostart_services),
            )?;
            s.set(
                "notifications.enabled",
                serde_json::json!(new.notifications),
            )?;
            s.set(
                "startup.close_to_tray",
                serde_json::json!(new.close_to_tray),
            )?;
        }
        set_start_with_windows(new.with_windows).map_err(svc)
    }

    /// One attempt at an autostart service; the failure is recorded for the UI.
    fn try_autostart(&self, core: &Core, id: &str, canonical_id: &str) -> bool {
        match core.dispatch(CoreCommand::StartService {
            id: canonical_id.to_string(),
        }) {
            Ok(_) => {
                self.services.clear_start_failure(canonical_id);
                self.services.clear_start_failure(id);
                true
            }
            Err(diagnostic) => {
                let message = format!("{}: {}", diagnostic.problem, diagnostic.cause);
                self.services.record_start_failure(canonical_id, &message);
                self.services.record_start_failure(id, &message);
                tracing::warn!(service = %id, error = %message, "autostart: service did not start");
                false
            }
        }
    }

    /// Runs what the user asked to have started with the app (§121). Failures are logged,
    /// never fatal — a service that won't start shouldn't stop the app opening.
    pub fn run_autostart(self: &Arc<Self>) {
        if let Err(e) = self.sync_auto_domains() {
            tracing::warn!(error = %e, "automatic domains could not be synced");
        }
        // Servers orphaned by a killed previous run would hold every port we need.
        let orphans = crate::process::kill_orphans(&self.paths.runtimes_dir());
        if orphans > 0 {
            tracing::info!(
                orphans,
                "stopped servers left running by a previous session"
            );
            std::thread::sleep(std::time::Duration::from_millis(500));
        }
        let startup = self.startup_settings();
        // A web server in the autostart list is applied, not just spawned: rendering and
        // validating its config is what makes the user's sites answer. `ServiceManager::start`
        // on a web server id only launches the process against whatever config is on disk,
        // which is what the removed "start the web server" switch used to do separately.
        let mut web_applied = false;
        let default_web = self.web_config().default_server;
        let core = Core::from_inner(Arc::clone(self));
        let mut seen_targets = std::collections::HashSet::new();
        let mut failed = Vec::new();
        for id in &startup.autostart_services {
            let web_id = if id == "web" {
                Some(default_web.as_str())
            } else if crate::web::SERVER_IDS.contains(&id.as_str()) {
                Some(id.as_str())
            } else {
                None
            };
            let canonical_id = web_id.unwrap_or(id.as_str());
            if !seen_targets.insert(canonical_id.to_string()) {
                continue;
            }
            if !self.try_autostart(&core, id, canonical_id) {
                failed.push((id.clone(), canonical_id.to_string()));
            }
            if web_id.is_some() {
                web_applied = true;
            }
        }
        // Before the tunnels: they need the web server, which may be one of these.
        retry_in_rounds(failed, &AUTOSTART_RETRY_GAPS, |(id, canonical_id)| {
            // The user stopped it, or the app is closing: leave it alone.
            if self.services.desired_state(canonical_id) == DesiredState::Stopped {
                return true;
            }
            // It may be working by now: started by hand, or just slow to answer.
            if self.services.is_running_and_ready(canonical_id) {
                self.services.clear_start_failure(canonical_id);
                self.services.clear_start_failure(id);
                return true;
            }
            // A port conflict won't clear on its own and retrying races against Resolve….
            if let Some(reason) = self.services.last_start_failure(canonical_id) {
                if reason.contains("is already in use")
                    || reason.contains("in another user's account")
                {
                    return true;
                }
            }
            tracing::info!(service = %id, "autostart: trying the service again");
            self.try_autostart(&core, id, canonical_id)
        });
        let tunnels: Vec<_> = self
            .list_tunnels()
            .into_iter()
            .filter(|t| t.config.autostart && t.config.acknowledged)
            .collect();
        if !tunnels.is_empty() && !web_applied {
            if let Err(e) = self.apply_web(&[]) {
                tracing::warn!(error = %e, "autostart: web server for public domains did not start");
            }
        }
        for t in tunnels {
            if let Err(e) = self.start_tunnel(&t.config.id, true) {
                tracing::warn!(tunnel = %t.config.name, error = %e, "autostart: named Cloudflare tunnel did not start");
            }
        }
        if self.adminer_autostart_enabled() {
            if let Err(e) = self.start_adminer_if_installed() {
                tracing::warn!(error = %e, "autostart: Adminer did not start");
            }
        }
        self.services.finish_startup_settling();
    }
}

// ------------------------------------------------------------------ Windows startup

#[cfg(windows)]
fn registry_run_value() -> Option<String> {
    let mut cmd = std::process::Command::new("reg");
    cmd.args(["query", REG_RUN_KEY, "/v", REG_VALUE]);
    crate::exec::hide_window(&mut cmd);
    let out = cmd.output().ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).to_string())
}

/// The executable the startup entry names, or `None` when there is no entry.
///
/// `reg query` prints a table, not a bare value, so the path is the tail of the value
/// row: everything after the type column. Anything that does not look like a path
/// returns `None` rather than a guess — a startup entry this app did not write is not
/// ours to interpret, and a wrong guess here would rewrite a working entry.
#[cfg(windows)]
fn registry_run_target() -> Option<String> {
    parse_run_target(&registry_run_value()?)
}

/// Pulls the executable path out of a `reg query` value row.
///
/// Windows paths contain spaces, so the value is written quoted; but whether the quote
/// characters survive into the stored value depends on how `reg add` was given the
/// argument, so both spellings are accepted. Splitting on whitespace instead would
/// truncate `C:\Program Files\Open Local Server\…` to `C:\Program`.
pub fn parse_run_target(blob: &str) -> Option<String> {
    let line = blob.lines().find(|l| l.contains(REG_VALUE))?;
    let row = line.split_once(REG_VALUE)?.1.trim();
    if let Some(quoted) = row
        .split_once('"')
        .and_then(|(_, rest)| rest.split_once('"'))
    {
        return (!quoted.0.is_empty()).then(|| quoted.0.to_string());
    }
    // Unquoted: everything after the type column is the value, spaces included.
    let value = row.strip_prefix("REG_SZ")?.trim();
    (!value.is_empty()).then(|| value.to_string())
}

#[cfg(windows)]
fn set_start_with_windows(enabled: bool) -> Result<(), String> {
    let mut cmd = std::process::Command::new("reg");
    if enabled {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        cmd.args([
            "add",
            REG_RUN_KEY,
            "/v",
            REG_VALUE,
            "/t",
            "REG_SZ",
            // No `--minimized`: the startup entry and a manual launch now behave
            // the same way, because `startup.minimized` decides on its own. Passing
            // the flag here would hide the window even with the preference off.
            "/d",
            &format!("\"{}\"", exe.display()),
            "/f",
        ]);
    } else {
        if registry_run_value().is_none() {
            return Ok(());
        }
        cmd.args(["delete", REG_RUN_KEY, "/v", REG_VALUE, "/f"]);
    }
    crate::exec::hide_window(&mut cmd);
    let out = cmd.output().map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

#[cfg(not(windows))]
fn registry_run_value() -> Option<String> {
    None
}

/// The CLI flag that forces a hidden start regardless of the preference. Rare, but
/// a script or a hand-made shortcut still needs a way to say it.
pub const FORCE_MINIMIZED_ARG: &str = "--minimized";

/// Whether this launch starts in the tray.
///
/// The preference is the whole answer: it applies to a manual launch exactly as it
/// does to the startup entry, so the toggle means what it says. The flag only adds
/// to that — it forces a hidden start when the preference is off, and changes
/// nothing when it is on. Anything else opens the window.
pub fn should_start_hidden(start_minimized: bool, args: impl IntoIterator<Item = String>) -> bool {
    start_minimized || args.into_iter().any(|a| a == FORCE_MINIMIZED_ARG)
}

/// Rewrites the startup entry when it is stale. Two kinds of staleness, both silent
/// failures the user would otherwise only notice as "it never starts by itself".
///
/// 1. An entry written by an earlier build carries `--minimized`, which would hide the
///    window even with the preference off — the opposite of what the user then chose.
/// 2. An entry whose executable no longer exists, because the install folder was renamed
///    or moved. `set_start_with_windows` bakes the absolute exe path into the value, so
///    the entry survives a move as a valid-looking command pointing at nothing. The
///    rewrite points it at the copy that is actually running, which is the only one the
///    user can have meant.
///
/// A missing entry is left alone, so a build without autostart is not turned on behind
/// the user's back. Failures are logged, never fatal: a bad registry value must not stop
/// the app from starting.
pub fn migrate_startup_entry() {
    #[cfg(windows)]
    {
        let Some(current) = registry_run_value() else {
            return;
        };
        let dead = registry_run_target().filter(|target| !Path::new(target).exists());
        if !current.contains("--minimized") && dead.is_none() {
            return;
        }
        if let Some(target) = dead.as_deref() {
            tracing::info!(
                target,
                "the startup entry points at an executable that is gone; repointing it"
            );
        }
        match set_start_with_windows(true) {
            Ok(()) => tracing::info!("rewrote the startup entry to the running executable"),
            Err(e) => tracing::warn!(error = %e, "could not rewrite the startup entry"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn web_autostart_publishes_starting_and_failure_states() {
        let home = crate::test_support::isolated_home();
        let mut settings = crate::settings::SettingsService::load(&home.paths).unwrap();
        settings
            .set("startup.services", serde_json::json!(["nginx"]))
            .unwrap();
        let core = Core::new(settings, home.paths.clone());
        let mut events = core.services().subscribe_status_events();

        core.inner().run_autostart();

        let states: Vec<_> = std::iter::from_fn(|| events.try_recv().ok())
            .flat_map(|event| event.services.into_iter().map(|service| service.state))
            .collect();
        // Three attempts, each announced and each ending in the failure.
        assert_eq!(
            states,
            [
                crate::service::ServiceState::Starting,
                crate::service::ServiceState::Error
            ]
            .repeat(3)
        );
    }

    #[test]
    fn retries_stop_once_something_works_and_never_exceed_the_gaps() {
        let gaps = [std::time::Duration::ZERO; 2];
        let mut tries = Vec::new();
        let left = retry_in_rounds(vec!["recovers", "broken"], &gaps, |item| {
            tries.push(*item);
            *item == "recovers"
        });
        assert_eq!(left, ["broken"]);
        assert_eq!(tries, ["recovers", "broken", "broken"]);
    }
}

#[cfg(not(windows))]
fn set_start_with_windows(_enabled: bool) -> Result<(), String> {
    Err("start with the system is only implemented on Windows so far".into())
}
