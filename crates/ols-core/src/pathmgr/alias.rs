//! User-defined command name aliases (e.g. `php83` -> pinned to PHP 8.3.x).
//!
//! Each alias produces a `<name>.cmd` (Windows cmd/PowerShell) and `<name>` (sh/Git Bash)
//! shim inside `<data>/pathmgr/aliases/`, which is placed on the user PATH.

use std::path::{Path, PathBuf};

use crate::error::Diagnostic;

const RESERVED_WIN_NAMES: &[&str] = &[
    "con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8",
    "com9", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9",
];

const OWNED_NAMES: &[&str] = &[
    "php",
    "python",
    "python3",
    "py",
    "pip",
    "pip3",
    "node",
    "npm",
    "npx",
    "corepack",
    "composer",
    "cmd",
    "powershell",
    "pwsh",
    "olsc",
    "ols",
];

/// Validate a user-supplied alias command name.
///
/// Rules:
/// - Matches `^[A-Za-z][A-Za-z0-9_-]{0,31}$`
/// - Not a Windows reserved device name (`con`, `prn`, `aux`, `nul`, `com1-9`, `lpt1-9`)
/// - Not an OLS/Windows owned name (`php`, `node`, `python`, `composer`, etc.)
pub fn validate_name(name: &str) -> Result<String, Diagnostic> {
    let trimmed = name.trim();
    let mut chars = trimmed.chars();
    let valid_first = chars.next().is_some_and(|c| c.is_ascii_alphabetic());
    let valid_rest = chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    if trimmed.is_empty() || trimmed.len() > 32 || !valid_first || !valid_rest {
        return Err(Diagnostic {
            problem: format!("Invalid command name \"{trimmed}\"."),
            cause: "Command names must start with a letter, use only letters, numbers, '-' or '_', and be at most 32 characters.".into(),
            fix: Some("Use a simple name like php83, node18, or py311.".into()),
        });
    }
    let lower = trimmed.to_ascii_lowercase();
    if RESERVED_WIN_NAMES.contains(&lower.as_str()) {
        return Err(Diagnostic {
            problem: format!("Command name \"{trimmed}\" is reserved by Windows."),
            cause: "Windows reserves device names such as CON, PRN, AUX, NUL, COM1-9, and LPT1-9."
                .into(),
            fix: Some("Choose a different command name such as php83 or node22.".into()),
        });
    }
    if OWNED_NAMES.contains(&lower.as_str()) {
        return Err(Diagnostic {
            problem: format!("Command name \"{trimmed}\" is already owned by OLS or Windows."),
            cause:
                "Using a standard runtime or shell name would conflict with the default command."
                    .into(),
            fix: Some("Add the version number, for example php83, node22, or py312.".into()),
        });
    }
    Ok(trimmed.to_string())
}

/// Suggest a default alias name for a tool and version, e.g. `php83`, `node22`, `py312`.
pub fn suggest_name(tool: &str, version: &str) -> String {
    let digits: Vec<&str> = version
        .split('.')
        .map(|p| p.trim_start_matches('v'))
        .filter(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()))
        .collect();
    match tool {
        "php" => {
            let maj = digits.first().copied().unwrap_or("");
            let min = digits.get(1).copied().unwrap_or("");
            format!("php{maj}{min}")
        }
        "node" => {
            let maj = digits.first().copied().unwrap_or("");
            format!("node{maj}")
        }
        "python" => {
            let maj = digits.first().copied().unwrap_or("");
            let min = digits.get(1).copied().unwrap_or("");
            format!("py{maj}{min}")
        }
        _ => format!("{tool}{}", digits.join("")),
    }
}

/// Check whether `name` already resolves to an executable/script on `path_entries`,
/// ignoring `ignore_dirs`. Returns a warning message when found.
pub fn check_path_collision(
    name: &str,
    path_entries: &[&str],
    ignore_dirs: &[PathBuf],
) -> Option<String> {
    let ignore_keys: Vec<String> = ignore_dirs
        .iter()
        .map(|p| super::pathstr::normalize(&p.to_string_lossy()))
        .collect();
    for raw in path_entries {
        let dir_str = raw.trim();
        if dir_str.is_empty() {
            continue;
        }
        let key = super::pathstr::normalize(dir_str);
        if ignore_keys.iter().any(|k| k == &key) {
            continue;
        }
        let dir = Path::new(dir_str);
        for ext in ["exe", "cmd", "bat", "com"] {
            let candidate = dir.join(format!("{name}.{ext}"));
            if candidate.exists() {
                return Some(format!(
                    "`{name}` already exists at {}; OLS's alias will take priority because OLS is first on PATH.",
                    candidate.display()
                ));
            }
        }
    }
    None
}

