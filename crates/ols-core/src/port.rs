//! Port Manager (§109 — Stage 2). Reports what owns a port instead of guessing; never
//! kills anything (§75 — conflict detection must propose, not act).

use std::collections::HashMap;
use std::net::{SocketAddr, TcpListener};
use std::path::Path;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::paths::AppPaths;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum PortStatus {
    Free,
    InUse {
        pid: Option<u32>,
        process_name: Option<String>,
    },
}

/// Detailed conflict inspection used by the port-conflict dialog.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PortConflictInfo {
    pub port: u16,
    pub status: PortStatus,
    pub pid: Option<u32>,
    pub process_name: Option<String>,
    pub owner_user: Option<String>,
    pub held_by_other_ols_user: bool,
    #[serde(default)]
    pub held_by_other_user: bool,
    #[serde(default)]
    pub held_by_own_ols_orphan: bool,
    pub can_free_port: bool,
    pub message: String,
    pub next_available_port: Option<u16>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ActivePortEntry {
    pid: u32,
    user: String,
    service: String,
}

type PortCache = Mutex<HashMap<u16, (Instant, Option<u32>, Option<String>)>>;

fn port_cache() -> &'static PortCache {
    static CACHE: OnceLock<PortCache> = OnceLock::new();
    CACHE.get_or_init(Default::default)
}

pub fn invalidate_port_cache(port: u16) {
    port_cache().lock().unwrap().remove(&port);
}

pub fn other_ols_user_message(port: u16) -> String {
    format!("Port {port} is in use by OpenLocalServer in another user's account on this device.")
}

fn active_ports_file(paths: &AppPaths) -> std::path::PathBuf {
    paths.data_dir().join("active-ports.json")
}

fn load_active_ports(paths: &AppPaths) -> HashMap<u16, ActivePortEntry> {
    let Ok(raw) = std::fs::read_to_string(active_ports_file(paths)) else {
        return HashMap::new();
    };
    serde_json::from_str(&raw).unwrap_or_default()
}

fn save_active_ports(paths: &AppPaths, map: &HashMap<u16, ActivePortEntry>) {
    let file = active_ports_file(paths);
    if let Some(parent) = file.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(json) = serde_json::to_string_pretty(map) {
        let _ = std::fs::write(file, json);
    }
}

/// Best-effort record that this OLS instance (and OS user) bound `port`.
/// Lets a second Windows account identify an OLS-owned port even when Windows denies `OpenProcess`.
pub fn record_active_port(paths: &AppPaths, port: u16, pid: u32, service: &str) {
    let Some(user) = crate::domain::store::current_os_user() else {
        return;
    };
    let mut map = load_active_ports(paths);
    map.insert(
        port,
        ActivePortEntry {
            pid,
            user,
            service: service.to_string(),
        },
    );
    save_active_ports(paths, &map);
}

pub fn clear_active_port(paths: &AppPaths, port: u16) {
    let mut map = load_active_ports(paths);
    let current_user = crate::domain::store::current_os_user();
    if let Some(entry) = map.get(&port) {
        if let Some(me) = current_user.as_deref() {
            if !entry.user.eq_ignore_ascii_case(me) {
                return;
            }
        }
    }
    if map.remove(&port).is_some() {
        save_active_ports(paths, &map);
    }
}

fn is_protected_ols_process(name: Option<&str>) -> bool {
    let Some(n) = name else { return false };
    let lower = n.trim().to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "ols.exe" | "ols-helper.exe" | "ols-vm.exe" | "ols-mcp.exe" | "olsc.exe" | "system"
    )
}

fn is_ols_managed_binary_name(name: Option<&str>) -> bool {
    let Some(n) = name else { return false };
    let lower = n.trim().to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "httpd.exe"
            | "nginx.exe"
            | "caddy.exe"
            | "mariadbd.exe"
            | "mysqld.exe"
            | "postgres.exe"
            | "mongod.exe"
            | "redis-server.exe"
            | "memcached.exe"
            | "mailpit.exe"
            | "php-cgi.exe"
            | "ols.exe"
    )
}

