//! `/radio` suggestion backends: Pollinations first, then optional HF Spaces.
//!
//! Pollinations needs no token and no dependency: a plain OpenAI-compatible
//! POST whose `choices[0].message.content` holds the JSON array. Spaces stay
//! as an optional fallback configured through `HF_SPACE`.

use std::time::Duration;

use reqwest::{Client, StatusCode};
use serde_json::{Value, json};

use crate::config::Config;

const POLLINATIONS: &str = "https://text.pollinations.ai/openai";
const POLLINATIONS_TIMEOUT: Duration = Duration::from_secs(30);
const TIMEOUT: Duration = Duration::from_secs(120);
/// Hard cap before the caller's own `count` is applied.
const MAX_SUGGESTIONS: usize = 10;

const SYSTEM_PROMPT: &str = "You are a music radio programmer. Suggest real released Indonesian or international songs that follow the seed smoothly in genre, era, and energy. Do not repeat the seed. Return only a JSON array of objects with artist and title fields, with no prose.";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SuggestedSong {
    pub artist: String,
    pub title: String,
}

/// Asks the free AI for `count` songs that follow `seed`.
///
/// Layers, in order: Pollinations, then each configured Space, then an error.
/// The first non-empty answer wins, so one dead backend never takes `/radio`
/// down.
pub async fn suggest(
    http: &Client,
    config: &Config,
    seed: &str,
    count: usize,
) -> Result<Vec<SuggestedSong>, String> {
    let prompt = format!("{SYSTEM_PROMPT}\nSeed song: {seed}\nSuggest exactly {count} songs.");
    let mut quota_error: Option<String> = None;
    let mut last_error: Option<String> = match pollinations(http, &prompt, count).await {
        Ok(songs) if !songs.is_empty() => return Ok(songs),
        Ok(_) => Some("AI gratis tidak mengembalikan saran lagu.".to_string()),
        Err(PollinationsError::Quota) => {
            quota_error = Some("Batas gratis AI tercapai. Coba lagi nanti.".to_string());
            None
        }
        Err(PollinationsError::Message(error)) => Some(error),
    };
    for space in space_chain(config) {
        match suggest_from(http, space, &prompt, count).await {
            Ok(songs) if !songs.is_empty() => return Ok(songs),
            // A Space failure is less specific than a spent free quota, so it
            // never replaces it.
            Ok(_) if quota_error.is_none() => {
                last_error = Some("Space musik tidak mengembalikan saran lagu.".to_string());
            }
            Err(error) if quota_error.is_none() => last_error = Some(error),
            _ => {}
        }
    }
    Err(final_error(quota_error, last_error))
}

/// The real reason reaches the user, and a spent free quota outranks whatever
/// the fallback Spaces said: it is the most specific, actionable cause.
fn final_error(quota_error: Option<String>, last_error: Option<String>) -> String {
    quota_error
        .or(last_error)
        .unwrap_or_else(|| "AI musik tidak tersedia. Coba lagi nanti.".to_string())
}

/// Why a Pollinations call failed. `Quota` is separated from the rest so the
/// caller can keep it as the primary reason without matching on message text.
enum PollinationsError {
    Quota,
    Message(String),
}

/// Spaces to try, in order. Invalid entries are skipped; with no valid entry
/// the chain is empty and `/radio` relies on Pollinations alone.
fn space_chain(config: &Config) -> Vec<&str> {
    config
        .hf_space
        .split(',')
        .map(str::trim)
        .filter(|space| valid_space_name(space))
        .collect()
}

async fn pollinations(
    http: &Client,
    prompt: &str,
    count: usize,
) -> Result<Vec<SuggestedSong>, PollinationsError> {
    let body = json!({
        "model": "openai",
        "messages": [{ "role": "user", "content": prompt }],
    });
    let raw = tokio::time::timeout(POLLINATIONS_TIMEOUT, async {
        let response = http
            .post(POLLINATIONS)
            .header("Content-Type", "application/json")
            .body(body.to_string())
            .send()
            .await
            .map_err(|_| {
                PollinationsError::Message("Gagal menghubungi AI gratis.".to_string())
            })?;
        if let Some(error) = pollinations_error(response.status()) {
            return Err(error);
        }
        response.text().await.map_err(|_| {
            PollinationsError::Message("AI gratis memberi jawaban yang tidak valid.".to_string())
        })
    })
    .await
    .map_err(|_| {
        PollinationsError::Message("AI gratis terlalu lama merespons. Coba lagi.".to_string())
    })??;

    let content = chat_content(&raw).ok_or_else(|| {
        PollinationsError::Message("AI gratis memberi jawaban yang tidak valid.".to_string())
    })?;
    let mut songs = parse_suggestions(&content).map_err(PollinationsError::Message)?;
    songs.truncate(count);
    Ok(songs)
}

