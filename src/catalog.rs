use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use reqwest::{Client, Url};
use songbird::input::YoutubeDl;

const METADATA_TIMEOUT: Duration = Duration::from_secs(3);
const YOUTUBE_MUSIC_SEARCH: &str = "https://music.youtube.com/search";
/// YouTube Music "Songs" filter (`sp` parameter), base64url.
const YOUTUBE_MUSIC_SONGS_FILTER: &str = "EgWKAQIIAWoKEAkQBRAKEAMQBA==";
const SEARCH_RESULTS: usize = 3;
const MUSIC_VIDEO_MARKERS: [&str; 7] = [
    "music video",
    "musik video",
    "video musik",
    "official video",
    "official mv",
    "video klip",
    "video clip",
];
const CACHE_TTL: Duration = Duration::from_secs(10 * 60);
const CACHE_CAPACITY: usize = 128;

/// A playable track enriched with canonical catalogue metadata.
#[derive(Clone)]
pub struct ResolvedTrack {
    pub title: String,
    pub url: String,
    pub duration: Option<Duration>,
    pub thumbnail: Option<String>,
    pub source: &'static str,
}

/// Bounded TTL cache for successful `resolve_query` lookups.
struct QueryCache {
    entries: HashMap<String, (Instant, ResolvedTrack)>,
    ttl: Duration,
    capacity: usize,
}

impl QueryCache {
    fn new(ttl: Duration, capacity: usize) -> Self {
        Self {
            entries: HashMap::new(),
            ttl,
            capacity,
        }
    }

    /// Returns the cached track for `key`, dropping it if expired.
    fn get(&mut self, key: &str, now: Instant) -> Option<ResolvedTrack> {
        let (stored, track) = self.entries.get(key)?;
        if now.saturating_duration_since(*stored) < self.ttl {
            return Some(track.clone());
        }
        self.entries.remove(key);
        None
    }

    /// Stores `track`, evicting expired entries then the oldest insertions.
    fn insert(&mut self, key: String, track: ResolvedTrack, now: Instant) {
        self.entries
            .retain(|_, (stored, _)| now.saturating_duration_since(*stored) < self.ttl);
        while self.entries.len() >= self.capacity {
            let Some(oldest) = self
                .entries
                .iter()
                .min_by_key(|(_, (stored, _))| *stored)
                .map(|(key, _)| key.clone())
            else {
                break;
            };
            self.entries.remove(&oldest);
        }
        self.entries.insert(key, (now, track));
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.entries.len()
    }
}

static QUERY_CACHE: LazyLock<Mutex<QueryCache>> =
    LazyLock::new(|| Mutex::new(QueryCache::new(CACHE_TTL, CACHE_CAPACITY)));

fn cache_key(query: &str) -> String {
    query.trim().to_lowercase()
}

fn cache_get(key: &str) -> Option<ResolvedTrack> {
    let mut cache = QUERY_CACHE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    cache.get(key, Instant::now())
}

fn cache_put(key: String, track: &ResolvedTrack) {
    let mut cache = QUERY_CACHE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    cache.insert(key, track.clone(), Instant::now());
}

#[derive(Clone, Debug)]
struct SongMetadata {
    title: String,
    artist: String,
    album: Option<String>,
    duration: Option<Duration>,
    thumbnail: Option<String>,
}

fn duration_matches(candidate: Option<Duration>, canonical: Option<Duration>) -> bool {
    match (candidate, canonical) {
        (Some(candidate), Some(canonical)) => {
            candidate.abs_diff(canonical) <= Duration::from_secs(25)
        }
        _ => true,
    }
}

fn duration_from_seconds(seconds: f64) -> Option<Duration> {
    if !(0.0..=86_400.0).contains(&seconds) {
        return None;
    }
    Some(Duration::from_secs_f64(seconds))
}

fn format_canonical_query(artist: &str, title: &str) -> String {
    format!("{} - {}", artist.trim(), title.trim())
}

fn upgrade_artwork(url: &str) -> String {
    url.replace("100x100bb", "600x600bb")
}

