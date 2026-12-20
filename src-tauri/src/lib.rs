use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ols_core::health::HealthProgress;
use ols_core::process::{ProcessEvent, ProcessState};
use ols_core::quickapp::EntryView;
use ols_core::runtime::RuntimeEvent;
use ols_core::{
    AppPaths, Core, CoreCommand, CoreResponse, Diagnostic, ProcessSupervisor, RuntimeManager,
    SettingsService,
};
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{
    AppHandle, Emitter, Listener, Manager, WebviewUrl, WebviewWindowBuilder, WindowEvent, Wry,
};

mod notify;
mod version_manager;

/// The single front door from the UI into the application core (architecture decision 1).
/// The UI never calls a manager directly — every action is a `CoreCommand` routed through here.
// Trigger rebuild for runtime catalog and site inspection updates (v2).
///
/// Commands run on a blocking thread: applying the web config or installing a runtime can
/// take seconds, and must never freeze the window.
#[tauri::command]
async fn run_command(
    command: CoreCommand,
    state: tauri::State<'_, Core>,
    auto_fix: tauri::State<'_, AutoFixTrigger>,
    app: AppHandle,
) -> Result<CoreResponse, Diagnostic> {
    let core = state.inner().clone();
    // Turning "auto-fix diagnostics" on should fix safe problems right away.
    let enables_auto_fix = matches!(
        &command,
        CoreCommand::SetSetting { key, value }
            if key == "diagnostics.auto_fix" && value.as_bool() == Some(true)
    );
    // The Repair page's Diagnose button fixes safe problems first (when auto-fix is on),
    // so the list it shows is what is still wrong.
    let fix_before_diagnosing = matches!(&command, CoreCommand::PlanRepair { .. });
    let fix_app = app.clone();
    let dispatched = tauri::async_runtime::spawn_blocking(move || {
        if fix_before_diagnosing {
            // The user asked for a fresh check, so fixes that failed earlier get another try.
            run_auto_fix(&core, &fix_app, true);
        }
        core.dispatch(command)
    })
    .await
    .map_err(|e| Diagnostic {
        problem: "The command crashed.".into(),
        cause: e.to_string(),
        fix: None,
    })?;
    // Any command can start or stop things, so the tray, taskbar, in-app mark
    // and live tray tooltip are refreshed after every command — but in the
    // background. `sync_tray_tooltip` asks the ServiceManager for its aggregate,
    // which probes per-service runtime versions, ports and TCP health; doing
    // that synchronously here added about a second to every read (site reads
    // included) before the response ever reached the UI. The 2-second tray
    // heartbeat keeps the tray fresh regardless.
    if enables_auto_fix && dispatched.is_ok() {
        auto_fix.0.notify_one();
    }
    let state = state.inner().clone();
    let app_handle = app.clone();
    tauri::async_runtime::spawn(async move {
        sync_status_icon(&app_handle, &state);
        sync_tray_tooltip(&app_handle, &state);
    });
    dispatched
}

/// Wakes the background diagnostics auto-fix worker (startup, project/runtime changes,
/// the setting being enabled). Notifications coalesce, so bursts cost one run.
#[derive(Clone)]
struct AutoFixTrigger(std::sync::Arc<tokio::sync::Notify>);

/// Safety net for out-of-band changes (for example a folder deleted on disk).
const AUTO_FIX_FALLBACK: Duration = Duration::from_secs(30 * 60);
/// Lets a burst of events settle before one scan.
const AUTO_FIX_DEBOUNCE: Duration = Duration::from_secs(2);

/// Runs the safe automatic fixes and reports each result as a notification.
fn run_auto_fix(core: &Core, app: &AppHandle, retry_failed: bool) {
    for result in core.auto_fix_diagnostics_with(retry_failed) {
        // The desktop toast can be silenced by Windows (Focus Assist) or the Desktop
        // notifications setting, so the open window is told too.
        let _ = app.emit(
            "ols:auto-fix-result",
            serde_json::json!({
                "ok": result.ok,
                "problem": result.problem,
                "detail": result.detail,
            }),
        );
        if result.ok {
            notify(core, "Diagnostics", &format!("Fixed: {}", result.problem));
        } else {
            notify(
                core,
                "Automatic fix failed",
                &format!("{}: {}", result.problem, result.detail),
            );
        }
    }
}

/// Health-check variant of `run_command` that streams completed stages to the UI.
#[tauri::command]
async fn run_health_check(
    hostname: String,
    on_progress: tauri::ipc::Channel<HealthProgress>,
    state: tauri::State<'_, Core>,
    app: AppHandle,
) -> Result<CoreResponse, Diagnostic> {
    let core = state.inner().clone();
    let dispatched = tauri::async_runtime::spawn_blocking(move || {
        core.health_check_with_progress(&hostname, |progress| {
            let _ = on_progress.send(progress);
        })
    })
    .await
    .map_err(|e| Diagnostic {
        problem: "The command crashed.".into(),
        cause: e.to_string(),
        fix: None,
    })?;
    let state = state.inner().clone();
    let app_handle = app.clone();
    tauri::async_runtime::spawn(async move {
        sync_status_icon(&app_handle, &state);
        sync_tray_tooltip(&app_handle, &state);
    });
    dispatched
}

fn notifications_enabled(core: &Core) -> bool {
    core.inner().setting_bool("notifications.enabled", true)
}

/// §119: a desktop alert of our own, unless the user turned them off.
fn notify(core: &Core, title: &str, body: &str) {
    if !notifications_enabled(core) {
        return;
    }
    notify::show(title, body);
}

fn show_main_window(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
    // Every way back to the window is also a moment the webview may be mounting for
    // the first time. `useServerStopped` starts at "running" and only ever learns the
    // mark from this event, so it is emitted on every reveal rather than only on the
    // ui-ready path — a window opened from the tray has no ui-ready event coming.
    if let Some(core) = app.try_state::<Core>() {
        let _ = app.emit("ols:status-icon", status_mark(Some(core.inner())));
    }
}

#[derive(Default)]
struct TrayConfirmationWindowState {
    ui_ready: bool,
    pending_action: Option<String>,
}

static TRAY_CONFIRMATION_WINDOW_STATE: Mutex<TrayConfirmationWindowState> =
    Mutex::new(TrayConfirmationWindowState {
        ui_ready: false,
        pending_action: None,
    });

fn send_tray_confirmation_action(app: &AppHandle, action: &str) {
    let Some(window) = app.get_webview_window("tray-confirmation") else {
        tracing::error!("the preloaded tray confirmation window is unavailable");
        return;
    };

    let ui_ready = match TRAY_CONFIRMATION_WINDOW_STATE.lock() {
        Ok(mut state) => {
            if state.ui_ready {
                true
            } else {
                state.pending_action = Some(action.to_owned());
                false
            }
        }
        Err(error) => {
            tracing::error!(error = %error, "the tray confirmation window state is unavailable");
            return;
        }
    };
    if ui_ready {
        if let Err(error) = window.emit("ols:tray-confirmation-request", action) {
            tracing::error!(error = %error, "the tray confirmation request could not be sent");
        }
    }
}

#[derive(serde::Deserialize)]
struct TrayConfirmationResponse {
    action: String,
    confirmed: bool,
}

const EXIT_CONFIRMATION_SETTING: &str = "exit.confirmation.enabled";
const STOP_ALL_CONFIRMATION_SETTING: &str = "tray.stop_all.confirmation.enabled";

#[derive(Clone, Copy)]
enum TrayConfirmationSound {
    Open,
    Confirm,
    Cancel,
}

fn request_exit_or_confirm(app: &AppHandle, core: Core) {
    if core.inner().setting_bool(EXIT_CONFIRMATION_SETTING, true) {
        send_tray_confirmation_action(app, "quit");
    } else {
        begin_shutdown(app, core);
    }
}

fn request_stop_all_or_confirm(app: &AppHandle, core: &Core) {
    if core
        .inner()
        .setting_bool(STOP_ALL_CONFIRMATION_SETTING, true)
    {
        send_tray_confirmation_action(app, "stop-all");
    } else {
        start_tray_bulk_action(app, core, TrayBulkAction::Stop);
    }
}

fn play_tray_confirmation_sound(app: &AppHandle, sound: TrayConfirmationSound) {
    #[cfg(windows)]
    {
        use windows::core::PCSTR;
        use windows::Win32::Media::Audio::{PlaySoundA, SND_ASYNC, SND_MEMORY, SND_NODEFAULT};

        static OPEN: &[u8] = include_bytes!("../../ui/public/sounds/tray-confirmation-open.wav");
        static CONFIRM: &[u8] =
            include_bytes!("../../ui/public/sounds/tray-confirmation-confirm.wav");
        static CANCEL: &[u8] =
            include_bytes!("../../ui/public/sounds/tray-confirmation-cancel.wav");
        let sound = match sound {
            TrayConfirmationSound::Open => OPEN,
            TrayConfirmationSound::Confirm => CONFIRM,
            TrayConfirmationSound::Cancel => CANCEL,
        };
        let played = unsafe {
            PlaySoundA(
                PCSTR(sound.as_ptr()),
                None,
                SND_ASYNC | SND_MEMORY | SND_NODEFAULT,
            )
        };
        if played.0 == 0 {
            tracing::warn!("the tray confirmation sound could not be played");
        }
        let _ = app;
    }
    #[cfg(not(windows))]
    {
        let sound = match sound {
            TrayConfirmationSound::Open => "open",
            TrayConfirmationSound::Confirm => "confirm",
            TrayConfirmationSound::Cancel => "cancel",
        };
        if let Err(error) = app.emit("ols:tray-confirmation-play-sound", sound) {
            tracing::warn!(error = %error, "the tray confirmation sound could not be requested");
        }
    }
}

static SHUTDOWN_IN_PROGRESS: AtomicBool = AtomicBool::new(false);

/// Set once the main window has been shown for the first time, so the readiness
/// event and the fallback timer cannot both reveal it.
static MAIN_WINDOW_REVEALED: AtomicBool = AtomicBool::new(false);

/// The main window is created hidden (`visible: false`) because the app window is
/// transparent: showing it before the webview paints would put an empty, see-through
/// frame on screen for as long as the bundle takes to load. The UI emits
/// `ols:ui-ready` after its first paint and the window is shown then. The timer is
/// the safety net — a UI error must never leave a running app with no window and no
/// explanation, so the window is revealed anyway after a few seconds. The page paints
/// the app background until that first frame (`booting` in `index.html`), so a reveal
/// that beats the UI still shows a solid window rather than a transparent one.
fn reveal_window_on_ui_ready(app: &AppHandle) {
    let reveal = |app: &AppHandle| {
        if MAIN_WINDOW_REVEALED.swap(true, Ordering::SeqCst) {
            return;
        }
        tracing::info!("the UI reported ready; showing the main window");
        show_main_window(app);
        // The webview has just mounted and `useServerStopped` starts at "running", so
        // it is told the real mark now instead of waiting for the next state change.
        // Emitted directly rather than through `sync_status_icon`, which skips the
        // emit when the mark has not changed and this webview has never seen it.
        let _ = app.emit(
            "ols:status-icon",
            status_mark(app.try_state::<Core>().as_ref().map(|c| &**c)),
        );
    };

    let ready_app = app.clone();
    let _ = app.once("ols:ui-ready", move |_| reveal(&ready_app));

    let fallback_app = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(5));
        reveal(&fallback_app);
    });
}

