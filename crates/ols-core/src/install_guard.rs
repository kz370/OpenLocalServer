//! Install folder lock (§180): an opt-in switch that stops the folder OLS is installed in from
//! being deleted, renamed or moved by accident (the Delete key, a recursive delete in a
//! terminal, a drag in Explorer).
//!
//! It adds one Windows "deny delete" rule for Everyone on the install folder itself, the
//! same as `icacls "<folder>" /deny "*S-1-1-0:(D)"`, and removes it with
//! `icacls "<folder>" /remove:d "*S-1-1-0"`. The rule is not inherited, so OLS keeps full
//! access to everything below the folder (`data\`, `sites\`, logs, databases). It needs no
//! administrator rights because the person who installed OLS owns the folder.
//!
//! What it does **not** do, and the UI says so: a tool that deletes the files one by one
//! (not the folder) still works, an administrator can always remove the rule, and it is not
//! a backup.
//!
//! The lock also blocks an installer from replacing `OLS.exe`, so `install_update` lifts it
//! first. The wish to be locked is stored, and the next start puts the rule back.
//!
//! Only the portable layout is supported: the data folder must be inside the install
//! folder, so locking the install folder really protects the data. An install under
//! `Program Files` keeps its data in the user profile, needs administrator rights to delete
//! already, and is reported as unsupported with the reason.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::app::Inner;
use crate::error::CoreError;
use crate::exec::run_capture;

/// Settings key holding whether the user wants the folder locked (`true`/`false`).
const KEY: &str = "install_guard";
/// `*S-1-1-0` is the "Everyone" SID. A SID, not a name, so it works on every Windows language.
const EVERYONE: &str = "*S-1-1-0";
const TIMEOUT: Duration = Duration::from_secs(20);

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct InstallGuardStatus {
    /// Whether this install can be locked at all. When false, `reason` says why.
    pub supported: bool,
    /// Whether the folder is locked right now (read from Windows, not from a saved flag).
    pub locked: bool,
    /// Whether the user asked for it. When this is true and `locked` is false, the next start
    /// puts the lock back (for example after an update).
    pub wanted: bool,
    /// The folder that is (or would be) locked.
    pub folder: Option<String>,
    pub reason: Option<String>,
}

/// Whether `icacls` output lists a deny-delete rule. `(DENY)` and `(D)` are permission
/// codes, not translated, unlike the account names around them.
pub(crate) fn deny_delete_present(icacls_output: &str) -> bool {
    icacls_output.contains("(DENY)(D)")
}

/// The folder to lock, or why this install cannot be locked.
///
/// `root` is OLS's data folder and `exe` the running program. The install folder is the
/// program's folder; it is only accepted when the data folder sits inside it.
pub(crate) fn locate(root: &Path, exe: &Path) -> Result<PathBuf, String> {
    let dir = exe
        .parent()
        .ok_or_else(|| "OLS could not work out which folder it is installed in.".to_string())?;
    let dir = std::fs::canonicalize(dir)
        .map_err(|e| format!("The install folder could not be read: {e}."))?;
    // A drive root (`D:\OLS.exe`) must never be locked: it would lock the whole drive.
    if dir.parent().is_none() {
        return Err(
            "OLS is installed directly in a drive's root folder, which is too broad to lock."
                .into(),
        );
    }
    let root = std::fs::canonicalize(root)
        .map_err(|e| format!("The data folder could not be read: {e}."))?;
    if !root.starts_with(&dir) {
        return Err(
            "This install keeps its data outside the install folder (for example under Program Files), so locking the install folder would not protect it. That location already needs administrator rights to delete."
                .into(),
        );
    }
    Ok(dir)
}

fn icacls(args: &[String]) -> Result<String, CoreError> {
    let out = run_capture(Path::new("icacls"), args, None, &[], TIMEOUT);
    if out.success() {
        Ok(out.combined())
    } else if out.timed_out {
        Err(CoreError::failed_fix(
            "The install folder lock could not be changed.",
            "Windows did not answer within 20 seconds.",
            "Close programs that are scanning the folder (antivirus, indexing) and try again.",
        ))
    } else {
        Err(CoreError::failed_fix(
            "The install folder lock could not be changed.",
            format!("icacls failed: {}", out.combined()),
            "Check that your Windows account owns the install folder (right-click it, Properties, Security), then try again.",
        ))
    }
}

