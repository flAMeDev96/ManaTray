//! Tray icon rendering and tooltip text formatting.
//!
//! The icon is a ring of ten segments for the *top card* in the panel (using
//! the user's card order): each segment stands for 10 % of its lowest remaining
//! quota, the color indicates urgency. A symbol in the center marks the special
//! cases: plus = running on extra usage, dash = unknown, cross = error.

use chrono::{DateTime, Utc};
use tauri::image::Image;

use crate::model::{ProviderSnapshot, Snapshot, format_reset};

/// What the icon shows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TrayState {
    /// Remaining share of the lowest quota (0.0 to 1.0).
    Quota(f64),
    /// Included quota used up, extra usage (bought credits) is active.
    Extra,
    /// Not fetched yet, or the provider reports no percentage.
    Unknown,
    /// Fetching keeps failing and there is no recent value.
    Error,
}

/// Whether the values are stale: recent fetches failed and the last success
/// is older than two refresh intervals.
fn is_stale(p: &ProviderSnapshot, refresh_minutes: u64, now: DateTime<Utc>) -> bool {
    let max_age = chrono::Duration::minutes(2 * refresh_minutes as i64);
    p.error.is_some() && p.updated_at.is_none_or(|at| now - at > max_age)
}

/// State of the top card as shown in the main panel: sorted by the panel's card
/// order (`order`, card IDs), with unknown cards trailing in default order;
/// unconfigured providers are ignored. Stale values count as an error.
pub fn top_state(snapshot: &Snapshot, order: &[String]) -> TrayState {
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
        .map(|(_, p)| p);
    // `let ... else`: unpack the value or leave the function early.
    let Some(top) = top else {
        return TrayState::Unknown;
    };
    if is_stale(top, snapshot.refresh_minutes, now) {
        return TrayState::Error;
    }
    let Some(usage) = &top.usage else {
        return TrayState::Unknown;
    };
    if usage.runs_on_extra() {
        return TrayState::Extra;
    }
    match usage.lowest().and_then(|w| w.remaining_fraction) {
        Some(fraction) => TrayState::Quota(fraction),
        None => TrayState::Unknown,
    }
}

type Rgb = [f64; 3];

const fn rgb(hex: u32) -> Rgb {
    [
        ((hex >> 16) & 0xff) as f64,
        ((hex >> 8) & 0xff) as f64,
        (hex & 0xff) as f64,
    ]
}

/// Icon colors, chosen to stand out on a dark or a light taskbar.
struct Palette {
    green: Rgb,
    amber: Rgb,
    red: Rgb,
    /// Used-up segments.
    track: Rgb,
    unknown: Rgb,
    /// Reserved for extra usage, so the color has exactly one meaning.
    extra: Rgb,
}

const ON_DARK: Palette = Palette {
    green: rgb(0x4ADE80),
    amber: rgb(0xFBBF24),
    red: rgb(0xF87171),
    track: rgb(0x475569),
    unknown: rgb(0x94A3B8),
    extra: rgb(0x22D3EE),
};

const ON_LIGHT: Palette = Palette {
    green: rgb(0x16A34A),
    amber: rgb(0xCA8A04),
    red: rgb(0xDC2626),
    track: rgb(0xCBD5E1),
    unknown: rgb(0x64748B),
    extra: rgb(0x0891B2),
};

/// Blend two colors: 0.0 = only `a`, 1.0 = only `b`.
fn mix(a: Rgb, b: Rgb, amount: f64) -> Rgb {
    // `from_fn` builds the array by calling the closure with each index.
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * amount)
}

/// Color by remaining quota: green >= 20 %, amber >= 10 %, red below.
/// Same thresholds as the bars in the panel (ui/main.js, `level`).
fn color_for(fraction: f64, p: &Palette) -> Rgb {
    match fraction {
        f if f >= 0.2 => p.green,
        f if f >= 0.1 => p.amber,
        _ => p.red,
    }
}

// Geometry in a 16 x 16 coordinate system, measured from the center.
const OUTER: f64 = 7.5;
const INNER: f64 = 4.3;
const SEGMENTS: f64 = 10.0;
/// Share of each segment left empty as a gap.
const GAP: f64 = 0.21;

/// Plus sign around the center (two crossed bars).
fn in_plus(x: f64, y: f64, extent: f64, half_width: f64) -> bool {
    let (x, y) = (x.abs(), y.abs());
    (x <= half_width && y <= extent) || (y <= half_width && x <= extent)
}

