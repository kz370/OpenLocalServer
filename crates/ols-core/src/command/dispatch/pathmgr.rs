use std::collections::BTreeMap;

use super::super::types::*;
use super::super::Core;
use crate::error::CoreError;
use crate::pathmgr::{PathMgr, Tool};

fn diag_err(d: crate::error::Diagnostic) -> CoreError {
    CoreError::Failed {
        problem: d.problem,
        cause: d.cause,
        fix: d.fix,
    }
}

impl Core {
    pub(crate) fn dispatch_pathmgr(
        &self,
        command: CoreCommand,
    ) -> Result<Result<CoreResponse, CoreError>, CoreCommand> {
        let res = match command {
            CoreCommand::RuntimeVersionsList { tool } => self.cmd_runtime_versions_list(tool),
            CoreCommand::RuntimeVersionInstall { tool, version } => {
                self.cmd_runtime_version_install(&tool, &version)
            }
            CoreCommand::RuntimeInstallStatus { tool, version } => {
                self.cmd_runtime_install_status(&tool, &version)
            }
            CoreCommand::RuntimeDefaultSet { tool, version } => {
                self.cmd_runtime_default_set(&tool, &version)
            }
            CoreCommand::RuntimeDefaultClear { tool } => self.cmd_runtime_default_clear(&tool),
            CoreCommand::RuntimeVersionRemove {
                tool,
                version,
                remove_aliases,
            } => self.cmd_runtime_version_remove(&tool, &version, remove_aliases),
            CoreCommand::RuntimeAliasSet {
                name,
                tool,
                version,
            } => self.cmd_runtime_alias_set(&name, &tool, &version),
            CoreCommand::RuntimeAliasRemove { name } => self.cmd_runtime_alias_remove(&name),
            CoreCommand::RuntimeAliasList => self.cmd_runtime_alias_list(),
            CoreCommand::MigrateRuntimePatch {
                tool,
                old_version,
                new_version,
            } => self.cmd_migrate_runtime_patch(&tool, &old_version, &new_version),
            CoreCommand::ScanAppCache => Ok(CoreResponse::AppCacheScan {
                report: crate::pathmgr::cache::scan_app_cache(&self.inner.paths),
            }),
            CoreCommand::CleanAppCache { item_ids } => {
                crate::pathmgr::cache::clean_app_cache(&self.inner.paths, &item_ids)
                    .map(|report| CoreResponse::AppCacheCleaned { report })
                    .map_err(diag_err)
            }
            other => return Err(other),
        };
        Ok(res)
    }

    fn pathmgr(&self) -> PathMgr {
        PathMgr::system(self.inner.paths.clone(), self.inner.runtimes.clone())
    }

    fn cmd_runtime_versions_list(&self, tool: Option<String>) -> Result<CoreResponse, CoreError> {
        let tools = match tool.as_deref() {
            Some(raw) => vec![Tool::parse(raw).map_err(diag_err)?],
            None => Tool::ALL.to_vec(),
        };
        let mgr = self.pathmgr();
        let status = mgr.status().map_err(diag_err)?;
        let catalog = self.inner.runtimes.catalog();
        let mut installed = BTreeMap::new();
        let mut available = BTreeMap::new();
        for t in tools {
            let id = t.id();
            installed.insert(id.to_string(), self.inner.runtimes.installed_versions(id));
            let avail: Vec<String> = catalog
                .iter()
                .filter(|e| e.id == id && !e.installed)
                .map(|e| e.version.clone())
                .collect();
            available.insert(id.to_string(), avail);
        }
        Ok(CoreResponse::RuntimeVersions {
            status: Box::new(status),
            installed,
            available,
        })
    }

    fn cmd_runtime_version_install(
        &self,
        tool: &str,
        version: &str,
    ) -> Result<CoreResponse, CoreError> {
        let t = Tool::parse(tool).map_err(diag_err)?;
        let v = crate::pathmgr::validate_version(version).map_err(diag_err)?;
        self.inner.runtimes.install(t.id(), &v);
        tracing::info!(tool = t.id(), version = %v, "started runtime install via CoreCommand");
        Ok(CoreResponse::RuntimeInstallStarted {
            tool: t.id().to_string(),
            version: v,
            state: "downloading".into(),
        })
    }

