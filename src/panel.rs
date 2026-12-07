// Public contract consumed by the player/panel coordinator wiring.
#![allow(dead_code)]

use std::time::Duration;

use serenity::all::{
    ButtonStyle, CreateActionRow, CreateButton, CreateEmbed, CreateEmbedAuthor, CreateEmbedFooter,
};

pub const PREFIX: &str = "rustify";

// Monochrome charcoal surfaces with a single Discord blurple accent.
const COLOR_ACCENT: u32 = 0x5865F2;
const COLOR_MUTED: u32 = 0x4E5058;
const COLOR_IDLE: u32 = 0x2B2D31;

const BAR_CELLS: usize = 24;
const SUBCELL_STEPS: usize = 8;
const PARTIAL_BLOCKS: [char; 7] = ['▏', '▎', '▍', '▌', '▋', '▊', '▉'];

const MAX_TITLE_CHARS: usize = 200;
const MAX_NEXT_ITEMS: usize = 3;
const MAX_NEXT_ITEM_CHARS: usize = 120;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Status {
    #[default]
    Idle,
    Preparing,
    Playing,
    Paused,
}

#[derive(Debug, Clone, Default)]
pub struct PanelView {
    pub status: Status,
    pub title: Option<String>,
    pub requester: Option<u64>,
    pub position: Duration,
    pub duration: Option<Duration>,
    pub thumbnail: Option<String>,
    pub next: Vec<String>,
    pub looping: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Pause,
    Skip,
    Loop,
    Shuffle,
}

/// Renders the panel message. Always returns exactly one embed and one action row.
pub fn render(view: &PanelView) -> (CreateEmbed, CreateActionRow) {
    let embed = match view.status {
        Status::Idle => CreateEmbed::new()
            .author(CreateEmbedAuthor::new("RUSTIFY"))
            .title("IDLE")
            .description("Antrean kosong. Jalankan /play untuk memutar lagu.")
            .color(COLOR_IDLE)
            .footer(CreateEmbedFooter::new("Rustify")),
        Status::Preparing | Status::Playing | Status::Paused => render_active_embed(view),
    };

    (embed, build_controls(view))
}

fn render_active_embed(view: &PanelView) -> CreateEmbed {
    let (status_kicker, color) = match view.status {
        Status::Preparing => ("MENYIAPKAN…", COLOR_MUTED),
        Status::Playing => ("SEDANG DIPUTAR", COLOR_ACCENT),
        Status::Paused => ("DIJEDA", COLOR_MUTED),
        Status::Idle => unreachable!(),
    };

    let fallback_title = if view.status == Status::Preparing {
        "MEMUAT…"
    } else {
        "TANPA JUDUL"
    };
    let title_upper = view
        .title
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_uppercase)
        .unwrap_or_else(|| fallback_title.to_string());

    let metadata = format_metadata(view.requester, view.looping);
    let upcoming = format_upcoming(&view.next);

    // Inline code enforces tabular alignment on the slider; add breathing room only when sections follow.
    let mut description = format!("`{}`", progress(view.position, view.duration));
    if let Some(meta) = metadata {
        description.push_str("\n\n");
        description.push_str(&meta);
    }
    if upcoming.is_some() {
        description.push_str("\n\u{200B}");
    }

    let mut embed = CreateEmbed::new()
        .author(CreateEmbedAuthor::new(status_kicker))
        .title(truncate_chars(&title_upper, MAX_TITLE_CHARS))
        .description(description)
        .color(color)
        .footer(CreateEmbedFooter::new("Rustify"));

    if let Some(url) = view.thumbnail.as_deref().filter(|u| !u.is_empty()) {
        embed = embed.thumbnail(url);
    }

    if let Some(list) = upcoming {
        embed = embed.field("Berikutnya", list, false);
    }

    embed
}

fn format_metadata(requester: Option<u64>, looping: bool) -> Option<String> {
    let mut parts = Vec::with_capacity(2);
    if let Some(id) = requester {
        parts.push(format!("Diminta oleh <@{id}>"));
    }
    if looping {
        parts.push("Loop aktif".to_string());
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join(" · "))
    }
}

fn format_upcoming(next: &[String]) -> Option<String> {
    let lines: Vec<String> = next
        .iter()
        .take(MAX_NEXT_ITEMS)
        .enumerate()
        .filter_map(|(idx, item)| {
            let clean = item.trim();
            if clean.is_empty() {
                None
            } else {
                Some(format!(
                    "{}. {}",
                    idx + 1,
                    truncate_chars(clean, MAX_NEXT_ITEM_CHARS)
                ))
            }
        })
        .collect();

    if lines.is_empty() {
        None
    } else {
        Some(lines.join("\n"))
    }
}

