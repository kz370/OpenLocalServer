//! Install folder lock (§180): an opt-in switch that stops the folder OLS is installed in from
//! being deleted, renamed or moved by accident (the Delete key, a recursive delete in a
//! terminal, a drag in Explorer).
//!
//! It adds one Windows "deny delete" rule for Everyone on the install folder itself. The rule
//! is not inherited, so OLS keeps full access to everything below the folder (`data\`,
//! `sites\`, logs, databases).
//!
//! **What it denies, and the price.** DELETE and SYNCHRONIZE. DELETE alone does nothing for
//! the folder itself, because Windows lets anyone who may delete children of the parent delete
//! or rename it anyway. SYNCHRONIZE is what every rename, delete and *listing* open asks for,
//! so denying it is what makes the folder safe, and also what makes it unlistable while
//! locked: Explorer shows "access denied" for the folder itself, and a recursive delete cannot
//! even start because it cannot list what to delete. Opening anything inside by its full path
//! (`I:\OLS\data\...`) is unaffected, so OLS and the sites keep working. The UI says this.
//!
//! **How the rule is written matters.** `icacls`, `Set-Acl` and even `SetSecurityInfo` walk
//! the whole folder tree to re-check inheritance, even when the rule being added is not
//! inherited: measured at about 8.5 s per 40,000 files, which on a real install (runtimes,
//! caches, sites) is minutes, and it froze the installer. So the rule is written with the
//! kernel call `NtSetSecurityObject` on an open handle, which changes only the folder's own
//! permissions and takes milliseconds. Reading the permissions never needed the walk.
//!
//! **Who may write it.** Changing a folder's permissions needs the right to do so, and the
//! installer runs as administrator, so a normal install is owned by `Administrators`: the
//! signed-in user's everyday token cannot change it. The app tries first without elevation
//! (works for a per-user install), and on "access denied" asks for one UAC prompt and runs the
//! hidden `olsc install-lock-apply on|off` as administrator. That command works out the
//! folder itself from where `olsc.exe` sits (never from an argument), so it can only ever
//! touch its own install.
//!
//! What it does **not** do, and the UI says so: a tool that deletes the files one by one
//! (not the folder) still works, an administrator can always remove the rule, and it is not
//! a backup.
//!
//! The installer lifts the rule before replacing files and puts it back afterwards (it is
//! already elevated, and calls the same `olsc install-lock-apply`). The wish to be locked is
//! stored; at start the app puts the rule back if it can do so without a prompt.
//!
//! Only the portable layout is supported: the data folder must be inside the install
//! folder, so locking the install folder really protects the data. An install under
//! `Program Files` keeps its data in the user profile, needs administrator rights to delete
//! already, and is reported as unsupported with the reason.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::app::Inner;
use crate::error::CoreError;

/// Settings key holding whether the user wants the folder locked (`true`/`false`).
const KEY: &str = "install_guard";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct InstallGuardStatus {
    /// Whether this install can be locked at all. When false, `reason` says why.
    pub supported: bool,
    /// Whether the folder is locked right now (read from Windows, not from a saved flag).
    pub locked: bool,
    /// Whether the user asked for it. When this is true and `locked` is false, the lock was
    /// lost (an update, a permission reset) and turning it on again puts it back.
    pub wanted: bool,
    /// The folder that is (or would be) locked.
    pub folder: Option<String>,
    pub reason: Option<String>,
}

