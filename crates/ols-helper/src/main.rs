//! `ols-helper` — the only part of OLS that ever runs elevated (§138, §142).
//!
//! It accepts a small, *closed* set of commands and validates every argument before
//! touching anything, so a compromised or buggy caller can't turn it into a general
//! "run this as admin" tool:
//!
//!   hosts-apply <ip>=<host> [...]   replace the OLS block in the hosts file
//!   hosts-remove                    delete that block
//!   nrpt-add <.suffix> 127.0.0.1    make Windows resolve `*.suffix` through our local DNS
//!   nrpt-remove <.suffix>           undo that
//!   defender-exclude-add <path>     exclude one folder from Windows Defender's real-time scan
//!   defender-exclude-remove <path>  take that exclusion out again
//!
//! A Defender exclusion is only accepted for an existing folder on a local drive that is not
//! a system or profile folder (see `valid_exclusion_path`). Defender does not scan excluded
//! folders in real time, so malware that lands in one is not caught there.
//!
//! Resident mode (see `service.rs`): `install-service` / `uninstall-service` (run elevated,
//! once) and `service` (started by Windows) serve the same commands over a local pipe, so
//! the app stops needing an administrator prompt per change.
//!
//! Exit codes: 0 ok · 1 failed · 2 rejected arguments · 5 access denied (caller should
//! retry elevated).

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use ols_core::hosts::{apply_hosts_block, remove_hosts_block};

#[cfg(windows)]
mod service;

#[derive(Debug, PartialEq, Eq)]
pub enum HelperError {
    Rejected(String),
    AccessDenied(String),
    Failed(String),
}

impl HelperError {
    fn code(&self) -> u8 {
        match self {
            HelperError::Failed(_) => 1,
            HelperError::Rejected(_) => 2,
            HelperError::AccessDenied(_) => 5,
        }
    }
    fn message(&self) -> &str {
        match self {
            HelperError::Rejected(m) | HelperError::AccessDenied(m) | HelperError::Failed(m) => m,
        }
    }
}

fn hosts_file_path() -> PathBuf {
    let root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".to_string());
    PathBuf::from(root)
        .join("System32")
        .join("drivers")
        .join("etc")
        .join("hosts")
}

fn valid_host(host: &str) -> bool {
    ols_core::domain::validate_hostname(host).is_ok()
}

/// A hosts line may only ever point a name at loopback.
fn valid_entry(entry: &str) -> Option<(String, String)> {
    let (ip, host) = entry.split_once('=')?;
    if ip != "127.0.0.1" && ip != "::1" {
        return None;
    }
    valid_host(host).then(|| (ip.to_string(), host.to_string()))
}

/// `.test` style DNS suffix: a leading dot then a valid hostname.
fn valid_suffix(suffix: &str) -> bool {
    suffix.strip_prefix('.').is_some_and(|rest| {
        !rest.is_empty() && {
            // A single label like "test" is a legal namespace even though it isn't a hostname
            // by itself, so validate it as a label under a dummy parent.
            valid_host(&format!("{rest}.x")) && valid_host(&format!("x.{rest}"))
        }
    })
}

/// Characters that could end a quoted PowerShell string or start another command.
const EXCLUSION_BAD_CHARS: &[char] = &[
    '\'', '"', '`', '$', ';', '&', '|', '<', '>', '%', '^', '*', '?',
];

/// The folders Defender exclusions must never cover (nor anything inside the first four).
fn protected_exclusion_roots() -> (Vec<String>, Vec<String>) {
    let env = |k: &str, d: &str| std::env::var(k).unwrap_or_else(|_| d.to_string());
    let norm = |p: String| p.trim_end_matches('\\').to_lowercase();
    let drive = env("SystemDrive", "C:");
    let inside = vec![
        norm(env("SystemRoot", r"C:\Windows")),
        norm(env("ProgramFiles", r"C:\Program Files")),
        norm(env("ProgramFiles(x86)", r"C:\Program Files (x86)")),
        norm(env("ProgramData", r"C:\ProgramData")),
    ];
    let users = norm(format!(r"{drive}\Users"));
    (inside, vec![users])
}

fn strip_verbatim_prefix(p: &str) -> String {
    if let Some(rest) = p.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else if let Some(rest) = p.strip_prefix(r"\\?\") {
        rest.to_string()
    } else {
        p.to_string()
    }
}

#[cfg(windows)]
fn has_reparse_point_in_chain(path: &Path) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
    let mut cur = path;
    loop {
        if let Ok(meta) = std::fs::symlink_metadata(cur) {
            if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
                return true;
            }
        }
        match cur.parent() {
            Some(parent) if parent != cur => cur = parent,
            _ => break,
        }
    }
    false
}

