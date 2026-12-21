//! Running the official command-line tools of providers (agy, grok, muse).
//!
//! Their usage commands print the quota as JSON, using the tool's own login.
//! ManaTray therefore never sees any credentials for these providers.
//!
//! Tool output never ends up in error messages, only our own text.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

use anyhow::{Result, bail};
use tokio::process::Command;

use super::NotConfigured;

/// What went wrong when running a tool. `name` is only for the message.
#[derive(Debug)]
pub struct RunError {
    pub name: &'static str,
    pub kind: RunErrorKind,
}

/// An `enum` with data in its variants: `match` must handle every case.
#[derive(Debug, PartialEq)]
pub enum RunErrorKind {
    /// Program could not be started (e.g. not found).
    Spawn(std::io::ErrorKind),
    /// No response in time.
    Timeout,
    /// Program ran, but exited with an error code. `stdout` may hold details
    /// for the provider to interpret; it is never displayed.
    Exit { code: Option<i32>, stdout: String },
}

impl RunError {
    /// Did the program fail but still print something?
    pub fn printed(&self) -> bool {
        matches!(&self.kind, RunErrorKind::Exit { stdout, .. } if !stdout.trim().is_empty())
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
/// The version check matters: an older version could take "usage" as a prompt
/// for the model, which would consume quota.
pub struct UsageCli {
    /// Program name without ".exe", e.g. "grok".
    name: &'static str,
    min_version: (u32, u32, u32),
    /// Install folders below the user directory, checked before PATH.
    home_dirs: &'static [&'static str],
    /// Verified program and its modification time: after an update of the tool
    /// the version is checked again.
    checked: Mutex<Option<(PathBuf, SystemTime)>>,
}

const TIMEOUT: Duration = Duration::from_secs(20);

impl UsageCli {
    pub fn new(
        name: &'static str,
        min_version: (u32, u32, u32),
        home_dirs: &'static [&'static str],
    ) -> Self {
        UsageCli {
            name,
            min_version,
            home_dirs,
            checked: Mutex::new(None),
        }
    }

    /// Path of the installed program, if any (only real local .exe files).
    pub fn find(&self) -> Option<PathBuf> {
        let exe = format!("{}.exe", self.name);
        let preferred: Vec<PathBuf> = dirs::home_dir()
            .map(|home| {
                self.home_dirs
                    .iter()
                    .map(|dir| home.join(dir).join(&exe))
                    .collect()
            })
            .unwrap_or_default();
        crate::login::find_program(&exe, &preferred)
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

    /// Runs `<tool> usage --json`. A failed run that still printed something
    /// also counts: the tools can report "no subscription" that way.
    pub async fn usage_json(&self) -> Result<serde_json::Value> {
        let program = self.checked_program().await?;
        let result = run(self.name, &program, &["usage", "--json"], TIMEOUT).await;
        let stdout = match result {
            Ok(stdout) => stdout,
            Err(err) if err.printed() => match err.kind {
                RunErrorKind::Exit { stdout, .. } => stdout,
                _ => return Err(self.unexpected()),
            },
            Err(err) => return Err(err.into()),
        };
        // The inner serde message is dropped: it could quote the output.
        serde_json::from_str(stdout.trim()).map_err(|_| self.unexpected())
    }

    /// The output does not look like quota data.
    pub fn unexpected(&self) -> anyhow::Error {
        let name = self.name;
        anyhow::anyhow!(tr!(
            "{name} liefert keine Kontingentdaten – angemeldet und aktuell?",
            "{name} returned no quota data – signed in and up to date?"
        ))
    }

    async fn checked_program(&self) -> Result<PathBuf> {
        let name = self.name;
        let program = self.find().ok_or(NotConfigured(trs!(
            "Kommandozeilenprogramm nicht installiert",
            "Command-line tool not installed"
        )))?;
        let modified = std::fs::metadata(&program).and_then(|m| m.modified()).ok();
        let current = modified.map(|at| (program.clone(), at));
        // The lock is released at the end of the condition (never held across `.await`).
        if current.is_some() && *self.checked.lock().unwrap() == current {
            return Ok(program);
        }
        let version = run(name, &program, &["--version"], TIMEOUT).await?;
        if version_at_least(&version, self.min_version) != Some(true) {
            let (a, b, c) = self.min_version;
            bail!(tr!(
                "{name} ist zu alt – bitte aktualisieren (mindestens {a}.{b}.{c})",
                "{name} is too old – please update (at least {a}.{b}.{c})"
            ));
        }
        *self.checked.lock().unwrap() = current;
        Ok(program)
    }
}

/// Whether the version text names a pre-release ("1.1.11-rc.1", "1.2.0-beta").
fn is_prerelease(text: &str) -> bool {
    text.split_whitespace()
        .map(|t| t.trim_start_matches('v'))
        .find(|t| t.contains('.') && t.starts_with(|c: char| c.is_ascii_digit()))
        // "-" before any "+": "+build-5" is build metadata, not a pre-release.
        .is_some_and(|t| t.split('+').next().unwrap_or(t).contains('-'))
}

/// Is the version printed by `<tool> --version` at least `min`? A pre-release of
/// exactly `min` ("1.1.11-rc.1") may predate the release, so it does not count.
pub fn version_at_least(text: &str, min: (u32, u32, u32)) -> Option<bool> {
    let version = parse_version(text)?;
    Some(version > min || (version == min && !is_prerelease(text)))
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
