//! Per-guild playback queue. Pure std only.

use std::collections::VecDeque;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const MAX_TRACKS: usize = 100;
pub const MAX_DURATION: Duration = Duration::from_secs(30 * 60);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueuedTrack {
    pub title: String,
    pub url: String,
    pub requested_by: u64,
    pub duration: Option<Duration>,
    pub thumbnail: Option<String>,
    pub album: Option<String>,
    pub source: &'static str,
}

#[derive(Debug, PartialEq, Eq)]
pub enum QueueError {
    Full,
    TrackTooLong,
}

#[derive(Debug, Default)]
pub struct GuildQueue {
    current: Option<QueuedTrack>,
    pending: VecDeque<QueuedTrack>,
    played: VecDeque<QueuedTrack>,
    looping: bool,
}

impl GuildQueue {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&mut self, track: QueuedTrack) -> Result<(), QueueError> {
        if self.len() >= MAX_TRACKS {
            return Err(QueueError::Full);
        }
        if track.duration.is_some_and(|d| d > MAX_DURATION) {
            return Err(QueueError::TrackTooLong);
        }
        self.pending.push_back(track);
        Ok(())
    }

    /// Advances to the next queued track. With loop enabled, played tracks
    /// return to the back of the queue once `pending` runs dry.
    pub fn next(&mut self) -> Option<QueuedTrack> {
        self.recycle_current();
        self.current = self.pending.pop_front();
        self.current.clone()
    }

    /// Like [`Self::next`], but picks the pending track that continues the
    /// finishing one most smoothly instead of the oldest. Ties keep FIFO order,
    /// and with no positive signal at all the queue behaves exactly like
    /// [`Self::next`].
    ///
    /// The pick is taken before recycling, so a looped queue never selects the
    /// track that just finished as its own successor.
    pub fn next_smooth(&mut self) -> Option<QueuedTrack> {
        let chosen = self.smooth_index();
        self.recycle_current();
        self.current = match chosen {
            Some(index) => self.pending.remove(index),
            None => self.pending.pop_front(),
        };
        self.current.clone()
    }

    /// Removes and returns the pending track that best continues `seed`, a
    /// title rather than a queued track. With no positive signal it takes the
    /// front, like [`Self::next`]. Recycling matches [`Self::next_smooth`].
    pub fn take_closest(&mut self, seed: &str) -> Option<QueuedTrack> {
        let chosen = self.best_index(seed, None);
        self.recycle_current();
        self.current = match chosen {
            Some(index) => self.pending.remove(index),
            None => self.pending.pop_front(),
        };
        self.current.clone()
    }

    /// Index of the smoothest pending track, or `None` when nothing scores
    /// above zero (keep FIFO). Strict `>` keeps the earliest candidate on ties.
    fn smooth_index(&self) -> Option<usize> {
        let from = self.current.as_ref()?;
        self.best_index(&from.title, from.duration)
    }

    /// [`Self::smooth_index`] for an arbitrary `from` track, so callers that
    /// only know a title can score without building a fake track.
    fn best_index(&self, from_title: &str, from_duration: Option<Duration>) -> Option<usize> {
        let mut best: Option<(usize, i32)> = None;
        for (index, candidate) in self.pending.iter().enumerate() {
            let score = smooth_score(from_title, from_duration, candidate);
            if score > 0 && best.is_none_or(|(_, top)| score > top) {
                best = Some((index, score));
            }
        }
        best.map(|(index, _)| index)
    }

    /// Retires the finishing track and, when looping, returns played history to
    /// the queue once `pending` runs dry. Shared by every advance path.
    fn recycle_current(&mut self) {
        if let Some(done) = self.current.take()
            && self.looping
        {
            self.played.push_back(done);
        }
        if self.looping && self.pending.is_empty() && !self.played.is_empty() {
            self.pending = std::mem::take(&mut self.played);
        }
    }

    pub fn skip(&mut self) -> Option<QueuedTrack> {
        self.next()
    }

    /// Toggles queue-wide repeat. Turning it off drops the played history.
    pub fn toggle_loop(&mut self) -> bool {
        self.looping = !self.looping;
        if !self.looping {
            self.played.clear();
        }
        self.looping
    }

    pub fn looping(&self) -> bool {
        self.looping
    }

    /// Fisher-Yates over pending tracks only. `ponytail:` xorshift is enough
    /// for playlist order; add `rand` only if fairness ever matters.
    pub fn shuffle(&mut self) {
        let seed = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|time| time.as_nanos() as u64)
            .unwrap_or(1);
        self.shuffle_with_seed(seed);
    }

    pub fn shuffle_with_seed(&mut self, seed: u64) {
        let mut state = seed | 1;
        for i in (1..self.pending.len()).rev() {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            self.pending.swap(i, (state as usize) % (i + 1));
        }
    }

    #[allow(dead_code)]
    pub fn clear(&mut self) {
        self.current = None;
        self.pending.clear();
        self.played.clear();
    }

    pub fn len(&self) -> usize {
        self.current.is_some() as usize + self.pending.len() + self.played.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Tracks that still have a turn: the current one plus everything pending.
    /// Looped replay history is excluded so the panel count matches the titles it
    /// lists.
    pub fn active_len(&self) -> usize {
        self.current.is_some() as usize + self.pending.len()
    }

    pub fn current(&self) -> Option<&QueuedTrack> {
        self.current.as_ref()
    }

    pub fn pending(&self) -> impl Iterator<Item = &QueuedTrack> {
        self.pending.iter()
    }
}

