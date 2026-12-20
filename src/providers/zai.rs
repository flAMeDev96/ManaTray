//! z.ai GLM Coding Plan (Global und China/BigModel): 5-Stunden-Fenster,
//! Wochenkontingent und monatliche MCP-Tool-Nutzung.
//!
//! UNGETESTET mit echtem Konto – gebaut nach der offiziellen Hersteller-Doku (Stand Dez. 2026):
//! https://github.com/zai-org/ZCode/blob/main/docs/bigmodel-coding-plan-usage-quota.md
//!
//! Endpunkte (rein lesend, Auswahl über `[providers.zai] region` in `config.toml`):
//! - Standard (alles außer `"china"`): `GET https://api.z.ai/api/monitor/usage/quota/limit`
//! - `region = "china"`: `GET https://open.bigmodel.cn/api/monitor/usage/quota/limit`
//!
//! Authentifizierung & Header:
//! - `Authorization: <key>` direkt OHNE `Bearer `-Präfix (mit `Bearer` schlägt die
//!   Anmeldung fehl). Key-Format: `<id>.<secret>`.
//! - `Accept: application/json`, `Accept-Language: en-US,en`.
//! - Wichtig: Team-Pläne benötigen zusätzliche Organisations-/Projekt-Header und
//!   werden nicht unterstützt.
//!
//! Antwort & Felder:
//! - Umschlag `{ "code": 200, "msg": "...", "data": { "limits": [...], "level": "lite" }, "success": true }`.
//!   Die API liefert auch bei fachlichen Fehlern HTTP 200; Fehler erkennt man an
//!   `success == false` oder `code` außerhalb von `{0, 200}` (Servertext `msg` wird
//!   nie angezeigt).
//! - `data.limits`: Liste von Kontingent-Einträgen, zugeordnet über `(type, unit, number)`
//!   (`unit`: `3` = Stunden, `5` = Monate, `6` = Wochen):
//!   - `TOKENS_LIMIT`, `unit = 3`, `number = 5` → 5-Stunden-Fenster
//!   - `TOKENS_LIMIT`, `unit = 6` → Wochenkontingent
//!   - `TIME_LIMIT`, `unit = 5` → MCP-Tools (Monat), Detail `currentValue` / `usage`
//! - `percentage` = verbrauchter Anteil in Prozent (0–100), `nextResetTime` = Unix-Zeit
//!   in Millisekunden (optional), `data.level` = Planname (z. B. `"lite"`).
//! - HTTP-Fehler: 401 = Key ungültig/abgelaufen, 403 = Zugriff verweigert,
//!   429 = zu viele Anfragen.

use anyhow::{Result, bail};
use async_trait::async_trait;
use serde::Deserialize;

use super::common::{
    check_status, format_number, from_millis, load_key, plan_name, remaining_from_used_percent,
    unreachable, validate_api_key,
};
use super::{Provider, http_client, read_json_limited};
use crate::config::Config;
use crate::model::{ProviderUsage, UsageWindow};
use crate::secrets::Secret;

/// Einheiten-Codes aus `data.limits[].unit` laut Hersteller-Doku.
const UNIT_HOURS: i64 = 3;
const UNIT_MONTHS: i64 = 5;
const UNIT_WEEKS: i64 = 6;

/// Der im Anmelde-Menü eingetragene API-Key (Credential Manager).
pub static SECRET: Secret = Secret {
    keyring_user: "zai-api-key",
    validate: validate_key,
};

/// Server-Region aus `[providers.zai] region`.
/// `Copy` erlaubt das einfache Weitergeben als Wert ohne `.clone()`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Region {
    Global,
    China,
}

impl Region {
    fn parse(raw: Option<&str>) -> Self {
        match raw.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
            Some("china") => Self::China,
            _ => Self::Global,
        }
    }

    fn url(self) -> &'static str {
        match self {
            Self::Global => "https://api.z.ai/api/monitor/usage/quota/limit",
            Self::China => "https://open.bigmodel.cn/api/monitor/usage/quota/limit",
        }
    }

    fn host(self) -> &'static str {
        match self {
            Self::Global => "api.z.ai",
            Self::China => "open.bigmodel.cn",
        }
    }

    fn source(self) -> &'static str {
        match self {
            Self::Global => "z.ai API",
            Self::China => "BigModel API",
        }
    }
}

