//! Antigravity (Google AI Pro) via the `agy` CLI.
//!
//! `agy -p /usage --output-format json` is answered locally by agy without calling a model:
//! no quota consumption, no conversation, approx. 2-3 seconds.
//!
//! WARNING: Before agy 1.1.11, `-p /usage` is a normal prompt and would
//! consume quota. Therefore, several safeguards are in place:
//! - Check the version before ever invoking `/usage` (re-check whenever
//!   the agy binary changes, e.g. after an update).
//! - Inspect the usage counters in the response first, regardless of the rest:
//!   used turns or tokens stop further calls (see breaker.rs).
//! - Unclear responses (e.g. a timeout) pause polling for a while.
//!
//! Without a network connection agy exits with code 1 and prints JSON with
//! `status` "ERROR" and all counters 0. That is an ordinary error: polling
//! simply continues with the next refresh.
//!
//! Error messages never include raw agy output, only our own text.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde::Deserialize;

use super::Provider;
use super::breaker::{Breaker, Cost, Installed, cost, find_json, has_text_answer};
use super::cli_tool::{RunError, RunErrorKind, parse_version, version_at_least};
use crate::model::{ProviderUsage, UsageWindow};

/// Starting from this version, `/usage` in print mode is a local command.
const MIN_VERSION: (u32, u32, u32) = (1, 1, 11);
const COMMAND_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Default)]
pub struct Antigravity {
    /// Verified agy binary. If the file changes, the version is re-checked.
    /// We never hold the Mutex across an `.await`.
    checked: Mutex<Option<Installed>>,
    breaker: Breaker,
}

#[async_trait]
impl Provider for Antigravity {
    fn id(&self) -> &str {
        "antigravity"
    }

    fn display_name(&self) -> &str {
        "Antigravity"
    }

    fn supports_login(&self) -> bool {
        true
    }

    fn login_command(&self) -> Option<Result<crate::login::LoginCommand>> {
        Some(login_command())
    }

    fn configured_locally(&self) -> Option<bool> {
        // Without the agy binary: definitely not configured. Otherwise the query decides.
        if candidates().is_empty() {
            Some(false)
        } else {
            None
        }
    }

    async fn fetch(&self) -> Result<ProviderUsage> {
        let agy = self.checked_agy().await?;

        let args = [
            "--print-timeout",
            "20s",
            "-p",
            "/usage",
            "--output-format",
            "json",
        ];
        let call = self.breaker.start("agy", &agy)?;
        let result = run(&agy.path, &args).await;

        let verdict = match result {
            Ok(stdout) => evaluate(&stdout, true),
            Err(err) => match err.kind {
                RunErrorKind::Exit { ref stdout, .. } if err.printed() => evaluate(stdout, false),
                // `/usage` ignores the print timeout, so a hanging connection ends here.
                RunErrorKind::Timeout => Verdict::Unclear(err.into()),
                // Not started, or failed without output: nothing was consumed.
                _ => Verdict::Failed(err.into()),
            },
        };
        match verdict {
            Verdict::Usage(usage) => {
                call.answered();
                Ok(usage)
            }
            Verdict::Failed(err) => {
                call.failed();
                Err(err)
            }
            Verdict::Unclear(err) => {
                call.unclear();
                Err(err)
            }
            Verdict::Spent(err) => {
                call.spent();
                Err(err)
            }
        }
    }

    fn signed_in(&self) {
        self.breaker.signed_in();
    }
}

impl Antigravity {
    /// A verified agy binary. Served from cache if the file is unchanged,
    /// otherwise re-discovered and version-checked.
    async fn checked_agy(&self) -> Result<Installed> {
        // Grab a copy from the Mutex and immediately release the lock.
        let cached = self.checked.lock().unwrap().clone();
        if let Some(agy) = cached
            && agy.modified.is_some()
            && crate::platform::is_program(&agy.path)
            && Installed::at(&agy.path) == agy
        {
            return Ok(agy);
        }
        let agy = find_checked_binary().await?;
        *self.checked.lock().unwrap() = Some(agy.clone());
        Ok(agy)
    }
}

/// Login command for agy (`agy login`, opens the browser).
/// `agy login` is only available starting from this version.
const MIN_LOGIN_VERSION: (u32, u32, u32) = (1, 5, 28);

