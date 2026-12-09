use std::{
    collections::HashMap,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use reqwest::Client;
use serenity::{
    all::{ChannelId, Context, CreateMessage, EditMessage, GuildId, MessageId},
    async_trait,
};
use songbird::{
    events::{Event, EventContext, EventData, EventHandler, TrackEvent},
    input::YoutubeDl,
    tracks::{PlayMode, Track, TrackHandle},
};
use tokio::{
    sync::{Mutex, OwnedMutexGuard},
    task::JoinHandle,
    time::sleep,
};
use tracing::{error, info, warn};

use crate::{
    catalog,
    config::{self, Config},
    panel::{self, PanelView, Status},
    queue::{GuildQueue, QueueError, QueuedTrack},
};

/// How often the panel refreshes while a track is playing.
const PANEL_TICK: Duration = Duration::from_secs(10);
/// Minimum gap between two panel edits for one guild.
const PANEL_MIN_GAP: Duration = Duration::from_secs(1);

/// Where the persistent panel lives. `message: None` means not posted yet.
///
/// `lock` serialises edits for one guild: a refresh that waits on it renders
/// after the previous one finished, so the panel is never overwritten with
/// stale state. Replacing the slot (channel change) replaces the lock, and
/// every refresh re-checks it before touching Discord.
#[derive(Clone)]
struct PanelSlot {
    channel: ChannelId,
    message: Option<MessageId>,
    last_edit: Option<Instant>,
    lock: Arc<Mutex<()>>,
}

struct Playing {
    seq: u64,
    handle: Option<TrackHandle>,
}

pub enum Playback {
    Idle,
    Preparing,
    Playing(TrackHandle),
}

impl Playback {
    /// Whether some generation owns the guild, playing or still starting.
    pub fn is_active(&self) -> bool {
        !matches!(self, Self::Idle)
    }
}

/// Live playback snapshot consumed by the local web player.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    pub title: Option<String>,
    pub position: Duration,
    pub duration: Option<Duration>,
    pub paused: bool,
    pub playing: bool,
    pub queue_len: usize,
}

pub struct Shared {
    pub config: Arc<Config>,
    pub http: Client,
    pub queues: Arc<Mutex<HashMap<u64, GuildQueue>>>,
    channels: Mutex<HashMap<u64, ChannelId>>,
    playing: Mutex<HashMap<u64, Playing>>,
    timers: Mutex<HashMap<u64, (u64, JoinHandle<()>)>>,
    starts: Mutex<HashMap<u64, Arc<Mutex<()>>>>,
    panels: Arc<Mutex<HashMap<u64, PanelSlot>>>,
    panel_ticks: Mutex<HashMap<u64, JoinHandle<()>>>,
    seq: AtomicU64,
}

impl Shared {
    pub fn new(config: Config) -> Arc<Self> {
        Arc::new(Self {
            config: Arc::new(config),
            http: Client::new(),
            queues: Arc::new(Mutex::new(HashMap::new())),
            channels: Mutex::new(HashMap::new()),
            playing: Mutex::new(HashMap::new()),
            timers: Mutex::new(HashMap::new()),
            starts: Mutex::new(HashMap::new()),
            panels: Arc::new(Mutex::new(HashMap::new())),
            panel_ticks: Mutex::new(HashMap::new()),
            seq: AtomicU64::new(0),
        })
    }

    fn next_seq(&self) -> u64 {
        self.seq.fetch_add(1, Ordering::Relaxed) + 1
    }

    /// Live playback state for the local web player.
    pub async fn snapshot(&self, guild: u64) -> Snapshot {
        let (position, paused, playing) = match self.playback(guild).await {
            Playback::Idle => (Duration::ZERO, false, false),
            Playback::Preparing => (Duration::ZERO, false, true),
            Playback::Playing(handle) => match handle.get_info().await {
                Ok(info) => (info.position, matches!(info.playing, PlayMode::Pause), true),
                Err(_) => (Duration::ZERO, false, true),
            },
        };
        let queues = self.queues.lock().await;
        let queue = queues.get(&guild);
        Snapshot {
            title: queue.and_then(|q| q.current()).map(|track| track.title.clone()),
            duration: queue.and_then(|q| q.current()).and_then(|track| track.duration),
            queue_len: queue.map_or(0, GuildQueue::len),
            position,
            paused,
            playing,
        }
    }