#[cfg(not(windows))]
fn has_reparse_point_in_chain(_path: &Path) -> bool {
    false
}

#[cfg(windows)]
fn is_fixed_drive(drive_letter: u8) -> bool {
    const DRIVE_FIXED: u32 = 3;
    let root = [drive_letter as u16, b':' as u16, b'\\' as u16, 0u16];
    // SAFETY: valid NUL-terminated UTF-16 drive root path.
    unsafe { windows_sys::Win32::Storage::FileSystem::GetDriveTypeW(root.as_ptr()) == DRIVE_FIXED }
}

#[cfg(not(windows))]
fn is_fixed_drive(_drive_letter: u8) -> bool {
    true
}

/// True when `parts` (segments below `C:\Users\<name>\`) point inside OLS's own data folder
/// under `AppData\Roaming` or `AppData\Local` (never `AppData` or the profile root itself).
fn is_ols_appdata_path(parts: &[&str]) -> bool {
    if parts.len() < 4 || parts[1] != "appdata" {
        return false;
    }
    let scope = parts[2];
    if scope != "roaming" && scope != "local" {
        return false;
    }
    let app = parts[3];
    app == "openlocalserver" || app == "ols" || app.starts_with("com.openlocalserver.")
}

fn check_exclusion_text(p: &str) -> bool {
    let b = p.as_bytes();
    if p.len() < 4 || p.len() > 240 {
        return false;
    }
    if !(b[0].is_ascii_alphabetic() && b[1] == b':' && b[2] == b'\\') {
        return false;
    }
    if p.chars()
        .any(|c| c.is_control() || EXCLUSION_BAD_CHARS.contains(&c) || c == '/')
    {
        return false;
    }
    // `:` is only the drive separator (no alternate data streams).
    if p[2..].contains(':') {
        return false;
    }
    let trimmed = p.trim_end_matches('\\');
    if trimmed.len() <= 2 {
        return false; // a drive root
    }
    if trimmed[3..]
        .split('\\')
        .any(|c| c.is_empty() || c == "." || c == "..")
    {
        return false;
    }
    let lower = trimmed.to_lowercase();
    let (inside, equal_only) = protected_exclusion_roots();
    let at_or_in = |root: &str| lower == root || lower.starts_with(&format!("{root}\\"));
    if inside.iter().any(|r| at_or_in(r)) {
        return false;
    }
    for users in &equal_only {
        if lower == *users {
            return false;
        }
        if let Some(rest) = lower.strip_prefix(&format!("{users}\\")) {
            let parts: Vec<&str> = rest.split('\\').collect();
            // Block C:\Users\<name>, C:\Users\<name>\AppData, and any AppData path outside OLS's
            // own data folder (canonicalized and reparse-checked by `valid_exclusion_path`).
            if parts.len() == 1
                || (parts.len() >= 2 && parts[1] == "appdata" && !is_ols_appdata_path(&parts))
            {
                return false;
            }
        }
    }
    true
}

/// May `p` be added as a Defender exclusion? A local fixed-drive path to an existing non-reparse
/// folder, no characters that could break out of the PowerShell string, no `.`/`..` parts, not a
/// drive root, not inside a system folder, and not a user profile root or its `AppData` tree.
pub fn valid_exclusion_path(p: &str) -> bool {
    if !check_exclusion_text(p) {
        return false;
    }
    let raw = Path::new(p);
    if !raw.is_dir() || has_reparse_point_in_chain(raw) {
        return false;
    }
    let Ok(canon) = std::fs::canonicalize(raw) else {
        return false;
    };
    let canon_str = strip_verbatim_prefix(&canon.to_string_lossy());
    if !check_exclusion_text(&canon_str) {
        return false;
    }
    is_fixed_drive(canon_str.as_bytes()[0])
}

fn map_io(e: std::io::Error) -> HelperError {
    if e.kind() == std::io::ErrorKind::PermissionDenied {
        HelperError::AccessDenied(e.to_string())
    } else {
        HelperError::Failed(e.to_string())
    }
}