pub struct Zai {
    http: reqwest::Client,
    region: Region,
}

impl Zai {
    /// Liest `[providers.zai] region` aus der Konfiguration (`"china"` → BigModel,
    /// alles andere → z.ai global).
    pub fn from_config(config: &Config) -> Zai {
        let region = config
            .providers
            .get("zai")
            .and_then(|p| p.region.as_deref());
        Zai {
            http: http_client(),
            region: Region::parse(region),
        }
    }
}

#[async_trait]
impl Provider for Zai {
    fn id(&self) -> &str {
        "zai"
    }

    fn display_name(&self) -> &str {
        "z.ai"
    }

    fn configured_locally(&self) -> Option<bool> {
        SECRET.load().ok().map(|key| key.is_some())
    }

    async fn fetch(&self) -> Result<ProviderUsage> {
        let key = load_key(&SECRET).await?;
        let host = self.region.host();
        let response = self
            .http
            .get(self.region.url())
            // Wichtig: z.ai erwartet den rohen API-Key OHNE "Bearer "-Präfix.
            .header("Authorization", &key)
            .header("Accept", "application/json")
            .header("Accept-Language", "en-US,en")
            .send()
            .await
            .map_err(|_| unreachable(host))?;

        check_status(response.status(), host)?;

        let body: QuotaResponse = read_json_limited(response).await?;
        body.into_usage(self.region)
    }
}

// ---------------------------------------------------------------------------
// Antwortformat (laut Hersteller-Doku)
// ---------------------------------------------------------------------------

/// `msg` lesen wir bewusst nicht ein: Servertexte zeigen wir nie an.
#[derive(Deserialize)]
struct QuotaResponse {
    #[serde(default)]
    code: Option<i64>,
    #[serde(default)]
    success: Option<bool>,
    #[serde(default)]
    data: Option<QuotaData>,
}

#[derive(Deserialize)]
struct QuotaData {
    /// `Option<Vec<_>>` statt `Vec<_>`, damit auch `"limits": null` sauber verarbeitet wird.
    #[serde(default)]
    limits: Option<Vec<LimitItem>>,
    #[serde(default)]
    level: Option<String>,
}

/// `rename_all = "camelCase"` übersetzt z. B. `nextResetTime` auf `next_reset_time`.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LimitItem {
    /// `type` ist in Rust ein Schlüsselwort, deshalb umbenannt zu `kind`.
    #[serde(rename = "type", default)]
    kind: Option<String>,
    #[serde(default)]
    unit: Option<i64>,
    #[serde(default)]
    number: Option<i64>,
    /// Verbrauchter Anteil in Prozent (0–100).
    #[serde(default)]
    percentage: Option<f64>,
    /// Unix-Zeitstempel in Millisekunden (optional).
    #[serde(default)]
    next_reset_time: Option<i64>,
    /// Gesamt-Kontingent (bei `TIME_LIMIT`).
    #[serde(default)]
    usage: Option<f64>,
    /// Bisher genutzte Menge (bei `TIME_LIMIT`).
    #[serde(default)]
    current_value: Option<f64>,
}

impl LimitItem {
    fn to_window(&self, label: &str, detail: Option<String>) -> UsageWindow {
        UsageWindow {
            group: None,
            label: label.to_string(),
            remaining_fraction: self.percentage.and_then(remaining_from_used_percent),
            resets_at: self.next_reset_time.and_then(from_millis),
            detail,
            collapsed: false,
        }
    }
}

