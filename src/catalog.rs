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
const NON_SONG_MARKERS: [&str; 7] = [
    "trailer",
    "teaser",
    "reaction",
    "tutorial",
    "full album",
    "live stream",
    "podcast",
];
const CACHE_TTL: Duration = Duration::from_secs(10 * 60);
const CACHE_CAPACITY: usize = 128;
const DURATION_TOLERANCE: Duration = Duration::from_secs(25);
const MAX_METADATA_SECONDS: f64 = 86_400.0;
const MAX_SONG_DURATION: Duration = Duration::from_secs(15 * 60);
const APPLE_RESULT_LIMIT: &str = "8";

/// A playable track enriched with canonical catalogue metadata.
#[derive(Clone)]
pub struct ResolvedTrack {
    pub title: String,
    pub url: String,
    pub duration: Option<Duration>,
    pub thumbnail: Option<String>,
    pub source: &'static str,
    pub album: Option<String>,
}

/// Bounded TTL cache for successful `resolve_query` lookups.
struct QueryCache<T> {
    entries: HashMap<String, (Instant, T)>,
    ttl: Duration,
    capacity: usize,
}

impl<T: Clone> QueryCache<T> {
    fn new(ttl: Duration, capacity: usize) -> Self {
        Self {
            entries: HashMap::new(),
            ttl,
            capacity,
        }
    }

    /// Returns the cached track for `key`, dropping it if expired.
    fn get(&mut self, key: &str, now: Instant) -> Option<T> {
        let (stored, track) = self.entries.get(key)?;
        if now.saturating_duration_since(*stored) < self.ttl {
            return Some(track.clone());
        }
        self.entries.remove(key);
        None
    }

    /// Stores `track`, evicting expired entries then the oldest insertions.
    fn insert(&mut self, key: String, track: T, now: Instant) {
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

static QUERY_CACHE: LazyLock<Mutex<QueryCache<ResolvedTrack>>> =
    LazyLock::new(|| Mutex::new(QueryCache::new(CACHE_TTL, CACHE_CAPACITY)));

fn cache_key(query: &str) -> String {
    query.trim().to_lowercase()
}

fn with_cache<T, R>(cache: &Mutex<QueryCache<T>>, f: impl FnOnce(&mut QueryCache<T>) -> R) -> R {
    let mut cache = cache.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    f(&mut cache)
}

fn cache_get(key: &str) -> Option<ResolvedTrack> {
    with_cache(&QUERY_CACHE, |cache| cache.get(key, Instant::now()))
}

fn cache_put(key: String, track: &ResolvedTrack) {
    with_cache(&QUERY_CACHE, |cache| {
        cache.insert(key, track.clone(), Instant::now());
    });
}

static METADATA_CACHE: LazyLock<Mutex<QueryCache<SongMetadata>>> =
    LazyLock::new(|| Mutex::new(QueryCache::new(CACHE_TTL, CACHE_CAPACITY)));

fn metadata_cache_get(key: &str) -> Option<SongMetadata> {
    with_cache(&METADATA_CACHE, |cache| cache.get(key, Instant::now()))
}

fn metadata_cache_put(key: String, metadata: &SongMetadata) {
    with_cache(&METADATA_CACHE, |cache| {
        cache.insert(key, metadata.clone(), Instant::now());
    });
}

/// Identity-only copy of a `playable_search` hit.
///
/// The stream URL is deliberately absent: it expires, so a hit keeps the
/// stable watch page instead and playback re-extracts from it.
#[derive(Clone)]
struct SearchHit {
    title: String,
    artist: String,
    duration: Option<f64>,
    thumbnail: Option<String>,
    url: String,
    source: &'static str,
}

impl SearchHit {
    /// `None` for an empty title or a raw stream URL; neither is safe to replay.
    fn from_result(
        result: &songbird::input::metadata::YoutubeDlOutput,
        source: &'static str,
    ) -> Option<Self> {
        let title = result_title(result);
        let url = result_url(result.webpage_url.clone(), result.url.clone());
        if title.is_empty() || direct_source(&url.to_lowercase()).is_none() {
            return None;
        }
        Some(Self {
            title: title.to_string(),
            artist: result_artist(result).to_string(),
            duration: result.duration,
            thumbnail: result.thumbnail.clone(),
            url,
            source,
        })
    }

    /// The watch page doubles as the stream URL slot; playback extracts fresh.
    fn into_result(self) -> songbird::input::metadata::YoutubeDlOutput {
        songbird::input::metadata::YoutubeDlOutput {
            artist: Some(self.artist),
            album: None,
            channel: None,
            duration: self.duration,
            filesize: None,
            http_headers: None,
            release_date: None,
            thumbnail: self.thumbnail,
            title: Some(self.title),
            track: None,
            upload_date: None,
            uploader: None,
            url: self.url.clone(),
            webpage_url: Some(self.url),
            protocol: None,
        }
    }

    /// Re-applies the search filter, so a stricter canonical query cannot
    /// inherit the hit of an earlier, looser speculative search.
    fn matches(&self, canonical: Option<&SongMetadata>, query: &str) -> bool {
        search_result_is_usable(
            &self.title,
            self.duration.and_then(duration_from_seconds),
            canonical,
            query,
        ) && canonical.is_none_or(|meta| {
            !self.artist.trim().is_empty()
                || title_represents_metadata(
                    title_without_artist_prefix(&meta.artist, &self.title),
                    &meta.title,
                )
        })
    }
}

/// `playable_search` hits, keyed by raw query and the canonical filter that
/// shaped the pick. TTL and capacity match the resolve cache.
static SEARCH_CACHE: LazyLock<Mutex<QueryCache<SearchHit>>> =
    LazyLock::new(|| Mutex::new(QueryCache::new(CACHE_TTL, CACHE_CAPACITY)));

fn search_cache_key(query: &str, canonical: Option<&SongMetadata>) -> String {
    match canonical {
        Some(meta) => format!("{}\u{1}{}", cache_key(query), metadata_title(meta)),
        None => cache_key(query),
    }
}

fn search_cache_get(key: &str) -> Option<SearchHit> {
    with_cache(&SEARCH_CACHE, |cache| cache.get(key, Instant::now()))
}

fn search_cache_put(key: &str, hit: SearchHit) {
    with_cache(&SEARCH_CACHE, |cache| {
        cache.insert(key.to_string(), hit, Instant::now());
    });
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
            candidate.abs_diff(canonical) <= DURATION_TOLERANCE
        }
        _ => true,
    }
}

