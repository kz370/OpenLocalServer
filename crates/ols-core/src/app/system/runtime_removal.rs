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
}
