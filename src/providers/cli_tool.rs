//! Running the official command-line tools of providers (agy, grok, muse).
//!
//! Their usage commands print the quota as JSON, using the tool's own login.
//! ManaTray therefore never sees any credentials for these providers.
//!
//! Tool output never ends up in error messages, only our own text.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Mutex;
use std::time::Duration;

use anyhow::{Result, bail};
use tokio::process::Command;

use super::NotConfigured;
use super::breaker::{Breaker, Cost, Installed, cost, find_json, has_text_answer};

/// What went wrong when running a tool. `name` is only for the message.
#[derive(Debug)]
pub struct RunError {
    pub name: &'static str,
    pub kind: RunErrorKind,
}

/// An `enum` with data in its variants: `match` must handle every case.
#[derive(PartialEq)]
pub enum RunErrorKind {
    /// Program could not be started (e.g. not found).
    Spawn(std::io::ErrorKind),
    /// No response in time.
    Timeout,
    /// Program ran, but exited with an error code. `stdout` may hold details
    /// for the provider to interpret; it is never displayed.
    Exit { code: Option<i32>, stdout: String },
}

/// Written by hand instead of `#[derive(Debug)]`: `{:?}` must not reveal the
/// tool's output either.
impl std::fmt::Debug for RunErrorKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RunErrorKind::Spawn(kind) => write!(f, "Spawn({kind:?})"),
            RunErrorKind::Timeout => f.write_str("Timeout"),
            RunErrorKind::Exit { code, .. } => write!(f, "Exit({code:?})"),
        }
    }
}

impl RunError {
    /// Did the program fail but still print something?
    pub fn printed(&self) -> bool {
        matches!(&self.kind, RunErrorKind::Exit { stdout, .. } if !stdout.trim_ascii().is_empty())
    }
}

impl std::fmt::Display for RunError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let name = self.name;
        f.write_str(&match &self.kind {
            RunErrorKind::Spawn(kind) => tr!(
                "{name} ließ sich nicht starten ({kind})",
                "Failed to start {name} ({kind})"
            ),
            RunErrorKind::Timeout => tr!(
                "{name} hat nicht rechtzeitig geantwortet",
                "{name} did not respond in time"
            ),
            RunErrorKind::Exit {
                code: Some(code), ..
            } => tr!(
                "{name} endete mit Exit-Code {code}",
                "{name} exited with code {code}"
            ),
            RunErrorKind::Exit { code: None, .. } => {
                tr!("{name} wurde abgebrochen", "{name} was terminated")
            }
        })
    }
}

impl std::error::Error for RunError {}

/// Runs a program without a console window and returns stdout.
/// stderr is intentionally discarded: it could contain arbitrary (even secret) content.
pub async fn run(
    name: &'static str,
    program: &Path,
    args: &[&str],
    timeout: Duration,
) -> std::result::Result<String, RunError> {
    let mut cmd = Command::new(program);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        // agy checks for updates in the background every 15 minutes, and that opens
        // a console window for a moment. Off for ManaTray's own calls only
        // (documented variable, ignored by other tools); agy still updates itself
        // whenever the user runs it.
        .env("AGY_CLI_DISABLE_AUTO_UPDATE", "true")
        // If the future is cancelled (timeout), tokio terminates the process.
        .kill_on_drop(true);
    #[cfg(windows)]
    {
        // CREATE_NO_WINDOW: otherwise a console window flashes on every query.
        cmd.creation_flags(0x0800_0000);
    }

    let error = |kind| RunError { name, kind };
    let output = tokio::time::timeout(timeout, cmd.output())
        .await
        .map_err(|_| error(RunErrorKind::Timeout))?
        .map_err(|err| error(RunErrorKind::Spawn(err.kind())))?;

    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    if !output.status.success() {
        return Err(error(RunErrorKind::Exit {
            code: output.status.code(),
            stdout,
        }));
    }
    Ok(stdout)
}