/// The mark is one artwork in four colourways: light/dark theme, and green while
/// at least one service runs versus red once everything is stopped. All four are
/// shipped next to the bundle icons so the tray, the taskbar and the window can
/// switch between them at runtime.
const TRAY_ICON_LIGHT_RUNNING: &[u8] = include_bytes!("../icons/32x32.png");
const TRAY_ICON_LIGHT_STOPPED: &[u8] = include_bytes!("../icons/red/32x32.png");
const TRAY_ICON_DARK_RUNNING: &[u8] = include_bytes!("../icons/dark/32x32.png");
const TRAY_ICON_DARK_STOPPED: &[u8] = include_bytes!("../icons/dark/red/32x32.png");
const WINDOW_ICON_LIGHT_RUNNING: &[u8] = include_bytes!("../icons/128x128.png");
const WINDOW_ICON_LIGHT_STOPPED: &[u8] = include_bytes!("../icons/red/128x128.png");
const WINDOW_ICON_DARK_RUNNING: &[u8] = include_bytes!("../icons/dark/128x128.png");
const WINDOW_ICON_DARK_STOPPED: &[u8] = include_bytes!("../icons/dark/red/128x128.png");

/// What the tray and window currently show, so a change only repaints once.
/// Both halves are cached: a theme flip repaints without touching the service
/// state, and a service state change repaints without touching the theme.
static ICON_SHOWS: Mutex<Option<(bool, bool)>> = Mutex::new(None);
static TOOLTIP_SHOWS: Mutex<Option<String>> = Mutex::new(None);
static TRAY_OPERATION_IN_PROGRESS: AtomicBool = AtomicBool::new(false);

/// Fingerprint of the tray menu structure and content.
/// Rebuilding the Win32 tray menu destroys the active HMENU; doing so while
/// the user has the popup menu open causes visual artifacts and Win32 crashes.
/// Caching the fingerprint ensures the menu is only reconstructed when its
/// items, labels, or states actually change.
static TRAY_MENU_FINGERPRINT: Mutex<Option<u64>> = Mutex::new(None);

/// Theme the UI last reported, so a status repaint lands on the right colourway.
/// The UI owns the theme (it is a UI-local setting with no core counterpart), so
/// this starts from what the OS reports and is corrected by `ols:theme`.
static THEME_IS_DARK: AtomicBool = AtomicBool::new(false);

fn decode_icon(bytes: &[u8]) -> Option<tauri::image::Image<'static>> {
    tauri::image::Image::from_bytes(bytes).ok()
}

fn busy_tray_icon(red: bool, dark: bool) -> Option<tauri::image::Image<'static>> {
    let bytes = match (red, dark) {
        (false, false) => TRAY_ICON_LIGHT_RUNNING,
        (true, false) => TRAY_ICON_LIGHT_STOPPED,
        (false, true) => TRAY_ICON_DARK_RUNNING,
        (true, true) => TRAY_ICON_DARK_STOPPED,
    };
    let Some(base) = decode_icon(bytes) else {
        tracing::warn!("the tray busy mark could not be decoded");
        return None;
    };
    let (width, height) = (base.width(), base.height());
    if width != 32 || height != 32 {
        tracing::warn!(
            width,
            height,
            "the tray busy mark has unexpected dimensions"
        );
        return None;
    }

    let mut rgba = base.rgba().to_vec();
    const DOTS: [(i32, i32); 8] = [
        (0, -4),
        (3, -3),
        (4, 0),
        (3, 3),
        (0, 4),
        (-3, 3),
        (-4, 0),
        (-3, -3),
    ];
    const BRIGHTNESS: [u8; 8] = [255, 225, 195, 165, 135, 105, 105, 135];
    for (index, (dx, dy)) in DOTS.into_iter().enumerate() {
        for offset_y in 0..2 {
            for offset_x in 0..2 {
                let x = (25 + dx + offset_x) as usize;
                let y = (25 + dy + offset_y) as usize;
                let pixel = (y * width as usize + x) * 4;
                rgba[pixel..pixel + 4].copy_from_slice(&[255, BRIGHTNESS[index], 0, 255]);
            }
        }
    }
    Some(tauri::image::Image::new_owned(rgba, width, height))
}

/// The taskbar/Alt+Tab icon, held so the handle outlives the `WM_SETICON` that used it.
/// A window never owns the icon it was given, so the previous handle is destroyed only
/// once a new one has replaced it. Stored as the raw pointer value because `HICON` is a
/// bare `*mut c_void`, which is not `Send` and so cannot sit in a shared static.
#[cfg(windows)]
static TASKBAR_ICON: Mutex<Option<usize>> = Mutex::new(None);

/// Windows reads the taskbar button and Alt+Tab entry from `WM_GETICON(ICON_BIG)`, which
/// is set once when the window is created from the bundle icon — so a runtime
/// `Window::set_icon` repaints the title bar and the small icon and leaves the taskbar
/// showing the light mark forever. Tauri exposes no call for the big slot (its Windows
/// path sends `ICON_SMALL` only), so the message is sent directly here.
///
/// Windows wants a DIB: premultiplied-free BGRA for the colour plane plus a 1bpp AND
/// mask whose rows are padded to four bytes. The mark carries its own alpha, so the mask
/// is filled from the inverse of it, exactly as the windowing layer builds its own.
#[cfg(windows)]
fn set_taskbar_icon(window: &tauri::WebviewWindow, image: &tauri::image::Image<'_>) {
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateIcon, DestroyIcon, SendMessageW, HICON, ICON_BIG, WM_SETICON,
    };

    let hwnd = match window.hwnd() {
        Ok(hwnd) => hwnd,
        Err(e) => return tracing::warn!(error = %e, "the window handle was unavailable"),
    };
    let (width, height) = (image.width() as usize, image.height() as usize);
    if width == 0 || height == 0 {
        return tracing::warn!("the taskbar mark decoded to an empty image");
    }
    let rgba = image.rgba();
    let mask_row = width.div_ceil(32) * 4;
    let mut colour = Vec::with_capacity(width * height * 4);
    let mut mask = vec![0u8; mask_row * height];
    for y in 0..height {
        for x in 0..width {
            let pixel = (y * width + x) * 4;
            let [r, g, b, a] = [
                rgba[pixel],
                rgba[pixel + 1],
                rgba[pixel + 2],
                rgba[pixel + 3],
            ];
            colour.extend_from_slice(&[b, g, r, a]);
            if a < 128 {
                mask[y * mask_row + x / 8] |= 0x80 >> (x % 8);
            }
        }
    }

    // SAFETY: `colour` and `mask` are exactly `width * height * 4` and `mask_row * height`
    // bytes and outlive the call, which only reads them.
    let created = unsafe {
        CreateIcon(
            None,
            width as i32,
            height as i32,
            1,
            32,
            mask.as_ptr(),
            colour.as_ptr(),
        )
    };
    let icon = match created {
        Ok(icon) => icon,
        Err(e) => return tracing::warn!(error = %e, "the taskbar mark could not be built"),
    };

    // SAFETY: `hwnd` is the live window handle and `icon` is a freshly created HICON, which
    // is exactly what `WM_SETICON` takes as an `LPARAM`. The handle is stored below, so it
    // stays valid after the send.
    unsafe {
        SendMessageW(
            hwnd,
            WM_SETICON,
            Some(WPARAM(ICON_BIG as usize)),
            Some(LPARAM(icon.0 as isize)),
        );
    }

    let mut slot = TASKBAR_ICON.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(previous) = slot.replace(icon.0 as usize) {
        // SAFETY: `previous` was created by `CreateIcon` in this function and is no longer
        // the window's icon, so nothing else can be holding it.
        let _ = unsafe { DestroyIcon(HICON(previous as *mut _)) };
    }
}

