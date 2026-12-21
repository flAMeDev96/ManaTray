//! The Tauri app: tray icon, panel window, and background refresh.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{
    AppHandle, Emitter, LogicalSize, Manager, PhysicalPosition, PhysicalSize, State, WebviewWindow,
    WindowEvent,
};

use crate::config;
use crate::model::Snapshot;
use crate::placement::{Area, Placement, Saved, Size};
use crate::providers;
use crate::secrets::Secret;
use crate::state::AppState;
use crate::tray;

const TRAY_ID: &str = "main";
const PANEL: &str = "panel";

/// State for showing/hiding via tray click.
///
/// Clicking the tray icon while the panel is open causes the panel to lose
/// focus on mouse-down and hide itself. The click only fires on mouse-up.
/// Therefore we record on mouse-down whether the panel was open (or had
/// just been open) and decide on mouse-up accordingly.
#[derive(Default)]
struct PanelState {
    hidden_at: Mutex<Option<Instant>>,
    open_at_press: Mutex<bool>,
    /// With `--show`: panel does not hide on focus loss (test mode).
    test_pinned: bool,
    /// Widget position (freely moved, see placement.rs); `None` = flyout at tray.
    placement: Mutex<Option<Placement>>,
    /// What belongs into `panel.json`. Usually `stored.position` equals
    /// `placement`; they differ while the widget's monitor is unplugged (shown
    /// as a flyout for now, but the file keeps the position).
    stored: Mutex<Saved>,
    /// While dragging the title bar (started from the panel, see `start_drag`),
    /// moves count as user intent. Other moves (Windows on DPI or monitor
    /// changes) do not change anything.
    drag_until: Mutex<Option<Instant>>,
    /// Until when size changes are our own doing (`set_size`), not the user's.
    own_resize_until: Mutex<Option<Instant>>,
    /// Last size change by the user (dragging an edge).
    resized_at: Mutex<Option<Instant>>,
    /// Serialize saves so they never overlap (one file, one writer).
    save_lock: Mutex<()>,
    /// Is a delayed save queued?
    save_pending: Mutex<bool>,
    /// When the panel last lost focus (for tray clicks in widget mode).
    blurred_at: Mutex<Option<Instant>>,
}

impl PanelState {
    /// Does the panel stay open when clicking elsewhere?
    fn keep_open(&self) -> bool {
        self.test_pinned || self.placement.lock().unwrap().is_some()
    }

    fn is_widget(&self) -> bool {
        self.placement.lock().unwrap().is_some()
    }

    /// Change mode (pin/unpin/monitor missing). Also ends a running drag, so
    /// late move events cannot turn the panel back into a widget.
    fn set_mode(&self, placement: Option<Placement>) {
        *self.drag_until.lock().unwrap() = None;
        *self.placement.lock().unwrap() = placement;
    }

    /// Changes what is stored, via a closure: `panel.update(|s| s.compact = true)`.
    /// `impl FnOnce(...)` accepts any closure that is called exactly once.
    fn update(&self, change: impl FnOnce(&mut Saved)) {
        change(&mut self.stored.lock().unwrap());
    }

    /// Writes `stored` to disk now. Always the current state is written, so it
    /// does not matter which of several queued saves gets there first.
    /// Lock order everywhere: `save_lock`, then the other mutexes.
    fn persist(&self) {
        let _guard = self.save_lock.lock().unwrap();
        self.write_locked();
    }

    /// Writes the queued delayed save, if there still is one. The check happens
    /// under the save lock, so exiting waits for a write that is just running.
    fn flush_pending(&self) {
        let _guard = self.save_lock.lock().unwrap();
        let pending = *self.save_pending.lock().unwrap();
        if pending {
            self.write_locked();
        }
    }

    /// Only call while holding `save_lock`.
    fn write_locked(&self) {
        *self.save_pending.lock().unwrap() = false;
        let stored = *self.stored.lock().unwrap();
        let _ = crate::placement::save(&stored);
    }

    /// The next moments' size changes come from us (see `user_resized`).
    fn expect_own_resize(&self) {
        *self.own_resize_until.lock().unwrap() = Some(Instant::now() + Duration::from_millis(150));
        *self.resized_at.lock().unwrap() = None;
    }
}

/// Saves the panel state shortly after the last change, not on every pixel
/// while the user drags.
fn save_soon(app: &AppHandle) {
    let panel = app.state::<PanelState>();
    // `replace` sets the new value and returns the previous one.
    let already = std::mem::replace(&mut *panel.save_pending.lock().unwrap(), true);
    if !already {
        let app = app.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(600));
            app.state::<PanelState>().flush_pending();
        });
    }
}

// ---------------------------------------------------------------------------
// Commands that the panel can call via `invoke("name")`.
// `State<...>` retrieves the state registered with `app.manage(...)`.
// ---------------------------------------------------------------------------

#[tauri::command]
fn get_snapshot(state: State<'_, Arc<AppState>>) -> Snapshot {
    state.snapshot()
}

#[tauri::command]
fn refresh_now(state: State<'_, Arc<AppState>>) {
    request_refresh(&state);
}

/// Manual refresh, skipped if one is already running.
/// (Otherwise `Notify` would remember the permit and immediately
/// query all providers a second time right after.)
fn request_refresh(state: &AppState) {
    if !state.is_refreshing() {
        state.refresh_now.notify_one();
    }
}

