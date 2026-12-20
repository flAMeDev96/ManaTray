//! Die Tauri-App: Tray-Icon, Panel-Fenster und Hintergrund-Aktualisierung.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{
    AppHandle, Emitter, LogicalSize, Manager, PhysicalPosition, State, WebviewWindow, WindowEvent,
};
use tauri_plugin_autostart::ManagerExt;

use crate::config;
use crate::model::Snapshot;
use crate::placement::{Area, Placement};
use crate::providers;
use crate::secrets::Secret;
use crate::state::AppState;
use crate::tray;

const TRAY_ID: &str = "main";
const PANEL: &str = "panel";
/// Normale Höhe des Panels in logischen Pixeln (wie in tauri.conf.json).
const PANEL_HEIGHT: f64 = 600.0;

/// Zustand für das Ein-/Ausblenden per Tray-Klick.
///
/// Klickt man bei offenem Panel aufs Tray-Icon, verliert das Panel beim
/// Drücken der Maustaste den Fokus und versteckt sich. Erst beim Loslassen
/// kommt der Klick. Deshalb merken wir uns beim Drücken, ob das Panel offen
/// war (oder gerade eben noch offen war), und entscheiden beim Loslassen danach.
#[derive(Default)]
struct PanelState {
    hidden_at: Mutex<Option<Instant>>,
    open_at_press: Mutex<bool>,
    /// Mit `--show`: Panel versteckt sich nicht bei Fokusverlust (Testmodus).
    test_pinned: bool,
    /// Widget-Position (frei verschoben, siehe placement.rs); `None` = Flyout am Tray.
    placement: Mutex<Option<Placement>>,
    /// Solange ein Ziehen an der Titelzeile läuft (vom Panel gestartet, siehe
    /// `start_drag`), zählen Verschiebungen als Nutzerwunsch. Andere Verschiebungen
    /// (Windows bei Skalierungs- oder Monitorwechsel) ändern nichts.
    drag_until: Mutex<Option<Instant>>,
    /// Zählt jede Änderung des Modus (anheften, lösen, Monitor fehlt). Ein verzögertes
    /// Speichern schreibt nur, wenn sich der Zähler seitdem nicht geändert hat.
    generation: AtomicU64,
    /// Speichern nacheinander, nie gleichzeitig (eine Datei, ein Schreiber).
    save_lock: Mutex<()>,
    /// Ist ein verzögertes Speichern der Position schon unterwegs?
    save_pending: AtomicBool,
    /// Wann das Panel zuletzt den Fokus verloren hat (für den Tray-Klick im Widget-Modus).
    blurred_at: Mutex<Option<Instant>>,
}

impl PanelState {
    /// Bleibt das Panel offen, wenn man woanders hinklickt?
    fn keep_open(&self) -> bool {
        self.test_pinned || self.placement.lock().unwrap().is_some()
    }

    fn is_widget(&self) -> bool {
        self.placement.lock().unwrap().is_some()
    }

    /// Modus ändern (anheften/lösen/Monitor fehlt): neuer Zähler, damit ein noch
    /// wartendes Speichern den alten Stand nicht zurückschreibt.
    fn set_mode(&self, placement: Option<Placement>) {
        *self.placement.lock().unwrap() = placement;
        self.generation.fetch_add(1, Ordering::SeqCst);
    }

    /// Jetzt speichern (unter der Speichersperre).
    fn persist(&self, placement: Option<Placement>) {
        let _guard = self.save_lock.lock().unwrap();
        let _ = crate::placement::save(placement);
    }
}

// ---------------------------------------------------------------------------
// Befehle, die das Panel per `invoke("name")` aufrufen kann.
// `State<...>` holt den mit `app.manage(...)` registrierten Zustand.
// ---------------------------------------------------------------------------

#[tauri::command]
fn get_snapshot(state: State<'_, Arc<AppState>>) -> Snapshot {
    state.snapshot()
}

#[tauri::command]
fn refresh_now(state: State<'_, Arc<AppState>>) {
    request_refresh(&state);
}

/// Manueller Refresh, aber nicht, wenn gerade schon einer läuft.
/// (`Notify` würde sich den Wunsch sonst merken und direkt danach
/// ein zweites Mal alle Anbieter abfragen.)
fn request_refresh(state: &AppState) {
    if !state.is_refreshing() {
        state.refresh_now.notify_one();
    }
}