/// A path as a person reads it: without the `\\?\` prefix that canonicalizing adds.
pub(crate) fn display_path(path: &Path) -> String {
    let text = path.display().to_string();
    match text.strip_prefix(r"\\?\") {
        Some(rest) if !rest.starts_with(r"UNC\") => rest.to_string(),
        _ => text,
    }
}

/// The folder to lock, or why this install cannot be locked.
///
/// `root` is OLS's data folder and `exe` the running program. The install folder is the
/// program's folder; it is only accepted when the data folder sits inside it.
pub(crate) fn locate(root: &Path, exe: &Path) -> Result<PathBuf, String> {
    let dir = exe
        .parent()
        .ok_or_else(|| "OLS could not work out which folder it is installed in.".to_string())?;
    // A drive root (`D:\OLS.exe`) must never be locked: it would lock the whole drive.
    if dir.parent().is_none() {
        return Err(
            "OLS is installed directly in a drive's root folder, which is too broad to lock."
                .into(),
        );
    }
    // The install folder itself is NOT canonicalized: while it is locked it cannot be
    // opened (that is the point of the lock), so canonicalizing it would make a locked
    // folder look unsupported and make it impossible to unlock. The program's own path is
    // already absolute. The data folder is inside it, so it can be, and is compared as text.
    let root = std::fs::canonicalize(root)
        .map_err(|e| format!("The data folder could not be read: {e}."))?;
    // The data folder's path was expanded (short 8.3 names like `RUNNER~1` become long), so
    // the install folder's must be too, or the same place compares unequal. That is done by
    // looking the name up in the parent (never locked), not by opening the folder.
    let dir = long_path(dir);
    let dir = dir.as_path();
    let folder = same_place_key(dir);
    let data = same_place_key(&root);
    if data != folder && !data.starts_with(&format!("{folder}\\")) {
        return Err(
            "This install keeps its data outside the install folder (for example under Program Files), so locking the install folder would not protect it. That location already needs administrator rights to delete."
                .into(),
        );
    }
    Ok(dir.to_path_buf())
}

/// The path with short 8.3 names expanded, without opening the final folder (the lookup reads
/// the parent's listing), so it works for a locked folder. Unchanged when it cannot be done.
#[cfg(windows)]
fn long_path(path: &Path) -> PathBuf {
    use std::os::windows::ffi::{OsStrExt, OsStringExt};

    use windows_sys::Win32::Storage::FileSystem::GetLongPathNameW;

    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    // SAFETY: `wide` is NUL-terminated; the first call only asks how much room is needed.
    let needed = unsafe { GetLongPathNameW(wide.as_ptr(), std::ptr::null_mut(), 0) };
    if needed == 0 {
        return path.to_path_buf();
    }
    let mut buffer = vec![0u16; needed as usize];
    // SAFETY: `buffer` has the `needed` units the first call reported.
    let written = unsafe { GetLongPathNameW(wide.as_ptr(), buffer.as_mut_ptr(), needed) };
    if written == 0 || written >= needed {
        return path.to_path_buf();
    }
    PathBuf::from(std::ffi::OsString::from_wide(&buffer[..written as usize]))
}

#[cfg(not(windows))]
fn long_path(path: &Path) -> PathBuf {
    path.to_path_buf()
}

/// A path as text for comparing two spellings of the same place: no `\\?\` prefix, one kind
/// of slash, no trailing slash, lower case (Windows paths ignore case).
fn same_place_key(path: &Path) -> String {
    display_path(path)
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_lowercase()
}

/// What went wrong writing the rule. `denied` is the one the caller can fix by elevating.
#[derive(Debug)]
pub(crate) struct NativeError {
    pub code: u32,
    pub message: String,
}

impl NativeError {
    pub fn denied(&self) -> bool {
        self.code == 5 // ERROR_ACCESS_DENIED
    }
}

#[cfg(windows)]
mod acl {
    //! The permissions work, through an open handle so it never walks the tree.

    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;
    use std::ptr::{null, null_mut};

    use windows_sys::Wdk::Foundation::OBJECT_ATTRIBUTES;
    use windows_sys::Wdk::Storage::FileSystem::{
        NtOpenFile, NtSetSecurityObject, FILE_OPEN_FOR_BACKUP_INTENT,
    };
    use windows_sys::Win32::Foundation::{
        CloseHandle, LocalFree, ERROR_SUCCESS, HANDLE, OBJ_CASE_INSENSITIVE, UNICODE_STRING,
    };
    use windows_sys::Win32::Security::Authorization::{GetSecurityInfo, SE_FILE_OBJECT};
    use windows_sys::Win32::Security::{
        AclSizeInformation, AddAccessDeniedAce, AddAce, EqualSid, GetAce, GetAclInformation,
        GetSecurityDescriptorControl, InitializeAcl, InitializeSecurityDescriptor,
        SetSecurityDescriptorControl, SetSecurityDescriptorDacl, ACL, ACL_REVISION,
        ACL_SIZE_INFORMATION, DACL_SECURITY_INFORMATION, SECURITY_DESCRIPTOR,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        DELETE, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, READ_CONTROL, SYNCHRONIZE,
        WRITE_DAC,
    };
    use windows_sys::Win32::System::IO::IO_STATUS_BLOCK;

    use super::NativeError;

    /// What the rule denies: DELETE and SYNCHRONIZE, the same as `icacls ... /deny (D)`.
    /// Denying DELETE alone does nothing for the folder itself: Windows still lets a user who
    /// may delete *children* of the parent delete or rename it. Every open that renames or
    /// removes a folder, and every open that lists it, asks for SYNCHRONIZE, so denying that
    /// is what blocks them; the cost, which the UI states, is that the folder cannot be
    /// listed (Explorer shows "access denied") while locked. Opening anything inside it by
    /// its full path is unaffected.
    const DENIED: u32 = DELETE | SYNCHRONIZE;
    const SECURITY_DESCRIPTOR_REVISION: u32 = 1;
    /// Control bits of a security descriptor, and the matching flags for "set it protected".
    const SE_DACL_PROTECTED: u16 = 0x1000;
    const PROTECTED_DACL_SECURITY_INFORMATION: u32 = 0x8000_0000;
    const UNPROTECTED_DACL_SECURITY_INFORMATION: u32 = 0x2000_0000;
    /// `STATUS_ACCESS_DENIED`, which `NtSetSecurityObject` returns instead of a Win32 code.
    const STATUS_ACCESS_DENIED: i32 = 0xC000_0022_u32 as i32;

    /// `S-1-1-0`, "Everyone": revision 1, one sub-authority, authority 1, sub-authority 0.
    static EVERYONE: [u8; 12] = [1, 1, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0];
    /// Size of an access-denied ACE without its SID: header (4) + access mask (4).
    const DENY_ACE_FIXED: usize = 8;
    const ACCESS_DENIED_ACE_TYPE: u8 = 1;

    fn everyone() -> *mut c_void {
        EVERYONE.as_ptr() as *mut c_void
    }

    fn os_error(code: u32) -> NativeError {
        NativeError {
            code,
            message: std::io::Error::from_raw_os_error(code as i32).to_string(),
        }
    }

    fn last_error() -> NativeError {
        os_error(std::io::Error::last_os_error().raw_os_error().unwrap_or(0) as u32)
    }

    struct Handle(HANDLE);

    impl Drop for Handle {
        fn drop(&mut self) {
            // SAFETY: the handle came from a successful NtOpenFile and is closed once.
            unsafe { CloseHandle(self.0) };
        }
    }

    /// Opens the folder asking for exactly `access`. Not `CreateFileW`: it adds SYNCHRONIZE to
    /// whatever is asked, and a locked folder denies SYNCHRONIZE, so with it the folder could
    /// not be opened to read or lift its own rule.
    fn open(dir: &Path, access: u32) -> Result<Handle, NativeError> {
        // The NT spelling of a Win32 path: `\\?\C:\x` and `C:\x` both become `\??\C:\x`.
        let text: Vec<u16> = dir.as_os_str().encode_wide().collect();
        let verbatim: Vec<u16> = r"\\?\".encode_utf16().collect();
        let body = text.strip_prefix(verbatim.as_slice()).unwrap_or(&text);
        let mut name: Vec<u16> = r"\??\".encode_utf16().collect();
        name.extend_from_slice(body);
        let bytes = (name.len() * 2) as u16;
        let unicode = UNICODE_STRING {
            Length: bytes,
            MaximumLength: bytes,
            Buffer: name.as_mut_ptr(),
        };
        let attributes = OBJECT_ATTRIBUTES {
            Length: std::mem::size_of::<OBJECT_ATTRIBUTES>() as u32,
            RootDirectory: null_mut(),
            ObjectName: &unicode,
            Attributes: OBJ_CASE_INSENSITIVE,
            SecurityDescriptor: null(),
            SecurityQualityOfService: null(),
        };
        let mut handle: HANDLE = null_mut();
        // SAFETY: an all-zero status block is the documented initial value.
        let mut io: IO_STATUS_BLOCK = unsafe { std::mem::zeroed() };
        // SAFETY: every pointer is to a local that outlives the call.
        let status = unsafe {
            NtOpenFile(
                &mut handle,
                access,
                &attributes,
                &mut io,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                FILE_OPEN_FOR_BACKUP_INTENT,
            )
        };
        if status < 0 {
            return Err(nt_error(status));
        }
        Ok(Handle(handle))
    }

    /// An NT status as the error the caller expects: access denied stays code 5.
    fn nt_error(status: i32) -> NativeError {
        if status == STATUS_ACCESS_DENIED {
            return os_error(5); // ERROR_ACCESS_DENIED
        }
        NativeError {
            code: status as u32,
            message: format!(
                "Windows refused the request (status {:#010x})",
                status as u32
            ),
        }
    }

    /// The folder's permissions list, valid until dropped.
    struct Dacl {
        acl: *mut ACL,
        descriptor: *mut c_void,
        /// The descriptor's control bits, so a write can keep "protected" as it was. Without
        /// it the kernel treats the new list as a fresh one: a folder whose permissions were
        /// protected from its parent starts inheriting from it.
        control: u16,
    }

    impl Drop for Dacl {
        fn drop(&mut self) {
            // SAFETY: the descriptor was allocated by GetSecurityInfo for us to free.
            unsafe { LocalFree(self.descriptor) };
        }
    }

    fn read_dacl(h: &Handle) -> Result<Dacl, NativeError> {
        let mut acl: *mut ACL = null_mut();
        let mut descriptor: *mut c_void = null_mut();
        // SAFETY: out-pointers are valid locals; owner, group and SACL are not requested.
        let rc = unsafe {
            GetSecurityInfo(
                h.0,
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION,
                null_mut(),
                null_mut(),
                &mut acl,
                null_mut(),
                &mut descriptor,
            )
        };
        if rc != ERROR_SUCCESS {
            return Err(os_error(rc));
        }
        let mut control: u16 = 0;
        let mut revision: u32 = 0;
        // SAFETY: `descriptor` was just returned by GetSecurityInfo.
        if unsafe { GetSecurityDescriptorControl(descriptor, &mut control, &mut revision) } == 0 {
            // SAFETY: freeing what GetSecurityInfo allocated, once, on the way out.
            unsafe { LocalFree(descriptor) };
            return Err(last_error());
        }
        Ok(Dacl {
            acl,
            descriptor,
            control,
        })
    }

    /// Pointers to each entry of the list, in order, and how many bytes the list uses.
    fn entries(acl: *mut ACL) -> Result<(Vec<*const u8>, u32), NativeError> {
        let mut info = ACL_SIZE_INFORMATION {
            AceCount: 0,
            AclBytesInUse: 0,
            AclBytesFree: 0,
        };
        // SAFETY: `acl` is a valid list from GetSecurityInfo; `info` is the size it expects.
        let ok = unsafe {
            GetAclInformation(
                acl,
                &mut info as *mut _ as *mut c_void,
                std::mem::size_of::<ACL_SIZE_INFORMATION>() as u32,
                AclSizeInformation,
            )
        };
        if ok == 0 {
            return Err(last_error());
        }
        let mut out = Vec::with_capacity(info.AceCount as usize);
        for i in 0..info.AceCount {
            let mut ace: *mut c_void = null_mut();
            // SAFETY: `i` is below the entry count just read.
            if unsafe { GetAce(acl, i, &mut ace) } == 0 {
                return Err(last_error());
            }
            out.push(ace as *const u8);
        }
        Ok((out, info.AclBytesInUse))
    }

    /// SAFETY: `ace` points at a whole entry inside a live list.
    unsafe fn ace_size(ace: *const u8) -> u32 {
        u16::from_le_bytes([*ace.add(2), *ace.add(3)]) as u32
    }

    /// An access-denied entry for Everyone that denies at least what the lock denies.
    ///
    /// SAFETY: `ace` points at a whole entry inside a live list.
    unsafe fn is_deny_delete(ace: *const u8) -> bool {
        if *ace != ACCESS_DENIED_ACE_TYPE {
            return false;
        }
        let mask = u32::from_le_bytes([*ace.add(4), *ace.add(5), *ace.add(6), *ace.add(7)]);
        mask & DENIED == DENIED && EqualSid(ace.add(DENY_ACE_FIXED) as *mut c_void, everyone()) != 0
    }

    /// Whether the folder has the rule. Needs only the right to read permissions.
    pub fn is_locked(dir: &Path) -> Result<bool, NativeError> {
        let h = open(dir, READ_CONTROL)?;
        let dacl = read_dacl(&h)?;
        if dacl.acl.is_null() {
            return Ok(false);
        }
        let (aces, _) = entries(dacl.acl)?;
        // SAFETY: every pointer comes from `entries` over the list `dacl` still owns.
        Ok(aces.iter().any(|a| unsafe { is_deny_delete(*a) }))
    }

    /// Puts the rule on the folder or takes it off, touching nothing below it. Does nothing
    /// (and needs no write right) when the folder is already as asked.
    pub fn set_locked(dir: &Path, on: bool) -> Result<(), NativeError> {
        if is_locked(dir)? == on {
            return Ok(());
        }
        let h = open(dir, READ_CONTROL | WRITE_DAC)?;
        let dacl = read_dacl(&h)?;
        if dacl.acl.is_null() {
            // No list means everyone has full access; adding only a "deny" would lock every
            // other kind of access out, so this is refused rather than guessed at.
            return Err(NativeError {
                code: 0,
                message: "the folder has no permissions list to add to".into(),
            });
        }
        let (aces, in_use) = entries(dacl.acl)?;
        let capacity = in_use as usize + DENY_ACE_FIXED + EVERYONE.len() + 8;
        // A u32 buffer so the list is 4-byte aligned, as Windows requires.
        let mut buffer = vec![0u32; capacity.div_ceil(4)];
        let new_acl = buffer.as_mut_ptr() as *mut ACL;
        // SAFETY: `buffer` is large enough for every entry copied below and lives to the end
        // of this function; the entries come from the live `dacl`.
        unsafe {
            if InitializeAcl(new_acl, (buffer.len() * 4) as u32, ACL_REVISION) == 0 {
                return Err(last_error());
            }
            if on && AddAccessDeniedAce(new_acl, ACL_REVISION, DENIED, everyone()) == 0 {
                return Err(last_error());
            }
            for ace in &aces {
                if !on && is_deny_delete(*ace) {
                    continue;
                }
                if AddAce(
                    new_acl,
                    ACL_REVISION,
                    u32::MAX,
                    *ace as *const c_void,
                    ace_size(*ace),
                ) == 0
                {
                    return Err(last_error());
                }
            }
            // NtSetSecurityObject, not SetSecurityInfo: the Win32 call re-checks inheritance on
            // every file below the folder (seconds to minutes on a real install) even though
            // this rule is not inherited. The kernel call changes only this folder.
            let mut descriptor: SECURITY_DESCRIPTOR = std::mem::zeroed();
            let psd = &mut descriptor as *mut SECURITY_DESCRIPTOR as *mut c_void;
            if InitializeSecurityDescriptor(psd, SECURITY_DESCRIPTOR_REVISION) == 0
                || SetSecurityDescriptorDacl(psd, 1, new_acl, 0) == 0
            {
                return Err(last_error());
            }
            // Say whether the list is protected, exactly as it was: left unsaid, a protected
            // list silently becomes an inheriting one.
            // The kernel call does not carry over the cosmetic "auto-inherited" bookkeeping
            // flag (`AI` in SDDL); protection and every entry are kept, which is what matters.
            let keep = dacl.control & SE_DACL_PROTECTED;
            if SetSecurityDescriptorControl(psd, SE_DACL_PROTECTED, keep) == 0 {
                return Err(last_error());
            }
            let protection = if dacl.control & SE_DACL_PROTECTED != 0 {
                PROTECTED_DACL_SECURITY_INFORMATION
            } else {
                UNPROTECTED_DACL_SECURITY_INFORMATION
            };
            let status = NtSetSecurityObject(h.0, DACL_SECURITY_INFORMATION | protection, psd);
            if status < 0 {
                return Err(nt_error(status));
            }
        }
        Ok(())
    }
}

#[cfg(not(windows))]
mod acl {
    use std::path::Path;

    use super::NativeError;

    fn unsupported() -> NativeError {
        NativeError {
            code: 0,
            message: "the install folder lock uses Windows permissions".into(),
        }
    }

    pub fn is_locked(_dir: &Path) -> Result<bool, NativeError> {
        Err(unsupported())
    }

    pub fn set_locked(_dir: &Path, _on: bool) -> Result<(), NativeError> {
        Err(unsupported())
    }
}

pub(crate) fn is_locked(dir: &Path) -> bool {
    acl::is_locked(dir).unwrap_or(false)
}

/// Sets the rule without elevation and confirms it by reading it back.
pub(crate) fn apply_native(dir: &Path, on: bool) -> Result<(), NativeError> {
    acl::set_locked(dir, on)?;
    if acl::is_locked(dir)? == on {
        return Ok(());
    }
    Err(NativeError {
        code: 0,
        message: "Windows accepted the change but the folder's permissions did not change".into(),
    })
}

fn apply_error(dir: &Path, on: bool, e: &NativeError) -> CoreError {
    CoreError::failed_fix(
        if on {
            "The install folder could not be locked."
        } else {
            "The install folder could not be unlocked."
        },
        format!("{}: {}", display_path(dir), e.message),
        "Try again and approve the administrator prompt, or change the rule yourself: right-click the folder, Properties, Security, Advanced.",
    )
}

/// The hidden `olsc install-lock-apply on|off`, run elevated by the app and by the installer.
/// The folder comes from where this program sits and the data folder's place, never from an
/// argument, so it can only ever act on its own install.
pub fn apply_from_cli(on: bool) -> Result<String, CoreError> {
    let paths = crate::paths::AppPaths::resolve();
    let exe = std::env::current_exe().map_err(|e| {
        CoreError::failed(
            "The install folder was not changed.",
            format!("OLS could not find its own program: {e}."),
        )
    })?;
    let dir = locate(paths.root(), &exe).map_err(|reason| {
        CoreError::failed_fix(
            "The install folder was not changed.",
            reason,
            "Use the portable layout (the data folder beside OLS.exe), or protect the folder yourself with Windows permissions.",
        )
    })?;
    apply_native(&dir, on).map_err(|e| apply_error(&dir, on, &e))?;
    Ok(format!(
        "{} is now {}.",
        display_path(&dir),
        if on { "locked" } else { "unlocked" }
    ))
}

/// `olsc.exe` beside the running program, and only there: the elevated copy decides which
/// folder to change from where it sits, so a copy found elsewhere on PATH would change a
/// different install.
fn sibling_cli() -> Option<PathBuf> {
    let name = if cfg!(windows) { "olsc.exe" } else { "olsc" };
    let beside = std::env::current_exe().ok()?.with_file_name(name);
    beside.is_file().then_some(beside)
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
                folder: Some(display_path(&dir)),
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

    /// Turns the lock on or off. Tries without elevation first; on "access denied" it asks
    /// for one administrator prompt. The wish is saved only after the folder is read back
    /// in the state that was asked for.
    pub fn set_install_guard(&self, enabled: bool) -> Result<InstallGuardStatus, CoreError> {
        match self.install_guard_folder() {
            Ok(dir) => match apply_native(&dir, enabled) {
                Ok(()) => {}
                Err(e) if e.denied() => self.apply_elevated(&dir, enabled)?,
                Err(e) => return Err(apply_error(&dir, enabled, &e)),
            },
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

    /// One UAC prompt, then the folder is read back: a cancelled prompt and a failed change
    /// look the same from here, so the check is the answer.
    fn apply_elevated(&self, dir: &Path, enabled: bool) -> Result<(), CoreError> {
        let Some(cli) = sibling_cli() else {
            return Err(CoreError::failed_fix(
                "The install folder could not be changed.",
                "Changing its permissions needs administrator rights, and olsc.exe is not beside OLS.exe to ask for them.",
                "Reinstall OLS so olsc.exe is in the install folder, or change the folder's permissions yourself.",
            ));
        };
        let args = vec![
            "install-lock-apply".to_string(),
            if enabled { "on" } else { "off" }.to_string(),
        ];
        let ran = crate::elevate::run_elevated_command(&cli, &args);
        if is_locked(dir) == enabled {
            return Ok(());
        }
        Err(CoreError::failed_fix(
            if enabled {
                "The install folder was not locked."
            } else {
                "The install folder was not unlocked."
            },
            match ran {
                Ok(()) => "The administrator step finished but the folder's permissions did not change.".to_string(),
                Err(e) => e,
            },
            "Try again and approve the administrator prompt. Changing this folder's permissions needs administrator rights because an administrator installed it.",
        ))
    }

    /// At start: puts the lock back if the user wants it and it is gone, but only when that
    /// needs no prompt. A prompt at startup would be a surprise; the Settings card says the
    /// lock is off and offers to turn it on. A failure is logged, never fatal.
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
        if let Err(e) = apply_native(&dir, true) {
            tracing::info!(error = %e.message, folder = %dir.display(), "the install folder lock was not restored at start");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_inside_the_install_folder_is_supported() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("app").join("data");
        std::fs::create_dir_all(&data).unwrap();
        let exe = dir.path().join("app").join("OLS.exe");
        let found = locate(&data, &exe).unwrap();
        assert_eq!(
            same_place_key(&found),
            same_place_key(&std::fs::canonicalize(dir.path().join("app")).unwrap())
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
    fn a_missing_data_folder_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let app = dir.path().join("app");
        std::fs::create_dir_all(&app).unwrap();
        let reason = locate(&dir.path().join("gone"), &app.join("OLS.exe")).unwrap_err();
        assert!(reason.contains("could not be read"));
    }

    /// Started through its short 8.3 path (as Windows can hand it over), the install folder is
    /// still the same place as its data folder's expanded path.
    #[cfg(windows)]
    #[test]
    fn a_short_path_to_the_install_folder_is_the_same_place() {
        use std::os::windows::ffi::{OsStrExt, OsStringExt};
        use windows_sys::Win32::Storage::FileSystem::GetShortPathNameW;

        let base = tempfile::tempdir().unwrap();
        let app = base.path().join("A Long Install Folder Name");
        let data = app.join("data");
        std::fs::create_dir_all(&data).unwrap();
        let wide: Vec<u16> = app.as_os_str().encode_wide().chain(Some(0)).collect();
        let mut buffer = vec![0u16; 1024];
        // SAFETY: `wide` is NUL-terminated and `buffer` is as long as the length passed.
        let n = unsafe { GetShortPathNameW(wide.as_ptr(), buffer.as_mut_ptr(), 1024) } as usize;
        let short = std::path::PathBuf::from(std::ffi::OsString::from_wide(&buffer[..n]));
        if n == 0 || short == app {
            return; // this volume has 8.3 names turned off, so there is nothing to test
        }
        let found = locate(&data, &short.join("OLS.exe")).unwrap();
        assert_eq!(
            same_place_key(&found),
            same_place_key(&std::fs::canonicalize(&app).unwrap())
        );
    }

    #[test]
    fn a_drive_root_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().ancestors().last().unwrap().to_path_buf();
        let reason = locate(dir.path(), &root.join("OLS.exe")).unwrap_err();
        assert!(reason.contains("root folder"));
    }

    #[test]
    fn spellings_of_the_same_folder_compare_equal() {
        assert_eq!(
            same_place_key(Path::new(r"\\?\I:\OLS\")),
            same_place_key(Path::new("i:/ols"))
        );
        // A sibling that merely starts with the same letters is a different folder.
        assert_ne!(
            same_place_key(Path::new(r"I:\OLS2")),
            same_place_key(Path::new(r"I:\OLS"))
        );
    }

    #[test]
    fn the_verbatim_prefix_is_hidden_from_people() {
        assert_eq!(display_path(Path::new(r"\\?\I:\OLS")), r"I:\OLS");
        assert_eq!(display_path(Path::new(r"I:\OLS")), r"I:\OLS");
        // A network path keeps its `UNC` marker: stripping it would name a different place.
        assert_eq!(
            display_path(Path::new(r"\\?\UNC\server\share")),
            r"\\?\UNC\server\share"
        );
    }

    /// Writes the rule on a throwaway folder through the real Windows calls: the folder must
    /// refuse delete and rename, everything below it must stay free, the rule must come off
    /// again, and the folder's inherited permissions must survive both changes.
    #[cfg(windows)]
    #[test]
    fn locking_blocks_delete_and_rename_and_unlocking_restores_them() {
        let base = tempfile::tempdir().unwrap();
        let dir = base.path().join("OLS");
        let deep = dir.join("data").join("logs");
        std::fs::create_dir_all(&deep).unwrap();
        std::fs::write(deep.join("a.log"), "x").unwrap();
        // The folder's permission entries other than the lock, as who-gets-what, sorted. The
        // `(I)` "inherited" label is left out: where the temp folder is decides whether an
        // entry is the folder's own or inherited (a CI runner's differs from a desktop's), and
        // the kernel may label an own entry identical to an inherited one as inherited. The
        // permissions are what must not change.
        let entries = |d: &Path| -> Vec<String> {
            let out = std::process::Command::new("icacls")
                .arg(d)
                .output()
                .unwrap();
            let text = String::from_utf8_lossy(&out.stdout).to_string();
            let own = d.display().to_string();
            let mut v: Vec<String> = text
                .lines()
                .map(|l| l.replace(&own, "").replace("(I)", "").trim().to_string())
                .filter(|l| !l.is_empty() && !l.contains("DENY") && !l.starts_with("Successfully"))
                .collect();
            v.sort();
            v
        };
        let before = entries(&dir);
        assert!(!before.is_empty(), "icacls must list the folder's entries");

        apply_native(&dir, true).unwrap();
        assert!(is_locked(&dir));
        assert_eq!(
            entries(&dir),
            before,
            "a lock must not change other permissions"
        );

        // A locked folder must still be locatable, or it could never be unlocked: finding it
        // must not need to open it.
        assert_eq!(
            same_place_key(&locate(&dir.join("data"), &dir.join("OLS.exe")).unwrap()),
            // `locate` expands short names (`RUNNER~1`), so the expected path must be too.
            same_place_key(&long_path(&dir))
        );

        let renamed = base.path().join("OLS2");
        assert!(
            std::fs::rename(&dir, &renamed).is_err(),
            "rename must be blocked"
        );
        assert!(dir.is_dir());
        assert!(std::fs::remove_dir(&dir).is_err(), "delete must be blocked");
        // The price of the lock: the folder cannot be listed, so nothing can delete by
        // walking it. Its contents are still reachable by full path.
        assert!(
            std::fs::read_dir(&dir).is_err(),
            "a locked folder cannot be listed"
        );
        assert!(deep.join("a.log").is_file());
        // Below the folder nothing changes: OLS can still write and delete there.
        std::fs::write(deep.join("b.log"), "y").unwrap();
        std::fs::remove_file(deep.join("a.log")).unwrap();

        // Asking for what is already true is a no-op, not an error.
        apply_native(&dir, true).unwrap();
        apply_native(&dir, false).unwrap();
        assert!(!is_locked(&dir));
        apply_native(&dir, false).unwrap();
        assert_eq!(
            entries(&dir),
            before,
            "an unlock must restore the permissions"
        );
        std::fs::rename(&dir, &renamed).unwrap();
    }

    /// A folder whose permissions are protected from its parent (explicit entries only) must
    /// come out of a lock and an unlock exactly as it went in, apart from the one rule.
    /// Written wrongly, the write drops the protection and the folder starts inheriting from
    /// its parent, which can grant access the folder never had.
    #[cfg(windows)]
    #[test]
    fn a_protected_folder_stays_protected_and_otherwise_unchanged() {
        let base = tempfile::tempdir().unwrap();
        let dir = base.path().join("OLS");
        std::fs::create_dir_all(&dir).unwrap();
        // Entries other than the lock, with the folder's own path (first line) removed.
        let entries = |d: &Path| -> Vec<String> {
            let out = std::process::Command::new("icacls")
                .arg(d)
                .output()
                .unwrap();
            let text = String::from_utf8_lossy(&out.stdout).to_string();
            let own = d.display().to_string();
            text.lines()
                .map(|l| l.replace(&own, "").trim().to_string())
                .filter(|l| !l.is_empty() && !l.contains("DENY") && !l.starts_with("Successfully"))
                .collect()
        };
        let run = |args: &[&str]| {
            let status = std::process::Command::new("icacls")
                .arg(&dir)
                .args(args)
                .output()
                .unwrap()
                .status;
            assert!(status.success(), "icacls {args:?}");
        };
        // Turn the inherited entries into the folder's own and stop inheriting.
        run(&["/inheritance:d"]);
        let before = entries(&dir);
        assert!(
            !before.is_empty() && !before.iter().any(|l| l.contains("(I)")),
            "the folder must have explicit entries only: {before:?}"
        );

        apply_native(&dir, true).unwrap();
        assert_eq!(
            entries(&dir),
            before,
            "a lock must not change other entries"
        );
        apply_native(&dir, false).unwrap();
        assert_eq!(entries(&dir), before, "an unlock must restore them exactly");
        assert!(!is_locked(&dir));
    }

    /// The reason this is written through a handle: a folder with thousands of files must not
    /// make the change slow. `icacls` took about 8.5 s for 40,000 files, so about 3.4 s for the
    /// 8,000 here and `SetSecurityInfo` about the same; the kernel call takes milliseconds.
    #[cfg(windows)]
    #[test]
    fn locking_does_not_walk_the_folder_tree() {
        let base = tempfile::tempdir().unwrap();
        let dir = base.path().join("OLS");
        for d in 0..40 {
            let sub = dir.join("data").join(format!("d{d}"));
            std::fs::create_dir_all(&sub).unwrap();
            for f in 0..200 {
                std::fs::write(sub.join(format!("f{f}.txt")), "x").unwrap();
            }
        }
        let started = std::time::Instant::now();
        apply_native(&dir, true).unwrap();
        apply_native(&dir, false).unwrap();
        assert!(
            started.elapsed() < std::time::Duration::from_secs(1),
            "lock and unlock took {:?} for 8,000 files",
            started.elapsed()
        );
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
