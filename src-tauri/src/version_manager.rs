//! Standalone Windows PATH Version Manager window (`OLS.exe --version-manager`)
//! and headless CLI modes (`--pathmgr-revert`, `--pathmgr-system apply|revert`).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use ols_core::error::Diagnostic;
use ols_core::pathmgr::{self, Alias, PathMgr, PathStatus, Tool};
use ols_core::paths::AppPaths;
use ols_core::runtime::RuntimeManager;
use serde::Serialize;
use tauri::{Emitter, Manager, State, WebviewUrl, WebviewWindowBuilder, WindowEvent};

const VM_WINDOW_LABEL: &str = "version-manager";
const VM_WINDOW_TITLE: &str = "OLS Version Manager";

struct VmState {
    paths: AppPaths,
    rt: Arc<RuntimeManager>,
    close_to_tray: Arc<AtomicBool>,
}

impl VmState {
    fn mgr(&self) -> PathMgr {
        PathMgr::system(self.paths.clone(), self.rt.clone())
    }
}

#[derive(Debug, Clone, Serialize)]
struct ToolListResponse {
    tool: String,
    installed: Vec<String>,
    available: Vec<String>,
    default: Option<String>,
    aliases: Vec<pathmgr::AliasStatus>,
    composer: Option<pathmgr::ComposerState>,
    composer_php: Option<pathmgr::ComposerPhpInfo>,
    pip_installed: bool,
}

/// Check for `--version-manager`, `--pathmgr-revert`, or `--pathmgr-system apply|revert`.
/// Returns `Some(exit_code)` when handled and the caller should exit immediately.
pub fn maybe_handle_args() -> Option<i32> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--pathmgr-revert") {
        let paths = AppPaths::resolve();
        let rt = Arc::new(RuntimeManager::new(paths.clone()));
        let mgr = PathMgr::system(paths, rt);
        let elevated = pathmgr::is_elevated();
        return match mgr.revert_all(elevated) {
            Ok(()) => {
                println!("Reverted OLS PATH entries (system={elevated}).");
                Some(0)
            }
            Err(d) => {
                eprintln!("{}: {}", d.problem, d.cause);
                Some(1)
            }
        };
    }

    if let Some(idx) = args.iter().position(|a| a == "--pathmgr-system") {
        let action = args.get(idx + 1).map(String::as_str);
        if !matches!(action, Some("apply") | Some("revert") | Some("clear-phprc")) {
            eprintln!("Usage: --pathmgr-system apply|revert|clear-phprc");
            return Some(2);
        }
        if !pathmgr::is_elevated() {
            eprintln!("Administrator rights are required for --pathmgr-system.");
            return Some(1);
        }
        let paths = AppPaths::resolve();
        let rt = Arc::new(RuntimeManager::new(paths.clone()));
        let mgr = PathMgr::system(paths, rt);
        let res = match action {
            Some("apply") => mgr.apply_system_priority(),
            Some("revert") => mgr.revert_system_priority(),
            Some("clear-phprc") => mgr.clear_system_phprc(),
            _ => unreachable!(),
        };
        return match res {
            Ok(_) => Some(0),
            Err(d) => {
                eprintln!("{}: {}", d.problem, d.cause);
                Some(1)
            }
        };
    }

    if args.iter().any(|a| a == "--version-manager") {
        run_version_manager();
        return Some(0);
    }

    None
}

#[cfg(windows)]
fn show_event_name() -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    std::ffi::OsStr::new(r"Local\OLS.VersionManager.Show")
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

/// Second launch: ask the running instance to restore itself (keeps its window state in sync).
#[cfg(windows)]
fn signal_show_event() -> bool {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{OpenEventW, SetEvent, EVENT_MODIFY_STATE};
    let name = show_event_name();
    unsafe {
        match OpenEventW(EVENT_MODIFY_STATE, false, PCWSTR(name.as_ptr())) {
            Ok(h) => {
                let ok = SetEvent(h).is_ok();
                let _ = CloseHandle(h);
                ok
            }
            Err(_) => false,
        }
    }
}

/// Running instance: wait for second-launch signals and restore the window from the main thread.
#[cfg(windows)]
fn spawn_show_listener(app: tauri::AppHandle) {
    use windows::core::PCWSTR;
    use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject, INFINITE};
    let name = show_event_name();
    let raw = unsafe {
        match CreateEventW(None, false, false, PCWSTR(name.as_ptr())) {
            Ok(h) => h.0 as isize,
            Err(_) => return,
        }
    };
    std::thread::spawn(move || {
        let h = windows::Win32::Foundation::HANDLE(raw as *mut core::ffi::c_void);
        loop {
            let r = unsafe { WaitForSingleObject(h, INFINITE) };
            if r != windows::Win32::Foundation::WAIT_OBJECT_0 {
                break;
            }
            let a = app.clone();
            let _ = app.run_on_main_thread(move || restore_from_tray(&a));
        }
    });
}