fn duration_from_seconds(seconds: f64) -> Option<Duration> {
    if !(0.0..=MAX_METADATA_SECONDS).contains(&seconds) {
        return None;
    }
    Some(Duration::from_secs_f64(seconds))
}

fn format_canonical_query(artist: &str, title: &str) -> String {
    format!("{} - {}", artist.trim(), title.trim())
}

fn artist_title_query(query: &str) -> Option<(&str, &str)> {
    let query = query.trim();
    let (artist, title) = query.split_once(" - ")?;
    let artist = artist.trim();
    let title = title.trim();
    (!artist.is_empty() && !title.is_empty()).then_some((artist, title))
}

fn metadata_complete(meta: &SongMetadata) -> bool {
    meta.album.is_some() && meta.duration.is_some()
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
    if duration.is_some_and(|value| value > MAX_SONG_DURATION) {
        return false;
    }
    let lower = title.to_lowercase();
    !NON_SONG_MARKERS.iter().any(|term| lower.contains(term))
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

/// Whether an artist-less result's title genuinely represents the metadata
/// title: every meaningful metadata word appears and the result carries at
/// most `metadata_words + 2` words. YouTube Music flat-playlist rows carry no
/// artist, so the title alone has to carry the match.
///
/// Catalogue qualifiers such as `(feat. Ariel)` or `(Remastered 2011)` are
/// dropped from the metadata side only, so a clean `Hujan` still matches a
/// qualified metadata title. Candidate qualifiers stay counted, so a padded
/// noise title still exceeds the word budget.
fn title_represents_metadata(candidate_title: &str, metadata_title: &str) -> bool {
    let stripped = strip_qualifiers(metadata_title);
    let mut metadata_words = meaningful_words(&stripped);
    if metadata_words.is_empty() {
        metadata_words = meaningful_words(metadata_title);
    }
    let candidate_words = meaningful_words(candidate_title);
    !metadata_words.is_empty()
        && metadata_words.iter().all(|word| candidate_words.contains(word))
        && candidate_words.len() <= metadata_words.len() + 2
}

/// Drops parenthetical and bracketed groups, nested ones included, so metadata
/// qualifiers do not have to appear in the candidate title.
fn strip_qualifiers(value: &str) -> String {
    let mut stripped = String::with_capacity(value.len());
    let mut depth = 0usize;
    for character in value.chars() {
        match character {
            '(' | '[' => depth += 1,
            ')' | ']' => depth = depth.saturating_sub(1),
            _ if depth == 0 => stripped.push(character),
            _ => {}
        }
    }
    stripped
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

async fn get_json(http: &Client, url: &str, params: &[(&str, &str)]) -> Option<serde_json::Value> {
    let response = http
        .get(url)
        .timeout(METADATA_TIMEOUT)
        .query(params)
        .send()
        .await
        .ok()?
        .text()
        .await
        .ok()?;
    serde_json::from_str(&response).ok()
}

/// Maps one iTunes Search API item; `None` when it carries no usable title.
fn metadata_from_itunes_item(item: &serde_json::Value) -> Option<SongMetadata> {
    Some(SongMetadata {
        title: item.get("trackName")?.as_str()?.to_string(),
        artist: item
            .get("artistName")
            .and_then(|value| value.as_str())
            .unwrap_or("")
            .to_string(),
        album: item
            .get("collectionName")
            .and_then(|value| value.as_str())
            .map(str::to_string),
        duration: item
            .get("trackTimeMillis")
            .and_then(|value| value.as_u64())
            .map(Duration::from_millis),
        thumbnail: item
            .get("artworkUrl100")
            .and_then(|value| value.as_str())
            .map(upgrade_artwork),
    })
}

/// Reads `__NEXT_DATA__` from a Spotify embed page and maps its entity.
fn spotify_metadata_from_embed(html: &str) -> Result<SongMetadata, &'static str> {
    const INVALID: &str = "Metadata lagu tidak valid.";
    const SCRIPT: &str = "<script id=\"__NEXT_DATA__\"";
    let start = html.find(SCRIPT).ok_or(INVALID)?;
    let body = &html[start + SCRIPT.len()..];
    let json_start = body.find('>').ok_or(INVALID)? + 1;
    let json_end = json_start + body[json_start..].find("</script>").ok_or(INVALID)?;
    let value: serde_json::Value =
        serde_json::from_str(&body[json_start..json_end]).map_err(|_| INVALID)?;
    let entity = value
        .pointer("/props/pageProps/state/data/entity")
        .ok_or(INVALID)?;
    spotify_entity_metadata(entity).ok_or("Judul lagu tidak tersedia.")
}

/// Maps one Spotify embed entity. Artist, album, and playlist links play the
/// first (top) track in the embed's `trackList`.
fn spotify_entity_metadata(entity: &serde_json::Value) -> Option<SongMetadata> {
    if entity.get("type").and_then(|value| value.as_str()) == Some("track") {
        return Some(SongMetadata {
            title: entity
                .get("title")
                .or_else(|| entity.get("name"))?
                .as_str()?
                .to_string(),
            artist: spotify_artists(entity),
            album: entity
                .get("album")
                .and_then(|album| album.get("name"))
                .and_then(|value| value.as_str())
                .map(str::to_string),
            duration: spotify_duration(entity),
            thumbnail: spotify_thumbnail(entity),
        });
    }
    // Artist, album, and playlist links play their first (top) track.
    let first = entity.get("trackList")?.as_array()?.first()?;
    Some(SongMetadata {
        title: first.get("title")?.as_str()?.to_string(),
        artist: first
            .get("subtitle")
            .and_then(|value| value.as_str())
            .unwrap_or("")
            .to_string(),
        album: None,
        duration: spotify_duration(first),
        thumbnail: spotify_thumbnail(entity),
    })
}

fn spotify_artists(entity: &serde_json::Value) -> String {
    entity
        .get("artists")
        .and_then(|artists| artists.as_array())
        .map(|artists| {
            artists
                .iter()
                .filter_map(|artist| artist.get("name").and_then(|value| value.as_str()))
                .collect::<Vec<_>>()
                .join(", ")
        })
        .unwrap_or_default()
}

/// Spotify embed durations are milliseconds (213560 is a 3:33 track).
fn spotify_duration(entity: &serde_json::Value) -> Option<Duration> {
    entity
        .get("duration")
        .and_then(|value| value.as_u64())
        .filter(|millis| *millis > 0)
        .map(Duration::from_millis)
}

fn spotify_thumbnail(entity: &serde_json::Value) -> Option<String> {
    entity
        .get("visualIdentity")
        .and_then(|identity| identity.get("image"))
        .and_then(|images| images.as_array())
        .and_then(|images| {
            images.iter().max_by_key(|image| {
                image
                    .get("maxWidth")
                    .and_then(|value| value.as_u64())
                    .unwrap_or(0)
            })
        })
        .and_then(|image| image.get("url"))
        .and_then(|value| value.as_str())
        .map(str::to_string)
}

async fn apple_search(http: &Client, query: &str) -> Option<SongMetadata> {
    let value = get_json(
        http,
        "https://itunes.apple.com/search",
        &[
            ("term", query),
            ("media", "music"),
            ("entity", "song"),
            ("limit", APPLE_RESULT_LIMIT),
            ("country", "ID"),
        ],
    )
    .await?;
    let results = value.get("results")?.as_array()?;
    // Items without an artist name are skipped, as before the mapper existed.
    pick_best(
        results
            .iter()
            .filter(|item| item.get("artistName").and_then(|value| value.as_str()).is_some())
            .filter_map(metadata_from_itunes_item),
        |meta| candidate_score(&meta.title, &meta.artist, meta.duration, query),
    )
}

async fn deezer_search(http: &Client, query: &str) -> Option<SongMetadata> {
    let value = get_json(http, "https://api.deezer.com/search", &[("q", query)]).await?;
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

fn result_title(result: &songbird::input::metadata::YoutubeDlOutput) -> &str {
    result
        .title
        .as_deref()
        .or(result.track.as_deref())
        .unwrap_or("")
}

fn result_artist(result: &songbird::input::metadata::YoutubeDlOutput) -> &str {
    result
        .artist
        .as_deref()
        .or(result.uploader.as_deref())
        .unwrap_or("")
}

/// Watch-page link when yt-dlp reports one; fall back to the stream URL.
fn result_url(webpage_url: Option<String>, url: String) -> String {
    webpage_url.unwrap_or(url)
}

async fn playable_search(
    http: &Client,
    ytdl_args: &[String],
    query: &str,
    canonical: Option<&SongMetadata>,
) -> Result<(songbird::input::metadata::YoutubeDlOutput, &'static str), String> {
    let key = search_cache_key(query, canonical);
    if let Some(hit) = search_cache_get(&key)
        && hit.matches(canonical, query)
    {
        return Ok((hit.clone().into_result(), hit.source));
    }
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
        let best = pick_best(
            results.into_iter().filter(|result| {
                let duration = result.duration.and_then(duration_from_seconds);
                search_result_is_usable(result_title(result), duration, canonical, query)
                    && canonical.is_none_or(|meta| {
                        !result_artist(result).trim().is_empty()
                            || title_represents_metadata(
                                title_without_artist_prefix(&meta.artist, result_title(result)),
                                &meta.title,
                            )
                    })
            }),
            |result| {
                let artist = result_artist(result);
                candidate_score(
                    title_without_artist_prefix(artist, result_title(result)),
                    artist,
                    result.duration.and_then(duration_from_seconds),
                    query,
                )
            },
        );
        if let Some(result) = best {
            if let Some(hit) = SearchHit::from_result(&result, source) {
                search_cache_put(&key, hit);
            }
            return Ok((result, source));
        }
    }
    Err("Lagu tidak ditemukan atau hasilnya tidak sesuai.".to_string())
}

fn metadata_title(meta: &SongMetadata) -> String {
    format_canonical_query(&meta.artist, &meta.title)
}

async fn lookup_metadata(http: &Client, query: &str) -> Option<SongMetadata> {
    let key = cache_key(query);
    if let Some(cached) = metadata_cache_get(&key) {
        return Some(cached);
    }
    let found = fetch_metadata(http, query).await;
    if let Some(metadata) = found.as_ref() {
        metadata_cache_put(key, metadata);
    }
    found
}

async fn fetch_metadata(http: &Client, query: &str) -> Option<SongMetadata> {
    let apple = apple_search(http, query).await;
    if apple.as_ref().is_some_and(metadata_complete) {
        return apple;
    }
    let deezer = deezer_search(http, query).await;
    match (apple, deezer) {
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
    }
}

/// Warms the catalogue metadata cache without touching yt-dlp, so a later
/// `resolve_query` skips the Apple/Deezer round trips but still extracts the
/// stream itself.
pub async fn prefetch_metadata(http: &Client, query: &str) {
    let query = query.trim();
    if !query.is_empty() {
        let _ = lookup_metadata(http, query).await;
    }
}

/// Warms the metadata and search caches for a queued track. `playable_search`
/// keeps identity fields only, so no stream URL is held; a later `/play` of the
/// same canonical query returns from cache, and playback still extracts fresh.
///
/// ponytail: the resolve-cache TTL (10 min) bounds reuse; pre-extracting audio
/// needs songbird to expose a reusable stream slot, which it does not.
pub async fn prefetch_query(http: &Client, ytdl_args: &[String], query: &str) {
    let query = query.trim();
    if !query.is_empty() {
        let _ = tokio::join!(
            prefetch_metadata(http, query),
            playable_search(http, ytdl_args, query, None)
        );
    }
}

fn track_from_result(
    result: songbird::input::metadata::YoutubeDlOutput,
    source: &'static str,
    metadata: Option<SongMetadata>,
) -> ResolvedTrack {
    let result_title = match result_title(&result) {
        "" => metadata
            .as_ref()
            .map(metadata_title)
            .unwrap_or_else(|| "Lagu".to_string()),
        text => text.to_string(),
    };
    let duration = result.duration.and_then(duration_from_seconds);
    let track_url = result_url(result.webpage_url, result.url);
    ResolvedTrack {
        album: metadata.as_ref().and_then(|meta| meta.album.clone()),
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
            &track_url,
        ),
        url: track_url,
        source,
    }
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

/// Highest-scoring candidate; ties keep the earliest (source order wins).
fn pick_best<T>(items: impl IntoIterator<Item = T>, score: impl Fn(&T) -> i32) -> Option<T> {
    let mut best: Option<(i32, T)> = None;
    for item in items {
        let value = score(&item);
        if best.as_ref().is_none_or(|(best_score, _)| value > *best_score) {
            best = Some((value, item));
        }
    }
    best.map(|(_, item)| item)
}

/// Ranking for search candidates: exact title-word match beats partial
/// overlap, an artist named in the query boosts the score, and a plausible
/// song duration acts as a tie-break.
fn candidate_score(title: &str, artist: &str, duration: Option<Duration>, query: &str) -> i32 {
    let query_words = meaningful_words(query);
    let title_words = meaningful_words(title);
    if query_words.is_empty() || title_words.is_empty() {
        return 0;
    }
    let artist_words = meaningful_words(artist);
    let artist_matches = !artist_words.is_empty()
        && artist_words.iter().all(|word| query_words.contains(word));
    let query_title_words: Vec<String> = if artist_matches {
        query_words
            .iter()
            .filter(|word| !artist_words.contains(word))
            .cloned()
            .collect()
    } else {
        query_words.clone()
    };
    // Query named only the artist; fall back to the full query for the title.
    let query_title_words = if query_title_words.is_empty() {
        query_words
    } else {
        query_title_words
    };
    let matched = query_title_words
        .iter()
        .filter(|word| title_words.contains(word))
        .count();
    if matched == 0 {
        return 0;
    }
    let mut score = if matched == query_title_words.len() {
        100
    } else {
        matched as i32 * 80 / query_title_words.len() as i32
    };
    if title_words.len() == query_title_words.len()
        && title_words.iter().all(|word| query_title_words.contains(word))
    {
        score += 40;
    }
    if artist_matches {
        score += 20;
    }
    if duration
        .is_some_and(|value| (Duration::from_secs(30)..=Duration::from_secs(600)).contains(&value))
    {
        score += 2;
    }
    score
}

pub(crate) fn title_without_artist_prefix<'a>(artist: &str, title: &'a str) -> &'a str {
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

