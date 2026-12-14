//! Enable `site-packages` and bootstrap `pip` for Windows embeddable Python installs.

use std::path::Path;
use std::process::Command;

use sha2::{Digest, Sha256};

use crate::error::Diagnostic;
use crate::runtime::RuntimeManager;

const GET_PIP_URL: &str = "https://bootstrap.pypa.io/get-pip.py";

/// Returns `true` when `pip` appears to be installed in `py_dir`.
pub fn has_pip(py_dir: &Path) -> bool {
    let scripts_pip = py_dir.join("Scripts").join("pip.exe");
    let site_pip = py_dir.join("Lib").join("site-packages").join("pip");
    scripts_pip.is_file() || site_pip.is_dir()
}

/// Uncomment `import site` in `python*._pth` so `pip` and `Lib\site-packages` are importable.
pub fn enable_site_packages(py_dir: &Path) -> Result<bool, Diagnostic> {
    let Ok(entries) = std::fs::read_dir(py_dir) else {
        return Ok(false);
    };
    let mut changed = false;
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
        if !name.ends_with("._pth") {
            continue;
        }
        let raw = std::fs::read_to_string(&path).map_err(|e| Diagnostic {
            problem: "Could not read Python path configuration file.".into(),
            cause: format!("{}: {e}", path.display()),
            fix: Some("Check write permissions on the Python runtime folder.".into()),
        })?;
        let mut updated = Vec::new();
        let mut modified = false;
        for line in raw.lines() {
            let trimmed = line.trim();
            if trimmed == "#import site" || trimmed == "# import site" {
                updated.push("import site");
                modified = true;
            } else {
                updated.push(line);
            }
        }
        if modified {
            let content = format!("{}\r\n", updated.join("\r\n"));
            std::fs::write(&path, content).map_err(|e| Diagnostic {
                problem: "Could not enable site-packages in Python.".into(),
                cause: format!("{}: {e}", path.display()),
                fix: Some("Check write permissions on the Python runtime folder.".into()),
            })?;
            changed = true;
        }
    }
    Ok(changed)
}

/// Download `get-pip.py` over HTTPS, run it against `py_dir\python.exe`, and remove the temp file.
pub fn install_pip(py_dir: &Path, rt: &RuntimeManager) -> Result<(), Diagnostic> {
    let py_exe = py_dir.join("python.exe");
    if !py_exe.is_file() {
        return Err(Diagnostic {
            problem: "Python executable was not found.".into(),
            cause: py_exe.display().to_string(),
            fix: Some("Reinstall this Python version and try again.".into()),
        });
    }

    enable_site_packages(py_dir)?;

    if has_pip(py_dir) {
        return Ok(());
    }

    let script = rt
        .fetch_with_timeout(GET_PIP_URL, 60)
        .map_err(|e| Diagnostic {
            problem: "Could not download get-pip.py.".into(),
            cause: format!("{GET_PIP_URL}: {e}"),
            fix: Some("Check your internet connection and try again.".into()),
        })?;
    let sha = format!("{:x}", Sha256::digest(&script));
    tracing::info!(sha256 = %sha, bytes = script.len(), "downloaded get-pip.py");

    let tmp_script = py_dir.join(format!(".ols-get-pip-{}.py", std::process::id()));
    std::fs::write(&tmp_script, &script).map_err(|e| Diagnostic {
        problem: "Could not save temporary get-pip.py script.".into(),
        cause: format!("{}: {e}", tmp_script.display()),
        fix: Some("Check disk space and write permissions.".into()),
    })?;

    let mut cmd = Command::new(&py_exe);
    cmd.arg(&tmp_script)
        .arg("--no-warn-script-location")
        .current_dir(py_dir);
    crate::exec::hide_window(&mut cmd);
    let output = cmd.output();

    let _ = std::fs::remove_file(&tmp_script);

    let output = output.map_err(|e| Diagnostic {
        problem: "Could not run Python to install pip.".into(),
        cause: e.to_string(),
        fix: Some("Check that antivirus software is not blocking python.exe.".into()),
    })?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stdout = String::from_utf8_lossy(&output.stdout);
        return Err(Diagnostic {
            problem: "pip installation failed.".into(),
            cause: if !stderr.trim().is_empty() {
                stderr.trim().to_string()
            } else {
                stdout.trim().to_string()
            },
            fix: Some("Check your internet connection and retry.".into()),
        });
    }

    Ok(())
}