/// A tool whose usage command exists only from a certain version on.
///
/// Two safeguards, because an unexpected tool could take "usage" as a prompt for
/// the model, which would consume quota:
/// - The version is checked before the first call.
/// - Unclear answers pause polling, a free text answer stops it (see breaker.rs).
pub struct UsageCli {
    /// Program name without ".exe", e.g. "grok".
    name: &'static str,
    min_version: (u32, u32, u32),
    /// Finds the usual install locations, checked before PATH.
    locations: fn() -> Vec<PathBuf>,
    /// Program file whose version is new enough.
    checked: Mutex<Option<Installed>>,
    pub breaker: Breaker,
}

/// The parsed output of a usage command.
pub trait UsageOutput: serde::de::DeserializeOwned {
    /// Is this clearly an answer of the usage command (quota data or a known
    /// reason why there is none) and not just any JSON?
    fn recognized(&self) -> bool;
}

const TIMEOUT: Duration = Duration::from_secs(20);

impl UsageCli {
    pub fn new(
        name: &'static str,
        min_version: (u32, u32, u32),
        locations: fn() -> Vec<PathBuf>,
    ) -> Self {
        UsageCli {
            name,
            min_version,
            locations,
            checked: Mutex::new(None),
            breaker: Breaker::default(),
        }
    }

    /// Path of the installed program, if any (only local executables).
    pub fn find(&self) -> Option<PathBuf> {
        crate::login::find_program(self.name, &(self.locations)())
    }

    pub fn login_command(&self) -> Result<crate::login::LoginCommand> {
        Ok(crate::login::LoginCommand {
            program: self
                .find()
                .ok_or_else(|| crate::login::not_installed(self.name))?,
            args: vec!["login"],
            env: Vec::new(),
        })
    }

    /// Runs `<tool> usage --json` and reads the answer as `T`. A failed run that
    /// still printed JSON also counts: the tools report "no subscription" that way.
    pub async fn usage<T: UsageOutput>(&self) -> Result<T> {
        let name = self.name;
        let program = self.checked_program().await?;
        let call = self.breaker.start(name, &program)?;
        let result = run(name, &program.path, &["usage", "--json"], TIMEOUT).await;
        let (stdout, succeeded) = match result {
            Ok(stdout) => (stdout, true),
            Err(RunError {
                kind: RunErrorKind::Exit { stdout, .. },
                ..
            }) => (stdout, false),
            Err(err) => {
                match err.kind {
                    RunErrorKind::Timeout => call.unclear(),
                    _ => call.failed(),
                }
                return Err(err.into());
            }
        };

        let json = find_json(&stdout);
        // Used tokens, or free text although JSON was requested: that is the
        // answer of a model, not of the usage command.
        let spent = match &json {
            Some(value) => cost(value) == Cost::Spent || (succeeded && has_text_answer(value)),
            None => succeeded && !stdout.trim().is_empty(),
        };
        if spent {
            call.spent();
            bail!(tr!(
                "{name} hat die Abfrage als Prompt behandelt – Abfragen gestoppt",
                "{name} treated the query as a prompt – polling stopped"
            ));
        }
        // The inner serde message is dropped: it could quote the output.
        let output = json
            .and_then(|value| serde_json::from_value::<T>(value).ok())
            .filter(T::recognized);
        if let Some(output) = output {
            call.answered();
            return Ok(output);
        }
        if succeeded {
            call.unclear();
        } else {
            // E.g. offline or not signed in.
            call.failed();
        }
        bail!(tr!(
            "{name} liefert keine Kontingentdaten – angemeldet und aktuell?",
            "{name} returned no quota data – signed in and up to date?"
        ))
    }

    async fn checked_program(&self) -> Result<Installed> {
        let name = self.name;
        let path = self.find().ok_or(NotConfigured(trs!(
            "Kommandozeilenprogramm nicht installiert",
            "Command-line tool not installed"
        )))?;
        let program = Installed::at(&path);
        // The lock is released at the end of the condition (never held across `.await`).
        if program.modified.is_some() && self.checked.lock().unwrap().as_ref() == Some(&program) {
            return Ok(program);
        }
        let version = run(name, &program.path, &["--version"], TIMEOUT).await?;
        if version_at_least(&version, self.min_version) != Some(true) {
            let (a, b, c) = self.min_version;
            bail!(tr!(
                "{name} ist zu alt – bitte aktualisieren (mindestens {a}.{b}.{c})",
                "{name} is too old – please update (at least {a}.{b}.{c})"
            ));
        }
        *self.checked.lock().unwrap() = Some(program.clone());
        Ok(program)
    }
}