#[cfg(not(windows))]
fn set_taskbar_icon(_window: &tauri::WebviewWindow, _image: &tauri::image::Image<'_>) {}

/// Paints the status mark on the tray icon, the main window (taskbar) and, through
/// `ols:status-icon`, the mark inside the app. `force` repaints even when the mark
/// is already showing.
fn apply_status_icon(app: &AppHandle, red: bool, force: bool) {
    let dark = THEME_IS_DARK.load(Ordering::Relaxed);
    if !force && *ICON_SHOWS.lock().unwrap_or_else(|e| e.into_inner()) == Some((red, dark)) {
        return;
    }
    let (tray_bytes, window_bytes) = match (red, dark) {
        (false, false) => (TRAY_ICON_LIGHT_RUNNING, WINDOW_ICON_LIGHT_RUNNING),
        (true, false) => (TRAY_ICON_LIGHT_STOPPED, WINDOW_ICON_LIGHT_STOPPED),
        (false, true) => (TRAY_ICON_DARK_RUNNING, WINDOW_ICON_DARK_RUNNING),
        (true, true) => (TRAY_ICON_DARK_STOPPED, WINDOW_ICON_DARK_STOPPED),
    };
    // Paint first, remember second. Latching the state before the repaint meant a
    // tray that did not exist yet, a decode that failed, or a `set_icon` that
    // errored all looked like "already painted" and froze the mark for the session.
    let mut painted = false;
    let tray_icon = if TRAY_OPERATION_IN_PROGRESS.load(Ordering::Relaxed) {
        busy_tray_icon(red, dark).or_else(|| decode_icon(tray_bytes))
    } else {
        decode_icon(tray_bytes)
    };
    if let Some(icon) = tray_icon {
        match app.tray_by_id("main") {
            Some(tray) => match tray.set_icon(Some(icon)) {
                Ok(()) => painted = true,
                Err(e) => tracing::warn!(error = %e, "the tray icon could not be repainted"),
            },
            None => tracing::debug!("no tray icon to repaint yet"),
        }
    }
    if let Some(icon) = decode_icon(window_bytes) {
        if let Some(window) = app.get_webview_window("main") {
            // `set_icon` only reaches the small icon slot, which the title bar reads and
            // the taskbar does not, so the big slot the taskbar and Alt+Tab read is set
            // alongside it. Without this the taskbar keeps the bundle icon for the session.
            if let Err(e) = window.set_icon(icon.clone()) {
                tracing::warn!(error = %e, "the window icon could not be repainted");
            }
            set_taskbar_icon(&window, &icon);
        }
    }
    // Only a real tray repaint may be cached. Otherwise the next clock tick retries,
    // which is what recovers a mark that raced the tray's own creation.
    if painted || force {
        *ICON_SHOWS.lock().unwrap_or_else(|e| e.into_inner()) = Some((red, dark));
    }
    // The webview needs the value even when nothing was repainted, and a window that
    // mounts late has to be told what the mark currently says.
    let _ = app.emit("ols:status-icon", red);
}

/// Repaints after the UI reports a theme flip. Only the colourway changes, so the
/// running/stopped state is re-read rather than remembered by the caller.
fn set_theme_icon(app: &AppHandle, core: &Core, dark: bool) {
    if THEME_IS_DARK.swap(dark, Ordering::Relaxed) == dark {
        return;
    }
    apply_status_icon(app, status_mark(Some(core)), false);
}

/// The mark is green while at least one managed process is running — a service or
/// a supervised process — and red once everything is stopped, so the tray, the
/// taskbar and the in-app mark always state what the app is doing. Both checks are
/// lock-only, so this is cheap enough to call after every command and on a timer.
/// A missing core means the managed state is not available yet, which reads as
/// "running" so a red mark is never claimed before it is known.
fn status_mark(core: Option<&Core>) -> bool {
    let Some(core) = core else { return false };
    let services = core.services().any_running();
    let supervisor = core.supervisor();
    // `is_alive` is the same rule `ServiceManager::any_running` and `prune_finished`
    // use. The previous hand-written `Running | Starting` filter disagreed with it on
    // `Restarting`, so a process in restart-backoff counted as alive for the services
    // check and as dead for this one. The supervisor keeps a record per process for
    // the whole session, so anything that is not alive is filtered out here rather
    // than trusted from a stale state field.
    let live: Vec<String> = supervisor
        .snapshot()
        .into_iter()
        .filter(|p| supervisor.is_alive(p.id))
        .map(|p| format!("{}:{:?}", p.name, p.state))
        .collect();
    let red = !(services || !live.is_empty());
    tracing::debug!(services, live_processes = ?live, red, "status icon sync");
    red
}

fn sync_status_icon(app: &AppHandle, core: &Core) {
    apply_status_icon(app, status_mark(Some(core)), false);
}

fn set_stopping_tray(app: &AppHandle) {
    apply_status_icon(app, true, true);
    if let Some(tray) = app.tray_by_id("main") {
        let _ = tray.set_tooltip(Some("OpenLocalServer is stopping"));
    }
    *TOOLTIP_SHOWS.lock().unwrap_or_else(|e| e.into_inner()) =
        Some("OpenLocalServer is stopping".into());
}

/// Stops everything OpenLocalServer started and waits before allowing the app to exit.
fn shutdown(core: &Core) -> bool {
    // First, so a pending autostart retry cannot start a service while the app is closing.
    core.services()
        .set_all_desired_states(ols_core::service::DesiredState::Stopped);
    ols_core::control::close(&core.inner().paths);
    core.inner().idle.release_all();
    core.inner().stop_all_tunnels();
    core.inner().stop_all_workers();
    core.inner().terminals.close_all();
    core.inner().web.stop();
    // Sharing on the network never outlives the app: nothing is left saved as shared.
    ols_core::lan::stop_all(core.inner(), false);
    for s in core.services().list() {
        if s.running {
            if let Err(e) = core.services().stop(&s.id) {
                tracing::warn!(service = %s.id, error = %e, "a service did not stop");
            }
        }
    }
    core.supervisor().stop_all_and_wait(Duration::from_secs(5))
}

#[cfg(test)]
mod tray_tests {
    use super::{busy_tray_icon, tray_start_failure_summary};

    #[test]
    fn tray_start_failure_summary_names_partial_failures_once() {
        assert_eq!(
            tray_start_failure_summary(5, 6, &["MariaDB".into()]),
            "Started 5 of 6, MariaDB failed"
        );
        assert_eq!(
            tray_start_failure_summary(4, 6, &["MariaDB".into(), "Redis".into()]),
            "Started 4 of 6, MariaDB and Redis failed"
        );
    }

    #[test]
    fn tray_busy_icon_overlays_a_spinner_on_the_current_mark() {
        let icon = busy_tray_icon(false, false).expect("busy tray icon");
        assert_eq!((icon.width(), icon.height()), (32, 32));
        let pixel = (21 * icon.width() as usize + 25) * 4;
        assert_eq!(&icon.rgba()[pixel..pixel + 4], &[255, 255, 0, 255]);
    }
}

#[tauri::command]
fn request_exit(app: AppHandle, state: tauri::State<'_, Core>) {
    request_exit_or_confirm(&app, state.inner().clone());
}

fn begin_shutdown(app: &AppHandle, core: Core) {
    if SHUTDOWN_IN_PROGRESS.swap(true, Ordering::SeqCst) {
        return;
    }
    set_stopping_tray(app);
    // §120: notify UI immediately so the main window (if open) displays the exiting loading animation
    let _ = app.emit("ols:exiting", ());
    let app = app.clone();
    std::thread::spawn(move || {
        let start = std::time::Instant::now();
        // Attempt clean shutdown (up to 5s for managed processes).
        let clean = shutdown(&core);
        if !clean {
            tracing::warn!(
                "shutdown timed out waiting for some processes; proceeding with app exit"
            );
        }

        // Keep exit screen visible for at least 700ms so the loading animation is smooth
        let elapsed = start.elapsed();
        if elapsed < Duration::from_millis(700) {
            std::thread::sleep(Duration::from_millis(700) - elapsed);
        }

        // Hide windows immediately so UI feels responsive
        for (_label, window) in app.webview_windows() {
            let _ = window.hide();
        }

        // Spawn a watchdog thread: if Tauri's event loop hangs on exit, force process termination
        std::thread::spawn(|| {
            std::thread::sleep(Duration::from_millis(1500));
            std::process::exit(0);
        });

        app.exit(0);
    });
}

fn navigate(app: &AppHandle, route: &str) {
    show_main_window(app);
    let _ = app.emit("ols:navigate", route);
}

fn navigate_quick_app(app: &AppHandle, id: &str, name: &str) {
    show_main_window(app);
    let _ = app.emit("ols:navigate", format!("quick-app:{id}:{name}"));
}

/// The mark a tray menu item wears for the state it is in: filled while it is up,
/// hollow while it is down. A glyph rather than a picture, and not for lack of
/// trying: `muda` puts an `IconMenuItem`'s image on the item with `MIIM_BITMAP`,
/// which Win32 renders *in place of* the label (`MFT_BITMAP` is documented as
/// valid only in a menu bar), so an image here would cost the service its name
/// and leave a row of unlabelled squares. Both glyphs are in Segoe UI, so the
/// label survives on every platform the tray ships on.
fn state_glyph(running: bool) -> &'static str {
    if running {
        "●"
    } else {
        "○"
    }
}

/// `name (start)` with the state mark in front, which is what every service row in
/// the tray says — the Databases and Services submenus, and the Mailpit row.
fn service_label(name: &str, running: bool) -> String {
    format!(
        "{} {} ({})",
        state_glyph(running),
        name,
        if running { "stop" } else { "start" }
    )
}

/// A submenu title that says whether anything under it is up: `● Databases (2)` or
/// `○ Databases`. The count is what tells a user with five submenus open which one
/// to look in, and it is the same number the tooltip reports.
fn submenu_title(label: &str, running: usize) -> String {
    if running == 0 {
        format!("{label} — none running")
    } else {
        format!("{} {label} ({running})", state_glyph(true))
    }
}

/// The tooltip, which is the one place in the tray that can say more than a word
/// per service: how many are up, and how many could be.
fn tray_tooltip(core: &Core) -> String {
    let aggregate = core.service_aggregate();
    format!(
        "OpenLocalServer — {} of {} services running",
        aggregate.running,
        aggregate.services.len()
    )
}

#[derive(Default)]
struct TrayMenuItems {
    bulk_toggle: Mutex<Option<MenuItem<Wry>>>,
}

#[derive(Clone, Copy)]
enum TrayBulkAction {
    Start,
    Stop,
}

struct TrayOperationGuard {
    app: AppHandle,
    core: Core,
}

impl Drop for TrayOperationGuard {
    fn drop(&mut self) {
        TRAY_OPERATION_IN_PROGRESS.store(false, Ordering::SeqCst);
        if SHUTDOWN_IN_PROGRESS.load(Ordering::SeqCst) {
            return;
        }

        apply_status_icon(&self.app, status_mark(Some(&self.core)), true);
        sync_tray_tooltip(&self.app, &self.core);
        TRAY_MENU_DIRTY.store(true, Ordering::SeqCst);
        refresh_tray(&self.app, &self.core);
    }
}

fn tray_start_failure_summary(started: usize, total: usize, failed: &[String]) -> String {
    let failed_names = match failed {
        [name] => name.clone(),
        [first, second] => format!("{first} and {second}"),
        [rest @ .., last] => format!("{}, and {last}", rest.join(", ")),
        [] => String::new(),
    };
    format!("Started {started} of {total}, {failed_names} failed")
}

fn run_tray_start_all(core: &Core) {
    let aggregate = core.service_aggregate();
    let targets: Vec<_> = aggregate
        .start_service_ids
        .iter()
        .filter_map(|id| {
            aggregate
                .services
                .iter()
                .find(|service| service.id == *id)
                .map(|service| (id.clone(), service.name.clone()))
        })
        .collect();

    let total = targets.len();
    let mut started = 0;
    let mut failed = Vec::new();
    for (id, name) in targets {
        match core.dispatch(CoreCommand::StartService { id: id.clone() }) {
            Ok(_) => started += 1,
            Err(error) => {
                tracing::warn!(
                    service = %id,
                    problem = %error.problem,
                    cause = %error.cause,
                    "a tray startup service did not start"
                );
                failed.push(name);
            }
        }
    }

    if !failed.is_empty() {
        notify(
            core,
            "Some startup services did not start",
            &tray_start_failure_summary(started, total, &failed),
        );
    }
}

fn run_tray_stop_all(app: &AppHandle, core: &Core) {
    if let Err(error) = app.emit("ols:stop-all-requested", ()) {
        tracing::warn!(error = %error, "the expected Stop all event could not be sent");
    }

    match core.dispatch(CoreCommand::StopAll) {
        Ok(CoreResponse::StoppedEverything { still_running }) if !still_running.is_empty() => {
            notify(
                core,
                "Something did not stop",
                &format!("Still running after Stop all: {}", still_running.join(", ")),
            );
        }
        Ok(_) => {}
        Err(e) => notify(
            core,
            "Stop all failed",
            &format!("{} — {}", e.problem, e.cause),
        ),
    }
}