/// Status mapping for Pollinations. Its free limit is `402 FREE_LIMIT`, not
/// `429`, so `429` must keep falling through to the generic rejection.
fn pollinations_error(status: StatusCode) -> Option<PollinationsError> {
    if status == StatusCode::PAYMENT_REQUIRED {
        return Some(PollinationsError::Quota);
    }
    if status.is_server_error() {
        return Some(PollinationsError::Message(
            "AI gratis sedang bermasalah. Coba lagi nanti.".to_string(),
        ));
    }
    if !status.is_success() {
        return Some(PollinationsError::Message(
            "AI gratis menolak permintaan.".to_string(),
        ));
    }
    None
}

/// `choices[0].message.content` from an OpenAI-compatible reply.
fn chat_content(raw: &str) -> Option<String> {
    serde_json::from_str::<Value>(raw)
        .ok()?
        .get("choices")?
        .get(0)?
        .get("message")?
        .get("content")?
        .as_str()
        .map(str::to_string)
}

async fn suggest_from(
    http: &Client,
    space: &str,
    prompt: &str,
    count: usize,
) -> Result<Vec<SuggestedSong>, String> {
    let endpoint = space_endpoint(space);
    let body = json!({ "data": [prompt, []] });
    let content = tokio::time::timeout(TIMEOUT, async {
        let response = http
            .post(&endpoint)
            .header("Content-Type", "application/json")
            .body(body.to_string())
            .send()
            .await
            .map_err(|_| "Gagal menghubungi Space musik.".to_string())?;
        ensure_success(response.status())?;
        let event_body = response
            .text()
            .await
            .map_err(|_| "Space musik memberi jawaban yang tidak valid.".to_string())?;
        let event: Value = serde_json::from_str(&event_body)
            .map_err(|_| "Space musik memberi jawaban yang tidak valid.".to_string())?;
        let event_id = event
            .get("event_id")
            .and_then(Value::as_str)
            .filter(|id| !id.is_empty())
            .ok_or_else(|| "Space musik tidak memberi ID jawaban.".to_string())?;

        let response = http
            .get(format!("{endpoint}/{event_id}"))
            .send()
            .await
            .map_err(|_| "Gagal membaca jawaban Space musik.".to_string())?;
        ensure_success(response.status())?;
        let mut stream = response;
        let mut sse = Vec::new();
        while let Some(chunk) = stream
            .chunk()
            .await
            .map_err(|_| "Gagal membaca jawaban Space musik.".to_string())?
        {
            sse.extend_from_slice(&chunk);
            if let Ok(text) = std::str::from_utf8(&sse)
                && let Some(content) = complete_event_content(text)
            {
                return Ok(content);
            }
        }
        if let Some(content) = complete_event_content(&String::from_utf8_lossy(&sse)) {
            return Ok(content);
        }
        Err("Space musik tidak mengirim jawaban lengkap.".to_string())
    })
    .await
    .map_err(|_| "Space musik terlalu lama merespons. Coba lagi.".to_string())??;
    let mut songs = parse_suggestions(&content)?;
    songs.truncate(count);
    Ok(songs)
}

fn ensure_success(status: StatusCode) -> Result<(), String> {
    if status == StatusCode::TOO_MANY_REQUESTS {
        return Err("Space musik sedang sibuk. Coba lagi sebentar.".to_string());
    }
    if status.is_server_error() {
        return Err("Space musik sedang bermasalah. Coba lagi nanti.".to_string());
    }
    if !status.is_success() {
        return Err("Space musik menolak permintaan.".to_string());
    }
    Ok(())
}

fn valid_space_name(space: &str) -> bool {
    let mut parts = space.split('/');
    let Some(owner) = parts.next() else {
        return false;
    };
    let Some(name) = parts.next() else {
        return false;
    };
    let valid_part = |part: &str| {
        !part.is_empty()
            && part
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
    };
    parts.next().is_none() && valid_part(owner) && valid_part(name)
}

fn space_endpoint(space: &str) -> String {
    format!(
        "https://{}.hf.space/gradio_api/call/chat_function",
        space.replace('/', "-")
    )
}

