//! Tray-Icon zeichnen und Tooltip-Text bauen.
//!
//! Das Icon ist ein kleines Tortendiagramm für die *oberste Karte* im Panel
//! (Reihenfolge wie dort eingestellt): Der farbige Anteil zeigt ihr niedrigstes
//! Restkontingent, die Farbe die Dringlichkeit.

use chrono::{DateTime, Utc};
use tauri::image::Image;

use crate::model::{ProviderSnapshot, Snapshot, format_percent, format_reset};

const SIZE: u32 = 32;

/// Sind die Werte veraltet? Das ist der Fall, wenn die letzten Abfragen
/// fehlgeschlagen sind und der letzte Erfolg länger als zwei Intervalle her ist.
fn is_stale(p: &ProviderSnapshot, refresh_minutes: u64, now: DateTime<Utc>) -> bool {
    let max_age = chrono::Duration::minutes(2 * refresh_minutes as i64);
    p.error.is_some() && p.updated_at.is_none_or(|at| now - at > max_age)
}

/// Restkontingent der obersten Karte, wie sie das Hauptpanel zeigt: sortiert
/// nach der Reihenfolge aus dem Panel (`order`, Karten-IDs), unbekannte Karten
/// dahinter in Standardreihenfolge; nicht eingerichtete Anbieter zählen nicht.
/// Veraltete Werte (abgelaufener Login) ergeben `None` = graues Icon.
pub fn top_fraction(snapshot: &Snapshot, order: &[String]) -> Option<f64> {
    let now = Utc::now();
    let rank = |index: usize, p: &ProviderSnapshot| {
        order
            .iter()
            .position(|id| *id == p.id)
            .unwrap_or(order.len() + index)
    };
    let top = snapshot
        .providers
        .iter()
        .enumerate()
        .filter(|(_, p)| p.configured != Some(false))
        // `min_by_key` sucht das Element mit dem kleinsten Rang = die oberste Karte.
        .min_by_key(|(index, p)| rank(*index, p))
        .map(|(_, p)| p)?;
    if is_stale(top, snapshot.refresh_minutes, now) {
        return None;
    }
    top.usage.as_ref()?.lowest()?.remaining_fraction
}

/// Farbe nach Restkontingent: grün ab 20 %, gelb ab 10 %, darunter rot, grau = unbekannt.
/// Gleiche Schwellen wie die Balken im Panel (ui/main.js, `level`).
fn color_for(fraction: Option<f64>) -> [u8; 3] {
    match fraction {
        Some(f) if f >= 0.2 => [76, 201, 120],
        Some(f) if f >= 0.1 => [240, 190, 60],
        Some(_) => [232, 84, 84],
        None => [150, 155, 165],
    }
}

/// Zeichnet das Icon Pixel für Pixel in einen RGBA-Puffer.
pub fn icon(fraction: Option<f64>) -> Image<'static> {
    let [r, g, b] = color_for(fraction);
    let dim = [r / 4 + 20, g / 4 + 20, b / 4 + 20];
    let fill = fraction.unwrap_or(1.0);

    let center = SIZE as f64 / 2.0;
    let radius = center - 1.0;
    let mut rgba = Vec::with_capacity((SIZE * SIZE * 4) as usize);

    for y in 0..SIZE {
        for x in 0..SIZE {
            let dx = x as f64 + 0.5 - center;
            let dy = y as f64 + 0.5 - center;
            let dist = (dx * dx + dy * dy).sqrt();
            // Weicher Rand: Pixel am Kreisrand bekommen teilweise Deckkraft.
            let alpha = (radius - dist + 0.5).clamp(0.0, 1.0);

            // Winkel ab 12 Uhr im Uhrzeigersinn, als Anteil 0..1.
            let angle = dx.atan2(-dy).rem_euclid(std::f64::consts::TAU);
            let share = angle / std::f64::consts::TAU;
            let [pr, pg, pb] = if share <= fill { [r, g, b] } else { dim };

            rgba.extend_from_slice(&[pr, pg, pb, (alpha * 255.0) as u8]);
        }
    }
    Image::new_owned(rgba, SIZE, SIZE)
}

