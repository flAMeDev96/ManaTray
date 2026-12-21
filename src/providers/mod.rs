//! Provider architecture: each provider is its own module implementing the
//! `Provider` trait. Adding a provider = new file + entry in `all()`.

mod antigravity;
mod breaker;
mod claude;
mod cli_tool;
mod codex;
mod common;
mod copilot;
mod deepl;
mod deepseek;
mod elevenlabs;
mod grok;
mod huggingface;
mod kimi;
mod magnific;
mod minimax;
mod mistral;
mod muse;
mod opencode;
mod openrouter;
mod zai;

use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use async_trait::async_trait;

use crate::config::Config;
use crate::model::ProviderUsage;
use crate::secrets::Secret;

const USER_AGENT: &str = concat!("ManaTray/", env!("CARGO_PKG_VERSION"));

/// Shared HTTP client for all providers that make web requests.
/// HTTPS only and no redirects: tokens and cookies are guaranteed to go
/// only to the URL specified by the provider itself.
pub fn http_client() -> reqwest::Client {
    reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .timeout(Duration::from_secs(20))
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .expect(trs!("HTTP-Client bauen", "build HTTP client"))
}

/// Maximum response size we will read. Real responses are a few KB;
/// this limit guards against huge pages from a misbehaving server or proxy.
const MAX_BODY: usize = 256 * 1024;

/// Reads a JSON response chunk by chunk (at most `MAX_BODY` bytes) and deserializes
/// it into `T`. Inner error messages (reqwest/serde) are replaced with our own so
/// response bodies or URLs never leak into the panel.
///
/// `T: DeserializeOwned` means any type that serde can construct from JSON.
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

/// All secrets that can be entered in the panel, by provider kind. One list for
/// entering, reading and removing them (cleanup.rs), so none is forgotten.
/// `&'static Secret`: these live for the entire program lifetime.
pub static SECRETS: [(&str, &Secret); 13] = [
    ("claude", &claude::SECRET),
    ("huggingface", &huggingface::SECRET),
    ("magnific", &magnific::SECRET),
    ("deepl", &deepl::SECRET),
    ("copilot", &copilot::SECRET),
    ("zai", &zai::SECRET),
    ("minimax", &minimax::SECRET),
    ("kimi", &kimi::SECRET),
    ("mistral", &mistral::SECRET),
    ("elevenlabs", &elevenlabs::SECRET),
    ("opencode", &opencode::SECRET),
    ("openrouter", &openrouter::SECRET),
    ("deepseek", &deepseek::SECRET),
];

/// The panel-editable secret of a provider, if it has one.
pub fn secret_for(kind: &str) -> Option<&'static Secret> {
    SECRETS
        .iter()
        .find(|(k, _)| *k == kind)
        .map(|(_, secret)| *secret)
}

/// A trait is like an interface: it defines which methods a type must implement.
///
/// `Send + Sync` means the provider can be safely shared across threads
/// (fetches run in the background).
///
/// `#[async_trait]`: Rust now allows `async fn` in traits, but not when
/// mixing providers as `dyn Provider` in a list. The macro rewrites the
/// method internally into a form that allows dynamic dispatch.
#[async_trait]
pub trait Provider: Send + Sync {
    /// Unique ID of this card (e.g. "claude" or "chatgpt-company-a").
    ///
    /// `&str` instead of `&'static str`: most providers return fixed literals,
    /// whereas ChatGPT returns names from the config stored inside the provider.
    /// Rust checks that the string lives as long as the provider itself.
    fn id(&self) -> &str;
    fn display_name(&self) -> &str;
    /// Provider kind as written in the config (`[providers.<kind>]`) and used
    /// in the panel for color and icon. Usually the same as the ID; for
    /// multiple ChatGPT cards, it is "chatgpt" for all of them.
    fn kind(&self) -> &str {
        self.id()
    }
    /// Whether the provider is active without a config entry.
    fn enabled_by_default(&self) -> bool {
        true
    }
    /// Fast local pre-check without network (file present? token stored?) so
    /// unconfigured providers do not briefly flash on startup.
    /// `None` = cannot be determined locally; the first fetch decides.
    fn configured_locally(&self) -> Option<bool> {
        None
    }
    /// Official login command of the provider, if one exists (Claude Code,
    /// Codex CLI, agy). `None` = sign in via API key in the panel;
    /// `Some(Err(...))` = one exists, but the program is not installed.
    fn login_command(&self) -> Option<Result<crate::login::LoginCommand>> {
        None
    }
    /// Whether a login command exists (without running `login_command`'s program search).
    fn supports_login(&self) -> bool {
        false
    }
    /// Called after a successful sign-in for this card, e.g. to end a pause.
    fn signed_in(&self) {}
    /// Reads the current quota. Must not consume quota itself.
    async fn fetch(&self) -> Result<ProviderUsage>;
}