#[tauri::command]
fn hide_panel(window: WebviewWindow) {
    let _ = window.hide();
}

/// Is the panel currently a widget (freely placed, stays open)?
#[tauri::command]
fn get_pinned(panel: State<'_, PanelState>) -> bool {
    panel.placement.lock().unwrap().is_some()
}

/// Pin button in the panel: `true` = pin at current position (widget),
/// `false` = return to flyout at tray (saved position is deleted).
#[tauri::command]
fn set_pinned(pinned: bool, window: WebviewWindow, app: AppHandle) {
    let panel = app.state::<PanelState>();
    let placement = if pinned {
        // Position unknown: better to change nothing than delete a saved one.
        let Ok(p) = window.inner_position() else {
            return;
        };
        Some(Placement { x: p.x, y: p.y })
    } else {
        None
    };
    panel.set_mode(placement);
    panel.update(|stored| stored.position = placement);
    panel.persist();
    // Widget = normal window; flyout = always on top (like Windows flyouts).
    let _ = window.set_always_on_top(placement.is_none());
    let _ = app.emit("panel-pinned", placement.is_some());
}

/// Is the compact view (one line per quota) active?
#[tauri::command]
fn get_compact(panel: State<'_, PanelState>) -> bool {
    panel.stored.lock().unwrap().compact
}

/// Switch between the normal and the compact view. Each view has its own size.
#[tauri::command]
fn set_compact(compact: bool, window: WebviewWindow, app: AppHandle) {
    let panel = app.state::<PanelState>();
    panel.update(|stored| stored.compact = compact);
    panel.persist();
    resize_for_view(&app, &window);
}

/// "Start with Windows" for the settings view.
#[derive(Clone, serde::Serialize)]
struct Autostart {
    enabled: bool,
    /// Not available in debug builds (would start target\debug).
    available: bool,
}

#[tauri::command]
fn get_autostart(app: AppHandle) -> Autostart {
    let enabled = autostart_enabled();
    // It may have been changed in the Windows settings: keep the menu in sync.
    let _ = app.state::<TrayMenu>().autostart.set_checked(enabled);
    Autostart {
        enabled,
        available: !cfg!(debug_assertions),
    }
}

#[tauri::command]
fn set_autostart(enabled: bool, app: AppHandle) -> Result<(), String> {
    apply_autostart(&app, enabled)
}

/// The panel reports: mouse button pressed on the title bar. From now on,
/// moves count as user intent, and Windows takes over dragging.
#[tauri::command]
fn start_drag(window: WebviewWindow, app: AppHandle) {
    *app.state::<PanelState>().drag_until.lock().unwrap() =
        Some(Instant::now() + Duration::from_secs(3));
    // Windows reports no "drag finished" through Tauri, so watch the mouse
    // button: while it is held (even without moving), the drag stays active;
    // shortly after release it ends. Gives up after two minutes.
    std::thread::spawn(move || {
        let started = Instant::now();
        loop {
            std::thread::sleep(Duration::from_millis(50));
            let held = mouse_button_down() && started.elapsed() < Duration::from_secs(120);
            let panel = app.state::<PanelState>();
            let mut drag = panel.drag_until.lock().unwrap();
            // `None`: the drag was ended elsewhere (mode change, programmatic move).
            let Some(until) = *drag else { return };
            if held {
                *drag = Some(until.max(Instant::now() + Duration::from_secs(1)));
            } else {
                // Short grace period for the last move event after release.
                *drag = Some(until.min(Instant::now() + Duration::from_millis(500)));
                return;
            }
        }
    });
    let _ = window.start_dragging();
}

/// Looks up the secret for an *active* provider (Claude sessionKey, HF token,
/// Magnific key). Disabled providers are never read or modified.
fn secret(provider: &str, state: &AppState) -> Result<&'static Secret, String> {
    if !state.is_active(provider) {
        return Err(tr!(
            "Dieser Anbieter ist ausgeschaltet",
            "This provider is disabled"
        ));
    }
    providers::secret_for(provider).ok_or_else(|| {
        tr!(
            "Dieser Anbieter hat keinen Zugang zum Eintragen",
            "This provider doesn't use a manually entered credential"
        )
    })
}

/// Result of a sign-in, emitted to the panel as the "login-finished" event.
#[derive(Clone, serde::Serialize)]
struct LoginFinished {
    card_id: String,
    ok: bool,
}