#[cfg(windows)]
fn acquire_vm_single_instance() -> Option<windows::Win32::Foundation::HANDLE> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
    use windows::Win32::System::Threading::CreateMutexW;
    use windows::Win32::UI::WindowsAndMessaging::{
        FindWindowW, SetForegroundWindow, ShowWindow, SW_RESTORE, SW_SHOW,
    };

    let mutex_name: Vec<u16> = OsStr::new(r"Local\OLS.VersionManager")
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    unsafe {
        let handle = CreateMutexW(None, false, PCWSTR(mutex_name.as_ptr())).ok()?;
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let title: Vec<u16> = OsStr::new(VM_WINDOW_TITLE)
                .encode_wide()
                .chain(std::iter::once(0))
                .collect();
            if signal_show_event() {
                let _ = windows::Win32::Foundation::CloseHandle(handle);
                return None;
            }
            if let Ok(hwnd) = FindWindowW(None, PCWSTR(title.as_ptr())) {
                if !hwnd.0.is_null() {
                    let _ = ShowWindow(hwnd, SW_SHOW);
                    let _ = ShowWindow(hwnd, SW_RESTORE);
                    let _ = SetForegroundWindow(hwnd);
                }
            }
            let _ = windows::Win32::Foundation::CloseHandle(handle);
            return None;
        }
        Some(handle)
    }
}

#[cfg(windows)]
pub(crate) fn run_elevated_system_action(action: &str) -> Result<(), Diagnostic> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
    use windows::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject};
    use windows::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};
    use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;

    let exe = std::env::current_exe().map_err(|e| Diagnostic {
        problem: "Could not locate OLS.exe.".into(),
        cause: e.to_string(),
        fix: None,
    })?;
    let flag = match action {
        "apply" => "--pathmgr-system apply",
        "revert" => "--pathmgr-system revert",
        "clear-phprc" => "--pathmgr-system clear-phprc",
        "revert-all" => "--pathmgr-revert",
        other => {
            return Err(Diagnostic {
                problem: format!("Unsupported elevated action \"{other}\"."),
                cause: "Unknown --pathmgr-system action.".into(),
                fix: None,
            });
        }
    };
    let verb_w: Vec<u16> = OsStr::new("runas").encode_wide().chain(Some(0)).collect();
    let exe_w: Vec<u16> = exe.as_os_str().encode_wide().chain(Some(0)).collect();
    let params_w: Vec<u16> = OsStr::new(flag).encode_wide().chain(Some(0)).collect();

    let mut sei = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS,
        lpVerb: PCWSTR(verb_w.as_ptr()),
        lpFile: PCWSTR(exe_w.as_ptr()),
        lpParameters: PCWSTR(params_w.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };

    let ok = unsafe { ShellExecuteExW(&mut sei) };
    if ok.is_err() {
        let what = if action == "revert-all" {
            "Windows PATH"
        } else {
            "System PATH priority"
        };
        return Err(Diagnostic {
            problem: "You declined the admin prompt.".into(),
            cause: format!("{what} was not changed."),
            fix: Some("Accept the administrator (UAC) prompt to complete this change.".into()),
        });
    }

    if !sei.hProcess.is_invalid() {
        unsafe {
            let wait = WaitForSingleObject(sei.hProcess, 30_000);
            if wait != WAIT_OBJECT_0 {
                let _ = CloseHandle(sei.hProcess);
                return Err(Diagnostic {
                    problem: "Timed out waiting for elevated helper.".into(),
                    cause: "The elevated PATH helper did not finish within 30 seconds.".into(),
                    fix: Some("Wait a moment and refresh Version Manager to check whether the change completed.".into()),
                });
            }
            let mut code = 1u32;
            let _ = GetExitCodeProcess(sei.hProcess, &mut code);
            let _ = CloseHandle(sei.hProcess);
            if code != 0 {
                return Err(Diagnostic {
                    problem: "Could not update the system PATH.".into(),
                    cause: format!("Elevated helper exited with code {code}."),
                    fix: Some("Try again and verify administrator permissions.".into()),
                });
            }
        }
    }
    Ok(())
}

#[cfg(not(windows))]
pub(crate) fn run_elevated_system_action(_action: &str) -> Result<(), Diagnostic> {
    Err(Diagnostic {
        problem: "System PATH priority is only supported on Windows.".into(),
        cause: "Cannot elevate on this OS.".into(),
        fix: None,
    })
}

fn read_theme_setting(paths: &AppPaths) -> Option<serde_json::Value> {
    ols_core::db::load_settings(paths)
        .ok()
        .and_then(|map| map.get("appearance").cloned())
}