fn complete_event_content(sse: &str) -> Option<String> {
    let mut event = "";
    let mut data = Vec::new();
    for line in sse.lines().map(|line| line.trim_end_matches('\r')) {
        if line.is_empty() {
            if event == "complete" {
                return parse_gradio_data(&data.join("\n"));
            }
            event = "";
            data.clear();
        } else if let Some(value) = line.strip_prefix("event:") {
            event = value.trim();
        } else if event == "complete"
            && let Some(value) = line.strip_prefix("data:")
        {
            data.push(value.trim_start().to_string());
        }
    }
    (event == "complete")
        .then(|| parse_gradio_data(&data.join("\n")))
        .flatten()
}

fn parse_gradio_data(raw: &str) -> Option<String> {
    serde_json::from_str::<Value>(raw)
        .ok()?
        .as_array()?
        .first()?
        .as_str()
        .map(str::to_string)
}

fn title_without_artist_prefix<'a>(artist: &str, title: &'a str) -> &'a str {
    let Some((prefix, remainder)) = title.split_once(" - ") else {
        return title;
    };
    if prefix.trim().eq_ignore_ascii_case(artist.trim()) {
        remainder.trim()
    } else {
        title.trim()
    }
}

/// Reads a JSON array out of a bare, fenced, or prose-wrapped model reply.
///
/// Entries with an empty artist or title are dropped, repeats are collapsed
/// case-insensitively, and the result is capped at [`MAX_SUGGESTIONS`].
pub fn parse_suggestions(raw: &str) -> Result<Vec<SuggestedSong>, String> {
    let items = extract_array(raw).ok_or("Model tidak mengembalikan daftar lagu.")?;
    let mut songs: Vec<SuggestedSong> = Vec::new();
    for item in items {
        let artist = item
            .get("artist")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        let title = item
            .get("title")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        if artist.is_empty() || title.is_empty() {
            continue;
        }
        let title = title_without_artist_prefix(artist, title);
        if songs.iter().any(|song| {
            song.artist.eq_ignore_ascii_case(artist) && song.title.eq_ignore_ascii_case(title)
        }) {
            continue;
        }
        songs.push(SuggestedSong {
            artist: artist.to_string(),
            title: title.to_string(),
        });
        if songs.len() == MAX_SUGGESTIONS {
            break;
        }
    }
    Ok(songs)
}