/// Launches the provider's official sign-in program (own console window,
/// opens browser). Refreshes immediately once it exits.
///
/// `async`: Tauri then runs the command off the main thread. Program lookup,
/// spawning, and waiting also run in `spawn_blocking` (for blocking work).
#[tauri::command]
async fn start_login(
    card_id: String,
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
) -> Result<(), String> {
    let state = state.inner().clone();
    let (st, id) = (state.clone(), card_id.clone());
    let (target, mut child) = tauri::async_runtime::spawn_blocking(move || {
        let command = match st.login_command(&id) {
            Some(Ok(command)) => command,
            Some(Err(err)) => return Err(format!("{err:#}")),
            None => {
                return Err(tr!(
                    "Dieser Anbieter hat kein Login-Programm",
                    "This provider has no sign-in program"
                ));
            }
        };
        let target = command.lock_key();
        if !st.begin_login(&target, &id) {
            return Err(tr!("Anmeldung läuft bereits", "Sign-in already running"));
        }
        match crate::login::spawn(&command) {
            Ok(child) => Ok((target, child)),
            Err(err) => {
                st.end_login(&target);
                Err(format!("{err:#}"))
            }
        }
    })
    .await
    .map_err(|_| {
        tr!(
            "Anmeldung ließ sich nicht starten",
            "Could not start sign-in"
        )
    })??;

    // Panel shows "Sign-in running ..." (status is in the snapshot).
    let _ = app.emit("snapshot", state.snapshot());
    // Wait for exit without blocking anything.
    tauri::async_runtime::spawn_blocking(move || {
        let ok = child.wait().is_ok_and(|status| status.success());
        state.end_login(&target);
        if ok {
            state.signed_in(&card_id);
        }
        let _ = app.emit("login-finished", LoginFinished { card_id, ok });
        let _ = app.emit("snapshot", state.snapshot());
        state.refresh_now.notify_one();
    });
    Ok(())
}
/// Opens the page where the user creates the provider's API key/token.
/// The URL comes from a fixed list (login.rs), never from the panel.
#[tauri::command]
fn open_key_page(
    kind: String,
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;
    if !state.is_active(&kind) {
        return Err(tr!(
            "Dieser Anbieter ist ausgeschaltet",
            "This provider is turned off"
        ));
    }
    let url = crate::login::key_page(&kind, &state.config).ok_or_else(|| {
        tr!(
            "Keine Seite für diesen Anbieter",
            "No page for this provider"
        )
    })?;
    app.opener().open_url(url, None::<&str>).map_err(|_| {
        tr!(
            "Browser ließ sich nicht öffnen",
            "Could not open the browser"
        )
    })
}

/// The panel reports the card order (on startup and after each drag);
/// the tray icon then shows the top card.
#[tauri::command]
fn set_order(ids: Vec<String>, app: AppHandle, state: State<'_, Arc<AppState>>) {
    if state.set_order(ids) {
        update_tray(&app, &state.snapshot());
    }
}

/// Switch language ("auto", "de", "en"): apply immediately, relabel tray menu
/// and panel, re-fetch values (error messages are produced during fetch), and
/// save the choice in the configuration.
#[tauri::command]
fn set_language(
    setting: String,
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
) -> Result<(), String> {
    if !matches!(setting.as_str(), "auto" | "de" | "en") {
        return Err(tr!("Unbekannte Sprache", "Unknown language"));
    }
    let changed = state.set_language(&setting);
    if changed {
        relabel_tray(&app);
        // Error messages and labels are generated during fetch: refresh now.
        state.refresh_now.notify_one();
    }
    publish(&app, &state.snapshot());
    // In safe mode (broken file), do not write to the file:
    // the choice then only applies until restart.
    if state.config.all_disabled {
        return Err(tr!(
            "Konfiguration fehlerhaft – Sprache gilt nur bis zum Neustart",
            "Configuration invalid – language applies until restart"
        ));
    }
    config::save_language(&setting).map_err(|e| format!("{e:#}"))
}

/// Is a secret saved in Credential Manager for this provider?
/// The value itself is never sent back to the panel, only yes/no.
#[tauri::command]
fn secret_saved(provider: String, state: State<'_, Arc<AppState>>) -> Result<bool, String> {
    let saved = secret(&provider, &state)?
        .load()
        .map_err(|e| format!("{e:#}"))?;
    Ok(saved.is_some())
}

/// Saves the secret and refreshes immediately.
/// A `Result<_, String>` arrives in the panel as a rejected Promise with the message.
#[tauri::command]
fn set_secret(
    provider: String,
    value: String,
    state: State<'_, Arc<AppState>>,
) -> Result<(), String> {
    secret(&provider, &state)?
        .store(&value)
        .map_err(|e| format!("{e:#}"))?;
    state.refresh_now.notify_one();
    Ok(())
}

#[tauri::command]
fn clear_secret(provider: String, state: State<'_, Arc<AppState>>) -> Result<(), String> {
    secret(&provider, &state)?
        .delete()
        .map_err(|e| format!("{e:#}"))?;
    state.refresh_now.notify_one();
    Ok(())
}