    /// Moves playback to `target`. Songbird re-resolves an unseekable HTTP
    /// stream from its retained composer when the target is behind the
    /// current position.
    pub async fn seek(&self, guild: u64, target: Duration) -> Result<(), String> {
        match self.playback(guild).await {
            Playback::Idle => Err("Tidak ada lagu yang sedang diputar.".to_string()),
            Playback::Preparing => Err("Lagu sedang disiapkan.".to_string()),
            Playback::Playing(handle) => handle
                .seek_async(target)
                .await
                .map(|_| ())
                .map_err(|error| format!("Gagal mencari posisi: {error}")),
        }
    }

    pub(crate) fn ytdl_args(&self) -> Vec<String> {
        let mut args = vec![
            "--no-playlist".to_string(),
            // Songbird pins `-f ba[abr>0][vcodec=none]/best`, which skips live
            // HLS audio (unknown bitrate); the VR client still exposes it.
            "--extractor-args".to_string(),
            "youtube:player_client=default,android_vr".to_string(),
        ];
        if let Some(cookies) = &self.config.ytdlp_cookies {
            args.push("--cookies".to_string());
            args.push(cookies.clone());
        }
        args
    }

    pub async fn cancel_idle(&self, guild: u64) {
        if let Some((_, handle)) = self.timers.lock().await.remove(&guild) {
            handle.abort();
        }
    }

    pub async fn start_idle(self: &Arc<Self>, ctx: &Context, guild: u64) {
        self.cancel_idle(guild).await;
        let seq = self.next_seq();
        let weak = Arc::downgrade(self);
        let ctx = ctx.clone();

        let handle = tokio::spawn(async move {
            sleep(config::IDLE_LEAVE_DELAY).await;

            let Some(state) = weak.upgrade() else {
                return;
            };
            // Never hold the gate while sleeping: take it only for the final
            // checks and the cleanup, so a start cannot slip in between.
            let _gate = state.gate(guild).await;
            let current = state
                .timers
                .lock()
                .await
                .get(&guild)
                .is_some_and(|(generation, _)| *generation == seq);
            if !current {
                return;
            }
            // Our generation is registered, so drop the entry on every path: a
            // later `cancel_idle` must never abort this finished task.
            state.timers.lock().await.remove(&guild);
            if state.playback(guild).await.is_active() {
                return;
            }
            let empty = state
                .queues
                .lock()
                .await
                .get(&guild)
                .is_none_or(GuildQueue::is_empty);
            if !empty {
                return;
            }

            if let Some(manager) = songbird::get(&ctx).await
                && let Err(error) = manager.leave(GuildId::new(guild)).await
            {
                warn!("Gagal keluar dari kanal suara: {error}");
            }
            state.clear_idle(guild).await;
        });

        self.timers.lock().await.insert(guild, (seq, handle));
    }

    /// Drops everything the idle timer owns once the bot has left the guild.
    /// The panel slot goes too, so its buttons stop working.
    async fn clear_idle(&self, guild: u64) {
        self.queues.lock().await.remove(&guild);
        self.playing.lock().await.remove(&guild);
        self.channels.lock().await.remove(&guild);
        self.forget_panel(guild).await;
    }

    pub async fn channel(&self, guild: u64) -> Option<ChannelId> {
        self.channels.lock().await.get(&guild).copied()
    }

    /// Push a track, taking it for playback only when the guild is idle.
    ///
    /// The queue lock serialises this against `advance`, so a track that just
    /// finished can never be played twice and a new track is never stranded.
    pub async fn enqueue(
        &self,
        guild: u64,
        track: QueuedTrack,
    ) -> Result<Option<QueuedTrack>, QueueError> {
        let mut queues = self.queues.lock().await;
        let queue = queues.entry(guild).or_insert_with(GuildQueue::new);
        queue.push(track)?;
        if queue.current().is_some() || self.playing.lock().await.contains_key(&guild) {
            return Ok(None);
        }
        Ok(queue.next())
    }

    /// Drop a finished track's generation and take the next queued track.
    ///
    /// Both locks are held while the generation is checked: a stale End must
    /// not consume a newer track's queue slot.
    pub async fn advance(&self, guild: u64, seq: u64) -> Option<QueuedTrack> {
        let mut queues = self.queues.lock().await;
        let mut playing = self.playing.lock().await;
        if playing.get(&guild).is_none_or(|entry| entry.seq != seq) {
            return None;
        }
        playing.remove(&guild);
        queues.get_mut(&guild).and_then(GuildQueue::next_smooth)
    }