#[tauri::command]
fn hide_panel(window: WebviewWindow) {
    let _ = window.hide();
}

/// Ist das Panel gerade ein Widget (frei platziert, bleibt offen)?
#[tauri::command]
fn get_pinned(panel: State<'_, PanelState>) -> bool {
    panel.placement.lock().unwrap().is_some()
}

/// Stecknadel im Panel: `true` = an der jetzigen Stelle festmachen (Widget),
/// `false` = zurück zum Flyout am Tray (gespeicherte Position wird gelöscht).
#[tauri::command]
fn set_pinned(pinned: bool, window: WebviewWindow, app: AppHandle) {
    let panel = app.state::<PanelState>();
    let placement = if pinned {
        // Position unbekannt: lieber nichts ändern als eine gespeicherte löschen.
        let Ok(p) = window.outer_position() else {
            return;
        };
        Some(Placement { x: p.x, y: p.y })
    } else {
        None
    };
    panel.set_mode(placement);
    panel.persist(placement);
    // Widget = normales Fenster; Flyout = immer im Vordergrund (wie Windows-Flyouts).
    let _ = window.set_always_on_top(placement.is_none());
    let _ = app.emit("panel-pinned", placement.is_some());
}

/// Das Panel meldet: Maustaste auf der Titelzeile gedrückt. Ab jetzt zählen
/// Verschiebungen als Nutzerwunsch, und Windows übernimmt das Ziehen.
#[tauri::command]
fn start_drag(window: WebviewWindow, app: AppHandle) {
    *app.state::<PanelState>().drag_until.lock().unwrap() =
        Some(Instant::now() + Duration::from_secs(3));
    let _ = window.start_dragging();
}

/// Sucht das Geheimnis eines *aktiven* Providers (Claude-sessionKey, HF-Token,
/// Magnific-Key). Für ausgeschaltete Provider wird nichts gelesen oder geändert.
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

/// Ergebnis eines Logins, als Ereignis "login-finished" ans Panel.
#[derive(Clone, serde::Serialize)]
struct LoginFinished {
    card_id: String,
    ok: bool,
}

/// Startet das offizielle Login-Programm des Anbieters (eigenes Konsolenfenster,
/// Browser öffnet sich). Nach dem Ende wird sofort neu abgefragt.
///
/// `async`: Tauri führt den Befehl dann nicht auf dem Hauptthread aus. Programmsuche,
/// Start und Warten laufen zusätzlich in `spawn_blocking` (für blockierende Arbeit).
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

    // Panel zeigt "Anmeldung läuft …" (Status steht im Snapshot).
    let _ = app.emit("snapshot", state.snapshot());
    // Auf das Ende warten, ohne etwas zu blockieren.
    tauri::async_runtime::spawn_blocking(move || {
        let ok = child.wait().is_ok_and(|status| status.success());
        state.end_login(&target);
        let _ = app.emit("login-finished", LoginFinished { card_id, ok });
        let _ = app.emit("snapshot", state.snapshot());
        state.refresh_now.notify_one();
    });
    Ok(())
}
/// Öffnet die Seite, auf der man den API-Key/Token des Anbieters erstellt.
/// Die Adresse kommt aus einer festen Liste (login.rs), nie aus dem Panel.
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

/// Das Panel meldet die Reihenfolge der Karten (beim Start und nach jedem
/// Verschieben); das Tray-Icon zeigt danach die oberste Karte.
#[tauri::command]
fn set_order(ids: Vec<String>, app: AppHandle, state: State<'_, Arc<AppState>>) {
    if state.set_order(ids) {
        update_tray(&app, &state.snapshot());
    }
}

/// Sprache umschalten ("auto", "de", "en"): sofort anwenden, Tray-Menü und
/// Panel neu beschriften, Werte neu abfragen (Fehlertexte entstehen bei der
/// Abfrage) und die Wahl in der Konfiguration speichern.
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
        // Fehlertexte und Beschriftungen entstehen bei der Abfrage: neu abfragen.
        state.refresh_now.notify_one();
    }
    publish(&app, &state.snapshot());
    // Im Sicherheitsmodus (kaputte Datei) nichts in die Datei schreiben:
    // Die Wahl gilt dann nur bis zum Neustart.
    if state.config.all_disabled {
        return Err(tr!(
            "Konfiguration fehlerhaft – Sprache gilt nur bis zum Neustart",
            "Configuration invalid – language applies until restart"
        ));
    }
    config::save_language(&setting).map_err(|e| format!("{e:#}"))
}