/// Starts the tray app. With `show_on_start` (option `--show`), the panel
/// is visible immediately, handy for testing.
pub fn run(show_on_start: bool) {
    let (config, config_error) = config::load();
    let state = Arc::new(AppState::new(config, config_error));
    let saved = crate::placement::load();

    tauri::Builder::default()
        // Must be the first plugin: if the app is launched a second time,
        // the new instance exits and the running one opens its panel.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            show_panel(app, None, true);
        }))
        // Opens web pages in the default browser (only from Rust, with fixed URLs).
        .plugin(tauri_plugin_opener::init())
        .manage(state.clone())
        .manage(PanelState {
            test_pinned: show_on_start,
            placement: Mutex::new(saved.position),
            stored: Mutex::new(saved),
            ..Default::default()
        })
        .invoke_handler(tauri::generate_handler![
            get_snapshot,
            refresh_now,
            hide_panel,
            secret_saved,
            set_secret,
            clear_secret,
            set_language,
            set_order,
            start_login,
            open_key_page,
            get_pinned,
            set_pinned,
            get_compact,
            set_compact,
            get_autostart,
            set_autostart,
            start_drag
        ])
        .setup(move |app| {
            build_tray(app.handle())?;
            setup_panel(app.handle());
            spawn_refresh_loop(app.handle().clone(), state.clone());
            // Placed as a widget: show immediately at its last position.
            let widget = app
                .state::<PanelState>()
                .placement
                .lock()
                .unwrap()
                .is_some();
            if show_on_start {
                show_panel(app.handle(), None, true);
            } else if widget {
                // Without focus: on Windows startup the widget should not interrupt anything.
                show_panel(app.handle(), None, false);
            }
            Ok(())
        })
        // `build` + `run` instead of just `run`: lets us react to shutdown.
        .build(tauri::generate_context!())
        .expect(trs!(
            "Tauri-App konnte nicht starten",
            "Tauri app failed to start"
        ))
        .run(|app, event| {
            // On exit, immediately persist any pending position save.
            if let tauri::RunEvent::Exit = event {
                app.state::<PanelState>().flush_pending();
            }
        });
}

/// The tray menu items so they can be relabeled on language change
/// (`app.manage` stores them in app state).
struct TrayMenu {
    open: MenuItem<tauri::Wry>,
    refresh: MenuItem<tauri::Wry>,
    config: MenuItem<tauri::Wry>,
    autostart: CheckMenuItem<tauri::Wry>,
    quit: MenuItem<tauri::Wry>,
}

/// Tray menu texts in the current language.
fn tray_labels() -> [&'static str; 5] {
    // In debug builds autostart would point to target\debug (with a console window),
    // so it is disabled there. `cfg!(...)` is a compile-time bool: true/false.
    let autostart = if cfg!(debug_assertions) {
        trs!(
            "Mit Windows starten (nur Release-Build)",
            "Start with Windows (release build only)"
        )
    } else {
        trs!("Mit Windows starten", "Start with Windows")
    };
    [
        trs!("Panel öffnen", "Open panel"),
        trs!("Jetzt aktualisieren", "Refresh now"),
        trs!("Konfiguration öffnen", "Open configuration"),
        autostart,
        trs!("Beenden", "Quit"),
    ]
}

fn relabel_tray(app: &AppHandle) {
    let menu = app.state::<TrayMenu>();
    let [open, refresh, config, autostart, quit] = tray_labels();
    let _ = menu.open.set_text(open);
    let _ = menu.refresh.set_text(refresh);
    let _ = menu.config.set_text(config);
    let _ = menu.autostart.set_text(autostart);
    let _ = menu.quit.set_text(quit);
}

fn build_tray(app: &AppHandle) -> tauri::Result<()> {
    // An array can be unpacked directly into individual variables ("destructuring").
    let [
        open_text,
        refresh_text,
        config_text,
        autostart_text,
        quit_text,
    ] = tray_labels();
    let open = MenuItem::with_id(app, "open", open_text, true, None::<&str>)?;
    let refresh = MenuItem::with_id(app, "refresh", refresh_text, true, None::<&str>)?;
    let config = MenuItem::with_id(app, "config", config_text, true, None::<&str>)?;
    let release = !cfg!(debug_assertions);
    let autostart_on = autostart_enabled();
    let autostart = CheckMenuItem::with_id(
        app,
        "autostart",
        autostart_text,
        release,
        autostart_on,
        None::<&str>,
    )?;
    let quit = MenuItem::with_id(app, "quit", quit_text, true, None::<&str>)?;
    let separator = PredefinedMenuItem::separator(app)?;
    let menu = Menu::with_items(
        app,
        &[&open, &refresh, &config, &autostart, &separator, &quit],
    )?;
    // Menu items are internally shared handles: `clone()` only copies the handle.
    app.manage(TrayMenu {
        open: open.clone(),
        refresh: refresh.clone(),
        config: config.clone(),
        autostart: autostart.clone(),
        quit: quit.clone(),
    });

    TrayIconBuilder::with_id(TRAY_ID)
        .icon(tray::icon(
            tray::TrayState::Unknown,
            tray::icon_size(tray_scale(app)),
            crate::look::taskbar_color().1,
        ))
        .tooltip(trs!("ManaTray – lädt …", "ManaTray – loading …"))
        .menu(&menu)
        // Left-click opens the panel, right-click opens the menu.
        .show_menu_on_left_click(false)
        // `move`: the closure takes ownership of `autostart` to read its checked state.
        .on_menu_event(move |app, event| match event.id.as_ref() {
            "open" => show_panel(app, None, true),
            "refresh" => request_refresh(&app.state::<Arc<AppState>>()),
            "config" => open_config(),
            // Windows has already toggled the checkmark on click.
            "autostart" => {
                let wanted = autostart.is_checked().unwrap_or(false);
                if let Err(message) = apply_autostart(app, wanted) {
                    // Nowhere to show an error in a menu: open the settings.
                    show_panel(app, None, true);
                    let _ = app.emit("autostart-error", message);
                }
            }
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state,
                position,
                ..
            } = event
            {
                match button_state {
                    MouseButtonState::Down => remember_press(tray.app_handle()),
                    MouseButtonState::Up => toggle_panel(tray.app_handle(), position),
                }
            }
        })
        .build(app)?;
    Ok(())
}