fn path_is_inside_ols(exe: &Path, paths: &AppPaths) -> bool {
    let exe_norm = exe
        .to_string_lossy()
        .replace('/', "\\")
        .to_ascii_lowercase();
    let mut roots = vec![paths.runtimes_dir(), paths.services_dir(), paths.data_dir()];
    if let Ok(me) = std::env::current_exe() {
        if let Some(dir) = me.parent() {
            roots.push(dir.to_path_buf());
        }
    }
    roots.into_iter().any(|r| {
        let prefix = r
            .to_string_lossy()
            .replace('/', "\\")
            .trim_end_matches('\\')
            .to_ascii_lowercase();
        !prefix.is_empty() && exe_norm.starts_with(&prefix)
    })
}

/// Finds the next available TCP port strictly above `preferred` (e.g. `80` → `81`).
pub fn next_available_port(preferred: u16) -> Option<u16> {
    next_available_port_excluding(preferred, &[])
}

/// Finds the next available TCP port strictly above `preferred`, skipping `exclude`.
pub fn next_available_port_excluding(preferred: u16, exclude: &[u16]) -> Option<u16> {
    let start = preferred.saturating_add(1).max(1);
    (start..=u16::MAX).find(|&p| !exclude.contains(&p) && port_is_free(p))
}

/// Inspects `port` and classifies whether it is held by another app or by OpenLocalServer
/// running under another Windows user account on this device.
pub fn inspect_port_conflict(port: u16, paths: &AppPaths) -> PortConflictInfo {
    let status = check_port(port);
    let PortStatus::InUse { pid, process_name } = status.clone() else {
        return PortConflictInfo {
            port,
            status: PortStatus::Free,
            pid: None,
            process_name: None,
            owner_user: None,
            held_by_other_ols_user: false,
            held_by_other_user: false,
            held_by_own_ols_orphan: false,
            can_free_port: false,
            message: format!("Port {port} is free."),
            next_available_port: None,
        };
    };

    let current_user = crate::domain::store::current_os_user();
    let exe_path = pid.and_then(process_exe_path);
    let parent_pid = pid.and_then(process_parent_pid);
    let active_entry = load_active_ports(paths).remove(&port);
    let owner_user = pid
        .and_then(process_owner)
        .or_else(|| parent_pid.and_then(process_owner))
        .or_else(|| active_entry.as_ref().map(|e| e.user.clone()));

    let owned_by_other_user = match (owner_user.as_deref(), current_user.as_deref()) {
        (Some(owner), Some(me)) => !owner.eq_ignore_ascii_case(me),
        _ => false,
    };

    let recorded_by_other_user = active_entry.as_ref().is_some_and(|e| {
        let user_differs = current_user
            .as_deref()
            .is_some_and(|me| !e.user.eq_ignore_ascii_case(me));
        let pid_matches = pid.is_none_or(|p| p == e.pid || parent_pid == Some(e.pid));
        user_differs && pid_matches
    });

    let exe_is_ols = exe_path
        .as_deref()
        .is_some_and(|exe| path_is_inside_ols(exe, paths))
        && is_ols_managed_binary_name(process_name.as_deref());

    let held_by_other_ols_user = recorded_by_other_user || (exe_is_ols && owned_by_other_user);
    let owned_by_same_user = match (owner_user.as_deref(), current_user.as_deref()) {
        (Some(owner), Some(me)) => owner.eq_ignore_ascii_case(me),
        _ => false,
    };
    let held_by_other_user = held_by_other_ols_user || owned_by_other_user;
    let held_by_own_ols_orphan = exe_is_ols
        && !held_by_other_user
        && owned_by_same_user
        && !is_protected_ols_process(process_name.as_deref())
        && pid.is_some_and(|p| p > 4 && p != std::process::id());

    let holder = match (&process_name, pid) {
        (Some(name), Some(p)) => format!("{name} (PID {p})"),
        (Some(name), None) => name.clone(),
        (None, Some(p)) => format!("PID {p}"),
        (None, None) => "another program".to_string(),
    };

    let (can_free_port, message) = if held_by_other_ols_user {
        (false, other_ols_user_message(port))
    } else if held_by_other_user {
        (
            false,
            format!("Port {port} is in use by {holder} in another user's account on this device."),
        )
    } else {
        // Fail closed: only allow Free port when we positively know the process belongs to
        // the current Windows user account (never allow closing another user's or unknown/SYSTEM app).
        let can_kill = owned_by_same_user
            && pid.is_some_and(|p| p > 4)
            && !is_protected_ols_process(process_name.as_deref());
        (can_kill, format!("Port {port} is in use by {holder}."))
    };

    PortConflictInfo {
        port,
        status,
        pid,
        process_name,
        owner_user,
        held_by_other_ols_user,
        held_by_other_user,
        held_by_own_ols_orphan,
        can_free_port,
        message,
        next_available_port: next_available_port(port),
    }
}

