//! Per-guild playback queue. Pure std only.

use std::collections::VecDeque;
use std::time::Duration;

pub const MAX_TRACKS: usize = 100;
pub const MAX_DURATION: Duration = Duration::from_secs(30 * 60);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueuedTrack {
    pub title: String,
    pub url: String,
    pub requested_by: u64,
    pub duration: Option<Duration>,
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

    /// Advances to the next queued track, discarding the previously playing one.
    /// Returns the new current track, or `None` when nothing was queued.
    pub fn next(&mut self) -> Option<QueuedTrack> {
        self.current = self.pending.pop_front();
        self.current.clone()
    }

    pub fn skip(&mut self) -> Option<QueuedTrack> {
        self.next()
    }

    pub fn clear(&mut self) {
        self.current = None;
        self.pending.clear();
    }

    pub fn len(&self) -> usize {
        self.current.is_some() as usize + self.pending.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn current(&self) -> Option<&QueuedTrack> {
        self.current.as_ref()
    }

    pub fn pending(&self) -> impl Iterator<Item = &QueuedTrack> {
        self.pending.iter()
    }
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
}
