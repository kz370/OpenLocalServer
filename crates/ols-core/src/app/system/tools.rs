use std::path::{Path, PathBuf};

use crate::app::*;
use crate::dbtools;
use crate::error::CoreError;

impl Inner {
    pub fn open_database(
        &self,
        engine: &str,
        database: Option<&str>,
        path: Option<&str>,
        tool_id: Option<&str>,
    ) -> Result<(), CoreError> {
        if tool_id == Some("adminer") {
            return self.open_adminer(engine, database, path).map(|_| ());
        }

        let info = self
            .services
            .connection_info(engine, database, path)
            .map_err(svc)?;

        let detected = dbtools::detect_db_tools();
        let custom_path = |id: &str| {
            self.custom_installs
                .lock()
                .unwrap()
                .resolve(id, None)
                .map(|c| c.path.clone())
        };
        let find = |id: &str| {
            custom_path(id)
                .or_else(|| {
                    self.ext_tools
                        .lock()
                        .unwrap()
                        .get(id)
                        .map(|t| t.executable.clone())
                        .filter(|p| !p.is_empty())
                })
                .or_else(|| {
                    detected
                        .iter()
                        .find(|t| t.id == id)
                        .and_then(|t| t.found_path.clone())
                })
        };

        // 1) An explicitly chosen or engine-registered external tool from ExternalToolStore:
        let registered = {
            let store = self.ext_tools.lock().unwrap();
            match tool_id {
                Some(id) => store.get(id).cloned(),
                None => store.for_engine(engine).cloned(),
            }
        };
        if let Some(tool) = registered {
            if tool.executable.is_empty() || !Path::new(&tool.executable).is_file() {
                return Err(svc(format!(
                    "Executable not found for tool '{}': '{}'. Click 'Fix path' under External tools to locate it.",
                    tool.name, tool.executable
                )));
            }
            if tool.launch_mode == "clipboard" {
                return dbtools::launch(&tool.executable, &[], false).map_err(svc);
            }
            // A tool may carry different arguments per engine (driver ids, URL forms).
            let templates = tool.args.for_engine(engine);
            let args = if tool.id == "heidisql"
                && (templates.is_empty()
                    || templates
                        .iter()
                        .any(|a| a.contains("-D=") || a.contains("--nettype") || a.contains("-h=")))
            {
                dbtools::heidisql_args_for_executable(&info, &tool.executable)
                    .unwrap_or_else(|| dbtools::expand_args(&templates, &info))
            } else {
                dbtools::expand_args(&templates, &info)
            };
            let verbatim = tool.id == "heidisql"
                || args.iter().any(|a| a.contains('"'))
                || tool.executable.to_lowercase().contains("heidisql");
            return dbtools::launch(&tool.executable, &args, verbatim).map_err(svc);
        }

        // 2) Built-in tool handling if explicitly chosen by ID:
        if let Some(id) = tool_id {
            if id == "heidisql" {
                let exe = find(id).ok_or_else(|| {
                    svc("HeidiSQL was not found. Install it or locate it from Services.")
                })?;
                let args = dbtools::heidisql_args_for_executable(&info, &exe).ok_or_else(|| svc("HeidiSQL can't open that database or its PostgreSQL libpq library was not found"))?;
                return dbtools::launch(&exe, &args, true).map_err(svc);
            }
            if id == "pgadmin" {
                let exe = find(id).ok_or_else(|| {
                    svc("pgAdmin 4 was not found. Install it or locate it from Services.")
                })?;
                return dbtools::launch(&exe, &[], false).map_err(svc);
            }
            if id == "nosqlbooster" {
                if engine != "mongodb" {
                    return Err(svc("NoSQLBooster only supports MongoDB"));
                }
                let exe = find(id).ok_or_else(|| {
                    svc("NoSQLBooster was not found. Install it or locate it from Services.")
                })?;
                return dbtools::launch(&exe, &[], false).map_err(svc);
            }
            if id == "tinyrdm" {
                if engine != "redis" {
                    return Err(svc("Tiny RDM only supports Redis"));
                }
                let exe = find(id).ok_or_else(|| {
                    svc("Tiny RDM was not found. Install it or register it under External tools.")
                })?;
                return dbtools::launch(&exe, &[], false).map_err(svc);
            }
            if id == "letos" {
                if engine != "sqlite" {
                    return Err(svc("Letos only supports SQLite"));
                }
                let exe = find(id).ok_or_else(|| {
                    svc("Letos was not found. Install it or register it under External tools.")
                })?;
                let args = dbtools::dbbrowser_args(&info)
                    .ok_or_else(|| svc("Letos needs a database file path"))?;
                return dbtools::launch(&exe, &args, false).map_err(svc);
            }
            if id == "dbbrowser" {
                if engine != "sqlite" {
                    return Err(svc("DB Browser for SQLite only supports SQLite"));
                }
                let exe = find(id).ok_or_else(|| {
                    svc("DB Browser for SQLite was not found. Install it or locate it from Services.")
                })?;
                let args = dbtools::dbbrowser_args(&info)
                    .ok_or_else(|| svc("DB Browser for SQLite needs a database file path"))?;
                return dbtools::launch(&exe, &args, false).map_err(svc);
            }
        }
        match engine {
            "mariadb" | "mysql" => {
                let exe = find("heidisql").ok_or_else(|| svc("HeidiSQL was not found. Install it, locate it, or register another tool for this engine."))?;
                let args = dbtools::heidisql_args_for_executable(&info, &exe)
                    .ok_or_else(|| svc("HeidiSQL can't open that database"))?;
                dbtools::launch(&exe, &args, true).map_err(svc)
            }
            "sqlite" => {
                if let Some(exe) = find("letos") {
                    if let Some(args) = dbtools::dbbrowser_args(&info) {
                        return dbtools::launch(&exe, &args, false).map_err(svc);
                    }
                }
                if let Some(exe) = find("dbbrowser") {
                    if let Some(args) = dbtools::dbbrowser_args(&info) {
                        return dbtools::launch(&exe, &args, false).map_err(svc);
                    }
                }
                if let Some(exe) = find("heidisql") {
                    if let Some(args) = dbtools::heidisql_args_for_executable(&info, &exe) {
                        return dbtools::launch(&exe, &args, true).map_err(svc);
                    }
                }
                Err(svc("Neither Letos, DB Browser for SQLite, nor HeidiSQL was found. Install one or register another tool under External tools."))
            }
            "postgres" => {
                if let Some(exe) = find("heidisql") {
                    if let Some(args) = dbtools::heidisql_args_for_executable(&info, &exe) {
                        return dbtools::launch(&exe, &args, true).map_err(svc);
                    }
                }
                let exe = find("pgadmin").ok_or_else(|| svc("Neither HeidiSQL nor pgAdmin was found. Install one, locate it, or register another tool for this engine."))?;
                dbtools::launch(&exe, &[], false).map_err(svc)
            }
            "mongodb" => {
                let exe = find("nosqlbooster").ok_or_else(|| {
                    svc("NoSQLBooster was not found. Install it or locate it from Services.")
                })?;
                dbtools::launch(&exe, &[], false).map_err(svc)
            }
            "redis" => {
                let exe = find("tinyrdm").ok_or_else(|| {
                    svc("Tiny RDM was not found. Install it or register another tool for this engine.")
                })?;
                dbtools::launch(&exe, &[], false).map_err(svc)
            }
            other => Err(svc(format!(
                "No tool is registered for {other}. Add one under External tools."
            ))),
        }
    }