    pub async fn skip(&self, guild: u64) -> Option<QueuedTrack> {
        self.queues
            .lock()
            .await
            .get_mut(&guild)
            .and_then(GuildQueue::skip)
    }

    /// Serialises playback starts for one guild.
    /// The map is never pruned: a guild entry is a pointer-sized pair, and
    /// removing it while another caller holds the guard would break the gate.
    pub async fn gate(&self, guild: u64) -> OwnedMutexGuard<()> {
        let gate = Arc::clone(self.starts.lock().await.entry(guild).or_default());
        gate.lock_owned().await
    }

    pub async fn playback(&self, guild: u64) -> Playback {
        match self.playing.lock().await.get(&guild) {
            None => Playback::Idle,
            Some(playing) => match &playing.handle {
                Some(handle) => Playback::Playing(handle.clone()),
                None => Playback::Preparing,
            },
        }
    }
    pub async fn forget(self: &Arc<Self>, ctx: &Context, guild: u64) {
        self.forget_panel(guild).await;
        self.cancel_idle(guild).await;
        self.playing.lock().await.remove(&guild);
        self.channels.lock().await.remove(&guild);
        self.queues.lock().await.remove(&guild);
        if let Some(manager) = songbird::get(ctx).await {
            let _ = manager.leave(GuildId::new(guild)).await;
        }
    }

    /// Forget the guild unless a playback start owns it.
    ///
    /// Only `playing` is consulted, never the serenity cache: the cache lags a
    /// just-finished `manager.join`, so it would report "not in voice" for a
    /// start that already succeeded. An active playback cleans itself up — a
    /// dead connection raises `TrackEvent::Error`, `TrackEnded` advances, and
    /// the idle timer leaves and clears the guild.
    pub async fn forget_unless_active(self: &Arc<Self>, ctx: &Context, guild: u64) {
        let _gate = self.gate(guild).await;
        if self.playback(guild).await.is_active() {
            return;
        }
        self.forget(ctx, guild).await;
    }

    /// Cancel the idle timer when the bot's channel still has a listener, or
    /// forget the guild when it is empty. Re-checked under the gate.
    pub async fn forget_if_empty(self: &Arc<Self>, ctx: &Context, guild: u64) {
        let _gate = self.gate(guild).await;
        let Some(channel) = self.channel(guild).await else {
            return;
        };
        if has_listener(ctx, guild, channel) {
            self.cancel_idle(guild).await;
            return;
        }
        info!("Kanal suara kosong, Rustify keluar dari guild {guild}");
        self.forget(ctx, guild).await;
    }

    pub async fn stop(self: &Arc<Self>, ctx: &Context, guild: u64) {
        self.stop_panel_tick(guild).await;
        self.playing.lock().await.remove(&guild);
        if let Some(manager) = songbird::get(ctx).await
            && let Some(call) = manager.get(GuildId::new(guild))
        {
            call.lock().await.stop();
        }
    }
}

impl Shared {
    /// Snapshot of queue + playback, ready for `panel::render`.
    async fn panel_view(&self, guild: u64) -> PanelView {
        let (status, position) = match self.playback(guild).await {
            Playback::Idle => (Status::Idle, Duration::ZERO),
            Playback::Preparing => (Status::Preparing, Duration::ZERO),
            Playback::Playing(handle) => match handle.get_info().await {
                Ok(info) if matches!(info.playing, PlayMode::Pause) => {
                    (Status::Paused, info.position)
                }
                Ok(info) => (Status::Playing, info.position),
                // The handle died between the map lookup and the query.
                Err(_) => (Status::Playing, Duration::ZERO),
            },
        };

        let mut view = PanelView {
            status,
            position,
            ..PanelView::default()
        };
        view.player_url = crate::web::player_url(guild);
        let queues = self.queues.lock().await;
        if let Some(queue) = queues.get(&guild) {
            if let Some(current) = queue.current() {
                view.title = Some(current.title.clone());
                view.requester = Some(current.requested_by);
                view.duration = current.duration;
                view.thumbnail = current.thumbnail.clone();
            }
            view.next = queue.pending().take(3).map(|t| t.title.clone()).collect();
            view.looping = queue.looping();
        }
        view
    }

