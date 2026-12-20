use std::time::Duration;

use crate::app::*;
use crate::service::DesiredState;

impl Inner {
    /// Stops everything running from one installed version, through whatever owns it, so
    /// nothing is reported as crashed or started again. Only used when the user is removing
    /// that version and agreed to it.
    pub(crate) fn stop_runtime_users(&self, id: &str, version: &str) -> Result<(), String> {
        let dir = self.runtimes.version_dir(id, version);
        if id == "php" {
            self.php.discard_pool(version);
        }
        for process in self.supervisor.alive_in_dir(&dir) {
            if let Some(server) = crate::web::SERVER_IDS
                .iter()
                .find(|s| self.web.running_pid(s) == Some(process.id))
            {
                self.services
                    .set_desired_state(server, DesiredState::Stopped);
                self.web.stop_server(server);
            } else if let Some(service) = self.services.service_id_for_process(process.id) {
                self.services
                    .set_desired_state(&service, DesiredState::Stopped);
                self.services.stop(&service)?;
            } else {
                self.supervisor.stop(process.id);
            }
            if !self
                .supervisor
                .wait_for_exit(process.id, Duration::from_secs(10))
            {
                return Err(format!(
                    "{} did not stop within 10s, so {id} {version} was not removed. \
                     Stop it on the Processes page, then remove the version again.",
                    process.name
                ));
            }
        }
        Ok(())
    }

    /// Site hostnames configured to run on PHP `version` (exact pin or resolved default/minor).
    pub(crate) fn sites_using_php(&self, version: &str) -> Vec<String> {
        let domains = self.domains.lock().unwrap();
        let mut names: Vec<String> = domains
            .list()
            .into_iter()
            .filter(|d| {
                d.enabled
                    && match &d.kind {
                        crate::domain::SiteKind::Php { version: req } => {
                            req.as_deref() == Some(version)
                                || self.php.pick_version(req.as_deref()).as_deref() == Some(version)
                        }
                        _ => false,
                    }
            })
            .map(|d| d.hostname)
            .collect();
        names.sort();
        names
    }

    /// Restart services / PHP pools running on `version` so they load the updated binary.
    pub(crate) fn restart_runtime_users(
        &self,
        id: &str,
        version: &str,
    ) -> Result<Vec<String>, String> {
        let mut restarted = Vec::new();
        if id == "php" {
            self.php.restart(version)?;
            restarted.extend(self.sites_using_php(version));
        }
        Ok(restarted)
    }
}