    /// The `sqlite3` binary: a pinned custom install, the managed one, or PATH.
    pub fn sqlite3_path(&self) -> Result<PathBuf, CoreError> {
        if let Some(c) = self.custom_installs.lock().unwrap().resolve("sqlite", None) {
            return Ok(PathBuf::from(&c.path));
        }
        if let Some(v) = self
            .runtimes
            .installed_versions("sqlite")
            .into_iter()
            .next()
        {
            if let Some(p) = self.runtimes.binary_path("sqlite", &v) {
                return Ok(p);
            }
        }
        crate::web::manager::find_executable(None, "sqlite3")
            .ok_or_else(|| svc("SQLite is not installed. Install it from the Runtimes page."))
    }

    // --------------------------------------------------------------- OS integration

    pub fn open_path(&self, path: &str) -> Result<(), CoreError> {
        let p = Path::new(path);
        if !p.exists() {
            return Err(svc(format!("{path} does not exist")));
        }
        let mut cmd = std::process::Command::new("explorer.exe");
        cmd.arg(p);
        cmd.spawn().map(|_| ()).map_err(|e| svc(e.to_string()))
    }

    pub fn open_url(&self, url: &str) -> Result<(), CoreError> {
        if !(url.starts_with("http://") || url.starts_with("https://")) {
            return Err(svc("only http:// and https:// links can be opened"));
        }
        let mut cmd = std::process::Command::new("rundll32.exe");
        cmd.args(["url.dll,FileProtocolHandler", url]);
        crate::exec::hide_window(&mut cmd);
        cmd.spawn().map(|_| ()).map_err(|e| svc(e.to_string()))
    }