    /// Re-reads the guild slot, but only while it still owns `lock`: a channel
    /// change or `/leave` replaces or drops it, and a stale edit must not
    /// resurrect the old message.
    async fn panel_slot(&self, guild: u64, lock: &Arc<Mutex<()>>) -> Option<PanelSlot> {
        self.panels
            .lock()
            .await
            .get(&guild)
            .filter(|slot| Arc::ptr_eq(&slot.lock, lock))
            .cloned()
    }

    /// Posts or edits the guild's panel message.
    ///
    /// Edits are serialised per guild and spaced by `PANEL_MIN_GAP`, so a
    /// burst of transitions cannot overwrite newer state with older state.
    pub async fn refresh_panel(self: &Arc<Self>, ctx: &Context, guild: u64) {
        let Some(lock) = self
            .panels
            .lock()
            .await
            .get(&guild)
            .map(|slot| slot.lock.clone())
        else {
            return;
        };
        let _edit = lock.clone().lock_owned().await;
        let Some(slot) = self.panel_slot(guild, &lock).await else {
            return;
        };
        if let Some(last) = slot.last_edit {
            let wait = PANEL_MIN_GAP.saturating_sub(last.elapsed());
            if !wait.is_zero() {
                sleep(wait).await;
            }
        }
        // Re-read: the wait above may have let a transition land.
        let Some(slot) = self.panel_slot(guild, &lock).await else {
            return;
        };

        let view = self.panel_view(guild).await;
        let (embed, row) = panel::render(&view);
        let mut posted = slot.message;
        let result = match slot.message {
            Some(id) => slot
                .channel
                .edit_message(
                    &ctx.http,
                    id,
                    EditMessage::new().embed(embed).components(vec![row]),
                )
                .await
                .map(|_| ()),
            None => slot
                .channel
                .send_message(
                    &ctx.http,
                    CreateMessage::new().embed(embed).components(vec![row]),
                )
                .await
                .map(|message| posted = Some(message.id)),
        };

        let mut clear = false;
        if let Err(error) = result {
            // The user deleted the panel: repost on the next refresh.
            clear = matches!(
                &error,
                serenity::Error::Http(http)
                    if http.status_code() == Some(reqwest::StatusCode::NOT_FOUND)
            );
            warn!("Gagal memperbarui panel di guild {guild}: {error}");
        }

        let mut panels = self.panels.lock().await;
        if let Some(entry) = panels.get_mut(&guild)
            && Arc::ptr_eq(&entry.lock, &lock)
        {
            entry.last_edit = Some(Instant::now());
            if clear {
                entry.message = None;
            } else if let Some(id) = posted {
                entry.message = Some(id);
            }
        }
    }

    /// The message id of the guild's live panel, if one has been posted.
    pub async fn panel_message(&self, guild: u64) -> Option<MessageId> {
        self.panels
            .lock()
            .await
            .get(&guild)
            .and_then(|slot| slot.message)
    }

    /// Binds the panel to `channel`, reposting when the channel moved.
    pub async fn ensure_panel(self: &Arc<Self>, ctx: &Context, guild: u64, channel: ChannelId) {
        {
            let mut panels = self.panels.lock().await;
            let stale = panels
                .get(&guild)
                .is_none_or(|slot| slot.channel != channel);
            if stale {
                panels.insert(
                    guild,
                    PanelSlot {
                        channel,
                        message: None,
                        last_edit: None,
                        lock: Arc::new(Mutex::new(())),
                    },
                );
            }
        }
        self.refresh_panel(ctx, guild).await;
    }

    /// Keeps the panel's position moving while something plays.
    pub async fn start_panel_tick(self: &Arc<Self>, ctx: &Context, guild: u64) {
        self.stop_panel_tick(guild).await;
        let weak = Arc::downgrade(self);
        let ctx = ctx.clone();
        let handle = tokio::spawn(async move {
            loop {
                sleep(PANEL_TICK).await;
                let Some(state) = weak.upgrade() else {
                    return;
                };
                if !state.panels.lock().await.contains_key(&guild) {
                    return;
                }
                match state.playback(guild).await {
                    // Pause and Idle both stop the ticker; resume restarts it.
                    Playback::Playing(handle) => {
                        let paused = handle
                            .get_info()
                            .await
                            .is_ok_and(|info| matches!(info.playing, PlayMode::Pause));
                        if paused {
                            return;
                        }
                        state.refresh_panel(&ctx, guild).await;
                    }
                    _ => return,
                }
            }
        });
        self.panel_ticks.lock().await.insert(guild, handle);
    }

