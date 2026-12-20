//! Provider-Architektur: Jeder Anbieter ist ein eigenes Modul, das das
//! Trait `Provider` implementiert. Ein neuer Anbieter = neue Datei + Eintrag in `all()`.

mod antigravity;
mod claude;
mod codex;
mod common;
mod copilot;
mod deepl;
mod elevenlabs;
mod huggingface;
mod kimi;
mod magnific;
mod minimax;
mod mistral;
mod zai;

use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use async_trait::async_trait;

use crate::config::Config;
use crate::model::ProviderUsage;
use crate::secrets::Secret;

const USER_AGENT: &str = concat!("ManaTray/", env!("CARGO_PKG_VERSION"));

/// Gemeinsamer HTTP-Client für alle Provider mit Web-Abfragen.
/// Nur HTTPS und keine Weiterleitungen: Token und Cookies gehen so garantiert
/// nur an die URL, die der Provider selbst angibt.
pub fn http_client() -> reqwest::Client {
    reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .timeout(Duration::from_secs(20))
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .expect(trs!("HTTP-Client bauen", "build HTTP client"))
}

/// Höchstgröße einer Antwort, die wir lesen. Echte Antworten sind wenige KB groß;
/// die Grenze schützt vor riesigen Seiten eines fehlerhaften Servers oder Proxys.
const MAX_BODY: usize = 256 * 1024;

/// Liest eine JSON-Antwort Stück für Stück (höchstens `MAX_BODY` Bytes) und wandelt
/// sie in `T` um. Innere Fehlermeldungen (reqwest/serde) werden durch eigene ersetzt,
/// damit nie Antwortinhalte oder URLs im Panel landen.
///
/// `T: DeserializeOwned` heißt: irgendein Typ, den serde aus JSON bauen kann.
pub async fn read_json_limited<T: serde::de::DeserializeOwned>(
    mut response: reqwest::Response,
) -> Result<T> {
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| anyhow::anyhow!(tr!("Antwort abgebrochen", "Response interrupted")))?
    {
        if bytes.len() + chunk.len() > MAX_BODY {
            anyhow::bail!(tr!(
                "Antwort ungewöhnlich groß – abgebrochen",
                "Response unusually large – aborted"
            ));
        }
        bytes.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&bytes)
        .map_err(|_| anyhow::anyhow!(tr!("Antwort nicht lesbar", "Response unreadable")))
}

/// Das im Panel eintragbare Geheimnis eines Providers, falls er eins hat.
/// `&'static Secret`: Die Konstanten leben während des ganzen Programmlaufs.
pub fn secret_for(provider_id: &str) -> Option<&'static Secret> {
    match provider_id {
        "claude" => Some(&claude::SECRET),
        "huggingface" => Some(&huggingface::SECRET),
        "magnific" => Some(&magnific::SECRET),
        "deepl" => Some(&deepl::SECRET),
        "copilot" => Some(&copilot::SECRET),
        "zai" => Some(&zai::SECRET),
        "minimax" => Some(&minimax::SECRET),
        "kimi" => Some(&kimi::SECRET),
        "mistral" => Some(&mistral::SECRET),
        "elevenlabs" => Some(&elevenlabs::SECRET),
        _ => None,
    }
}

/// Ein Trait ist wie ein Interface: Es legt fest, welche Methoden ein Typ haben muss.
///
/// `Send + Sync` heißt, dass der Provider gefahrlos zwischen Threads geteilt
/// werden darf (die Abfragen laufen im Hintergrund).
///
/// `#[async_trait]`: Rust erlaubt `async fn` in Traits zwar inzwischen, aber
/// nicht, wenn man die Provider als `dyn Provider` in einer Liste mischen will.
/// Das Makro schreibt die Methode intern in eine Form um, die das erlaubt.
#[async_trait]
pub trait Provider: Send + Sync {
    /// Eindeutige ID dieser Karte (z. B. "claude" oder "chatgpt-firma-a").
    ///
    /// `&str` statt `&'static str`: Die meisten Provider geben feste Texte zurück,
    /// ChatGPT aber Namen aus der Konfiguration, die im Provider gespeichert sind.
    /// Rust prüft, dass der Text so lange lebt wie der Provider selbst.
    fn id(&self) -> &str;
    fn display_name(&self) -> &str;
    /// Art des Anbieters, wie sie in der Konfiguration steht (`[providers.<kind>]`)
    /// und im Panel Farbe und Symbol bestimmt. Meist dieselbe wie die ID; bei
    /// mehreren ChatGPT-Karten ist sie für alle "chatgpt".
    fn kind(&self) -> &str {
        self.id()
    }
    /// Ob der Provider ohne Eintrag in der Konfiguration aktiv ist.
    fn enabled_by_default(&self) -> bool {
        true
    }
    /// Schnelle lokale Vorprüfung ohne Netz (Datei da? Token gespeichert?), damit
    /// nicht eingerichtete Anbieter beim Start gar nicht erst kurz auftauchen.
    /// `None` = lässt sich lokal nicht sagen, die erste Abfrage entscheidet.
    fn configured_locally(&self) -> Option<bool> {
        None
    }
    /// Offizieller Login-Befehl des Anbieters, falls es einen gibt (Claude Code,
    /// Codex CLI, agy). `None` = Anmeldung per API-Key im Panel;
    /// `Some(Err(…))` = es gäbe einen, aber das Programm ist nicht installiert.
    fn login_command(&self) -> Option<Result<crate::login::LoginCommand>> {
        None
    }
    /// Gibt es einen Login-Befehl? (Ohne die Programmsuche von `login_command`.)
    fn supports_login(&self) -> bool {
        false
    }
    /// Liest das aktuelle Kontingent. Darf selbst kein Kontingent verbrauchen.
    async fn fetch(&self) -> Result<ProviderUsage>;
}