/// Closes an orphaned OLS-managed runtime process left behind by a bad exit under the
/// **same** Windows user account — without a UAC prompt or conflict dialog.
///
/// Returns `Ok(true)` if an own orphan was stopped and the port is now free; `Ok(false)`
/// if the port is held by another app or another user's OLS (caller shows the normal dialog).
pub fn try_reap_own_ols_orphan(port: u16, paths: &AppPaths) -> Result<bool, String> {
    invalidate_port_cache(port);
    let info = inspect_port_conflict(port, paths);
    if !info.held_by_own_ols_orphan {
        return Ok(false);
    }
    let Some(pid) = info.pid else {
        return Ok(false);
    };
    let target_pid = resolve_kill_root_pid(pid);
    #[cfg(windows)]
    {
        let mut cmd =
            std::process::Command::new(crate::exec::windows_system_dir().join("taskkill.exe"));
        cmd.args(["/F", "/T", "/PID", &target_pid.to_string()]);
        crate::exec::hide_window(&mut cmd);
        let Ok(output) = cmd.output() else {
            return Ok(false);
        };
        if !output.status.success() {
            return Ok(false);
        }
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline && !port_is_free(port) {
            std::thread::sleep(Duration::from_millis(100));
        }
        invalidate_port_cache(port);
        if port_is_free(port) {
            clear_active_port(paths, port);
            tracing::info!(
                port,
                pid,
                target_pid,
                process = ?info.process_name,
                "automatically closed orphaned OLS process owned by current user"
            );
            return Ok(true);
        }
        Ok(false)
    }
    #[cfg(not(windows))]
    {
        let _ = (pid, target_pid);
        Ok(false)
    }
}

/// Closes the process holding `port` via an elevated (UAC) `taskkill` call.
///
/// Refuses unconditionally — even for administrators — when the port is held by
/// OpenLocalServer under another user's account on this device.
pub fn free_port(port: u16, paths: &AppPaths) -> Result<(), String> {
    invalidate_port_cache(port);
    let info = inspect_port_conflict(port, paths);
    if matches!(info.status, PortStatus::Free) {
        return Ok(());
    }
    if info.held_by_other_ols_user {
        return Err(other_ols_user_message(port));
    }
    if info.held_by_other_user {
        return Err(info.message);
    }
    if !info.can_free_port {
        return Err(format!(
            "Port {port} cannot be freed automatically ({}). Use the next available port instead.",
            info.message
        ));
    }
    let pid = info.pid.ok_or_else(|| {
        format!("Could not identify the process using port {port}. Use the next available port instead.")
    })?;
    let target_pid = resolve_kill_root_pid(pid);

    #[cfg(windows)]
    {
        let taskkill = crate::exec::windows_system_dir().join("taskkill.exe");
        let args = vec![
            "/F".to_string(),
            "/T".to_string(),
            "/PID".to_string(),
            target_pid.to_string(),
        ];
        // Always elevate via UAC (`runas`) so closing another app requires explicit admin approval.
        // If elevation is cancelled or fails, the process is left running and the error is returned.
        crate::elevate::run_elevated_command(&taskkill, &args)?;
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            if port_is_free(port) {
                // Re-check after a short settle so a respawning worker cannot pass a transient gap.
                std::thread::sleep(Duration::from_millis(150));
                if port_is_free(port) {
                    invalidate_port_cache(port);
                    return Ok(());
                }
            } else {
                std::thread::sleep(Duration::from_millis(100));
            }
        }
        invalidate_port_cache(port);
        if port_is_free(port) {
            Ok(())
        } else {
            Err(format!(
                "Port {port} is still in use after attempting to close PID {target_pid}."
            ))
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (pid, target_pid);
        Err("Freeing ports via UAC elevation is only implemented on Windows.".into())
    }
}