fn run_version_manager() {
    let paths = AppPaths::resolve();
    let _ = paths.ensure_dirs();
    ols_core::logging::init(&paths.logs_dir());

    #[cfg(windows)]
    let _mutex = match acquire_vm_single_instance() {
        Some(h) => h,
        None => return,
    };

    // Separate WebView2 user-data folder so the manager never clashes with the running main app.
    let wv_dir = paths.data_dir().join("webview-vm");
    let _ = std::fs::create_dir_all(&wv_dir);
    std::env::set_var("WEBVIEW2_USER_DATA_FOLDER", &wv_dir);

    // Distinct taskbar identity so Windows does not group Version Manager with the main OLS app.
    #[cfg(windows)]
    unsafe {
        use std::os::windows::ffi::OsStrExt;
        let aumid: Vec<u16> = std::ffi::OsStr::new("dev.openlocalserver.version-manager")
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let _ = windows::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID(
            windows::core::PCWSTR(aumid.as_ptr()),
        );
    }

    let rt = Arc::new(RuntimeManager::new(paths.clone()));
    let close_to_tray = Arc::new(AtomicBool::new(read_close_to_tray(&paths)));
    let state = VmState {
        paths: paths.clone(),
        rt: rt.clone(),
        close_to_tray: close_to_tray.clone(),
    };

    let bg_paths = paths.clone();
    let bg_rt = rt.clone();

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(state)
        .invoke_handler(tauri::generate_handler![
            vm_status,
            vm_list,
            vm_refresh,
            vm_install,
            vm_pause,
            vm_cancel,
            vm_set_default,
            vm_clear_default,
            vm_remove,
            vm_alias_set,
            vm_alias_remove,
            vm_alias_list,
            vm_system_priority,
            vm_clear_system_phprc,
            vm_revert_all,
            vm_repair_path,
            vm_install_pip,
            vm_migrate_patch,
            vm_check_runtime_usage,
            vm_replace_patch,
            vm_restart_runtime_users,
            vm_scan_cache,
            vm_clean_cache,
            vm_plugins_list,
            vm_plugin_set_enabled,
            vm_plugin_add_yaml,
            vm_plugin_add_local,
            vm_plugin_remove,
            vm_plugin_install_version,
            vm_plugin_remove_version,
            vm_open_folder,
            vm_get_theme,
            vm_get_mcp_write,
            vm_set_mcp_write,
            vm_set_auto_delete_old_patches,
            vm_get_close_to_tray,
            vm_set_close_to_tray,
            vm_close_window,
        ])
        .setup(move |app| {
            // Destroy the auto-created hidden `main` window from tauri.conf.json.
            if let Some(main_win) = app.get_webview_window("main") {
                let _ = main_win.destroy();
            }

            let mut builder = WebviewWindowBuilder::new(
                app,
                VM_WINDOW_LABEL,
                WebviewUrl::App("index.html#version-manager".into()),
            )
            .title(VM_WINDOW_TITLE)
            .inner_size(980.0, 680.0)
            .min_inner_size(960.0, 600.0)
            .resizable(true)
            .decorations(false)
            .shadow(true)
            .center();

            if let Ok(icon) = tauri::image::Image::from_bytes(include_bytes!(
                "../../crates/ols-version-manager/icon.png"
            )) {
                builder = builder.icon(icon)?;
            }

            let win = builder.build()?;

            #[cfg(windows)]
            spawn_show_listener(app.handle().clone());

            let handle_for_close = app.handle().clone();
            let close_flag = close_to_tray.clone();
            let win_for_close = win.clone();
            win.on_window_event(move |event| match event {
                WindowEvent::CloseRequested { api, .. } => {
                    if close_flag.load(Ordering::Relaxed) {
                        api.prevent_close();
                        hide_vm_window(&win_for_close);
                        let _ = show_vm_tray(&handle_for_close);
                    } else {
                        force_exit_vm(&handle_for_close);
                    }
                }
                WindowEvent::Focused(true) => {
                    let h = handle_for_close.clone();
                    std::thread::spawn(move || {
                        std::thread::sleep(Duration::from_millis(100));
                        let h2 = h.clone();
                        let _ = h.run_on_main_thread(move || hide_vm_tray(&h2));
                    });
                }
                _ => {}
            });

            // Forward RuntimeManager events -> `ols:vm-runtime-event`.
            let handle_rt = app.handle().clone();
            let mut rx = bg_rt.subscribe();
            tauri::async_runtime::spawn(async move {
                while let Ok(evt) = rx.recv().await {
                    let _ = handle_rt.emit("ols:vm-runtime-event", evt);
                }
            });

            // Poll `settings['appearance']` every 1s -> `ols:vm-theme-changed`.
            let handle_theme = app.handle().clone();
            let theme_paths = bg_paths.clone();
            std::thread::spawn(move || {
                let mut last = read_theme_setting(&theme_paths);
                loop {
                    std::thread::sleep(Duration::from_secs(1));
                    let next = read_theme_setting(&theme_paths);
                    if next != last {
                        last = next.clone();
                        if let Some(val) = next {
                            let _ = handle_theme.emit("ols:vm-theme-changed", val);
                        }
                    }
                }
            });

            // Poll `pathmgr/state.json` mtime every 1s -> `ols:vm-state-changed`.
            let handle_state = app.handle().clone();
            let state_path = pathmgr::state_file(&bg_paths);
            std::thread::spawn(move || {
                let mut last_mtime: Option<SystemTime> = std::fs::metadata(&state_path)
                    .and_then(|m| m.modified())
                    .ok();
                loop {
                    std::thread::sleep(Duration::from_secs(1));
                    let next = std::fs::metadata(&state_path)
                        .and_then(|m| m.modified())
                        .ok();
                    if next != last_mtime {
                        last_mtime = next;
                        let _ = handle_state.emit("ols:vm-state-changed", ());
                    }
                }
            });

            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running OLS Version Manager");
}

#[tauri::command]
async fn vm_status(state: State<'_, VmState>) -> Result<PathStatus, Diagnostic> {
    let paths = state.paths.clone();
    let rt = state.rt.clone();
    tauri::async_runtime::spawn_blocking(move || PathMgr::system(paths, rt).status())
        .await
        .map_err(|e| Diagnostic {
            problem: "Could not read PATH status.".into(),
            cause: e.to_string(),
            fix: None,
        })?
}

#[tauri::command]
async fn vm_list(tool: String, state: State<'_, VmState>) -> Result<ToolListResponse, Diagnostic> {
    let paths = state.paths.clone();
    let rt = state.rt.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let lower = tool.trim().to_ascii_lowercase();
        let is_core = matches!(lower.as_str(), "python" | "node" | "php");
        if !is_core && !pathmgr::plugins::is_ols_cli_tool(&lower) {
            return Err(Diagnostic {
                problem: format!("Unsupported runtime \"{tool}\"."),
                cause: "Not a built-in or OLS-managed CLI runtime.".into(),
                fix: None,
            });
        }
        let status = PathMgr::system(paths, rt.clone()).status()?;
        let mut installed = rt.installed_versions(&lower);
        installed.sort_by(|a, b| ols_core::runtime::compare_versions(b, a));
        let mut available: Vec<String> = rt
            .catalog()
            .into_iter()
            .filter(|e| e.id == lower && !e.installed)
            .map(|e| e.version)
            .collect();
        available.sort_by(|a, b| ols_core::runtime::compare_versions(b, a));
        let default = status.defaults.get(&lower).cloned().flatten();
        let aliases = status
            .aliases
            .into_iter()
            .filter(|a| a.tool == lower)
            .collect();
        let pip_installed = if lower == "python" {
            default
                .as_deref()
                .and_then(|v| rt.bin_dir("python", v))
                .is_some_and(|dir| pathmgr::python_pip::has_pip(&dir))
        } else {
            false
        };
        Ok(ToolListResponse {
            tool: lower,
            installed,
            available,
            default,
            aliases,
            composer: status.composer,
            composer_php: status.composer_php,
            pip_installed,
        })
    })
    .await
    .map_err(|e| Diagnostic {
        problem: "Could not list runtime versions.".into(),
        cause: e.to_string(),
        fix: None,
    })?
}