fn start_tray_bulk_action(app: &AppHandle, core: &Core, action: TrayBulkAction) {
    if TRAY_OPERATION_IN_PROGRESS
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return;
    }

    let tooltip = match action {
        TrayBulkAction::Start => "Starting services…",
        TrayBulkAction::Stop => "Stopping services…",
    };
    apply_status_icon(app, status_mark(Some(core)), true);
    if let Some(tray) = app.tray_by_id("main") {
        if let Err(error) = tray.set_tooltip(Some(tooltip)) {
            tracing::warn!(error = %error, "the tray operation tooltip could not be set");
        }
    }
    *TOOLTIP_SHOWS.lock().unwrap_or_else(|e| e.into_inner()) = Some(tooltip.into());

    let worker_app = app.clone();
    let worker_core = core.clone();
    let guard = TrayOperationGuard {
        app: worker_app.clone(),
        core: worker_core.clone(),
    };
    let action_name = match action {
        TrayBulkAction::Start => "tray-start-all",
        TrayBulkAction::Stop => "tray-stop-all",
    };
    let spawn = std::thread::Builder::new()
        .name(action_name.into())
        .spawn(move || {
            let _guard = guard;
            TRAY_MENU_DIRTY.store(true, Ordering::SeqCst);
            refresh_tray(&worker_app, &worker_core);
            match action {
                TrayBulkAction::Start => run_tray_start_all(&worker_core),
                TrayBulkAction::Stop => run_tray_stop_all(&worker_app, &worker_core),
            }
        });
    if let Err(error) = spawn {
        tracing::error!(error = %error, "the tray service operation could not be started");
        notify(
            core,
            "Could not run the tray service action",
            &error.to_string(),
        );
    }
}

fn tray_quick_apps(core: &Core) -> Result<Vec<EntryView>, Diagnostic> {
    match core.dispatch(CoreCommand::ListQuickApps)? {
        CoreResponse::QuickApps { apps } => {
            Ok(apps.into_iter().filter(|app| app.favorite).collect())
        }
        _ => Err(Diagnostic {
            problem: "Could not load Quick Apps for the tray.".into(),
            cause: "The core returned an unexpected response to ListQuickApps.".into(),
            fix: Some("Open the Quick Apps page and try again.".into()),
        }),
    }
}

fn tray_menu(
    app: &AppHandle,
    core: &Core,
    aggregate: &ols_core::service::ServiceAggregate,
    quick_apps: &[EntryView],
) -> tauri::Result<(Menu<Wry>, MenuItem<Wry>)> {
    // One list read feeds the marks, the submenu titles and the tooltip below, so the
    // three can never disagree about how many services are up.
    let service_rows = &aggregate.services;
    let web_up = service_rows.iter().any(|service| {
        service.kind == "web"
            && (service.running
                || matches!(
                    service.state,
                    ols_core::service::ServiceState::Starting
                        | ols_core::service::ServiceState::Stopping
                        | ols_core::service::ServiceState::Restarting
                ))
    });
    let sql_up = service_rows
        .iter()
        .filter(|s| s.kind == "sql" || s.kind == "document")
        .filter(|s| s.running)
        .count();
    let other_up = service_rows
        .iter()
        .filter(|s| s.kind != "sql" && s.kind != "document" && s.kind != "web")
        .filter(|s| s.running)
        .count();

    let open = MenuItem::with_id(app, "open", "Open OpenLocalServer", true, None::<&str>)?;
    let open_vm = MenuItem::with_id(
        app,
        "open-version-manager",
        "Open Version Manager",
        true,
        None::<&str>,
    )?;
    let bulk_actions_enabled = !TRAY_OPERATION_IN_PROGRESS.load(Ordering::Relaxed);
    let start_all_label = if aggregate.running > 0 {
        "■ Stop all"
    } else {
        "▶ Start all"
    };
    let toggle_all = MenuItem::with_id(
        app,
        "toggle_all",
        start_all_label,
        bulk_actions_enabled,
        None::<&str>,
    )?;
    let separator = PredefinedMenuItem::separator(app)?;
    // A muda item has one parent; appending the same separator twice is undefined there.
    let separator_end = PredefinedMenuItem::separator(app)?;

    let mut site_items: Vec<Box<dyn tauri::menu::IsMenuItem<Wry>>> = Vec::new();
    // Read the list first: holding the domains lock across `MenuItem::with_id` (which
    // waits on the main thread) can deadlock against a menu handler that needs it.
    let site_list = core.inner().domains.lock().unwrap().list();
    for site in site_list {
        site_items.push(Box::new(MenuItem::with_id(
            app,
            &format!("site:{}", site.hostname),
            &site.hostname,
            true,
            None::<&str>,
        )?));
    }
    site_items.push(Box::new(MenuItem::with_id(
        app,
        "sites_folder",
        "Open sites folder",
        true,
        None::<&str>,
    )?));
    site_items.push(Box::new(MenuItem::with_id(
        app,
        "site_add",
        "Add site...",
        true,
        None::<&str>,
    )?));
    let site_refs: Vec<&dyn tauri::menu::IsMenuItem<Wry>> =
        site_items.iter().map(|item| item.as_ref()).collect();
    let sites = Submenu::with_items(app, "Sites", true, &site_refs)?;

    let project_list = core.inner().projects.lock().unwrap().list();
    let editors: Vec<ols_core::editors::EditorInfo> = tray_editors(core)
        .into_iter()
        .filter(|e| e.path.is_some() && !e.hidden)
        .collect();
    let mut project_items: Vec<Box<dyn tauri::menu::IsMenuItem<Wry>>> = Vec::new();
    let mut held_project_items: Vec<Box<dyn tauri::menu::IsMenuItem<Wry>>> = Vec::new();

    if project_list.is_empty() {
        project_items.push(Box::new(MenuItem::with_id(
            app,
            "no_projects",
            "No projects registered",
            false,
            None::<&str>,
        )?));
    } else {
        for project in &project_list {
            let open_dir = MenuItem::with_id(
                app,
                &format!("project_dir:{}", project.id),
                "Open directory",
                true,
                None::<&str>,
            )?;

            let mut editor_items: Vec<Box<dyn tauri::menu::IsMenuItem<Wry>>> = Vec::new();
            if editors.is_empty() {
                editor_items.push(Box::new(MenuItem::with_id(
                    app,
                    &format!("editors_settings:{}", project.id),
                    "Add an editor…",
                    true,
                    None::<&str>,
                )?));
            } else {
                for ed in &editors {
                    editor_items.push(Box::new(MenuItem::with_id(
                        app,
                        &format!("project_editor:{}:{}", project.id, ed.id),
                        &ed.name,
                        true,
                        None::<&str>,
                    )?));
                }
            }
            let editor_refs: Vec<&dyn tauri::menu::IsMenuItem<Wry>> =
                editor_items.iter().map(|item| item.as_ref()).collect();
            let open_with = Submenu::with_items(app, "Open with editor", true, &editor_refs)?;

            let project_submenu =
                Submenu::with_items(app, &project.name, true, &[&open_dir, &open_with])?;

            held_project_items.extend(editor_items);
            held_project_items.push(Box::new(open_dir));
            held_project_items.push(Box::new(open_with));

            project_items.push(Box::new(project_submenu));
        }
    }
    project_items.push(Box::new(PredefinedMenuItem::separator(app)?));
    project_items.push(Box::new(MenuItem::with_id(
        app,
        "projects_page",
        "Open projects",
        true,
        None::<&str>,
    )?));
    let project_refs: Vec<&dyn tauri::menu::IsMenuItem<Wry>> =
        project_items.iter().map(|item| item.as_ref()).collect();
    let projects = Submenu::with_items(app, "Projects", true, &project_refs)?;

    let web_toggle = MenuItem::with_id(
        app,
        "web_toggle",
        if web_up { "■ Stop" } else { "▶ Start" },
        true,
        None::<&str>,
    )?;
    let mut web_items: Vec<Box<dyn tauri::menu::IsMenuItem<Wry>>> = vec![Box::new(web_toggle)];
    if web_up {
        web_items.push(Box::new(MenuItem::with_id(
            app,
            "web_reload",
            "↻ Reload",
            true,
            None::<&str>,
        )?));
    }
    let active_server = core.inner().web_config().default_server;
    let mut server_items = Vec::new();
    for server in ["nginx", "apache", "caddy"] {
        server_items.push(CheckMenuItem::with_id(
            app,
            &format!("server:{server}"),
            server,
            true,
            active_server == server,
            None::<&str>,
        )?);
    }
    let server_refs: Vec<&dyn tauri::menu::IsMenuItem<Wry>> = server_items
        .iter()
        .map(|item| item as &dyn tauri::menu::IsMenuItem<Wry>)
        .collect();
    let server_switch = Submenu::with_items(app, "Server", true, &server_refs)?;
    let web_config =
        MenuItem::with_id(app, "web_config", "Open config folder", true, None::<&str>)?;
    web_items.push(Box::new(server_switch));
    web_items.push(Box::new(web_config));
    let web_item_refs: Vec<&dyn tauri::menu::IsMenuItem<Wry>> =
        web_items.iter().map(|item| item.as_ref()).collect();
    let web = Submenu::with_items(
        app,
        &if web_up {
            "● Web server"
        } else {
            "○ Web server"
        },
        true,
        &web_item_refs,
    )?;

    let php = MenuItem::with_id(app, "php_page", "Open runtimes", true, None::<&str>)?;

    let mut database_items: Vec<Box<dyn tauri::menu::IsMenuItem<Wry>>> = Vec::new();
    for service in service_rows
        .iter()
        .filter(|service| service.kind == "sql" || service.kind == "document")
    {
        let label = service_label(&service.name, service.running);
        database_items.push(Box::new(MenuItem::with_id(
            app,
            &format!("db:{}", service.id),
            label,
            true,
            None::<&str>,
        )?));
    }
    database_items.push(Box::new(MenuItem::with_id(
        app,
        "databases_page",
        "Open databases",
        true,
        None::<&str>,
    )?));
    let database_refs: Vec<&dyn tauri::menu::IsMenuItem<Wry>> =
        database_items.iter().map(|item| item.as_ref()).collect();
    let databases = Submenu::with_items(
        app,
        &submenu_title("Databases", sql_up),
        true,
        &database_refs,
    )?;

    let mut service_items: Vec<Box<dyn tauri::menu::IsMenuItem<Wry>>> = Vec::new();
    for service in service_rows.iter().filter(|service| {
        service.kind != "sql" && service.kind != "document" && service.kind != "web"
    }) {
        let label = service_label(&service.name, service.running);
        service_items.push(Box::new(MenuItem::with_id(
            app,
            &format!("service:{}", service.id),
            label,
            true,
            None::<&str>,
        )?));
    }
    service_items.push(Box::new(MenuItem::with_id(
        app,
        "mailpit",
        "Open Mailpit",
        true,
        None::<&str>,
    )?));
    let service_refs: Vec<&dyn tauri::menu::IsMenuItem<Wry>> =
        service_items.iter().map(|item| item.as_ref()).collect();
    let services = Submenu::with_items(
        app,
        &submenu_title("Other services", other_up),
        true,
        &service_refs,
    )?;

    let mut quick_app_items: Vec<Box<dyn tauri::menu::IsMenuItem<Wry>>> = Vec::new();
    if quick_apps.is_empty() {
        quick_app_items.push(Box::new(MenuItem::with_id(
            app,
            "quick_apps_empty",
            "No favorite Quick Apps",
            false,
            None::<&str>,
        )?));
    } else {
        let mut recipes = quick_apps.to_vec();
        recipes.sort_by(|a, b| {
            b.favorite
                .cmp(&a.favorite)
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });
        for recipe in recipes {
            quick_app_items.push(Box::new(MenuItem::with_id(
                app,
                &format!("quick_app:{}:{}", recipe.id, recipe.name),
                &format!("Create {}", recipe.name),
                true,
                None::<&str>,
            )?));
        }
    }
    quick_app_items.push(Box::new(PredefinedMenuItem::separator(app)?));
    quick_app_items.push(Box::new(MenuItem::with_id(
        app,
        "quick_apps",
        "Browse all Quick Apps...",
        true,
        None::<&str>,
    )?));
    let quick_app_refs: Vec<&dyn tauri::menu::IsMenuItem<Wry>> =
        quick_app_items.iter().map(|item| item.as_ref()).collect();
    let quick = Submenu::with_items(app, "Create Quick App", true, &quick_app_refs)?;
    let terminal = MenuItem::with_id(app, "terminal", "Terminal", true, None::<&str>)?;
    let doctor = MenuItem::with_id(app, "doctor", "Run doctor", true, None::<&str>)?;
    let data = MenuItem::with_id(app, "data_folder", "Data folder", true, None::<&str>)?;
    let tools = Submenu::with_items(app, "Tools", true, &[&terminal, &doctor, &data])?;
    let preferences = MenuItem::with_id(app, "preferences", "Preferences...", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;

    let menu = Menu::with_items(
        app,
        &[
            &open,
            &open_vm,
            &toggle_all,
            &separator,
            &sites,
            &projects,
            &web,
            &php,
            &databases,
            &services,
            &quick,
            &tools,
            &preferences,
            &separator_end,
            &quit,
        ],
    )?;
    Ok((menu, toggle_all))
}

fn sync_tray_tooltip(app: &AppHandle, core: &Core) {
    if SHUTDOWN_IN_PROGRESS.load(Ordering::SeqCst)
        || TRAY_OPERATION_IN_PROGRESS.load(Ordering::Relaxed)
    {
        return;
    }
    // The aggregate probes every service (runtime dirs, ports, TCP health). Commands
    // arrive in bursts from the UI, so share the computed tip across one second
    // instead of recomputing it per command; the heartbeat keeps it moving after that.
    static TIP_CACHE: Mutex<Option<Instant>> = Mutex::new(None);
    if let Some(at) = TIP_CACHE.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        if at.elapsed() < Duration::from_secs(1) {
            return;
        }
    }
    let tip = tray_tooltip(core);
    *TIP_CACHE.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
    let mut last = TOOLTIP_SHOWS.lock().unwrap_or_else(|e| e.into_inner());
    if last.as_deref() == Some(&tip) {
        return;
    }
    if let Some(tray) = app.tray_by_id("main") {
        if tray.set_tooltip(Some(tip.as_str())).is_ok() {
            *last = Some(tip.clone());
        }
    }
}