/// Error type meaning "nothing is set up for this provider" (no login, no token).
/// Such providers are hidden from the main panel and only shown in the sign-in menu.
/// An *expired* login, by contrast, is a normal error and stays visible.
#[derive(Debug)]
pub struct NotConfigured(pub &'static str);

impl std::fmt::Display for NotConfigured {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}

impl std::error::Error for NotConfigured {}

/// All known providers, in display order. ChatGPT can produce multiple cards
/// (one per entry in `[[providers.chatgpt.accounts]]`).
fn all(config: &Config) -> Vec<Arc<dyn Provider>> {
    let mut list: Vec<Arc<dyn Provider>> = vec![
        Arc::new(antigravity::Antigravity::default()),
        Arc::new(claude::Claude::default()),
        Arc::new(huggingface::HuggingFace::default()),
        Arc::new(magnific::Magnific::default()),
        // Additional API-key providers (untested, see the header of each file).
        Arc::new(copilot::Copilot::from_config(config)),
        Arc::new(zai::Zai::from_config(config)),
        Arc::new(minimax::MiniMax::default()),
        Arc::new(kimi::Kimi::from_config(config)),
        Arc::new(mistral::Mistral::default()),
        Arc::new(elevenlabs::ElevenLabs::default()),
        Arc::new(deepl::DeepL::default()),
        Arc::new(grok::Grok::default()),
        Arc::new(muse::Muse::default()),
        Arc::new(opencode::OpenCode::default()),
        Arc::new(openrouter::OpenRouter::default()),
        Arc::new(deepseek::DeepSeek::default()),
    ];
    // `extend` appends all items from an iterator; `map` wraps each
    // ChatGPT card in an `Arc<dyn Provider>`.
    list.extend(
        codex::Codex::from_config(config)
            .into_iter()
            .map(|c| Arc::new(c) as Arc<dyn Provider>),
    );
    list
}

/// Providers enabled according to the configuration.
///
/// `Arc` is a reference-counted pointer: multiple places (background task,
/// panel commands) can share ownership of the same provider without copying it.
pub fn enabled(config: &Config) -> Vec<Arc<dyn Provider>> {
    all(config)
        .into_iter()
        // Enabling/disabling applies per kind: `[providers.chatgpt] enabled = false`
        // disables all ChatGPT cards.
        .filter(|p| config.is_enabled(p.kind(), p.enabled_by_default()))
        .collect()
}

/// For `manatray --list-chatgpt-workspaces`.
pub use codex::{WorkspaceInfo, list_workspaces};

/// Upper bound per fetch so a stalled provider does not block the others.
const FETCH_TIMEOUT: Duration = Duration::from_secs(45);

/// Queries all providers concurrently. Each returns its own `Result`,
/// so an error in one provider does not affect the others.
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
    // `join_all` runs all futures concurrently and waits until all finish.
    // Results come back in the same order as `providers`.
    futures::future::join_all(futures).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::Context;

    #[test]
    fn not_configured_survives_context() {
        // `is::<T>()` still finds the type even when the error is wrapped with
        // `.context()` - state.rs relies on this.
        let err: anyhow::Error = NotConfigured("nicht angemeldet").into();
        assert!(err.is::<NotConfigured>());
        let wrapped = Err::<(), _>(err).context("Hinweis").unwrap_err();
        assert!(wrapped.is::<NotConfigured>());
        assert!(!anyhow::anyhow!("Netzfehler").is::<NotConfigured>());
    }
}