    pub async fn stop_panel_tick(&self, guild: u64) {
        if let Some(handle) = self.panel_ticks.lock().await.remove(&guild) {
            handle.abort();
        }
    }

    /// Drops the guild's panel slot. The posted message is left as-is.
    pub async fn forget_panel(&self, guild: u64) {
        self.stop_panel_tick(guild).await;
        self.panels.lock().await.remove(&guild);
    }
}

pub async fn resolve(
    state: &Arc<Shared>,
    query: &str,
    requested_by: u64,
) -> Result<QueuedTrack, String> {
    let args = state.ytdl_args();
    let track = if is_url(query) {
        catalog::resolve_url(&state.http, &args, query).await?
    } else {
        catalog::resolve_query(&state.http, &args, query).await?
    };
    info!("Lagu dari {}: {}", track.source, track.title);

    Ok(QueuedTrack {
        title: track.title,
        url: track.url,
        requested_by,
        duration: track.duration,
        thumbnail: track.thumbnail,
    })
}

fn is_url(query: &str) -> bool {
    query.starts_with("http://") || query.starts_with("https://")
}

/// Whether a button click came from the guild's current panel message.
pub fn panel_is_current(current: Option<MessageId>, clicked: MessageId) -> bool {
    current == Some(clicked)
}

/// Whether any non-bot user sits in `channel`.
fn has_listener(ctx: &Context, guild: u64, channel: ChannelId) -> bool {
    let bot = ctx.cache.current_user().id;
    ctx.cache.guild(GuildId::new(guild)).is_some_and(|guild| {
        guild
            .voice_states
            .values()
            .any(|state| state.user_id != bot && state.channel_id == Some(channel))
    })
}

impl Shared {
    /// Advances the guild queue and plays the resulting track.
    ///
    /// A fresh `YoutubeDl` is built for every play: resolved stream URLs expire.
    pub async fn play(
        self: &Arc<Self>,
        ctx: &Context,
        guild: u64,
        channel: ChannelId,
        track: QueuedTrack,
    ) -> Result<(), String> {
        self.cancel_idle(guild).await;
        let manager = songbird::get(ctx)
            .await
            .ok_or("Pengelola suara belum siap.")?;
        let seq = self.next_seq();
        let mut song = Track::from(
            YoutubeDl::new(self.http.clone(), track.url.clone()).user_args(self.ytdl_args()),
        );

        let ended = TrackEnded {
            state: Arc::clone(self),
            ctx: ctx.clone(),
            guild,
            seq,
            failed: false,
        };
        let errored = TrackEnded {
            failed: true,
            ..ended.clone()
        };
        // `Call::play` hands this store to the driver, so handlers added before
        // playback still see an End/Error fired on the very first tick.
        song.events.add_event(
            EventData::new(Event::Track(TrackEvent::End), ended),
            Duration::ZERO,
        );
        song.events.add_event(
            EventData::new(Event::Track(TrackEvent::Error), errored),
            Duration::ZERO,
        );

        let call = manager
            .join(GuildId::new(guild), channel)
            .await
            .map_err(|error| format!("Gagal bergabung ke kanal suara: {error}"))?;
        let mut call = call.lock().await;
        call.deafen(true)
            .await
            .map_err(|error| format!("Gagal mengaktifkan mode deafen: {error}"))?;
        // Register the generation first: the track can end before `play` returns.
        self.playing
            .lock()
            .await
            .insert(guild, Playing { seq, handle: None });
        let handle = call.play(song);
        if let Some(entry) = self.playing.lock().await.get_mut(&guild)
            && entry.seq == seq
        {
            entry.handle = Some(handle);
        }
        drop(call);
        self.channels.lock().await.insert(guild, channel);
        self.start_panel_tick(ctx, guild).await;
        Ok(())
    }
}

#[derive(Clone)]
struct TrackEnded {
    state: Arc<Shared>,
    ctx: Context,
    guild: u64,
    seq: u64,
    failed: bool,
}