fn setup_panel(app: &AppHandle) {
    let Some(window) = app.get_webview_window(PANEL) else {
        return;
    };
    let handle = app.clone();
    // `move` transfers `handle` into the closure so it can still use it later.
    window.on_window_event(move |event| match event {
        WindowEvent::Moved(_) => user_moved(&handle),
        WindowEvent::Resized(size) => user_resized(&handle, *size),
        // Other display scale: Windows rescales the window (not the user), and the
        // tray icon needs another size.
        WindowEvent::ScaleFactorChanged { .. } => {
            handle.state::<PanelState>().expect_own_resize();
            update_tray(&handle, &handle.state::<Arc<AppState>>().snapshot());
        }
        // Light/dark mode changed: new colors for tray icon and open panel.
        WindowEvent::ThemeChanged(_) => {
            publish(&handle, &handle.state::<Arc<AppState>>().snapshot());
        }
        WindowEvent::Focused(false) => {
            let panel = handle.state::<PanelState>();
            *panel.blurred_at.lock().unwrap() = Some(Instant::now());
            if !panel.keep_open() && !focus_only_moved_to_the_frame(&handle) {
                hide_panel_after_blur(&handle);
            }
        }
        WindowEvent::CloseRequested { api, .. } => {
            // Do not close the window, just hide it – the app keeps running in the tray.
            api.prevent_close();
            hide_panel_after_blur(&handle);
        }
        _ => {}
    });
}

/// The panel was moved. If initiated by the user (dragging the title bar), it
/// becomes a widget: remember the position (save with a delay, not on every pixel).
fn user_moved(app: &AppHandle) {
    let panel = app.state::<PanelState>();
    let now = Instant::now();
    // Only while dragging the title bar (see `start_drag`, which also keeps the
    // drag alive while the mouse button is held and ends it after release).
    {
        let mut drag = panel.drag_until.lock().unwrap();
        match *drag {
            Some(until) if now < until => {}
            _ => {
                *drag = None;
                return;
            }
        }
    }
    let Some(window) = app.get_webview_window(PANEL) else {
        return;
    };
    let Ok(position) = window.inner_position() else {
        return;
    };
    let placement = Placement {
        x: position.x,
        y: position.y,
    };
    let was_widget = panel.placement.lock().unwrap().replace(placement).is_some();
    panel.update(|stored| stored.position = Some(placement));
    if !was_widget {
        let _ = window.set_always_on_top(false);
        let _ = app.emit("panel-pinned", true);
    }
    save_soon(app);
}

/// Grabbing the window edge moves the keyboard focus from the web page to the
/// window frame. That is reported as "lost focus", although the panel is still
/// the active window: then do not hide it, and give the focus back once the
/// mouse button is released (so the next real loss is noticed again).
fn focus_only_moved_to_the_frame(app: &AppHandle) -> bool {
    let Some(window) = app.get_webview_window(PANEL) else {
        return false;
    };
    if !mouse_button_down() || !is_active_window(&window) {
        return false;
    }
    std::thread::spawn(move || {
        while mouse_button_down() {
            std::thread::sleep(Duration::from_millis(50));
        }
        if is_active_window(&window) {
            // Focus the web page itself: `window.set_focus()` does nothing while
            // the window is already active.
            let page: &tauri::Webview = window.as_ref();
            let _ = page.set_focus();
        }
    });
    true
}

/// Is the panel the window the user is working with (foreground window)?
#[cfg(windows)]
fn is_active_window(window: &WebviewWindow) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
    // SAFETY: plain query without pointers; the handles are only compared.
    window
        .hwnd()
        .is_ok_and(|own| std::ptr::eq(own.0, unsafe { GetForegroundWindow() }))
}

#[cfg(not(windows))]
fn is_active_window(_window: &WebviewWindow) -> bool {
    false
}

/// The size changed. Only a size the *user* chose is remembered: they are
/// dragging an edge (mouse button held), and the change is not our own
/// `set_size`. Windows also reports sizes on monitor and scale changes.
fn user_resized(app: &AppHandle, size: PhysicalSize<u32>) {
    let panel = app.state::<PanelState>();
    let now = Instant::now();
    // Moving to a monitor with another scale while dragging the title bar is not
    // resizing, and a minimized window reports a size of 0. While the button is
    // held, `start_drag` keeps the drag running for 1 s ahead; after release only
    // up to 0.5 s remain for late move events, which must not block resizing.
    let held = now + Duration::from_millis(500);
    let dragging = panel.drag_until.lock().unwrap().is_some_and(|t| t > held);
    if dragging || size.width == 0 || size.height == 0 {
        return;
    }
    if panel
        .own_resize_until
        .lock()
        .unwrap()
        .is_some_and(|t| now < t)
    {
        return;
    }
    {
        let mut last = panel.resized_at.lock().unwrap();
        // The final event can arrive just after the button was released.
        let continues = last.is_some_and(|t| now - t < Duration::from_millis(300));
        if !continues && !mouse_button_down() {
            return;
        }
        *last = Some(now);
    }
    let Some(window) = app.get_webview_window(PANEL) else {
        return;
    };
    if window.is_minimized().unwrap_or(false) || !window.is_visible().unwrap_or(false) {
        return;
    }
    let Ok(scale) = window.scale_factor() else {
        return;
    };
    let logical = size.to_logical::<f64>(scale);
    panel.update(|stored| {
        stored.set_current_size(Size {
            width: logical.width,
            height: logical.height,
        });
    });
    // Dragging the left or top edge also moves the corner of a widget.
    if panel.is_widget()
        && let Ok(p) = window.inner_position()
    {
        let placement = Placement { x: p.x, y: p.y };
        *panel.placement.lock().unwrap() = Some(placement);
        panel.update(|stored| stored.position = Some(placement));
    }
    save_soon(app);
}