fn normalize_exe_path(path: &Path) -> String {
    path.to_string_lossy()
        .replace('/', "\\")
        .to_ascii_lowercase()
}

fn same_executable_and_owner(
    child_exe: &str,
    child_owner: Option<&str>,
    parent_exe: &Path,
    parent_owner: Option<&str>,
) -> bool {
    if normalize_exe_path(parent_exe) != child_exe {
        return false;
    }
    match (child_owner, parent_owner) {
        (Some(co), Some(po)) => co.eq_ignore_ascii_case(po),
        _ => true,
    }
}

/// Walks up the parent process chain while the parent runs the exact same executable
/// (e.g. Nginx master -> worker or Apache monitor -> child), so `taskkill /F /T` stops
/// the master process too instead of letting it immediately respawn a new worker.
fn resolve_kill_root_pid(pid: u32) -> u32 {
    let Some(target_exe) = process_exe_path(pid) else {
        return pid;
    };
    let target_exe_norm = normalize_exe_path(&target_exe);
    let target_owner = process_owner(pid);
    let self_pid = std::process::id();

    let mut curr = pid;
    let mut visited = std::collections::HashSet::from([pid]);
    for _ in 0..8 {
        let Some(parent) = process_parent_pid(curr) else {
            break;
        };
        if parent <= 4 || parent == self_pid || !visited.insert(parent) {
            break;
        }
        let Some(parent_exe) = process_exe_path(parent) else {
            break;
        };
        let parent_owner = process_owner(parent);
        if !same_executable_and_owner(
            &target_exe_norm,
            target_owner.as_deref(),
            &parent_exe,
            parent_owner.as_deref(),
        ) {
            break;
        }
        curr = parent;
    }
    curr
}

fn process_parent_pid(pid: u32) -> Option<u32> {
    if pid == 0 {
        return None;
    }
    use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};
    let mut sys = System::new();
    let target = Pid::from_u32(pid);
    sys.refresh_processes_specifics(
        ProcessesToUpdate::Some(&[target]),
        false,
        ProcessRefreshKind::nothing(),
    );
    sys.process(target)
        .and_then(|p| p.parent())
        .map(|pp| pp.as_u32())
}