pub(crate) fn is_locked(dir: &Path) -> bool {
    icacls(&[dir.display().to_string()])
        .map(|o| deny_delete_present(&o))
        .unwrap_or(false)
}

pub(crate) fn lock(dir: &Path) -> Result<(), CoreError> {
    icacls(&[
        dir.display().to_string(),
        "/deny".into(),
        format!("{EVERYONE}:(D)"),
    ])?;
    verify(dir, true)
}

pub(crate) fn unlock(dir: &Path) -> Result<(), CoreError> {
    icacls(&[
        dir.display().to_string(),
        "/remove:d".into(),
        EVERYONE.into(),
    ])?;
    verify(dir, false)
}

/// Reads the folder back, so a rule Windows quietly did not apply is an error, not a lie.
fn verify(dir: &Path, expected: bool) -> Result<(), CoreError> {
    if is_locked(dir) == expected {
        return Ok(());
    }
    Err(CoreError::failed_fix(
        if expected {
            "The install folder is still not locked."
        } else {
            "The install folder is still locked."
        },
        "Windows accepted the command but the folder's permissions did not change.",
        "Run OLS as the account that installed it, or change the rule yourself: right-click the folder, Properties, Security, Advanced.",
    ))
}

impl Inner {
    fn install_guard_wanted(&self) -> bool {
        self.settings
            .lock()
            .unwrap()
            .get(KEY)
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
    }

    /// Where the lock would go, or why not. Dev builds and test homes are never locked: their
    /// "install folder" is a build output folder.
    fn install_guard_folder(&self) -> Result<PathBuf, String> {
        if !cfg!(windows) {
            return Err("The install folder lock uses Windows permissions.".into());
        }
        if cfg!(debug_assertions) || std::env::var(crate::paths::HOME_ENV_VAR).is_ok() {
            return Err("A development build does not lock its folder.".into());
        }
        let exe = std::env::current_exe()
            .map_err(|e| format!("OLS could not find its own program: {e}."))?;
        locate(self.paths.root(), &exe)
    }

    pub fn install_guard_status(&self) -> InstallGuardStatus {
        let wanted = self.install_guard_wanted();
        match self.install_guard_folder() {
            Ok(dir) => InstallGuardStatus {
                supported: true,
                locked: is_locked(&dir),
                wanted,
                folder: Some(dir.display().to_string()),
                reason: None,
            },
            Err(reason) => InstallGuardStatus {
                supported: false,
                locked: false,
                wanted,
                folder: None,
                reason: Some(reason),
            },
        }
    }

    /// Turns the lock on or off. The wish is saved only after Windows confirms the change.
    pub fn set_install_guard(&self, enabled: bool) -> Result<InstallGuardStatus, CoreError> {
        match self.install_guard_folder() {
            Ok(dir) => {
                if enabled {
                    lock(&dir)?;
                } else {
                    unlock(&dir)?;
                }
            }
            // Turning it off when it cannot apply is harmless: forget the wish.
            Err(_) if !enabled => {}
            Err(reason) => {
                return Err(CoreError::failed_fix(
                    "The install folder cannot be locked.",
                    reason,
                    "Use the portable layout (the data folder beside OLS.exe), or protect the folder yourself with Windows permissions.",
                ));
            }
        }
        self.settings
            .lock()
            .unwrap()
            .set(KEY.to_string(), serde_json::Value::Bool(enabled))?;
        Ok(self.install_guard_status())
    }

    /// At start: puts the lock back if the user wants it and something (an update, a manual
    /// permission reset) took it off. A failure is logged, never fatal.
    pub(crate) fn restore_install_guard(&self) {
        if !self.install_guard_wanted() {
            return;
        }
        let Ok(dir) = self.install_guard_folder() else {
            return;
        };
        if is_locked(&dir) {
            return;
        }
        if let Err(error) = lock(&dir) {
            tracing::warn!(%error, folder = %dir.display(), "could not restore the install folder lock");
        }
    }