/// Ist für den Provider ein Geheimnis im Credential Manager gespeichert?
/// Der Wert selbst geht nie zurück ans Panel, nur ja/nein.
#[tauri::command]
fn secret_saved(provider: String, state: State<'_, Arc<AppState>>) -> Result<bool, String> {
    let saved = secret(&provider, &state)?
        .load()
        .map_err(|e| format!("{e:#}"))?;
    Ok(saved.is_some())
}

/// Speichert das Geheimnis und aktualisiert sofort.
/// Ein `Result<_, String>` kommt im Panel als abgelehntes Promise mit der Meldung an.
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

/// Startet die Tray-App. Mit `show_on_start` (Option `--show`) ist das Panel
/// sofort sichtbar, praktisch zum Testen.
pub fn run(show_on_start: bool) {
    let (config, config_error) = config::load();
    let state = Arc::new(AppState::new(config, config_error));

    tauri::Builder::default()
        // Muss als erstes Plugin kommen: Startet man die App ein zweites Mal,
        // beendet sich die neue Instanz und die laufende öffnet ihr Panel.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            show_panel(app, None, true);
        }))
        // Autostart über den Registry-Schlüssel HKCU\...\Run (Schalter im Tray-Menü).
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            None,
        ))
        // Öffnet Webseiten im Standardbrowser (nur von Rust aus, mit festen Adressen).
        .plugin(tauri_plugin_opener::init())
        .manage(state.clone())
        .manage(PanelState {
            test_pinned: show_on_start,
            placement: Mutex::new(crate::placement::load()),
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
            start_drag
        ])
        .setup(move |app| {
            build_tray(app.handle())?;
            setup_panel(app.handle());
            spawn_refresh_loop(app.handle().clone(), state.clone());
            // Als Widget platziert: wie beim letzten Mal sofort an seiner Stelle zeigen.
            let widget = app
                .state::<PanelState>()
                .placement
                .lock()
                .unwrap()
                .is_some();
            if show_on_start {
                show_panel(app.handle(), None, true);
            } else if widget {
                // Ohne Fokus: Beim Windows-Start soll das Widget nichts unterbrechen.
                show_panel(app.handle(), None, false);
            }
            Ok(())
        })
        // `build` + `run` statt nur `run`: So können wir auf das Beenden reagieren.
        .build(tauri::generate_context!())
        .expect(trs!(
            "Tauri-App konnte nicht starten",
            "Tauri app failed to start"
        ))
        .run(|app, event| {
            // Beim Beenden eine noch wartende Position sofort speichern.
            if let tauri::RunEvent::Exit = event {
                let panel = app.state::<PanelState>();
                if panel.save_pending.swap(false, Ordering::SeqCst) {
                    let current = *panel.placement.lock().unwrap();
                    panel.persist(current);
                }
            }
        });
}

/// Die Einträge des Tray-Menüs, damit sie beim Sprachwechsel neu beschriftet
/// werden können (`app.manage` legt sie im App-Zustand ab).
struct TrayMenu {
    open: MenuItem<tauri::Wry>,
    refresh: MenuItem<tauri::Wry>,
    config: MenuItem<tauri::Wry>,
    autostart: CheckMenuItem<tauri::Wry>,
    quit: MenuItem<tauri::Wry>,
}

