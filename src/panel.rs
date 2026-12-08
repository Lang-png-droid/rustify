// Public contract consumed by the player/panel coordinator wiring.
#![allow(dead_code)]

use std::time::Duration;

use serenity::all::{
    ButtonStyle, CreateActionRow, CreateButton, CreateEmbed, CreateEmbedAuthor, CreateEmbedFooter,
};

pub const PREFIX: &str = "rustify";

// Charcoal surfaces; orange is reserved for motion (playing) only.
const COLOR_PLAYING: u32 = 0xF74C00;
const COLOR_PAUSED: u32 = 0x5865F2;
const COLOR_PREPARING: u32 = 0x8B93A1;
const COLOR_IDLE: u32 = 0x2B2D31;

const BAR_CELLS: usize = 24;
const SUBCELL_STEPS: usize = 8;
const PARTIAL_BLOCKS: [char; 7] = ['▏', '▎', '▍', '▌', '▋', '▊', '▉'];

const MAX_TITLE_CHARS: usize = 80;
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
            .author(CreateEmbedAuthor::new("IDLE"))
            .title("ANTREAN KOSONG")
            .description("Jalankan /play untuk memutar lagu.")
            .color(COLOR_IDLE)
            .footer(CreateEmbedFooter::new("Rustify")),
        Status::Preparing | Status::Playing | Status::Paused => render_active_embed(view),
    };

    (embed, build_controls(view))
}

fn render_active_embed(view: &PanelView) -> CreateEmbed {
    let (kicker, color) = match view.status {
        Status::Preparing => ("MENYIAPKAN…", COLOR_PREPARING),
        Status::Playing => ("SEDANG DIPUTAR", COLOR_PLAYING),
        Status::Paused => ("DIJEDA", COLOR_PAUSED),
        Status::Idle => unreachable!(),
    };

    let collapsed = collapse_whitespace(view.title.as_deref().unwrap_or_default());
    let title = if collapsed.is_empty() {
        if view.status == Status::Preparing {
            "MENYIAPKAN LAGU…".to_string()
        } else {
            "TANPA JUDUL".to_string()
        }
    } else {
        truncate_chars(&collapsed.to_uppercase(), MAX_TITLE_CHARS)
    };

    let mut description = format!(
        "`{}`\n{}",
        progress(view.position, view.duration),
        caption(view)
    );
    if let Some(meta) = format_metadata(view.requester, view.looping) {
        description.push_str("\n\n");
        description.push_str(&meta);
    }

    let mut embed = CreateEmbed::new()
        .author(CreateEmbedAuthor::new(kicker))
        .title(title)
        .description(description)
        .color(color)
        .footer(CreateEmbedFooter::new("Rustify"));

    // A non-HTTP thumbnail 400s the whole panel edit, so drop it instead.
    if let Some(url) = view
        .thumbnail
        .as_deref()
        .map(str::trim)
        .filter(|url| url.starts_with("http://") || url.starts_with("https://"))
    {
        embed = embed.thumbnail(url);
    }

    if let Some(list) = format_upcoming(&view.next) {
        embed = embed.field("Berikutnya", list, false);
    }

    embed
}