#[async_trait]
impl EventHandler for TrackEnded {
    async fn act(&self, _ctx: &EventContext<'_>) -> Option<Event> {
        let state = Arc::clone(&self.state);
        let ctx = self.ctx.clone();
        let guild = self.guild;
        let seq = self.seq;
        let failed = self.failed;
        tokio::spawn(async move {
            // Same gate as `/play` and `/skip`: only one start per guild.
            {
                let _gate = state.gate(guild).await;
                match state.advance(guild, seq).await {
                    None => {
                        if state.playback(guild).await.is_active() {
                            // A newer generation owns the guild: leave it alone.
                            return;
                        }
                        if failed {
                            warn!("Lagu berhenti karena error di guild {guild}");
                        }
                        state.start_idle(&ctx, guild).await;
                    }
                    Some(track) => {
                        let played = match state.channel(guild).await {
                            Some(channel) => state.play(&ctx, guild, channel, track).await,
                            None => Err("Kanal suara tidak diketahui.".to_string()),
                        };
                        if let Err(error) = played {
                            // The queue already advanced; a failed play would strand an
                            // unplayable current track, so drop the whole guild state.
                            error!("Gagal memutar lagu berikutnya: {error}");
                            state.forget(&ctx, guild).await;
                            return;
                        }
                    }
                }
            }
            // Outside the gate: the edit may wait on the panel rate limit.
            state.refresh_panel(&ctx, guild).await;
        });

        Some(Event::Cancel)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shared() -> Arc<Shared> {
        Shared::new(Config {
            token: "test".into(),
            guild_id: None,
            dj_role_id: None,
            ytdlp_cookies: None,
            hf_space: String::new(),
        })
    }

    #[test]
    fn ytdl_args_ask_for_the_vr_client() {
        let args = shared().ytdl_args();
        let at = args
            .iter()
            .position(|arg| arg == "--extractor-args")
            .expect("--extractor-args is missing");
        assert_eq!(args[at + 1], "youtube:player_client=default,android_vr");
    }

    /// A refresh that started before a channel change must not edit the new
    /// panel, and `/leave` must drop the slot so nothing reposts it.
    #[tokio::test]
    async fn stale_panel_lock_loses_the_slot() {
        let state = shared();
        assert_eq!(state.panel_message(7).await, None);
        let first = Arc::new(Mutex::new(()));
        state.panels.lock().await.insert(
            7,
            PanelSlot {
                channel: ChannelId::new(1),
                message: None,
                last_edit: None,
                lock: Arc::clone(&first),
            },
        );
        assert!(state.panel_slot(7, &first).await.is_some());

        let second = Arc::new(Mutex::new(()));
        state.panels.lock().await.insert(
            7,
            PanelSlot {
                channel: ChannelId::new(2),
                message: None,
                last_edit: None,
                lock: Arc::clone(&second),
            },
        );
        assert!(state.panel_slot(7, &first).await.is_none());
        assert_eq!(state.panel_slot(7, &second).await.unwrap().channel.get(), 2);

        state.forget_panel(7).await;
        assert!(state.panel_slot(7, &second).await.is_none());
        assert_eq!(state.panel_message(7).await, None);
    }

    #[test]
    fn only_the_current_panel_message_is_accepted() {
        let live = MessageId::new(42);
        assert!(panel_is_current(Some(live), live));
        assert!(!panel_is_current(Some(MessageId::new(7)), live));
        assert!(!panel_is_current(None, live));
    }

    /// Auto-leave must drop the panel slot too, so the old buttons die with it.
    #[tokio::test]
    async fn idle_cleanup_forgets_the_panel() {
        let state = shared();
        state
            .queues
            .lock()
            .await
            .entry(7)
            .or_insert_with(GuildQueue::new);
        state.channels.lock().await.insert(7, ChannelId::new(1));
        state.panels.lock().await.insert(
            7,
            PanelSlot {
                channel: ChannelId::new(1),
                message: Some(MessageId::new(42)),
                last_edit: None,
                lock: Arc::new(Mutex::new(())),
            },
        );
        state.clear_idle(7).await;
        assert_eq!(state.panel_message(7).await, None);
        assert!(state.channel(7).await.is_none());
        assert!(state.queues.lock().await.get(&7).is_none());
    }
}
