//! Gemeinsamer Zustand der App: welche Provider aktiv sind und was sie zuletzt gemeldet haben.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use chrono::Utc;
use tokio::sync::Notify;

use crate::config::{self, Config};
use crate::i18n;
use crate::look;
use crate::model::{ProviderSnapshot, Snapshot};
use crate::providers::{self, NotConfigured, Provider};

pub struct AppState {
    pub config: Config,
    providers: Vec<Arc<dyn Provider>>,
    /// `Mutex` schützt die Daten, weil Hintergrund-Task und Panel-Befehle
    /// gleichzeitig darauf zugreifen. Wer `lock()` aufruft, hat sie exklusiv,
    /// bis die zurückgegebene "Guard"-Variable aus dem Gültigkeitsbereich fällt.
    snapshot: Mutex<Snapshot>,
    /// Signal für "jetzt aktualisieren" (Refresh-Button, Tray-Menü).
    pub refresh_now: Notify,
    /// Spracheinstellung ("auto", "de", "en"); im Panel umschaltbar.
    language_setting: Mutex<String>,
    /// Liegt gerade der durchscheinende Fenstereffekt auf dem Panel?
    /// `AtomicBool`: ein Ja/Nein, das mehrere Threads ohne Mutex lesen/schreiben dürfen.
    pub translucent: AtomicBool,
    /// Reihenfolge der Karten aus dem Panel (Karten-IDs), für das Tray-Icon.
    order: Mutex<Vec<String>>,
    /// Laufende Logins: Ziel (Programm + Codex-Ordner) -> Karten-ID. Gesperrt wird
    /// nach Ziel, damit zwei Karten mit derselben Anmeldung nicht zweimal starten.
    logins: Mutex<HashMap<String, String>>,
}

impl AppState {
    pub fn new(config: Config, config_error: Option<String>) -> Self {
        let providers = providers::enabled(&config);
        let snapshot = Snapshot {
            providers: providers
                .iter()
                .map(|p| ProviderSnapshot {
                    id: p.id().to_string(),
                    kind: p.kind().to_string(),
                    login: p.supports_login(),
                    login_running: false,
                    display_name: p.display_name().to_string(),
                    usage: None,
                    error: None,
                    updated_at: None,
                    configured: p.configured_locally(),
                })
                .collect(),
            refresh_minutes: config.refresh_minutes(),
            refreshing: false,
            config_path: config::config_path().display().to_string(),
            config_error,
            lang: i18n::current(),
            language_setting: String::new(),
            app_version: env!("CARGO_PKG_VERSION"),
            look: Default::default(),
        };
        let setting = i18n::normalize(config.language.as_deref()).to_string();
        AppState {
            config,
            providers,
            snapshot: Mutex::new(snapshot),
            refresh_now: Notify::new(),
            language_setting: Mutex::new(setting),
            translucent: AtomicBool::new(false),
            order: Mutex::new(Vec::new()),
            logins: Mutex::new(HashMap::new()),
        }
    }

    /// Kopie des aktuellen Zustands, mit aktueller Sprache.
    pub fn snapshot(&self) -> Snapshot {
        let mut snap = self.snapshot.lock().unwrap().clone();
        self.stamp_language(&mut snap);
        snap
    }

    /// Sprache und Einstellung zusammen unter derselben Sperre lesen, damit nie
    /// eine neue Sprache mit der alten Einstellung (oder umgekehrt) zusammenkommt.
    fn stamp_language(&self, snap: &mut Snapshot) {
        let setting = self.language_setting.lock().unwrap();
        snap.lang = i18n::current();
        snap.language_setting = setting.clone();
        drop(setting);
        // Läuft für eine Karte gerade ein Login? (Panel zeigt dann "läuft …".)
        let logins = self.logins.lock().unwrap();
        for p in &mut snap.providers {
            p.login_running = logins.values().any(|card| *card == p.id);
        }
        drop(logins);
        // Akzentfarbe bei jedem Snapshot frisch lesen: So kommt eine in Windows
        // geänderte Farbe spätestens mit der nächsten Aktualisierung an.
        let (accent_on_dark, accent_on_light) = look::accent_colors();
        let (taskbar_color, taskbar_light) = look::taskbar_color();
        snap.look = look::Look {
            accent_on_dark,
            accent_on_light,
            translucent: self.translucent.load(Ordering::Relaxed),
            taskbar_color,
            taskbar_light,
        };
    }