/// Color of one point, or `None` if it is transparent.
fn sample(state: TrayState, p: &Palette, x: f64, y: f64) -> Option<Rgb> {
    let distance = x.hypot(y);
    if distance > OUTER {
        return None;
    }
    if distance < INNER {
        // Symbol in the center for everything that is not a plain percentage.
        return match state {
            TrayState::Extra if in_plus(x, y, 2.55, 0.68) => Some(p.extra),
            TrayState::Unknown if y.abs() <= 0.65 && x.abs() <= 2.25 => Some(p.unknown),
            TrayState::Error => {
                // A cross is a plus rotated by 45 degrees.
                let r = std::f64::consts::FRAC_1_SQRT_2;
                in_plus((x + y) * r, (y - x) * r, 2.75, 0.73).then_some(p.red)
            }
            _ => None,
        };
    }
    // Angle clockwise from 12 o'clock as 0..1, then the position within the segment.
    let share = x.atan2(-y).rem_euclid(std::f64::consts::TAU) / std::f64::consts::TAU;
    let position = share * SEGMENTS;
    let (index, local) = (position.floor(), position.fract());
    if !(GAP / 2.0..=1.0 - GAP / 2.0).contains(&local) {
        return None;
    }
    match state {
        TrayState::Extra => Some(p.extra),
        TrayState::Unknown => Some(p.unknown),
        TrayState::Error => Some(mix(p.track, p.red, 0.49)),
        TrayState::Quota(fraction) => {
            // The last segment is filled partially.
            let within = (local - GAP / 2.0) / (1.0 - GAP);
            let filled = (fraction * SEGMENTS - index).clamp(0.0, 1.0);
            // Below 10 % the empty segments get a red tint, so the warning
            // stays visible even when hardly any quota is left.
            let track = if fraction < 0.1 {
                mix(p.track, p.red, 0.35)
            } else {
                p.track
            };
            Some(if within < filled {
                color_for(fraction, p)
            } else {
                track
            })
        }
    }
}

/// Icon edge length in pixels for a display scale (1.0 = 100 %): 16, 20, 24, 32 ...
/// Drawing in exactly this size keeps Windows from scaling (= blurring) the icon.
/// macOS and Linux always scale the icon to their bar, so they get a larger one.
pub fn icon_size(scale: f64) -> u32 {
    if cfg!(target_os = "macos") {
        return 36; // the menu bar shows 18 points, at double resolution
    }
    if cfg!(target_os = "linux") {
        return 48;
    }
    if !scale.is_finite() {
        return 16;
    }
    (16.0 * scale).round().clamp(16.0, 64.0) as u32
}

/// Renders the icon into an RGBA buffer. Each pixel averages 8 x 8 sample
/// points ("supersampling"), which gives smooth edges at any size.
pub fn icon(state: TrayState, size: u32, light_taskbar: bool) -> Image<'static> {
    let ring = render(state, size, light_taskbar);
    if cfg!(target_os = "macos") {
        // macOS fills the whole height of the menu bar: leave some space around it.
        let (rgba, size) = with_margin(&ring, size, 4);
        return Image::new_owned(rgba, size, size);
    }
    Image::new_owned(ring, size, size)
}

/// Copies a square RGBA picture into a larger one with a transparent margin.
fn with_margin(rgba: &[u8], size: u32, margin: u32) -> (Vec<u8>, u32) {
    let outer = size + 2 * margin;
    let mut result = vec![0; (outer * outer * 4) as usize];
    let line = (size * 4) as usize;
    // `chunks_exact` walks through the picture line by line.
    for (y, pixels) in rgba.chunks_exact(line).enumerate() {
        let start = ((y as u32 + margin) * outer + margin) as usize * 4;
        result[start..start + line].copy_from_slice(pixels);
    }
    (result, outer)
}