#[tauri::command]
async fn vm_refresh(tool: String, state: State<'_, VmState>) -> Result<(), Diagnostic> {
    let rt = state.rt.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let lower = tool.trim().to_ascii_lowercase();
        if !matches!(lower.as_str(), "python" | "node" | "php")
            && !pathmgr::plugins::is_ols_cli_tool(&lower)
        {
            return Err(Diagnostic {
                problem: format!("Unsupported runtime \"{tool}\"."),
                cause: "Not a built-in or OLS-managed CLI runtime.".into(),
                fix: None,
            });
        }
        rt.refresh_online_catalog(&lower).map_err(|e| {
            let fix = if e.contains("Online version lists are not available") {
                "This tool uses the built-in OLS catalog versions."
            } else {
                "Check your internet connection and try again."
            };
            Diagnostic {
                problem: format!("Could not refresh {lower} versions."),
                cause: e,
                fix: Some(fix.into()),
            }
        })
    })
    .await
    .map_err(|e| Diagnostic {
        problem: "Could not refresh versions.".into(),
        cause: e.to_string(),
        fix: None,
    })?
}

#[tauri::command]
fn vm_install(tool: String, version: String, state: State<'_, VmState>) -> Result<(), Diagnostic> {
    let lower = tool.trim().to_ascii_lowercase();
    if !matches!(lower.as_str(), "python" | "node" | "php")
        && !pathmgr::plugins::is_ols_cli_tool(&lower)
    {
        return Err(Diagnostic {
            problem: format!("Unsupported runtime \"{tool}\"."),
            cause: "Not a built-in or OLS-managed CLI runtime.".into(),
            fix: None,
        });
    }
    let v = pathmgr::validate_version(&version)?;
    state.rt.install(&lower, &v);
    Ok(())
}

