use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc,
    },
    time::Duration,
};

use reqwest::Client;
use serenity::{
    all::{ChannelId, Context, GuildId},
    async_trait,
};
use songbird::{
    events::{Event, EventContext, EventData, EventHandler, TrackEvent},
    input::YoutubeDl,
    tracks::{Track, TrackHandle},
};
use tokio::{
    sync::{Mutex, OwnedMutexGuard},
    task::JoinHandle,
    time::sleep,
};
use tracing::{error, info, warn};

use crate::{
    config::{self, Config},
    queue::{GuildQueue, QueueError, QueuedTrack},
};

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

pub struct Shared {
    pub config: Arc<Config>,
    pub http: Client,
    pub queues: Arc<Mutex<HashMap<u64, GuildQueue>>>,
    channels: Mutex<HashMap<u64, ChannelId>>,
    playing: Mutex<HashMap<u64, Playing>>,
    timers: Mutex<HashMap<u64, (u64, JoinHandle<()>)>>,
    starts: Mutex<HashMap<u64, Arc<Mutex<()>>>>,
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
            seq: AtomicU64::new(0),
        })
    }

    fn next_seq(&self) -> u64 {
        self.seq.fetch_add(1, Ordering::Relaxed) + 1
    }

    fn ytdl_args(&self) -> Vec<String> {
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
            state.queues.lock().await.remove(&guild);
            state.playing.lock().await.remove(&guild);
            state.channels.lock().await.remove(&guild);
        });

        self.timers.lock().await.insert(guild, (seq, handle));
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
        queues.get_mut(&guild).and_then(GuildQueue::next)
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
        self.playing.lock().await.remove(&guild);
        if let Some(manager) = songbird::get(ctx).await
            && let Some(call) = manager.get(GuildId::new(guild))
        {
            call.lock().await.stop();
        }
    }
}

pub async fn resolve(
    state: &Arc<Shared>,
    query: &str,
    requested_by: u64,
) -> Result<QueuedTrack, String> {
    let (title, url, duration) = if is_url(query) {
        let mut source =
            YoutubeDl::new(state.http.clone(), query.to_string()).user_args(state.ytdl_args());
        let results = source
            .query(1)
            .await
            .map_err(|error| format!("Gagal mengambil lagu: {error}"))?;
        let first = results.into_iter().next().ok_or("Lagu tidak ditemukan.")?;
        (
            first.title.unwrap_or_else(|| query.to_string()),
            first.webpage_url.unwrap_or_else(|| query.to_string()),
            first.duration.map(Duration::from_secs_f64),
        )
    } else {
        let mut source = YoutubeDl::new_search(state.http.clone(), query.to_string())
            .user_args(state.ytdl_args());
        let first = source
            .search(Some(1))
            .await
            .map_err(|error| format!("Gagal mencari lagu: {error}"))?
            .next()
            .ok_or("Lagu tidak ditemukan.")?;
        (
            first.title.unwrap_or_else(|| query.to_string()),
            first.source_url.ok_or("Lagu tidak memiliki URL.")?,
            first.duration,
        )
    };

    Ok(QueuedTrack {
        title,
        url,
        requested_by,
        duration,
    })
}

fn is_url(query: &str) -> bool {
    query.starts_with("http://") || query.starts_with("https://")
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
        song.events
            .add_event(EventData::new(Event::Track(TrackEvent::End), ended), Duration::ZERO);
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
            let _gate = state.gate(guild).await;
            let next = state.advance(guild, seq).await;
            let Some(track) = next else {
                if state.playback(guild).await.is_active() {
                    // A newer generation owns the guild: leave its timer alone.
                    return;
                }
                if failed {
                    warn!("Lagu berhenti karena error di guild {guild}");
                }
                state.start_idle(&ctx, guild).await;
                return;
            };

            let channel = state.channel(guild).await;
            let played = match channel {
                Some(channel) => state.play(&ctx, guild, channel, track).await,
                None => Err("Kanal suara tidak diketahui.".to_string()),
            };
            if let Err(error) = played {
                // The queue already advanced; a failed play would strand an
                // unplayable current track, so drop the whole guild state.
                error!("Gagal memutar lagu berikutnya: {error}");
                state.forget(&ctx, guild).await;
            }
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
}
