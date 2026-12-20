//! Tray icon rendering and tooltip text formatting.
//!
//! The icon is a small pie chart for the *top card* in the panel
//! (using the user's card order): the colored slice shows its lowest
//! remaining quota, and the color indicates urgency.

use chrono::{DateTime, Utc};
use tauri::image::Image;

use crate::model::{ProviderSnapshot, Snapshot, format_percent, format_reset};

const SIZE: u32 = 32;

/// Whether the values are stale: recent fetches failed and the last success
/// is older than two refresh intervals.
fn is_stale(p: &ProviderSnapshot, refresh_minutes: u64, now: DateTime<Utc>) -> bool {
    let max_age = chrono::Duration::minutes(2 * refresh_minutes as i64);
    p.error.is_some() && p.updated_at.is_none_or(|at| now - at > max_age)
}

/// Remaining quota of the top card as shown in the main panel: sorted by the
/// panel's card order (`order`, card IDs), with unknown cards trailing in default
/// order; unconfigured providers are ignored. Stale values (expired login)
/// return `None` = gray icon.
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
        // `min_by_key` picks the element with the smallest rank = the top card.
        .min_by_key(|(index, p)| rank(*index, p))
        .map(|(_, p)| p)?;
    if is_stale(top, snapshot.refresh_minutes, now) {
        return None;
    }
    top.usage.as_ref()?.lowest()?.remaining_fraction
}

/// Color by remaining quota: green >= 20 %, yellow >= 10 %, red below, gray = unknown.
/// Same thresholds as the bars in the panel (ui/main.js, `level`).
fn color_for(fraction: Option<f64>) -> [u8; 3] {
    match fraction {
        Some(f) if f >= 0.2 => [76, 201, 120],
        Some(f) if f >= 0.1 => [240, 190, 60],
        Some(_) => [232, 84, 84],
        None => [150, 155, 165],
    }
}

/// Renders the icon pixel by pixel into an RGBA buffer.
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
            // Anti-aliased edge: pixels on the circle boundary get partial opacity.
            let alpha = (radius - dist + 0.5).clamp(0.0, 1.0);

            // Angle clockwise from 12 o'clock, normalized to 0..1.
            let angle = dx.atan2(-dy).rem_euclid(std::f64::consts::TAU);
            let share = angle / std::f64::consts::TAU;
            let [pr, pg, pb] = if share <= fill { [r, g, b] } else { dim };

            rgba.extend_from_slice(&[pr, pg, pb, (alpha * 255.0) as u8]);
        }
    }
    Image::new_owned(rgba, SIZE, SIZE)
}

/// Tooltip with the most critical value per provider,
/// e.g. "Antigravity: 83 % Gemini Models, Reset in 3 h 15 min".
pub fn tooltip(snapshot: &Snapshot) -> String {
    let now = Utc::now();
    // (fraction, line): sorted by fraction at the end so the most critical value
    // appears first and Windows' 127-character limit doesn't cut off anything important.
    let mut lines: Vec<(f64, String)> = Vec::new();
    // Omit unconfigured providers (same as in the main panel).
    for p in snapshot
        .providers
        .iter()
        .filter(|p| p.configured != Some(false))
    {
        let lowest = p.usage.as_ref().and_then(|u| u.lowest());
        // Put entries without a known value (error, loading) last: 2.0 is above any fraction.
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
                // Clearly mark stale values after an error.
                if p.error.is_some() {
                    text.push_str(trs!(" (Fehler, alter Stand)", " (error, stale data)"));
                }
                text
            }
            None if p.error.is_some() => tr!("{}: Fehler", "{}: error", p.display_name),
            // Loaded, but no window with a percentage (e.g. Copilot without a plan).
            None if p.usage.is_some() => tr!("{}: unbekannt", "{}: unknown", p.display_name),
            None => format!("{}: …", p.display_name),
        };
        lines.push((sort_key, line));
    }
    // `sort_by` with `total_cmp` because f64 has no total ordering (NaN).
    lines.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut text = String::from("ManaTray");
    for (_, line) in lines {
        text.push('\n');
        text.push_str(&line);
    }
    // Windows truncates tray tooltips after 127 characters.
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
        // Top card with an error and 60-minute-old values:
        // gray icon (unknown) instead of the stale value.
        let snap = snapshot(vec![provider(0.05, true, 60), provider(0.8, false, 1)]);
        assert_eq!(top_fraction(&snap, &[]), None);

        // Recent error (succeeded 3 minutes ago): value still counts.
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
        // Without saved order: first card (a).
        assert_eq!(top_fraction(&snap, &[]), Some(0.9));
        // b dragged to the top.
        assert_eq!(top_fraction(&snap, &["b".into(), "a".into()]), Some(0.3));
        // Unconfigured card at the top of the list does not count.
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
