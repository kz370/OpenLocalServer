//! Standalone executable for the OLS Windows PATH Version Manager (`ols-version-manager.exe`).
//!
//! Launches the Version Manager UI window from the sibling `OLS.exe` (or `openlocalserver.exe`
//! in dev builds) so the manager ships as its own program with its own circular icon.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::path::PathBuf;
use std::process::{Command, ExitCode};

fn find_host_exe() -> Option<PathBuf> {
    let self_exe = std::env::current_exe().ok()?;
    let dir = self_exe.parent()?;
    for name in ["OLS.exe", "openlocalserver.exe", "Open Local Server.exe"] {
        let candidate = dir.join(name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

fn main() -> ExitCode {
    let Some(host) = find_host_exe() else {
        eprintln!(
            "Could not find OLS.exe next to ols-version-manager.exe. \
             Keep both files in the same OLS installation folder."
        );
        return ExitCode::FAILURE;
    };

    let mut cmd = Command::new(&host);
    cmd.arg("--version-manager");
    // Pass through any extra args if invoked directly.
    for arg in std::env::args_os().skip(1) {
        cmd.arg(arg);
    }

    match cmd.spawn() {
        Ok(_) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("Failed to launch {}: {e}", host.display());
            ExitCode::FAILURE
        }
    }
}