fn extract_array(raw: &str) -> Option<Vec<Value>> {
    let trimmed = raw.trim();
    if let Ok(Value::Array(items)) = serde_json::from_str::<Value>(trimmed) {
        return Some(items);
    }
    let bytes = trimmed.as_bytes();
    for start in 0..bytes.len() {
        if bytes[start] != b'[' {
            continue;
        }
        let mut depth = 0usize;
        let mut in_string = false;
        let mut escaped = false;
        for (offset, byte) in bytes.iter().copied().enumerate().skip(start) {
            if in_string {
                if escaped {
                    escaped = false;
                } else if byte == b'\\' {
                    escaped = true;
                } else if byte == b'"' {
                    in_string = false;
                }
                continue;
            }
            match byte {
                b'"' => in_string = true,
                b'[' => depth += 1,
                b']' => {
                    depth -= 1;
                    if depth == 0 {
                        if let Ok(Value::Array(items)) =
                            serde_json::from_str(trimmed.get(start..=offset)?)
                        {
                            return Some(items);
                        }
                        break;
                    }
                }
                _ => {}
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_bare_json_array() {
        let songs = parse_suggestions(
            r#"[{"artist":"Radiohead","title":"Karma Police"},{"artist":"Portishead","title":"Roads"}]"#,
        )
        .unwrap();
        assert_eq!(
            songs,
            vec![
                SuggestedSong {
                    artist: "Radiohead".to_string(),
                    title: "Karma Police".to_string(),
                },
                SuggestedSong {
                    artist: "Portishead".to_string(),
                    title: "Roads".to_string(),
                },
            ]
        );
    }

    #[test]
    fn parses_fenced_and_prose() {
        let fenced = "```json\n[{\"artist\":\"Blur\",\"title\":\"Coffee & TV\"}]\n```";
        assert_eq!(parse_suggestions(fenced).unwrap().len(), 1);

        let prose = "Here are some songs:\n[{\"artist\":\"Blur\",\"title\":\"Song 2\"}]\nEnjoy!";
        let songs = parse_suggestions(prose).unwrap();
        assert_eq!(songs.len(), 1);
        assert_eq!(songs[0].title, "Song 2");
    }

    #[test]
    fn reads_first_of_two_fenced_arrays() {
        let reply = "```json\n[{\"artist\":\"A\",\"title\":\"One\"}]\n```\n```json\n[{\"artist\":\"B\",\"title\":\"Two\"}]\n```";
        let songs = parse_suggestions(reply).unwrap();
        assert_eq!(songs.len(), 1);
        assert_eq!(songs[0].artist, "A");
    }

    #[test]
    fn removes_repeated_artist_prefix_from_title() {
        let songs =
            parse_suggestions(r#"[{"artist":"Slowdive","title":"Slowdive - Alison"}]"#).unwrap();
        assert_eq!(songs[0].title, "Alison");
    }

    #[test]
    fn parses_gradio_complete_sse_event() {
        let sse = r#"event: complete
data: ["```json\n[{\"artist\":\"Maliq & D'Essentials\",\"title\":\"Untitled\"},{\"artist\":\"The Beatles\",\"title\":\"Here Comes the Sun\"}]\n```"]

"#;
        let content = complete_event_content(sse).unwrap();
        let songs = parse_suggestions(&content).unwrap();
        assert_eq!(songs.len(), 2);
        assert_eq!(songs[0].artist, "Maliq & D'Essentials");
    }

    #[test]
    fn parses_live_space_sse_payload_before_catalogue_filtering() {
        let sse = r#"event: complete
data: ["\n\n[{\"title\":\"Slowdive - Alison\",\"artist\":\"Slowdive\"},{\"title\":\"Sine - The Cure\",\"artist\":\"The Cure\"},{\"title\":\"The Sound of Silence - Nirvana\",\"artist\":\"Nirvana\"}]",null]

"#;
        let content = complete_event_content(sse).unwrap();
        assert_eq!(parse_suggestions(&content).unwrap().len(), 3);
    }

    #[test]
    fn converts_space_slug_to_public_hostname() {
        assert_eq!(
            space_endpoint("shampi/qwen-uncensored-chat"),
            "https://shampi-qwen-uncensored-chat.hf.space/gradio_api/call/chat_function"
        );
    }

    #[test]
    fn rejects_malformed_json() {
        assert!(parse_suggestions("not json at all").is_err());
        assert!(parse_suggestions("").is_err());
        assert!(parse_suggestions("[{\"artist\":]").is_err());
    }

    #[test]
    fn trims_and_drops_empty_fields() {
        let songs = parse_suggestions(
            r#"[{"artist":"  Air  ","title":"  Sexy Boy  "},{"artist":"","title":"Ghost"},{"artist":"Air","title":"  "}]"#,
        )
        .unwrap();
        assert_eq!(
            songs,
            vec![SuggestedSong {
                artist: "Air".to_string(),
                title: "Sexy Boy".to_string(),
            }]
        );
    }

    #[test]
    fn dedupes_case_insensitively() {
        let songs = parse_suggestions(
            r#"[{"artist":"AIR","title":"Sexy Boy"},{"artist":"air","title":"sexy boy"},{"artist":"Air","title":"Kelly Watch the Stars"}]"#,
        )
        .unwrap();
        assert_eq!(songs.len(), 2);
        assert_eq!(songs[0].title, "Sexy Boy");
    }

    fn config() -> Config {
        Config {
            token: String::new(),
            guild_id: None,
            dj_role_id: None,
            ytdlp_cookies: None,
            hf_space: String::new(),
        }
    }

    #[test]
    fn parses_space_chain_from_commas() {
        let mut config = config();
        config.hf_space = "a/b, c/d".to_string();
        assert_eq!(space_chain(&config), vec!["a/b", "c/d"]);
    }

    #[test]
    fn skips_invalid_space_entries() {
        let mut config = config();
        config.hf_space = "a/b, https://nope.example/x, , c/d".to_string();
        assert_eq!(space_chain(&config), vec!["a/b", "c/d"]);
    }

    #[test]
    fn empty_chain_when_no_valid_space() {
        let mut config = config();
        config.hf_space = String::new();
        assert!(space_chain(&config).is_empty());

        config.hf_space = "not a space".to_string();
        assert!(space_chain(&config).is_empty());

        config.hf_space = " , ".to_string();
        assert!(space_chain(&config).is_empty());
    }

    #[test]
    fn pollinations_reply_parses_to_suggestions() {
        // Shape of a real `text.pollinations.ai/openai` reply: the array sits
        // fenced inside `choices[0].message.content`.
        let raw = r#"{"id":"chatcmpl-1","object":"chat.completion",
            "model":"openai","choices":[{"index":0,"finish_reason":"stop",
            "message":{"role":"assistant","content":"```json\n[{\"artist\":\"Lush\",\"title\":\"Sweetness and Light\"},{\"artist\":\"Ride\",\"title\":\"Vapour Trail\"}]\n```"}}]}"#;
        let content = chat_content(raw).unwrap();
        let songs = parse_suggestions(&content).unwrap();
        assert_eq!(songs.len(), 2);
        assert_eq!(songs[0].artist, "Lush");
        assert_eq!(songs[1].title, "Vapour Trail");
        assert!(chat_content("{}").is_none());
        assert!(chat_content("<html>400</html>").is_none());
    }

    #[test]
    fn pollinations_payment_required_is_the_free_limit() {
        assert!(matches!(
            pollinations_error(StatusCode::PAYMENT_REQUIRED),
            Some(PollinationsError::Quota)
        ));
        assert_eq!(
            pollinations_message(StatusCode::INTERNAL_SERVER_ERROR).unwrap(),
            "AI gratis sedang bermasalah. Coba lagi nanti."
        );
        // The free limit is 402, so 429 stays a generic rejection.
        assert_eq!(
            pollinations_message(StatusCode::TOO_MANY_REQUESTS).unwrap(),
            "AI gratis menolak permintaan."
        );
        assert!(pollinations_error(StatusCode::OK).is_none());
    }

    fn pollinations_message(status: StatusCode) -> Option<String> {
        match pollinations_error(status) {
            Some(PollinationsError::Message(message)) => Some(message),
            _ => None,
        }
    }

    #[test]
    fn quota_outranks_a_later_space_failure() {
        assert_eq!(
            final_error(
                Some("Batas gratis AI tercapai. Coba lagi nanti.".to_string()),
                Some("Space musik menolak permintaan.".to_string()),
            ),
            "Batas gratis AI tercapai. Coba lagi nanti."
        );
    }

    #[test]
    fn keeps_the_real_failure_reason() {
        assert_eq!(
            final_error(None, Some("Space musik menolak permintaan.".to_string())),
            "Space musik menolak permintaan."
        );
        assert_eq!(final_error(None, None), "AI musik tidak tersedia. Coba lagi nanti.");
    }

    #[test]
    fn caps_at_maximum() {
        let items: Vec<String> = (0..MAX_SUGGESTIONS + 5)
            .map(|i| format!(r#"{{"artist":"A{i}","title":"T{i}"}}"#))
            .collect();
        let raw = format!("[{}]", items.join(","));
        assert_eq!(parse_suggestions(&raw).unwrap().len(), MAX_SUGGESTIONS);
    }

    /// End-to-end `/radio` path against live Pollinations, Apple Music,
    /// Deezer, and yt-dlp. Needs network plus `yt-dlp` on `PATH`, so it stays
    /// out of the normal run:
    /// `cargo test --bin rustify radio_pipeline_live -- --ignored --nocapture`
    #[tokio::test]
    #[ignore = "hits Pollinations, Apple/Deezer, and yt-dlp"]
    async fn radio_pipeline_live() {
        use std::time::Instant;

        use crate::{catalog, config::Config};

        // Same client shape as `Shared::new`, so `suggest`'s own budgets are
        // the only deadlines.
        let http = Client::new();
        // Literal config: no env, no token, no Space, so the test never needs
        // Discord and exercises Pollinations alone.
        let config = Config {
            token: String::new(),
            guild_id: None,
            dj_role_id: None,
            ytdlp_cookies: None,
            hf_space: String::new(),
        };

        let started = Instant::now();
        let suggestions = suggest(&http, &config, "Slowdive - Alison", 3)
            .await
            .expect("suggest");
        assert!(!suggestions.is_empty(), "no suggestions");
        println!(
            "saran: {} ({} ms)",
            suggestions.len(),
            started.elapsed().as_millis()
        );

        // `Shared::ytdl_args` lives behind a `Shared` that needs a Discord
        // config; the flags it adds only tune extraction, so the empty set is
        // enough to prove the resolve path works.
        let ytdl_args = Vec::<String>::new();
        for song in &suggestions {
            let raw = format!("{} - {}", song.artist, song.title);
            let known = catalog::is_known_song(&http, &song.artist, &song.title).await;
            let resolved = if known {
                match catalog::resolve_query(&http, &ytdl_args, &raw).await {
                    Ok(track) => {
                        assert!(!track.url.is_empty(), "empty URL for {raw}");
                        format!("{} <{}>", track.title, track.url)
                    }
                    Err(error) => format!("GAGAL: {error}"),
                }
            } else {
                "dilewati".to_string()
            };
            println!("{raw} | dikenal: {known} | resolve: {resolved}");
        }
        println!("total: {} ms", started.elapsed().as_millis());
    }
}
