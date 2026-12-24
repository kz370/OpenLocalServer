//! Registry PATH storage abstraction, in-memory test store, and one-time backup helper.

use std::path::Path;
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};

use super::pathstr::{choose_reg_kind, RegKind};
use crate::error::Diagnostic;

pub const MAX_PATH_CHARS: usize = 32_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum EnvScope {
    User,
    System,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PathBackup {
    pub taken_at_utc: String,
    pub user_path: String,
    pub user_kind: RegKind,
    #[serde(default)]
    pub system_path: Option<String>,
    #[serde(default)]
    pub system_kind: Option<RegKind>,
}

/// Validates that a PATH value is safe to write to the Windows registry.
pub fn validate_path_value(value: &str) -> Result<(), Diagnostic> {
    if value.trim().is_empty() {
        return Err(Diagnostic {
            problem: "Refused to write an empty PATH value.".into(),
            cause: "The computed PATH string was empty.".into(),
            fix: Some(
                "No registry changes were made. Restore from pathmgr/backups if needed.".into(),
            ),
        });
    }
    if value.chars().count() > MAX_PATH_CHARS {
        return Err(Diagnostic {
            problem: "Refused to write a PATH value longer than Windows allows.".into(),
            cause: format!(
                "Length {} exceeds safe limit of {MAX_PATH_CHARS} characters.",
                value.chars().count()
            ),
            fix: Some("Remove unused entries from your Windows PATH and try again.".into()),
        });
    }
    Ok(())
}

/// Save a backup JSON file inside `backups_dir` ONLY if no backup file exists yet.
pub fn backup_once(
    backups_dir: &Path,
    store: &dyn EnvStore,
    include_system: bool,
) -> Result<bool, Diagnostic> {
    if backups_dir.is_dir() {
        if let Ok(entries) = std::fs::read_dir(backups_dir) {
            if entries
                .flatten()
                .any(|e| e.file_name().to_string_lossy().starts_with("path-"))
            {
                return Ok(false);
            }
        }
    }
    std::fs::create_dir_all(backups_dir).map_err(|e| Diagnostic {
        problem: "Could not create PATH backup directory.".into(),
        cause: format!("{}: {e}", backups_dir.display()),
        fix: Some("Check write permissions on the OLS data directory.".into()),
    })?;
    let (user_path, user_kind) = store.read(EnvScope::User)?;
    let (system_path, system_kind) = if include_system {
        match store.read(EnvScope::System) {
            Ok((p, k)) => (Some(p), Some(k)),
            Err(_) => (None, None),
        }
    } else {
        (None, None)
    };
    let ts = chrono::Utc::now().format("%Y%m%dT%H%M%SZ").to_string();
    let backup = PathBackup {
        taken_at_utc: ts.clone(),
        user_path,
        user_kind,
        system_path,
        system_kind,
    };
    let dest = backups_dir.join(format!("path-{ts}.json"));
    let json = serde_json::to_string_pretty(&backup).map_err(|e| Diagnostic {
        problem: "Could not serialize PATH backup.".into(),
        cause: e.to_string(),
        fix: None,
    })?;
    std::fs::write(&dest, json).map_err(|e| Diagnostic {
        problem: "Could not write PATH backup file.".into(),
        cause: format!("{}: {e}", dest.display()),
        fix: Some("Check disk space and permissions.".into()),
    })?;
    Ok(true)
}

pub trait EnvStore: Send + Sync {
    fn read(&self, scope: EnvScope) -> Result<(String, RegKind), Diagnostic>;
    fn write(&self, scope: EnvScope, value: &str, original_kind: RegKind)
        -> Result<(), Diagnostic>;
    fn read_var(
        &self,
        _scope: EnvScope,
        _name: &str,
    ) -> Result<Option<(String, RegKind)>, Diagnostic> {
        Ok(None)
    }
    fn delete_var(&self, _scope: EnvScope, _name: &str) -> Result<bool, Diagnostic> {
        Ok(false)
    }
    fn can_edit_system(&self) -> bool {
        is_elevated()
    }
    fn broadcast(&self);
}

/// Pure in-memory store for unit tests — never touches the real Windows registry.
#[derive(Debug, Clone)]
pub struct MemEnvStore {
    inner: Arc<Mutex<MemInner>>,
}

#[derive(Debug)]
struct MemInner {
    user: (String, RegKind),
    system: (String, RegKind),
    vars: std::collections::BTreeMap<(EnvScope, String), (String, RegKind)>,
    system_writable: bool,
    broadcasts: usize,
}

impl MemEnvStore {
    pub fn new(
        user_path: &str,
        user_kind: RegKind,
        system_path: &str,
        system_kind: RegKind,
    ) -> Self {
        Self {
            inner: Arc::new(Mutex::new(MemInner {
                user: (user_path.to_string(), user_kind),
                system: (system_path.to_string(), system_kind),
                vars: std::collections::BTreeMap::new(),
                system_writable: true,
                broadcasts: 0,
            })),
        }
    }

    pub fn with_system_writable(self, writable: bool) -> Self {
        self.inner.lock().unwrap().system_writable = writable;
        self
    }

    pub fn set_var(&self, scope: EnvScope, name: &str, value: &str, kind: RegKind) {
        self.inner.lock().unwrap().vars.insert(
            (scope, name.to_ascii_uppercase()),
            (value.to_string(), kind),
        );
    }

    pub fn broadcast_count(&self) -> usize {
        self.inner.lock().unwrap().broadcasts
    }
}

impl EnvStore for MemEnvStore {
    fn read(&self, scope: EnvScope) -> Result<(String, RegKind), Diagnostic> {
        let g = self.inner.lock().unwrap();
        Ok(match scope {
            EnvScope::User => g.user.clone(),
            EnvScope::System => g.system.clone(),
        })
    }

    fn write(
        &self,
        scope: EnvScope,
        value: &str,
        original_kind: RegKind,
    ) -> Result<(), Diagnostic> {
        validate_path_value(value)?;
        let kind = choose_reg_kind(original_kind, value);
        let mut g = self.inner.lock().unwrap();
        match scope {
            EnvScope::User => g.user = (value.to_string(), kind),
            EnvScope::System => {
                if !g.system_writable {
                    return Err(needs_elevation_error());
                }
                g.system = (value.to_string(), kind);
            }
        }
        Ok(())
    }

    fn read_var(
        &self,
        scope: EnvScope,
        name: &str,
    ) -> Result<Option<(String, RegKind)>, Diagnostic> {
        let g = self.inner.lock().unwrap();
        Ok(g.vars.get(&(scope, name.to_ascii_uppercase())).cloned())
    }

    fn delete_var(&self, scope: EnvScope, name: &str) -> Result<bool, Diagnostic> {
        let mut g = self.inner.lock().unwrap();
        if scope == EnvScope::System && !g.system_writable {
            return Err(needs_elevation_error());
        }
        Ok(g.vars.remove(&(scope, name.to_ascii_uppercase())).is_some())
    }

    fn can_edit_system(&self) -> bool {
        self.inner.lock().unwrap().system_writable
    }

    fn broadcast(&self) {
        self.inner.lock().unwrap().broadcasts += 1;
    }
}

pub fn needs_elevation_error() -> Diagnostic {
    Diagnostic {
        problem: "Administrator rights are required to change the system PATH.".into(),
        cause: "Writing to HKLM\\SYSTEM\\CurrentControlSet\\Control\\Session Manager\\Environment was denied.".into(),
        fix: Some("Accept the UAC prompt when clicking \"Take priority system-wide\", or continue using the per-user PATH.".into()),
    }
}

#[cfg(windows)]
pub use win::WinRegistryEnvStore;

#[cfg(windows)]
pub fn is_elevated() -> bool {
    win::is_elevated()
}

#[cfg(not(windows))]
pub fn is_elevated() -> bool {
    false
}

#[cfg(windows)]
mod win {
    use super::*;
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::{
        CloseHandle, ERROR_FILE_NOT_FOUND, ERROR_SUCCESS, HANDLE,
    };
    use windows_sys::Win32::Security::{
        GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY,
    };
    use windows_sys::Win32::System::Registry::{
        RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY,
        HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_SET_VALUE, REG_EXPAND_SZ, REG_SZ,
    };
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SendMessageTimeoutW, HWND_BROADCAST, SMTO_ABORTIFHUNG, WM_SETTINGCHANGE,
    };

    const USER_SUBKEY: &str = "Environment";
    const SYSTEM_SUBKEY: &str = r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment";
    const VALUE_NAME: &str = "Path";

    fn to_wide(s: &str) -> Vec<u16> {
        OsStr::new(s)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    fn key_info(scope: EnvScope) -> (HKEY, &'static str) {
        match scope {
            EnvScope::User => (HKEY_CURRENT_USER, USER_SUBKEY),
            EnvScope::System => (HKEY_LOCAL_MACHINE, SYSTEM_SUBKEY),
        }
    }

    pub fn is_elevated() -> bool {
        unsafe {
            let mut token: HANDLE = std::ptr::null_mut();
            if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
                return false;
            }
            let mut elevation = TOKEN_ELEVATION { TokenIsElevated: 0 };
            let mut ret_len = 0u32;
            let ok = GetTokenInformation(
                token,
                TokenElevation,
                (&mut elevation as *mut TOKEN_ELEVATION).cast(),
                std::mem::size_of::<TOKEN_ELEVATION>() as u32,
                &mut ret_len,
            );
            let _ = CloseHandle(token);
            ok != 0 && elevation.TokenIsElevated != 0
        }
    }

    pub struct WinRegistryEnvStore;

    impl EnvStore for WinRegistryEnvStore {
        fn read(&self, scope: EnvScope) -> Result<(String, RegKind), Diagnostic> {
            let (root, subkey) = key_info(scope);
            let subkey_w = to_wide(subkey);
            let val_w = to_wide(VALUE_NAME);
            unsafe {
                let mut hkey: HKEY = std::ptr::null_mut();
                let rc = RegOpenKeyExW(root, subkey_w.as_ptr(), 0, KEY_READ, &mut hkey);
                if rc != ERROR_SUCCESS {
                    return Err(Diagnostic {
                        problem: "Could not open Windows environment registry key.".into(),
                        cause: format!("{subkey}: Win32 error {rc}"),
                        fix: Some("Check registry permissions and try again.".into()),
                    });
                }
                let mut reg_type = 0u32;
                let mut len = 0u32;
                let rc = RegQueryValueExW(
                    hkey,
                    val_w.as_ptr(),
                    std::ptr::null(),
                    &mut reg_type,
                    std::ptr::null_mut(),
                    &mut len,
                );
                if rc == ERROR_FILE_NOT_FOUND {
                    let _ = RegCloseKey(hkey);
                    return Ok((String::new(), RegKind::ExpandSz));
                }
                if rc != ERROR_SUCCESS {
                    let _ = RegCloseKey(hkey);
                    return Err(Diagnostic {
                        problem: "Could not read Windows PATH from the registry.".into(),
                        cause: format!("{subkey}\\Path: Win32 error {rc}"),
                        fix: Some("Check registry permissions and try again.".into()),
                    });
                }
                let mut buf = vec![0u16; (len as usize / 2) + 1];
                let mut read_len = len;
                let rc = RegQueryValueExW(
                    hkey,
                    val_w.as_ptr(),
                    std::ptr::null(),
                    &mut reg_type,
                    buf.as_mut_ptr().cast(),
                    &mut read_len,
                );
                let _ = RegCloseKey(hkey);
                if rc != ERROR_SUCCESS {
                    return Err(Diagnostic {
                        problem: "Could not read Windows PATH bytes from the registry.".into(),
                        cause: format!("{subkey}\\Path: Win32 error {rc}"),
                        fix: Some("Check registry permissions and try again.".into()),
                    });
                }
                let u16_len = (read_len as usize) / 2;
                let slice = &buf[..u16_len.min(buf.len())];
                let trimmed = match slice.iter().position(|&c| c == 0) {
                    Some(pos) => &slice[..pos],
                    None => slice,
                };
                let value = String::from_utf16_lossy(trimmed);
                let kind = if reg_type == REG_EXPAND_SZ {
                    RegKind::ExpandSz
                } else {
                    RegKind::Sz
                };
                Ok((value, kind))
            }
        }

        fn write(
            &self,
            scope: EnvScope,
            value: &str,
            original_kind: RegKind,
        ) -> Result<(), Diagnostic> {
            validate_path_value(value)?;
            let kind = choose_reg_kind(original_kind, value);
            let reg_type = match kind {
                RegKind::ExpandSz => REG_EXPAND_SZ,
                RegKind::Sz => REG_SZ,
            };
            let (root, subkey) = key_info(scope);
            let subkey_w = to_wide(subkey);
            let val_w = to_wide(VALUE_NAME);
            let data_w = to_wide(value);
            unsafe {
                let mut hkey: HKEY = std::ptr::null_mut();
                let rc = RegOpenKeyExW(root, subkey_w.as_ptr(), 0, KEY_SET_VALUE, &mut hkey);
                if rc == 5 {
                    return Err(needs_elevation_error());
                }
                if rc != ERROR_SUCCESS {
                    return Err(Diagnostic {
                        problem: "Could not open Windows environment registry key for writing."
                            .into(),
                        cause: format!("{subkey}: Win32 error {rc}"),
                        fix: Some("Check permissions or run as administrator.".into()),
                    });
                }
                let byte_len = (data_w.len() * 2) as u32;
                let rc = RegSetValueExW(
                    hkey,
                    val_w.as_ptr(),
                    0,
                    reg_type,
                    data_w.as_ptr().cast(),
                    byte_len,
                );
                let _ = RegCloseKey(hkey);
                if rc == 5 {
                    return Err(needs_elevation_error());
                }
                if rc != ERROR_SUCCESS {
                    return Err(Diagnostic {
                        problem: "Could not save Windows PATH to the registry.".into(),
                        cause: format!("{subkey}\\Path: Win32 error {rc}"),
                        fix: Some("Check permissions or restore from pathmgr/backups.".into()),
                    });
                }
                Ok(())
            }
        }

        fn read_var(
            &self,
            scope: EnvScope,
            name: &str,
        ) -> Result<Option<(String, RegKind)>, Diagnostic> {
            if name.trim().is_empty() || name.contains('\0') {
                return Err(Diagnostic {
                    problem: "Invalid environment variable name.".into(),
                    cause: "Variable name cannot be empty or contain NUL characters.".into(),
                    fix: None,
                });
            }
            let (root, subkey) = key_info(scope);
            let subkey_w = to_wide(subkey);
            let val_w = to_wide(name);
            unsafe {
                let mut hkey: HKEY = std::ptr::null_mut();
                let rc = RegOpenKeyExW(root, subkey_w.as_ptr(), 0, KEY_READ, &mut hkey);
                if rc != ERROR_SUCCESS {
                    return Err(Diagnostic {
                        problem: "Could not open Windows environment registry key.".into(),
                        cause: format!("{subkey}: Win32 error {rc}"),
                        fix: Some("Check registry permissions and try again.".into()),
                    });
                }
                let mut reg_type = 0u32;
                let mut len = 0u32;
                let rc = RegQueryValueExW(
                    hkey,
                    val_w.as_ptr(),
                    std::ptr::null(),
                    &mut reg_type,
                    std::ptr::null_mut(),
                    &mut len,
                );
                if rc == ERROR_FILE_NOT_FOUND {
                    let _ = RegCloseKey(hkey);
                    return Ok(None);
                }
                if rc != ERROR_SUCCESS {
                    let _ = RegCloseKey(hkey);
                    return Err(Diagnostic {
                        problem: format!(
                            "Could not read Windows variable {name} from the registry."
                        ),
                        cause: format!("{subkey}\\{name}: Win32 error {rc}"),
                        fix: Some("Check registry permissions and try again.".into()),
                    });
                }
                let mut buf = vec![0u16; (len as usize / 2) + 1];
                let mut read_len = len;
                let rc = RegQueryValueExW(
                    hkey,
                    val_w.as_ptr(),
                    std::ptr::null(),
                    &mut reg_type,
                    buf.as_mut_ptr().cast(),
                    &mut read_len,
                );
                let _ = RegCloseKey(hkey);
                if rc != ERROR_SUCCESS {
                    return Err(Diagnostic {
                        problem: format!(
                            "Could not read Windows variable {name} bytes from the registry."
                        ),
                        cause: format!("{subkey}\\{name}: Win32 error {rc}"),
                        fix: Some("Check registry permissions and try again.".into()),
                    });
                }
                let u16_len = (read_len as usize) / 2;
                let slice = &buf[..u16_len.min(buf.len())];
                let trimmed = match slice.iter().position(|&c| c == 0) {
                    Some(pos) => &slice[..pos],
                    None => slice,
                };
                let value = String::from_utf16_lossy(trimmed);
                let kind = if reg_type == REG_EXPAND_SZ {
                    RegKind::ExpandSz
                } else {
                    RegKind::Sz
                };
                Ok(Some((value, kind)))
            }
        }

        fn delete_var(&self, scope: EnvScope, name: &str) -> Result<bool, Diagnostic> {
            if name.trim().is_empty() || name.contains('\0') {
                return Err(Diagnostic {
                    problem: "Invalid environment variable name.".into(),
                    cause: "Variable name cannot be empty or contain NUL characters.".into(),
                    fix: None,
                });
            }
            let (root, subkey) = key_info(scope);
            let subkey_w = to_wide(subkey);
            let val_w = to_wide(name);
            unsafe {
                let mut hkey: HKEY = std::ptr::null_mut();
                let rc = RegOpenKeyExW(root, subkey_w.as_ptr(), 0, KEY_SET_VALUE, &mut hkey);
                if rc == 5 {
                    return Err(needs_elevation_error());
                }
                if rc != ERROR_SUCCESS {
                    return Err(Diagnostic {
                        problem: "Could not open Windows environment registry key for writing."
                            .into(),
                        cause: format!("{subkey}: Win32 error {rc}"),
                        fix: Some("Check permissions or run as administrator.".into()),
                    });
                }
                let rc = RegDeleteValueW(hkey, val_w.as_ptr());
                let _ = RegCloseKey(hkey);
                if rc == ERROR_FILE_NOT_FOUND {
                    return Ok(false);
                }
                if rc == 5 {
                    return Err(needs_elevation_error());
                }
                if rc != ERROR_SUCCESS {
                    return Err(Diagnostic {
                        problem: format!(
                            "Could not remove Windows variable {name} from the registry."
                        ),
                        cause: format!("{subkey}\\{name}: Win32 error {rc}"),
                        fix: Some("Check permissions and try again.".into()),
                    });
                }
                Ok(true)
            }
        }

        fn broadcast(&self) {
            let env = to_wide("Environment");
            unsafe {
                let mut result: usize = 0;
                SendMessageTimeoutW(
                    HWND_BROADCAST,
                    WM_SETTINGCHANGE,
                    0,
                    env.as_ptr() as isize,
                    SMTO_ABORTIFHUNG,
                    5_000,
                    &mut result,
                );
            }
        }
    }
}

#[cfg(not(windows))]
pub struct WinRegistryEnvStore;

#[cfg(not(windows))]
impl EnvStore for WinRegistryEnvStore {
    fn read(&self, _scope: EnvScope) -> Result<(String, RegKind), Diagnostic> {
        Err(Diagnostic {
            problem: "PATH version management is only supported on Windows.".into(),
            cause: "This OS does not use the Windows environment registry.".into(),
            fix: None,
        })
    }

    fn write(
        &self,
        _scope: EnvScope,
        _value: &str,
        _original_kind: RegKind,
    ) -> Result<(), Diagnostic> {
        Err(Diagnostic {
            problem: "PATH version management is only supported on Windows.".into(),
            cause: "This OS does not use the Windows environment registry.".into(),
            fix: None,
        })
    }

    fn broadcast(&self) {}
}