#[cfg(windows)]
fn process_owner(pid: u32) -> Option<String> {
    if pid == 0 {
        return None;
    }
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::Security::{
        GetTokenInformation, LookupAccountSidW, TokenUser, PSID, TOKEN_QUERY, TOKEN_USER,
    };
    use windows_sys::Win32::System::Threading::{
        OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    unsafe {
        let proc_h: HANDLE = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if proc_h.is_null() {
            return None;
        }
        let mut token: HANDLE = std::ptr::null_mut();
        let ok = OpenProcessToken(proc_h, TOKEN_QUERY, &mut token);
        CloseHandle(proc_h);
        if ok == 0 {
            return None;
        }
        let mut needed: u32 = 0;
        GetTokenInformation(token, TokenUser, std::ptr::null_mut(), 0, &mut needed);
        if needed == 0 {
            CloseHandle(token);
            return None;
        }
        let mut buf = vec![0u8; needed as usize];
        let ok = GetTokenInformation(
            token,
            TokenUser,
            buf.as_mut_ptr().cast(),
            needed,
            &mut needed,
        );
        CloseHandle(token);
        if ok == 0 {
            return None;
        }
        let sid: PSID = (*(buf.as_ptr() as *const TOKEN_USER)).User.Sid;
        let mut name_len: u32 = 0;
        let mut domain_len: u32 = 0;
        let mut sid_use: i32 = 0;
        LookupAccountSidW(
            std::ptr::null(),
            sid,
            std::ptr::null_mut(),
            &mut name_len,
            std::ptr::null_mut(),
            &mut domain_len,
            &mut sid_use,
        );
        if name_len == 0 {
            return None;
        }
        let mut name_buf = vec![0u16; name_len as usize];
        let mut domain_buf = vec![0u16; domain_len.max(1) as usize];
        let ok = LookupAccountSidW(
            std::ptr::null(),
            sid,
            name_buf.as_mut_ptr(),
            &mut name_len,
            domain_buf.as_mut_ptr(),
            &mut domain_len,
            &mut sid_use,
        );
        if ok == 0 {
            return None;
        }
        let name = String::from_utf16_lossy(&name_buf[..name_len as usize])
            .trim()
            .to_string();
        if name.is_empty() {
            None
        } else {
            Some(name)
        }
    }
}

#[cfg(not(windows))]
fn process_owner(_pid: u32) -> Option<String> {
    None
}

#[cfg(windows)]
fn process_exe_path(pid: u32) -> Option<std::path::PathBuf> {
    if pid == 0 {
        return None;
    }
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    unsafe {
        let proc_h: HANDLE = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if proc_h.is_null() {
            return None;
        }
        let mut buf = vec![0u16; 1024];
        let mut len: u32 = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(proc_h, 0, buf.as_mut_ptr(), &mut len);
        CloseHandle(proc_h);
        if ok == 0 || len == 0 {
            return None;
        }
        Some(std::path::PathBuf::from(String::from_utf16_lossy(
            &buf[..len as usize],
        )))
    }
}

#[cfg(not(windows))]
fn process_exe_path(_pid: u32) -> Option<std::path::PathBuf> {
    None
}

/// Cheap free/in-use test: tests both wildcard (0.0.0.0) and loopback (127.0.0.1).
/// On Windows, if a service (e.g. Nginx, Apache) binds to 0.0.0.0:port, Winsock
/// still allows another socket to bind to 127.0.0.1:port. Conversely, if a service
/// (e.g. MariaDB) binds specifically to 127.0.0.1:port, binding to 0.0.0.0:port can
/// succeed while 127.0.0.1 fails. Both addresses must be bindable for the port to be free.
pub fn port_is_free(port: u16) -> bool {
    let any_free = TcpListener::bind(SocketAddr::from(([0, 0, 0, 0], port))).is_ok();
    let loop_free = TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], port))).is_ok();
    any_free && loop_free
}

/// Check whether `port` is free. If it's busy, best-effort identify the
/// owning process (Windows: parse `netstat -ano` / `Get-NetTCPConnection` + `tasklist`)
/// so the UI can show the process name and PID (e.g. "nginx.exe (PID 27272)")
/// instead of a bare failure or false "Free".
pub fn check_port(port: u16) -> PortStatus {
    if port_is_free(port) {
        return PortStatus::Free;
    }

    // netstat + tasklist cost ~0.5s and the UI polls this; owners rarely change, so cache.
    let cache = port_cache();
    if let Some((at, pid, name)) = cache.lock().unwrap().get(&port) {
        if at.elapsed() < Duration::from_secs(5) {
            return PortStatus::InUse {
                pid: *pid,
                process_name: name.clone(),
            };
        }
    }
    let (pid, process_name) = resolve_in_use_owner(port);
    let process_name = process_name
        .or_else(|| excluded_range_reason(port))
        .or_else(|| known_port_hint(port));
    cache
        .lock()
        .unwrap()
        .insert(port, (Instant::now(), pid, process_name.clone()));
    PortStatus::InUse { pid, process_name }
}