fn tray_fingerprint(
    core: &Core,
    aggregate: &ols_core::service::ServiceAggregate,
    quick_apps: &[EntryView],
) -> u64 {
    use std::collections::hash_map::DefaultHasher;
    use std::hash::{Hash, Hasher};

    let mut hasher = DefaultHasher::new();

    TRAY_OPERATION_IN_PROGRESS
        .load(Ordering::Relaxed)
        .hash(&mut hasher);

    // 1. Services state & kind
    aggregate.running.hash(&mut hasher);
    aggregate.enabled_total.hash(&mut hasher);
    aggregate.start_service_ids.hash(&mut hasher);
    for s in &aggregate.services {
        s.id.hash(&mut hasher);
        s.running.hash(&mut hasher);
        s.state.hash(&mut hasher);
    }
    for recipe in quick_apps {
        recipe.id.hash(&mut hasher);
        recipe.name.hash(&mut hasher);
        recipe.favorite.hash(&mut hasher);
    }

    // 2. Web server default & PHP versions
    let web_cfg = core.inner().web_config();
    web_cfg.default_server.hash(&mut hasher);
    let installed_php = core.inner().runtimes.installed_versions("php");
    installed_php.hash(&mut hasher);

    // 3. Registered sites / domains
    if let Ok(domains) = core.inner().domains.lock() {
        for d in domains.list() {
            d.hostname.hash(&mut hasher);
        }
    }

    // 4. Registered projects
    if let Ok(projects) = core.inner().projects.lock() {
        for p in projects.list() {
            p.id.hash(&mut hasher);
            p.name.hash(&mut hasher);
            p.path.hash(&mut hasher);
        }
    }

    // 5. Installed / configured editors (cached: detection walks the disk)
    for e in tray_editors(core) {
        e.id.hash(&mut hasher);
        e.name.hash(&mut hasher);
        e.hidden.hash(&mut hasher);
        e.path.is_some().hash(&mut hasher);
    }

    hasher.finish()
}

/// Set when the tray menu content changed but could not be swapped yet because the
/// user had the popup open. The swap happens on the first refresh after it closes.
static TRAY_MENU_DIRTY: AtomicBool = AtomicBool::new(false);

/// True while the calling (main) thread is inside a menu loop, i.e. the tray popup is
/// showing. `TrackPopupMenu` pumps the main thread's messages, so a `run_on_main_thread`
/// closure runs *inside* the open menu; replacing the tray menu there destroys the
/// `HMENU` Windows is still tracking, and the next message into it is a use-after-free
/// (an access violation in release builds, where timing and shell hooks differ from dev).
#[cfg(windows)]
fn tray_menu_is_open() -> bool {
    use windows::Win32::System::Threading::GetCurrentThreadId;
    use windows::Win32::UI::WindowsAndMessaging::{
        GetGUIThreadInfo, GUITHREADINFO, GUI_INMENUMODE, GUI_POPUPMENUMODE,
    };

    let mut info = GUITHREADINFO {
        cbSize: std::mem::size_of::<GUITHREADINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: `info` is a correctly sized, writable GUITHREADINFO that outlives the call.
    if unsafe { GetGUIThreadInfo(GetCurrentThreadId(), &mut info) }.is_err() {
        return false;
    }
    (info.flags & (GUI_INMENUMODE | GUI_POPUPMENUMODE)).0 != 0
}

#[cfg(not(windows))]
fn tray_menu_is_open() -> bool {
    false
}

/// Installed/configured editors for the tray, cached for 30 seconds. Detection walks the
/// disk (JetBrains/Toolbox folders, PATH shims) while holding the settings lock, which is
/// far too heavy to repeat on every 2-second tick, and a slow drive would stall anything
/// else waiting on that lock, the window's close handler included.
fn tray_editors(core: &Core) -> Vec<ols_core::editors::EditorInfo> {
    static CACHE: Mutex<Option<(std::time::Instant, Vec<ols_core::editors::EditorInfo>)>> =
        Mutex::new(None);
    if let Some((at, list)) = CACHE.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        if at.elapsed() < Duration::from_secs(30) {
            return list.clone();
        }
    }
    let list = {
        let settings = core
            .inner()
            .settings
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        ols_core::editors::list_all(&settings)
    };
    *CACHE.lock().unwrap_or_else(|e| e.into_inner()) =
        Some((std::time::Instant::now(), list.clone()));
    list
}

/// Serialises refreshes so two threads cannot build menus and swap them out of order.
static TRAY_REFRESH: Mutex<()> = Mutex::new(());

/// Must run on a background thread, never the main thread: it reads core state (locks that
/// long-running commands hold), scans editors and builds the menu. Doing that on the main
/// thread freezes the window ("Not Responding"). Only the final swap runs on the main thread.
fn refresh_tray(app: &AppHandle, core: &Core) {
    if SHUTDOWN_IN_PROGRESS.load(Ordering::SeqCst) {
        return;
    }

    let aggregate = core.service_aggregate();
    let quick_apps = match tray_quick_apps(core) {
        Ok(apps) => Some(apps),
        Err(error) => {
            tracing::warn!(
                problem = %error.problem,
                cause = %error.cause,
                "quick apps could not be loaded for the tray menu"
            );
            None
        }
    };
    let action_label = if aggregate.running > 0 {
        "■ Stop all"
    } else {
        "▶ Start all"
    };
    if let Some(state) = app.try_state::<TrayMenuItems>() {
        if let Some(item) = state
            .bulk_toggle
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .cloned()
        {
            let _ = app.run_on_main_thread(move || {
                if let Err(error) = item.set_text(action_label) {
                    tracing::warn!(error = %error, "the tray bulk action label could not be updated");
                }
            });
        }
    }

    {
        let _serial = TRAY_REFRESH.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(quick_apps) = quick_apps.as_deref() {
            let fp = tray_fingerprint(core, &aggregate, quick_apps);
            let mut last_fp = TRAY_MENU_FINGERPRINT
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if *last_fp != Some(fp) {
                *last_fp = Some(fp);
                TRAY_MENU_DIRTY.store(true, Ordering::SeqCst);
            }
            drop(last_fp);
        }

        if TRAY_MENU_DIRTY.swap(false, Ordering::SeqCst) {
            if let Some(quick_apps) = quick_apps.as_deref() {
                match tray_menu(app, core, &aggregate, quick_apps) {
                    Ok((menu, bulk_toggle)) => {
                        let handle = app.clone();
                        let _ = app.run_on_main_thread(move || {
                            // Never swap the menu under an open popup; the next tick retries.
                            if tray_menu_is_open() {
                                TRAY_MENU_DIRTY.store(true, Ordering::SeqCst);
                                return;
                            }
                            if let Some(tray) = handle.tray_by_id("main") {
                                if let Err(e) = tray.set_menu(Some(menu)) {
                                    tracing::warn!(error = %e, "the tray menu could not be replaced");
                                } else if let Some(state) = handle.try_state::<TrayMenuItems>() {
                                    *state.bulk_toggle.lock().unwrap_or_else(|e| e.into_inner()) =
                                        Some(bulk_toggle);
                                }
                            }
                        });
                    }
                    Err(e) => {
                        tracing::warn!(error = %e, "the tray menu could not be rebuilt");
                        TRAY_MENU_DIRTY.store(true, Ordering::SeqCst);
                    }
                }
            } else {
                TRAY_MENU_DIRTY.store(true, Ordering::SeqCst);
            }
        }
    }
    sync_status_icon(app, core);
    sync_tray_tooltip(app, core);
}

