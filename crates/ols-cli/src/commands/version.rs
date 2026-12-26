use std::process::Command;
use std::sync::Arc;

use ols_core::command::{CoreCommand as C, CoreResponse as Res};
use ols_core::pathmgr::PathMgr;
use ols_core::runtime::RuntimeManager;

use crate::args::{AliasCmd, VersionCacheCmd, VersionCmd};
use crate::ctx::{Ctx, R};

pub fn version(ctx: &Ctx, cmd: VersionCmd) -> R<()> {
    match cmd {
        VersionCmd::List { tool } => match ctx.call(C::RuntimeVersionsList { tool })? {
            Res::RuntimeVersions {
                status,
                installed,
                available: _,
            } => {
                if ctx.json {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&serde_json::json!({
                            "status": status,
                            "installed": installed,
                        }))
                        .unwrap_or_default()
                    );
                } else {
                    for (t, vers) in &installed {
                        let def = status
                            .defaults
                            .get(t)
                            .and_then(|d| d.as_deref())
                            .unwrap_or("(none)");
                        println!("{t} (default: {def})");
                        if vers.is_empty() {
                            println!("  (no versions installed)");
                        } else {
                            for v in vers {
                                let mark = if def == v.as_str() { " [default]" } else { "" };
                                println!("  - {v}{mark}");
                            }
                        }
                    }
                    if !status.aliases.is_empty() {
                        println!("aliases:");
                        for a in &status.aliases {
                            let flag = if a.broken { " [broken]" } else { "" };
                            println!("  - {} -> {} {}{}", a.name, a.tool, a.version, flag);
                        }
                    }
                    if let Some(c) = &status.composer {
                        println!("composer: {} ({})", c.version, c.channel);
                    }
                }
                Ok(())
            }
            other => Err(format!("unexpected response: {other:?}")),
        },
        VersionCmd::Install { tool, version } => {
            match ctx.call(C::RuntimeVersionInstall { tool, version })? {
                Res::RuntimeInstallStarted {
                    tool,
                    version,
                    state,
                } => {
                    println!("{tool} {version}: {state}");
                    Ok(())
                }
                other => Err(format!("unexpected response: {other:?}")),
            }
        }
        VersionCmd::Default { tool, version } => {
            match ctx.call(C::RuntimeDefaultSet { tool, version })? {
                Res::RuntimePathStatus { status } => {
                    if ctx.json {
                        println!(
                            "{}",
                            serde_json::to_string_pretty(&status).unwrap_or_default()
                        );
                    } else {
                        println!("Default updated. Open a new terminal to pick up the change.");
                    }
                    Ok(())
                }
                other => Err(format!("unexpected response: {other:?}")),
            }
        }
        VersionCmd::Clear { tool } => match ctx.call(C::RuntimeDefaultClear { tool })? {
            Res::RuntimePathStatus { status } => {
                if ctx.json {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&status).unwrap_or_default()
                    );
                } else {
                    println!("Default cleared.");
                }
                Ok(())
            }
            other => Err(format!("unexpected response: {other:?}")),
        },
        VersionCmd::Remove {
            tool,
            version,
            remove_aliases,
        } => match ctx.call(C::RuntimeVersionRemove {
            tool,
            version,
            remove_aliases,
        })? {
            Res::RuntimePathStatus { status } => {
                if ctx.json {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&status).unwrap_or_default()
                    );
                } else {
                    println!("Version removed.");
                }
                Ok(())
            }
            other => Err(format!("unexpected response: {other:?}")),
        },
        VersionCmd::Migrate {
            tool,
            old_version,
            new_version,
        } => match ctx.call(C::MigrateRuntimePatch {
            tool,
            old_version,
            new_version,
        })? {
            Res::RuntimePatchMigrated { report } => {
                if ctx.json {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&report).unwrap_or_default()
                    );
                } else {
                    println!(
                        "Migrated {} {} -> {} ({} items copied).",
                        report.tool,
                        report.from,
                        report.to,
                        report.copied_items.len()
                    );
                    for item in &report.copied_items {
                        println!("  + {item}");
                    }
                    for w in &report.warnings {
                        eprintln!("warning: {w}");
                    }
                }
                Ok(())
            }
            other => Err(format!("unexpected response: {other:?}")),
        },
        VersionCmd::Cache(cache_cmd) => match cache_cmd {
            VersionCacheCmd::Scan => match ctx.call(C::ScanAppCache)? {
                Res::AppCacheScan { report } => {
                    if ctx.json {
                        println!(
                            "{}",
                            serde_json::to_string_pretty(&report).unwrap_or_default()
                        );
                    } else {
                        println!("Total reclaimable: {} bytes", report.total_bytes);
                        for item in &report.items {
                            println!(
                                "  - {} ({}): {} bytes, {} files",
                                item.id, item.label, item.bytes, item.files
                            );
                        }
                    }
                    Ok(())
                }
                other => Err(format!("unexpected response: {other:?}")),
            },
            VersionCacheCmd::Clean { items } => {
                let item_ids = if items.is_empty() {
                    match ctx.call(C::ScanAppCache)? {
                        Res::AppCacheScan { report } => report
                            .items
                            .into_iter()
                            .filter(|i| i.default_selected)
                            .map(|i| i.id)
                            .collect(),
                        other => return Err(format!("unexpected response: {other:?}")),
                    }
                } else {
                    items
                };
                match ctx.call(C::CleanAppCache { item_ids })? {
                    Res::AppCacheCleaned { report } => {
                        if ctx.json {
                            println!(
                                "{}",
                                serde_json::to_string_pretty(&report).unwrap_or_default()
                            );
                        } else {
                            println!(
                                "Freed {} bytes across {} files.",
                                report.freed_bytes, report.removed_files
                            );
                            for w in &report.warnings {
                                eprintln!("warning: {w}");
                            }
                        }
                        Ok(())
                    }
                    other => Err(format!("unexpected response: {other:?}")),
                }
            }
        },
        VersionCmd::Alias(alias_cmd) => match alias_cmd {
            AliasCmd::Add {
                name,
                tool,
                version,
            } => match ctx.call(C::RuntimeAliasSet {
                name,
                tool,
                version,
            })? {
                Res::RuntimePathStatus { status } => {
                    if ctx.json {
                        println!(
                            "{}",
                            serde_json::to_string_pretty(&status).unwrap_or_default()
                        );
                    } else {
                        println!("Alias saved.");
                    }
                    Ok(())
                }
                other => Err(format!("unexpected response: {other:?}")),
            },
            AliasCmd::Remove { name } => match ctx.call(C::RuntimeAliasRemove { name })? {
                Res::RuntimePathStatus { status } => {
                    if ctx.json {
                        println!(
                            "{}",
                            serde_json::to_string_pretty(&status).unwrap_or_default()
                        );
                    } else {
                        println!("Alias removed.");
                    }
                    Ok(())
                }
                other => Err(format!("unexpected response: {other:?}")),
            },
            AliasCmd::List => match ctx.call(C::RuntimeAliasList)? {
                Res::RuntimeAliases { aliases } => {
                    if ctx.json {
                        println!(
                            "{}",
                            serde_json::to_string_pretty(&aliases).unwrap_or_default()
                        );
                    } else if aliases.is_empty() {
                        println!("No aliases configured.");
                    } else {
                        for a in aliases {
                            println!("{} -> {} {}", a.name, a.tool, a.version);
                        }
                    }
                    Ok(())
                }
                other => Err(format!("unexpected response: {other:?}")),
            },
        },
    }
}