/// Flat search results carry no thumbnail; derive YouTube's still-frame URL from the watch link.
fn youtube_thumbnail(url: &str) -> Option<String> {
    let id = url
        .split_once("v=")?
        .1
        .split(['&', '#'])
        .next()
        .filter(|id| !id.is_empty())?;
    Some(format!("https://i.ytimg.com/vi/{id}/hqdefault.jpg"))
}

/// Artwork order: iTunes artwork (already upgraded) → playable search thumbnail → YouTube still frame.
fn prefer_artwork(
    apple_thumb: Option<String>,
    result_thumb: Option<String>,
    url: &str,
) -> Option<String> {
    apple_thumb
        .or(result_thumb)
        .or_else(|| youtube_thumbnail(url))
}

pub fn looks_like_song(title: &str, duration: Option<Duration>) -> bool {
    if duration.is_some_and(|value| value > Duration::from_secs(15 * 60)) {
        return false;
    }
    let lower = title.to_lowercase();
    ![
        "trailer",
        "teaser",
        "reaction",
        "tutorial",
        "full album",
        "live stream",
        "podcast",
    ]
    .iter()
    .any(|term| lower.contains(term))
}

/// Music videos are rejected even when the canonical catalogue matched them.
fn is_music_video(title: &str) -> bool {
    let lower = title.to_lowercase();
    MUSIC_VIDEO_MARKERS
        .iter()
        .any(|marker| lower.contains(marker))
        || lower
            .split(|character: char| !character.is_alphanumeric() && character != '/')
            .any(|token| token == "mv" || token == "m/v")
}

fn search_result_is_usable(
    title: &str,
    duration: Option<Duration>,
    canonical: Option<&SongMetadata>,
    query: &str,
) -> bool {
    if !looks_like_song(title, duration) || is_music_video(title) {
        return false;
    }
    if !duration_matches(duration, canonical.and_then(|meta| meta.duration)) {
        return false;
    }
    match canonical {
        None => text_matches(title, query, true),
        Some(meta) => {
            text_matches(title, &meta.title, true)
                || text_matches(title, &metadata_title(meta), true)
        }
    }
}

async fn apple_search(http: &Client, query: &str) -> Option<SongMetadata> {
    let response = http
        .get("https://itunes.apple.com/search")
        .timeout(METADATA_TIMEOUT)
        .query(&[
            ("term", query),
            ("media", "music"),
            ("entity", "song"),
            ("limit", "8"),
        ])
        .send()
        .await
        .ok()?
        .text()
        .await
        .ok()?;
    let value: serde_json::Value = serde_json::from_str(&response).ok()?;
    let results = value.get("results")?.as_array()?;
    results
        .iter()
        .filter_map(|item| {
            Some(SongMetadata {
                title: item.get("trackName")?.as_str()?.to_string(),
                artist: item.get("artistName")?.as_str()?.to_string(),
                album: item
                    .get("collectionName")
                    .and_then(|v| v.as_str())
                    .map(str::to_string),
                duration: item
                    .get("trackTimeMillis")
                    .and_then(|v| v.as_u64())
                    .map(Duration::from_millis),
                thumbnail: item
                    .get("artworkUrl100")
                    .and_then(|v| v.as_str())
                    .map(upgrade_artwork),
            })
        })
        .next()
}

async fn deezer_search(http: &Client, query: &str) -> Option<SongMetadata> {
    let response = http
        .get("https://api.deezer.com/search")
        .timeout(METADATA_TIMEOUT)
        .query(&[("q", query)])
        .send()
        .await
        .ok()?
        .text()
        .await
        .ok()?;
    let value: serde_json::Value = serde_json::from_str(&response).ok()?;
    let item = value.get("data")?.as_array()?.first()?;
    Some(SongMetadata {
        title: item.get("title")?.as_str()?.to_string(),
        artist: item.get("artist")?.get("name")?.as_str()?.to_string(),
        album: item
            .get("album")?
            .get("title")
            .and_then(|v| v.as_str())
            .map(str::to_string),
        duration: item
            .get("duration")
            .and_then(|v| v.as_u64())
            .map(Duration::from_secs),
        thumbnail: item
            .get("album")?
            .get("cover_big")
            .and_then(|v| v.as_str())
            .map(str::to_string),
    })
}