/// Is a mouse button held down right now (the user is still dragging)?
#[cfg(windows)]
fn mouse_button_down() -> bool {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, VK_LBUTTON, VK_RBUTTON,
    };
    // The highest bit (negative value) means "currently pressed". Both buttons,
    // because users with swapped mouse buttons drag with the right one.
    // SAFETY: plain query without pointers.
    unsafe { GetAsyncKeyState(VK_LBUTTON.into()) < 0 || GetAsyncKeyState(VK_RBUTTON.into()) < 0 }
}

#[cfg(not(windows))]
fn mouse_button_down() -> bool {
    false
}

/// Work areas of all connected monitors (physical pixels) with scale factors.
fn monitor_areas(app: &AppHandle) -> Vec<Area> {
    app.available_monitors()
        .unwrap_or_default()
        .iter()
        .map(|m| {
            let a = m.work_area();
            Area {
                x: a.position.x,
                y: a.position.y,
                width: a.size.width as i32,
                height: a.size.height as i32,
                scale: m.scale_factor(),
            }
        })
        .collect()
}

fn hide_panel_after_blur(app: &AppHandle) {
    // Record timestamp first, then hide (in case a click arrives in between).
    *app.state::<PanelState>().hidden_at.lock().unwrap() = Some(Instant::now());
    if let Some(window) = app.get_webview_window(PANEL) {
        let _ = window.hide();
    }
}

/// Mouse button pressed on the tray icon: was the panel open or was it
/// just hidden (by this very press)?
fn remember_press(app: &AppHandle) {
    let visible = app
        .get_webview_window(PANEL)
        .and_then(|w| w.is_visible().ok())
        .unwrap_or(false);
    let panel = app.state::<PanelState>();
    let recently = |at: &Mutex<Option<Instant>>| {
        at.lock()
            .unwrap()
            .is_some_and(|t| t.elapsed() < Duration::from_millis(300))
    };
    let focused = app
        .get_webview_window(PANEL)
        .and_then(|w| w.is_focused().ok())
        .unwrap_or(false);
    *panel.open_at_press.lock().unwrap() = if panel.is_widget() {
        // Widget: if it has (or just had) focus, the click hides it. If it was
        // just sitting in the background, the click brings it to the front.
        // `focused` covers the case where the press arrives before the blur event.
        visible && (focused || recently(&panel.blurred_at))
    } else {
        visible || recently(&panel.hidden_at)
    };
}

/// Mouse button released: if the panel was open on press, leave it closed;
/// otherwise open it.
fn toggle_panel(app: &AppHandle, click: PhysicalPosition<f64>) {
    let was_open = std::mem::take(&mut *app.state::<PanelState>().open_at_press.lock().unwrap());
    if was_open {
        if let Some(window) = app.get_webview_window(PANEL) {
            let _ = window.hide();
        }
    } else {
        show_panel(app, Some(click), true);
    }
}