#[tauri::command]
fn vm_pause(
    tool: String,
    version: String,
    paused: bool,
    state: State<'_, VmState>,
) -> Result<(), Diagnostic> {
    let lower = tool.trim().to_ascii_lowercase();
    if !matches!(lower.as_str(), "python" | "node" | "php")
        && !pathmgr::plugins::is_ols_cli_tool(&lower)
    {
        return Err(Diagnostic {
            problem: format!("Unsupported runtime \"{tool}\"."),
            cause: "Not a built-in or OLS-managed CLI runtime.".into(),
            fix: None,
        });
    }
    let v = pathmgr::validate_version(&version)?;
    state
        .rt
        .pause_install(&lower, &v, paused)
        .map_err(|e| Diagnostic {
            problem: format!("Could not pause/resume {lower} {v}."),
            cause: e,
            fix: None,
        })
}

#[tauri::command]
fn vm_cancel(tool: String, version: String, state: State<'_, VmState>) -> Result<(), Diagnostic> {
    let lower = tool.trim().to_ascii_lowercase();
    if !matches!(lower.as_str(), "python" | "node" | "php")
        && !pathmgr::plugins::is_ols_cli_tool(&lower)
    {
        return Err(Diagnostic {
            problem: format!("Unsupported runtime \"{tool}\"."),
            cause: "Not a built-in or OLS-managed CLI runtime.".into(),
            fix: None,
        });
    }
    let v = pathmgr::validate_version(&version)?;
    state.rt.cancel_install(&lower, &v).map_err(|e| Diagnostic {
        problem: format!("Could not cancel {lower} {v}."),
        cause: e,
        fix: None,
    })
}

#[tauri::command]
async fn vm_set_default(
    tool: String,
    version: String,
    state: State<'_, VmState>,
) -> Result<PathStatus, Diagnostic> {
    let t = Tool::parse(&tool)?;
    let paths = state.paths.clone();
    let rt = state.rt.clone();
    tauri::async_runtime::spawn_blocking(move || {
        PathMgr::system(paths, rt).set_default(t, &version)
    })
    .await
    .map_err(|e| Diagnostic {
        problem: "Could not set default version.".into(),
        cause: e.to_string(),
        fix: None,
    })?
}

#[tauri::command]
fn vm_clear_default(tool: String, state: State<'_, VmState>) -> Result<PathStatus, Diagnostic> {
    let t = Tool::parse(&tool)?;
    state.mgr().clear_default(t)
}

#[tauri::command]
fn vm_remove(
    tool: String,
    version: String,
    remove_aliases: bool,
    state: State<'_, VmState>,
) -> Result<PathStatus, Diagnostic> {
    let t = Tool::parse(&tool)?;
    state.mgr().remove_version(t, &version, remove_aliases)
}

#[tauri::command]
fn vm_alias_set(
    name: String,
    tool: String,
    version: String,
    state: State<'_, VmState>,
) -> Result<PathStatus, Diagnostic> {
    let t = Tool::parse(&tool)?;
    state.mgr().set_alias(&name, t, &version)
}

#[tauri::command]
fn vm_alias_remove(name: String, state: State<'_, VmState>) -> Result<PathStatus, Diagnostic> {
    state.mgr().remove_alias(&name)
}

#[tauri::command]
fn vm_alias_list(state: State<'_, VmState>) -> Result<Vec<Alias>, Diagnostic> {
    state.mgr().list_aliases()
}

#[tauri::command]
async fn vm_system_priority(
    apply: bool,
    state: State<'_, VmState>,
) -> Result<PathStatus, Diagnostic> {
    let paths = state.paths.clone();
    let rt = state.rt.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let mgr = PathMgr::system(paths, rt);
        if pathmgr::is_elevated() {
            return if apply {
                mgr.apply_system_priority()
            } else {
                mgr.revert_system_priority()
            };
        }
        run_elevated_system_action(if apply { "apply" } else { "revert" })?;
        mgr.status()
    })
    .await
    .map_err(|e| Diagnostic {
        problem: "Could not update system PATH.".into(),
        cause: e.to_string(),
        fix: None,
    })?
}

#[tauri::command]
async fn vm_clear_system_phprc(state: State<'_, VmState>) -> Result<PathStatus, Diagnostic> {
    let paths = state.paths.clone();
    let rt = state.rt.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let mgr = PathMgr::system(paths, rt);
        if pathmgr::is_elevated() {
            return mgr.clear_system_phprc();
        }
        run_elevated_system_action("clear-phprc")?;
        mgr.status()
    })
    .await
    .map_err(|e| Diagnostic {
        problem: "Could not remove system PHPRC.".into(),
        cause: e.to_string(),
        fix: None,
    })?
}

#[tauri::command]
async fn vm_revert_all(state: State<'_, VmState>) -> Result<PathStatus, Diagnostic> {
    let paths = state.paths.clone();
    let rt = state.rt.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let mgr = PathMgr::system(paths, rt);
        if pathmgr::is_elevated() {
            mgr.revert_all(true)?;
        } else {
            run_elevated_system_action("revert-all")?;
        }
        mgr.status()
    })
    .await
    .map_err(|e| Diagnostic {
        problem: "Could not remove OLS from Windows PATH.".into(),
        cause: e.to_string(),
        fix: None,
    })?
}