fn youtube_music_search_url(query: &str) -> Result<String, String> {
    let mut url = Url::parse(YOUTUBE_MUSIC_SEARCH)
        .map_err(|_| "Pencarian YouTube Music tidak valid.".to_string())?;
    url.query_pairs_mut()
        .append_pair("q", query)
        .append_pair("sp", YOUTUBE_MUSIC_SONGS_FILTER);
    Ok(url.to_string())
}

async fn playable_search(
    http: &Client,
    ytdl_args: &[String],
    query: &str,
    canonical: Option<&SongMetadata>,
) -> Result<(songbird::input::metadata::YoutubeDlOutput, &'static str), String> {
    let youtube_music = youtube_music_search_url(query)?;
    let sources: [(&str, String, bool); 2] = [
        ("YouTube Music", youtube_music, true),
        ("SoundCloud", format!("scsearch3:{query}"), false),
    ];
    for (source, target, limit) in sources {
        // Search only needs identity fields, so skip per-video format extraction.
        // `resolve_url` and playback keep full extraction.
        let mut args = ytdl_args.to_vec();
        args.push("--flat-playlist".to_string());
        if limit {
            // songbird's `query(n)` does not bound URL targets; the YouTube Music
            // search page lists hundreds of rows without an explicit range.
            args.push("--playlist-items".to_string());
            args.push(format!("1-{SEARCH_RESULTS}"));
        }
        let mut search = YoutubeDl::new(http.clone(), target).user_args(args);
        let Ok(results) = search.query(SEARCH_RESULTS).await else {
            continue;
        };
        if let Some(result) = results.into_iter().find(|result| {
            let title = result
                .title
                .as_deref()
                .or(result.track.as_deref())
                .unwrap_or("");
            let duration = result.duration.and_then(duration_from_seconds);
            search_result_is_usable(title, duration, canonical, query)
        }) {
            return Ok((result, source));
        }
    }
    Err("Lagu tidak ditemukan atau hasilnya tidak sesuai.".to_string())
}

fn metadata_title(meta: &SongMetadata) -> String {
    format_canonical_query(&meta.artist, &meta.title)
}

const MATCH_STOPWORDS: &[&str] = &[
    "the", "and", "for", "you", "not", "but", "with", "from", "this", "that", "all", "are", "was",
    "one", "two", "out", "get", "her", "his", "she", "him", "how", "why", "who", "can", "our",
    "its", "had", "has", "have", "will", "your", "they", "them", "then", "than", "too", "very",
    "just", "into", "over", "under",
];

fn meaningful_words(value: &str) -> Vec<String> {
    value
        .split(|character: char| !character.is_alphanumeric())
        .map(str::to_lowercase)
        .filter(|word| word.chars().count() > 2 && !MATCH_STOPWORDS.contains(&word.as_str()))
        .collect()
}

fn text_matches(metadata: &str, query: &str, is_title: bool) -> bool {
    let metadata_words = meaningful_words(metadata);
    let query_words = meaningful_words(query);
    if metadata_words.is_empty() || query_words.is_empty() {
        return false;
    }
    let metadata_normalized = metadata_words.join("");
    let query_normalized = query_words.join("");
    if metadata_normalized.contains(&query_normalized)
        || query_normalized.contains(&metadata_normalized)
    {
        return true;
    }

    let overlap: Vec<_> = query_words
        .iter()
        .filter(|word| metadata_words.contains(word))
        .collect();
    if is_title {
        overlap.iter().any(|word| word.chars().count() >= 4)
            || overlap.len() * 2 >= query_words.len()
    } else {
        !overlap.is_empty()
    }
}