/// Shows the panel: as a widget at its saved spot, otherwise by the tray icon
/// (using the click position) or bottom-right on the primary monitor.
/// `activate`: grab focus (yes on click, no on automatic startup).
fn show_panel(app: &AppHandle, click: Option<PhysicalPosition<f64>>, activate: bool) {
    let Some(window) = app.get_webview_window(PANEL) else {
        return;
    };
    let panel = app.state::<PanelState>();
    // Our own `set_position` below must not count as a user drag.
    *panel.drag_until.lock().unwrap() = None;
    let wanted = panel.stored.lock().unwrap().current_size();

    // Widget: show at the remembered position – provided the title bar lies on a
    // connected monitor.
    // (`stored` also has the position while the monitor is unplugged, so the
    // widget returns to its place when the monitor is back.)
    let widget = panel.stored.lock().unwrap().position;
    if let Some(p) = widget {
        if let Some(m) = crate::placement::fits(p, wanted.width, &monitor_areas(app)) {
            // Small screens: shrink, and do not extend below the work area.
            let size = wanted.fit_into(
                m.width as f64 / m.scale - 24.0,
                m.height as f64 / m.scale - 24.0,
            );
            let h = (size.height * m.scale).round() as i32;
            let y = p.y.min(m.y + m.height - h).max(m.y);
            // Shrunk to a small monitor, a window sticking out to the left could
            // disappear completely: then align it with the left edge.
            let shrunk = size.width < wanted.width;
            let x = if shrunk { p.x.max(m.x) } else { p.x };
            let was_widget = panel
                .placement
                .lock()
                .unwrap()
                .replace(Placement { x, y })
                .is_some();
            if !was_widget {
                let _ = app.emit("panel-pinned", true);
            }
            place(app, &window, PhysicalPosition::new(x, y), size);
            let _ = window.set_always_on_top(false);
            apply_window_look(app, &window);
            let _ = window.show();
            if activate {
                let _ = window.set_focus();
            }
            return;
        }
        // Monitor missing (e.g. undocked laptop): fall back to flyout for now. The
        // file keeps the position, so it works again when the monitor is back.
        panel.set_mode(None);
        let _ = app.emit("panel-pinned", false);
        if !activate {
            return; // automatic startup: stay quiet in the tray
        }
    }
    let _ = window.set_always_on_top(true);
    let monitor = match click {
        Some(p) => app.monitor_from_point(p.x, p.y).ok().flatten(),
        None => None,
    }
    .or_else(|| app.primary_monitor().ok().flatten());

    if let Some(monitor) = monitor {
        let scale = monitor.scale_factor();
        let area = monitor.work_area();

        // On small screens with high scaling (e.g. 1080p at 200%) the panel
        // does not fully fit: make it smaller so the content scrolls.
        let size = wanted.fit_into(
            area.size.width as f64 / scale - 24.0,
            area.size.height as f64 / scale - 24.0,
        );
        let w = (size.width * scale).round() as i32;
        let h = (size.height * scale).round() as i32;
        let margin = (12.0 * scale).round() as i32;

        let left = area.position.x;
        let top = area.position.y;
        let right = left + area.size.width as i32;
        let bottom = top + area.size.height as i32;

        let (x, y) = match click {
            // Taskbar at bottom (click in lower half): align panel to bottom, else top.
            Some(p) if p.y as i32 > (top + bottom) / 2 => (p.x as i32 - w / 2, bottom - h - margin),
            Some(p) => (p.x as i32 - w / 2, top + margin),
            None => (right - w - margin, bottom - h - margin),
        };
        // `clamp(min, max)` panics if min > max. On a very small work area
        // that can happen, so ensure max is at least min.
        let x = x.clamp(left + margin, (right - w - margin).max(left + margin));
        let y = y.clamp(top + margin, (bottom - h - margin).max(top + margin));
        place(app, &window, PhysicalPosition::new(x, y), size);
    }
    apply_window_look(app, &window);
    let _ = window.show();
    if activate {
        let _ = window.set_focus();
    }
}

/// Moves and resizes the panel. Order matters with different display scales:
/// move first, so the logical size is converted with the *target* monitor's
/// scale, then move again in case Windows shifted the window while rescaling it.
///
/// `position` is the corner of the *visible* panel ("inner"). A resizable window
/// has an invisible frame around it for grabbing the edges ("outer"), and
/// `set_position` moves that one, so the difference is subtracted.
fn place(app: &AppHandle, window: &WebviewWindow, position: PhysicalPosition<i32>, size: Size) {
    let panel = app.state::<PanelState>();
    // Our own move must not count as a user drag.
    *panel.drag_until.lock().unwrap() = None;
    panel.expect_own_resize();
    let _ = window.set_position(position);
    let _ = window.set_size(LogicalSize::new(size.width, size.height));
    let frame = match (window.inner_position(), window.outer_position()) {
        (Ok(inner), Ok(outer)) => (inner.x - outer.x, inner.y - outer.y),
        _ => (0, 0),
    };
    let _ = window.set_position(PhysicalPosition::new(
        position.x - frame.0,
        position.y - frame.1,
    ));
}

/// After switching the view: apply that view's size without the panel jumping
/// away. A widget keeps its top left corner; a flyout keeps its center and the
/// edge next to the taskbar.
fn resize_for_view(app: &AppHandle, window: &WebviewWindow) {
    let panel = app.state::<PanelState>();
    let (Ok(position), Ok(old), Ok(Some(monitor))) = (
        window.inner_position(),
        window.inner_size(),
        window.current_monitor(),
    ) else {
        return;
    };
    let scale = monitor.scale_factor();
    let area = monitor.work_area();
    let size = panel.stored.lock().unwrap().current_size().fit_into(
        area.size.width as f64 / scale - 24.0,
        area.size.height as f64 / scale - 24.0,
    );
    let w = (size.width * scale).round() as i32;
    let h = (size.height * scale).round() as i32;
    let (left, top) = (area.position.x, area.position.y);
    let (right, bottom) = (left + area.size.width as i32, top + area.size.height as i32);
    let old_h = old.height as i32;

    let (x, y) = if panel.is_widget() {
        (position.x, position.y)
    } else {
        let lower_half = position.y + old_h / 2 > (top + bottom) / 2;
        (
            position.x + (old.width as i32 - w) / 2,
            position.y + if lower_half { old_h - h } else { 0 },
        )
    };
    let x = x.clamp(left, (right - w).max(left));
    let y = y.clamp(top, (bottom - h).max(top));
    place(app, window, PhysicalPosition::new(x, y), size);
    if panel.is_widget() {
        let placement = Placement { x, y };
        *panel.placement.lock().unwrap() = Some(placement);
        panel.update(|stored| stored.position = Some(placement));
        save_soon(app);
    }
}