#[tauri::command]
fn vm_repair_path(state: State<'_, VmState>) -> Result<PathStatus, Diagnostic> {
    state.mgr().repair_path()
}

#[tauri::command]
async fn vm_install_pip(version: String, state: State<'_, VmState>) -> Result<(), Diagnostic> {
    let paths = state.paths.clone();
    let rt = state.rt.clone();
    tauri::async_runtime::spawn_blocking(move || {
        PathMgr::system(paths, rt).ensure_python_pip(&version)
    })
    .await
    .map_err(|e| Diagnostic {
        problem: "Could not install pip.".into(),
        cause: e.to_string(),
        fix: None,
    })?
}

#[tauri::command]
fn vm_migrate_patch(
    tool: String,
    old_version: String,
    new_version: String,
    state: State<'_, VmState>,
) -> Result<pathmgr::migrate::MigrationReport, Diagnostic> {
    let t = Tool::parse(&tool)?;
    state
        .mgr()
        .migrate_patch_state(t, &old_version, &new_version)
}

#[tauri::command]
async fn vm_check_runtime_usage(
    tool: String,
    version: String,
    state: State<'_, VmState>,
) -> Result<pathmgr::migrate::RuntimeUsage, Diagnostic> {
    let paths = state.paths.clone();
    let rt = state.rt.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let t = Tool::parse(&tool)?;
        let v = pathmgr::validate_version(&version)?;
        // Prefer the running OLS app so exact site names are included.
        if let Ok(reply) = ols_core::control::send(
            &paths,
            ols_core::command::CoreCommand::CheckRuntimeUsage {
                tool: t.id().to_string(),
                version: v.clone(),
            },
        ) {
            return match reply {
                Ok(ols_core::command::CoreResponse::RuntimeUsage { usage }) => Ok(usage),
                Err(d) => Err(d),
                _ => Ok(pathmgr::migrate::RuntimeUsage::default()),
            };
        }
        let dir = rt.version_dir(t.id(), &v);
        Ok(pathmgr::migrate::RuntimeUsage {
            running: pathmgr::migrate::find_running_in_dir(&dir),
            sites: Vec::new(),
        })
    })
    .await
    .map_err(|e| Diagnostic {
        problem: "Could not check running processes.".into(),
        cause: e.to_string(),
        fix: None,
    })?
}

#[tauri::command]
async fn vm_replace_patch(
    tool: String,
    old_version: String,
    new_version: String,
    stop_running: bool,
    state: State<'_, VmState>,
) -> Result<pathmgr::migrate::PatchReplaceOutcome, Diagnostic> {
    let paths = state.paths.clone();
    let rt = state.rt.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let t = Tool::parse(&tool)?;
        let old_v = pathmgr::validate_version(&old_version)?;
        let new_v = pathmgr::validate_version(&new_version)?;
        // Delegate to the running OLS app when available so both share the exact same
        // update/stop/cleanup flow.
        match ols_core::control::send(
            &paths,
            ols_core::command::CoreCommand::ReplaceRuntimePatch {
                tool: t.id().to_string(),
                old_version: old_v.clone(),
                new_version: new_v.clone(),
                stop_running,
            },
        ) {
            Ok(Ok(ols_core::command::CoreResponse::RuntimePatchReplaced { outcome })) => {
                Ok(outcome)
            }
            Ok(Err(d)) => Err(d),
            Ok(_) => Err(Diagnostic {
                problem: "Unexpected response from OLS.".into(),
                cause: "Could not read patch replacement result.".into(),
                fix: None,
            }),
            Err(_) => {
                let dir = rt.version_dir(t.id(), &old_v);
                if stop_running && !pathmgr::migrate::find_running_in_dir(&dir).is_empty() {
                    return Err(Diagnostic {
                        problem: format!(
                            "Open OLS to stop services using {} {old_v}.",
                            t.display_name()
                        ),
                        cause: "External processes are still using this version while OLS is closed."
                            .into(),
                        fix: Some(
                            "Choose \"Update, keep old for now\" or stop the running processes manually."
                                .into(),
                        ),
                    });
                }
                PathMgr::system(paths, rt).replace_patch(t, &old_v, &new_v, Vec::new())
            }
        }
    })
    .await
    .map_err(|e| Diagnostic {
        problem: "Could not replace runtime patch.".into(),
        cause: e.to_string(),
        fix: None,
    })?
}

#[tauri::command]
async fn vm_restart_runtime_users(
    tool: String,
    version: String,
    state: State<'_, VmState>,
) -> Result<Vec<String>, Diagnostic> {
    let paths = state.paths.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let t = Tool::parse(&tool)?;
        let v = pathmgr::validate_version(&version)?;
        match ols_core::control::send(
            &paths,
            ols_core::command::CoreCommand::RestartRuntimeUsers {
                tool: t.id().to_string(),
                version: v,
            },
        ) {
            Ok(Ok(ols_core::command::CoreResponse::RuntimeUsersRestarted { restarted })) => {
                Ok(restarted)
            }
            Ok(Err(d)) => Err(d),
            Ok(_) => Ok(Vec::new()),
            Err(_) => Err(Diagnostic {
                problem: "OLS is not running.".into(),
                cause: "Services can only be restarted while OpenLocalServer is open.".into(),
                fix: Some("Open OLS to restart services using the updated runtime.".into()),
            }),
        }
    })
    .await
    .map_err(|e| Diagnostic {
        problem: "Could not restart services.".into(),
        cause: e.to_string(),
        fix: None,
    })?
}