fn speculative_matches_metadata(
    title: &str,
    artist: &str,
    duration: Option<Duration>,
    metadata: &SongMetadata,
) -> bool {
    search_result_is_usable(title, duration, Some(metadata), &metadata_title(metadata))
        && if artist.trim().is_empty() {
            title_represents_metadata(
                title_without_artist_prefix(&metadata.artist, title),
                &metadata.title,
            )
        } else {
            artist_words_match(artist, &metadata.artist)
        }
}

fn artist_words_match(candidate: &str, canonical: &str) -> bool {
    let mut candidate_words = meaningful_words(candidate);
    let mut canonical_words = meaningful_words(canonical);
    candidate_words.sort();
    canonical_words.sort();
    !candidate_words.is_empty() && candidate_words == canonical_words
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
    let raw_key = cache_key(query);
    if let Some(cached) = cache_get(&raw_key) {
        return Ok(cached);
    }
    let (metadata, speculative) = if let Some((artist, title)) = artist_title_query(query) {
        // Manual `artist - title` input is trusted as canonical: skipping the
        // Apple/Deezer round trip keeps the hot `/play` path to one yt-dlp
        // search. Tradeoff: no album or artwork enrichment, and an input that
        // merely contains " - " is filtered as typed; `/play <artist> <title>`
        // is the correction path when a bare title is mis-detected.
        let metadata = SongMetadata {
            artist: artist.to_string(),
            title: title.to_string(),
            album: None,
            duration: None,
            thumbnail: None,
        };
        let canonical_query = metadata_title(&metadata);
        let key = cache_key(&canonical_query);
        if let Some(cached) = cache_get(&key) {
            return Ok(cached);
        }
        let speculative = playable_search(http, ytdl_args, &canonical_query, Some(&metadata)).await;
        (Some(metadata), speculative)
    } else {
        let (metadata, speculative) = tokio::join!(
            lookup_metadata(http, query),
            playable_search(http, ytdl_args, query, None)
        );
        (metadata, speculative)
    };

    let canonical_query = metadata
        .as_ref()
        .map(metadata_title)
        .unwrap_or_else(|| query.to_string());
    let key = cache_key(&canonical_query);
    if key != raw_key
        && let Some(cached) = cache_get(&key)
    {
        return Ok(cached);
    }

    let (result, source) = match speculative {
        Ok((result, source)) => {
            let title = result_title(&result);
            let artist = result_artist(&result);
            let duration = result.duration.and_then(duration_from_seconds);
            if metadata
                .as_ref()
                .is_none_or(|meta| speculative_matches_metadata(title, artist, duration, meta))
            {
                (result, source)
            } else {
                playable_search(http, ytdl_args, &canonical_query, metadata.as_ref()).await?
            }
        }
        Err(_) if metadata.is_some() => {
            playable_search(http, ytdl_args, &canonical_query, metadata.as_ref()).await?
        }
        Err(error) => return Err(error),
    };
    let track = track_from_result(result, source, metadata);
    cache_put(key.clone(), &track);
    if raw_key != key {
        cache_put(raw_key, &track);
    }
    Ok(track)
}