fn render(state: TrayState, size: u32, light_taskbar: bool) -> Vec<u8> {
    const SAMPLES: u32 = 8;
    let palette = if light_taskbar { &ON_LIGHT } else { &ON_DARK };
    // Sample point -> coordinate in the 16 x 16 system, origin in the center.
    let coordinate =
        |i: u32| (f64::from(i) + 0.5) / f64::from(SAMPLES) * 16.0 / f64::from(size) - 8.0;

    let mut rgba = Vec::with_capacity((size * size * 4) as usize);
    for py in 0..size {
        for px in 0..size {
            let mut sum = [0.0; 3];
            let mut hits = 0u32;
            for sy in 0..SAMPLES {
                for sx in 0..SAMPLES {
                    let (x, y) = (coordinate(px * SAMPLES + sx), coordinate(py * SAMPLES + sy));
                    if let Some(color) = sample(state, palette, x, y) {
                        hits += 1;
                        for (total, channel) in sum.iter_mut().zip(color) {
                            *total += channel;
                        }
                    }
                }
            }
            // Color = average of the covered points, opacity = how many are covered.
            let average = |total: f64| (total / f64::from(hits.max(1))).round() as u8;
            let alpha = (255.0 * f64::from(hits) / f64::from(SAMPLES * SAMPLES)).round() as u8;
            rgba.extend_from_slice(&[average(sum[0]), average(sum[1]), average(sum[2]), alpha]);
        }
    }
    rgba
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
        // Balance without a percentage (e.g. DeepSeek).
        let amount = p
            .usage
            .as_ref()
            .and_then(|u| u.windows.iter().find_map(|w| w.amount.as_ref()));
        // Put entries without a known value (error, loading) last: 2.0 is above any fraction.
        let sort_key = lowest.and_then(|w| w.remaining_fraction).unwrap_or(2.0);
        let line = match lowest {
            Some(w) => {
                let mut text = format!("{}: {}", p.display_name, w.value_text());
                if let Some(group) = &w.group {
                    text.push_str(&format!(" {group}"));
                }
                if let Some(at) = w.resets_at {
                    text.push_str(&format!(", {}", format_reset(at, now)));
                }
                if p.usage.as_ref().is_some_and(|u| u.runs_on_extra()) {
                    text.push_str(trs!(" (Extra-Nutzung aktiv)", " (extra usage active)"));
                }
                // Clearly mark stale values after an error.
                if p.error.is_some() {
                    text.push_str(trs!(" (Fehler, alter Stand)", " (error, stale data)"));
                }
                text
            }
            None if p.error.is_some() => tr!("{}: Fehler", "{}: error", p.display_name),
            // Loaded, but no window with a percentage (e.g. Copilot without a plan).
            None if p.usage.is_some() => match amount {
                Some(amount) => format!("{}: {amount}", p.display_name),
                None => tr!("{}: unbekannt", "{}: unknown", p.display_name),
            },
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
                extra: None,
                plan: None,
                source: None,
                windows: vec![UsageWindow {
                    group: None,
                    label: "Woche".into(),
                    remaining_fraction: Some(fraction),
                    resets_at: None,
                    detail: None,
                    amount: None,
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
            platform: crate::platform::NAME,
            look: Default::default(),
        }
    }

    #[test]
    fn stale_values_do_not_color_the_icon() {
        // Top card with an error and 60-minute-old values:
        // error icon instead of the stale value.
        let snap = snapshot(vec![provider(0.05, true, 60), provider(0.8, false, 1)]);
        assert_eq!(top_state(&snap, &[]), TrayState::Error);

        // Recent error (succeeded 3 minutes ago): value still counts.
        let snap = snapshot(vec![provider(0.05, true, 3), provider(0.8, false, 1)]);
        assert_eq!(top_state(&snap, &[]), TrayState::Quota(0.05));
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
        assert_eq!(top_state(&snap, &[]), TrayState::Quota(0.9));
        // b dragged to the top.
        assert_eq!(
            top_state(&snap, &["b".into(), "a".into()]),
            TrayState::Quota(0.3)
        );
        // Unconfigured card at the top of the list does not count.
        assert_eq!(
            top_state(&snap, &["c".into(), "b".into()]),
            TrayState::Quota(0.3)
        );
    }

    #[test]
    fn extra_usage_only_counts_when_the_quota_is_empty() {
        let with_extra = |fraction: f64, active: bool| {
            let mut p = provider(fraction, false, 1);
            p.usage.as_mut().unwrap().extra = Some(crate::model::ExtraUsage {
                active: Some(active),
                remaining_fraction: None,
                detail: String::new(),
            });
            top_state(&snapshot(vec![p]), &[])
        };
        assert_eq!(with_extra(0.0, true), TrayState::Extra);
        assert_eq!(with_extra(0.0, false), TrayState::Quota(0.0));
        assert_eq!(with_extra(0.4, true), TrayState::Quota(0.4));
        assert_eq!(top_state(&snapshot(Vec::new()), &[]), TrayState::Unknown);
    }

    #[test]
    fn margin_keeps_the_picture() {
        let (rgba, size) = with_margin(&[255; 4], 1, 1);
        assert_eq!((rgba.len(), size), (36, 3));
        // Only the pixel in the middle (number 4 of 9) is filled.
        assert_eq!(rgba.iter().position(|&b| b == 255), Some(16));
        assert_eq!(rgba.iter().filter(|&&b| b == 255).count(), 4);
    }

    #[test]
    fn icon_sizes_and_pixels() {
        #[cfg(windows)]
        for (scale, size) in [(1.0, 16), (1.25, 20), (1.5, 24), (2.0, 32), (f64::NAN, 16)] {
            assert_eq!(icon_size(scale), size);
        }

        for size in [16, 20, 24, 32, 36, 48] {
            let pixels = render(TrayState::Quota(0.5), size, false);
            assert_eq!(pixels.len(), (size * size * 4) as usize);
            let at = |x: u32, y: u32| {
                let i = ((y * size + x) * 4) as usize;
                &pixels[i..i + 4]
            };
            // Corner and center are transparent.
            assert_eq!(at(0, 0)[3], 0);
            assert_eq!(at(size / 2, size / 2)[3], 0);
            // 50 %: right half green, left half in the track color.
            // (3 and 9 o'clock lie in the middle of a segment, not in a gap.)
            let right = at(size - 1 - size / 8, size / 2);
            let left = at(size / 8, size / 2);
            assert!(
                right[1] > right[0] && right[1] > right[2],
                "{size}: {right:?}"
            );
            assert!(left[2] > left[1], "{size}: {left:?}");
        }
        // The plus of the extra state fills the center.
        let extra = render(TrayState::Extra, 32, false);
        assert_eq!(extra[(16 * 32 + 16) * 4 + 3], 255);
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