impl QuotaResponse {
    fn into_usage(self, region: Region) -> Result<ProviderUsage> {
        // Die API meldet fachliche Fehler trotz HTTP 200 im Umschlag.
        let code_ok = matches!(self.code, Some(0 | 200));
        if self.success == Some(false) || !code_ok {
            bail!(tr!(
                "z.ai meldet einen Fehler – Key und aktiven Coding Plan prüfen",
                "z.ai reports an error – check the key and your active Coding Plan"
            ));
        }

        let Some(data) = self.data else {
            bail!(tr!(
                "z.ai liefert keine Kontingentdaten – aktiven Coding Plan prüfen",
                "z.ai returned no quota data – check your active Coding Plan"
            ));
        };

        let mut five_hour = None;
        let mut weekly = None;
        let mut mcp = None;

        // `if …` hinter einem Muster ist ein "Match Guard": Der Zweig gilt nur, wenn
        // die Bedingung zusätzlich stimmt (hier: erster Eintrag dieser Art gewinnt).
        for item in data.limits.unwrap_or_default() {
            match (item.kind.as_deref(), item.unit, item.number) {
                (Some("TOKENS_LIMIT"), Some(UNIT_HOURS), Some(5)) if five_hour.is_none() => {
                    five_hour = Some(item.to_window(trs!("5 Stunden", "5 hours"), None));
                }
                (Some("TOKENS_LIMIT"), Some(UNIT_WEEKS), _) if weekly.is_none() => {
                    weekly = Some(item.to_window(trs!("Woche", "Week"), None));
                }
                (Some("TIME_LIMIT"), Some(UNIT_MONTHS), _) if mcp.is_none() => {
                    let detail = mcp_detail(item.current_value, item.usage);
                    mcp = Some(
                        item.to_window(trs!("MCP-Tools (Monat)", "MCP tools (month)"), detail),
                    );
                }
                _ => {}
            }
        }

        // Feste Reihenfolge (5h, Woche, MCP), unabhängig von der Server-Sortierung.
        // `flatten()` wirft alle `None`-Einträge aus dem Array heraus.
        let windows: Vec<UsageWindow> = [five_hour, weekly, mcp].into_iter().flatten().collect();
        if windows.is_empty() {
            bail!(tr!(
                "z.ai liefert keine Kontingentdaten – aktiven Coding Plan prüfen",
                "z.ai returned no quota data – check your active Coding Plan"
            ));
        }

        // `plan_name` übernimmt nur harmlose, kurze Namen (kein beliebiger Servertext).
        let plan = data.level.as_deref().and_then(plan_name);

        Ok(ProviderUsage {
            plan,
            source: Some(region.source().to_string()),
            windows,
        })
    }
}

fn mcp_detail(current_value: Option<f64>, usage: Option<f64>) -> Option<String> {
    let current = current_value.filter(|v| v.is_finite() && *v >= 0.0)?;
    let total = usage.filter(|v| v.is_finite() && *v > 0.0)?;
    Some(tr!(
        "{} von {} genutzt",
        "{} of {} used",
        format_number(current),
        format_number(total)
    ))
}