/// Translucent background like Windows 11 flyouts (Acrylic), but only when
/// "Transparency effects" is enabled in Windows. Checked on every open so a
/// changed Windows setting takes effect without restarting.
fn apply_window_look(app: &AppHandle, window: &WebviewWindow) {
    use tauri::window::{Effect, EffectsBuilder};

    let state = app.state::<Arc<AppState>>();
    let wanted = crate::look::transparency_enabled();
    if wanted == state.translucent.load(std::sync::atomic::Ordering::Relaxed) {
        // Effect unchanged; still emit a fresh snapshot to the panel so an accent
        // color changed in Windows applies immediately on open (panel only,
        // tray icon stays untouched).
        let _ = app.emit("snapshot", state.snapshot());
        return;
    }
    let result = if wanted {
        window.set_effects(EffectsBuilder::new().effect(Effect::Acrylic).build())
    } else {
        window.set_effects(None)
    };
    // If the effect fails (older Windows version), the panel stays opaque.
    let translucent = wanted && result.is_ok();
    state
        .translucent
        .store(translucent, std::sync::atomic::Ordering::Relaxed);
    publish(app, &state.snapshot());
}

/// "Start with Windows": the value "ManaTray" under HKCU\...\Run. `CurrentUser`
/// also when ManaTray runs as administrator – otherwise the entry would apply to
/// all users, and the uninstaller would not find it.
fn autostart_entry() -> Option<auto_launch::AutoLaunch> {
    let exe = std::env::current_exe().ok()?;
    auto_launch::AutoLaunchBuilder::new()
        .set_app_name("ManaTray")
        .set_app_path(&exe.display().to_string())
        .set_windows_enable_mode(auto_launch::WindowsEnableMode::CurrentUser)
        .build()
        .ok()
}

/// Is "Start with Windows" on? Also `false` if the user turned ManaTray off
/// under Windows Settings → Apps → Startup.
fn autostart_enabled() -> bool {
    autostart_entry().is_some_and(|entry| entry.is_enabled().unwrap_or(false))
}

/// Turns "Start with Windows" on or off and updates tray menu and panel to the
/// state that is *actually* in effect afterward.
fn apply_autostart(app: &AppHandle, wanted: bool) -> Result<(), String> {
    let mut enabled = autostart_enabled();
    if !cfg!(debug_assertions)
        && enabled != wanted
        && let Some(entry) = autostart_entry()
    {
        // The result is checked by reading back, so the error itself adds nothing.
        let _ = if wanted {
            entry.enable()
        } else {
            entry.disable()
        };
        enabled = autostart_enabled();
    }
    let _ = app.state::<TrayMenu>().autostart.set_checked(enabled);
    let _ = app.emit("autostart-changed", enabled);
    if enabled == wanted {
        Ok(())
    } else {
        Err(tr!(
            "Autostart ließ sich nicht ändern – bitte in den Windows-Einstellungen unter Apps → Autostart prüfen",
            "Could not change autostart – please check Windows Settings under Apps → Startup"
        ))
    }
}

fn open_config() {
    let path = config::config_path();
    // Open Notepad without waiting for it to close. Full path from the Windows
    // folder, so no other "notepad.exe" (e.g. in the working directory) can start.
    let notepad = std::env::var_os("SystemRoot")
        .map(|root| {
            std::path::PathBuf::from(root)
                .join("System32")
                .join("notepad.exe")
        })
        .filter(|p| crate::login::is_local_exe(p));
    if let Some(notepad) = notepad {
        let _ = std::process::Command::new(notepad).arg(path).spawn();
    }
}

/// Background task: refreshes immediately, then at the configured interval
/// or as soon as `refresh_now` is signaled.
fn spawn_refresh_loop(app: AppHandle, state: Arc<AppState>) {
    let interval = state.config.refresh_interval();
    tauri::async_runtime::spawn(async move {
        loop {
            state.set_refreshing(true);
            publish(&app, &state.snapshot());

            let snapshot = state.refresh().await;
            publish(&app, &snapshot);

            // `select!` waits for whichever completes first.
            tokio::select! {
                _ = tokio::time::sleep(interval) => {}
                _ = state.refresh_now.notified() => {}
            }
        }
    });
}

/// Push the new state to the panel and tray icon.
fn publish(app: &AppHandle, snapshot: &Snapshot) {
    let _ = app.emit("snapshot", snapshot);
    update_tray(app, snapshot);
}

/// Update tray icon (state of the top card) and tooltip.
fn update_tray(app: &AppHandle, snapshot: &Snapshot) {
    let order = app.state::<Arc<AppState>>().order();
    if let Some(icon) = app.tray_by_id(TRAY_ID) {
        let _ = icon.set_icon(Some(tray::icon(
            tray::top_state(snapshot, &order),
            tray::icon_size(tray_scale(app)),
            snapshot.look.taskbar_light,
        )));
        let _ = icon.set_tooltip(Some(tray::tooltip(snapshot)));
    }
}

/// Display scale (1.0 = 100 %) of the monitor the tray icon is on, otherwise of
/// the primary monitor. The panel may be on a completely different one.
fn tray_scale(app: &AppHandle) -> f64 {
    let icon_monitor = app
        .tray_by_id(TRAY_ID)
        .and_then(|icon| icon.rect().ok().flatten())
        .and_then(|rect| {
            // Windows reports physical pixels, so the scale passed here is not used.
            let at = rect.position.to_physical::<f64>(1.0);
            app.monitor_from_point(at.x, at.y).ok().flatten()
        });
    icon_monitor
        .or_else(|| app.primary_monitor().ok().flatten())
        .map_or(1.0, |m| m.scale_factor())
}
