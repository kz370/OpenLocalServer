//! Cross-process lock protecting PATH manager mutations across GUI, CLI, and MCP.

use crate::error::Diagnostic;

#[cfg(windows)]
mod imp {
    use super::*;
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::{CloseHandle, WAIT_ABANDONED, WAIT_OBJECT_0};
    use windows_sys::Win32::System::Threading::{CreateMutexW, ReleaseMutex, WaitForSingleObject};

    const MUTEX_NAME: &str = r"Local\OLS.PathMgr";
    const LOCK_TIMEOUT_MS: u32 = 15_000;

    pub struct LockGuard {
        handle: windows_sys::Win32::Foundation::HANDLE,
    }

    impl Drop for LockGuard {
        fn drop(&mut self) {
            unsafe {
                let _ = ReleaseMutex(self.handle);
                let _ = CloseHandle(self.handle);
            }
        }
    }

    pub fn acquire() -> Result<LockGuard, Diagnostic> {
        let wide: Vec<u16> = OsStr::new(MUTEX_NAME)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let handle = unsafe { CreateMutexW(std::ptr::null(), 0, wide.as_ptr()) };
        if handle.is_null() {
            return Err(Diagnostic {
                problem: "Could not acquire the PATH manager lock.".into(),
                cause: "CreateMutexW failed.".into(),
                fix: Some("Restart OLS and try again.".into()),
            });
        }
        let wait = unsafe { WaitForSingleObject(handle, LOCK_TIMEOUT_MS) };
        if wait == WAIT_OBJECT_0 || wait == WAIT_ABANDONED {
            Ok(LockGuard { handle })
        } else {
            unsafe {
                let _ = CloseHandle(handle);
            }
            Err(Diagnostic {
                problem: "Timed out waiting for another PATH manager operation to finish.".into(),
                cause: format!("Lock {MUTEX_NAME} was held for more than {LOCK_TIMEOUT_MS} ms."),
                fix: Some("Wait for the other OLS / CLI / MCP command to finish and retry.".into()),
            })
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use super::*;
    use std::sync::{Mutex, MutexGuard, OnceLock};

    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();

    pub struct LockGuard(#[allow(dead_code)] MutexGuard<'static, ()>);

    pub fn acquire() -> Result<LockGuard, Diagnostic> {
        let guard = LOCK
            .get_or_init(|| Mutex::new(()))
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        Ok(LockGuard(guard))
    }
}

pub use imp::{acquire, LockGuard};