#[cfg(windows)]
fn resolve_in_use_owner(port: u16) -> (Option<u32>, Option<String>) {
    // 1) Fast path: netstat
    if let Some(pid) = find_owning_pid_netstat(port) {
        if pid > 0 {
            if let Some(name) = find_process_name(pid) {
                if !name.eq_ignore_ascii_case("System Idle Process") {
                    return (Some(pid), Some(name));
                }
            }
        }
    }

    // 2) PowerShell Get-NetTCPConnection fallback: handles state 0, dual-stack, or sockets where netstat misses/reports PID 0
    if let Some((pid, name)) = find_owner_powershell(port) {
        if pid > 0 && !name.eq_ignore_ascii_case("System Idle Process") {
            let exe_name = if name.ends_with(".exe") {
                name
            } else {
                format!("{name}.exe")
            };
            return (Some(pid), Some(exe_name));
        }
    }

    (None, None)
}

#[cfg(not(windows))]
fn resolve_in_use_owner(_port: u16) -> (Option<u32>, Option<String>) {
    (None, None)
}

#[cfg(windows)]
fn find_owning_pid_netstat(port: u16) -> Option<u32> {
    let mut cmd = std::process::Command::new(crate::exec::windows_system_dir().join("netstat.exe"));
    cmd.args(["-ano"]);
    crate::exec::hide_window(&mut cmd);
    let output = cmd.output().ok()?;
    let text = String::from_utf8_lossy(&output.stdout);
    let needle = format!(":{port}");

    let mut fallback: Option<u32> = None;
    for line in text.lines() {
        let cols: Vec<&str> = line.split_whitespace().collect();
        // Expected shape: Proto  Local Address  Foreign Address  State  PID.
        // State text is localized ("LISTENING" vs "ABHÖREN"), so prefer a
        // LISTENING row but accept any 5-column TCP row: TIME_WAIT rows have
        // no PID column and are skipped by the length check below.
        if cols.len() < 5 {
            continue;
        }
        if cols[0] != "TCP" {
            continue;
        }
        if !cols[1].ends_with(&needle) {
            continue;
        }
        let state_listening = cols[3] == "LISTENING";
        if let Ok(pid) = cols[cols.len() - 1].parse::<u32>() {
            // PID 0 is System Idle Process (assigned by Windows to closed/TIME_WAIT entries).
            // Never treat PID 0 as the owning process of a port.
            if pid == 0 {
                continue;
            }
            if state_listening {
                return Some(pid);
            }
            // Localized state or non-LISTENING holder: remember, keep looking
            // for an explicit LISTENING row first.
            fallback = Some(pid);
        }
    }
    fallback
}

#[cfg(windows)]
fn find_owner_powershell(port: u16) -> Option<(u32, String)> {
    let mut cmd = std::process::Command::new(crate::exec::powershell_path());
    cmd.args([
        "-NoProfile",
        "-NonInteractive",
        "-Command",
        &format!(
            "Get-NetTCPConnection -LocalPort {port} -ErrorAction SilentlyContinue | Where-Object {{ $_.OwningProcess -gt 0 }} | ForEach-Object {{ $p = Get-Process -Id $_.OwningProcess -ErrorAction SilentlyContinue; if ($p) {{ \"$($p.Id)|$($p.ProcessName)\" }} }} | Select-Object -First 1"
        ),
    ]);
    crate::exec::hide_window(&mut cmd);
    let output = cmd.output().ok()?;
    let text = String::from_utf8_lossy(&output.stdout);
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }
    let mut parts = trimmed.splitn(2, '|');
    let pid = parts
        .next()?
        .trim()
        .parse::<u32>()
        .ok()
        .filter(|&p| p > 0)?;
    let name = parts.next()?.trim().to_string();
    if name.is_empty() || name.eq_ignore_ascii_case("System Idle Process") {
        None
    } else {
        Some((pid, name))
    }
}