/// Run ONE command with the resolved alias or `tool@version` prepended to child PATH.
/// Spawns directly with `Command::new().args()` (no shell).
pub fn run_with_version(ctx: &Ctx, spec: String, command: Vec<String>) -> R<()> {
    let Some((program, args)) = command.split_first() else {
        return Err("missing command to run".into());
    };
    let rt = Arc::new(RuntimeManager::new(ctx.paths.clone()));
    let mgr = PathMgr::system(ctx.paths.clone(), rt);
    let (tool, _version, bin_dir) = mgr.resolve_run_target(&spec).map_err(|d| match d.fix {
        Some(fix) if !fix.trim().is_empty() => format!("{}: {} (Fix: {fix})", d.problem, d.cause),
        _ => format!("{}: {}", d.problem, d.cause),
    })?;

    let existing_path = std::env::var_os("PATH").unwrap_or_default();
    let mut parts = vec![bin_dir.clone(), bin_dir.join("Scripts")];
    parts.extend(std::env::split_paths(&existing_path));
    let new_path = std::env::join_paths(parts).map_err(|e| format!("failed to build PATH: {e}"))?;

    let mut cmd = Command::new(program);
    cmd.args(args).env("PATH", new_path);
    if tool == ols_core::pathmgr::Tool::Php {
        cmd.env_remove("PHPRC");
    }
    let status = cmd
        .status()
        .map_err(|e| format!("failed to run `{program}`: {e}"))?;

    if !status.success() {
        let code = status.code().unwrap_or(1);
        std::process::exit(code);
    }
    Ok(())
}