pub(super) fn login_command() -> Result<crate::login::LoginCommand> {
    let programs = candidates();
    if programs.is_empty() {
        return Err(crate::login::not_installed("agy"));
    }
    // First installation that is new enough. This runs on a background thread
    // (see app.rs), so blocking on the async version check is fine; `run` has
    // the same timeout and hidden console window as polling.
    for program in programs {
        let new_enough = tauri::async_runtime::block_on(run(&program, &["--version"]))
            .ok()
            .and_then(|out| version_at_least(&out, MIN_LOGIN_VERSION))
            .unwrap_or(false);
        if new_enough {
            return Ok(crate::login::LoginCommand {
                program,
                args: vec!["login"],
                env: Vec::new(),
            });
        }
    }
    bail!(tr!(
        "agy zu alt für die Anmeldung – bitte agy aktualisieren (mindestens 1.5.28)",
        "agy too old for sign-in – please update agy (at least 1.5.28)"
    ))
}

/// Only absolute paths to local programs, so a different agy cannot be launched later.
/// Keep all candidates so an older installation cannot hide a newer one.
fn candidates() -> Vec<PathBuf> {
    #[cfg(windows)]
    let preferred: Vec<_> = dirs::data_local_dir()
        .map(|local| {
            local
                .join("agy")
                .join("bin")
                .join(crate::platform::exe_name("agy"))
        })
        .into_iter()
        .collect();
    #[cfg(unix)]
    let preferred = Vec::new();

    crate::login::program_candidates("agy", &preferred).collect()
}

/// First agy binary found with a sufficient version.
/// An outdated first installation does not hide a newer one later in the list.
async fn find_checked_binary() -> Result<Installed> {
    let mut last_error: Option<anyhow::Error> = None;
    for path in candidates() {
        match run(&path, &["--version"]).await {
            Ok(out) => {
                let Some(version) = parse_version(&out) else {
                    last_error = Some(anyhow::anyhow!(tr!(
                        "agy-Version nicht lesbar",
                        "Could not read agy version"
                    )));
                    continue;
                };
                // A pre-release of exactly the minimum version ("1.1.11-rc.1")
                // may predate the fix, so it counts as too old.
                if version_at_least(&out, MIN_VERSION) != Some(true) {
                    last_error = Some(anyhow::anyhow!(tr!(
                        "agy {}.{}.{} ist zu alt (mindestens {}.{}.{} nötig, sonst würde /usage Kontingent verbrauchen)",
                        "agy {}.{}.{} is too old (at least {}.{}.{} required, otherwise /usage would consume quota)",
                        version.0,
                        version.1,
                        version.2,
                        MIN_VERSION.0,
                        MIN_VERSION.1,
                        MIN_VERSION.2
                    )));
                    continue;
                }
                return Ok(Installed::at(&path));
            }
            Err(err) => last_error = Some(err.into()),
        }
    }
    match last_error {
        Some(err) => Err(err.context(tr!("agy nicht nutzbar", "agy cannot be used"))),
        // Not installed is not an error, just "not configured": the card stays
        // out of the main panel (important for anyone without Antigravity).
        None => {
            Err(super::NotConfigured(trs!("agy nicht installiert", "agy not installed")).into())
        }
    }
}

/// Runs agy (see `cli_tool::run`).
async fn run(program: &Path, args: &[&str]) -> std::result::Result<String, RunError> {
    super::cli_tool::run("agy", program, args, COMMAND_TIMEOUT).await
}

// ---------------------------------------------------------------------------
// JSON format of `agy -p /usage --output-format json` (as of agy 1.6.1).
// serde ignores unknown fields; missing optional fields become `None`.
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
struct AgyOutput {
    command: Option<AgyCommand>,
}

#[derive(Deserialize)]
struct AgyCommand {
    name: String,
    data: AgyUsageData,
}

#[derive(Deserialize)]
struct AgyUsageData {
    groups: Vec<AgyGroup>,
}

#[derive(Deserialize)]
struct AgyGroup {
    name: String,
    buckets: Vec<AgyBucket>,
}

#[derive(Deserialize)]
struct AgyBucket {
    name: String,
    window: Option<String>,
    remaining_fraction: Option<f64>,
    /// ISO-8601 text or (fallback) epoch seconds, so accept an arbitrary JSON value first.
    reset_time: Option<serde_json::Value>,
}

/// Result of a `/usage` call, see breaker.rs for the consequences.
enum Verdict {
    Usage(ProviderUsage),
    /// Ordinary error, nothing consumed.
    Failed(anyhow::Error),
    /// We cannot tell whether something was consumed.
    Unclear(anyhow::Error),
    /// agy treated `/usage` as a prompt.
    Spent(anyhow::Error),
}