fn known_port_hint(port: u16) -> Option<String> {
    match port {
        80 => Some("HTTP Web Server (port 80)".to_string()),
        443 => Some("HTTPS Web Server (port 443)".to_string()),
        3306 => Some("MySQL / MariaDB (standard port 3306)".to_string()),
        3307 => Some("MySQL (OLS default port 3307)".to_string()),
        5432 => Some("PostgreSQL (standard port 5432)".to_string()),
        6379 => Some("Redis (standard port 6379)".to_string()),
        8025 => Some("Mailpit Web UI (port 8025)".to_string()),
        1025 => Some("Mailpit SMTP (port 1025)".to_string()),
        11211 => Some("Memcached (standard port 11211)".to_string()),
        27017 => Some("MongoDB (standard port 27017)".to_string()),
        _ => None,
    }
}

/// Port binds fail with nobody listening when Windows reserves the range
/// (Hyper-V / Docker / WSL exclude blocks via `netsh interface ipv4 show
/// excludedportrange`). Name that so the UI proposes the real fix instead of
/// a ghost holder. Best-effort: any parse failure means "not excluded".
#[cfg(windows)]
fn excluded_range_reason(port: u16) -> Option<String> {
    let mut cmd = std::process::Command::new(crate::exec::windows_system_dir().join("netsh.exe"));
    cmd.args([
        "interface",
        "ipv4",
        "show",
        "excludedportrange",
        "protocol=tcp",
    ]);
    crate::exec::hide_window(&mut cmd);
    let output = cmd.output().ok()?;
    let text = String::from_utf8_lossy(&output.stdout);
    // Header lines are localized; only rows with two integers matter.
    for line in text.lines() {
        let nums: Vec<u16> = line
            .split(|c: char| !(c.is_ascii_digit()))
            .filter(|s| !s.is_empty())
            .filter_map(|s| s.parse().ok())
            .collect();
        if nums.len() == 2 && port >= nums[0] && port <= nums[1] {
            return Some("Windows excluded port range (Hyper-V/Docker)".to_string());
        }
    }
    None
}

#[cfg(not(windows))]
fn excluded_range_reason(_port: u16) -> Option<String> {
    None
}

#[cfg(windows)]
fn find_process_name(pid: u32) -> Option<String> {
    if pid == 0 {
        return None;
    }
    let mut cmd =
        std::process::Command::new(crate::exec::windows_system_dir().join("tasklist.exe"));
    cmd.args(["/FI", &format!("PID eq {pid}"), "/FO", "CSV", "/NH"]);
    crate::exec::hide_window(&mut cmd);
    let output = cmd.output().ok()?;
    let text = String::from_utf8_lossy(&output.stdout);
    let trimmed = text.trim();
    // Race: netstat saw a PID that exited before tasklist ran. tasklist then
    // prints "INFO: No tasks are running..." — never surface that as a name.
    if trimmed.is_empty() || trimmed.starts_with("INFO:") {
        return None;
    }
    // CSV line: "name.exe","1234","Console","1","12,345 K"
    let first_field = trimmed.split(',').next()?;
    let name = first_field.trim_matches('"').trim();
    if name.is_empty()
        || name.starts_with("INFO:")
        || name.eq_ignore_ascii_case("System Idle Process")
    {
        None
    } else {
        Some(name.to_string())
    }
}