pub fn execute(args: &[String], hosts_file: &Path) -> Result<(), HelperError> {
    let Some((command, rest)) = args.split_first() else {
        return Err(HelperError::Rejected("no command given".into()));
    };
    match command.as_str() {
        "hosts-apply" => {
            let mut entries = Vec::new();
            for raw in rest {
                entries.push(valid_entry(raw).ok_or_else(|| HelperError::Rejected(format!("bad hosts entry: {raw}")))?);
            }
            let existing = std::fs::read_to_string(hosts_file).map_err(map_io)?;
            std::fs::write(hosts_file, apply_hosts_block(&existing, &entries)).map_err(map_io)
        }
        "hosts-remove" => {
            if !rest.is_empty() {
                return Err(HelperError::Rejected("hosts-remove takes no arguments".into()));
            }
            let existing = std::fs::read_to_string(hosts_file).map_err(map_io)?;
            std::fs::write(hosts_file, remove_hosts_block(&existing)).map_err(map_io)
        }
        "nrpt-add" => match rest {
            [suffix, ns] if valid_suffix(suffix) && ns == "127.0.0.1" => powershell(&format!(
                "Get-DnsClientNrptRule | Where-Object {{ $_.Comment -eq 'OpenLocalServer' -and $_.Namespace -contains '{suffix}' }} | Remove-DnsClientNrptRule -Force; \
                 Add-DnsClientNrptRule -Namespace '{suffix}' -NameServers '{ns}' -Comment 'OpenLocalServer'"
            )),
            _ => Err(HelperError::Rejected("usage: nrpt-add .suffix 127.0.0.1".into())),
        },
        "nrpt-remove" => match rest {
            [suffix] if valid_suffix(suffix) => powershell(&format!(
                "Get-DnsClientNrptRule | Where-Object {{ $_.Comment -eq 'OpenLocalServer' -and $_.Namespace -contains '{suffix}' }} | Remove-DnsClientNrptRule -Force"
            )),
            _ => Err(HelperError::Rejected("usage: nrpt-remove .suffix".into())),
        },
        "defender-exclude-add" => match rest {
            [path] if valid_exclusion_path(path) => {
                powershell(&format!("Add-MpPreference -ExclusionPath '{path}'"))
            }
            _ => Err(HelperError::Rejected(
                "usage: defender-exclude-add <existing folder on a local drive, not a system or profile folder>".into(),
            )),
        },
        "defender-exclude-remove" => match rest {
            [path] if valid_exclusion_path(path) => {
                powershell(&format!("Remove-MpPreference -ExclusionPath '{path}'"))
            }
            _ => Err(HelperError::Rejected(
                "usage: defender-exclude-remove <folder>".into(),
            )),
        },
        other => Err(HelperError::Rejected(format!("unknown command: {other}"))),
    }
}