/// Words too common to signal a musical link.
const IGNORED_WORDS: [&str; 13] = [
    "the", "and", "feat", "ft", "with", "official", "video", "audio", "remix", "live", "mix",
    "edit", "version",
];

/// Artist half of the catalog's `"ARTIST - TITLE"` format, if it has one.
fn artist_of(title: &str) -> Option<&str> {
    let (artist, _) = title
        .split_once(" - ")
        .or_else(|| title.split_once(" – "))?;
    let artist = artist.trim();
    (!artist.is_empty()).then_some(artist)
}

fn shared_words(left: &str, right: &str) -> usize {
    words_of(left)
        .filter(|word| words_of(right).any(|other| other.eq_ignore_ascii_case(word)))
        .count()
}

fn words_of(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !c.is_alphanumeric()).filter(|word| {
        word.len() > 2
            && !IGNORED_WORDS
                .iter()
                .any(|ignored| word.eq_ignore_ascii_case(ignored))
    })
}

/// How well `candidate` continues `from`. Positive means a real signal; zero or
/// below leaves the caller on plain FIFO order.
///
/// `"Song - Live"` parses artist `"Song"`, so the artist bonus stays at or below
/// what title words plus duration can add on their own: a misleading artist
/// alone never outranks a genuinely similar track.
fn smooth_score(from_title: &str, from_duration: Option<Duration>, candidate: &QueuedTrack) -> i32 {
    let mut score = 0;
    if let (Some(a), Some(b)) = (artist_of(from_title), artist_of(&candidate.title))
        && a.eq_ignore_ascii_case(b)
    {
        score += 20;
    }
    score += 5 * shared_words(from_title, &candidate.title).min(3) as i32;
    if let (Some(a), Some(b)) = (from_duration, candidate.duration) {
        let gap = a.abs_diff(b);
        if gap <= Duration::from_secs(15) {
            score += 5;
        } else if gap > Duration::from_secs(600) {
            score -= 5;
        }
    }
    score
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(title: &str, duration: Option<Duration>) -> QueuedTrack {
        QueuedTrack {
            title: title.to_string(),
            url: format!("https://example.com/{title}"),
            requested_by: 1,
            duration,
            thumbnail: None,
            album: None,
            source: "YouTube",
        }
    }

    #[test]
    fn fifo_order() {
        let mut q = GuildQueue::new();
        for t in ["a", "b", "c"] {
            q.push(track(t, None)).unwrap();
        }
        assert_eq!(q.next().unwrap().title, "a");
        assert_eq!(q.next().unwrap().title, "b");
        assert_eq!(q.next().unwrap().title, "c");
        assert_eq!(q.next(), None);
        assert!(q.is_empty());
    }

    #[test]
    fn push_rejects_when_full() {
        let mut q = GuildQueue::new();
        for i in 0..MAX_TRACKS {
            q.push(track(&format!("t{i}"), None)).unwrap();
        }
        assert_eq!(q.push(track("overflow", None)), Err(QueueError::Full));
        assert_eq!(q.len(), MAX_TRACKS);
    }

    #[test]
    fn full_counts_current_plus_pending() {
        let mut q = GuildQueue::new();
        for i in 0..MAX_TRACKS {
            q.push(track(&format!("t{i}"), None)).unwrap();
        }
        q.next().unwrap();
        assert_eq!(q.len(), MAX_TRACKS);
        assert_eq!(q.push(track("x", None)), Err(QueueError::Full));
    }

    #[test]
    fn push_rejects_too_long_track() {
        let mut q = GuildQueue::new();
        let over = MAX_DURATION + Duration::from_secs(1);
        assert_eq!(
            q.push(track("long", Some(over))),
            Err(QueueError::TrackTooLong)
        );
        assert!(q.is_empty());
        q.push(track("exact", Some(MAX_DURATION))).unwrap();
        q.push(track("unknown", None)).unwrap();
        assert_eq!(q.len(), 2);
    }

    #[test]
    fn len_and_is_empty_accounting() {
        let mut q = GuildQueue::new();
        assert!(q.is_empty());
        assert_eq!(q.len(), 0);
        q.push(track("a", None)).unwrap();
        assert_eq!(q.len(), 1);
        assert!(!q.is_empty());
        q.next().unwrap();
        assert_eq!(q.len(), 1);
        assert_eq!(q.current().unwrap().title, "a");
        assert_eq!(q.pending().count(), 0);
        q.next();
        assert_eq!(q.len(), 0);
        assert!(q.is_empty());
    }

    /// Loop history keeps `len` stable but must not inflate the panel count.
    #[test]
    fn active_len_excludes_looped_history() {
        let mut q = GuildQueue::new();
        assert!(q.toggle_loop());
        for t in ["a", "b", "c"] {
            q.push(track(t, None)).unwrap();
        }
        q.next();
        q.next();
        assert_eq!(q.len(), 3);
        assert_eq!(q.active_len(), 2);
        assert_eq!(q.active_len(), q.pending().count() + 1);
    }

    #[test]
    fn skip_with_empty_pending_returns_none() {
        let mut q = GuildQueue::new();
        assert_eq!(q.skip(), None);
        q.push(track("a", None)).unwrap();
        assert_eq!(q.next().unwrap().title, "a");
        assert_eq!(q.skip(), None);
        assert!(q.current().is_none());
        assert!(q.is_empty());
    }

    #[test]
    fn clear_resets_everything() {
        let mut q = GuildQueue::new();
        q.push(track("a", None)).unwrap();
        q.push(track("b", None)).unwrap();
        q.next().unwrap();
        q.clear();
        assert!(q.is_empty());
        assert_eq!(q.len(), 0);
        assert!(q.current().is_none());
        assert_eq!(q.pending().count(), 0);
        assert_eq!(q.next(), None);
    }

    #[test]
    fn loop_replays_the_whole_queue() {
        let mut q = GuildQueue::new();
        assert!(q.toggle_loop());
        for t in ["a", "b", "c"] {
            q.push(track(t, None)).unwrap();
        }
        assert_eq!(q.next().unwrap().title, "a");
        assert_eq!(q.next().unwrap().title, "b");
        assert_eq!(q.next().unwrap().title, "c");
        assert_eq!(q.next().unwrap().title, "a");
        assert_eq!(q.next().unwrap().title, "b");
        assert_eq!(q.len(), 3);
    }

    #[test]
    fn loop_off_discards_history() {
        let mut q = GuildQueue::new();
        q.toggle_loop();
        q.push(track("a", None)).unwrap();
        assert_eq!(q.next().unwrap().title, "a");
        assert!(!q.toggle_loop());
        assert_eq!(q.next(), None);
        assert!(q.is_empty());
    }

    #[test]
    fn shuffle_is_deterministic_and_keeps_pending_set() {
        let mut first = GuildQueue::new();
        let mut second = GuildQueue::new();
        for i in 0..20 {
            first.push(track(&format!("t{i}"), None)).unwrap();
            second.push(track(&format!("t{i}"), None)).unwrap();
        }
        first.shuffle_with_seed(42);
        second.shuffle_with_seed(42);
        let a: Vec<_> = first.pending().map(|t| t.title.as_str()).collect();
        let b: Vec<_> = second.pending().map(|t| t.title.as_str()).collect();
        assert_eq!(a, b);
        let mut sorted = a.clone();
        sorted.sort_unstable();
        assert_eq!(sorted.len(), 20);
        assert!(sorted.windows(2).all(|w| w[0] != w[1]));
    }

    /// With loop on and one track, `pending` is empty but the track is still
    /// its own successor: skip must replay it instead of reporting "nothing".
    #[test]
    fn loop_replays_a_lone_track_from_history() {
        let mut q = GuildQueue::new();
        q.toggle_loop();
        q.push(track("only", None)).unwrap();
        assert_eq!(q.next().unwrap().title, "only");
        assert_eq!(q.pending().count(), 0);
        assert!(q.looping());
        assert!(!q.is_empty());

        let replayed = q.next().unwrap();
        assert_eq!(replayed.title, "only");
        assert_eq!(q.len(), 1);
        assert_eq!(q.current().unwrap().title, "only");

        // Toggling loop off must stop the replay, so the guard above stays honest.
        q.toggle_loop();
        assert_eq!(q.next(), None);
        assert!(q.is_empty());
    }

    #[test]
    fn shuffle_does_not_touch_current() {
        let mut q = GuildQueue::new();
        q.push(track("current", None)).unwrap();
        q.next().unwrap();
        for i in 0..8 {
            q.push(track(&format!("t{i}"), None)).unwrap();
        }
        q.shuffle_with_seed(7);
        assert_eq!(q.current().unwrap().title, "current");
        assert_eq!(q.len(), 9);
    }

    #[test]
    fn next_smooth_prefers_the_same_artist() {
        let mut q = GuildQueue::new();
        q.push(track("Radiohead - Creep", None)).unwrap();
        assert_eq!(q.next().unwrap().title, "Radiohead - Creep");
        q.push(track("Adele - Hello", None)).unwrap();
        q.push(track("radiohead - Karma Police", None)).unwrap();
        q.push(track("Queen - Bohemian Rhapsody", None)).unwrap();

        assert_eq!(q.next_smooth().unwrap().title, "radiohead - Karma Police");
        // Only the chosen element leaves; the rest keep their order.
        let rest: Vec<_> = q.pending().map(|t| t.title.as_str()).collect();
        assert_eq!(rest, ["Adele - Hello", "Queen - Bohemian Rhapsody"]);
    }

    #[test]
    fn take_closest_uses_the_seed_title() {
        let mut q = GuildQueue::new();
        for t in [
            "Adele - Hello",
            "Radiohead - Karma Police",
            "Queen - Bohemian Rhapsody",
        ] {
            q.push(track(t, None)).unwrap();
        }
        assert_eq!(
            q.take_closest("radiohead - Creep").unwrap().title,
            "Radiohead - Karma Police"
        );
        let rest: Vec<_> = q.pending().map(|t| t.title.as_str()).collect();
        assert_eq!(rest, ["Adele - Hello", "Queen - Bohemian Rhapsody"]);
    }

    #[test]
    fn take_closest_falls_back_to_the_front() {
        let mut q = GuildQueue::new();
        for t in ["Adele - Hello", "Nirvana - Lithium"] {
            q.push(track(t, None)).unwrap();
        }
        assert_eq!(q.take_closest("Kraftwerk - Autobahn").unwrap().title, "Adele - Hello");
        assert_eq!(q.pending().count(), 1);
    }

    #[test]
    fn take_closest_without_pending_returns_none() {
        let mut q = GuildQueue::new();
        assert_eq!(q.take_closest("Adele - Hello"), None);
    }

    #[test]
    fn next_smooth_falls_back_to_fifo_without_similarity() {
        let mut q = GuildQueue::new();
        q.push(track("Adele - Hello", None)).unwrap();
        assert_eq!(q.next().unwrap().title, "Adele - Hello");
        for t in [
            "Queen - Bohemian Rhapsody",
            "Nirvana - Lithium",
            "Kraftwerk - Autobahn",
        ] {
            q.push(track(t, None)).unwrap();
        }

        assert_eq!(q.next_smooth().unwrap().title, "Queen - Bohemian Rhapsody");
        assert_eq!(q.next_smooth().unwrap().title, "Nirvana - Lithium");
    }

    #[test]
    fn next_smooth_keeps_fifo_on_equal_scores() {
        let mut q = GuildQueue::new();
        q.push(track("Adele - Hello", None)).unwrap();
        q.next().unwrap();
        q.push(track("Adele - Someone Like You", None)).unwrap();
        q.push(track("Adele - Rolling In The Deep", None)).unwrap();

        // Both share the artist, so the earliest pending element must win.
        assert_eq!(q.next_smooth().unwrap().title, "Adele - Someone Like You");
    }

    #[test]
    fn next_smooth_recycles_history_when_looping() {
        let mut q = GuildQueue::new();
        assert!(q.toggle_loop());
        q.push(track("Adele - Hello", None)).unwrap();
        assert_eq!(q.next_smooth().unwrap().title, "Adele - Hello");
        // Loop on, nothing pending: history must still supply the successor.
        assert_eq!(q.next_smooth().unwrap().title, "Adele - Hello");
        assert_eq!(q.len(), 1);
    }

    /// No current track means nothing to compare against, so the smooth path
    /// degrades to FIFO instead of stranding a queued track.
    #[test]
    fn next_smooth_without_current_stays_fifo() {
        let mut q = GuildQueue::new();
        assert_eq!(q.next_smooth(), None);
        q.push(track("Adele - Hello", None)).unwrap();
        assert_eq!(q.next_smooth().unwrap().title, "Adele - Hello");
        assert!(q.current().is_some());
    }

    /// Catalog titles are Title Case, so the ignore-list must match without
    /// regard to case: `Live` and `The` alone are not a musical link.
    #[test]
    fn next_smooth_ignores_title_case_filler_words() {
        let mut q = GuildQueue::new();
        q.push(track("Adele - Hello (Live)", None)).unwrap();
        q.next().unwrap();
        q.push(track("Nirvana - Lithium", None)).unwrap();
        q.push(track("Queen - Live at Wembley", None)).unwrap();
        assert_eq!(q.next_smooth().unwrap().title, "Nirvana - Lithium");

        let mut q = GuildQueue::new();
        q.push(track("Adele - The Best", None)).unwrap();
        q.next().unwrap();
        q.push(track("Nirvana - Lithium", None)).unwrap();
        q.push(track("Queen - The Show Must Go On", None)).unwrap();
        assert_eq!(q.next_smooth().unwrap().title, "Nirvana - Lithium");
    }
}