/// Maps a button custom id back to an action. Unknown ids return None.
pub fn action(custom_id: &str) -> Option<Action> {
    let suffix = custom_id
        .strip_prefix(PREFIX)
        .and_then(|rest| rest.strip_prefix(':'))?;

    match suffix {
        "pause" => Some(Action::Pause),
        "skip" => Some(Action::Skip),
        "loop" => Some(Action::Loop),
        "shuffle" => Some(Action::Shuffle),
        _ => None,
    }
}

/// Dynamic 24-cell slider with 1/8-cell Unicode block resolution and m:ss timestamps.
pub fn progress(position: Duration, duration: Option<Duration>) -> String {
    match duration {
        Some(dur) if !dur.is_zero() => {
            let pos = position.min(dur);
            let fillable = BAR_CELLS.saturating_sub(1);
            let max_eighths = fillable * SUBCELL_STEPS;
            let ratio = pos.as_secs_f64() / dur.as_secs_f64();
            let eighths = (ratio * max_eighths as f64)
                .round()
                .clamp(0.0, max_eighths as f64) as usize;

            let full = eighths / SUBCELL_STEPS;
            let partial = eighths % SUBCELL_STEPS;
            let has_partial = usize::from(partial > 0);
            let remaining = BAR_CELLS.saturating_sub(full + has_partial + 1);

            let mut bar = String::with_capacity(BAR_CELLS * 4);
            for _ in 0..full {
                bar.push('█');
            }
            if partial > 0 {
                bar.push(PARTIAL_BLOCKS[partial - 1]);
            }
            bar.push('●');
            for _ in 0..remaining {
                bar.push('─');
            }

            format!("{}  {bar}  {}", format_mmss(pos), format_mmss(dur))
        }
        _ => {
            let bar = "─".repeat(BAR_CELLS);
            format!("{}  {bar}  --:--", format_mmss(position))
        }
    }
}

fn build_controls(view: &PanelView) -> CreateActionRow {
    let is_idle = view.status == Status::Idle;
    let pause_disabled = matches!(view.status, Status::Idle | Status::Preparing);
    let pause_label = match view.status {
        Status::Paused => "Lanjut",
        _ => "Jeda",
    };
    let pause_style = if pause_disabled {
        ButtonStyle::Secondary
    } else {
        ButtonStyle::Primary
    };
    let loop_label = if view.looping { "Loop aktif" } else { "Loop" };

    let buttons = vec![
        CreateButton::new(format!("{PREFIX}:pause"))
            .label(pause_label)
            .style(pause_style)
            .disabled(pause_disabled),
        CreateButton::new(format!("{PREFIX}:skip"))
            .label("Lewati")
            .style(ButtonStyle::Secondary)
            .disabled(is_idle),
        CreateButton::new(format!("{PREFIX}:loop"))
            .label(loop_label)
            .style(ButtonStyle::Secondary)
            .disabled(is_idle),
        CreateButton::new(format!("{PREFIX}:shuffle"))
            .label("Acak")
            .style(ButtonStyle::Secondary)
            .disabled(is_idle),
    ];

    CreateActionRow::Buttons(buttons)
}

