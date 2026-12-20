//! Antigravity (Google AI Pro) über das `agy` CLI.
//!
//! `agy -p /usage --output-format json` beantwortet agy selbst, ohne Modell-Aufruf:
//! kein Kontingentverbrauch, keine Unterhaltung, ca. 2–3 Sekunden.
//!
//! ACHTUNG: Vor agy 1.1.11 ist `-p /usage` ein normaler Prompt und würde
//! Kontingent verbrauchen. Deshalb mehrere Sicherungen:
//! - Version prüfen, bevor `/usage` überhaupt aufgerufen wird (erneut, sobald
//!   sich die agy-Datei ändert, z. B. durch ein Update).
//! - In der Antwort zuerst die Verbrauchszähler prüfen, unabhängig vom Rest.
//! - Jede unklare Antwort (Zeitüberschreitung, kein gültiges JSON, unerwartetes
//!   Format) stoppt weitere Aufrufe bis zum Neustart der App.
//!
//! Fehlermeldungen enthalten nie rohe agy-Ausgaben, nur eigene Texte.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime};

use anyhow::{Context, Result, bail};
use async_trait::async_trait;
use chrono::{DateTime, TimeZone, Utc};
use serde::Deserialize;
use tokio::process::Command;

use super::Provider;
use crate::model::{ProviderUsage, UsageWindow};

/// Ab dieser Version ist `/usage` im Print-Modus ein lokaler Befehl.
const MIN_VERSION: (u32, u32, u32) = (1, 1, 11);
const COMMAND_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Default)]
pub struct Antigravity {
    /// Geprüftes agy (absoluter Pfad + Änderungszeit der Datei). Ändert sich die
    /// Datei, wird die Version neu geprüft. Den Mutex halten wir nie über ein `.await`.
    checked: Mutex<Option<CheckedAgy>>,
    /// "Sicherung rausgeflogen": Nach einer unklaren Antwort rufen wir agy bis zum
    /// Neustart der App nicht mehr auf. `AtomicBool` ist ein bool, den mehrere
    /// Threads ohne Mutex sicher lesen und setzen können.
    tripped: AtomicBool,
}

#[derive(Clone)]
struct CheckedAgy {
    path: PathBuf,
    modified: Option<SystemTime>,
}

/// Eigener Fehlertyp für "agy hat /usage als Prompt behandelt".
#[derive(Debug)]
struct QuotaSpent(String);

impl std::fmt::Display for QuotaSpent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl std::error::Error for QuotaSpent {}

/// Was beim Starten von agy schiefgehen kann. Ein `enum` mit Daten in den
/// Varianten: `match` muss jeden Fall behandeln, keiner wird vergessen.
#[derive(Debug)]
enum RunError {
    /// Programm ließ sich nicht starten (z. B. nicht gefunden).
    Spawn(std::io::ErrorKind),
    /// Keine Antwort innerhalb von `COMMAND_TIMEOUT`.
    Timeout,
    /// Programm lief, endete aber mit einem Fehlercode.
    Exit(Option<i32>),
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
            RunError::Exit(Some(code)) => f.write_str(&tr!(
                "agy endete mit Exit-Code {code}",
                "agy exited with code {code}"
            )),
            RunError::Exit(None) => {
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
        // Ohne agy-Programm: sicher nicht eingerichtet. Sonst entscheidet die Abfrage.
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
        let stdout = match run(&agy, &args).await {
            Ok(stdout) => stdout,
            // Eine Zeitüberschreitung bei /usage (sonst ~3 s) deutet auf einen
            // Modell-Aufruf hin: vorsorglich stoppen.
            Err(RunError::Timeout) => {
                self.tripped.store(true, Ordering::Relaxed);
                bail!(tr!(
                    "agy hat nicht rechtzeitig geantwortet – Abfragen vorsorglich gestoppt",
                    "agy did not respond in time – polling stopped as a precaution"
                ));
            }
            Err(err) => return Err(err.into()),
        };

        // agy lief erfolgreich: Alles, was jetzt nicht eindeutig eine
        // Kontingent-Antwort ist, löst die Sicherung aus.
        parse_usage(&stdout).inspect_err(|_| self.tripped.store(true, Ordering::Relaxed))
    }
}