fn powershell(script: &str) -> Result<(), HelperError> {
    let mut cmd = std::process::Command::new(ols_core::exec::powershell_path());
    cmd.args(["-NoProfile", "-NonInteractive", "-Command", script]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let output = cmd
        .output()
        .map_err(|e| HelperError::Failed(e.to_string()))?;
    if output.status.success() {
        Ok(())
    } else {
        Err(HelperError::Failed(
            String::from_utf8_lossy(&output.stderr).trim().to_string(),
        ))
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    #[cfg(windows)]
    {
        let allow_sid = args
            .windows(2)
            .find_map(|w| (w[0] == "--allow-sid").then(|| w[1].as_str()));
        let resident = match args.first().map(String::as_str) {
            Some("service") => Some(service::run()),
            Some("install-service") => Some(service::install(allow_sid)),
            Some("uninstall-service") => Some(service::uninstall()),
            Some("version") => {
                println!("{}", ols_core::elevate::ADMIN_HELPER_VERSION);
                Some(Ok(()))
            }
            _ => None,
        };
        if let Some(result) = resident {
            return match result {
                Ok(()) => ExitCode::SUCCESS,
                Err(e) => {
                    eprintln!("{e}");
                    // Installing needs elevation; report it the same way as a hosts write.
                    ExitCode::from(
                        if e.contains("Access is denied") || e.contains("os error 5") {
                            5
                        } else {
                            1
                        },
                    )
                }
            };
        }
    }
    match execute(&args, &hosts_file_path()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{}", e.message());
            ExitCode::from(e.code())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    fn hosts_in_temp(content: &str) -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("hosts");
        std::fs::write(&path, content).unwrap();
        (dir, path)
    }

    #[test]
    fn hosts_apply_writes_only_the_managed_block() {
        let (_dir, path) = hosts_in_temp("127.0.0.1 localhost\n");
        execute(
            &args(&[
                "hosts-apply",
                "127.0.0.1=shop.test",
                "127.0.0.1=api.shop.test",
            ]),
            &path,
        )
        .unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("127.0.0.1 localhost"));
        assert!(text.contains("127.0.0.1 shop.test"));
        assert!(text.contains("127.0.0.1 api.shop.test"));

        execute(&args(&["hosts-remove"]), &path).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("127.0.0.1 localhost"));
        assert!(!text.contains("shop.test"));
    }

    #[test]
    fn defender_exclusions_reject_anything_that_could_hijack_the_command() {
        let (_dir, path) = hosts_in_temp("");
        for bad in [
            "C:\\x'; calc; '",
            "C:\\x$(calc)",
            "C:\\x\\..\\Windows",
            "\\\\server\\share",
            "\\\\?\\C:\\x",
            "C:\\",
            "C:",
            "C:\\Windows\\Temp",
            "C:\\Windows",
            "C:\\Program Files\\x",
            "C:\\ProgramData\\x",
            "C:\\Users",
            "C:\\Users\\bob",
            "C:\\Users\\bob\\AppData",
            "C:\\x`whoami",
            "C:\\x&calc",
            "C:\\x\\file.txt:stream",
            "relative\\path",
            "",
        ] {
            assert!(!valid_exclusion_path(bad), "{bad:?} must be refused");
            for cmd in ["defender-exclude-add", "defender-exclude-remove"] {
                assert!(
                    matches!(
                        execute(&args(&[cmd, bad]), &path),
                        Err(HelperError::Rejected(_))
                    ),
                    "{cmd} {bad:?}"
                );
            }
        }
        // Wrong argument counts are rejected too.
        assert!(matches!(
            execute(&args(&["defender-exclude-add"]), &path),
            Err(HelperError::Rejected(_))
        ));
        assert!(matches!(
            execute(&args(&["defender-exclude-add", "C:\\a", "C:\\b"]), &path),
            Err(HelperError::Rejected(_))
        ));
    }

    #[test]
    fn defender_exclusions_accept_an_ordinary_existing_folder() {
        let dir = std::env::temp_dir().join(format!("ols-excl-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.display().to_string();
        // Temp under AppData\Local\Temp is NOT OLS's data folder and must be refused.
        let lower = p.to_lowercase();
        let ok = valid_exclusion_path(&p);
        let _ = std::fs::remove_dir_all(&dir);
        if lower.contains("\\appdata\\") {
            assert!(!ok, "{p} under AppData outside OLS data must be refused");
        } else {
            assert!(ok, "{p} should be accepted");
        }
        assert!(
            !valid_exclusion_path(&p),
            "a folder that does not exist is refused"
        );
        // Check pure AppData policy: OLS's own data folder allowed, other apps refused.
        let user = std::env::var("USERNAME").unwrap_or_else(|_| "alice".into());
        let drive = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
        assert!(check_exclusion_text(&format!(
            r"{drive}\Users\{user}\AppData\Roaming\OpenLocalServer"
        )));
        assert!(check_exclusion_text(&format!(
            r"{drive}\Users\{user}\AppData\Local\OpenLocalServer\data"
        )));
        assert!(!check_exclusion_text(&format!(
            r"{drive}\Users\{user}\AppData"
        )));
        assert!(!check_exclusion_text(&format!(
            r"{drive}\Users\{user}\AppData\Roaming"
        )));
        assert!(!check_exclusion_text(&format!(
            r"{drive}\Users\{user}\AppData\Roaming\OtherApp"
        )));
    }

    #[test]
    fn rejects_entries_that_could_hijack_real_sites() {
        let (_dir, path) = hosts_in_temp("");
        // Pointing a name at anything but loopback would let a caller redirect real traffic.
        assert!(matches!(
            execute(&args(&["hosts-apply", "6.6.6.6=bank.test"]), &path),
            Err(HelperError::Rejected(_))
        ));
        assert!(matches!(
            execute(
                &args(&["hosts-apply", "127.0.0.1=evil.test\n1.2.3.4 x"]),
                &path
            ),
            Err(HelperError::Rejected(_))
        ));
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "",
            "a rejected command must not write"
        );
    }

    #[test]
    fn rejects_unknown_commands_and_bad_nrpt_arguments() {
        let (_dir, path) = hosts_in_temp("");
        assert!(matches!(
            execute(&args(&["format-c"]), &path),
            Err(HelperError::Rejected(_))
        ));
        assert!(matches!(
            execute(&args(&["nrpt-add", ".test", "8.8.8.8"]), &path),
            Err(HelperError::Rejected(_))
        ));
        assert!(matches!(
            execute(&args(&["nrpt-add", "test'; calc; '", "127.0.0.1"]), &path),
            Err(HelperError::Rejected(_))
        ));
        assert!(matches!(execute(&[], &path), Err(HelperError::Rejected(_))));
    }

    #[test]
    fn suffix_validation() {
        assert!(valid_suffix(".test"));
        assert!(valid_suffix(".shop.test"));
        assert!(!valid_suffix("test"));
        assert!(!valid_suffix("."));
        assert!(!valid_suffix(".te st"));
        assert!(!valid_suffix(".test'"));
    }
}