/// Stream source label for a direct link, doubling as the accepted-host list.
/// Order matters: `music.youtube.com` also contains `youtube.com`.
fn direct_source(url: &str) -> Option<&'static str> {
    [
        ("music.youtube.com", "YouTube Music"),
        ("youtube.com", "YouTube"),
        ("youtu.be", "YouTube"),
        ("soundcloud.com", "SoundCloud"),
        ("deezer.com", "Deezer"),
    ]
    .into_iter()
    .find_map(|(host, label)| url.contains(host).then_some(label))
}

/// Extracts `(type, id)` from a Spotify link, ignoring query, fragment, and locale prefix.
fn spotify_link(url: &str) -> Option<(&'static str, &str)> {
    const KINDS: [&str; 4] = ["track", "album", "playlist", "artist"];
    let start = url.find("open.spotify.com/")? + "open.spotify.com/".len();
    let path = url[start..].split(['?', '#']).next()?;
    let mut segments = path.split('/').filter(|segment| !segment.is_empty());
    let id = segments.next_back()?;
    let kind = segments.find(|segment| KINDS.iter().any(|kind| segment.eq_ignore_ascii_case(kind)))?;
    let kind = KINDS
        .iter()
        .find(|candidate| kind.eq_ignore_ascii_case(candidate))?;
    id.bytes()
        .all(|byte| byte.is_ascii_alphanumeric())
        .then_some((*kind, id))
}