impl Antigravity {
    /// Pfad zu einem geprüften agy. Bei unveränderter Datei aus dem Zwischenspeicher,
    /// sonst neu suchen und die Version prüfen.
    async fn checked_agy(&self) -> Result<PathBuf> {
        // Kopie aus dem Mutex holen und den Lock sofort wieder freigeben.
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

/// Login-Befehl für agy (`agy login`, öffnet den Browser).
/// `agy login` gibt es erst ab dieser Version.
const MIN_LOGIN_VERSION: (u32, u32, u32) = (1, 5, 28);

pub(super) fn login_command() -> Result<crate::login::LoginCommand> {
    let program = candidates()
        .into_iter()
        .next()
        .ok_or_else(|| crate::login::not_installed("agy"))?;
    // Version kurz abfragen (läuft in einem Hintergrund-Thread, siehe app.rs).
    let mut version = std::process::Command::new(&program);
    version.arg("--version");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000; // kein kurz aufblitzendes Fenster
        version.creation_flags(CREATE_NO_WINDOW);
    }
    let found = version
        .output()
        .ok()
        .and_then(|out| parse_version(&String::from_utf8_lossy(&out.stdout)));
    match found {
        Some(v) if v >= MIN_LOGIN_VERSION => Ok(crate::login::LoginCommand {
            program,
            args: vec!["login"],
            env: Vec::new(),
        }),
        _ => bail!(tr!(
            "agy zu alt für die Anmeldung – bitte agy aktualisieren (mindestens 1.5.28)",
            "agy too old for sign-in – please update agy (at least 1.5.28)"
        )),
    }
}

/// Mögliche agy-Programme: erst alle Ordner im PATH, dann der Standard-Installationsordner.
/// Immer absolute Pfade, damit nicht später ein anderes "agy" gestartet wird.
fn candidates() -> Vec<PathBuf> {
    // Standard-Installationsordner zuerst, dann PATH; nur lokale .exe-Dateien.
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

/// Erstes gefundenes agy mit ausreichender Version.
async fn find_checked_binary() -> Result<CheckedAgy> {
    let mut last_error = None;
    for path in candidates() {
        match run(&path, &["--version"]).await {
            Ok(out) => {
                let version = parse_version(&out).with_context(|| {
                    tr!("agy-Version nicht lesbar", "Could not read agy version")
                })?;
                if version < MIN_VERSION {
                    bail!(tr!(
                        "agy {}.{}.{} ist zu alt (mindestens {}.{}.{} nötig, sonst würde /usage Kontingent verbrauchen)",
                        "agy {}.{}.{} is too old (at least {}.{}.{} required, otherwise /usage would consume quota)",
                        version.0,
                        version.1,
                        version.2,
                        MIN_VERSION.0,
                        MIN_VERSION.1,
                        MIN_VERSION.2
                    ));
                }
                let modified = modified_time(&path);
                return Ok(CheckedAgy { path, modified });
            }
            Err(err) => last_error = Some(err),
        }
    }
    match last_error {
        Some(err) => {
            Err(anyhow::Error::from(err).context(tr!("agy nicht nutzbar", "agy cannot be used")))
        }
        // Nicht installiert ist kein Fehler, sondern "nicht eingerichtet": Die Karte
        // bleibt aus dem Hauptpanel draußen (wichtig für alle ohne Antigravity).
        None => {
            Err(super::NotConfigured(trs!("agy nicht installiert", "agy not installed")).into())
        }
    }
}

/// Startet agy ohne Konsolenfenster und gibt stdout zurück.
/// stderr wird bewusst verworfen: Es könnte beliebige (auch geheime) Inhalte enthalten.
async fn run(program: &Path, args: &[&str]) -> std::result::Result<String, RunError> {
    let mut cmd = Command::new(program);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        // Wird das Future abgebrochen (Timeout), beendet tokio den Prozess.
        .kill_on_drop(true);
    #[cfg(windows)]
    {
        // CREATE_NO_WINDOW: sonst blitzt bei jeder Abfrage ein Konsolenfenster auf.
        cmd.creation_flags(0x0800_0000);
    }

    let output = tokio::time::timeout(COMMAND_TIMEOUT, cmd.output())
        .await
        .map_err(|_| RunError::Timeout)?
        .map_err(|err| RunError::Spawn(err.kind()))?;

    if !output.status.success() {
        return Err(RunError::Exit(output.status.code()));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// "1.6.1", "agy v1.6.1" oder "1.1.11-rc.1" -> (1, 6, 1) bzw. (1, 1, 11)
fn parse_version(text: &str) -> Option<(u32, u32, u32)> {
    // Erstes Wort, das mit einer Ziffer beginnt und einen Punkt enthält.
    let token = text
        .split_whitespace()
        .map(|t| t.trim_start_matches('v'))
        .find(|t| t.contains('.') && t.starts_with(|c: char| c.is_ascii_digit()))?;
    // Pro Teil nur die führenden Ziffern lesen ("11-rc" -> 11).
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
// JSON-Format von `agy -p /usage --output-format json` (Stand agy 1.6.1).
// serde ignoriert unbekannte Felder; fehlende optionale Felder werden `None`.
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
    /// ISO-8601-Text oder (Fallback) Epoch-Sekunden, deshalb erst mal "beliebiger JSON-Wert".
    reset_time: Option<serde_json::Value>,
}

/// Größter Token-Zähler im `usage`-Objekt (alle Zahlenfelder, egal wie sie heißen).
/// Irgendein Wert > 0 heißt: Ein Modell wurde aufgerufen.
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
    // Sicherheitshalber alles vor dem ersten `{` ignorieren (z. B. Warnhinweise).
    let json = &stdout[stdout
        .find('{')
        .with_context(|| tr!("keine JSON-Ausgabe von agy", "No JSON output from agy"))?..];
    // Erst als freies JSON lesen, damit die Verbrauchszähler auch dann geprüft
    // werden, wenn der Rest der Antwort ein unerwartetes Format hat.
    // Die innere serde-Meldung verwerfen wir (sie könnte agy-Ausgaben zitieren).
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
    // Ohne `command` hat agy vermutlich frei geantwortet statt den Befehl auszuführen.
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
                    remaining_fraction: b.remaining_fraction.map(|f| f.clamp(0.0, 1.0)),
                    resets_at: b.reset_time.as_ref().and_then(parse_reset),
                    detail: None,
                    collapsed,
                };
                (rank, window)
            })
            .collect();
        // 5-Stunden-Fenster vor dem Wochenfenster anzeigen.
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
        plan: None,
        source: Some("agy /usage".to_string()),
        windows,
    })
}