fn build_tray(app: &AppHandle, core: Core) -> tauri::Result<()> {
    app.manage(TrayMenuItems::default());
    let aggregate = core.service_aggregate();
    let quick_apps = match tray_quick_apps(&core) {
        Ok(apps) => apps,
        Err(error) => {
            tracing::warn!(
                problem = %error.problem,
                cause = %error.cause,
                "quick apps could not be loaded for the initial tray menu"
            );
            Vec::new()
        }
    };
    let (menu, bulk_toggle) = tray_menu(app, &core, &aggregate, &quick_apps)?;
    if let Some(state) = app.try_state::<TrayMenuItems>() {
        *state.bulk_toggle.lock().unwrap_or_else(|e| e.into_inner()) = Some(bulk_toggle);
    }
    *TRAY_MENU_FINGERPRINT
        .lock()
        .unwrap_or_else(|e| e.into_inner()) =
        Some(tray_fingerprint(&core, &aggregate, &quick_apps));
    let menu_core = core.clone();
    let mut builder = TrayIconBuilder::with_id("main")
        .tooltip(tray_tooltip(&core))
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(move |app, event| {
            let core = core.clone();
            match event.id.as_ref() {
                "open" => show_main_window(app),
                "open-version-manager" => {
                    if let Err(err) = launch_version_manager() {
                        tracing::error!(error = %err, "could not launch OLS Version Manager");
                        notify::show("Could not open Version Manager", &err);
                    }
                }
                "toggle_all" => {
                    if core.service_aggregate().running > 0 {
                        request_stop_all_or_confirm(app, &core);
                    } else if core.service_aggregate().enabled_total == 0 {
                        // Nothing is selected to start: the Dashboard dialog explains why.
                        navigate(app, "dashboard:start-all-info");
                    } else {
                        start_tray_bulk_action(app, &core, TrayBulkAction::Start);
                    }
                }
                "web_toggle" => {
                    let handle = app.clone();
                    std::thread::spawn(move || {
                        if core.services().list().iter().any(|service| {
                            service.kind == "web"
                                && (service.running
                                    || matches!(
                                        service.state,
                                        ols_core::service::ServiceState::Starting
                                            | ols_core::service::ServiceState::Stopping
                                            | ols_core::service::ServiceState::Restarting
                                    ))
                        }) {
                            if let Err(error) = core.dispatch(CoreCommand::StopWeb) {
                                notify(
                                    &core,
                                    &error.problem,
                                    &format!(
                                        "{}\nFix: {}",
                                        error.cause,
                                        error.fix.as_deref().unwrap_or(
                                            "Review the web server diagnostics and try again."
                                        )
                                    ),
                                );
                            }
                        } else {
                            match core.dispatch(CoreCommand::ApplyWeb { overwrite: vec![] }) {
                                Ok(_) => notify(&core, "Web server", "Sites are up to date."),
                                Err(error) => notify(
                                    &core,
                                    &error.problem,
                                    &format!(
                                        "{}\nFix: {}",
                                        error.cause,
                                        error.fix.as_deref().unwrap_or(
                                            "Review the web server diagnostics and try again."
                                        )
                                    ),
                                ),
                            }
                        }
                        refresh_tray(&handle, &core);
                    });
                }
                "web_reload" => {
                    let handle = app.clone();
                    std::thread::spawn(move || {
                        match core.dispatch(CoreCommand::ApplyWeb { overwrite: vec![] }) {
                            Ok(_) => notify(&core, "Web server", "Sites are up to date."),
                            Err(error) => notify(
                                &core,
                                &error.problem,
                                &format!(
                                    "{}\nFix: {}",
                                    error.cause,
                                    error
                                        .fix
                                        .as_deref()
                                        .unwrap_or("Try stopping the web servers again.")
                                ),
                            ),
                        }
                        refresh_tray(&handle, &core);
                    });
                }
                "mailpit" => {
                    let _ = core.inner().open_url("http://127.0.0.1:8025");
                }
                "sites_folder" => {
                    let _ = core.inner().open_path(
                        &core
                            .inner()
                            .paths
                            .root()
                            .join("sites")
                            .display()
                            .to_string(),
                    );
                }
                "web_config" => {
                    let _ = core
                        .inner()
                        .open_path(&core.inner().paths.web_dir().display().to_string());
                }
                "data_folder" => {
                    let _ = core
                        .inner()
                        .open_path(&core.inner().paths.data_dir().display().to_string());
                }
                "preferences" => navigate(app, "settings"),
                "databases_page" => navigate(app, "databases"),
                "php_page" => navigate(app, "runtimes"),
                "quick_apps" => navigate(app, "quick-apps"),
                id if id.starts_with("quick_app:") => {
                    let recipe = &id["quick_app:".len()..];
                    let (recipe_id, name) = recipe.split_once(':').unwrap_or((recipe, ""));
                    navigate_quick_app(app, recipe_id, name);
                }
                "terminal" => navigate(app, "terminal"),
                "doctor" => navigate(app, "diagnostics"),
                "site_add" => navigate(app, "sites"),
                "projects_page" => navigate(app, "projects"),
                id if id.starts_with("editors_settings:") => navigate(app, "settings:editors"),
                id if id.starts_with("project_dir:") => {
                    let project_id = &id["project_dir:".len()..];
                    if let Some(project) = core.inner().projects.lock().unwrap().get(project_id) {
                        if let Err(e) = core.inner().open_path(&project.path) {
                            notify(&core, "Could not open project directory", &e.to_string());
                        }
                    }
                }
                id if id.starts_with("project_editor:") => {
                    if let Some(rest) = id.strip_prefix("project_editor:") {
                        if let Some((proj_id, editor_id)) = rest.split_once(':') {
                            if let Some(project) =
                                core.inner().projects.lock().unwrap().get(proj_id)
                            {
                                if let Err(e) = core.inner().open_with(&project.path, editor_id) {
                                    notify(&core, "Could not open editor", &e.to_string());
                                }
                            }
                        }
                    }
                }
                id if id.starts_with("site:") => {
                    if let Some(site) = core.inner().domains.lock().unwrap().get(&id[5..]) {
                        let _ = core.inner().open_url(&format!(
                            "{}://{}",
                            if site.https { "https" } else { "http" },
                            site.hostname
                        ));
                    }
                }
                id if id.starts_with("service:") || id.starts_with("db:") => {
                    let service_id = id
                        .split_once(':')
                        .map(|(_, value)| value)
                        .unwrap_or_default();
                    // Off the main thread: a stop waits up to 10s and a start can take
                    // seconds, and the main thread is also the window's and the menu's.
                    let service_id = service_id.to_string();
                    let handle = app.clone();
                    std::thread::spawn(move || {
                        let running = core
                            .services()
                            .list()
                            .into_iter()
                            .find(|service| service.id == service_id)
                            .map(|service| service.running)
                            .unwrap_or(false);
                        if running {
                            let _ = handle.emit("ols:service-stop-requested", &service_id);
                            if let Err(e) = core.dispatch(CoreCommand::StopService {
                                id: service_id.clone(),
                            }) {
                                notify(
                                    &core,
                                    &e.problem,
                                    &format!(
                                        "{}\nFix: {}",
                                        e.cause,
                                        e.fix
                                            .as_deref()
                                            .unwrap_or("Try stopping the service again.")
                                    ),
                                );
                            }
                        } else {
                            if let Err(e) = core.dispatch(CoreCommand::StartService {
                                id: service_id.clone(),
                            }) {
                                notify(
                                    &core,
                                    &e.problem,
                                    &format!(
                                        "{}\nFix: {}",
                                        e.cause,
                                        e.fix
                                            .as_deref()
                                            .unwrap_or("Try starting the service again.")
                                    ),
                                );
                            }
                        }
                        refresh_tray(&handle, &core);
                    });
                }
                id if id.starts_with("server:") => {
                    // Off the main thread: switching the server re-applies the web stack.
                    let server = id[7..].to_string();
                    let handle = app.clone();
                    std::thread::spawn(move || {
                        let _ = core.dispatch(CoreCommand::SetSetting {
                            key: "web.server".into(),
                            value: serde_json::Value::String(server),
                        });
                        refresh_tray(&handle, &core);
                    });
                }
                "quit" => request_exit_or_confirm(app, core.clone()),
                _ => {}
            }
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show_main_window(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }
    builder.build(app)?;
    sync_status_icon(app, &menu_core);
    Ok(())
}

fn launch_version_manager() -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let sibling_vm = exe.parent().map(|d| d.join("ols-vm.exe"));
    let res = match sibling_vm {
        Some(vm_exe) if vm_exe.is_file() => std::process::Command::new(vm_exe).spawn(),
        _ => std::process::Command::new(exe)
            .arg("--version-manager")
            .spawn(),
    };
    res.map(|_| ()).map_err(|e| e.to_string())
}

#[tauri::command]
fn open_version_manager() -> Result<(), String> {
    launch_version_manager()
}

#[tauri::command]
async fn pathmgr_status() -> Result<ols_core::pathmgr::PathStatus, ols_core::error::Diagnostic> {
    tauri::async_runtime::spawn_blocking(|| {
        let paths = AppPaths::resolve();
        let rt = std::sync::Arc::new(ols_core::runtime::RuntimeManager::new(paths.clone()));
        ols_core::pathmgr::PathMgr::system(paths, rt).status()
    })
    .await
    .map_err(|e| ols_core::error::Diagnostic {
        problem: "Could not read Windows PATH status.".into(),
        cause: e.to_string(),
        fix: None,
    })?
}

#[tauri::command]
async fn pathmgr_revert_all() -> Result<ols_core::pathmgr::PathStatus, ols_core::error::Diagnostic>
{
    tauri::async_runtime::spawn_blocking(|| {
        let paths = AppPaths::resolve();
        let rt = std::sync::Arc::new(ols_core::runtime::RuntimeManager::new(paths.clone()));
        let mgr = ols_core::pathmgr::PathMgr::system(paths, rt);
        if ols_core::pathmgr::is_elevated() {
            mgr.revert_all(true)?;
        } else {
            version_manager::run_elevated_system_action("revert-all")?;
        }
        mgr.status()
    })
    .await
    .map_err(|e| ols_core::error::Diagnostic {
        problem: "Could not remove OLS from Windows PATH.".into(),
        cause: e.to_string(),
        fix: None,
    })?
}

#[tauri::command]
async fn pathmgr_repair() -> Result<ols_core::pathmgr::PathStatus, ols_core::error::Diagnostic> {
    tauri::async_runtime::spawn_blocking(|| {
        let paths = AppPaths::resolve();
        let rt = std::sync::Arc::new(ols_core::runtime::RuntimeManager::new(paths.clone()));
        ols_core::pathmgr::PathMgr::system(paths, rt).repair_path()
    })
    .await
    .map_err(|e| ols_core::error::Diagnostic {
        problem: "Could not add OLS to Windows PATH.".into(),
        cause: e.to_string(),
        fix: None,
    })?
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // Standalone PATH Version Manager & headless cleanup/elevation flags.
    if let Some(code) = version_manager::maybe_handle_args() {
        std::process::exit(code);
    }
    // Explorer "Ignore this project/site": write the marker and exit before anything
    // else starts (no window, no core, no daemon hand-over, no single-instance hop).
    if let Some(code) = ols_core::shell_menu::run_menu_action(std::env::args()) {
        std::process::exit(code);
    }
    let paths = AppPaths::resolve();
    paths
        .ensure_dirs()
        .expect("failed to create app directories");
    let migration_notes = paths.migrate_legacy();
    ols_core::logging::init(&paths.logs_dir());
    for note in &migration_notes {
        tracing::info!("{note}");
    }
    tracing::info!(version = env!("CARGO_PKG_VERSION"), home = %paths.root().display(), "OpenLocalServer starting");

    // One owner of the core at a time: a background `ols daemon` hands over to the app.
    ols_core::control::take_over_from_daemon(&paths);
    let settings = SettingsService::load(&paths).expect("failed to load settings");
    // Supervisor/runtimes are shared with `Core` so the setup hook below can subscribe to
    // their events and forward them to the webview — the UI shouldn't have to poll.
    let supervisor = Arc::new(ProcessSupervisor::new());
    let runtimes = Arc::new(RuntimeManager::new(paths.clone()));
    let core = Core::with_parts(
        settings,
        paths.clone(),
        supervisor.clone(),
        runtimes.clone(),
    );
    // §136: the `ols` command line talks to the app through this.
    if let Err(e) = ols_core::control::serve(core.clone(), &paths, "app") {
        tracing::warn!(error = %e, "the command-line control channel is not available");
    }
    // Check for --add-project argument on cold start
    let mut pending_add_path = None;
    let mut args_iter = std::env::args().skip(1);
    while let Some(arg) = args_iter.next() {
        if arg == "--add-project" {
            if let Some(path) = args_iter.next() {
                pending_add_path = Some(path);
            }
            break;
        }
    }
    let has_add_project = pending_add_path.is_some();
    if let Some(ref path) = pending_add_path {
        core.inner().set_pending_add_project(path.clone());
    }

    // The preference decides. A manual launch honours it exactly like the startup
    // entry does, so the toggle means what it says instead of only mattering at
    // login. `--minimized` still forces a hidden start for the rare case where the
    // preference is off and something else (a script, a shortcut) wants the tray.
    // If launched via Explorer to add a project, the window must be visible.
    let start_hidden = if has_add_project {
        false
    } else {
        ols_core::app::should_start_hidden(
            core.inner().setting_bool("startup.minimized", true),
            std::env::args(),
        )
    };
    ols_core::app::migrate_startup_entry();

    let setup_core = core.clone();
    let window_core = core.clone();
    // ols_core::logging::init() above already installs the global tracing subscriber
    // (JSON, redacted, to disk — §118/§141). tauri-plugin-log would try to install a
    // second global logger and panic on startup, so it is intentionally not used here.
    let builder = tauri::Builder::default();
    #[cfg(debug_assertions)]
    let builder = builder.plugin(tauri_plugin_mcp_bridge::init());
    builder
        .plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
            show_main_window(app);
            let mut pending_add = None;
            let mut args_iter = args.into_iter().skip(1);
            while let Some(arg) = args_iter.next() {
                if arg == "--add-project" {
                    if let Some(path) = args_iter.next() {
                        pending_add = Some(path);
                    }
                    break;
                }
            }
            if let Some(path) = pending_add {
                if let Some(core) = app.try_state::<Core>().map(|c| c.inner().clone()) {
                    core.set_pending_add_project(path.clone());
                }
                let _ = app.emit("ols:navigate", "projects");
                let _ = app.emit("ols:add-project", path);
            }
            // A second launch is also a moment to be sure the mark matches reality —
            // it is the one user action that reaches an app whose window was hidden,
            // so this is also when the taskbar entry first becomes worth colouring.
            if let Some(core) = app.try_state::<Core>().map(|c| c.inner().clone()) {
                let handle = app.clone();
                tauri::async_runtime::spawn(async move {
                    sync_status_icon(&handle, &core);
                    sync_tray_tooltip(&handle, &core);
                });
            }
        }))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_fs::init())
        .manage(core)
        .manage(AutoFixTrigger(std::sync::Arc::new(tokio::sync::Notify::new())))
        .setup(move |app| {
            // The dev-only MCP bridge's permission, granted only where the bridge itself is
            // registered. Kept out of `capabilities/` so a release build never lists it.
            #[cfg(debug_assertions)]
            app.add_capability(include_str!("../dev-capabilities/mcp-bridge.json"))?;
            let core = setup_core;
            let confirmation_app = app.handle().clone();
            let confirmation_core = core.clone();
            let confirmation_ready_app = app.handle().clone();
            app.listen("ols:tray-confirmation-ui-ready", move |_| {
                let pending_action = match TRAY_CONFIRMATION_WINDOW_STATE.lock() {
                    Ok(mut state) => {
                        state.ui_ready = true;
                        state.pending_action.take()
                    }
                    Err(error) => {
                        tracing::error!(error = %error, "the tray confirmation window state is unavailable");
                        return;
                    }
                };
                if let Some(action) = pending_action {
                    send_tray_confirmation_action(&confirmation_ready_app, &action);
                }
            });

            let confirmation_show_app = app.handle().clone();
            app.listen("ols:tray-confirmation-show-ready", move |_| {
                if let Some(window) = confirmation_show_app.get_webview_window("tray-confirmation")
                {
                    if let Err(error) = window.show() {
                        tracing::warn!(error = %error, "the themed tray confirmation window could not be shown");
                    }
                    if let Err(error) = window.set_focus() {
                        tracing::warn!(error = %error, "the themed tray confirmation window could not be focused");
                    }
                    if let Err(error) = window.emit("ols:tray-confirmation-animate", ()) {
                        tracing::warn!(error = %error, "the tray confirmation entrance animation could not be started");
                    }
                    play_tray_confirmation_sound(&confirmation_show_app, TrayConfirmationSound::Open);
                } else {
                    tracing::error!("the preloaded tray confirmation window is unavailable");
                }
            });

            let confirmation_response_app = app.handle().clone();
            app.listen("ols:tray-confirmation-response", move |event| {
                let response = match serde_json::from_str::<TrayConfirmationResponse>(event.payload())
                {
                    Ok(response) => response,
                    Err(error) => {
                        tracing::warn!(error = %error, "the tray confirmation response could not be parsed");
                        return;
                    }
                };
                play_tray_confirmation_sound(
                    &confirmation_response_app,
                    if response.confirmed {
                        TrayConfirmationSound::Confirm
                    } else {
                        TrayConfirmationSound::Cancel
                    },
                );
                if let Some(window) =
                    confirmation_response_app.get_webview_window("tray-confirmation")
                {
                    if let Err(error) = window.hide() {
                        tracing::warn!(error = %error, "the tray confirmation window could not be hidden");
                    }
                }
                if !response.confirmed {
                    return;
                }
                match response.action.as_str() {
                    "stop-all" => start_tray_bulk_action(
                        &confirmation_app,
                        &confirmation_core,
                        TrayBulkAction::Stop,
                    ),
                    "quit" => begin_shutdown(&confirmation_app, confirmation_core.clone()),
                    _ => tracing::warn!(
                        action = %response.action,
                        "the tray confirmation returned an unknown action"
                    ),
                }
            });

            // The theme lives in the UI (localStorage, no core counterpart), so the
            // UI reports the resolved theme and the native marks follow it. Seeded
            // from the OS so the tray is not painted light for a frame on a dark
            // desktop before the webview answers.
            if let Some(window) = app.get_webview_window("main") {
                if let Ok(theme) = window.theme() {
                    THEME_IS_DARK.store(matches!(theme, tauri::Theme::Dark), Ordering::Relaxed);
                }
            }

            // Desktop alerts are raised by the app itself, under its own Windows identity
            // and wearing the mark the tray is currently painting — without both, a toast
            // arrives as "Windows PowerShell" or with no icon at all.
            let alert_dir = core.inner().paths.data_dir();
            notify::init(
                &app.config().identifier.clone(),
                &app
                    .config()
                    .product_name
                    .clone()
                    .unwrap_or_else(|| "OLS".to_string()),
                &alert_dir,
                THEME_IS_DARK.load(Ordering::Relaxed),
            );
            let theme_alert_dir = alert_dir.clone();

            let theme_handle = app.handle().clone();
            let theme_core = core.clone();
            app.listen("ols:theme", move |event| {
                let dark = match event.payload() {
                    "\"dark\"" => true,
                    "\"light\"" => false,
                    _ => return,
                };
                set_theme_icon(&theme_handle, &theme_core, dark);
                // An alert raised after this carries the new colourway too.
                notify::set_theme(&theme_alert_dir, dark);
            });

            let process_handle = app.handle().clone();
            let process_core = core.clone();
            let mut process_events = supervisor.subscribe();
            tauri::async_runtime::spawn(async move {
                while let Ok(event) = process_events.recv().await {
                    let _ = process_handle.emit("process-event", &event);
                    if let ProcessEvent::StateChanged { id, .. } = &event {
                        if let Some(service_id) =
                            process_core.services().service_id_for_process(*id)
                        {
                            process_core
                                .services()
                                .publish_current_state(&service_id);
                        }
                    }
                    // A service that dies on its own changes what the tray and
                    // taskbar mark should say.
                    sync_status_icon(&process_handle, &process_core);
                    sync_tray_tooltip(&process_handle, &process_core);
                    // §119: tell the user when something they rely on dies while the window is hidden.
                    // In-app unexpected exits are reported with full intent tracking, log lines and
                    // Restart actions by `diagnosticsNotify.ts`.
                    if let ProcessEvent::StateChanged {
                        id,
                        state: ProcessState::Crashed | ProcessState::Failed,
                    } = &event
                    {
                        let window_visible = process_handle
                            .get_webview_window("main")
                            .and_then(|w| w.is_visible().ok())
                            .unwrap_or(false);
                        let service_id = process_core.services().service_id_for_process(*id);
                        let desired_stopped = service_id.as_deref().map(|sid| {
                            process_core.services().desired_state(sid) == ols_core::service::DesiredState::Stopped
                        }).unwrap_or(false);
                        if !SHUTDOWN_IN_PROGRESS.load(Ordering::Relaxed)
                            && !TRAY_OPERATION_IN_PROGRESS.load(Ordering::Relaxed)
                            && !window_visible
                            && !desired_stopped
                        {
                            let name = process_core
                                .supervisor()
                                .snapshot()
                                .into_iter()
                                .find(|p| p.id == *id)
                                .map(|p| p.name)
                                .unwrap_or_default();
                            notify(
                                &process_core,
                                "A process stopped unexpectedly",
                                &name,
                            );
                        }
                    }
                }
            });

            let confirmation_window = WebviewWindowBuilder::new(
                app,
                "tray-confirmation",
                WebviewUrl::App("index.html".into()),
            )
            .title("OpenLocalServer")
            .inner_size(430.0, 226.0)
            .resizable(false)
            .decorations(false)
            .transparent(false)
            .always_on_top(true)
            .visible(false)
            .center()
            .initialization_script("window.location.hash = '#tray-confirmation';")
            .build()?;
            if let Some(icon) = app.default_window_icon() {
                confirmation_window.set_icon(icon.clone())?;
            }

            let service_status_handle = app.handle().clone();
            let service_status_core = core.clone();
            let mut service_status_events = core.services().subscribe_status_events();
            tauri::async_runtime::spawn(async move {
                while let Some(event) =
                    ols_core::service::next_service_state_event(&mut service_status_events).await
                {
                    let _ = service_status_handle.emit("service-status-event", &event);
                    refresh_tray(&service_status_handle, &service_status_core);
                }
            });

            // Terminal output goes straight to the webview (xterm.js draws it).
            let terminal_handle = app.handle().clone();
            let mut terminal_events = core.inner().terminals.subscribe();
            tauri::async_runtime::spawn(async move {
                while let Some(event) = ols_core::terminal::next_event(&mut terminal_events).await {
                    let _ = terminal_handle.emit("terminal-event", &event);
                }
            });

            let auto_fix_trigger = app.state::<AutoFixTrigger>().0.clone();

            let runtime_handle = app.handle().clone();
            let runtime_core = core.clone();
            let runtime_trigger = auto_fix_trigger.clone();
            let mut runtime_events = runtimes.subscribe();
            tauri::async_runtime::spawn(async move {
                while let Ok(event) = runtime_events.recv().await {
                    let _ = runtime_handle.emit("runtime-event", &event);
                    match &event {
                        RuntimeEvent::Installed { id, version, .. } => {
                            notify(
                                &runtime_core,
                                "Installed",
                                &format!("{id} {version} is ready"),
                            );
                            runtime_trigger.notify_one();
                        }
                        RuntimeEvent::Failed {
                            id,
                            version,
                            message,
                        } => notify(
                            &runtime_core,
                            "Install failed",
                            &format!("{id} {version}: {message}"),
                        ),
                        // A stop is deliberate — say so, don't style it as a failure.
                        RuntimeEvent::Cancelled { id, version } => notify(
                            &runtime_core,
                            "Install stopped",
                            &format!("{id} {version} download was stopped"),
                        ),
                        _ => {}
                    }
                }
            });

            let projects_handle = app.handle().clone();
            let projects_core = core.clone();
            let projects_trigger = auto_fix_trigger.clone();
            let mut project_events = core.inner().subscribe_project_events();
            tauri::async_runtime::spawn(async move {
                while project_events.recv().await.is_ok() {
                    let _ = projects_handle.emit("projects-changed", ());
                    projects_trigger.notify_one();
                    refresh_tray(&projects_handle, &projects_core);
                }
            });

            // §164: background tasks (site bundle export / import) publish their whole
            // view on every change, so the Processes page renders straight from the event
            // and re-reads the list if it ever falls behind.
            let task_handle = app.handle().clone();
            let task_core = core.clone();
            let mut task_events = core.inner().tasks.subscribe();
            tauri::async_runtime::spawn(async move {
                while let Ok(event) = task_events.recv().await {
                    let _ = task_handle.emit("task-event", &event);
                    if let ols_core::tasks::TaskEvent::Finished { task } = &event {
                        if task.problems.is_empty() {
                            notify(
                                &task_core,
                                if task.state == ols_core::tasks::TaskState::Cancelled {
                                    "Task stopped"
                                } else {
                                    "Task finished"
                                },
                                &task.title,
                            );
                        }
                    }
                }
            });

            // §167: Docker live updates. The core only sends while the Docker page is open
            // (`docker_watch`), so this idle forwarder costs nothing otherwise.
            let docker_handle = app.handle().clone();
            let mut docker_events = core.inner().docker.subscribe();
            tauri::async_runtime::spawn(async move {
                loop {
                    match docker_events.recv().await {
                        Ok(()) | Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                            let _ = docker_handle.emit("docker-event", ());
                        }
                        Err(_) => break,
                    }
                }
            });

            // Quick App runs: notify once when each finishes.
            let run_core = core.clone();
            std::thread::spawn(move || {
                let mut announced = std::collections::HashSet::new();
                loop {
                    std::thread::sleep(Duration::from_secs(2));
                    for run in run_core.inner().runs.list() {
                        if run.finished_ms.is_some() && announced.insert(run.id.clone()) {
                            let (title, body) = match run.error {
                                None => (
                                    format!("{} is ready", run.app_name),
                                    run.open_url.clone().unwrap_or_default(),
                                ),
                                Some(e) => (format!("{} failed", run.app_name), e),
                            };
                            notify(&run_core, &title, &body);
                        }
                    }
                }
            });

            build_tray(app.handle(), core.clone())?;
            // §122: the tray, taskbar and in-app mark must also follow the paths
            // that never touch the IPC command or the tray menu — `ols stop` over
            // the control channel, the scheduler, and services that die on their
            // own — so the state is re-checked on a slow clock.
            let status_handle = app.handle().clone();
            let status_core = core.clone();
            std::thread::spawn(move || loop {
                std::thread::sleep(Duration::from_secs(2));
                if SHUTDOWN_IN_PROGRESS.load(Ordering::SeqCst) {
                    break;
                }
                // Also applies a menu swap that was held back while the popup was open,
                // and picks up services that died on their own.
                refresh_tray(&status_handle, &status_core);
            });
            // §106: scheduled tasks run while the app is open.
            ols_core::scheduler::start_clock(core.inner());

            // The window is created hidden and only revealed once the UI has painted
            // (see `reveal_window_on_ui_ready`), unless the user asked to start
            // minimized — then it stays in the tray until they open it.
            if start_hidden {
                // Say so, or a launch with no window reads as an app that failed to
                // start. The tray icon can also be in the Windows overflow area,
                // which is invisible until the user opens it.
                let hidden_core = core.clone();
                std::thread::spawn(move || {
                    // Give the tray icon a moment to exist under its own taskbar entry.
                    std::thread::sleep(Duration::from_secs(2));
                    notify(
                        &hidden_core,
                        "Running in the system tray",
                        "OpenLocalServer started minimized. Click the tray icon to open the window.",
                    );
                });
            } else {
                reveal_window_on_ui_ready(app.handle());
            }
            // §121: start what the user asked to have started with the app.
            let autostart_core = core.clone();
            let auto_fix_app = app.handle().clone();
            let startup_trigger = auto_fix_trigger.clone();
            std::thread::spawn(move || {
                autostart_core.inner().run_autostart();
                let _ = auto_fix_app.emit("ols:autostart-complete", ());
                sync_status_icon(&auto_fix_app, &autostart_core);
                sync_tray_tooltip(&auto_fix_app, &autostart_core);
                startup_trigger.notify_one();
            });
            // Event-driven auto-fix worker: wakes on a trigger or the slow fallback timer.
            let worker_core = core.clone();
            let worker_app = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                loop {
                    tokio::select! {
                        _ = auto_fix_trigger.notified() => {}
                        _ = tokio::time::sleep(AUTO_FIX_FALLBACK) => {}
                    }
                    // Debounce, then drain notifications that arrived meanwhile.
                    tokio::time::sleep(AUTO_FIX_DEBOUNCE).await;
                    let _ = tokio::time::timeout(Duration::ZERO, auto_fix_trigger.notified()).await;
                    let core = worker_core.clone();
                    let app = worker_app.clone();
                    // Fixes can wait on child processes for minutes, so stay off the async threads.
                    let results = tauri::async_runtime::spawn_blocking(move || run_auto_fix(&core, &app, false))
                    .await;
                    if let Err(error) = results {
                        tracing::warn!(error = %error, "the diagnostics auto-fix worker crashed");
                    }
                }
            });
            Ok(())
        })
        .on_window_event(move |window, event| {
            if window.label() == "tray-confirmation" {
                if let WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                if let Err(error) = window.hide() {
                    tracing::warn!(error = %error, "the tray confirmation window could not be hidden");
                }
                }
                return;
            }
            // §120: closing the window keeps the servers running in the tray.
            if window.label() != "main" {
                return;
            }
            if let WindowEvent::CloseRequested { api, .. } = event {
                if window_core
                .inner()
                .setting_bool("startup.close_to_tray", true)
                {
                api.prevent_close();
                let _ = window.hide();
                } else {
                api.prevent_close();
                if let Err(error) = window.hide() {
                    tracing::warn!(error = %error, "the main window could not be hidden before exit confirmation");
                }
                request_exit_or_confirm(&window.app_handle(), window_core.clone());
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            run_command,
            run_health_check,
            request_exit,
            open_version_manager,
            pathmgr_status,
            pathmgr_revert_all,
            pathmgr_repair
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

#[cfg(test)]
mod capability_tests {
    /// The release capability: no debug-only MCP bridge, and no file-system path the webview
    /// can read or write on its own. Files are reached only through a file the user picked in
    /// a dialog (the dialog plugin adds that one path to the fs scope at runtime).
    #[test]
    fn the_release_capability_grants_no_dev_bridge_and_no_static_fs_paths() {
        let text = include_str!("../capabilities/default.json");
        let cap: serde_json::Value = serde_json::from_str(text).unwrap();
        let perms = cap["permissions"].as_array().unwrap();
        assert!(
            !perms
                .iter()
                .any(|p| p.as_str().is_some_and(|s| s.starts_with("mcp-bridge"))),
            "mcp-bridge belongs to dev-capabilities only"
        );
        for p in perms {
            let id = p
                .as_str()
                .or_else(|| p["identifier"].as_str())
                .unwrap_or_default();
            if id.starts_with("fs:") {
                assert!(
                    p.is_string(),
                    "{id} must not carry a static path scope (it allowed every .json on disk): {p}"
                );
            }
            assert_ne!(id, "fs:default");
            assert!(!id.starts_with("fs:scope"), "{id}");
        }
        // The dev capability is valid JSON naming only the bridge.
        let dev: serde_json::Value =
            serde_json::from_str(include_str!("../dev-capabilities/mcp-bridge.json")).unwrap();
        assert_eq!(
            dev["permissions"],
            serde_json::json!(["mcp-bridge:default"])
        );
    }
}
