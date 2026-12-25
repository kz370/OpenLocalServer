use super::super::types::*;
use super::super::Core;
use crate::error::CoreError;

impl Core {
    pub(crate) fn dispatch_domains(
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
                C::GetWebStatus => {
                    // The UI polls this: a web server that died or a site turned off ends its
                    // sharing right away rather than at the next minute.
                    crate::lan::reconcile(i);
                    Ok(R::WebStatus {
                        status: Box::new(
                            i.web
                                .status(&i.web_config(), &i.domains.lock().unwrap().list()),
                        ),
                    })
                }
                C::GetWebConfig => Ok(R::WebConfig {
                    config: i.web_config(),
                }),
                C::ListDomains => {
                    // Picks up a site the Explorer right-click menu or the `ols` command line
                    // added while the app was running: that write came from another process,
                    // so the in-memory store has to be re-read before it is reported.
                    if i.reload_external_changes() {
                        tracing::info!("re-read the stores after an outside change");
                    }
                    // This is polled every few seconds; reconciliation can run hosts-file
                    // elevation and web-server reloads, so keep this path read-only.
                    let records = i.domains.lock().unwrap().list();
                    let active: std::collections::HashSet<_> = records
                        .into_iter()
                        .filter(|domain| i.site_is_active(domain))
                        .map(|domain| domain.hostname)
                        .collect();
                    Ok(R::Domains {
                        domains: i
                            .domain_summaries()
                            .into_iter()
                            .filter(|d| active.contains(&d.hostname))
                            .collect(),
                    })
                }
                C::GetDomain { hostname } => {
                    let mut d = i.domains.lock().unwrap().get(&hostname).ok_or_else(|| {
                        CoreError::DomainError(format!("{hostname} is not a known domain"))
                    })?;
                    d.created_by = crate::domain::store::effective_created_by(&d, &i.paths);
                    Ok(R::Domain {
                        domain: Box::new(d),
                    })
                }
                C::AddDomain { domain } => {
                    tracing::info!(command = "add_domain", hostname = %domain.hostname);
                    Ok(R::Domain {
                        domain: Box::new(i.add_domain(domain)?),
                    })
                }
                C::UpdateDomain { domain } => Ok(R::Domain {
                    domain: Box::new(i.update_domain(domain)?),
                }),
                C::RemoveDomain { hostname } => {
                    i.remove_domain(&hostname)?;
                    i.reconcile()?;
                    Ok(R::Ok)
                }
                C::DeleteSite { hostname } => {
                    i.delete_site(&hostname)?;
                    i.reconcile()?;
                    let moved = i.pending_site_undo.lock().unwrap().get(&hostname).cloned();
                    if let Some(moved) = moved {
                        Ok(R::ExcludedSiteMoved {
                            hostname,
                            source: moved.source.display().to_string(),
                            destination: moved.destination.display().to_string(),
                        })
                    } else {
                        Ok(R::Ok)
                    }
                }
                C::RestoreExcludedSite { hostname } => {
                    i.restore_excluded_site(&hostname)?;
                    i.reconcile()?;
                    Ok(R::Ok)
                }
                C::SetDomainEnabled { hostname, enabled } => {
                    i.set_domain_enabled(&hostname, enabled)?;
                    i.docker_follow_enabled(std::slice::from_ref(&hostname), enabled);
                    Ok(R::Ok)
                }
                C::SetSiteLiveReload { hostname, enabled } => {
                    tracing::info!(command = "set_site_live_reload", hostname = %hostname, enabled);
                    i.set_site_live_reload(&hostname, enabled)?;
                    Ok(R::Ok)
                }
                C::BulkSetDomainsEnabled { hostnames, enabled } => {
                    tracing::info!(
                        command = "bulk_set_domains_enabled",
                        sites = hostnames.len(),
                        enabled
                    );
                    let out = i.set_domains_enabled(&hostnames, enabled)?;
                    let applied: Vec<String> = hostnames
                        .iter()
                        .filter(|h| !out.skipped.iter().any(|s| s.starts_with(h.as_str())))
                        .cloned()
                        .collect();
                    i.docker_follow_enabled(&applied, enabled);
                    Ok(R::Bulk {
                        changed: out.changed,
                        skipped: out.skipped,
                    })
                }
                C::BulkRemoveDomains { hostnames } => {
                    tracing::info!(command = "bulk_remove_domains", sites = hostnames.len());
                    let out = i.remove_domains(&hostnames)?;
                    i.reconcile()?;
                    Ok(R::Bulk {
                        changed: out.changed,
                        skipped: out.skipped,
                    })
                }
                C::BulkDeleteSites { hostnames } => {
                    tracing::info!(command = "bulk_delete_sites", sites = hostnames.len());
                    let out = i.delete_sites(&hostnames)?;
                    i.reconcile()?;
                    Ok(R::Bulk {
                        changed: out.changed,
                        skipped: out.skipped,
                    })
                }
                C::BulkSetDomainServer { hostnames, server } => {
                    tracing::info!(command = "bulk_set_domain_server", sites = hostnames.len(), server = ?server);
                    let out = i.set_domain_servers(&hostnames, server.as_deref())?;
                    Ok(R::Bulk {
                        changed: out.changed,
                        skipped: out.skipped,
                    })
                }
                C::RenameDomain {
                    hostname,
                    new_hostname,
                } => {
                    tracing::info!(command = "rename_domain", from = %hostname, to = %new_hostname);
                    Ok(R::Domain {
                        domain: Box::new(i.rename_domain(&hostname, &new_hostname)?),
                    })
                }
                C::SetDomainIcon { hostname, icon } => {
                    let mut domains = i.domains.lock().unwrap();
                    let mut d = domains.get(&hostname).ok_or_else(|| {
                        CoreError::DomainError(format!("{hostname} is not a known domain"))
                    })?;
                    let clean_icon = icon.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
                    d.icon = clean_icon;
                    domains.update(d)?;
                    Ok(R::Ok)
                }
                C::SetSiteIconImage {
                    hostname,
                    folder,
                    webp_base64,
                } => {
                    let d = if let Some(h) = &hostname {
                        i.domains.lock().unwrap().get(h)
                    } else {
                        None
                    };
                    let is_proxy = d.as_ref().is_some_and(|site| {
                        matches!(site.kind, crate::domain::SiteKind::Proxy { .. })
                    });

                    let raw_b64 = if let Some(idx) = webp_base64.find(',') {
                        &webp_base64[idx + 1..]
                    } else {
                        &webp_base64
                    };
                    let bytes = crate::app::from_base64(raw_b64.trim()).map_err(|e| {
                        CoreError::DomainError(format!("Invalid base64 image data: {e}"))
                    })?;

                    if bytes.len() > 10 * 1024 * 1024 {
                        return Err(CoreError::DomainError(
                            "Image data exceeds 10MB limit".into(),
                        ));
                    }

                    if is_proxy {
                        let h = hostname.as_deref().unwrap_or("proxy_site");
                        let proxy_dir = i.paths.proxy_site_images_dir();
                        std::fs::create_dir_all(&proxy_dir).map_err(|e| {
                            CoreError::DomainError(format!(
                                "Failed to create proxy-site-images folder: {e}"
                            ))
                        })?;
                        let icon_path = proxy_dir.join(crate::app::proxy_icon_filename(h));
                        std::fs::write(&icon_path, &bytes).map_err(|e| {
                            CoreError::DomainError(format!("Failed to write proxy site icon: {e}"))
                        })?;
                    } else {
                        let target_dir = if let Some(f) = folder.filter(|s| !s.trim().is_empty()) {
                            std::path::PathBuf::from(f)
                        } else if let Some(ref site) = d {
                            let projects = i.projects.lock().unwrap().list();
                            std::path::PathBuf::from(crate::app::site_folder(site, &projects))
                        } else {
                            return Err(CoreError::DomainError(
                                "Neither hostname nor folder was provided".into(),
                            ));
                        };

                        if !target_dir.is_dir() {
                            return Err(CoreError::DomainError(format!(
                                "Folder does not exist: {}",
                                target_dir.display()
                            )));
                        }

                        let icon_path = target_dir.join("ols_site_icon.webp");
                        std::fs::write(&icon_path, &bytes).map_err(|e| {
                            CoreError::DomainError(format!(
                                "Failed to write ols_site_icon.webp: {e}"
                            ))
                        })?;
                    }
                    crate::app::clear_probe_cache();
                    Ok(R::Ok)
                }
                C::RemoveSiteIconImage { hostname, folder } => {
                    let d = if let Some(h) = &hostname {
                        i.domains.lock().unwrap().get(h)
                    } else {
                        None
                    };
                    let is_proxy = d.as_ref().is_some_and(|site| {
                        matches!(site.kind, crate::domain::SiteKind::Proxy { .. })
                    });

                    if is_proxy {
                        if let Some(h) = &hostname {
                            let proxy_icon = i
                                .paths
                                .proxy_site_images_dir()
                                .join(crate::app::proxy_icon_filename(h));
                            if proxy_icon.exists() {
                                let _ = std::fs::remove_file(proxy_icon);
                            }
                        }
                    } else {
                        let target_dir = if let Some(f) = folder.filter(|s| !s.trim().is_empty()) {
                            std::path::PathBuf::from(f)
                        } else if let Some(ref site) = d {
                            let projects = i.projects.lock().unwrap().list();
                            std::path::PathBuf::from(crate::app::site_folder(site, &projects))
                        } else {
                            return Err(CoreError::DomainError(
                                "Neither hostname nor folder was provided".into(),
                            ));
                        };

                        let icon_path = target_dir.join("ols_site_icon.webp");
                        if icon_path.exists() {
                            let _ = std::fs::remove_file(icon_path);
                        }
                        if let Some(h) = &hostname {
                            let proxy_icon = i
                                .paths
                                .proxy_site_images_dir()
                                .join(crate::app::proxy_icon_filename(h));
                            if proxy_icon.exists() {
                                let _ = std::fs::remove_file(proxy_icon);
                            }
                        }
                    }
                    crate::app::clear_probe_cache();
                    Ok(R::Ok)
                }
                C::ReadImageFile { path } => {
                    let p = std::path::Path::new(&path);
                    if !p.is_file() {
                        return Err(CoreError::DomainError(format!(
                            "Image file does not exist: {path}"
                        )));
                    }
                    let bytes = std::fs::read(p)
                        .map_err(|e| CoreError::DomainError(format!("Failed to read file: {e}")))?;
                    if bytes.len() > 20 * 1024 * 1024 {
                        return Err(CoreError::DomainError(
                            "Image file exceeds 20MB limit".into(),
                        ));
                    }
                    let ext = p
                        .extension()
                        .and_then(|e| e.to_str())
                        .unwrap_or("")
                        .to_lowercase();
                    let mime = match ext.as_str() {
                        "webp" => "image/webp",
                        "png" => "image/png",
                        "jpg" | "jpeg" => "image/jpeg",
                        "svg" => "image/svg+xml",
                        "gif" => "image/gif",
                        "bmp" => "image/bmp",
                        "ico" => "image/x-icon",
                        _ => "application/octet-stream",
                    };
                    let data_url = format!("data:{mime};base64,{}", crate::app::to_base64(&bytes));
                    Ok(R::ImageFile { data_url })
                }
                C::ListSiteIconLibrary => Ok(R::SiteIconLibrary {
                    icons: crate::app::list_site_icon_library(&i.paths.site_icons_dir()),
                }),
                C::DuplicateDomain {
                    hostname,
                    new_hostname,
                } => Ok(R::Domain {
                    domain: Box::new(i.duplicate_domain(&hostname, &new_hostname)?),
                }),
                C::SuggestDomain {
                    project_id,
                    template,
                } => {
                    let project = i.projects.lock().unwrap().get(&project_id).ok_or_else(|| {
                        CoreError::failed(
                            "Project not found",
                            format!("{project_id} is not a registered project"),
                        )
                    })?;
                    Ok(R::Text {
                        text: crate::domain::apply_template(&template, &project.name),
                    })
                }
                C::ApplyWeb { overwrite } => {
                    tracing::info!(command = "apply_web");
                    let retry = CoreCommand::ApplyWeb { overwrite: vec![] };
                    let reports = i.journaled(
                        "apply_web",
                        "Apply the web configuration",
                        Some(
                            "Restore the previous config from a site's history on the Config page.",
                        ),
                        Some(retry),
                        || i.apply_web(&overwrite),
                    )?;
                    Ok(R::Applied { reports })
                }
                C::StopWeb => {
                    i.web.stop();
                    crate::lan::stop_all(i, false);
                    Ok(R::Ok)
                }
                C::ValidateWeb => Ok(R::Text {
                    text: i.web.validate(&i.web_config())?,
                }),
                C::RestartSiteApp { hostname } => {
                    i.web.restart_app(&hostname);
                    i.apply_web(&[])?;
                    Ok(R::Ok)
                }
                C::SyncHosts => {
                    // Reconciliation is the only source for managed hosts entries,
                    // so hidden and marker-file sites cannot be reintroduced here.
                    // Fail loudly if the helper/elevation fails instead of silently warning.
                    i.sync_hosts_strict()?;
                    let (_, reports) = i.reconcile_with_reports()?;
                    Ok(R::Applied { reports })
                }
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