#[tauri::command]
async fn vm_scan_cache(
    state: State<'_, VmState>,
) -> Result<pathmgr::cache::CacheScanReport, Diagnostic> {
    let paths = state.paths.clone();
    tauri::async_runtime::spawn_blocking(move || pathmgr::cache::scan_app_cache(&paths))
        .await
        .map_err(|e| Diagnostic {
            problem: "Could not scan app cache.".into(),
            cause: e.to_string(),
            fix: None,
        })
}

#[tauri::command]
async fn vm_clean_cache(
    item_ids: Vec<String>,
    state: State<'_, VmState>,
) -> Result<pathmgr::cache::CacheCleanReport, Diagnostic> {
    let paths = state.paths.clone();
    tauri::async_runtime::spawn_blocking(move || pathmgr::cache::clean_app_cache(&paths, &item_ids))
        .await
        .map_err(|e| Diagnostic {
            problem: "Could not clean app cache.".into(),
            cause: e.to_string(),
            fix: None,
        })?
}

#[tauri::command]
async fn vm_plugins_list(
    state: State<'_, VmState>,
) -> Result<Vec<pathmgr::plugins::VmRuntimeEntry>, Diagnostic> {
    let paths = state.paths.clone();
    let rt = state.rt.clone();
    tauri::async_runtime::spawn_blocking(move || pathmgr::plugins::list_entries(&paths, &rt))
        .await
        .map_err(|e| Diagnostic {
            problem: "Could not list plugins.".into(),
            cause: e.to_string(),
            fix: None,
        })
}

#[tauri::command]
fn vm_plugin_set_enabled(
    id: String,
    enabled: bool,
    state: State<'_, VmState>,
) -> Result<Vec<pathmgr::plugins::VmRuntimeEntry>, Diagnostic> {
    pathmgr::plugins::set_enabled(&state.paths, &id, enabled, &state.rt)
}

#[tauri::command]
fn vm_plugin_add_yaml(
    yaml: String,
    state: State<'_, VmState>,
) -> Result<pathmgr::plugins::VmRuntimeEntry, Diagnostic> {
    pathmgr::plugins::add_custom_yaml(&state.paths, &yaml, &state.rt)
}

#[tauri::command]
fn vm_plugin_add_local(
    id: String,
    name: String,
    version: String,
    bin_dir: String,
    binary: String,
    state: State<'_, VmState>,
) -> Result<pathmgr::plugins::VmRuntimeEntry, Diagnostic> {
    pathmgr::plugins::add_local_runtime(
        &state.paths,
        &id,
        &name,
        &version,
        &bin_dir,
        &binary,
        &state.rt,
    )
}

#[tauri::command]
fn vm_plugin_remove(
    id: String,
    state: State<'_, VmState>,
) -> Result<Vec<pathmgr::plugins::VmRuntimeEntry>, Diagnostic> {
    pathmgr::plugins::remove_custom(&state.paths, &id, &state.rt)
}

#[tauri::command]
fn vm_plugin_install_version(
    plugin_id: String,
    version: String,
    state: State<'_, VmState>,
) -> Result<String, Diagnostic> {
    let dest =
        pathmgr::plugins::install_plugin_version(&state.paths, &state.rt, &plugin_id, &version)?;
    Ok(dest.display().to_string())
}

#[tauri::command]
fn vm_plugin_remove_version(
    plugin_id: String,
    version: String,
    state: State<'_, VmState>,
) -> Result<(), Diagnostic> {
    pathmgr::plugins::remove_plugin_version(&state.paths, &plugin_id, &version)
}

#[tauri::command]
fn vm_open_folder(state: State<'_, VmState>) -> Result<(), Diagnostic> {
    let dir = pathmgr::pathmgr_dir(&state.paths);
    std::fs::create_dir_all(&dir).map_err(|e| Diagnostic {
        problem: "Could not open pathmgr folder.".into(),
        cause: e.to_string(),
        fix: None,
    })?;
    #[cfg(windows)]
    {
        let _ = std::process::Command::new("explorer.exe").arg(&dir).spawn();
    }
    Ok(())
}

#[tauri::command]
fn vm_get_theme(state: State<'_, VmState>) -> Option<serde_json::Value> {
    read_theme_setting(&state.paths)
}

#[tauri::command]
fn vm_get_mcp_write(state: State<'_, VmState>) -> bool {
    pathmgr::is_mcp_write_enabled(&state.paths)
}

