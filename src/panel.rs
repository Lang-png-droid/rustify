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
const FILLED_CELL: char = '━';
const PLAYHEAD: char = '●';

const MAX_TITLE_CHARS: usize = 80;
pub(crate) const MAX_NEXT_ITEMS: usize = 5;
const MAX_NEXT_ITEM_CHARS: usize = 120;
const MAX_META_CHARS: usize = 80;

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
    pub album: Option<String>,
    pub source: Option<&'static str>,
    pub listeners: usize,
    pub queue_total: usize,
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

/// Weight map: author = small kicker, title = bold, timing line = plain
/// monospaced text, queue label = bold, queue items = plain. Discord gives the
/// author/title their weights natively; the description only bolds `Berikutnya`.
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

    // One timing line: the strip and its caption stay in the same group, and
    // track metadata is a thin suffix instead of a separate block.
    let mut description = format!(
        "`{}`\n{}",
        progress(view.position, view.duration),
        caption(view)
    );
    if let Some(meta) = format_metadata(
        view.requester,
        view.album.as_deref(),
        view.source,
        view.listeners,
        view.queue_total,
        view.looping,
    ) {
        description.push_str(" · ");
        description.push_str(&meta);
    }
    // A field would add Discord's own padding above and below; keeping the
    // queue in the description gives one consistent blank line per group.
    if let Some(list) = format_upcoming(&view.next) {
        description.push_str("\n\n**Berikutnya**\n");
        description.push_str(&list);
    }

    let mut embed = CreateEmbed::new()
        .author(CreateEmbedAuthor::new(kicker))
        .title(title)
        .description(description)
        .color(color)
        .footer(CreateEmbedFooter::new("Rustify"));

    // `image` spans the embed width (~400px) against ~80px for `thumbnail`.
    // A non-HTTP or malformed URL 400s the whole panel edit, so drop it instead.
    if let Some(url) = view.thumbnail.as_deref().and_then(valid_artwork_url) {
        embed = embed.image(url);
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

fn format_metadata(
    requester: Option<u64>,
    album: Option<&str>,
    source: Option<&str>,
    listeners: usize,
    queue_total: usize,
    looping: bool,
) -> Option<String> {
    let mut parts = Vec::with_capacity(6);
    for (label, raw) in [("Album", album), ("Source", source)] {
        if let Some(value) = raw.map(collapse_whitespace).filter(|s| !s.is_empty()) {
            parts.push(format!("{label}: {}", truncate_chars(&value, MAX_META_CHARS)));
        }
    }
    if let Some(id) = requester {
        parts.push(format!("Diminta oleh <@{id}>"));
    }
    if listeners > 0 {
        parts.push(format!(
            "{listeners} listener{}",
            if listeners == 1 { "" } else { "s" }
        ));
    }
    if queue_total > 0 {
        parts.push(format!("Queue: {queue_total}"));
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
        .map(|item| {
            format!("▸ {}", truncate_chars(&item, MAX_NEXT_ITEM_CHARS))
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

/// Dynamic 24-cell slider with m:ss timestamps.
///
/// The panel refreshes roughly every 10s; one cell of a 24-cell bar already
/// spans about that long on a 4-minute track, so sub-cell glyphs are not worth
/// the vertical-block artifacts they cause inside Discord's inline code.
pub fn progress(position: Duration, duration: Option<Duration>) -> String {
    let Some(dur) = duration.filter(|d| !d.is_zero()) else {
        let bar = format!("{PLAYHEAD}{}", " ".repeat(BAR_CELLS - 1));
        return format!("{}  {bar}  --:--", format_mmss(position));
    };

    let pos = position.min(dur);
    let fillable = BAR_CELLS - 1;
    let ratio = pos.as_secs_f64() / dur.as_secs_f64();
    let filled = (ratio * fillable as f64)
        .round()
        .clamp(0.0, fillable as f64) as usize;

    let mut bar = String::with_capacity(BAR_CELLS * 4);
    for _ in 0..filled {
        bar.push(FILLED_CELL);
    }
    bar.push(PLAYHEAD);
    // Empty cells stay blank: any track glyph reads as one uniform line at 14px.
    for _ in 0..(BAR_CELLS - filled - 1) {
        bar.push(' ');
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

fn valid_artwork_url(raw: &str) -> Option<&str> {
    let url = raw.trim();
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))?;
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    if host.is_empty() || url.chars().any(char::is_whitespace) {
        return None;
    }
    Some(url)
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
    let prefix: String = text.chars().take(max_chars - 1).collect();
    let mut out = prefix.trim_end().to_string();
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
        let (left, _) = rendered
            .rsplit_once("  ")
            .expect("progress string should end with two spaces and a timestamp");
        let (_, bar) = left
            .split_once("  ")
            .expect("progress string should start with a timestamp and two spaces");
        bar
    }

    fn count_cells(bar: &str) -> (usize, usize, usize) {
        let filled = bar.chars().filter(|&c| c == FILLED_CELL).count();
        let heads = bar.chars().filter(|&c| c == PLAYHEAD).count();
        let empty = bar.chars().filter(|&c| c == ' ').count();
        (filled, heads, empty)
    }

    fn assert_only_bar_glyphs(bar: &str) {
        assert!(
            bar.chars()
                .all(|c| matches!(c, FILLED_CELL | PLAYHEAD | ' ')),
            "bar must contain only filled cells, playhead, and spaces: {bar:?}"
        );
    }

    const LONG_SOURCE: &str = "SSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSSS";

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
        let (filled, heads, empty) = count_cells(bar);
        assert!(
            (7..=10).contains(&filled),
            "expected 7-10 filled cells at ~37%, got {filled} in {out:?}"
        );
        assert_only_bar_glyphs(bar);
        assert_eq!(heads, 1, "expected single playhead in {out:?}");
        assert_eq!(
            filled + heads + empty,
            BAR_CELLS,
            "expected total bar width {BAR_CELLS} in {out:?}"
        );
        assert!(out.contains("1:23"), "missing 1:23 in {out:?}");
        assert!(out.contains("3:45"), "missing 3:45 in {out:?}");
    }

    #[test]
    fn progress_unknown_duration_pins_playhead_at_start() {
        let out = progress(Duration::ZERO, None);
        assert_eq!(out, "0:00  ●                         --:--");
        let bar = extract_bar(&out);
        let (filled, heads, empty) = count_cells(bar);
        assert_eq!(heads, 1, "expected exactly one playhead in {out:?}");
        assert_eq!(bar.chars().next(), Some(PLAYHEAD), "head should lead {bar:?}");
        assert_eq!(filled, 0, "expected no filled cells in {out:?}");
        assert_eq!(empty, BAR_CELLS - 1, "expected 23 empty cells in {out:?}");
    }

    #[test]
    fn progress_clamps_position_past_duration() {
        let out = progress(Duration::from_secs(500), Some(Duration::from_secs(120)));
        let bar = extract_bar(&out);
        let (filled, heads, empty) = count_cells(bar);
        assert_eq!(
            filled,
            BAR_CELLS - 1,
            "expected full track before end playhead in {out:?}"
        );
        assert_eq!(heads, 1, "expected playhead at end in {out:?}");
        assert_eq!(empty, 0, "expected no remaining cells in {out:?}");
        assert_eq!(
            out.matches("2:00").count(),
            2,
            "expected clamped position and duration in {out:?}"
        );
    }

    #[test]
    fn progress_uses_whole_cells_and_one_playhead_after_fill() {
        let cases = [
            (Duration::ZERO, Some(Duration::from_secs(200))),
            (Duration::from_secs(92), Some(Duration::from_secs(184))),
            (Duration::from_secs(154), Some(Duration::from_secs(250))),
            (Duration::from_secs(500), Some(Duration::from_secs(120))),
            (Duration::ZERO, None),
        ];

        for (pos, dur) in cases {
            let out = progress(pos, dur);
            let bar = extract_bar(&out);
            let (filled, heads, empty) = count_cells(bar);
            let head_idx = bar
                .chars()
                .position(|c| c == PLAYHEAD)
                .expect("playhead should exist");

            assert_only_bar_glyphs(bar);
            assert_eq!(heads, 1, "expected single playhead in {out:?}");
            assert_eq!(
                filled + heads + empty,
                BAR_CELLS,
                "expected {BAR_CELLS} cells in {out:?}"
            );
            assert_eq!(
                head_idx, filled,
                "playhead index {head_idx} should equal filled cells {filled} in {bar:?}"
            );
        }
    }

    #[test]
    fn progress_example_0_37_of_4_17_matches_panel_screenshot() {
        assert_eq!(
            progress(Duration::from_secs(37), Some(Duration::from_secs(257))),
            "0:37  ━━━●                      4:17"
        );
    }

    #[test]
    fn progress_example_2_34_of_4_10() {
        assert_eq!(
            progress(Duration::from_secs(154), Some(Duration::from_secs(250))),
            "2:34  ━━━━━━━━━━━━━━●           4:10"
        );
        assert_eq!(
            progress(Duration::from_secs(95), Some(Duration::from_secs(250))),
            "1:35  ━━━━━━━━━●                4:10"
        );
    }

    #[test]
    fn progress_right_timestamp_stays_in_one_column() {
        let dur = Some(Duration::from_secs(250));
        let samples = [
            progress(Duration::ZERO, dur),
            progress(Duration::from_secs(37), dur),
            progress(Duration::from_secs(154), dur),
            progress(Duration::from_secs(249), dur),
        ];
        let widths: Vec<usize> = samples.iter().map(|out| out.chars().count()).collect();

        assert!(
            widths.windows(2).all(|pair| pair[0] == pair[1]),
            "right timestamp moved: widths {widths:?} in {samples:?}"
        );
        for out in &samples {
            assert!(
                out.ends_with("  4:10"),
                "right timestamp column changed in {out:?}"
            );
        }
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
            embed.get("thumbnail").is_none(),
            "idle must not carry a thumbnail: {embed}"
        );
        assert!(
            embed.get("image").is_none(),
            "idle must not carry artwork: {embed}"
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
        assert!(
            !title.ends_with(" …"),
            "truncated title should not leave trailing space before ellipsis: {title:?}"
        );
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
            "`2:34  ━━━━━━━━━━━━━━●           4:10`\nSisa 1:36 · Diminta oleh <@123456789012345678> · Loop aktif"
        );
        assert_eq!(embed["footer"]["text"], "Rustify");
    }

    #[test]
    fn caption_includes_album_source_listener_and_queue_metadata() {
        let view = PanelView {
            status: Status::Playing,
            duration: Some(Duration::from_secs(250)),
            album: Some("  Album\nName  ".to_string()),
            source: Some("YouTube Music"),
            listeners: 2,
            queue_total: 4,
            ..Default::default()
        };
        let description = embed_json(&view)["description"]
            .as_str()
            .expect("description")
            .to_string();
        assert_eq!(
            description.lines().nth(1),
            Some("Sisa 4:10 · Album: Album Name · Source: YouTube Music · 2 listeners · Queue: 4")
        );
    }

    #[test]
    fn caption_truncates_long_album_and_source() {
        let view = PanelView {
            status: Status::Playing,
            title: Some("NIKI — LOWKEY".to_string()),
            requester: Some(123456789012345678),
            duration: Some(Duration::from_secs(250)),
            album: Some("A".repeat(200)),
            source: Some(LONG_SOURCE),
            ..Default::default()
        };
        let description = embed_json(&view)["description"]
            .as_str()
            .expect("description")
            .to_string();
        assert!(
            !description.contains(&"A".repeat(100)),
            "album not truncated in {description:?}"
        );
        assert!(
            !description.contains(&"S".repeat(100)),
            "source not truncated in {description:?}"
        );
        assert!(
            description.contains('…'),
            "expected ellipsis in {description:?}"
        );
    }

    #[test]
    fn playing_queue_is_appended_with_bold_label() {
        let mut view = playing_view();
        view.next = vec![
            "Hindia — Evaluasi".to_string(),
            "Tulus — Hati-Hati di Jalan".to_string(),
        ];
        let embed = embed_json(&view);
        assert!(
            embed.get("fields").is_none(),
            "Berikutnya must stay inside the description: {embed}"
        );
        assert_eq!(
            embed["description"],
            "`2:34  ━━━━━━━━━━━━━━●           4:10`\nSisa 1:36 · Diminta oleh <@123456789012345678> · Loop aktif\n\n**Berikutnya**\n▸ Hindia — Evaluasi\n▸ Tulus — Hati-Hati di Jalan"
        );
    }

    #[test]
    fn caption_and_metadata_stay_on_one_line_in_order() {
        let cases = [
            (Some(123456789012345678), true, "Sisa 1:36 · Diminta oleh <@123456789012345678> · Loop aktif"),
            (Some(123456789012345678), false, "Sisa 1:36 · Diminta oleh <@123456789012345678>"),
            (None, true, "Sisa 1:36 · Loop aktif"),
            (None, false, "Sisa 1:36"),
        ];

        for (requester, looping, expected) in cases {
            let view = PanelView {
                status: Status::Playing,
                position: Duration::from_secs(154),
                duration: Some(Duration::from_secs(250)),
                requester,
                looping,
                ..Default::default()
            };
            let embed = embed_json(&view);
            let description = embed["description"].as_str().expect("description");
            assert_eq!(
                description.lines().nth(1),
                Some(expected),
                "caption/metadata line mismatch in {description:?}"
            );
            assert_eq!(
                description.lines().count(),
                2,
                "caption/metadata must not wrap to a new line: {description:?}"
            );
        }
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
            "`0:00  ●                         --:--`\nMenyiapkan audio · Diminta oleh <@123456789012345678>"
        );
        assert_eq!(disabled_flags(&view), vec![true, false, false, false]);
    }

    #[test]
    fn idle_disables_all_four() {
        let view = PanelView::default();
        assert_eq!(disabled_flags(&view), vec![true, true, true, true]);
        let embed = embed_json(&view);
        assert!(embed.get("thumbnail").is_none());
        assert!(embed.get("image").is_none());
    }

    #[test]
    fn next_lists_up_to_five_and_drops_blanks() {
        let view = PanelView {
            status: Status::Playing,
            next: vec![
                "Satu".to_string(),
                "   ".to_string(),
                "Dua".to_string(),
                "Tiga".to_string(),
                "Empat".to_string(),
                "Lima".to_string(),
                "Enam".to_string(),
            ],
            ..Default::default()
        };
        let embed = embed_json(&view);
        assert!(
            embed.get("fields").is_none(),
            "Berikutnya must not use an embed field: {embed}"
        );
        assert_eq!(
            embed["description"],
            "`0:00  ●                         --:--`\nDurasi belum diketahui\n\n**Berikutnya**\n▸ Satu\n▸ Dua\n▸ Tiga\n▸ Empat\n▸ Lima"
        );
    }

    #[test]
    fn hundred_item_queue_keeps_description_under_discord_limit() {
        // Worst case per state change: every optional metadata slot filled at
        // its cap, a full 100-track queue, and every listed title at the
        // per-item cap. A description built from these inputs must stay well
        // under Discord's 4096-char description limit.
        let view = PanelView {
            status: Status::Playing,
            requester: Some(u64::MAX),
            album: Some("a".repeat(MAX_META_CHARS)),
            source: Some(LONG_SOURCE),
            listeners: 1000,
            queue_total: 100,
            looping: true,
            next: (0..100)
                .map(|index| format!("Track {index} {}", "x".repeat(150)))
                .collect(),
            ..Default::default()
        };
        let embed = embed_json(&view);
        let description = embed["description"].as_str().expect("description");
        assert!(
            description.chars().count() < 4096,
            "description overflowed Discord's limit: {} chars",
            description.chars().count()
        );
        assert!(description.contains("Queue: 100"));
        assert_eq!(description.matches("▸ ").count(), MAX_NEXT_ITEMS);
        assert!(description.contains('…'), "expected truncation: {description:?}");
        for line in description.lines().filter(|line| line.starts_with("▸ ")) {
            assert!(
                line.chars().count() <= MAX_NEXT_ITEM_CHARS + "▸ ".len(),
                "queue line exceeded its cap: {line:?}"
            );
        }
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
        assert_eq!(
            embed["description"],
            "`0:00  ●                         --:--`\nDurasi belum diketahui\n\n**Berikutnya**\n▸ satu dua"
        );
    }

    #[test]
    fn render_never_sets_embed_fields_for_any_status() {
        let mut queued = playing_view();
        queued.next = vec!["Satu".to_string()];

        let views = [
            PanelView::default(),
            PanelView {
                status: Status::Preparing,
                next: vec!["Satu".to_string()],
                ..Default::default()
            },
            playing_view(),
            queued,
            PanelView {
                status: Status::Paused,
                next: vec!["Satu".to_string()],
                ..Default::default()
            },
        ];

        for view in views {
            let embed = embed_json(&view);
            assert!(
                embed.get("fields").is_none(),
                "unexpected embed field for {:?}: {embed}",
                view.status
            );
        }
    }

    #[test]
    fn artwork_uses_http_image_and_never_thumbnail() {
        let invalid = [
            "",
            "   ",
            "ftp://x",
            "data:image/png;base64,abc",
            "javascript:alert(1)",
            "https://",
            "https:///path.png",
            "https://x/cover with space.png",
        ];
        for raw in invalid {
            let bad = PanelView {
                status: Status::Playing,
                thumbnail: Some(raw.to_string()),
                ..Default::default()
            };
            let bad_embed = embed_json(&bad);
            assert!(
                bad_embed.get("image").is_none(),
                "invalid url {raw:?} must be dropped: {bad_embed}"
            );
            assert!(bad_embed.get("thumbnail").is_none());
        }

        for (raw, expected) in [
            ("http://x/cover.jpg", "http://x/cover.jpg"),
            (" https://x/cover.png ", "https://x/cover.png"),
        ] {
            let good = PanelView {
                status: Status::Playing,
                thumbnail: Some(raw.to_string()),
                ..Default::default()
            };
            let good_embed = embed_json(&good);
            assert_eq!(good_embed["image"]["url"], expected);
            assert!(
                good_embed.get("thumbnail").is_none(),
                "thumbnail must never be set alongside image: {good_embed}"
            );
        }
    }

    #[test]
    fn queue_items_truncate_at_120_chars_without_trailing_space() {
        let long_item = "Artist Name — Song Title ".repeat(10);
        let view = PanelView {
            status: Status::Playing,
            next: vec![long_item],
            ..Default::default()
        };
        let embed = embed_json(&view);
        let description = embed["description"].as_str().expect("description");
        let line = description.lines().last().expect("queue line");
        let item = line.strip_prefix("▸ ").expect("queue prefix");
        assert!(
            item.chars().count() <= MAX_NEXT_ITEM_CHARS,
            "queue item exceeded {MAX_NEXT_ITEM_CHARS} chars: {item:?}"
        );
        assert!(item.ends_with('…'), "expected ellipsis in {item:?}");
        assert!(
            !item.ends_with(" …"),
            "truncated queue item should not leave trailing space before ellipsis: {item:?}"
        );
    }

    #[test]
    fn embed_bar_has_24_cells_and_one_playhead() {
        let embed = embed_json(&playing_view());
        let description = embed["description"].as_str().expect("description");
        let bar = extract_bar(
            description
                .lines()
                .next()
                .expect("timing line")
                .trim_matches('`'),
        );
        let (filled, heads, empty) = count_cells(bar);
        assert_only_bar_glyphs(bar);
        assert!(description
            .lines()
            .next()
            .expect("timing line")
            .trim_end_matches('`')
            .ends_with("  4:10"));
        assert_eq!(heads, 1, "expected one playhead in {bar:?}");
        assert_eq!(
            filled + heads + empty,
            BAR_CELLS,
            "expected 24 cells in {bar:?}"
        );
    }

    #[test]
    fn frozen_strings_hold_across_all_states() {
        let idle = embed_json(&PanelView::default());
        assert_eq!(idle["author"]["name"], "IDLE");
        assert_eq!(idle["title"], "ANTREAN KOSONG");
        assert_eq!(idle["description"], "Jalankan /play untuk memutar lagu.");
        assert_eq!(idle["footer"]["text"], "Rustify");

        let preparing = embed_json(&PanelView {
            status: Status::Preparing,
            ..Default::default()
        });
        assert_eq!(preparing["author"]["name"], "MENYIAPKAN…");
        assert_eq!(preparing["title"], "MENYIAPKAN LAGU…");
        assert!(preparing["description"]
            .as_str()
            .expect("description")
            .contains("Menyiapkan audio"));

        let no_duration = embed_json(&PanelView {
            status: Status::Playing,
            ..Default::default()
        });
        assert_eq!(no_duration["title"], "TANPA JUDUL");
        assert!(no_duration["description"]
            .as_str()
            .expect("description")
            .contains("Durasi belum diketahui"));

        let paused = PanelView {
            status: Status::Paused,
            ..Default::default()
        };
        assert_eq!(embed_json(&paused)["author"]["name"], "DIJEDA");
        assert_eq!(buttons(&paused)[0]["label"], "Lanjut");

        let plain = PanelView {
            looping: false,
            ..playing_view()
        };
        let labels: Vec<String> = buttons(&plain)
            .iter()
            .map(|b| b["label"].as_str().expect("label").to_string())
            .collect();
        assert_eq!(labels, ["Jeda", "Lewati", "Loop", "Acak"]);

        let looping = PanelView {
            looping: true,
            ..playing_view()
        };
        let looping_labels: Vec<String> = buttons(&looping)
            .iter()
            .map(|b| b["label"].as_str().expect("label").to_string())
            .collect();
        assert_eq!(looping_labels, ["Jeda", "Lewati", "Loop aktif", "Acak"]);

        let description = embed_json(&playing_view())["description"]
            .as_str()
            .expect("description")
            .to_string();
        assert!(description.contains("Sisa "));
        assert!(description.contains("Diminta oleh "));
        assert!(description.contains("Loop aktif"));
    }

    #[test]
    fn weight_hierarchy_bolds_only_the_queue_label() {
        let mut view = playing_view();
        view.next = vec!["Hindia — Evaluasi".to_string()];
        let embed = embed_json(&view);
        let title = embed["title"].as_str().expect("title");
        let kicker = embed["author"]["name"].as_str().expect("kicker");
        assert!(!title.contains('*'), "title weight is native: {title:?}");
        assert!(!kicker.contains('*'), "kicker weight is native: {kicker:?}");

        let description = embed["description"].as_str().expect("description");
        assert!(
            description.matches("**").count() == 2
                && description.contains("**Berikutnya**"),
            "only the queue label should be bold: {description:?}"
        );
        let timing_line = description.lines().next().expect("timing line");
        assert!(
            timing_line.starts_with('`') && timing_line.ends_with('`'),
            "timing line stays plain monospace: {timing_line:?}"
        );
        let item = description.lines().last().expect("queue item");
        assert!(!item.contains('*'), "queue items stay plain: {item:?}");
    }
}