fn format_mmss(d: Duration) -> String {
    let total_secs = d.as_secs();
    let mins = total_secs / 60;
    let secs = total_secs % 60;
    format!("{mins}:{secs:02}")
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    if max_chars == 0 {
        return String::new();
    }
    let count = text.chars().count();
    if count <= max_chars {
        return text.to_string();
    }
    let mut out: String = text.chars().take(max_chars - 1).collect();
    out.push('…');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn extract_bar(rendered: &str) -> &str {
        rendered
            .split("  ")
            .nth(1)
            .expect("progress string should have three space-delimited segments")
    }

    fn is_partial_block(c: char) -> bool {
        PARTIAL_BLOCKS.contains(&c)
    }

    fn count_cells(bar: &str) -> (usize, usize, usize, usize) {
        let full = bar.chars().filter(|&c| c == '█').count();
        let partial = bar.chars().filter(|&c| is_partial_block(c)).count();
        let heads = bar.chars().filter(|&c| c == '●').count();
        let empty = bar.chars().filter(|&c| c == '─').count();
        (full, partial, heads, empty)
    }

    #[test]
    fn progress_mid_track_shows_filled_bar_and_times() {
        let out = progress(Duration::from_secs(83), Some(Duration::from_secs(225)));
        let bar = extract_bar(&out);
        let (full, partial, heads, empty) = count_cells(bar);
        assert!(
            (7..=10).contains(&full),
            "expected 7-10 full cells at ~37%, got {full} in {out:?}"
        );
        assert!(partial <= 1, "expected at most one partial cell in {out:?}");
        assert_eq!(heads, 1, "expected single playhead in {out:?}");
        assert_eq!(
            full + partial + heads + empty,
            BAR_CELLS,
            "expected total bar width {BAR_CELLS} in {out:?}"
        );
        assert!(out.contains("1:23"), "missing 1:23 in {out:?}");
        assert!(out.contains("3:45"), "missing 3:45 in {out:?}");
    }

    #[test]
    fn progress_none_duration_shows_placeholder_without_panic() {
        let out = progress(Duration::from_secs(12), None);
        let bar = extract_bar(&out);
        let (full, partial, heads, empty) = count_cells(bar);
        assert!(out.contains("--:--"), "missing --:-- in {out:?}");
        assert_eq!(full, 0, "expected no full cells in {out:?}");
        assert_eq!(partial, 0, "expected no partial cells in {out:?}");
        assert_eq!(heads, 0, "expected no playhead in {out:?}");
        assert_eq!(empty, BAR_CELLS, "expected full empty track in {out:?}");
    }

    #[test]
    fn progress_clamps_position_past_duration() {
        let out = progress(Duration::from_secs(500), Some(Duration::from_secs(120)));
        let bar = extract_bar(&out);
        let (full, partial, heads, empty) = count_cells(bar);
        assert_eq!(
            full,
            BAR_CELLS - 1,
            "expected full track before end playhead in {out:?}"
        );
        assert_eq!(partial, 0, "expected no partial cell at end in {out:?}");
        assert_eq!(heads, 1, "expected playhead at end in {out:?}");
        assert_eq!(empty, 0, "expected no remaining cells in {out:?}");
        assert_eq!(
            out.matches("2:00").count(),
            2,
            "expected clamped position and duration in {out:?}"
        );
    }

    #[test]
    fn progress_subcell_resolution_distinguishes_one_percent_steps() {
        let dur = Some(Duration::from_secs(200));
        let a = progress(Duration::from_secs(100), dur); // 50%
        let b = progress(Duration::from_secs(102), dur); // 51%
        assert_ne!(a, b, "1% step should produce distinct slider strings");

        for out in [&a, &b] {
            let bar = extract_bar(out);
            let (full, partial, heads, empty) = count_cells(bar);
            assert_eq!(heads, 1, "expected single playhead in {out:?}");
            assert_eq!(
                full + partial + heads + empty,
                BAR_CELLS,
                "expected {BAR_CELLS} track cells in {out:?}"
            );
        }
    }

    #[test]
    fn progress_mid_track_playhead_index_matches_computed_fill() {
        let dur = Duration::from_secs(184);
        let pos = Duration::from_secs(92); // exact 50% -> 92 eighths = 11 full + 4/8 partial
        let out = progress(pos, Some(dur));
        let bar = extract_bar(&out);
        let (full, partial, heads, empty) = count_cells(bar);
        let head_idx = bar
            .chars()
            .position(|c| c == '●')
            .expect("playhead should exist");

        assert_eq!(heads, 1);
        assert_eq!(full + partial + heads + empty, BAR_CELLS);
        assert_eq!(
            head_idx,
            full + partial,
            "playhead index {head_idx} should follow filled cells ({full} + {partial}) in {bar:?}"
        );
    }

    #[test]
    fn action_maps_known_and_unknown_ids() {
        assert_eq!(action("rustify:pause"), Some(Action::Pause));
        assert_eq!(action("rustify:skip"), Some(Action::Skip));
        assert_eq!(action("rustify:loop"), Some(Action::Loop));
        assert_eq!(action("rustify:shuffle"), Some(Action::Shuffle));
        assert_eq!(action("nope"), None);
    }

    #[test]
    fn render_idle_has_idle_title_and_no_next_field() {
        let view = PanelView::default();
        let (embed, _row) = render(&view);
        let debug = format!("{embed:?}");
        assert!(debug.contains("IDLE"), "expected IDLE in {debug}");
        assert!(
            !debug.contains("Berikutnya"),
            "unexpected Berikutnya in {debug}"
        );
        assert!(
            !debug.contains("--:--"),
            "unexpected slider in idle {debug}"
        );
    }

    #[test]
    fn render_truncates_long_title_without_panicking() {
        let long_title = "Judul Panjang — Lagu ".repeat(30);
        let view = PanelView {
            status: Status::Playing,
            title: Some(long_title),
            requester: None,
            position: Duration::from_secs(10),
            duration: Some(Duration::from_secs(180)),
            ..Default::default()
        };
        let (embed, _row) = render(&view);
        let debug = format!("{embed:?}");
        assert!(
            debug.contains("SEDANG DIPUTAR"),
            "expected status kicker in {debug}"
        );
        assert!(
            !debug.contains("Diminta oleh"),
            "expected empty metadata block to be omitted in {debug}"
        );
    }
}
