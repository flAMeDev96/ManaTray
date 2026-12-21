//! Antigravity (Google AI Pro) via the `agy` CLI.
//!
//! `agy -p /usage --output-format json` is answered locally by agy without calling a model:
//! no quota consumption, no conversation, approx. 2-3 seconds.
//!
//! WARNING: Before agy 1.1.11, `-p /usage` is a normal prompt and would
//! consume quota. Therefore, several safeguards are in place:
//! - Check the version before ever invoking `/usage` (re-check whenever
//!   the agy binary changes, e.g. after an update).
//! - Inspect the usage counters in the response first, regardless of the rest.
//! - Any unclear response (timeout, invalid JSON, unexpected format)
//!   stops further calls until the app is restarted.
//!
//! Error messages never include raw agy output, only our own text.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime};

use anyhow::{Context, Result, bail};
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde::Deserialize;
use tokio::process::Command;

use super::Provider;
use crate::model::{ProviderUsage, UsageWindow};

/// Starting from this version, `/usage` in print mode is a local command.
const MIN_VERSION: (u32, u32, u32) = (1, 1, 11);
const COMMAND_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Default)]
pub struct Antigravity {
    /// Verified agy binary (absolute path + file modification time). If the
    /// file changes, the version is re-checked. We never hold the Mutex across an `.await`.
    checked: Mutex<Option<CheckedAgy>>,
    /// "Tripped breaker": After an unclear response, we stop calling agy until
    /// the app is restarted. `AtomicBool` is a bool that multiple threads can
    /// safely read and set without a Mutex.
    tripped: AtomicBool,
}

#[derive(Clone)]
struct CheckedAgy {
    path: PathBuf,
    modified: Option<SystemTime>,
}

/// Custom error type for "agy treated /usage as a prompt".
#[derive(Debug)]
struct QuotaSpent(String);

impl std::fmt::Display for QuotaSpent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl std::error::Error for QuotaSpent {}

/// What can go wrong when starting agy. An `enum` with data in its
/// variants: `match` must handle every case, so none can be forgotten.
#[derive(Debug)]
enum RunError {
    /// Program could not be started (e.g. not found).
    Spawn(std::io::ErrorKind),
    /// No response within `COMMAND_TIMEOUT`.
    Timeout,
    /// Program ran, but exited with an error code. `printed`: it still wrote
    /// something to stdout (unexpected for a failed `/usage`).
    Exit { code: Option<i32>, printed: bool },
}

impl std::fmt::Display for RunError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RunError::Spawn(kind) => f.write_str(&tr!(
                "agy ließ sich nicht starten ({kind})",
                "Failed to start agy ({kind})"
            )),
            RunError::Timeout => f.write_str(trs!(
                "agy hat nicht rechtzeitig geantwortet",
                "agy did not respond in time"
            )),
            RunError::Exit {
                code: Some(code), ..
            } => f.write_str(&tr!(
                "agy endete mit Exit-Code {code}",
                "agy exited with code {code}"
            )),
            RunError::Exit { code: None, .. } => {
                f.write_str(trs!("agy wurde abgebrochen", "agy was terminated"))
            }
        }
    }
}

impl std::error::Error for RunError {}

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
        if self.tripped.load(Ordering::Relaxed) {
            bail!(tr!(
                "Abfragen gestoppt: agy hat zuletzt unklar geantwortet. \
                 agy prüfen, dann ManaTray neu starten",
                "Polling stopped: agy gave an unclear response last time. \
                 Check agy, then restart ManaTray"
            ));
        }
        let agy = self.checked_agy().await?;

        let args = [
            "--print-timeout",
            "20s",
            "-p",
            "/usage",
            "--output-format",
            "json",
        ];
        // If this future is dropped mid-run (e.g. the refresh loop's overall
        // timeout), the guard trips the breaker: we cannot know what agy did.
        let guard = TripOnDrop(&self.tripped);
        let result = run(&agy, &args).await;
        std::mem::forget(guard); // finished normally: the cases below decide
        let stdout = match result {
            Ok(stdout) => stdout,
            // A timeout on /usage (normally ~3 s) suggests a model call:
            // stop as a precaution.
            Err(RunError::Timeout) => {
                self.tripped.store(true, Ordering::Relaxed);
                bail!(tr!(
                    "agy hat nicht rechtzeitig geantwortet – Abfragen vorsorglich gestoppt",
                    "agy did not respond in time – polling stopped as a precaution"
                ));
            }
            // Failed, but printed something: we cannot tell what agy did
            // (maybe a model reply), so stop as a precaution too. A failure
            // without output (e.g. offline) is just a normal, transient error.
            Err(err @ RunError::Exit { printed: true, .. }) => {
                self.tripped.store(true, Ordering::Relaxed);
                return Err(anyhow::Error::from(err).context(tr!(
                    "unklare Antwort von agy – Abfragen vorsorglich gestoppt",
                    "unclear response from agy – polling stopped as a precaution"
                )));
            }
            Err(err) => return Err(err.into()),
        };

        // agy ran successfully: anything that is not clearly a quota
        // response trips the breaker.
        parse_usage(&stdout).inspect_err(|_| self.tripped.store(true, Ordering::Relaxed))
    }
}