fn title_without_artist_prefix<'a>(artist: &str, title: &'a str) -> &'a str {
    let Some((prefix, remainder)) = title.split_once(" - ") else {
        return title.trim();
    };
    if prefix.trim().eq_ignore_ascii_case(artist.trim()) {
        remainder.trim()
    } else {
        title.trim()
    }
}

fn metadata_matches(metadata_artist: &str, metadata_song: &str, artist: &str, title: &str) -> bool {
    let title = title_without_artist_prefix(artist, title);
    text_matches(metadata_artist, artist, false) && text_matches(metadata_song, title, true)
}

/// Returns true only when Apple Music or Deezer confirms the artist and title.
pub async fn is_known_song(http: &Client, artist: &str, title: &str) -> bool {
    let query = format_canonical_query(artist, title);
    let (apple, deezer) = tokio::join!(apple_search(http, &query), deezer_search(http, &query));
    apple
        .as_ref()
        .is_some_and(|meta| metadata_matches(&meta.artist, &meta.title, artist, title))
        || deezer
            .as_ref()
            .is_some_and(|meta| metadata_matches(&meta.artist, &meta.title, artist, title))
}

/// Search public music catalogues, then resolve a playable song using yt-dlp.
pub async fn resolve_query(
    http: &Client,
    ytdl_args: &[String],
    query: &str,
) -> Result<ResolvedTrack, String> {
    let query = query.trim();
    if query.is_empty() {
        return Err("Masukkan judul atau tautan lagu.".to_string());
    }
    let key = cache_key(query);
    if let Some(cached) = cache_get(&key) {
        return Ok(cached);
    }
    let (apple, deezer) = tokio::join!(apple_search(http, query), deezer_search(http, query));
    let metadata = match (apple, deezer) {
        (Some(mut apple), Some(deezer)) => {
            if apple.album.is_none() {
                apple.album = deezer.album;
            }
            if apple.duration.is_none() {
                apple.duration = deezer.duration;
            }
            Some(apple)
        }
        (Some(apple), None) => Some(apple),
        (None, Some(mut deezer)) => {
            deezer.thumbnail = None;
            Some(deezer)
        }
        (None, None) => None,
    };
    let canonical_query = metadata
        .as_ref()
        .map(metadata_title)
        .unwrap_or_else(|| query.to_string());
    let (result, source) =
        playable_search(http, ytdl_args, &canonical_query, metadata.as_ref()).await?;
    let result_title = result.title.or(result.track).unwrap_or_else(|| {
        metadata
            .as_ref()
            .map(metadata_title)
            .unwrap_or_else(|| "Lagu".to_string())
    });
    let duration = result.duration.and_then(duration_from_seconds);
    let result_url = result.webpage_url.unwrap_or(result.url);
    let track = ResolvedTrack {
        title: metadata
            .as_ref()
            .map(metadata_title)
            .unwrap_or(result_title),
        duration: metadata
            .as_ref()
            .and_then(|meta| meta.duration)
            .or(duration),
        thumbnail: prefer_artwork(
            metadata.and_then(|meta| meta.thumbnail),
            result.thumbnail,
            &result_url,
        ),
        url: result_url,
        source,
    };
    cache_put(key, &track);
    Ok(track)
}