    /// Before an installer replaces OLS: the lock would make it fail half-way. The wish stays
    /// saved, so the next start locks the new install again.
    pub(crate) fn lift_install_guard_for_update(&self) -> Result<(), CoreError> {
        let Ok(dir) = self.install_guard_folder() else {
            return Ok(());
        };
        if !is_locked(&dir) {
            return Ok(());
        }
        unlock(&dir).map_err(|e| {
            CoreError::failed_fix(
                "The update was not started.",
                format!("The install folder is locked and the lock could not be lifted: {e}"),
                "Turn off Protect install folder in Settings, then install the update again.",
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_a_deny_delete_rule_in_icacls_output() {
        let out = "C:\\OLS Everyone:(DENY)(D)\n      NT AUTHORITY\\SYSTEM:(I)(OI)(CI)(F)\n";
        assert!(deny_delete_present(out));
        // Jeder is "Everyone" in German: only the account name changes.
        assert!(deny_delete_present("C:\\OLS Jeder:(DENY)(D)\n"));
    }

    #[test]
    fn ordinary_rules_are_not_a_lock() {
        let out =
            "C:\\OLS BUILTIN\\Administrators:(I)(OI)(CI)(F)\n      KHALED\\me:(I)(OI)(CI)(F)\n";
        assert!(!deny_delete_present(out));
        assert!(!deny_delete_present(""));
        // A deny of something else, such as write, does not stop deleting.
        assert!(!deny_delete_present("C:\\OLS Everyone:(DENY)(W)\n"));
    }

    #[test]
    fn data_inside_the_install_folder_is_supported() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("app").join("data");
        std::fs::create_dir_all(&data).unwrap();
        let exe = dir.path().join("app").join("OLS.exe");
        let found = locate(&data, &exe).unwrap();
        assert_eq!(
            found,
            std::fs::canonicalize(dir.path().join("app")).unwrap()
        );
    }

    #[test]
    fn data_outside_the_install_folder_is_refused_with_a_reason() {
        let dir = tempfile::tempdir().unwrap();
        let install = dir.path().join("Program Files").join("OLS");
        let data = dir.path().join("AppData");
        std::fs::create_dir_all(&install).unwrap();
        std::fs::create_dir_all(&data).unwrap();
        let reason = locate(&data, &install.join("OLS.exe")).unwrap_err();
        assert!(reason.contains("outside the install folder"));
    }

    #[test]
    fn a_missing_install_folder_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let reason = locate(dir.path(), &dir.path().join("gone").join("OLS.exe")).unwrap_err();
        assert!(reason.contains("could not be read"));
    }

    /// Runs the real `icacls` against a throwaway folder: the rule must stop the folder being
    /// deleted or renamed, leave a grandchild free to change, and come off again.
    #[cfg(windows)]
    #[test]
    fn locking_blocks_delete_and_rename_and_unlocking_restores_them() {
        let base = tempfile::tempdir().unwrap();
        let dir = base.path().join("OLS");
        let deep = dir.join("data").join("logs");
        std::fs::create_dir_all(&deep).unwrap();
        std::fs::write(deep.join("a.log"), "x").unwrap();

        assert!(!is_locked(&dir));
        lock(&dir).unwrap();
        assert!(is_locked(&dir));

        let renamed = base.path().join("OLS2");
        assert!(
            std::fs::rename(&dir, &renamed).is_err(),
            "rename must be blocked"
        );
        assert!(dir.is_dir());
        assert!(std::fs::remove_dir(&dir).is_err(), "delete must be blocked");
        // Below the folder nothing changes: OLS can still write and delete there.
        std::fs::write(deep.join("b.log"), "y").unwrap();
        std::fs::remove_file(deep.join("a.log")).unwrap();

        // Locking twice is harmless.
        lock(&dir).unwrap();
        unlock(&dir).unwrap();
        assert!(!is_locked(&dir));
        std::fs::rename(&dir, &renamed).unwrap();
    }

    /// A test home never locks anything, so a test run cannot lock the repo.
    #[test]
    fn a_test_home_reports_unsupported() {
        let home = crate::test_support::isolated_home();
        let settings = crate::settings::SettingsService::load(&home.paths).unwrap();
        let core = crate::Core::new(settings, home.paths.clone());
        let inner = core.inner();
        let status = inner.install_guard_status();
        assert!(!status.supported);
        assert!(!status.locked);
        assert!(status.reason.is_some());
        // Turning it off when it cannot apply is fine; turning it on is a clear error.
        assert!(inner.set_install_guard(false).is_ok());
        assert!(inner.set_install_guard(true).is_err());
        assert!(!inner.install_guard_status().wanted);
    }
}