    /// Login-Befehl der Karte mit dieser ID (nur aktive Karten).
    pub fn login_command(
        &self,
        card_id: &str,
    ) -> Option<anyhow::Result<crate::login::LoginCommand>> {
        self.providers
            .iter()
            .find(|p| p.id() == card_id)?
            .login_command()
    }

    /// Merkt sich einen laufenden Login; `false`, wenn für dieses Ziel schon einer läuft.
    pub fn begin_login(&self, target: &str, card_id: &str) -> bool {
        let mut logins = self.logins.lock().unwrap();
        if logins.contains_key(target) {
            return false;
        }
        logins.insert(target.to_string(), card_id.to_string());
        true
    }

    pub fn end_login(&self, target: &str) {
        self.logins.lock().unwrap().remove(target);
    }

    /// Reihenfolge der Karten (vom Panel gemeldet).
    pub fn order(&self) -> Vec<String> {
        self.order.lock().unwrap().clone()
    }

    /// Neue Reihenfolge übernehmen. Begrenzt, weil sie vom Panel kommt:
    /// höchstens 64 IDs à 64 Zeichen, sonst wird sie verworfen.
    pub fn set_order(&self, ids: Vec<String>) -> bool {
        let valid = ids.len() <= 64 && ids.iter().all(|id| id.len() <= 64);
        if valid {
            *self.order.lock().unwrap() = ids;
        }
        valid
    }

    /// Neue Spracheinstellung übernehmen (nur im Speicher; speichern macht `config`).
    /// Gibt zurück, ob sich die angezeigte Sprache tatsächlich geändert hat
    /// (z. B. "auto" -> "de" auf deutschem Windows ändert nichts).
    pub fn set_language(&self, setting: &str) -> bool {
        let mut current_setting = self.language_setting.lock().unwrap();
        let before = i18n::current();
        let after = i18n::resolve(Some(setting));
        i18n::set(after);
        *current_setting = setting.to_string();
        before != after
    }

    /// Ist ein Provider dieser Art laut Konfiguration aktiv (also im Snapshot)?
    /// Nach Art (`kind`), weil Anmelde-Karten und Geheimnisse pro Anbieter gelten,
    /// nicht pro einzelner Karte.
    pub fn is_active(&self, kind: &str) -> bool {
        self.snapshot
            .lock()
            .unwrap()
            .providers
            .iter()
            .any(|p| p.kind == kind)
    }

    pub fn is_refreshing(&self) -> bool {
        self.snapshot.lock().unwrap().refreshing
    }

    pub fn set_refreshing(&self, refreshing: bool) {
        self.snapshot.lock().unwrap().refreshing = refreshing;
    }

    /// Fragt alle Provider ab und übernimmt die Ergebnisse.
    pub async fn refresh(&self) -> Snapshot {
        // Wichtig: Den Mutex NICHT über ein `.await` hinweg halten.
        // Wir sperren erst, wenn alle Ergebnisse da sind.
        let results = providers::fetch_all(&self.providers).await;
        let now = Utc::now();

        let mut snap = self.snapshot.lock().unwrap();
        for (entry, result) in snap.providers.iter_mut().zip(results) {
            match result {
                Ok(usage) => {
                    entry.usage = Some(usage);
                    entry.error = None;
                    entry.updated_at = Some(now);
                    entry.configured = Some(true);
                }
                Err(err) => {
                    let configured = !err.is::<NotConfigured>();
                    entry.configured = Some(configured);
                    entry.error = Some(format!("{err:#}"));
                    // Login/Token entfernt: alte Werte verwerfen. Sonst (z. B. Netzfehler)
                    // bleiben sie stehen, damit man sie trotz Fehler noch sieht.
                    if !configured {
                        entry.usage = None;
                        entry.updated_at = None;
                    }
                }
            }
        }
        snap.refreshing = false;
        let mut copy = snap.clone();
        drop(snap); // Sperre freigeben, bevor `stamp_language` die andere Sperre nimmt.
        self.stamp_language(&mut copy);
        copy
    }
}