/// Texte des Tray-Menüs in der aktuellen Sprache.
fn tray_labels() -> [&'static str; 5] {
    // Im Debug-Build würde der Autostart auf target\debug zeigen (mit Konsolenfenster),
    // deshalb dort ausgegraut. `cfg!(...)` ist ein Wert zur Compile-Zeit: true/false.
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
    // Ein Array lässt sich direkt in einzelne Variablen zerlegen ("destructuring").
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
    let autostart_on = app.autolaunch().is_enabled().unwrap_or(false);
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
    // Menüeinträge sind intern geteilte Verweise: `clone()` kopiert nur den Verweis.
    app.manage(TrayMenu {
        open: open.clone(),
        refresh: refresh.clone(),
        config: config.clone(),
        autostart: autostart.clone(),
        quit: quit.clone(),
    });

    TrayIconBuilder::with_id(TRAY_ID)
        .icon(tray::icon(None))
        .tooltip(trs!("ManaTray – lädt …", "ManaTray – loading …"))
        .menu(&menu)
        // Linksklick öffnet das Panel, Rechtsklick das Menü.
        .show_menu_on_left_click(false)
        // `move`: Die Closure bekommt `autostart` mit, um den Haken auszulesen.
        .on_menu_event(move |app, event| match event.id.as_ref() {
            "open" => show_panel(app, None, true),
            "refresh" => request_refresh(&app.state::<Arc<AppState>>()),
            "config" => open_config(),
            "autostart" => set_autostart(app, &autostart),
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
    // `move` verschiebt `handle` in die Closure, damit sie es später noch benutzen darf.
    window.on_window_event(move |event| match event {
        WindowEvent::Moved(position) => user_moved(&handle, *position),
        WindowEvent::Focused(false) => {
            let panel = handle.state::<PanelState>();
            *panel.blurred_at.lock().unwrap() = Some(Instant::now());
            if !panel.keep_open() {
                hide_panel_after_blur(&handle);
            }
        }
        WindowEvent::CloseRequested { api, .. } => {
            // Fenster nicht schließen, nur verstecken – die App läuft im Tray weiter.
            api.prevent_close();
            hide_panel_after_blur(&handle);
        }
        _ => {}
    });
}

/// Das Panel wurde verschoben. Kam das vom Nutzer (Titelzeile gezogen), wird es
/// zum Widget: Position merken (verzögert speichern, nicht bei jedem Pixel).
fn user_moved(app: &AppHandle, position: PhysicalPosition<i32>) {
    let panel = app.state::<PanelState>();
    let now = Instant::now();
    // Nur während eines Ziehens an der Titelzeile (siehe `start_drag`).
    {
        let mut drag = panel.drag_until.lock().unwrap();
        if !drag.is_some_and(|until| now < until) {
            return;
        }
        // Jede Bewegung verlängert das Ziehen etwas; danach endet es von selbst.
        *drag = Some(now + Duration::from_millis(1500));
    }
    let placement = Placement {
        x: position.x,
        y: position.y,
    };
    // `replace` setzt den neuen Wert und gibt den alten zurück.
    let was_widget = panel.placement.lock().unwrap().replace(placement).is_some();
    if !was_widget {
        panel.generation.fetch_add(1, Ordering::SeqCst);
        if let Some(window) = app.get_webview_window(PANEL) {
            let _ = window.set_always_on_top(false);
        }
        let _ = app.emit("panel-pinned", true);
    }
    // `swap(true)` gibt den alten Wert zurück: Nur der erste Aufruf startet den Timer.
    if !panel.save_pending.swap(true, Ordering::SeqCst) {
        let generation = panel.generation.load(Ordering::SeqCst);
        let app = app.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(600));
            let panel = app.state::<PanelState>();
            // Schon beim Beenden gespeichert? Dann nichts mehr tun.
            if !panel.save_pending.swap(false, Ordering::SeqCst) {
                return;
            }
            // Inzwischen gelöst oder Monitor weg: nicht den alten Stand zurückschreiben.
            if panel.generation.load(Ordering::SeqCst) != generation {
                return;
            }
            let current = *panel.placement.lock().unwrap();
            panel.persist(current);
        });
    }
}

/// Arbeitsbereiche aller angeschlossenen Monitore (physische Pixel) mit Skalierung.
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
    // Zeitpunkt zuerst merken, dann verstecken (falls der Klick dazwischen kommt).
    *app.state::<PanelState>().hidden_at.lock().unwrap() = Some(Instant::now());
    if let Some(window) = app.get_webview_window(PANEL) {
        let _ = window.hide();
    }
}

/// Maustaste auf dem Tray-Icon gedrückt: War das Panel offen oder wurde es
/// gerade eben (durch genau dieses Drücken) versteckt?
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
    *panel.open_at_press.lock().unwrap() = if panel.is_widget() {
        // Widget: Hatte es eben noch den Fokus, versteckt der Klick es. Lag es nur
        // irgendwo im Hintergrund, holt der Klick es nach vorn.
        visible && recently(&panel.blurred_at)
    } else {
        visible || recently(&panel.hidden_at)
    };
}