/// z.ai-/BigModel-Keys haben kein festes Präfix, sondern das Format `<id>.<secret>`.
fn validate_key(key: &str) -> Result<&str> {
    let key = validate_api_key(key, &[])?;
    match key.split_once('.') {
        Some((id, secret)) if !id.is_empty() && !secret.is_empty() => Ok(key),
        _ => bail!(tr!(
            "Das sieht nicht nach einem z.ai-Key aus (erwartet: Format <id>.<secret>)",
            "This doesn't look like a z.ai key (expected format: <id>.<secret>)"
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(json: &str, region: Region) -> Result<ProviderUsage> {
        serde_json::from_str::<QuotaResponse>(json)
            .unwrap()
            .into_usage(region)
    }

    #[test]
    fn docs_example_without_weekly() {
        // Dokumentiertes Beispiel (5h + MCP, kein Wochenfenster, Plan "lite").
        let json = r#"{
            "code": 200,
            "msg": "Operation successful",
            "data": {
                "limits": [
                    {
                        "type": "TOKENS_LIMIT",
                        "unit": 3,
                        "number": 5,
                        "percentage": 1,
                        "nextResetTime": 1778753640304
                    },
                    {
                        "type": "TIME_LIMIT",
                        "unit": 5,
                        "number": 1,
                        "usage": 100,
                        "currentValue": 0,
                        "remaining": 100,
                        "percentage": 0,
                        "nextResetTime": 1781345721976,
                        "usageDetails": [{"modelCode": "search-prime", "usage": 0}]
                    }
                ],
                "level": "lite"
            },
            "success": true
        }"#;

        let usage = parse(json, Region::Global).unwrap();
        assert_eq!(usage.plan.as_deref(), Some("Lite"));
        assert_eq!(usage.source.as_deref(), Some("z.ai API"));
        assert_eq!(usage.windows.len(), 2);

        let five_h = &usage.windows[0];
        assert_eq!(five_h.label, "5 Stunden");
        assert!((five_h.remaining_fraction.unwrap() - 0.99).abs() < 1e-9);
        assert_eq!(
            five_h.resets_at.unwrap().to_rfc3339(),
            "2026-05-14T10:14:00.304+00:00"
        );
        assert_eq!(five_h.detail, None);

        let mcp = &usage.windows[1];
        assert_eq!(mcp.label, "MCP-Tools (Monat)");
        assert!((mcp.remaining_fraction.unwrap() - 1.0).abs() < 1e-9);
        assert_eq!(
            mcp.resets_at.unwrap().to_rfc3339(),
            "2026-06-13T10:15:21.976+00:00"
        );
        assert_eq!(mcp.detail.as_deref(), Some("0 von 100 genutzt"));

        // China-Region setzt die passende Quellenangabe.
        let china = parse(json, Region::China).unwrap();
        assert_eq!(china.source.as_deref(), Some("BigModel API"));
    }

    #[test]
    fn bucket_order_and_unknown_buckets_ignored() {
        // Reihenfolge in der Antwort absichtlich vertauscht + unbekannte Buckets dazwischen.
        let json = r#"{
            "code": 0,
            "data": {
                "limits": [
                    {"type": "TIME_LIMIT", "unit": 5, "number": 1, "usage": 4000, "currentValue": 250, "percentage": 6.25},
                    {"type": "TOKENS_LIMIT", "unit": 3, "number": 1, "percentage": 50},
                    {"type": "OTHER_LIMIT", "unit": 6, "number": 1, "percentage": 80},
                    {"type": "TOKENS_LIMIT", "unit": 6, "number": 1, "percentage": 25, "nextResetTime": 1778753640304},
                    {"type": "TOKENS_LIMIT", "unit": 3, "number": 5, "percentage": 120}
                ],
                "level": "max"
            },
            "success": true
        }"#;

        let usage = parse(json, Region::Global).unwrap();
        assert_eq!(usage.plan.as_deref(), Some("Max"));
        assert_eq!(usage.windows.len(), 3);
        assert_eq!(usage.windows[0].label, "5 Stunden");
        assert_eq!(usage.windows[0].remaining_fraction, Some(0.0));
        assert_eq!(usage.windows[1].label, "Woche");
        assert!((usage.windows[1].remaining_fraction.unwrap() - 0.75).abs() < 1e-9);
        assert_eq!(usage.windows[2].label, "MCP-Tools (Monat)");
        assert!((usage.windows[2].remaining_fraction.unwrap() - 0.9375).abs() < 1e-9);
        assert_eq!(
            usage.windows[2].detail.as_deref(),
            Some("250 von 4.000 genutzt")
        );
    }

    #[test]
    fn missing_next_reset_time_and_optional_fields() {
        // Kein nextResetTime -> Fenster bleibt erhalten, resets_at ist None.
        // Fehlende percentage -> remaining_fraction ist None (unbekannt), nicht 0.
        let json = r#"{
            "code": 200,
            "data": {
                "limits": [
                    {"type": "TOKENS_LIMIT", "unit": 3, "number": 5, "percentage": 40},
                    {"type": "TIME_LIMIT", "unit": 5, "number": 1}
                ],
                "level": "  "
            },
            "success": true
        }"#;

        let usage = parse(json, Region::Global).unwrap();
        assert_eq!(usage.plan, None);
        assert_eq!(usage.windows.len(), 2);

        let five_h = &usage.windows[0];
        assert_eq!(five_h.label, "5 Stunden");
        assert!((five_h.remaining_fraction.unwrap() - 0.6).abs() < 1e-9);
        assert!(five_h.resets_at.is_none());

        let mcp = &usage.windows[1];
        assert_eq!(mcp.label, "MCP-Tools (Monat)");
        assert_eq!(mcp.remaining_fraction, None);
        assert!(mcp.resets_at.is_none());
        assert_eq!(mcp.detail, None);
    }

    #[test]
    fn error_envelopes_and_missing_data() {
        let expected = "z.ai meldet einen Fehler – Key und aktiven Coding Plan prüfen";

        // success == false trotz code 200; Servertext in `msg` darf nie erscheinen.
        let err_false = parse(
            r#"{"code": 200, "msg": "GEHEIMER_SERVERTEXT", "data": {"limits": []}, "success": false}"#,
            Region::Global,
        )
        .unwrap_err()
        .to_string();
        assert_eq!(err_false, expected);
        assert!(!err_false.contains("GEHEIMER_SERVERTEXT"));

        // Fehlercode 1001 trotz success == true.
        let err_code = parse(
            r#"{"code": 1001, "msg": "Token expired", "success": true}"#,
            Region::Global,
        )
        .unwrap_err()
        .to_string();
        assert_eq!(err_code, expected);
        assert!(!err_code.contains("Token expired"));

        // Fehlendes oder null `data` sowie leere `limits` sind Fehler.
        assert!(parse(r#"{"code": 200, "success": true}"#, Region::Global).is_err());
        assert!(
            parse(
                r#"{"code": 200, "data": null, "success": true}"#,
                Region::Global
            )
            .is_err()
        );
        assert!(
            parse(
                r#"{"code": 200, "data": {"limits": [], "level": "lite"}, "success": true}"#,
                Region::Global
            )
            .is_err()
        );
    }

    #[test]
    fn region_from_config() {
        let default_provider = Zai::from_config(&Config::default());
        assert_eq!(default_provider.region, Region::Global);
        assert_eq!(
            default_provider.region.url(),
            "https://api.z.ai/api/monitor/usage/quota/limit"
        );
        assert_eq!(default_provider.region.host(), "api.z.ai");
        assert_eq!(default_provider.region.source(), "z.ai API");

        let china_cfg: Config = toml::from_str(
            r#"
            [providers.zai]
            region = " China "
            "#,
        )
        .unwrap();
        let china_provider = Zai::from_config(&china_cfg);
        assert_eq!(china_provider.region, Region::China);
        assert_eq!(
            china_provider.region.url(),
            "https://open.bigmodel.cn/api/monitor/usage/quota/limit"
        );
        assert_eq!(china_provider.region.host(), "open.bigmodel.cn");
        assert_eq!(china_provider.region.source(), "BigModel API");

        let other_cfg: Config = toml::from_str(
            r#"
            [providers.zai]
            region = "global"
            "#,
        )
        .unwrap();
        assert_eq!(Zai::from_config(&other_cfg).region, Region::Global);
    }

    #[test]
    fn key_validation() {
        // Erfundene Werte, keine echten Keys.
        assert_eq!(
            validate_key(" 1234567890abcdef.AbCdEf123456 ").unwrap(),
            "1234567890abcdef.AbCdEf123456"
        );
        assert_eq!(
            validate_key("abcd1234.efgh5678").unwrap(),
            "abcd1234.efgh5678"
        );
        // Ohne Punkt oder leerer Teil vor/nach dem Punkt -> abgelehnt.
        assert!(validate_key("1234567890abcdef").is_err());
        assert!(validate_key(".1234567890abcdef").is_err());
        assert!(validate_key("1234567890abcdef.").is_err());
        // Zu kurz, Leerzeichen oder fremdes Anbieter-Präfix -> abgelehnt.
        assert!(validate_key("ab.cd").is_err());
        assert!(validate_key("123456.abc def").is_err());
        assert!(validate_key("hf_12345678.abcdef12").is_err());
        assert!(validate_key("sk-12345678.abcdef12").is_err());
    }
}