#[cfg(not(windows))]
fn find_process_name(_pid: u32) -> Option<String> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_free_on_an_unused_high_port() {
        // Another parallel test can claim the port after the probe is released, so try a
        // fresh OS-assigned port when that race occurs.
        let mut last_status = None;
        for _ in 0..8 {
            let probe = TcpListener::bind(("127.0.0.1", 0)).unwrap();
            let port = probe.local_addr().unwrap().port();
            drop(probe);

            let status = check_port(port);
            if matches!(status, PortStatus::Free) {
                return;
            }
            last_status = Some(status);
        }
        panic!("expected a free OS-assigned port after 8 attempts, last status: {last_status:?}");
    }

    #[test]
    fn reports_in_use_while_a_listener_holds_the_port() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();

        match check_port(port) {
            PortStatus::InUse { .. } => {}
            other => panic!("expected InUse, got {other:?}"),
        }
        drop(listener);
    }

    #[cfg(windows)]
    #[test]
    fn identifies_the_current_process_as_the_owner() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let _conn = std::net::TcpStream::connect(("127.0.0.1", port)).ok();

        let status = check_port(port);
        drop(_conn);
        drop(listener);

        match status {
            PortStatus::InUse { pid: Some(pid), .. } => {
                assert_eq!(pid, std::process::id());
            }
            other => panic!("expected InUse with our own PID, got {other:?}"),
        }
    }

    #[test]
    fn other_ols_user_conflict_uses_exact_message_and_refuses_free_port() {
        let home = crate::test_support::isolated_home();
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let mut map = HashMap::new();
        map.insert(
            port,
            ActivePortEntry {
                pid: std::process::id(),
                user: "other-different-account-xyz".to_string(),
                service: "apache".to_string(),
            },
        );
        save_active_ports(&home.paths, &map);

        let info = inspect_port_conflict(port, &home.paths);
        assert!(info.held_by_other_ols_user);
        assert!(info.held_by_other_user);
        assert!(!info.can_free_port);
        assert_eq!(
            info.message,
            format!("Port {port} is in use by OpenLocalServer in another user's account on this device.")
        );
        assert!(info.next_available_port.is_some());

        let err = free_port(port, &home.paths).unwrap_err();
        assert_eq!(
            err,
            format!("Port {port} is in use by OpenLocalServer in another user's account on this device.")
        );
        drop(listener);
    }

    #[test]
    fn next_available_port_returns_free_port_above_preferred() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let busy = listener.local_addr().unwrap().port();
        let next = next_available_port(busy).expect("should find a free port");
        assert!(next > busy);
        assert!(port_is_free(next));
        drop(listener);
    }

    #[test]
    fn clear_active_port_preserves_other_users_entry() {
        let home = crate::test_support::isolated_home();
        let port = 49123;
        let mut map = HashMap::new();
        map.insert(
            port,
            ActivePortEntry {
                pid: 4242,
                user: "other-different-account-xyz".to_string(),
                service: "nginx".to_string(),
            },
        );
        save_active_ports(&home.paths, &map);

        clear_active_port(&home.paths, port);
        let after = load_active_ports(&home.paths);
        assert_eq!(
            after.get(&port).map(|e| e.user.as_str()),
            Some("other-different-account-xyz")
        );
    }

    #[test]
    fn next_available_port_excluding_starts_at_preferred_plus_one_and_skips_excluded() {
        let p1 = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let base = p1.local_addr().unwrap().port();
        let skip = base.saturating_add(1);
        let next = next_available_port_excluding(base, &[skip]).expect("should find a free port");
        assert!(next > base);
        assert_ne!(next, skip);
        assert!(port_is_free(next));
        drop(p1);
    }

    #[test]
    fn same_executable_and_owner_guards_parent_walk() {
        assert!(same_executable_and_owner(
            "c:\\ols\\nginx.exe",
            Some("khaledz"),
            Path::new("C:/OLS/nginx.exe"),
            Some("KHALEDZ"),
        ));
        assert!(!same_executable_and_owner(
            "c:\\ols\\nginx.exe",
            Some("khaledz"),
            Path::new("C:\\Windows\\System32\\cmd.exe"),
            Some("khaledz"),
        ));
        assert!(!same_executable_and_owner(
            "c:\\ols\\nginx.exe",
            Some("khaledz"),
            Path::new("C:\\OLS\\nginx.exe"),
            Some("otheruser"),
        ));
    }

    #[test]
    fn resolve_kill_root_pid_does_not_climb_into_different_parent_executable() {
        let me = std::process::id();
        assert_eq!(resolve_kill_root_pid(me), me);
    }
}