/// Maustaste losgelassen: War das Panel beim Drücken offen, bleibt es zu,
/// sonst geht es auf.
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

/// Zeigt das Panel: als Widget an seiner Stelle, sonst am Tray-Icon (mit
/// Klickposition) bzw. unten rechts auf dem Hauptbildschirm.
/// `activate`: Fokus holen (bei einem Klick ja, beim automatischen Start nein).
fn show_panel(app: &AppHandle, click: Option<PhysicalPosition<f64>>, activate: bool) {
    let Some(window) = app.get_webview_window(PANEL) else {
        return;
    };
    let panel = app.state::<PanelState>();
    let logical_width = window
        .outer_size()
        .ok()
        .zip(window.scale_factor().ok())
        .map(|(size, scale)| size.to_logical::<f64>(scale).width)
        .unwrap_or(380.0);

    // Widget: an der gemerkten Stelle zeigen – sofern die Titelzeile dort auf einem
    // angeschlossenen Bildschirm liegt.
    let widget = *panel.placement.lock().unwrap();
    if let Some(p) = widget {
        if let Some(m) = crate::placement::fits(p, logical_width, &monitor_areas(app)) {
            // Gleiche Höhenbegrenzung wie beim Flyout (kleine Bildschirme), unten nicht
            // über den Arbeitsbereich hinaus.
            let available = m.height as f64 / m.scale - 24.0;
            let height = PANEL_HEIGHT.min(available).max(200.0);
            let _ = window.set_size(LogicalSize::new(logical_width, height));
            let h = (height * m.scale).round() as i32;
            let y = p.y.min(m.y + m.height - h).max(m.y);
            let _ = window.set_position(PhysicalPosition::new(p.x, y));
            let _ = window.set_always_on_top(false);
            apply_window_look(app, &window);
            let _ = window.show();
            if activate {
                let _ = window.set_focus();
            }
            return;
        }
        // Bildschirm fehlt (z. B. Laptop ohne Dock): diesmal als Flyout. Die Datei
        // bleibt, damit es mit dem Bildschirm beim nächsten Start wieder klappt.
        panel.set_mode(None);
        let _ = app.emit("panel-pinned", false);
        if !activate {
            return; // automatischer Start: still im Tray bleiben
        }
    }
    let _ = window.set_always_on_top(true);
    let monitor = match click {
        Some(p) => app.monitor_from_point(p.x, p.y).ok().flatten(),
        None => None,
    }
    .or_else(|| app.primary_monitor().ok().flatten());

    if let (Some(monitor), Ok(size), Ok(window_scale)) =
        (monitor, window.outer_size(), window.scale_factor())
    {
        // Die Fenstergröße gilt für den Monitor, auf dem das Fenster gerade ist.
        // Auf einem Monitor mit anderer Skalierung ändert sie sich, deshalb
        // rechnen wir über die logische Größe auf den Zielmonitor um.
        let scale = monitor.scale_factor();
        let logical = size.to_logical::<f64>(window_scale);
        let area = monitor.work_area();

        // Auf kleinen Bildschirmen mit hoher Skalierung (z. B. 1080p bei 200 %)
        // passt das Panel nicht ganz hinein: dann niedriger machen, der Inhalt
        // scrollt. Sonst die normale Höhe (auch zurück nach einem kleinen Monitor).
        let available = area.size.height as f64 / scale - 24.0;
        let height = PANEL_HEIGHT.min(available).max(200.0);
        if (logical.height - height).abs() > 1.0 {
            let _ = window.set_size(LogicalSize::new(logical.width, height));
        }

        let w = (logical.width * scale).round() as i32;
        let h = (height * scale).round() as i32;
        let margin = (12.0 * scale).round() as i32;

        let left = area.position.x;
        let top = area.position.y;
        let right = left + area.size.width as i32;
        let bottom = top + area.size.height as i32;

        let (x, y) = match click {
            // Taskleiste unten (Klick in der unteren Hälfte): Panel unten bündig, sonst oben.
            Some(p) if p.y as i32 > (top + bottom) / 2 => (p.x as i32 - w / 2, bottom - h - margin),
            Some(p) => (p.x as i32 - w / 2, top + margin),
            None => (right - w - margin, bottom - h - margin),
        };
        // `clamp(min, max)` bricht ab (panic), wenn min > max ist. Bei einem sehr
        // kleinen Arbeitsbereich kann das passieren, daher max mindestens = min.
        let x = x.clamp(left + margin, (right - w - margin).max(left + margin));
        let y = y.clamp(top + margin, (bottom - h - margin).max(top + margin));
        let _ = window.set_position(PhysicalPosition::new(x, y));
    }
    apply_window_look(app, &window);
    let _ = window.show();
    if activate {
        let _ = window.set_focus();
    }
}