fn caption(view: &PanelView) -> String {
    match view.status {
        Status::Preparing => "Menyiapkan audio".to_string(),
        _ => match view.duration.filter(|d| !d.is_zero()) {
            Some(duration) => {
                let remaining = duration.saturating_sub(view.position.min(duration));
                format!("Sisa {}", format_mmss(remaining))
            }
            None => "Durasi belum diketahui".to_string(),
        },
    }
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
        .map(|item| collapse_whitespace(item))
        .filter(|item| !item.is_empty())
        .take(MAX_NEXT_ITEMS)
        .enumerate()
        .map(|(idx, item)| {
            format!(
                "{}. {}",
                idx + 1,
                truncate_chars(&item, MAX_NEXT_ITEM_CHARS)
            )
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
    let Some(dur) = duration.filter(|d| !d.is_zero()) else {
        let bar = format!("●{}", "─".repeat(BAR_CELLS - 1));
        return format!("{}  {bar}  --:--", format_mmss(position));
    };

    let pos = position.min(dur);
    let fillable = BAR_CELLS - 1;
    let max_eighths = fillable * SUBCELL_STEPS;
    let ratio = pos.as_secs_f64() / dur.as_secs_f64();
    let eighths = (ratio * max_eighths as f64)
        .round()
        .clamp(0.0, max_eighths as f64) as usize;

    let full = eighths / SUBCELL_STEPS;
    let partial = eighths % SUBCELL_STEPS;
    let remaining = BAR_CELLS - full - usize::from(partial > 0) - 1;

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

fn collapse_whitespace(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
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
    use serde_json::Value;

    fn embed_json(view: &PanelView) -> Value {
        serde_json::to_value(render(view).0).expect("embed should serialize")
    }

    fn buttons(view: &PanelView) -> Vec<Value> {
        let row = serde_json::to_value(render(view).1).expect("row should serialize");
        row["components"]
            .as_array()
            .expect("components array")
            .clone()
    }

    fn disabled_flags(view: &PanelView) -> Vec<bool> {
        buttons(view)
            .iter()
            .map(|button| button["disabled"].as_bool().expect("disabled flag"))
            .collect()
    }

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

    fn playing_view() -> PanelView {
        PanelView {
            status: Status::Playing,
            title: Some("NIKI — LOWKEY".to_string()),
            requester: Some(123456789012345678),
            position: Duration::from_secs(154),
            duration: Some(Duration::from_secs(250)),
            looping: true,
            ..Default::default()
        }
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
    fn progress_unknown_duration_pins_playhead_at_start() {
        let out = progress(Duration::ZERO, None);
        assert_eq!(out, "0:00  ●───────────────────────  --:--");
        let bar = extract_bar(&out);
        let (_, partial, heads, empty) = count_cells(bar);
        assert_eq!(heads, 1, "expected exactly one playhead in {out:?}");
        assert_eq!(bar.chars().next(), Some('●'), "head should lead {bar:?}");
        assert_eq!(partial, 0, "expected no partial cells in {out:?}");
        assert_eq!(empty, BAR_CELLS - 1, "expected 23 empty cells in {out:?}");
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
    fn progress_example_2_34_of_4_10() {
        assert_eq!(
            progress(Duration::from_secs(154), Some(Duration::from_secs(250))),
            "2:34  ██████████████▏●────────  4:10"
        );
        assert_eq!(
            progress(Duration::from_secs(95), Some(Duration::from_secs(250))),
            "1:35  ████████▊●──────────────  4:10"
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
        let embed = embed_json(&PanelView::default());
        assert_eq!(embed["author"]["name"], "IDLE");
        assert_eq!(embed["title"], "ANTREAN KOSONG");
        assert_eq!(embed["description"], "Jalankan /play untuk memutar lagu.");
        assert_eq!(embed["color"], COLOR_IDLE);
        assert_eq!(embed["footer"]["text"], "Rustify");
        assert!(
            embed.get("fields").is_none(),
            "unexpected Berikutnya in {embed}"
        );
        assert!(
            !embed["description"]
                .as_str()
                .unwrap_or_default()
                .contains("--:--"),
            "unexpected slider in idle {embed}"
        );
        assert!(
            embed.get("thumbnail").is_none(),
            "idle must not carry a thumbnail: {embed}"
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
        let embed = embed_json(&view);
        let title = embed["title"].as_str().expect("title string");
        assert!(
            title.chars().count() <= MAX_TITLE_CHARS,
            "title longer than {MAX_TITLE_CHARS} chars: {title:?}"
        );
        assert!(title.ends_with('…'), "expected ellipsis in {title:?}");
        assert_eq!(embed["author"]["name"], "SEDANG DIPUTAR");
        assert!(
            !embed["description"]
                .as_str()
                .unwrap_or_default()
                .contains("Diminta oleh"),
            "expected empty metadata block to be omitted in {embed}"
        );
    }

    #[test]
    fn playing_uses_rust_orange_and_remaining_caption() {
        let embed = embed_json(&playing_view());
        assert_eq!(embed["color"], COLOR_PLAYING);
        assert_eq!(embed["author"]["name"], "SEDANG DIPUTAR");
        assert_eq!(embed["title"], "NIKI — LOWKEY");
        assert_eq!(
            embed["description"],
            "`2:34  ██████████████▏●────────  4:10`\nSisa 1:36\n\nDiminta oleh <@123456789012345678> · Loop aktif"
        );
    }

    #[test]
    fn paused_uses_blurple_and_lanjut() {
        let view = PanelView {
            status: Status::Paused,
            position: Duration::from_secs(10),
            duration: Some(Duration::from_secs(200)),
            ..Default::default()
        };
        let embed = embed_json(&view);
        assert_eq!(embed["color"], COLOR_PAUSED);
        assert_eq!(embed["author"]["name"], "DIJEDA");
        let buttons = buttons(&view);
        assert_eq!(buttons[0]["label"], "Lanjut");
        assert_eq!(buttons[0]["custom_id"], "rustify:pause");
        assert_eq!(buttons[0]["style"], 1);
    }

    #[test]
    fn preparing_disables_only_pause() {
        let view = PanelView {
            status: Status::Preparing,
            requester: Some(123456789012345678),
            ..Default::default()
        };
        let embed = embed_json(&view);
        assert_eq!(embed["color"], COLOR_PREPARING);
        assert_eq!(embed["author"]["name"], "MENYIAPKAN…");
        assert_eq!(embed["title"], "MENYIAPKAN LAGU…");
        assert_eq!(
            embed["description"],
            "`0:00  ●───────────────────────  --:--`\nMenyiapkan audio\n\nDiminta oleh <@123456789012345678>"
        );
        assert_eq!(disabled_flags(&view), vec![true, false, false, false]);
    }

    #[test]
    fn idle_disables_all_four() {
        let view = PanelView::default();
        assert_eq!(disabled_flags(&view), vec![true, true, true, true]);
        assert!(embed_json(&view).get("thumbnail").is_none());
    }

    #[test]
    fn next_lists_three_and_drops_blanks() {
        let view = PanelView {
            status: Status::Playing,
            next: vec![
                "Satu".to_string(),
                "   ".to_string(),
                "Dua".to_string(),
                "Tiga".to_string(),
                "Empat".to_string(),
            ],
            ..Default::default()
        };
        let embed = embed_json(&view);
        let field = &embed["fields"][0];
        assert_eq!(field["name"], "Berikutnya");
        assert_eq!(field["inline"], false);
        assert_eq!(field["value"], "1. Satu\n2. Dua\n3. Tiga");
    }

    #[test]
    fn title_and_next_collapse_whitespace() {
        let view = PanelView {
            status: Status::Playing,
            title: Some("  lagu\n\tbaru   ini ".to_string()),
            next: vec!["satu\n\tdua".to_string()],
            ..Default::default()
        };
        let embed = embed_json(&view);
        assert_eq!(embed["title"], "LAGU BARU INI");
        assert_eq!(embed["fields"][0]["value"], "1. satu dua");
    }

    #[test]
    fn thumbnail_requires_http() {
        let bad = PanelView {
            status: Status::Playing,
            thumbnail: Some("ftp://x".to_string()),
            ..Default::default()
        };
        assert!(embed_json(&bad).get("thumbnail").is_none());

        let good = PanelView {
            status: Status::Playing,
            thumbnail: Some(" https://x/cover.png ".to_string()),
            ..Default::default()
        };
        assert_eq!(
            embed_json(&good)["thumbnail"]["url"],
            "https://x/cover.png"
        );
    }
}