/// Judges the output of agy. `succeeded`: exit code 0.
fn evaluate(stdout: &str, succeeded: bool) -> Verdict {
    // Untyped JSON first, so the counters are checked even if the rest of the
    // response has an unexpected format.
    let Some(value) = find_json(stdout) else {
        return Verdict::Unclear(anyhow::anyhow!(tr!(
            "agy-Ausgabe ist kein gültiges JSON",
            "agy output is not valid JSON"
        )));
    };

    let cost = cost(&value);
    if cost == Cost::Spent {
        return Verdict::Spent(anyhow::anyhow!(tr!(
            "agy hat /usage als Prompt behandelt – Abfragen gestoppt",
            "agy treated /usage as a prompt – polling stopped"
        )));
    }
    if !succeeded {
        let error = anyhow::anyhow!(tr!(
            "agy konnte das Kontingent gerade nicht abrufen (offline oder nicht angemeldet?)",
            "agy could not fetch the quota right now (offline or not signed in?)"
        ));
        let reported = value.get("status").and_then(serde_json::Value::as_str) == Some("ERROR");
        return if reported && cost == Cost::Free {
            Verdict::Failed(error)
        } else {
            Verdict::Unclear(error)
        };
    }
    // Without `command`, agy answered in free text instead of running the command.
    // Only harmless if the counters prove that no model was involved.
    let no_command = value.get("command").is_none_or(serde_json::Value::is_null);
    if no_command && cost != Cost::Free && has_text_answer(&value) {
        return Verdict::Spent(anyhow::anyhow!(tr!(
            "agy hat keine Kontingentdaten, sondern eine Textantwort geliefert – Abfragen gestoppt",
            "agy returned a text response instead of quota data – polling stopped"
        )));
    }
    match (parse_usage(value), cost) {
        (Ok(usage), _) => Verdict::Usage(usage),
        (Err(err), Cost::Free) => Verdict::Failed(err),
        (Err(err), _) => Verdict::Unclear(err),
    }
}

fn parse_usage(value: serde_json::Value) -> Result<ProviderUsage> {
    let out: AgyOutput = serde_json::from_value(value).map_err(|_| {
        anyhow::anyhow!(tr!(
            "agy-Antwort hat ein unerwartetes Format",
            "agy response has an unexpected format"
        ))
    })?;
    let command = out.command.with_context(|| {
        tr!(
            "agy hat keine Kontingentdaten geliefert",
            "agy returned no quota data"
        )
    })?;
    if command.name != "usage" {
        bail!(tr!(
            "agy hat einen unerwarteten Befehl beantwortet",
            "agy responded to an unexpected command"
        ));
    }

    let mut windows = Vec::new();
    for group in command.data.groups {
        let (group_name, collapsed) = group_display(&group.name);
        let mut group_windows: Vec<(u8, UsageWindow)> = group
            .buckets
            .into_iter()
            .map(|b| {
                let (rank, label) = window_label(b.window.as_deref(), &b.name);
                let window = UsageWindow {
                    group: Some(group_name.clone()),
                    label,
                    // Negative or NaN fractions are invalid: "unknown", not "exhausted".
                    remaining_fraction: b
                        .remaining_fraction
                        .filter(|f| f.is_finite() && *f >= 0.0)
                        .map(|f| f.min(1.0)),
                    resets_at: b.reset_time.as_ref().and_then(parse_reset),
                    detail: None,
                    amount: None,
                    collapsed,
                };
                (rank, window)
            })
            .collect();
        // Display the 5-hour window before the weekly window.
        group_windows.sort_by_key(|(rank, _)| *rank);
        windows.extend(group_windows.into_iter().map(|(_, w)| w));
    }

    if windows.is_empty() {
        bail!(tr!(
            "agy hat keine Kontingent-Fenster gemeldet",
            "agy reported no quota windows"
        ));
    }
    Ok(ProviderUsage {
        extra: None,
        plan: None,
        source: Some("agy /usage".to_string()),
        windows,
    })
}

/// Display name of an agy group and whether it starts collapsed in the panel.
///
/// The "Claude and GPT models" group is Antigravity's own quota for third-party
/// models inside Antigravity -- not an Anthropic Claude subscription.
/// Therefore use a clear name and collapse it by default.
fn group_display(name: &str) -> (String, bool) {
    let lower = name.to_lowercase();
    if lower.contains("claude") || lower.contains("gpt") {
        (
            trs!(
                "Claude & GPT (über Antigravity)",
                "Claude & GPT (via Antigravity)"
            )
            .to_string(),
            true,
        )
    } else {
        let name = super::common::safe_label(name)
            .unwrap_or_else(|| trs!("Weitere Modelle", "Other models").to_string());
        (name, false)
    }
}