/// Is the version printed by `<tool> --version` at least `min`? `None` = no
/// version found.
///
/// Deliberately strict: *every* version number in the output must be new enough.
/// Otherwise a line like "Update available: 2.0.0" above the tool's own (old)
/// version would open the gate. A pre-release of exactly `min` ("1.1.11-rc.1")
/// may predate the release, so it does not count.
pub fn version_at_least(text: &str, min: (u32, u32, u32)) -> Option<bool> {
    let bytes = text.as_bytes();
    let mut found = false;
    let mut pos = 0;
    while pos < bytes.len() {
        if !bytes[pos].is_ascii_digit() {
            pos += 1;
            continue;
        }
        // A run of digits and dots, e.g. "1.1.11".
        let start = pos;
        while pos < bytes.len() && (bytes[pos].is_ascii_digit() || bytes[pos] == b'.') {
            pos += 1;
        }
        let run = text[start..pos].trim_end_matches('.');
        let mut parts = run.split('.').map(|part| part.parse::<u32>().ok());
        let (Some(major), Some(minor)) = (parts.next(), parts.next()) else {
            continue; // a plain number such as "2026"
        };
        let version = (major?, minor?, parts.next().unwrap_or(Some(0))?);
        let prerelease = bytes.get(pos) == Some(&b'-');
        if version < min || (version == min && prerelease) {
            return Some(false);
        }
        found = true;
    }
    found.then_some(true)
}

/// "1.6.1", "agy v1.6.1" or "1.1.11-rc.1" -> (1, 6, 1) or (1, 1, 11)
pub fn parse_version(text: &str) -> Option<(u32, u32, u32)> {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_version_in_the_output_must_be_new_enough() {
        let ok = |text| version_at_least(text, (1, 0, 14));
        assert_eq!(ok("grok 1.0.14 (abc123)"), Some(true));
        assert_eq!(ok("grok-1.2.0"), Some(true));
        assert_eq!(ok("1.0.15-beta"), Some(true));
        // Old tool, but a newer number somewhere in the output.
        assert_eq!(ok("Update available: 1.0.14\ngrok 1.0.10"), Some(false));
        assert_eq!(ok("grok-1.0.10 (node v22.0.0)"), Some(false));
        assert_eq!(ok("Timeout 1.5s\ngrok 1.0.2"), Some(false));
        // Pre-releases that only look newer.
        assert_eq!(ok("1.0-rc.15"), Some(false));
        assert_eq!(ok("1.0.14-rc.1"), Some(false));
        assert_eq!(ok("dev build 2026"), None);
    }

    #[test]
    fn debug_output_hides_stdout() {
        let err = RunError {
            name: "grok",
            kind: RunErrorKind::Exit {
                code: Some(1),
                stdout: "geheim".to_string(),
            },
        };
        assert!(err.printed());
        assert!(!format!("{err:?} {err}").contains("geheim"));
    }

    #[cfg(unix)]
    #[test]
    fn agy_updater_is_off_for_our_calls() {
        let args = ["-c", r#"echo "$AGY_CLI_DISABLE_AUTO_UPDATE""#];
        let output =
            tauri::async_runtime::block_on(run("sh", Path::new("/bin/sh"), &args, TIMEOUT))
                .unwrap();
        assert_eq!(output.trim(), "true");
    }

    #[cfg(windows)]
    #[test]
    fn agy_updater_is_off_for_our_calls() {
        let cmd = crate::login::find_program("cmd", &[]).expect("cmd.exe");
        let args = ["/c", "echo %AGY_CLI_DISABLE_AUTO_UPDATE%"];
        let output = tauri::async_runtime::block_on(run("cmd", &cmd, &args, TIMEOUT)).unwrap();
        assert_eq!(output.trim(), "true");
    }
}
