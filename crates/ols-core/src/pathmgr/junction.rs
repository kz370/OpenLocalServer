//! NTFS directory junctions without admin rights, using Win32 `FSCTL_SET_REPARSE_POINT` directly.
//!
//! Safety rules:
//! - Never calls `remove_dir_all` on a junction (only `remove_dir`).
//! - Canonicalizes and validates that `target` lives inside `allowed_parent`.

use std::path::{Path, PathBuf};

use crate::error::Diagnostic;

/// Validate that `target` exists, is a directory, and canonicalizes inside `allowed_parent`.
pub fn validate_target_inside(target: &Path, allowed_parent: &Path) -> Result<PathBuf, Diagnostic> {
    let canon_parent = std::fs::canonicalize(allowed_parent).map_err(|e| Diagnostic {
        problem: "The runtime installation folder does not exist.".into(),
        cause: format!("{}: {e}", allowed_parent.display()),
        fix: Some("Install a version first, then set it as the default.".into()),
    })?;
    let canon_target = std::fs::canonicalize(target).map_err(|e| Diagnostic {
        problem: "The selected runtime version folder does not exist.".into(),
        cause: format!("{}: {e}", target.display()),
        fix: Some("Reinstall this version and try again.".into()),
    })?;
    if !canon_target.is_dir() {
        return Err(Diagnostic {
            problem: "The selected runtime version path is not a folder.".into(),
            cause: canon_target.display().to_string(),
            fix: Some("Reinstall this version and try again.".into()),
        });
    }
    if !canon_target.starts_with(&canon_parent) {
        return Err(Diagnostic {
            problem: "Refused to link a folder outside OLS-managed runtimes.".into(),
            cause: format!(
                "{} is not inside {}",
                canon_target.display(),
                canon_parent.display()
            ),
            fix: Some("Only versions installed by OLS can be set as default.".into()),
        });
    }
    Ok(canon_target)
}

/// Remove a junction directory safely using `std::fs::remove_dir` (never `remove_dir_all`).
pub fn remove_junction(link: &Path) -> Result<(), Diagnostic> {
    if !link.exists() && std::fs::symlink_metadata(link).is_err() {
        return Ok(());
    }
    std::fs::remove_dir(link).map_err(|e| Diagnostic {
        problem: "Could not remove the existing PATH link.".into(),
        cause: format!("{}: {e}", link.display()),
        fix: Some(
            "Close any process locking that folder or check that it is empty/a junction.".into(),
        ),
    })
}

/// Retarget `link` to `target` (validated inside `allowed_parent`). If creating the new junction
/// fails, attempts to restore the previous target so no half-state is left behind.
pub fn retarget(link: &Path, target: &Path, allowed_parent: &Path) -> Result<PathBuf, Diagnostic> {
    let canon_target = validate_target_inside(target, allowed_parent)?;
    let old_target = read_target(link).ok().flatten();

    if let Some(parent) = link.parent() {
        std::fs::create_dir_all(parent).map_err(|e| Diagnostic {
            problem: "Could not create the pathmgr/current folder.".into(),
            cause: format!("{}: {e}", parent.display()),
            fix: Some("Check write permissions in the OLS data directory.".into()),
        })?;
    }

    if link.exists() || std::fs::symlink_metadata(link).is_ok() {
        remove_junction(link)?;
    }

    if let Err(err) = create_junction(link, &canon_target) {
        if let Some(prev) = old_target {
            if prev.is_dir() {
                let _ = create_junction(link, &prev);
            }
        }
        return Err(err);
    }

    Ok(canon_target)
}

/// Strip Windows verbatim prefix `\\?\` for cleaner junction display/print names.
#[cfg(windows)]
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

