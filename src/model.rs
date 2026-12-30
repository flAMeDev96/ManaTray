//! Shared data types returned by all providers and displayed by the panel and CLI.
//!
//! `#[derive(Serialize)]` lets serde automatically generate code to convert the struct
//! to JSON, so Tauri can send it directly to the panel (JavaScript).

use chrono::{DateTime, Local, Utc};
use serde::Serialize;

use crate::i18n::Lang;

/// A quota window, e.g. "5 hours" or "Week".
#[derive(Debug, Clone, Serialize)]
pub struct UsageWindow {
    /// Optional group within a provider (Antigravity: "Gemini Models").
    pub group: Option<String>,
    pub label: String,
    /// Remaining quota from 0.0 to 1.0. `None` means "unknown" – not "exhausted".
    /// (Known = `Some`.)
    pub remaining_fraction: Option<f64>,
    /// When the window resets to full (if reported by the provider).
    pub resets_at: Option<DateTime<Utc>>,
    /// Optional extra text in absolute numbers, e.g. "180 of 300 s remaining".
    pub detail: Option<String>,
    /// Value for quotas without a total, e.g. a prepaid balance "12.40 USD".
    /// Shown instead of percentage and bar.
    pub amount: Option<String>,
    /// Secondary window: the panel shows its group collapsed (expandable).
    /// It still counts toward the tray icon and tooltip.
    pub collapsed: bool,
}

impl UsageWindow {
    /// The value as text: a fixed amount if there is one, otherwise the percentage.
    pub fn value_text(&self) -> String {
        match &self.amount {
            Some(amount) => amount.clone(),
            None => format_percent(self.remaining_fraction),
        }
    }
}

/// Everything a provider returns from a single fetch.
#[derive(Debug, Clone, Default, Serialize)]
pub struct ProviderUsage {
    pub plan: Option<String>,
    /// Where the values came from, e.g. "OAuth (Claude Code)".
    pub source: Option<String>,
    pub windows: Vec<UsageWindow>,
    /// Usage beyond the included quota (bought credits, pay-as-you-go).
    /// Separate from `windows`, so it never counts as the "lowest" quota.
    pub extra: Option<ExtraUsage>,
}

/// Extra usage that continues once the included quota is used up.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ExtraUsage {
    /// Can it be used right now (switched on, limit not reached, credit left)?
    /// `None` = the provider does not say.
    pub active: Option<bool>,
    /// Remaining share of the spending limit or credit, if a total is known.
    pub remaining_fraction: Option<f64>,
    /// Text in absolute numbers, e.g. "4.20 of 50.00 USD used".
    pub detail: String,
}

impl ProviderUsage {
    /// The window with the lowest known remaining quota.
    ///
    /// `iter()` loops over the windows, `filter` keeps only known values,
    /// and `min_by` finds the smallest. Because `f64` has no total ordering
    /// due to NaN, we compare with `total_cmp` instead of `<`.
    pub fn lowest(&self) -> Option<&UsageWindow> {
        self.windows
            .iter()
            .filter(|w| w.remaining_fraction.is_some())
            .min_by(|a, b| {
                let a = a.remaining_fraction.unwrap_or(1.0);
                let b = b.remaining_fraction.unwrap_or(1.0);
                a.total_cmp(&b)
            })
    }

    /// Is an included quota used up while extra usage keeps the provider usable?
    pub fn runs_on_extra(&self) -> bool {
        self.extra.as_ref().is_some_and(|e| e.active == Some(true))
            && self
                .lowest()
                .and_then(|w| w.remaining_fraction)
                .is_some_and(|f| f <= 0.0)
    }
}

/// State of a provider as displayed by the panel.
#[derive(Debug, Clone, Serialize)]
pub struct ProviderSnapshot {
    /// Unique card ID (ordering, collapsed state).
    pub id: String,
    /// Provider type (color, icon, sign-in card), e.g. "chatgpt".
    pub kind: String,
    pub display_name: String,
    /// Last successfully fetched values (kept on error).
    pub usage: Option<ProviderUsage>,
    /// Error from the last fetch, if it failed.
    pub error: Option<String>,
    /// Timestamp of the last successful fetch.
    pub updated_at: Option<DateTime<Utc>>,
    /// Whether the provider has an official login CLI that ManaTray can launch.
    pub login: bool,
    /// Whether a login is currently running for this card.
    pub login_running: bool,
    /// Whether the provider is configured (login/token present).
    /// `None` = not checked yet (before the first fetch).
    pub configured: Option<bool>,
}

/// Overall state sent to the panel.
#[derive(Debug, Clone, Serialize)]
pub struct Snapshot {
    pub providers: Vec<ProviderSnapshot>,
    pub refresh_minutes: u64,
    pub refreshing: bool,
    pub config_path: String,
    pub config_error: Option<String>,
    /// Language currently used to generate texts ("de"/"en").
    pub lang: Lang,
    /// Language preference: "auto", "de", or "en" (for the selector in the panel).
    pub language_setting: String,
    /// Version from Cargo.toml. `env!` reads it at compile time.
    pub app_version: &'static str,
    /// "windows", "macos" or "linux": the panel adapts its texts to it.
    pub platform: &'static str,
    /// Appearance of the system (accent color, translucent backdrop).
    pub look: crate::look::Look,
}

/// Remaining quota formatted as text, e.g. "83 %" or "unknown".
pub fn format_percent(fraction: Option<f64>) -> String {
    match fraction {
        Some(f) => format!("{:.0} %", f * 100.0),
        None => trs!("unbekannt", "unknown").to_string(),
    }
}

/// Reset countdown as text, e.g. "Reset in 6 d 22 h", "Reset in 12 min",
/// "Reset in < 1 min", or "Reset due" (timestamp already passed, data still stale).
pub fn format_reset(until: DateTime<Utc>, now: DateTime<Utc>) -> String {
    let seconds = (until - now).num_seconds();
    if seconds <= 0 {
        return trs!("Reset fällig", "Reset due").to_string();
    }
    let minutes = seconds / 60;
    let (days, hours, mins) = (minutes / 1440, (minutes % 1440) / 60, minutes % 60);
    let rest = if days > 0 {
        tr!("{days} T {hours} Std", "{days} d {hours} h")
    } else if hours > 0 {
        tr!("{hours} Std {mins} Min", "{hours} h {mins} min")
    } else if mins > 0 {
        tr!("{mins} Min", "{mins} min")
    } else {
        trs!("< 1 Min", "< 1 min").to_string()
    };
    format!("Reset in {rest}")
}

/// Reset timestamp in local time, e.g. "26.12. 15:28" or "Dec 26, 15:28".
pub fn format_local(at: DateTime<Utc>) -> String {
    let pattern = trs!("%d.%m. %H:%M", "%b %d, %H:%M");
    at.with_timezone(&Local).format(pattern).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn countdown_formats() {
        let now = Utc.with_ymd_and_hms(2026, 12, 19, 16, 0, 0).unwrap();
        let at = |secs: i64| now + chrono::Duration::seconds(secs);
        assert_eq!(format_reset(at(12 * 60), now), "Reset in 12 Min");
        assert_eq!(format_reset(at(195 * 60), now), "Reset in 3 Std 15 Min");
        assert_eq!(format_reset(at(166 * 3600), now), "Reset in 6 T 22 Std");
        assert_eq!(format_reset(at(30), now), "Reset in < 1 Min");
        assert_eq!(format_reset(at(0), now), "Reset fällig");
        assert_eq!(format_reset(at(-300), now), "Reset fällig");
    }
}
