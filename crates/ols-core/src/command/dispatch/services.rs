use super::super::types::*;
use super::super::Core;
use crate::error::CoreError;
use crate::process::ProcessSpec;
use crate::resolver::ResolutionSource;
use std::time::Duration;

impl Core {
    pub(crate) fn dispatch_services(
        &self,
        command: CoreCommand,
    ) -> Result<Result<CoreResponse, CoreError>, CoreCommand> {
        use CoreCommand as C;
        use CoreResponse as R;
        let i = &self.inner;
        #[allow(unreachable_patterns)]
        let mut unhandled = None;
        let outcome: Result<CoreResponse, CoreError> = (|| {
            let res = match command {
                C::RunInProject {
                    project_id,
                    runtime_id,
                    args,
                } => {
                    let project = i.ensure_project_available(&project_id)?;
                    let detail = i.project_detail(&project_id).unwrap();
                    let resolved = detail.resolved.iter().find(|r| r.id == runtime_id);

                    let Some(r) = resolved.filter(|r| r.installed_version.is_some()) else {
                        return Err(CoreError::ServiceError(format!(
                            "{runtime_id} is not resolved to an installed version for this project"
                        )));
                    };
                    let bin_dir = r.bin_dir.clone();

                    let binary = if r.source == ResolutionSource::Custom {
                        // A custom install's own path IS the binary — bin_dir above is just
                        // its parent directory (for PATH), not something to re-derive from.
                        i.custom_installs
                            .lock()
                            .unwrap()
                            .resolve(&runtime_id, r.requested_version.as_deref())
                            .map(|c| std::path::PathBuf::from(&c.path))
                            .ok_or_else(|| {
                                CoreError::ServiceError(format!(
                                    "{runtime_id} custom install vanished"
                                ))
                            })?
                    } else {
                        let version = r.installed_version.clone().unwrap();
                        i.runtimes
                            .binary_path(&runtime_id, &version)
                            .ok_or_else(|| {
                                CoreError::ServiceError(format!(
                                    "{runtime_id} {version} binary missing on disk"
                                ))
                            })?
                    };

                    // Prepend the resolved runtime's own directory to PATH so a command this
                    // process shells out to (e.g. `npm` calling back into `node`) also finds
                    // the project-selected version, not whatever's on the system PATH (§19).
                    let system_path = std::env::var("PATH").unwrap_or_default();
                    let new_path = match bin_dir {
                        Some(dir) => format!("{dir};{system_path}"),
                        None => system_path,
                    };
                    let mut env = vec![("PATH".to_string(), new_path)];
                    if runtime_id == "php" {
                        if let Some(v) = &r.installed_version {
                            if let Ok(ini) = i.php.write_ini(v) {
                                env.push(("PHPRC".into(), ini.display().to_string()));
                            }
                        }
                    }
                    let version_for_log = r.installed_version.clone().unwrap_or_default();
                    tracing::info!(command = "run_in_project", project = %project.name, runtime = %runtime_id, version = %version_for_log);
                    let id = i.supervisor.start(ProcessSpec {
                        name: format!("{}: {} {}", project.name, runtime_id, args.join(" ")),
                        executable: binary.display().to_string(),
                        args,
                        cwd: Some(project.path.clone()),
                        env,
                        restart: None,
                    });
                    Ok(R::ProcessStarted { id })
                }

                C::ListServices => Ok(R::Services {
                    services: {
                        let mut list = i.services.list();
                        for s in &mut list {
                            s.sleeping = i.idle.is_sleeping(&s.id);
                        }
                        if let Some(adminer) = i.adminer_service_status() {
                            list.push(adminer);
                        }
                        list
                    },
                }),
                C::GetIdleSettings => Ok(R::IdleSettings {
                    settings: crate::idle::load(i),
                }),
                C::SetIdleSettings { settings } => {
                    tracing::info!(command = "set_idle_settings");
                    Ok(R::IdleSettings {
                        settings: crate::idle::save(i, settings)?,
                    })
                }
                C::GetServiceAggregate => Ok(R::ServiceAggregate {
                    aggregate: self.service_aggregate(),
                }),
                C::ListCustomServices => Ok(R::CustomServices {
                    services: i.services.list_custom(),
                }),
                C::SaveCustomService { service } => {
                    tracing::info!(command = "save_custom_service", name = %service.name);
                    Ok(R::CustomService {
                        service: Box::new(
                            i.services
                                .save_custom(service)
                                .map_err(CoreError::ServiceError)?,
                        ),
                    })
                }
                C::RemoveCustomService { id } => {
                    i.services
                        .remove_custom(&id)
                        .map_err(CoreError::ServiceError)?;
                    Ok(R::Ok)
                }
                C::StartService { id } => {
                    tracing::info!(command = "start_service", id = %id);
                    if id == "adminer" {
                        if i.start_adminer_if_installed()?.is_none() {
                            return Err(CoreError::failed_fix(
                                "Adminer is not installed",
                                "The Adminer runtime has not been downloaded yet.",
                                "Install Adminer from Runtimes or click Open in Adminer on the Databases page.",
                            ));
                        }
                        return Ok(R::Ok);
                    }
                    let auto_temp = i
                        .settings
                        .lock()
                        .unwrap()
                        .get("ports.auto_temp_on_other_user")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false);
                    if crate::web::SERVER_IDS.contains(&id.as_str()) {
                        // A web server renders the sites assigned to it, then binds its ports.
                        // Uses `ensure_web_server_started` so concurrent starts coalesce and
                        // an already-running-and-ready server is a no-op.
                        let mut used_auto_temp = false;
                        if auto_temp && !i.services.is_running_and_ready(&id) {
                            let cfg = i.web_config();
                            let configured = cfg.effective_ports(&id);
                            let http_info =
                                crate::port::inspect_port_conflict(configured.http, &i.paths);
                            let https_info =
                                crate::port::inspect_port_conflict(configured.https, &i.paths);
                            let http_auto =
                                !matches!(http_info.status, crate::port::PortStatus::Free)
                                    && (http_info.held_by_other_ols_user
                                        || http_info.held_by_other_user
                                        || !http_info.can_free_port);
                            let https_auto =
                                !matches!(https_info.status, crate::port::PortStatus::Free)
                                    && (https_info.held_by_other_ols_user
                                        || https_info.held_by_other_user
                                        || !https_info.can_free_port);
                            if http_auto || https_auto {
                                let http = if http_auto {
                                    http_info.next_available_port.unwrap_or(configured.http)
                                } else {
                                    configured.http
                                };
                                let https = if https_auto || configured.https == http {
                                    crate::port::next_available_port_excluding(
                                        configured.https,
                                        &[http],
                                    )
                                    .unwrap_or(configured.https)
                                } else {
                                    configured.https
                                };
                                i.web
                                    .set_temp_ports(&id, Some(crate::web::Ports { http, https }));
                                used_auto_temp = true;
                            }
                        }
                        i.services
                            .set_desired_state(&id, crate::service::DesiredState::Running);
                        match i.ensure_web_server_started(&id) {
                            Ok(_) => {
                                i.services.clear_start_failure(&id);
                                crate::lan::restore_always(i);
                            }
                            Err(e) => {
                                if used_auto_temp {
                                    i.web.set_temp_ports(&id, None);
                                }
                                if i.services.is_running_and_ready(&id) {
                                    i.services.clear_start_failure(&id);
                                } else {
                                    i.services.record_start_failure(&id, e.to_string());
                                    return Err(e);
                                }
                            }
                        }
                    } else {
                        let mut used_auto_temp = false;
                        if auto_temp && !i.services.is_running_and_ready(&id) {
                            if let Some(base_port) = i.services.effective_port(&id) {
                                if !crate::port::port_is_free(base_port) {
                                    let info =
                                        crate::port::inspect_port_conflict(base_port, &i.paths);
                                    if info.held_by_other_ols_user
                                        || info.held_by_other_user
                                        || !info.can_free_port
                                    {
                                        if let Some(next_port) = info.next_available_port {
                                            i.services.set_temp_port(&id, Some(next_port));
                                            used_auto_temp = true;
                                        }
                                    }
                                }
                            }
                        }
                        if let Err(e) = i.services.start(&id) {
                            if used_auto_temp {
                                i.services.set_temp_port(&id, None);
                            }
                            if i.services.is_running_and_ready(&id) {
                                i.services.clear_start_failure(&id);
                            } else {
                                return Err(CoreError::ServiceError(e));
                            }
                        }
                    }
                    Ok(R::Ok)
                }
                C::StartServiceOnPort { id, port } => {
                    tracing::info!(command = "start_service_on_port", id = %id, port);
                    if port == 0 {
                        return Err(CoreError::ServiceError(
                            "Temporary port must be between 1 and 65535.".into(),
                        ));
                    }
                    if !crate::port::port_is_free(port) {
                        let info = crate::port::inspect_port_conflict(port, &i.paths);
                        return Err(CoreError::ServiceError(info.message));
                    }
                    if crate::web::SERVER_IDS.contains(&id.as_str()) {
                        let cfg = i.web_config();
                        let configured = cfg.effective_ports(&id);
                        let (http, https) = if crate::port::port_is_free(configured.http)
                            && !crate::port::port_is_free(configured.https)
                        {
                            (configured.http, port)
                        } else {
                            let https = if configured.https != port
                                && crate::port::port_is_free(configured.https)
                            {
                                configured.https
                            } else {
                                crate::port::next_available_port_excluding(
                                    configured.https,
                                    &[port],
                                )
                                .ok_or_else(|| {
                                    CoreError::ServiceError(
                                        "No free temporary HTTPS port was found.".into(),
                                    )
                                })?
                            };
                            (port, https)
                        };
                        i.web
                            .set_temp_ports(&id, Some(crate::web::Ports { http, https }));
                        i.services
                            .set_desired_state(&id, crate::service::DesiredState::Running);
                        // Use `apply_web_server` (serialized by `server_lock`) rather than
                        // `ensure_web_server_started` so we never coalesce onto an in-flight
                        // start targeting the old conflicted ports.
                        if let Err(e) = i.apply_web_server(&id, &[]) {
                            i.web.set_temp_ports(&id, None);
                            i.services.record_start_failure(&id, e.to_string());
                            return Err(e);
                        }
                        if !i.web.is_running_id(&id) {
                            i.web.set_temp_ports(&id, None);
                            let msg =
                                format!("{id} did not start on temporary ports {http} / {https}.");
                            i.services.record_start_failure(&id, msg.clone());
                            return Err(CoreError::ServiceError(msg));
                        }
                        i.services.clear_start_failure(&id);
                        crate::lan::restore_always(i);
                        return Ok(R::Ok);
                    }
                    i.services.set_temp_port(&id, Some(port));
                    if let Err(e) = i.services.start(&id) {
                        i.services.set_temp_port(&id, None);
                        return Err(CoreError::ServiceError(e));
                    }
                    Ok(R::Ok)
                }
                C::SetServicePort { id, port } => {
                    tracing::info!(command = "set_service_port", id = %id, port = ?port);
                    let default_port = i
                        .services
                        .validate_custom_port(&id, port)
                        .map_err(CoreError::ServiceError)?;
                    let target_port = port.unwrap_or(default_port);
                    let was_running = i.services.is_running(&id);
                    let held_by_self =
                        was_running && i.services.effective_port(&id) == Some(target_port);
                    if !held_by_self && !crate::port::port_is_free(target_port) {
                        let info = crate::port::inspect_port_conflict(target_port, &i.paths);
                        return Err(CoreError::ServiceError(info.message));
                    }
                    if was_running {
                        i.services.stop(&id).map_err(CoreError::ServiceError)?;
                    }
                    i.services
                        .set_custom_port(&id, port)
                        .map_err(CoreError::ServiceError)?;
                    {
                        let mut settings = i.settings.lock().unwrap();
                        let val = port
                            .map(|p| serde_json::json!(p))
                            .unwrap_or(serde_json::Value::Null);
                        settings.set(format!("services.{id}.port"), val)?;
                    }
                    if was_running {
                        i.services.start(&id).map_err(CoreError::ServiceError)?;
                    }
                    Ok(R::Ok)
                }
                C::StopService { id } => {
                    if id == "adminer" {
                        i.stop_adminer_server();
                    } else if crate::web::SERVER_IDS.contains(&id.as_str()) {
                        i.web.stop_server(&id);
                        i.services.clear_start_failure(&id);
                        crate::lan::reconcile(i);
                    } else {
                        i.services.stop(&id).map_err(CoreError::ServiceError)?;
                    }
                    Ok(R::Ok)
                }

                C::StopAll => {
                    tracing::info!(command = "stop_all");
                    i.supervisor.mark_all_expected_stops();
                    // Order matters: the specific owners go first so the sweep below only
                    // has to catch strays (a scheduled job re-spawned mid-loop, a project
                    // command with no owner left to stop it).
                    i.stop_all_tunnels();
                    i.stop_all_workers();
                    i.web.stop();
                    i.stop_adminer_server();
                    crate::lan::stop_all(i, false);
                    let mut failed = Vec::new();
                    for service in i.services.list() {
                        if !service.running {
                            continue;
                        }
                        if let Err(e) = i.services.stop(&service.id) {
                            // A stop that fails leaves the service running, which is
                            // exactly why the mark would stay green — so it is collected
                            // and reported instead of being dropped.
                            tracing::warn!(id = %service.id, error = %e, "stop all: did not stop");
                            failed.push(format!("{}: {e}", service.id));
                        }
                    }
                    // The sweep is what makes "stop all" mean all. A process the OS
                    // refuses to kill is the one case where the mark staying green is
                    // correct, so it is named rather than swallowed.
                    if !i.supervisor.stop_all_and_wait(Duration::from_secs(10)) {
                        for p in i.supervisor.snapshot() {
                            if matches!(
                                p.state,
                                crate::process::ProcessState::Starting
                                    | crate::process::ProcessState::Running
                                    | crate::process::ProcessState::Restarting
                            ) {
                                failed.push(p.name);
                            }
                        }
                    }
                    Ok(R::StoppedEverything {
                        still_running: failed,
                    })
                }
                C::SetSecret { key, value } => {
                    // Never log the value itself, only that a secret was set (§141).
                    tracing::info!(command = "set_secret", key = %key);
                    crate::secrets::set_secret(&key, &value).map_err(CoreError::ServiceError)?;
                    Ok(R::Ok)
                }
                C::GetSecret { key } => {
                    let value =
                        crate::secrets::get_secret(&key).map_err(CoreError::ServiceError)?;
                    Ok(R::Secret { key, value })
                }
                C::DeleteSecret { key } => {
                    crate::secrets::delete_secret(&key).map_err(CoreError::ServiceError)?;
                    Ok(R::Ok)
                }

                C::ListDbTools => {
                    // A user-pinned custom path always wins over auto-detection (§126).
                    let mut tools = crate::dbtools::detect_db_tools();
                    let custom = i.custom_installs.lock().unwrap();
                    for tool in &mut tools {
                        if let Some(c) = custom.resolve(&tool.id, None) {
                            tool.found_path = Some(c.path.clone());
                        }
                    }
                    Ok(R::DbTools { tools })
                }
                C::OpenDbTool { id } => {
                    let path = i
                        .custom_installs
                        .lock()
                        .unwrap()
                        .resolve(&id, None)
                        .map(|c| c.path.clone())
                        .or_else(|| {
                            i.ext_tools
                                .lock()
                                .unwrap()
                                .get(&id)
                                .map(|t| t.executable.clone())
                                .filter(|p| !p.is_empty())
                        })
                        .or_else(|| {
                            crate::dbtools::detect_db_tools()
                                .into_iter()
                                .find(|t| t.id == id)
                                .and_then(|t| t.found_path)
                        })
                        .ok_or_else(|| {
                            CoreError::ServiceError(format!("{id} was not found on this system"))
                        })?;
                    if !std::path::Path::new(&path).is_file() {
                        return Err(CoreError::failed_fix(
                            format!("Executable not found for '{id}'"),
                            format!("The file '{path}' does not exist on disk."),
                            "Locate or browse for the correct executable under External tools.",
                        ));
                    }
                    // A standalone GUI app the user drives themselves — not managed/supervised.
                    crate::dbtools::launch(&path, &[], false).map_err(CoreError::ServiceError)?;
                    Ok(R::Ok)
                }
                C::AdminerStatus => Ok(R::AdminerStatus {
                    status: i.adminer_status(),
                }),
                C::OpenAdminer {
                    engine,
                    database,
                    path,
                } => {
                    tracing::info!(command = "open_adminer", engine = %engine);
                    let url = i.open_adminer(&engine, database.as_deref(), path.as_deref())?;
                    Ok(R::Text { text: url })
                }
                C::ListAdminerPlugins => Ok(R::AdminerPlugins {
                    report: i.list_adminer_plugins(),
                }),
                C::InstallAdminerPlugin { id } => {
                    tracing::info!(command = "install_adminer_plugin", id = %id);
                    Ok(R::AdminerPlugins {
                        report: i.install_adminer_plugin(&id)?,
                    })
                }
                C::SetAdminerPluginEnabled { id, enabled } => {
                    tracing::info!(command = "set_adminer_plugin_enabled", id = %id, enabled);
                    Ok(R::AdminerPlugins {
                        report: i.set_adminer_plugin_enabled(&id, enabled)?,
                    })
                }
                C::ImportAdminerPlugin { path } => {
                    tracing::info!(command = "import_adminer_plugin");
                    Ok(R::AdminerPlugins {
                        report: i.import_adminer_plugin(&path)?,
                    })
                }
                C::RemoveAdminerPlugin { id } => {
                    tracing::info!(command = "remove_adminer_plugin", id = %id);
                    Ok(R::AdminerPlugins {
                        report: i.remove_adminer_plugin(&id)?,
                    })
                }

                C::SetCustomInstall { id, label, path } => {
                    i.custom_installs.lock().unwrap().set(&id, &label, &path)?;
                    i.sync_php_external();
                    Ok(R::Ok)
                }
                C::RemoveCustomInstall { id, label } => {
                    i.custom_installs.lock().unwrap().remove(&id, &label)?;
                    i.sync_php_external();
                    Ok(R::Ok)
                }
                C::ScanPhpFolder { dir } => {
                    let found = crate::php::scan_folder(std::path::Path::new(&dir));
                    {
                        let mut store = i.custom_installs.lock().unwrap();
                        for f in &found {
                            store.set("php", &f.version, &f.php_exe)?;
                        }
                    }
                    i.sync_php_external();
                    Ok(R::PhpScan { found })
                }
                C::ListPhpExtensions { version } => Ok(R::PhpExtensions {
                    report: i.php.extensions_report(&version),
                }),
                C::SetPhpExtension {
                    version,
                    name,
                    enabled,
                } => {
                    tracing::info!(command = "set_php_extension", version = %version, name = %name, enabled);
                    i.php
                        .set_extension(&version, &name, enabled)
                        .map_err(CoreError::ServiceError)?;
                    Ok(R::PhpExtensions {
                        report: i.php.extensions_report(&version),
                    })
                }
                C::InstallPhpExtension { version, name } => {
                    tracing::info!(command = "install_php_extension", version = %version, name = %name);
                    i.php
                        .install_extension(&version, &name)
                        .map_err(CoreError::ServiceError)?;
                    Ok(R::PhpExtensions {
                        report: i.php.extensions_report(&version),
                    })
                }
                C::ListPeclPackages => Ok(R::Names {
                    names: i.php.pecl_packages().map_err(CoreError::ServiceError)?,
                }),
                C::ListCustomInstalls => Ok(R::CustomInstalls {
                    entries: i.custom_installs.lock().unwrap().list(),
                }),

                // ---- Stage 6
                other => {
                    unhandled = Some(other);
                    return Ok(R::Ok);
                }
            };
            res
        })();
        if let Some(cmd) = unhandled {
            Err(cmd)
        } else {
            Ok(outcome)
        }
    }
}