/// Sort key and localized name for a window.
fn window_label(window: Option<&str>, name: &str) -> (u8, String) {
    match window {
        Some("5h") => (0, trs!("5 Stunden", "5 hours").to_string()),
        Some("weekly") => (1, trs!("Woche", "Week").to_string()),
        _ => {
            let short = name
                .trim_end_matches(" Remaining")
                .trim_end_matches(" Limit");
            let label = super::common::safe_label(short)
                .unwrap_or_else(|| trs!("Kontingent", "Quota").to_string());
            (2, label)
        }
    }
}

fn parse_reset(value: &serde_json::Value) -> Option<DateTime<Utc>> {
    match value {
        serde_json::Value::String(s) if !s.is_empty() => super::common::parse_time(s),
        serde_json::Value::Number(n) => super::common::from_secs(n.as_i64()?),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Structure matches agy 1.6.1 output; values and timestamps are fabricated.
    const SAMPLE: &str = r#"{"conversation_id":"","status":"SUCCESS","response":"...","duration_seconds":0,"num_turns":0,
      "usage":{"input_tokens":0,"output_tokens":0,"thinking_tokens":0,"cache_read_tokens":0,"total_tokens":0},
      "command":{"name":"usage","data":{"groups":[
        {"name":"Gemini Models","buckets":[
          {"id":"gemini-weekly","name":"Weekly Limit Remaining","window":"weekly","remaining_fraction":0.9,"reset_time":"2026-01-10T12:00:00Z"},
          {"id":"gemini-5h","name":"Five Hour Limit Remaining","window":"5h","remaining_fraction":0.83,"reset_time":"2026-01-05T08:00:00Z"}]},
        {"name":"Claude and GPT models","buckets":[
          {"id":"3p-weekly","name":"Weekly Limit Remaining","window":"weekly","remaining_fraction":1},
          {"id":"3p-5h","name":"Five Hour Limit Remaining","window":"5h"}]}]}}}"#;

    #[test]
    fn parses_sample() {
        let Verdict::Usage(usage) = evaluate(SAMPLE, true) else {
            panic!("quota data expected");
        };
        assert_eq!(usage.windows.len(), 4);

        let first = &usage.windows[0];
        assert_eq!(first.group.as_deref(), Some("Gemini Models"));
        assert_eq!(first.label, "5 Stunden");
        assert!((first.remaining_fraction.unwrap() - 0.83).abs() < 0.01);
        assert!(first.resets_at.is_some());

        // Without remaining_fraction: unknown, not 0.
        let unknown = &usage.windows[2];
        assert_eq!(unknown.label, "5 Stunden");
        assert_eq!(unknown.remaining_fraction, None);
        // Third-party model group: renamed and collapsed; Gemini stays expanded.
        assert_eq!(
            unknown.group.as_deref(),
            Some("Claude & GPT (über Antigravity)")
        );
        assert!(unknown.collapsed);
        assert!(!first.collapsed);

        let lowest = usage.lowest().unwrap();
        assert_eq!(lowest.label, "5 Stunden");
        assert_eq!(lowest.group.as_deref(), Some("Gemini Models"));
    }

    /// Short name of the verdict, for comparing in the tests below.
    fn verdict(stdout: &str, succeeded: bool) -> &'static str {
        match evaluate(stdout, succeeded) {
            Verdict::Usage(_) => "usage",
            Verdict::Failed(_) => "failed",
            Verdict::Unclear(_) => "unclear",
            Verdict::Spent(_) => "spent",
        }
    }

    /// Measured with agy 1.6.1 without a network connection (exit code 1).
    const OFFLINE: &str = r#"{"conversation_id":"","status":"ERROR","response":"",
      "error":"/usage failed: retrieving quota summary: geheim","duration_seconds":0,"num_turns":0,
      "usage":{"input_tokens":0,"output_tokens":0,"thinking_tokens":0,"cache_read_tokens":0,"total_tokens":0},
      "finished_reason":"error"}"#;

    #[test]
    fn network_errors_do_not_stop_polling() {
        assert_eq!(verdict(OFFLINE, false), "failed");
        // Same with exit code 0.
        assert_eq!(verdict(OFFLINE, true), "failed");
        // Real command, but no groups: nothing consumed either.
        let empty = r#"{"num_turns":0,"usage":{"total_tokens":0},"command":{"name":"usage","data":{"groups":[]}}}"#;
        assert_eq!(verdict(empty, true), "failed");
    }

    #[test]
    fn used_quota_is_detected_with_any_exit_code() {
        for spent in [
            r#"{"num_turns":1,"usage":{"total_tokens":1200},"response":"Hier ist..."}"#,
            // A prompt that failed: one turn, no tokens (measured, exit code 3).
            r#"{"status":"ERROR","num_turns":1,"usage":{"total_tokens":0}}"#,
            // Only one counter reported, unknown name, or a decimal number.
            r#"{"num_turns":0,"usage":{"input_tokens":50}}"#,
            r#"{"status":"ERROR","num_turns":0,"usage":{"total_tokens":0,"reasoning_tokens":7}}"#,
            r#"{"num_turns":0,"usage":{"total_tokens":1.0}}"#,
            // Unexpected format in the rest of the response.
            r#"{"num_turns":1,"usage":{"total_tokens":500},"command":{"name":"chat"}}"#,
        ] {
            assert_eq!(verdict(spent, true), "spent", "{spent}");
            assert_eq!(verdict(spent, false), "spent", "{spent}");
        }
        // Neither counters nor command: a prose response.
        assert_eq!(
            verdict(r#"{"response":"Die Nutzung ist ..."}"#, true),
            "spent"
        );
    }

    #[test]
    fn missing_counters_are_not_zero() {
        for odd in [
            r#"{"status":"ERROR","usage":{"total_tokens":0}}"#,
            r#"{"status":"ERROR","num_turns":0}"#,
            r#"{"status":"ERROR","num_turns":0,"usage":{}}"#,
            r#"{"status":"ERROR","num_turns":0,"usage":{"total_tokens":null}}"#,
            r#"{"num_turns":0,"usage":{"total_tokens":0}}"#,
            "Fehler",
        ] {
            assert_eq!(verdict(odd, false), "unclear", "{odd}");
        }
        assert_eq!(verdict("kein JSON", true), "unclear");
        // Success without command and counters, but no text answer either.
        assert_eq!(verdict("{}", true), "unclear");
        assert_eq!(
            verdict(r#"{"status":"ERROR","response":""}"#, true),
            "unclear"
        );
    }

    #[test]
    fn error_messages_do_not_echo_output() {
        for (stdout, succeeded) in [
            (r#"{"geheim": "geheim" "#, true),
            (OFFLINE, false),
            (
                r#"{"command":{"name":"geheim","data":{"groups":[]}}}"#,
                true,
            ),
        ] {
            let (Verdict::Failed(err) | Verdict::Unclear(err) | Verdict::Spent(err)) =
                evaluate(stdout, succeeded)
            else {
                panic!("error expected");
            };
            assert!(!format!("{err:#}").contains("geheim"));
        }
    }

    #[test]
    fn versions() {
        assert_eq!(parse_version("1.6.1\n"), Some((1, 6, 1)));
        assert_eq!(parse_version("agy v1.1.11"), Some((1, 1, 11)));
        assert_eq!(parse_version("agy 2.0"), Some((2, 0, 0)));
        assert_eq!(parse_version("kaputt"), None);
        assert_eq!(parse_version("1.1.11-rc.1"), Some((1, 1, 11)));
        // Pre-release of exactly the minimum is too old, build metadata is fine.
        assert_eq!(version_at_least("1.1.11-rc.1", (1, 1, 11)), Some(false));
        assert_eq!(version_at_least("1.1.11", (1, 1, 11)), Some(true));
        assert_eq!(version_at_least("1.1.11+build-5", (1, 1, 11)), Some(true));
        assert_eq!(version_at_least("1.6.1-beta", (1, 1, 11)), Some(true));
        assert_eq!(version_at_least("1.0.9", (1, 1, 11)), Some(false));
        assert_eq!(parse_version("agy (2026) 1.6.1"), Some((1, 6, 1)));
        assert!(parse_version("1.1.10").unwrap() < MIN_VERSION);
    }

    #[test]
    fn epoch_reset() {
        let v = serde_json::json!(1_798_000_000);
        assert!(parse_reset(&v).is_some());
        assert!(parse_reset(&serde_json::json!("")).is_none());
    }
}