/// Fehlerart "für diesen Anbieter ist nichts eingerichtet" (kein Login, kein Token).
/// Solche Anbieter zeigt das Hauptpanel nicht, nur das Anmelde-Menü.
/// Ein *abgelaufener* Login ist dagegen ein normaler Fehler und bleibt sichtbar.
#[derive(Debug)]
pub struct NotConfigured(pub &'static str);

impl std::fmt::Display for NotConfigured {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}

impl std::error::Error for NotConfigured {}

/// Alle bekannten Provider, in Anzeigereihenfolge. ChatGPT kann mehrere Karten
/// liefern (eine pro Eintrag in `[[providers.chatgpt.accounts]]`).
fn all(config: &Config) -> Vec<Arc<dyn Provider>> {
    let mut list: Vec<Arc<dyn Provider>> = vec![
        Arc::new(antigravity::Antigravity::default()),
        Arc::new(claude::Claude::default()),
        Arc::new(huggingface::HuggingFace::default()),
        Arc::new(magnific::Magnific::default()),
        // Weitere Anbieter mit API-Key (ungetestet, siehe Kopf der jeweiligen Datei).
        Arc::new(copilot::Copilot::from_config(config)),
        Arc::new(zai::Zai::from_config(config)),
        Arc::new(minimax::MiniMax::default()),
        Arc::new(kimi::Kimi::from_config(config)),
        Arc::new(mistral::Mistral::default()),
        Arc::new(elevenlabs::ElevenLabs::default()),
        Arc::new(deepl::DeepL::default()),
    ];
    // `extend` hängt alle Elemente eines Iterators an; `map` packt jede
    // ChatGPT-Karte in einen `Arc<dyn Provider>`.
    list.extend(
        codex::Codex::from_config(config)
            .into_iter()
            .map(|c| Arc::new(c) as Arc<dyn Provider>),
    );
    list
}

/// Die laut Konfiguration eingeschalteten Provider.
///
/// `Arc` ist ein Zeiger mit Referenzzählung: Mehrere Stellen (Hintergrund-Task,
/// Panel-Befehle) können denselben Provider besitzen, ohne ihn zu kopieren.
pub fn enabled(config: &Config) -> Vec<Arc<dyn Provider>> {
    all(config)
        .into_iter()
        // Ein-/Ausschalten gilt pro Art: `[providers.chatgpt] enabled = false`
        // schaltet alle ChatGPT-Karten ab.
        .filter(|p| config.is_enabled(p.kind(), p.enabled_by_default()))
        .collect()
}

/// Für `manatray --list-chatgpt-workspaces`.
pub use codex::{WorkspaceInfo, list_workspaces};

/// Obergrenze pro Abfrage, damit ein hängender Provider die anderen nicht blockiert.
const FETCH_TIMEOUT: Duration = Duration::from_secs(45);

/// Fragt alle Provider gleichzeitig ab. Jeder liefert sein eigenes `Result`,
/// ein Fehler bei einem Anbieter betrifft die anderen also nicht.
pub async fn fetch_all(providers: &[Arc<dyn Provider>]) -> Vec<Result<ProviderUsage>> {
    let futures = providers.iter().map(|p| async move {
        match tokio::time::timeout(FETCH_TIMEOUT, p.fetch()).await {
            Ok(result) => result,
            Err(_) => Err(anyhow::anyhow!(tr!(
                "Zeitüberschreitung nach {} s",
                "Timed out after {} s",
                FETCH_TIMEOUT.as_secs()
            ))),
        }
    });
    // `join_all` startet alle Futures und wartet, bis alle fertig sind.
    // Die Ergebnisse kommen in derselben Reihenfolge zurück wie `providers`.
    futures::future::join_all(futures).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::Context;

    #[test]
    fn not_configured_survives_context() {
        // `is::<T>()` findet den Typ auch, wenn das Fehlerobjekt mit `.context()`
        // umhüllt wurde – darauf verlässt sich state.rs.
        let err: anyhow::Error = NotConfigured("nicht angemeldet").into();
        assert!(err.is::<NotConfigured>());
        let wrapped = Err::<(), _>(err).context("Hinweis").unwrap_err();
        assert!(wrapped.is::<NotConfigured>());
        assert!(!anyhow::anyhow!("Netzfehler").is::<NotConfigured>());
    }
}