#[cfg(windows)]
pub fn create_junction(link: &Path, target: &Path) -> Result<(), Diagnostic> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_GENERIC_WRITE,
        FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
    };
    use windows_sys::Win32::System::Ioctl::FSCTL_SET_REPARSE_POINT;
    use windows_sys::Win32::System::IO::DeviceIoControl;

    const IO_REPARSE_TAG_MOUNT_POINT: u32 = 0xA000_0003;

    std::fs::create_dir(link).map_err(|e| Diagnostic {
        problem: "Could not create the PATH junction folder.".into(),
        cause: format!("{}: {e}", link.display()),
        fix: Some("Check write permissions in the OLS data directory.".into()),
    })?;

    let print_str = strip_verbatim(target);
    let sub_str = format!(r"\??\{print_str}");
    let sub_w: Vec<u16> = OsStr::new(&sub_str).encode_wide().collect();
    let print_w: Vec<u16> = OsStr::new(&print_str).encode_wide().collect();

    const MAX_REPARSE_DATA: usize = 16 * 1024;
    let sub_bytes_usize = sub_w.len().checked_mul(2).ok_or_else(|| Diagnostic {
        problem: "Junction target path is too long.".into(),
        cause: format!(
            "Target '{}' exceeds Windows reparse limits.",
            target.display()
        ),
        fix: Some("Use a shorter installation folder path.".into()),
    })?;
    let print_bytes_usize = print_w.len().checked_mul(2).ok_or_else(|| Diagnostic {
        problem: "Junction target path is too long.".into(),
        cause: format!(
            "Target '{}' exceeds Windows reparse limits.",
            target.display()
        ),
        fix: Some("Use a shorter installation folder path.".into()),
    })?;
    let path_buf_usize = sub_bytes_usize + 2 + print_bytes_usize + 2;
    let reparse_data_usize = 8 + path_buf_usize;
    if reparse_data_usize > MAX_REPARSE_DATA {
        let _ = std::fs::remove_dir(link);
        return Err(Diagnostic {
            problem: "Junction target path is too long.".into(),
            cause: format!(
                "Target '{}' requires {reparse_data_usize} bytes (max {MAX_REPARSE_DATA}).",
                target.display()
            ),
            fix: Some("Use a shorter installation folder path.".into()),
        });
    }
    let sub_bytes = sub_bytes_usize as u16;
    let print_bytes = print_bytes_usize as u16;
    let reparse_data_len = reparse_data_usize as u16;

    let mut buf = Vec::with_capacity(8 + reparse_data_len as usize);
    buf.extend_from_slice(&IO_REPARSE_TAG_MOUNT_POINT.to_le_bytes());
    buf.extend_from_slice(&reparse_data_len.to_le_bytes());
    buf.extend_from_slice(&0u16.to_le_bytes()); // Reserved
    buf.extend_from_slice(&0u16.to_le_bytes()); // SubstituteNameOffset
    buf.extend_from_slice(&sub_bytes.to_le_bytes()); // SubstituteNameLength
    buf.extend_from_slice(&(sub_bytes + 2).to_le_bytes()); // PrintNameOffset
    buf.extend_from_slice(&print_bytes.to_le_bytes()); // PrintNameLength
    for &u in &sub_w {
        buf.extend_from_slice(&u.to_le_bytes());
    }
    buf.extend_from_slice(&0u16.to_le_bytes());
    for &u in &print_w {
        buf.extend_from_slice(&u.to_le_bytes());
    }
    buf.extend_from_slice(&0u16.to_le_bytes());

    let link_w: Vec<u16> = link
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();

    let res = unsafe {
        let handle = CreateFileW(
            link_w.as_ptr(),
            FILE_GENERIC_WRITE,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            std::ptr::null(),
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
            std::ptr::null_mut(),
        );
        if handle == INVALID_HANDLE_VALUE {
            Err(std::io::Error::last_os_error())
        } else {
            let mut returned = 0u32;
            let ok = DeviceIoControl(
                handle,
                FSCTL_SET_REPARSE_POINT,
                buf.as_ptr().cast(),
                buf.len() as u32,
                std::ptr::null_mut(),
                0,
                &mut returned,
                std::ptr::null_mut(),
            );
            let err = if ok == 0 {
                Err(std::io::Error::last_os_error())
            } else {
                Ok(())
            };
            let _ = CloseHandle(handle);
            err
        }
    };

    if let Err(e) = res {
        let _ = std::fs::remove_dir(link);
        return Err(Diagnostic {
            problem: "Could not point the PATH junction at the selected runtime.".into(),
            cause: format!("{} -> {}: {e}", link.display(), target.display()),
            fix: Some("Ensure the OLS data folder is on an NTFS drive and writable.".into()),
        });
    }
    Ok(())
}

#[cfg(windows)]
pub fn read_target(link: &Path) -> Result<Option<PathBuf>, Diagnostic> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_GENERIC_READ,
        FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
    };
    use windows_sys::Win32::System::Ioctl::FSCTL_GET_REPARSE_POINT;
    use windows_sys::Win32::System::IO::DeviceIoControl;

    const IO_REPARSE_TAG_MOUNT_POINT: u32 = 0xA000_0003;
    if std::fs::symlink_metadata(link).is_err() {
        return Ok(None);
    }

    let link_w: Vec<u16> = link
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();

    let mut buf = vec![0u8; 16 * 1024];
    let mut returned = 0u32;

    let ok = unsafe {
        let handle = CreateFileW(
            link_w.as_ptr(),
            FILE_GENERIC_READ,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            std::ptr::null(),
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
            std::ptr::null_mut(),
        );
        if handle == INVALID_HANDLE_VALUE {
            return Ok(None);
        }
        let ok = DeviceIoControl(
            handle,
            FSCTL_GET_REPARSE_POINT,
            std::ptr::null(),
            0,
            buf.as_mut_ptr().cast(),
            buf.len() as u32,
            &mut returned,
            std::ptr::null_mut(),
        );
        let _ = CloseHandle(handle);
        ok != 0
    };

    if !ok || (returned as usize) < 16 {
        return Ok(None);
    }
    let tag = u32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]]);
    if tag != IO_REPARSE_TAG_MOUNT_POINT {
        return Ok(None);
    }
    let sub_off = u16::from_le_bytes([buf[8], buf[9]]) as usize;
    let sub_len = u16::from_le_bytes([buf[10], buf[11]]) as usize;
    let start = 16 + sub_off;
    let end = start + sub_len;
    if end > returned as usize || sub_len % 2 != 0 {
        return Ok(None);
    }
    let u16s: Vec<u16> = buf[start..end]
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .collect();
    let s = String::from_utf16_lossy(&u16s);
    let cleaned = s.strip_prefix(r"\??\").unwrap_or(&s);
    Ok(Some(PathBuf::from(cleaned)))
}

#[cfg(not(windows))]
pub fn create_junction(_link: &Path, _target: &Path) -> Result<(), Diagnostic> {
    Err(Diagnostic {
        problem: "NTFS junctions are only supported on Windows.".into(),
        cause: "Cannot create a Windows junction on this operating system.".into(),
        fix: None,
    })
}

#[cfg(not(windows))]
pub fn read_target(_link: &Path) -> Result<Option<PathBuf>, Diagnostic> {
    Ok(None)
}