    /// Opens with the first visible configured editor for command-line compatibility.
    pub fn open_in_editor(&self, path: &str) -> Result<(), CoreError> {
        let settings = self.settings.lock().unwrap();
        let editor = crate::editors::list_all(&settings)
            .into_iter()
            .find(|e| !e.hidden && e.path.is_some())
            .ok_or_else(|| {
                CoreError::failed_fix(
                    "No editor is configured.",
                    "Open with editor needs at least one editor in the editor list.",
                    "Add an editor in Settings > General, then try again.",
                )
            })?;
        let exe = PathBuf::from(editor.path.unwrap());
        drop(settings);
        self.launch_editor(&exe, path)
    }

    /// Starts `exe` on `path`, detached. Editor shims (`code.cmd`) go through `cmd.exe`.
    pub(crate) fn launch_editor(&self, exe: &Path, path: &str) -> Result<(), CoreError> {
        self.launch_editor_args(exe, crate::editors::open_args(exe, path))
    }

    /// Opens `path` at `line` in the first visible editor (§175). `path` must be a file
    /// inside a registered project, so this cannot be used to open arbitrary files.
    pub fn open_in_editor_at(&self, path: &str, line: u32) -> Result<(), CoreError> {
        let file = std::fs::canonicalize(path).map_err(|_| {
            CoreError::failed_fix(
                "OLS cannot open that file.",
                format!("{path} does not exist."),
                "Check the file still exists, then try again.",
            )
        })?;
        let roots: Vec<PathBuf> = self
            .projects
            .lock()
            .unwrap()
            .list()
            .into_iter()
            .filter_map(|p| std::fs::canonicalize(&p.path).ok())
            .collect();
        if !file.is_file() || !roots.iter().any(|r| file.starts_with(r)) {
            return Err(CoreError::failed_fix(
                "OLS only opens files that belong to your projects.",
                format!("{path} is not inside a registered project."),
                "Add the folder as a project first, or open the file in your editor yourself.",
            ));
        }
        let settings = self.settings.lock().unwrap();
        let exe = crate::editors::list_all(&settings)
            .into_iter()
            .find(|e| !e.hidden && e.path.is_some())
            .and_then(|e| e.path)
            .ok_or_else(|| {
                CoreError::failed_fix(
                    "No editor is configured.",
                    "Open with editor needs at least one editor in the editor list.",
                    "Add an editor in Settings > General, then try again.",
                )
            })?;
        drop(settings);
        let exe = PathBuf::from(exe);
        // `canonicalize` adds the `\\?\` prefix on Windows; editors do not understand it.
        let shown = file.display().to_string();
        let shown = shown.strip_prefix(r"\\?\").unwrap_or(&shown).to_string();
        self.launch_editor_args(
            &exe,
            crate::editors::open_args_at(&exe, &shown, line.max(1)),
        )
    }

    fn launch_editor_args(&self, exe: &Path, args: Vec<String>) -> Result<(), CoreError> {
        let resolved = if crate::editors::is_shim(exe) {
            resolve_shim_to_exe(exe).ok_or_else(|| {
                CoreError::failed_fix(
                    "Editor wrapper scripts (.cmd/.bat) are not launched via cmd.exe",
                    format!("'{}' is a command shim without a known companion executable.", exe.display()),
                    "Pick the editor's real .exe binary in Settings -> Editors instead of a .cmd or .bat wrapper.",
                )
            })?
        } else {
            exe.to_path_buf()
        };
        let mut cmd = std::process::Command::new(&resolved);
        cmd.args(args);
        crate::exec::hide_window(&mut cmd);
        cmd.spawn()
            .map(|_| ())
            .map_err(|e| svc(format!("could not start {}: {e}", resolved.display())))
    }

    // ---------------------------------------------------------- startup (§121)
}

/// Maps well-known VS Code-family `.cmd` shims (`<dir>\bin\code.cmd`) to their direct GUI `.exe`
/// (`<dir>\Code.exe`) so editors launch cleanly without invoking `cmd.exe /C`.
fn resolve_shim_to_exe(shim: &Path) -> Option<PathBuf> {
    let stem = shim.file_stem()?.to_str()?.to_ascii_lowercase();
    let candidate_name = match stem.as_str() {
        "code" => "Code.exe",
        "code-insiders" => "Code - Insiders.exe",
        "cursor" => "Cursor.exe",
        "windsurf" => "Windsurf.exe",
        "codium" => "VSCodium.exe",
        "zed" => "Zed.exe",
        _ => return None,
    };
    let bin_dir = shim.parent()?;
    let direct = bin_dir.join(candidate_name);
    if direct.is_file() {
        return Some(direct);
    }
    let parent_exe = bin_dir.parent()?.join(candidate_name);
    parent_exe.is_file().then_some(parent_exe)
}