/// Resolve a supported direct URL, enriching Apple Music links through iTunes.
pub async fn resolve_url(
    http: &Client,
    ytdl_args: &[String],
    url: &str,
) -> Result<ResolvedTrack, String> {
    let lower = url.to_lowercase();
    if !([
        "music.apple.com",
        "deezer.com",
        "soundcloud.com",
        "youtube.com",
        "youtu.be",
        "music.youtube.com",
    ]
    .iter()
    .any(|host| lower.contains(host)))
    {
        return Err("Tautan musik tidak didukung.".to_string());
    }
    if lower.contains("music.apple.com") {
        let track_id = url
            .split(['?', '#'])
            .next()
            .unwrap_or(url)
            .rsplit('/')
            .next()
            .unwrap_or("");
        if track_id.is_empty() || !track_id.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err("Tautan Apple Music tidak memuat ID lagu.".to_string());
        }
        let response = http
            .get("https://itunes.apple.com/lookup")
            .query(&[("id", track_id), ("entity", "song")])
            .send()
            .await
            .map_err(|_| "Metadata lagu tidak dapat diambil.".to_string())?
            .text()
            .await
            .map_err(|_| "Metadata lagu tidak dapat dibaca.".to_string())?;
        let value: serde_json::Value = serde_json::from_str(&response)
            .map_err(|_| "Metadata lagu tidak valid.".to_string())?;
        let item = value
            .get("results")
            .and_then(|v| v.as_array())
            .and_then(|v| v.iter().find(|x| x.get("trackName").is_some()))
            .ok_or_else(|| "Lagu tidak ditemukan di Apple Music.".to_string())?;
        let meta = SongMetadata {
            title: item
                .get("trackName")
                .and_then(|v| v.as_str())
                .ok_or_else(|| "Judul lagu tidak tersedia.".to_string())?
                .to_string(),
            artist: item
                .get("artistName")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            album: item
                .get("collectionName")
                .and_then(|v| v.as_str())
                .map(str::to_string),
            duration: item
                .get("trackTimeMillis")
                .and_then(|v| v.as_u64())
                .map(Duration::from_millis),
            thumbnail: item
                .get("artworkUrl100")
                .and_then(|v| v.as_str())
                .map(upgrade_artwork),
        };
        let query = metadata_title(&meta);
        let (result, source) = playable_search(http, ytdl_args, &query, Some(&meta)).await?;
        return Ok(ResolvedTrack {
            title: query,
            url: result.webpage_url.unwrap_or(result.url),
            duration: meta.duration,
            thumbnail: meta.thumbnail,
            source,
        });
    }
    let mut ytdl = YoutubeDl::new(http.clone(), url.to_string()).user_args(ytdl_args.to_vec());
    let mut results = ytdl
        .query(1)
        .await
        .map_err(|_| "Tautan lagu tidak dapat dibuka.".to_string())?;
    let result = results
        .pop()
        .ok_or_else(|| "Tautan lagu tidak menghasilkan audio.".to_string())?;
    let title = result
        .title
        .or(result.track)
        .unwrap_or_else(|| "Lagu".to_string());
    let duration = result.duration.and_then(duration_from_seconds);
    if !looks_like_song(&title, duration) {
        return Err("Tautan mengarah ke konten yang bukan lagu.".to_string());
    }
    let source = if lower.contains("soundcloud.com") {
        "SoundCloud"
    } else if lower.contains("deezer.com") {
        "Deezer"
    } else {
        "YouTube"
    };
    Ok(ResolvedTrack {
        title,
        url: result.webpage_url.unwrap_or(result.url),
        duration,
        thumbnail: result.thumbnail,
        source,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn song_filter_accepts_audio_video_lyrics_live_and_short_duration() {
        assert!(looks_like_song(
            "Artist - Song (Official Audio)",
            Some(Duration::from_secs(210))
        ));
        assert!(looks_like_song(
            "Artist - Song (Official Video)",
            Some(Duration::from_secs(210))
        ));
        assert!(looks_like_song(
            "Artist - Song (Lyrics)",
            Some(Duration::from_secs(210))
        ));
        assert!(looks_like_song(
            "Artist - Song (Live)",
            Some(Duration::from_secs(210))
        ));
    }

    #[test]
    fn song_filter_rejects_obvious_non_songs_and_long_duration() {
        for title in [
            "trailer",
            "teaser",
            "reaction",
            "tutorial",
            "full album",
            "live stream",
            "podcast",
        ] {
            assert!(!looks_like_song(title, Some(Duration::from_secs(120))));
        }
        assert!(!looks_like_song(
            "Artist - Song",
            Some(Duration::from_secs(901))
        ));
    }

    #[test]
    fn duration_match_allows_at_most_twenty_five_seconds() {
        assert!(duration_matches(
            Some(Duration::from_secs(100)),
            Some(Duration::from_secs(125))
        ));
        assert!(!duration_matches(
            Some(Duration::from_secs(100)),
            Some(Duration::from_secs(126))
        ));
        assert!(duration_matches(None, Some(Duration::from_secs(126))));
    }

    #[test]
    fn artwork_url_is_upgraded_to_six_hundred_pixels() {
        assert_eq!(
            upgrade_artwork("https://example.com/100x100bb.jpg"),
            "https://example.com/600x600bb.jpg"
        );
    }

    #[test]
    fn canonical_query_joins_artist_and_title() {
        assert_eq!(format_canonical_query("Artist", "Song"), "Artist - Song");
    }

    #[test]
    fn catalogue_matching_normalizes_titles_and_artists() {
        assert!(metadata_matches(
            "Maneskin", "Beggin'", "maneskin", "beggin"
        ));
        assert!(metadata_matches(
            "Daft Punk feat. Pharrell Williams",
            "Get Lucky!",
            "Daft Punk",
            "get lucky"
        ));
        assert!(metadata_matches(
            "Slowdive",
            "Alison",
            "Slowdive",
            "Slowdive - Alison"
        ));
        assert!(!metadata_matches(
            "Banda Band",
            "Matahari Terbenam",
            "Radiohead",
            "Karma Police"
        ));
        assert!(!metadata_matches(
            "Nirvana",
            "Something in the Way",
            "Nirvana",
            "The Sound of Silence - Nirvana"
        ));
        assert!(!metadata_matches(
            "The Cure",
            "Burn",
            "The Cure",
            "Sine - The Cure"
        ));
    }

    #[test]
    fn youtube_thumbnail_derives_still_frame_from_watch_link() {
        assert_eq!(
            youtube_thumbnail("https://www.youtube.com/watch?v=abc123&t=10"),
            Some("https://i.ytimg.com/vi/abc123/hqdefault.jpg".to_string())
        );
        assert_eq!(
            youtube_thumbnail("https://soundcloud.com/artist/song"),
            None
        );
    }

    #[test]
    fn artwork_prefers_itunes_then_result_then_youtube_frame() {
        let apple = Some("https://itunes.example/600x600bb.jpg".to_string());
        let result = Some("https://yt.example/thumb.jpg".to_string());
        let yt = "https://www.youtube.com/watch?v=abc123";

        assert_eq!(
            prefer_artwork(apple.clone(), result.clone(), yt),
            apple,
            "iTunes artwork wins over the playable search thumbnail"
        );
        assert_eq!(
            prefer_artwork(None, result.clone(), yt),
            result,
            "no iTunes artwork falls back to the playable search thumbnail"
        );
        assert_eq!(
            prefer_artwork(None, None, yt),
            Some("https://i.ytimg.com/vi/abc123/hqdefault.jpg".to_string()),
            "without either, a YouTube URL still yields a still frame"
        );
        assert_eq!(
            prefer_artwork(None, None, "https://soundcloud.com/artist/song"),
            None,
            "non-YouTube links without artwork stay empty"
        );
    }

    fn track(title: &str) -> ResolvedTrack {
        ResolvedTrack {
            title: title.to_string(),
            url: format!("https://example.com/{title}"),
            duration: None,
            thumbnail: None,
            source: "YouTube",
        }
    }

    #[test]
    fn cache_insert_then_hit_returns_stored_value() {
        let mut cache = QueryCache::new(CACHE_TTL, CACHE_CAPACITY);
        let now = Instant::now();
        cache.insert(cache_key("  Artist - Song "), track("Artist - Song"), now);
        let hit = cache.get("artist - song", now + Duration::from_secs(60));
        assert_eq!(
            hit.map(|t| t.url),
            Some("https://example.com/Artist - Song".to_string())
        );
    }

    #[test]
    fn cache_treats_expired_entry_as_miss() {
        let mut cache = QueryCache::new(CACHE_TTL, CACHE_CAPACITY);
        let now = Instant::now();
        cache.insert("key".to_string(), track("Song"), now);
        assert!(cache.get("key", now + CACHE_TTL).is_none());
        assert_eq!(cache.len(), 0);
    }

    #[test]
    fn cache_eviction_keeps_map_bounded() {
        let mut cache = QueryCache::new(CACHE_TTL, 4);
        let now = Instant::now();
        for i in 0..10u64 {
            cache.insert(
                format!("key{i}"),
                track("Song"),
                now + Duration::from_secs(i),
            );
        }
        assert_eq!(cache.len(), 4);
        // Oldest insertions are the ones dropped.
        assert!(cache.get("key0", now).is_none());
        assert!(cache.get("key9", now).is_some());
    }

    #[test]
    fn cache_prefers_evicting_expired_entries() {
        let mut cache = QueryCache::new(CACHE_TTL, 2);
        let now = Instant::now();
        cache.insert("stale".to_string(), track("Old"), now);
        let later = now + CACHE_TTL + Duration::from_secs(1);
        cache.insert("fresh".to_string(), track("New"), later);
        assert_eq!(cache.len(), 1);
        assert!(cache.get("stale", later).is_none());
        assert!(cache.get("fresh", later).is_some());
    }

    #[test]
    fn youtube_music_search_url_encodes_query_and_songs_filter() {
        let query = "Tulus - Hati-Hati di Jalan & Lain";
        let raw = youtube_music_search_url(query).expect("valid search url");
        let parsed = Url::parse(&raw).expect("parseable search url");
        assert_eq!(parsed.host_str(), Some("music.youtube.com"));
        assert_eq!(parsed.path(), "/search");
        let pairs: Vec<(String, String)> = parsed.query_pairs().into_owned().collect();
        assert_eq!(
            pairs,
            vec![
                ("q".to_string(), query.to_string()),
                ("sp".to_string(), YOUTUBE_MUSIC_SONGS_FILTER.to_string()),
            ]
        );
    }

    #[test]
    fn music_video_titles_are_rejected() {
        for title in [
            "Hindia - Evaluasi (Official Music Video)",
            "TULUS - Hati-Hati di Jalan (Official MV)",
            "Lagu - Musik Video",
            "Lagu - Video Musik",
            "Lagu - Official Video",
        ] {
            assert!(is_music_video(title), "{title}");
        }
        for title in [
            "Hindia - Evaluasi (Official Audio)",
            "NIKI - lowkey (Lyrics)",
            "Mvula - Song",
        ] {
            assert!(!is_music_video(title), "{title}");
        }
    }

    #[test]
    fn search_result_requires_song_title_match() {
        let meta = SongMetadata {
            title: "Hati-Hati di Jalan".to_string(),
            artist: "Tulus".to_string(),
            album: None,
            duration: Some(Duration::from_secs(242)),
            thumbnail: None,
        };
        let query = "Tulus - Hati-Hati di Jalan";
        assert!(search_result_is_usable(
            "Hati-Hati di Jalan",
            None,
            Some(&meta),
            query
        ));
        assert!(search_result_is_usable(
            "TULUS - Hati-Hati di Jalan",
            Some(Duration::from_secs(242)),
            Some(&meta),
            query
        ));
        assert!(!search_result_is_usable(
            "TULUS - Hati-Hati di Jalan (Official Music Video)",
            Some(Duration::from_secs(242)),
            Some(&meta),
            query
        ));
        assert!(!search_result_is_usable(
            "Hati-Hati di Jalan",
            Some(Duration::from_secs(500)),
            Some(&meta),
            query
        ));
        assert!(!search_result_is_usable(
            "Jangan Paksa Rindu",
            Some(Duration::from_secs(240)),
            Some(&meta),
            "lagu yang tidak ada xyzabc"
        ));
        assert!(search_result_is_usable(
            "Hati-Hati di Jalan",
            None,
            None,
            query
        ));
        assert!(!search_result_is_usable(
            "Teh Hijau",
            None,
            None,
            query
        ));
    }
}