    fn cmd_runtime_install_status(
        &self,
        tool: &str,
        version: &str,
    ) -> Result<CoreResponse, CoreError> {
        let t = Tool::parse(tool).map_err(diag_err)?;
        let v = crate::pathmgr::validate_version(version).map_err(diag_err)?;
        let installed = self.inner.runtimes.binary_path(t.id(), &v).is_some();
        let (paused, cancelled) = self
            .inner
            .runtimes
            .install_control(t.id(), &v)
            .unwrap_or((false, false));
        let state = match self.inner.runtimes.install_state(t.id(), &v) {
            Some(s) => format!("{s:?}").to_ascii_lowercase(),
            None if installed => "installed".into(),
            None => "idle".into(),
        };
        Ok(CoreResponse::RuntimeInstallStatus {
            tool: t.id().to_string(),
            version: v,
            state,
            paused,
            cancelled,
            installed,
        })
    }

    fn cmd_runtime_default_set(
        &self,
        tool: &str,
        version: &str,
    ) -> Result<CoreResponse, CoreError> {
        let t = Tool::parse(tool).map_err(diag_err)?;
        let status = self.pathmgr().set_default(t, version).map_err(diag_err)?;
        tracing::info!(tool = t.id(), version, "set default PATH runtime version");
        Ok(CoreResponse::RuntimePathStatus {
            status: Box::new(status),
        })
    }

    fn cmd_runtime_default_clear(&self, tool: &str) -> Result<CoreResponse, CoreError> {
        let t = Tool::parse(tool).map_err(diag_err)?;
        let status = self.pathmgr().clear_default(t).map_err(diag_err)?;
        tracing::info!(tool = t.id(), "cleared default PATH runtime version");
        Ok(CoreResponse::RuntimePathStatus {
            status: Box::new(status),
        })
    }

    fn cmd_runtime_version_remove(
        &self,
        tool: &str,
        version: &str,
        remove_aliases: bool,
    ) -> Result<CoreResponse, CoreError> {
        let t = Tool::parse(tool).map_err(diag_err)?;
        let status = self
            .pathmgr()
            .remove_version(t, version, remove_aliases)
            .map_err(diag_err)?;
        tracing::info!(
            tool = t.id(),
            version,
            remove_aliases,
            "removed runtime version"
        );
        Ok(CoreResponse::RuntimePathStatus {
            status: Box::new(status),
        })
    }

    fn cmd_runtime_alias_set(
        &self,
        name: &str,
        tool: &str,
        version: &str,
    ) -> Result<CoreResponse, CoreError> {
        let t = Tool::parse(tool).map_err(diag_err)?;
        let status = self
            .pathmgr()
            .set_alias(name, t, version)
            .map_err(diag_err)?;
        tracing::info!(alias = name, tool = t.id(), version, "set runtime alias");
        Ok(CoreResponse::RuntimePathStatus {
            status: Box::new(status),
        })
    }

    fn cmd_runtime_alias_remove(&self, name: &str) -> Result<CoreResponse, CoreError> {
        let status = self.pathmgr().remove_alias(name).map_err(diag_err)?;
        tracing::info!(alias = name, "removed runtime alias");
        Ok(CoreResponse::RuntimePathStatus {
            status: Box::new(status),
        })
    }

    fn cmd_runtime_alias_list(&self) -> Result<CoreResponse, CoreError> {
        let aliases = self.pathmgr().list_aliases().map_err(diag_err)?;
        Ok(CoreResponse::RuntimeAliases { aliases })
    }

    fn cmd_migrate_runtime_patch(
        &self,
        tool: &str,
        old_version: &str,
        new_version: &str,
    ) -> Result<CoreResponse, CoreError> {
        let t = Tool::parse(tool).map_err(diag_err)?;
        let report = self
            .pathmgr()
            .migrate_patch_state(t, old_version, new_version)
            .map_err(diag_err)?;
        tracing::info!(
            tool = t.id(),
            from = old_version,
            to = new_version,
            copied = ?report.copied_items,
            "migrated runtime patch state"
        );
        Ok(CoreResponse::RuntimePatchMigrated { report })
    }
}