/// Resolve a supported direct URL, enriching Apple Music and Spotify links.
pub async fn resolve_url(
    http: &Client,
    ytdl_args: &[String],
    url: &str,
) -> Result<ResolvedTrack, String> {
    let lower = url.to_lowercase();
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
        let meta = metadata_from_itunes_item(item)
            .ok_or_else(|| "Judul lagu tidak tersedia.".to_string())?;
        let query = metadata_title(&meta);
        let (result, source) = playable_search(http, ytdl_args, &query, Some(&meta)).await?;
        return Ok(ResolvedTrack {
            title: query,
            url: result_url(result.webpage_url, result.url),
            duration: meta.duration,
            thumbnail: meta.thumbnail,
            source,
            album: meta.album,
        });
    }
    if lower.contains("open.spotify.com") {
        let (kind, id) = spotify_link(url)
            .ok_or_else(|| "Tautan Spotify tidak memuat ID lagu.".to_string())?;
        let html = http
            .get(format!("https://open.spotify.com/embed/{kind}/{id}"))
            .timeout(METADATA_TIMEOUT)
            .send()
            .await
            .map_err(|_| "Metadata lagu tidak dapat diambil.".to_string())?
            .text()
            .await
            .map_err(|_| "Metadata lagu tidak dapat dibaca.".to_string())?;
        let meta = spotify_metadata_from_embed(&html).map_err(str::to_string)?;
        let query = metadata_title(&meta);
        let (result, source) = playable_search(http, ytdl_args, &query, Some(&meta)).await?;
        return Ok(ResolvedTrack {
            title: query,
            url: result_url(result.webpage_url, result.url),
            duration: meta.duration,
            thumbnail: meta.thumbnail,
            source,
            album: meta.album,
        });
    }
    let Some(source) = direct_source(&lower) else {
        return Err("Tautan musik tidak didukung.".to_string());
    };
    let mut ytdl = YoutubeDl::new(http.clone(), url.to_string()).user_args(ytdl_args.to_vec());
    let mut results = ytdl
        .query(1)
        .await
        .map_err(|_| "Tautan lagu tidak dapat dibuka.".to_string())?;
    let result = results
        .pop()
        .ok_or_else(|| "Tautan lagu tidak menghasilkan audio.".to_string())?;
    let title = match result_title(&result) {
        "" => "Lagu".to_string(),
        text => text.to_string(),
    };
    let duration = result.duration.and_then(duration_from_seconds);
    if !looks_like_song(&title, duration) {
        return Err("Tautan mengarah ke konten yang bukan lagu.".to_string());
    }
    Ok(ResolvedTrack {
        title,
        url: result_url(result.webpage_url, result.url),
        duration,
        thumbnail: result.thumbnail,
        source,
        album: None,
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
        for title in NON_SONG_MARKERS {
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
    fn artist_title_query_uses_the_user_text_as_canonical_metadata() {
        let (artist, title) = artist_title_query("  Artist - Song  ").expect("artist and title");
        assert_eq!((artist, title), ("Artist", "Song"));
        assert!(artist_title_query("Song").is_none());
        assert!(artist_title_query("Artist - ").is_none());
        assert!(artist_title_query(" - Song").is_none());
    }

    #[test]
    fn apple_metadata_is_complete_only_with_album_and_duration() {
        let complete = SongMetadata {
            title: "Song".to_string(),
            artist: "Artist".to_string(),
            album: Some("Album".to_string()),
            duration: Some(Duration::from_secs(180)),
            thumbnail: None,
        };
        assert!(metadata_complete(&complete));
        let mut missing_album = complete.clone();
        missing_album.album = None;
        assert!(!metadata_complete(&missing_album));
        let mut missing_duration = complete;
        missing_duration.duration = None;
        assert!(!metadata_complete(&missing_duration));
    }

    #[test]
    fn speculative_match_rejects_a_different_artist() {
        let meta = SongMetadata {
            title: "Song".to_string(),
            artist: "Artist".to_string(),
            album: None,
            duration: Some(Duration::from_secs(180)),
            thumbnail: None,
        };
        assert!(speculative_matches_metadata("Song", "Artist", Some(Duration::from_secs(180)), &meta));
        assert!(!speculative_matches_metadata("Song", "Other Artist", Some(Duration::from_secs(180)), &meta));
        assert!(!speculative_matches_metadata("Totally Different", "Artist", Some(Duration::from_secs(180)), &meta));
        assert!(!speculative_matches_metadata("Song", "Artist", Some(Duration::from_secs(400)), &meta));
    }

    #[test]
    fn artistless_candidate_must_represent_the_metadata_title() {
        let meta = SongMetadata {
            title: "Hujan".to_string(),
            artist: "Utopia".to_string(),
            album: None,
            duration: Some(Duration::from_secs(236)),
            thumbnail: None,
        };
        let duration = Some(Duration::from_secs(236));
        // The flat YouTube Music row that won the wrong pick has no artist and
        // pads the title, so one shared word is not enough.
        assert!(!speculative_matches_metadata(
            "Suara Hujan Untuk Relaksasi Tidur, Bersantai, Fokus",
            "",
            duration,
            &meta
        ));
        // A title that covers the metadata title stays usable without an artist.
        assert!(speculative_matches_metadata("Hujan", "", duration, &meta));
        assert!(speculative_matches_metadata(
            "Utopia - Hujan",
            "",
            duration,
            &meta
        ));
        assert!(speculative_matches_metadata(
            "Hujan (Official Audio)",
            "",
            duration,
            &meta
        ));
    }

    #[test]
    fn artistless_candidate_ignores_metadata_qualifiers() {
        let duration = Some(Duration::from_secs(236));
        let qualified = |title: &str| SongMetadata {
            title: title.to_string(),
            artist: "Utopia".to_string(),
            album: None,
            duration,
            thumbnail: None,
        };
        for metadata_title in [
            "Hujan (feat. Ariel)",
            "Hujan (Remastered 2011)",
            "Hujan [Live]",
        ] {
            assert!(speculative_matches_metadata(
                "Hujan",
                "",
                duration,
                &qualified(metadata_title)
            ));
        }
        assert!(speculative_matches_metadata(
            "Bohemian Rhapsody",
            "",
            duration,
            &qualified("Bohemian Rhapsody (Remastered 2011)")
        ));
        // Stripping metadata qualifiers must not let a padded noise title through.
        assert!(!speculative_matches_metadata(
            "Suara Hujan Untuk Relaksasi Tidur, Bersantai, Fokus",
            "",
            duration,
            &qualified("Hujan (feat. Ariel)")
        ));
    }

    fn ytdl_result(
        title: &str,
        artist: &str,
        duration: Option<f64>,
        webpage_url: Option<&str>,
        url: &str,
    ) -> songbird::input::metadata::YoutubeDlOutput {
        songbird::input::metadata::YoutubeDlOutput {
            artist: Some(artist.to_string()),
            album: None,
            channel: None,
            duration,
            filesize: None,
            http_headers: None,
            release_date: None,
            thumbnail: None,
            title: Some(title.to_string()),
            track: None,
            upload_date: None,
            uploader: None,
            url: url.to_string(),
            webpage_url: webpage_url.map(str::to_string),
            protocol: None,
        }
    }

    #[test]
    fn search_cache_key_normalizes_query_and_separates_canonical_filter() {
        let meta = SongMetadata {
            title: "Song".to_string(),
            artist: "Artist".to_string(),
            album: None,
            duration: None,
            thumbnail: None,
        };
        assert_eq!(search_cache_key("  Artist - Song ", None), "artist - song");
        assert_eq!(
            search_cache_key("Artist - Song", None),
            search_cache_key("  artist - song  ", None)
        );
        assert_ne!(
            search_cache_key("Artist - Song", Some(&meta)),
            search_cache_key("Artist - Song", None),
            "a canonical filter changes which hit is cached"
        );
    }

    #[test]
    fn search_hit_keeps_the_watch_page_and_reapplies_the_filter() {
        let meta = SongMetadata {
            title: "Song".to_string(),
            artist: "Artist".to_string(),
            album: None,
            duration: Some(Duration::from_secs(200)),
            thumbnail: None,
        };
        let result = ytdl_result(
            "Song",
            "Artist",
            Some(200.0),
            Some("https://www.youtube.com/watch?v=abc"),
            "https://rr1---sn.googlevideo.com/videoplayback?expire=1",
        );
        let hit = SearchHit::from_result(&result, "YouTube Music").expect("cacheable hit");
        assert!(hit.matches(Some(&meta), "Artist - Song"));
        let restored = hit.into_result();
        assert_eq!(restored.url, "https://www.youtube.com/watch?v=abc");
        assert_eq!(
            restored.webpage_url.as_deref(),
            Some("https://www.youtube.com/watch?v=abc")
        );
    }

    #[test]
    fn search_hit_rejects_an_expiring_stream_url() {
        let result = ytdl_result(
            "Song",
            "Artist",
            Some(200.0),
            None,
            "https://rr1---sn.googlevideo.com/videoplayback?expire=1",
        );
        assert!(SearchHit::from_result(&result, "YouTube Music").is_none());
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
            album: None,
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
    #[test]
    fn candidate_score_exact_title_beats_partial_and_superset() {
        let query = "Midnight City";
        let duration = Some(Duration::from_secs(240));
        let exact = candidate_score("Midnight City", "M83", duration, query);
        let partial = candidate_score("Midnight", "M83", duration, query);
        let superset = candidate_score("Midnight City Nights", "M83", duration, query);
        assert!(exact > partial, "exact {exact} should beat partial {partial}");
        assert!(
            exact > superset,
            "exact {exact} should beat superset {superset}"
        );
    }

    #[test]
    fn candidate_score_artist_in_query_beats_same_title_other_artist() {
        let ghazali = candidate_score(
            "Amnesia",
            "Al Ghazali",
            Some(Duration::from_secs(218)),
            "Amnesia Al Ghazali",
        );
        let woodz = candidate_score(
            "Amnesia",
            "WOODZ",
            Some(Duration::from_secs(199)),
            "Amnesia Al Ghazali",
        );
        assert!(ghazali > woodz, "artist match {ghazali} should beat {woodz}");
    }

    #[test]
    fn pick_best_keeps_first_on_tie_and_artist_query_picks_match() {
        // Bare "Amnesia": exact-title hits tie, so source order (country=ID) decides.
        let candidates = [("Amnesia", "Al Ghazali"), ("Amnesia", "WOODZ")];
        let best = pick_best(candidates, |(title, artist)| {
            candidate_score(title, artist, None, "Amnesia")
        });
        assert_eq!(best, Some(("Amnesia", "Al Ghazali")));
        // Artist named in the query must outrank the same title by another artist.
        let best = pick_best(candidates, |(title, artist)| {
            candidate_score(title, artist, None, "Amnesia Al Ghazali")
        });
        assert_eq!(best, Some(("Amnesia", "Al Ghazali")));
    }

    #[test]
    fn direct_links_carry_their_own_source_label() {
        assert_eq!(
            direct_source("https://music.youtube.com/watch?v=x"),
            Some("YouTube Music")
        );
        assert_eq!(
            direct_source("https://www.youtube.com/watch?v=x"),
            Some("YouTube")
        );
        assert_eq!(direct_source("https://youtu.be/x"), Some("YouTube"));
        assert_eq!(
            direct_source("https://soundcloud.com/a/b"),
            Some("SoundCloud")
        );
        assert_eq!(direct_source("https://www.deezer.com/track/1"), Some("Deezer"));
        assert_eq!(direct_source("https://example.com/x"), None);
    }

    #[test]
    fn spotify_embed_metadata_maps_tracks_and_top_tracks() {
        let track_html = r#"<script id="__NEXT_DATA__" type="application/json">{"props":{"pageProps":{"state":{"data":{"entity":{
            "type":"track",
            "title":"Never Gonna Give You Up",
            "artists":[{"name":"Rick Astley","uri":"spotify:artist:0gxyHStUsqpMadRV0Di1Qt"}],
            "duration":213560
        }}}}}}</script>"#;
        let track = spotify_metadata_from_embed(track_html).expect("track embed");
        assert_eq!(track.title, "Never Gonna Give You Up");
        assert_eq!(track.artist, "Rick Astley");
        assert_eq!(track.duration, Some(Duration::from_millis(213560)));

        let artist_html = r#"<script id="__NEXT_DATA__" type="application/json">{"props":{"pageProps":{"state":{"data":{"entity":{
            "type":"artist",
            "title":"Raim Laode",
            "trackList":[{"title":"iqro'","subtitle":"Raim Laode","duration":234229}]
        }}}}}}</script>"#;
        let artist = spotify_metadata_from_embed(artist_html).expect("artist embed");
        assert_eq!(artist.title, "iqro'");
        assert_eq!(artist.artist, "Raim Laode");
        assert_eq!(artist.duration, Some(Duration::from_millis(234229)));

        assert_eq!(
            spotify_link("https://open.spotify.com/artist/5LcNPa8f8bRmZqELgoRFkN?si=b67113cf2da64ee5"),
            Some(("artist", "5LcNPa8f8bRmZqELgoRFkN"))
        );
        assert_eq!(
            spotify_link("https://open.spotify.com/intl-id/album/1ATL5GLyefJaxhQzSPVrLX#frag"),
            Some(("album", "1ATL5GLyefJaxhQzSPVrLX"))
        );
        assert!(spotify_link("https://open.spotify.com/track/").is_none());
    }
}