#[tauri::command]
fn vm_set_mcp_write(enabled: bool, state: State<'_, VmState>) -> Result<(), Diagnostic> {
    pathmgr::set_mcp_write_enabled(&state.paths, enabled)
}

#[tauri::command]
async fn vm_set_auto_delete_old_patches(
    enabled: bool,
    state: State<'_, VmState>,
) -> Result<PathStatus, Diagnostic> {
    let paths = state.paths.clone();
    let rt = state.rt.clone();
    tauri::async_runtime::spawn_blocking(move || {
        PathMgr::system(paths, rt).set_auto_delete_old_patches(enabled)
    })
    .await
    .map_err(|e| Diagnostic {
        problem: "Could not save auto-delete setting.".into(),
        cause: e.to_string(),
        fix: None,
    })?
}

const VM_TRAY_ID: &str = "vm-tray";

fn read_close_to_tray(paths: &AppPaths) -> bool {
    ols_core::db::load_settings(paths)
        .ok()
        .and_then(|map| map.get("pathmgr.close_to_tray").and_then(|v| v.as_bool()))
        .unwrap_or(false)
}

fn restore_from_tray(app: &tauri::AppHandle) {
    if let Some(w) = app.get_webview_window(VM_WINDOW_LABEL) {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
    // Never remove the tray icon from inside its own event callback (it can stall the
    // Windows message loop and freeze the window). Defer to a fresh main-thread task.
    let handle = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(100));
        let h = handle.clone();
        let _ = handle.run_on_main_thread(move || hide_vm_tray(&h));
    });
}

/// A second launch re-shows the window through raw Win32 (single-instance path), so Tauri/tao still
/// believes it is hidden and would skip `hide()`. Re-sync the visible flag first, then hide.
fn hide_vm_window(w: &tauri::WebviewWindow) {
    let _ = w.show();
    let _ = w.hide();
}

fn hide_vm_tray(app: &tauri::AppHandle) {
    if let Some(tray) = app.tray_by_id(VM_TRAY_ID) {
        let _ = tray.set_visible(false);
    }
}

fn force_exit_vm(app: &tauri::AppHandle) {
    if let Some(w) = app.get_webview_window(VM_WINDOW_LABEL) {
        let _ = w.hide();
    }
    hide_vm_tray(app);
    // Watchdog in case Tauri/WebView2 event loop stalls with background threads or tray menu open.
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_millis(150));
        std::process::exit(0);
    });
    app.exit(0);
}

fn show_vm_tray(app: &tauri::AppHandle) -> Result<(), tauri::Error> {
    use tauri::menu::{MenuBuilder, MenuItemBuilder};
    use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};

    if let Some(tray) = app.tray_by_id(VM_TRAY_ID) {
        let _ = tray.set_visible(true);
        return Ok(());
    }

    let open_item = MenuItemBuilder::with_id("vm-open", "Open Version Manager").build(app)?;
    let exit_item = MenuItemBuilder::with_id("vm-exit", "Exit").build(app)?;
    let menu = MenuBuilder::new(app)
        .item(&open_item)
        .separator()
        .item(&exit_item)
        .build()?;

    let mut builder = TrayIconBuilder::with_id(VM_TRAY_ID)
        .tooltip(VM_WINDOW_TITLE)
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "vm-open" => restore_from_tray(app),
            "vm-exit" => force_exit_vm(app),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                restore_from_tray(tray.app_handle());
            }
        });

    if let Ok(icon) =
        tauri::image::Image::from_bytes(include_bytes!("../../crates/ols-version-manager/icon.png"))
    {
        builder = builder.icon(icon);
    }

    builder.build(app)?;
    Ok(())
}

#[tauri::command]
fn vm_get_close_to_tray(state: State<'_, VmState>) -> bool {
    state.close_to_tray.load(Ordering::Relaxed)
}

#[tauri::command]
fn vm_set_close_to_tray(
    enabled: bool,
    app: tauri::AppHandle,
    state: State<'_, VmState>,
) -> Result<(), Diagnostic> {
    ols_core::db::save_setting(
        &state.paths,
        "pathmgr.close_to_tray",
        &serde_json::Value::Bool(enabled),
    )
    .map_err(|e| Diagnostic {
        problem: "Could not save Close to tray setting.".into(),
        cause: e.to_string(),
        fix: None,
    })?;
    state.close_to_tray.store(enabled, Ordering::Relaxed);
    if !enabled {
        hide_vm_tray(&app);
    }
    Ok(())
}

#[tauri::command]
async fn vm_close_window(app: tauri::AppHandle, state: State<'_, VmState>) -> Result<(), String> {
    let to_tray = state.close_to_tray.load(Ordering::Relaxed);
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        if to_tray {
            if let Some(w) = handle.get_webview_window(VM_WINDOW_LABEL) {
                hide_vm_window(&w);
            }
            let _ = show_vm_tray(&handle);
        } else {
            force_exit_vm(&handle);
        }
    });
    Ok(())
}