/// Return the `(cmd_path, sh_path)` for an alias name inside `aliases_dir`.
pub fn shim_paths(aliases_dir: &Path, name: &str) -> (PathBuf, PathBuf) {
    (
        aliases_dir.join(format!("{name}.cmd")),
        aliases_dir.join(name),
    )
}

fn strip_verbatim(path: &Path) -> String {
    let s = path.to_string_lossy().to_string();
    if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else if let Some(rest) = s.strip_prefix(r"\\?\") {
        rest.to_string()
    } else {
        s
    }
}

fn windows_to_posix(win_path: &str) -> String {
    let normalized = win_path.replace('\\', "/");
    let bytes = normalized.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        let drive = (bytes[0] as char).to_ascii_lowercase();
        let rest = &normalized[2..];
        format!("/{drive}{rest}")
    } else {
        normalized
    }
}

fn sanitize_shim_dir(bin_dir: &Path) -> Result<String, Diagnostic> {
    let s = strip_verbatim(bin_dir);
    if s.contains('"') || s.contains('\n') || s.contains('\r') {
        return Err(Diagnostic {
            problem: "Runtime folder path contains unsupported characters for a shim.".into(),
            cause: s,
            fix: Some(
                "Move your OLS data directory to a path without quotes or line breaks.".into(),
            ),
        });
    }
    Ok(s)
}

/// Render the Windows `.cmd` shim contents (CRLF line endings).
pub fn render_cmd_shim(bin_dir: &Path, exe_name: &str) -> Result<String, Diagnostic> {
    let raw_dir = sanitize_shim_dir(bin_dir)?;
    let escaped = raw_dir.replace('%', "%%");
    // Clear PHPRC for PHP aliases so a parent shell's PHPRC (pointing at another PHP
    // version's php.ini) cannot force the wrong version's extensions to load.
    let clear_phprc = if exe_name.eq_ignore_ascii_case("php.exe") {
        "set \"PHPRC=\"\r\n"
    } else {
        ""
    };
    let content = format!(
        "@echo off\r\nsetlocal\r\n{clear_phprc}set \"PATH={escaped};{escaped}\\Scripts;%PATH%\"\r\n\"{escaped}\\{exe_name}\" %*\r\nexit /b %ERRORLEVEL%\r\n"
    );
    Ok(content)
}

/// Render the POSIX shell shim contents for Git Bash (LF line endings).
pub fn render_sh_shim(bin_dir: &Path, exe_name: &str) -> Result<String, Diagnostic> {
    let raw_dir = sanitize_shim_dir(bin_dir)?;
    let posix = windows_to_posix(&raw_dir);
    let escaped = posix.replace('$', "\\$");
    let unset_phprc = if exe_name.eq_ignore_ascii_case("php.exe") {
        "unset PHPRC\n"
    } else {
        ""
    };
    Ok(format!(
        "#!/bin/sh\n{unset_phprc}exec \"{escaped}/{exe_name}\" \"$@\"\n"
    ))
}

fn write_atomic(path: &Path, contents: &str) -> Result<(), Diagnostic> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

    let parent = path.parent().ok_or_else(|| Diagnostic {
        problem: "Could not determine parent folder for alias shim.".into(),
        cause: path.display().to_string(),
        fix: None,
    })?;
    std::fs::create_dir_all(parent).map_err(|e| Diagnostic {
        problem: "Could not create the aliases folder.".into(),
        cause: format!("{}: {e}", parent.display()),
        fix: Some("Check write permissions in the OLS data directory.".into()),
    })?;
    let file_name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "shim".into());
    let seq = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let tmp = parent.join(format!(".{file_name}.tmp.{}.{seq}", std::process::id()));
    std::fs::write(&tmp, contents).map_err(|e| Diagnostic {
        problem: "Could not write temporary alias shim file.".into(),
        cause: format!("{}: {e}", tmp.display()),
        fix: Some("Check disk space and write permissions.".into()),
    })?;
    if let Err(e) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(path);
        std::fs::rename(&tmp, path).map_err(|_| {
            let _ = std::fs::remove_file(&tmp);
            Diagnostic {
                problem: "Could not install alias shim file.".into(),
                cause: format!("{}: {e}", path.display()),
                fix: Some("Close any terminal locking the shim and try again.".into()),
            }
        })?;
    }
    Ok(())
}