/// Durchscheinender Hintergrund wie bei den Windows-11-Flyouts (Acrylic), aber nur,
/// wenn in Windows "Transparenzeffekte" an ist. Wird bei jedem Öffnen geprüft, damit
/// eine geänderte Windows-Einstellung ohne Neustart greift.
fn apply_window_look(app: &AppHandle, window: &WebviewWindow) {
    use tauri::window::{Effect, EffectsBuilder};

    let state = app.state::<Arc<AppState>>();
    let wanted = crate::look::transparency_enabled();
    if wanted == state.translucent.load(std::sync::atomic::Ordering::Relaxed) {
        // Effekt unverändert; trotzdem frischen Stand ans Panel, damit eine in
        // Windows geänderte Akzentfarbe sofort beim Öffnen greift (nur das Panel,
        // das Tray-Icon bleibt unberührt).
        let _ = app.emit("snapshot", state.snapshot());
        return;
    }
    let result = if wanted {
        window.set_effects(EffectsBuilder::new().effect(Effect::Acrylic).build())
    } else {
        window.set_effects(None)
    };
    // Klappt der Effekt nicht (ältere Windows-Version), bleibt das Panel deckend.
    let translucent = wanted && result.is_ok();
    state
        .translucent
        .store(translucent, std::sync::atomic::Ordering::Relaxed);
    publish(app, &state.snapshot());
}

/// Windows hat den Haken beim Klick schon umgeschaltet; wir übernehmen den
/// neuen Zustand. Klappt das nicht, setzen wir den Haken auf den echten Stand zurück.
fn set_autostart(app: &AppHandle, item: &CheckMenuItem<tauri::Wry>) {
    let manager = app.autolaunch();
    let wanted = item.is_checked().unwrap_or(false);
    let _ = if wanted {
        manager.enable()
    } else {
        manager.disable()
    };
    let _ = item.set_checked(manager.is_enabled().unwrap_or(false));
}

fn open_config() {
    let path = config::config_path();
    // Notepad öffnen, ohne auf das Schließen zu warten.
    let _ = std::process::Command::new("notepad.exe").arg(path).spawn();
}

/// Hintergrund-Task: aktualisiert sofort, dann im eingestellten Intervall
/// oder sobald jemand `refresh_now` signalisiert.
fn spawn_refresh_loop(app: AppHandle, state: Arc<AppState>) {
    let interval = state.config.refresh_interval();
    tauri::async_runtime::spawn(async move {
        loop {
            state.set_refreshing(true);
            publish(&app, &state.snapshot());

            let snapshot = state.refresh().await;
            publish(&app, &snapshot);

            // `select!` wartet auf das, was zuerst eintritt.
            tokio::select! {
                _ = tokio::time::sleep(interval) => {}
                _ = state.refresh_now.notified() => {}
            }
        }
    });
}

/// Neuen Stand an Panel und Tray-Icon weitergeben.
fn publish(app: &AppHandle, snapshot: &Snapshot) {
    let _ = app.emit("snapshot", snapshot);
    update_tray(app, snapshot);
}

/// Tray-Icon (Kreisdiagramm der obersten Karte) und Tooltip neu setzen.
fn update_tray(app: &AppHandle, snapshot: &Snapshot) {
    let order = app.state::<Arc<AppState>>().order();
    if let Some(icon) = app.tray_by_id(TRAY_ID) {
        let _ = icon.set_icon(Some(tray::icon(tray::top_fraction(snapshot, &order))));
        let _ = icon.set_tooltip(Some(tray::tooltip(snapshot)));
    }
}
