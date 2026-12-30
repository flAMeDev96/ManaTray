//! Shared application state: which providers are active and what they last reported.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use chrono::Utc;
use tokio::sync::Notify;

use crate::config::{self, Config};
use crate::i18n;
use crate::look;
use crate::model::{ProviderSnapshot, Snapshot};
use crate::platform;
use crate::providers::{self, NotConfigured, Provider};

pub struct AppState {
    pub config: Config,
    providers: Vec<Arc<dyn Provider>>,
    /// `Mutex` guards the data because the background task and panel commands
    /// access it concurrently. Calling `lock()` grants exclusive access until
    /// the returned guard variable goes out of scope.
    snapshot: Mutex<Snapshot>,
    /// Signal for "refresh now" (refresh button, tray menu).
    pub refresh_now: Notify,
    /// Language setting ("auto", "de", "en"); toggleable in the panel.
    language_setting: Mutex<String>,
    /// Is the translucent window effect currently applied to the panel?
    /// `AtomicBool`: a boolean that multiple threads can read/write without a Mutex.
    pub translucent: AtomicBool,
    /// Order of cards from the panel (card IDs), for the tray icon.
    order: Mutex<Vec<String>>,
    /// Running sign-ins: target (program + Codex dir) -> card ID. Locked by
    /// target so two cards sharing the same sign-in do not launch it twice.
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
                    // Asking the key store can open a password dialog on macOS and
                    // Linux. This runs before the app has a window, so leave it to
                    // the first refresh there; until then the cards are hidden.
                    configured: if cfg!(windows) {
                        p.configured_locally()
                    } else {
                        Some(false)
                    },
                })
                .collect(),
            refresh_minutes: config.refresh_minutes(),
            refreshing: false,
            config_path: config::config_path().display().to_string(),
            config_error,
            lang: i18n::current(),
            language_setting: String::new(),
            app_version: env!("CARGO_PKG_VERSION"),
            platform: platform::NAME,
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

    /// Copy of the current state, with the current language.
    pub fn snapshot(&self) -> Snapshot {
        let mut snap = self.snapshot.lock().unwrap().clone();
        self.stamp_language(&mut snap);
        snap
    }

    /// Read language and setting together under the same lock so a new
    /// language can never be paired with an old setting (or vice versa).
    fn stamp_language(&self, snap: &mut Snapshot) {
        let setting = self.language_setting.lock().unwrap();
        snap.lang = i18n::current();
        snap.language_setting = setting.clone();
        drop(setting);
        // Is a sign-in currently running for a card? (Panel then shows "running ...".)
        let logins = self.logins.lock().unwrap();
        for p in &mut snap.providers {
            p.login_running = logins.values().any(|card| *card == p.id);
        }
        drop(logins);
        // Read accent color fresh on every snapshot so a color changed in
        // the system takes effect no later than the next refresh.
        let (accent_on_dark, accent_on_light) = platform::accent_colors();
        let (taskbar_color, taskbar_light) = platform::taskbar_color();
        snap.look = look::Look {
            accent_on_dark,
            accent_on_light,
            translucent: self.translucent.load(Ordering::Relaxed),
            taskbar_color,
            taskbar_light,
        };
    }

    /// Sign-in command for the card with this ID (active cards only).
    pub fn login_command(
        &self,
        card_id: &str,
    ) -> Option<anyhow::Result<crate::login::LoginCommand>> {
        self.providers
            .iter()
            .find(|p| p.id() == card_id)?
            .login_command()
    }

    /// Records an active sign-in; returns `false` if one is already running for this target.
    pub fn begin_login(&self, target: &str, card_id: &str) -> bool {
        let mut logins = self.logins.lock().unwrap();
        if logins.contains_key(target) {
            return false;
        }
        logins.insert(target.to_string(), card_id.to_string());
        true
    }

    /// Tells the provider of this card that the sign-in was successful.
    pub fn signed_in(&self, card_id: &str) {
        if let Some(provider) = self.providers.iter().find(|p| p.id() == card_id) {
            provider.signed_in();
        }
    }

    pub fn end_login(&self, target: &str) {
        self.logins.lock().unwrap().remove(target);
    }

    /// Order of cards (reported by the panel).
    pub fn order(&self) -> Vec<String> {
        self.order.lock().unwrap().clone()
    }

    /// Apply a new order. Bounded because it comes from the panel:
    /// at most 64 IDs of 64 characters each, otherwise ignored.
    pub fn set_order(&self, ids: Vec<String>) -> bool {
        let valid = ids.len() <= 64 && ids.iter().all(|id| id.len() <= 64);
        if valid {
            *self.order.lock().unwrap() = ids;
        }
        valid
    }

    /// Apply a new language setting (in memory only; `config` persists it).
    /// Returns whether the displayed language actually changed
    /// (e.g. "auto" -> "de" on German Windows changes nothing).
    pub fn set_language(&self, setting: &str) -> bool {
        let mut current_setting = self.language_setting.lock().unwrap();
        let before = i18n::current();
        let after = i18n::resolve(Some(setting));
        i18n::set(after);
        *current_setting = setting.to_string();
        before != after
    }

    /// Is a provider of this kind active according to the config (i.e. in the snapshot)?
    /// Matched by `kind` because sign-in pages and secrets apply per provider,
    /// not per individual card.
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

    /// Queries all providers and applies the results.
    pub async fn refresh(&self) -> Snapshot {
        // Important: do NOT hold the Mutex across an `.await`.
        // We only lock once all results are ready.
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
                    // Login/token removed: discard stale values. Otherwise (e.g. network error)
                    // keep them so they remain visible despite the error.
                    if !configured {
                        entry.usage = None;
                        entry.updated_at = None;
                    }
                }
            }
        }
        snap.refreshing = false;
        let mut copy = snap.clone();
        drop(snap); // Release lock before `stamp_language` acquires the other lock.
        self.stamp_language(&mut copy);
        copy
    }
}