/// Ensure `target` is directly inside `aliases_dir` (canonicalized parent check).
fn check_inside_aliases_dir(aliases_dir: &Path, target: &Path) -> Result<(), Diagnostic> {
    std::fs::create_dir_all(aliases_dir).map_err(|e| Diagnostic {
        problem: "Could not create the aliases folder.".into(),
        cause: format!("{}: {e}", aliases_dir.display()),
        fix: Some("Check write permissions in the OLS data directory.".into()),
    })?;
    let canon_dir = std::fs::canonicalize(aliases_dir).map_err(|e| Diagnostic {
        problem: "Could not resolve the aliases folder.".into(),
        cause: format!("{}: {e}", aliases_dir.display()),
        fix: None,
    })?;
    if target.parent() != Some(aliases_dir) {
        let target_parent = target.parent().and_then(|p| std::fs::canonicalize(p).ok());
        if target_parent.as_deref() != Some(canon_dir.as_path()) {
            return Err(Diagnostic {
                problem: "Refused to touch a file outside the aliases folder.".into(),
                cause: target.display().to_string(),
                fix: None,
            });
        }
    }
    Ok(())
}

/// Atomically write both `<name>.cmd` and `<name>` shims for an alias.
pub fn write_shims(
    aliases_dir: &Path,
    name: &str,
    bin_dir: &Path,
    exe_name: &str,
) -> Result<(), Diagnostic> {
    let valid = validate_name(name)?;
    let (cmd_path, sh_path) = shim_paths(aliases_dir, &valid);
    check_inside_aliases_dir(aliases_dir, &cmd_path)?;
    check_inside_aliases_dir(aliases_dir, &sh_path)?;

    let cmd_content = render_cmd_shim(bin_dir, exe_name)?;
    let sh_content = render_sh_shim(bin_dir, exe_name)?;
    write_atomic(&cmd_path, &cmd_content)?;
    write_atomic(&sh_path, &sh_content)?;
    Ok(())
}

/// Remove only `<name>.cmd` and `<name>` inside `aliases_dir`.
pub fn remove_shims(aliases_dir: &Path, name: &str) -> Result<(), Diagnostic> {
    let (cmd_path, sh_path) = shim_paths(aliases_dir, name);
    for p in [cmd_path, sh_path] {
        if p.exists() {
            check_inside_aliases_dir(aliases_dir, &p)?;
            std::fs::remove_file(&p).map_err(|e| Diagnostic {
                problem: format!("Could not remove alias shim for \"{name}\"."),
                cause: format!("{}: {e}", p.display()),
                fix: Some("Close any terminal using that command and try again.".into()),
            })?;
        }
    }
    Ok(())
}

/// Companion alias names for Node.js (e.g. `node18` -> `["npm18", "npx18"]`).
/// Returns `(companion_name, target_cmd_name, target_sh_name)` tuples that pass `validate_name`.
pub fn node_companion_names(name: &str) -> Vec<(String, &'static str, &'static str)> {
    let lower = name.to_ascii_lowercase();
    let suffix = if lower.starts_with("node") && name.len() > 4 {
        &name[4..]
    } else {
        ""
    };
    let mut out = Vec::new();
    for (prefix, cmd_exe, sh_exe) in [("npm", "npm.cmd", "npm"), ("npx", "npx.cmd", "npx")] {
        let candidate = if !suffix.is_empty() {
            format!("{prefix}{suffix}")
        } else {
            format!("{prefix}-{name}")
        };
        if validate_name(&candidate).is_ok() {
            out.push((candidate, cmd_exe, sh_exe));
        }
    }
    out
}

/// Write companion `npm`/`npx` shims for a Node.js alias when present in `bin_dir`.
pub fn write_node_companion_shims(
    aliases_dir: &Path,
    name: &str,
    bin_dir: &Path,
) -> Result<(), Diagnostic> {
    for (comp_name, cmd_exe, sh_exe) in node_companion_names(name) {
        if !bin_dir.join(cmd_exe).is_file() {
            continue;
        }
        let (cmd_path, sh_path) = shim_paths(aliases_dir, &comp_name);
        check_inside_aliases_dir(aliases_dir, &cmd_path)?;
        check_inside_aliases_dir(aliases_dir, &sh_path)?;

        let raw_dir = sanitize_shim_dir(bin_dir)?;
        let escaped = raw_dir.replace('%', "%%");
        let cmd_content = format!(
            "@echo off\r\nsetlocal\r\nset \"PATH={escaped};%PATH%\"\r\ncall \"{escaped}\\{cmd_exe}\" %*\r\nexit /b %ERRORLEVEL%\r\n"
        );
        let posix = windows_to_posix(&raw_dir).replace('$', "\\$");
        let sh_content =
            format!("#!/bin/sh\nPATH=\"{posix}:$PATH\" exec \"{posix}/{sh_exe}\" \"$@\"\n");
        write_atomic(&cmd_path, &cmd_content)?;
        write_atomic(&sh_path, &sh_content)?;
    }
    Ok(())
}

/// Remove companion `npm`/`npx` shims for a Node.js alias.
pub fn remove_node_companion_shims(aliases_dir: &Path, name: &str) -> Result<(), Diagnostic> {
    for (comp_name, _, _) in node_companion_names(name) {
        let _ = remove_shims(aliases_dir, &comp_name);
    }
    Ok(())
}