/// Tooltip mit dem kritischsten Wert je Anbieter,
/// z. B. "Antigravity: 83 % Gemini Models, Reset 3 Std 15 Min".
pub fn tooltip(snapshot: &Snapshot) -> String {
    let now = Utc::now();
    // (Anteil, Zeile): Am Ende nach Anteil sortiert, damit der kritischste Wert
    // oben steht und das 127-Zeichen-Limit von Windows nichts Wichtiges abschneidet.
    let mut lines: Vec<(f64, String)> = Vec::new();
    // Nicht eingerichtete Anbieter weglassen (wie im Hauptpanel).
    for p in snapshot
        .providers
        .iter()
        .filter(|p| p.configured != Some(false))
    {
        let lowest = p.usage.as_ref().and_then(|u| u.lowest());
        // Ohne bekannten Wert (Fehler, lädt) ans Ende: 2.0 liegt über jedem Anteil.
        let sort_key = lowest.and_then(|w| w.remaining_fraction).unwrap_or(2.0);
        let line = match lowest {
            Some(w) => {
                let mut text = format!(
                    "{}: {}",
                    p.display_name,
                    format_percent(w.remaining_fraction)
                );
                if let Some(group) = &w.group {
                    text.push_str(&format!(" {group}"));
                }
                if let Some(at) = w.resets_at {
                    text.push_str(&format!(", {}", format_reset(at, now)));
                }
                // Alte Werte nach einem Fehler sichtbar als solche kennzeichnen.
                if p.error.is_some() {
                    text.push_str(trs!(" (Fehler, alter Stand)", " (error, stale data)"));
                }
                text
            }
            None if p.error.is_some() => tr!("{}: Fehler", "{}: error", p.display_name),
            None => format!("{}: …", p.display_name),
        };
        lines.push((sort_key, line));
    }
    // `sort_by` mit `total_cmp`, weil f64 keine "einfache" Ordnung hat (NaN).
    lines.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut text = String::from("ManaTray");
    for (_, line) in lines {
        text.push('\n');
        text.push_str(&line);
    }
    // Windows schneidet Tray-Tooltips nach 127 Zeichen ab.
    text.chars().take(127).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{ProviderUsage, UsageWindow};

    fn provider(fraction: f64, error: bool, minutes_ago: i64) -> ProviderSnapshot {
        ProviderSnapshot {
            id: "x".into(),
            kind: "x".into(),
            login: false,
            login_running: false,
            display_name: "X".into(),
            usage: Some(ProviderUsage {
                plan: None,
                source: None,
                windows: vec![UsageWindow {
                    group: None,
                    label: "Woche".into(),
                    remaining_fraction: Some(fraction),
                    resets_at: None,
                    detail: None,
                    collapsed: false,
                }],
            }),
            error: error.then(|| "abgelaufen".to_string()),
            updated_at: Some(Utc::now() - chrono::Duration::minutes(minutes_ago)),
            configured: Some(true),
        }
    }

    fn snapshot(providers: Vec<ProviderSnapshot>) -> Snapshot {
        Snapshot {
            providers,
            refresh_minutes: 5,
            refreshing: false,
            config_path: String::new(),
            config_error: None,
            lang: crate::i18n::Lang::De,
            language_setting: "auto".into(),
            app_version: "0.0.0",
            look: Default::default(),
        }
    }

    #[test]
    fn stale_values_do_not_color_the_icon() {
        // Oberste Karte mit Fehler und 60 Minuten alten Werten:
        // graues Icon (unbekannt) statt des alten Werts.
        let snap = snapshot(vec![provider(0.05, true, 60), provider(0.8, false, 1)]);
        assert_eq!(top_fraction(&snap, &[]), None);

        // Frischer Fehler (vor 3 Minuten noch erfolgreich): Wert zählt weiter.
        let snap = snapshot(vec![provider(0.05, true, 3), provider(0.8, false, 1)]);
        assert_eq!(top_fraction(&snap, &[]), Some(0.05));
    }

    #[test]
    fn top_card_follows_panel_order() {
        let mut a = provider(0.9, false, 1);
        a.id = "a".into();
        let mut b = provider(0.3, false, 1);
        b.id = "b".into();
        let mut hidden = provider(0.05, false, 1);
        hidden.id = "c".into();
        hidden.configured = Some(false);
        let snap = snapshot(vec![a, b, hidden]);
        // Ohne gespeicherte Reihenfolge: erste Karte (a).
        assert_eq!(top_fraction(&snap, &[]), Some(0.9));
        // b nach oben gezogen.
        assert_eq!(top_fraction(&snap, &["b".into(), "a".into()]), Some(0.3));
        // Nicht eingerichtete Karte oben in der Liste zählt nicht.
        assert_eq!(top_fraction(&snap, &["c".into(), "b".into()]), Some(0.3));
    }

    #[test]
    fn tooltip_puts_most_critical_first() {
        let mut low = provider(0.05, false, 1);
        low.display_name = "Knapp".into();
        let snap = snapshot(vec![provider(0.9, false, 1), low]);
        let text = tooltip(&snap);
        let second_line = text.lines().nth(1).unwrap();
        assert!(second_line.starts_with("Knapp"));
    }

    #[test]
    fn tooltip_marks_errors() {
        let snap = snapshot(vec![provider(0.5, true, 60)]);
        assert!(tooltip(&snap).contains("Fehler"));
    }
}