/// Sets the breaker when dropped; `mem::forget` disarms it.
struct TripOnDrop<'a>(&'a AtomicBool);

impl Drop for TripOnDrop<'_> {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

impl Antigravity {
    /// Path to a verified agy binary. Served from cache if the file is unchanged,
    /// otherwise re-discovered and version-checked.
    async fn checked_agy(&self) -> Result<PathBuf> {
        // Grab a copy from the Mutex and immediately release the lock.
        let cached = self.checked.lock().unwrap().clone();
        if let Some(c) = cached
            && c.modified.is_some()
            && modified_time(&c.path) == c.modified
        {
            return Ok(c.path);
        }
        let checked = find_checked_binary().await?;
        let path = checked.path.clone();
        *self.checked.lock().unwrap() = Some(checked);
        Ok(path)
    }
}

fn modified_time(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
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

/// Candidate agy executables: first the default install directory, then all
/// folders in PATH. Only absolute paths to local .exe files, so a different
/// "agy" cannot be launched later.
fn candidates() -> Vec<PathBuf> {
    let mut list: Vec<PathBuf> = dirs::data_local_dir()
        .map(|local| local.join("agy").join("bin").join("agy.exe"))
        .into_iter()
        .collect();
    if let Some(paths) = std::env::var_os("PATH") {
        list.extend(std::env::split_paths(&paths).map(|dir| dir.join("agy.exe")));
    }
    list.into_iter()
        .filter(|p| crate::login::is_local_exe(p))
        .collect()
}

/// First agy binary found with a sufficient version.
/// An outdated first installation does not hide a newer one later in the list.
async fn find_checked_binary() -> Result<CheckedAgy> {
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
                let modified = modified_time(&path);
                return Ok(CheckedAgy { path, modified });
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

/// Runs agy without a console window and returns stdout.
/// stderr is intentionally discarded: it could contain arbitrary (even secret) content.
async fn run(program: &Path, args: &[&str]) -> std::result::Result<String, RunError> {
    let mut cmd = Command::new(program);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        // If the future is cancelled (timeout), tokio terminates the process.
        .kill_on_drop(true);
    #[cfg(windows)]
    {
        // CREATE_NO_WINDOW: otherwise a console window flashes on every query.
        cmd.creation_flags(0x0800_0000);
    }

    let output = tokio::time::timeout(COMMAND_TIMEOUT, cmd.output())
        .await
        .map_err(|_| RunError::Timeout)?
        .map_err(|err| RunError::Spawn(err.kind()))?;

    if !output.status.success() {
        return Err(RunError::Exit {
            code: output.status.code(),
            printed: !output.stdout.trim_ascii().is_empty(),
        });
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Whether the version text names a pre-release ("1.1.11-rc.1", "1.2.0-beta").
fn is_prerelease(text: &str) -> bool {
    text.split_whitespace()
        .map(|t| t.trim_start_matches('v'))
        .find(|t| t.contains('.') && t.starts_with(|c: char| c.is_ascii_digit()))
        // "-" before any "+": "+build-5" is build metadata, not a pre-release.
        .is_some_and(|t| t.split('+').next().unwrap_or(t).contains('-'))
}

/// Is the version printed by `agy --version` at least `min`? A pre-release of
/// exactly `min` ("1.1.11-rc.1") may predate the release, so it does not count.
fn version_at_least(text: &str, min: (u32, u32, u32)) -> Option<bool> {
    let version = parse_version(text)?;
    Some(version > min || (version == min && !is_prerelease(text)))
}

/// "1.6.1", "agy v1.6.1" or "1.1.11-rc.1" -> (1, 6, 1) or (1, 1, 11)
fn parse_version(text: &str) -> Option<(u32, u32, u32)> {
    // First word that starts with a digit and contains a dot.
    let token = text
        .split_whitespace()
        .map(|t| t.trim_start_matches('v'))
        .find(|t| t.contains('.') && t.starts_with(|c: char| c.is_ascii_digit()))?;
    // Read only the leading digits of each part ("11-rc" -> 11).
    let number = |part: &str| -> Option<u32> {
        let digits: String = part.chars().take_while(|c| c.is_ascii_digit()).collect();
        digits.parse().ok()
    };
    let mut parts = token.split('.');
    Some((
        number(parts.next()?)?,
        number(parts.next()?)?,
        parts.next().and_then(number).unwrap_or(0),
    ))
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

/// Largest token counter in the `usage` object (all numeric fields, regardless of name).
/// Any value > 0 means a model was called.
fn spent_tokens(value: &serde_json::Value) -> u64 {
    value
        .get("usage")
        .and_then(serde_json::Value::as_object)
        .map(|usage| {
            usage
                .values()
                .filter_map(serde_json::Value::as_u64)
                .max()
                .unwrap_or(0)
        })
        .unwrap_or(0)
}

fn parse_usage(stdout: &str) -> Result<ProviderUsage> {
    // Ignore anything before the first `{` just in case (e.g. warning messages).
    let json = &stdout[stdout
        .find('{')
        .with_context(|| tr!("keine JSON-Ausgabe von agy", "No JSON output from agy"))?..];
    // Parse as untyped JSON first so usage counters are still checked even if
    // the rest of the response has an unexpected format.
    // Discard the inner serde message (it might quote agy output).
    let value: serde_json::Value = serde_json::from_str(json).map_err(|_| {
        anyhow::anyhow!(tr!(
            "agy-Ausgabe ist kein gültiges JSON",
            "agy output is not valid JSON"
        ))
    })?;

    let turns = value
        .get("num_turns")
        .and_then(serde_json::Value::as_u64)
        .unwrap_or(0);
    let tokens = spent_tokens(&value);
    if turns > 0 || tokens > 0 {
        return Err(QuotaSpent(tr!(
            "agy hat /usage als Prompt behandelt ({turns} Turns, {tokens} Tokens) – Abfragen gestoppt",
            "agy treated /usage as a prompt ({turns} turns, {tokens} tokens) – polling stopped"
        ))
        .into());
    }

    let out: AgyOutput = serde_json::from_value(value).map_err(|_| {
        anyhow::anyhow!(tr!(
            "agy-Antwort hat ein unerwartetes Format",
            "agy response has an unexpected format"
        ))
    })?;
    // Without `command`, agy probably answered in free text instead of running the command.
    let Some(command) = out.command else {
        return Err(QuotaSpent(tr!(
            "agy hat keine Kontingentdaten, sondern eine Textantwort geliefert – Abfragen gestoppt",
            "agy returned a text response instead of quota data – polling stopped"
        ))
        .into());
    };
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
        let usage = parse_usage(SAMPLE).unwrap();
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

    #[test]
    fn rejects_prompt_answer() {
        let spent = r#"{"num_turns":1,"usage":{"total_tokens":1200},"response":"Hier ist..."}"#;
        let err = parse_usage(spent).unwrap_err();
        assert!(err.is::<QuotaSpent>());

        // Only input_tokens reported, total missing: still detect it.
        let spent = r#"{"num_turns":0,"usage":{"input_tokens":50}}"#;
        assert!(parse_usage(spent).unwrap_err().is::<QuotaSpent>());

        // Neither counters nor command: prose response, also trip the breaker.
        let prose = r#"{"response":"Die Nutzung ist ..."}"#;
        assert!(parse_usage(prose).unwrap_err().is::<QuotaSpent>());
    }

    #[test]
    fn counters_checked_even_if_format_is_unexpected() {
        // `command.data` is missing, but tokens were spent.
        // Previously parsing failed earlier and the consumption went unnoticed.
        let odd = r#"{"num_turns":1,"usage":{"total_tokens":500},"command":{"name":"chat"}}"#;
        assert!(parse_usage(odd).unwrap_err().is::<QuotaSpent>());

        // Unknown counter name counts too.
        let odd =
            r#"{"usage":{"reasoning_tokens":7},"command":{"name":"usage","data":{"groups":[]}}}"#;
        assert!(parse_usage(odd).unwrap_err().is::<QuotaSpent>());
    }

    #[test]
    fn error_messages_do_not_echo_output() {
        let err = parse_usage(r#"{"secret": "abc" "#).unwrap_err();
        assert!(!format!("{err:#}").contains("abc"));
        let err =
            parse_usage(r#"{"command":{"name":"geheim-123","data":{"groups":[]}}}"#).unwrap_err();
        assert!(!format!("{err:#}").contains("geheim-123"));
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