/// Anzeigename einer agy-Gruppe und ob sie im Panel eingeklappt startet.
///
/// Die Gruppe "Claude and GPT models" ist Antigravitys eigenes Kontingent für
/// Fremdmodelle innerhalb von Antigravity – nicht das Claude-Abo bei Anthropic.
/// Deshalb ein eindeutiger Name und standardmäßig eingeklappt.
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
        (name.to_string(), false)
    }
}

/// Sortierschlüssel und deutscher Name für ein Fenster.
fn window_label(window: Option<&str>, name: &str) -> (u8, String) {
    match window {
        Some("5h") => (0, trs!("5 Stunden", "5 hours").to_string()),
        Some("weekly") => (1, trs!("Woche", "Week").to_string()),
        _ => {
            let short = name
                .trim_end_matches(" Remaining")
                .trim_end_matches(" Limit");
            (2, short.to_string())
        }
    }
}

fn parse_reset(value: &serde_json::Value) -> Option<DateTime<Utc>> {
    match value {
        serde_json::Value::String(s) if !s.is_empty() => DateTime::parse_from_rfc3339(s)
            .ok()
            .map(|d| d.with_timezone(&Utc)),
        serde_json::Value::Number(n) => Utc.timestamp_opt(n.as_i64()?, 0).single(),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Aufbau wie die Antwort von agy 1.6.1, Werte und Zeiten erfunden.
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

        // Ohne remaining_fraction: unbekannt, nicht 0.
        let unknown = &usage.windows[2];
        assert_eq!(unknown.label, "5 Stunden");
        assert_eq!(unknown.remaining_fraction, None);
        // Fremdmodell-Gruppe: umbenannt und eingeklappt; Gemini bleibt offen.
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

        // Nur input_tokens gemeldet, total fehlt: trotzdem erkennen.
        let spent = r#"{"num_turns":0,"usage":{"input_tokens":50}}"#;
        assert!(parse_usage(spent).unwrap_err().is::<QuotaSpent>());

        // Weder Zähler noch command: Textantwort, ebenfalls Sicherung auslösen.
        let prose = r#"{"response":"Die Nutzung ist ..."}"#;
        assert!(parse_usage(prose).unwrap_err().is::<QuotaSpent>());
    }

    #[test]
    fn counters_checked_even_if_format_is_unexpected() {
        // `command.data` fehlt, aber Tokens wurden verbraucht.
        // Früher scheiterte das Parsen vorher und der Verbrauch blieb unbemerkt.
        let odd = r#"{"num_turns":1,"usage":{"total_tokens":500},"command":{"name":"chat"}}"#;
        assert!(parse_usage(odd).unwrap_err().is::<QuotaSpent>());

        // Unbekannter Zählername zählt auch.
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
