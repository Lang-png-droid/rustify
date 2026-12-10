use std::{sync::Arc, time::Duration};

use serenity::all::{
    ChannelId, Command, CommandDataOptionValue, CommandInteraction, CommandOptionType,
    ComponentInteraction, Context, CreateCommand, CreateCommandOption, CreateInteractionResponse,
    CreateInteractionResponseMessage, EditInteractionResponse, GuildId, Member, Permissions,
    RoleId,
};
use songbird::tracks::{PlayMode, TrackHandle};
use tokio::{task::JoinSet, time::sleep};
use tracing::{error, warn};

use crate::{
    audio::{Playback, Shared, panel_is_current},
    catalog, hf,
    panel::{self, Action},
    queue::{GuildQueue, MAX_DURATION, MAX_TRACKS, QueueError, QueuedTrack},
};

pub fn builders() -> Vec<CreateCommand> {
    vec![
        CreateCommand::new("ping").description("Cek apakah Rustify masih aktif"),
        CreateCommand::new("play")
            .description("Cari dan putar lagu")
            .add_option(
                CreateCommandOption::new(
                    CommandOptionType::String,
                    "query",
                    "Judul lagu atau tautan musik",
                )
                .required(true),
            ),
        CreateCommand::new("radio")
            .description("Putar lagu lanjutan dari lagu yang mirip")
            .add_option(CreateCommandOption::new(
                CommandOptionType::String,
                "query",
                "Judul lagu atau tautan musik",
            )),
        CreateCommand::new("skip").description("Lewati lagu yang sedang diputar"),
        CreateCommand::new("pause").description("Jeda lagu yang sedang diputar"),
        CreateCommand::new("resume").description("Lanjutkan lagu yang dijeda"),
        CreateCommand::new("queue").description("Lihat antrian lagu"),
        CreateCommand::new("stop").description("Hentikan pemutaran dan kosongkan antrian"),
        CreateCommand::new("leave").description("Keluarkan Rustify dari kanal suara"),
        CreateCommand::new("loop").description("Ulangi antrian secara terus-menerus"),
        CreateCommand::new("shuffle").description("Acak urutan antrian"),
    ]
}

pub async fn register(ctx: &Context, guild_id: Option<u64>) {
    // Guild commands shadow global ones, so a stale global set would only leak
    // into other guilds. Clearing it on every startup is idempotent and does not
    // touch guild-scoped commands.
    if guild_id.is_some()
        && let Err(error) = Command::set_global_commands(&ctx.http, Vec::new()).await
    {
        error!("Gagal membersihkan command global: {error}");
    }

    const NAMES: [&str; 11] = [
        "ping", "play", "radio", "skip", "pause", "resume", "queue", "stop", "leave", "loop",
        "shuffle",
    ];
    for (name, builder) in NAMES.into_iter().zip(builders()) {
        let result = match guild_id {
            Some(id) => ctx
                .http
                .create_guild_command(GuildId::new(id), &builder)
                .await
                .map(|_| ()),
            None => Command::create_global_command(&ctx.http, builder)
                .await
                .map(|_| ()),
        };
        if let Err(error) = result {
            error!("Gagal mendaftarkan /{name}: {error}");
        }
    }
}

pub async fn handle(ctx: &Context, command: &CommandInteraction, state: &Arc<Shared>) {
    let result = match command.data.name.as_str() {
        "ping" => reply(ctx, command, "Pong! Rustify masih hidup.", false).await,
        "play" => play(ctx, command, state).await,
        "radio" => radio(ctx, command, state).await,
        "skip" => skip(ctx, command, state).await,
        "pause" => toggle(ctx, command, state, true).await,
        "resume" => toggle(ctx, command, state, false).await,
        "queue" => queue(ctx, command, state).await,
        "stop" => stop(ctx, command, state).await,
        "leave" => leave(ctx, command, state).await,
        "loop" => loop_queue(ctx, command, state).await,
        "shuffle" => shuffle(ctx, command, state).await,
        _ => Ok(()),
    };
    if let Err(error) = result {
        error!("Gagal menangani /{}: {error}", command.data.name);
    }
}

async fn reply(
    ctx: &Context,
    command: &CommandInteraction,
    content: impl Into<String>,
    ephemeral: bool,
) -> serenity::Result<()> {
    let response = CreateInteractionResponseMessage::new()
        .content(content)
        .ephemeral(ephemeral);
    command
        .create_response(&ctx.http, CreateInteractionResponse::Message(response))
        .await
}

async fn edit(
    ctx: &Context,
    command: &CommandInteraction,
    content: impl Into<String>,
) -> serenity::Result<()> {
    command
        .edit_response(&ctx.http, EditInteractionResponse::new().content(content))
        .await
        .map(|_| ())
}

fn guild_id(command: &CommandInteraction) -> Result<u64, &'static str> {
    command
        .guild_id
        .map(GuildId::get)
        .ok_or("Perintah ini hanya bisa dipakai di dalam server.")
}

fn query(command: &CommandInteraction) -> Option<&str> {
    command
        .data
        .options
        .first()
        .and_then(|option| match &option.value {
            CommandDataOptionValue::String(value) => Some(value.as_str()),
            _ => None,
        })
}

fn caller_channel(ctx: &Context, command: &CommandInteraction) -> Option<ChannelId> {
    let guild = ctx.cache.guild(command.guild_id?)?;
    guild
        .voice_states
        .get(&command.user.id)
        .and_then(|state| state.channel_id)
}

/// Callers must share the bot's channel, or be in a voice channel when the bot is idle.
async fn voice_access(ctx: &Context, command: &CommandInteraction) -> Result<ChannelId, String> {
    let Some(channel) = caller_channel(ctx, command) else {
        return Err("Kamu harus bergabung ke kanal suara terlebih dahulu.".to_string());
    };

    if let Some(manager) = songbird::get(ctx).await {
        let guild = guild_id(command)?;
        if let Some(call) = manager.get(GuildId::new(guild))
            && let Some(bot) = call.lock().await.current_channel()
        {
            let bot = ChannelId::new(bot.0.get());
            if bot != channel {
                return Err("Kamu harus berada di kanal suara yang sama dengan bot.".to_string());
            }
        }
    }

    Ok(channel)
}

fn is_dj(command: &CommandInteraction, state: &Arc<Shared>) -> bool {
    member_is_dj(command.member.as_deref(), state)
}

fn member_is_dj(member: Option<&Member>, state: &Arc<Shared>) -> bool {
    let Some(member) = member else {
        return false;
    };
    if member
        .permissions
        .is_some_and(|permissions| permissions.contains(Permissions::MANAGE_GUILD))
    {
        return true;
    }
    state
        .config
        .dj_role_id
        .is_some_and(|role| member.roles.contains(&RoleId::new(role)))
}

async fn play(
    ctx: &Context,
    command: &CommandInteraction,
    state: &Arc<Shared>,
) -> serenity::Result<()> {
    let Some(term) = query(command) else {
        return reply(ctx, command, "Masukkan judul lagu atau URL!", true).await;
    };
    let guild = match guild_id(command) {
        Ok(guild) => guild,
        Err(message) => return reply(ctx, command, message, true).await,
    };
    let channel = match voice_access(ctx, command).await {
        Ok(channel) => channel,
        Err(message) => return reply(ctx, command, message, true).await,
    };

    command.defer(&ctx.http).await?;
    let track = match crate::audio::resolve(state, term, command.user.id.get()).await {
        Ok(track) => track,
        Err(message) => return edit(ctx, command, message).await,
    };

    let message = {
        let _gate = state.gate(guild).await;
        state.cancel_idle(guild).await;
        match state.enqueue(guild, track).await {
            Ok(None) => "Lagu ditambahkan ke antrian.".to_string(),
            Ok(Some(track)) => match state.play(ctx, guild, channel, track).await {
                Ok(()) => "Lagu diputar.".to_string(),
                Err(error) => {
                    state.forget(ctx, guild).await;
                    return edit(ctx, command, format!("Gagal memutar lagu: {error}")).await;
                }
            },
            Err(QueueError::Full) => {
                return edit(
                    ctx,
                    command,
                    format!("Antrian penuh, maksimal {MAX_TRACKS} lagu."),
                )
                .await;
            }
            Err(QueueError::TrackTooLong) => {
                return edit(
                    ctx,
                    command,
                    format!(
                        "Lagu terlalu panjang, maksimal {} menit.",
                        MAX_DURATION.as_secs() / 60
                    ),
                )
                .await;
            }
        }
    };
    // The gate is released: posting the panel may wait on the rate limit.
    state.ensure_panel(ctx, guild, command.channel_id).await;
    edit(ctx, command, message).await
}

/// How many songs `/radio` asks for and resolves.
const RADIO_TRACKS: usize = 3;

fn same_song_title(left: &str, right: &str) -> bool {
    fn title(value: &str) -> &str {
        value
            .rsplit_once(" - ")
            .map_or(value, |(_, title)| title)
            .trim()
    }
    title(left).eq_ignore_ascii_case(title(right))
}

fn available_radio_tracks(queued: usize, suggested: usize) -> usize {
    MAX_TRACKS.saturating_sub(queued).min(suggested)
}

async fn radio(
    ctx: &Context,
    command: &CommandInteraction,
    state: &Arc<Shared>,
) -> serenity::Result<()> {
    let guild = match guild_id(command) {
        Ok(guild) => guild,
        Err(message) => return reply(ctx, command, message, true).await,
    };
    let channel = match voice_access(ctx, command).await {
        Ok(channel) => channel,
        Err(message) => return reply(ctx, command, message, true).await,
    };
    let seed = match query(command) {
        Some(term) if !term.trim().is_empty() => term.trim().to_string(),
        _ => state
            .queues
            .lock()
            .await
            .get(&guild)
            .and_then(|queue| queue.current())
            .map(|track| track.title.clone())
            .unwrap_or_default(),
    };
    if seed.is_empty() {
        return reply(
            ctx,
            command,
            "Belum ada lagu yang diputar. Sebutkan judul atau tautan sebagai acuan.",
            true,
        )
        .await;
    }

    command.defer(&ctx.http).await?;
    let songs = match hf::suggest(&state.http, &state.config, &seed, RADIO_TRACKS).await {
        Ok(songs) => songs,
        Err(error) => {
            return radio_fallback(ctx, command, state, guild, channel, &seed, &error).await;
        }
    };

    let mut checks = JoinSet::new();
    for song in songs {
        let artist = song.artist.clone();
        let title = song.title.clone();
        let http = state.http.clone();
        checks.spawn(async move {
            let known = catalog::is_known_song(&http, &artist, &title).await;
            (song, known)
        });
    }
    let mut known_songs = Vec::with_capacity(RADIO_TRACKS);
    while let Some(joined) = checks.join_next().await {
        if let Ok((song, true)) = joined {
            known_songs.push(song);
        }
    }
    if known_songs.is_empty() {
        return edit(
            ctx,
            command,
            "Model hanya menghasilkan lagu yang tidak ditemukan di katalog. Coba lagi.",
        )
        .await;
    }

    // One task per suggestion: the batch size itself bounds the concurrency.
    let args = state.ytdl_args();
    let mut tasks = JoinSet::new();
    for song in known_songs {
        let http = state.http.clone();
        let args = args.clone();
        tasks.spawn(async move {
            let term = format!("{} - {}", song.artist, song.title);
            catalog::resolve_query(&http, &args, &term).await.ok()
        });
    }
    let mut tracks: Vec<QueuedTrack> = Vec::with_capacity(RADIO_TRACKS);
    while let Some(joined) = tasks.join_next().await {
        let Ok(Some(track)) = joined else {
            continue;
        };
        if track.duration.is_some_and(|d| d > MAX_DURATION)
            || same_song_title(&track.title, &seed)
            || tracks
                .iter()
                .any(|other| other.title.eq_ignore_ascii_case(&track.title))
        {
            continue;
        }
        tracks.push(QueuedTrack {
            title: track.title,
            url: track.url,
            requested_by: command.user.id.get(),
            duration: track.duration,
            thumbnail: track.thumbnail,
            album: track.album,
            source: track.source,
        });
    }
    if tracks.is_empty() {
        return edit(
            ctx,
            command,
            "Model tidak menghasilkan lagu yang bisa diputar. Coba lagi.",
        )
        .await;
    }
    let (available, message) = {
        let _gate = state.gate(guild).await;
        let queued = state
            .queues
            .lock()
            .await
            .get(&guild)
            .map_or(0, GuildQueue::len);
        let available = available_radio_tracks(queued, tracks.len());
        if available == 0 {
            (available, String::new())
        } else {
            tracks.truncate(available);
            let mut message = format!("Radio: menambahkan {available} lagu.");
            for track in &tracks {
                message.push('\n');
                message.push_str(&track.title);
            }
            state.cancel_idle(guild).await;
            let mut first = None;
            for track in tracks {
                match state.enqueue(guild, track).await {
                    Ok(Some(track)) => first = Some(track),
                    Ok(None) => {}
                    Err(_) => unreachable!("queue capacity was checked under the gate"),
                }
            }
            if let Some(track) = first
                && let Err(error) = state.play(ctx, guild, channel, track).await
            {
                state.forget(ctx, guild).await;
                return edit(ctx, command, format!("Gagal memutar lagu: {error}")).await;
            }
            (available, message)
        }
    };
    if available == 0 {
        return edit(
            ctx,
            command,
            format!("Antrian penuh, maksimal {MAX_TRACKS} lagu."),
        )
        .await;
    }
    // The gate is released: posting the panel may wait on the rate limit.
    state.ensure_panel(ctx, guild, command.channel_id).await;
    edit(ctx, command, message).await
}

/// Keeps `/radio` useful when every AI backend is down: plays what the queue
/// already holds instead of dropping the request.
///
/// The pending track closest to `seed` wins (same scoring as `next_smooth`);
/// with no signal the front of the queue goes, and with nothing playing that
/// track is started. A playing guild is left untouched.
async fn radio_fallback(
    ctx: &Context,
    command: &CommandInteraction,
    state: &Arc<Shared>,
    guild: u64,
    channel: ChannelId,
    seed: &str,
    error: &str,
) -> serenity::Result<()> {
    warn!("/radio gagal, memakai antrean: {error}");
    let empty_message = format!("{error} Antrean kosong; pakai /play untuk memilih lagu.");
    let (idle, started) = {
        let _gate = state.gate(guild).await;
        let idle = !state.playback(guild).await.is_active();
        if !idle {
            let empty = state
                .queues
                .lock()
                .await
                .get(&guild)
                .is_none_or(|queue| queue.pending().next().is_none());
            if empty {
                return edit(ctx, command, empty_message).await;
            }
            (false, None)
        } else {
            let next = state
                .queues
                .lock()
                .await
                .get_mut(&guild)
                .and_then(|queue| queue.take_closest(seed));
            let Some(next) = next else {
                return edit(ctx, command, empty_message).await;
            };
            state.cancel_idle(guild).await;
            (true, Some(state.play(ctx, guild, channel, next).await))
        }
    };
    if let Some(Err(error)) = started {
        state.forget(ctx, guild).await;
        return edit(ctx, command, format!("Gagal memutar lagu: {error}")).await;
    }
    if idle {
        state.ensure_panel(ctx, guild, command.channel_id).await;
    }
    edit(
        ctx,
        command,
        format!("{error} Memutar lagu berikutnya dari antrean."),
    )
    .await
}

async fn queue(
    ctx: &Context,
    command: &CommandInteraction,
    state: &Arc<Shared>,
) -> serenity::Result<()> {
    command.defer(&ctx.http).await?;
    let message = match guild_id(command) {
        Ok(guild) => {
            let queues = state.queues.lock().await;
            match queues.get(&guild) {
                Some(queue) if !queue.is_empty() => {
                    let mut lines = Vec::new();
                    if let Some(current) = queue.current() {
                        lines.push(format!("**Sedang diputar:** {}", current.title));
                    }
                    for (index, track) in queue.pending().enumerate() {
                        lines.push(format!("{}. {}", index + 1, track.title));
                    }
                    lines.join("\n")
                }
                _ => "Antrian kosong.".to_string(),
            }
        }
        Err(message) => message.to_string(),
    };
    edit(ctx, command, message).await
}

/// Stops the current track and starts the next pending one.
///
/// `None` means nothing was queued; the panel is refreshed only on a real
/// transition.
async fn skip_core(
    ctx: &Context,
    state: &Arc<Shared>,
    guild: u64,
    channel: ChannelId,
) -> Option<String> {
    let message = {
        let _gate = state.gate(guild).await;
        let has_pending = state.queues.lock().await.get(&guild).is_some_and(|queue| {
            // With loop on, a lone current track is its own successor:
            // `next()` replays it from the played history.
            queue.pending().next().is_some() || (queue.looping() && !queue.is_empty())
        });
        if !has_pending {
            None
        } else {
            state.stop(ctx, guild).await;
            match state.skip(guild).await {
                None => None,
                Some(next) => Some(match state.play(ctx, guild, channel, next).await {
                    Ok(()) => "Lagu dilewati.".to_string(),
                    Err(error) => {
                        state.forget(ctx, guild).await;
                        format!("Gagal memutar lagu berikutnya: {error}")
                    }
                }),
            }
        }
    };
    if message.is_some() {
        state.refresh_panel(ctx, guild).await;
    }
    message
}

async fn skip(
    ctx: &Context,
    command: &CommandInteraction,
    state: &Arc<Shared>,
) -> serenity::Result<()> {
    let guild = match guild_id(command) {
        Ok(guild) => guild,
        Err(message) => return reply(ctx, command, message, true).await,
    };
    let channel = match voice_access(ctx, command).await {
        Ok(channel) => channel,
        Err(message) => return reply(ctx, command, message, true).await,
    };
    match skip_core(ctx, state, guild, channel).await {
        Some(message) => reply(ctx, command, message, false).await,
        None => reply(ctx, command, "Tidak ada lagu berikutnya.", true).await,
    }
}

async fn toggle(
    ctx: &Context,
    command: &CommandInteraction,
    state: &Arc<Shared>,
    pause: bool,
) -> serenity::Result<()> {
    let guild = match guild_id(command) {
        Ok(guild) => guild,
        Err(message) => return reply(ctx, command, message, true).await,
    };
    if let Err(message) = voice_access(ctx, command).await {
        return reply(ctx, command, message, true).await;
    }
    let handle = match state.playback(guild).await {
        Playback::Idle => {
            return reply(ctx, command, "Tidak ada lagu yang sedang diputar.", true).await;
        }
        Playback::Preparing => {
            return reply(
                ctx,
                command,
                "Lagu sedang disiapkan, coba lagi sebentar.",
                true,
            )
            .await;
        }
        Playback::Playing(handle) => handle,
    };
    if let Err(error) = apply_pause(ctx, state, guild, &handle, pause).await {
        return reply(ctx, command, format!("Gagal: {error}"), true).await;
    }
    let message = if pause {
        "Lagu dijeda."
    } else {
        "Lagu dilanjutkan."
    };
    reply(ctx, command, message, false).await
}

/// Songbird applies a mode change on its next mixer tick, so wait one out
/// before refreshing; otherwise the panel renders the previous mode.
const SETTLE: Duration = Duration::from_millis(100);

async fn apply_pause(
    ctx: &Context,
    state: &Arc<Shared>,
    guild: u64,
    handle: &TrackHandle,
    pause: bool,
) -> Result<(), String> {
    let result = if pause { handle.pause() } else { handle.play() };
    result.map_err(|error| error.to_string())?;
    sleep(SETTLE).await;
    if pause {
        state.stop_panel_tick(guild).await;
        // Pausing the last track must not hold the idle timer: arm it under the
        // same "nothing waiting" rule, so a queued track keeps the bot around.
        state.arm_idle(ctx, guild).await;
    } else {
        state.cancel_idle(guild).await;
        state.start_panel_tick(ctx, guild).await;
    }
    state.refresh_panel(ctx, guild).await;
    Ok(())
}

async fn stop(
    ctx: &Context,
    command: &CommandInteraction,
    state: &Arc<Shared>,
) -> serenity::Result<()> {
    let guild = match guild_id(command) {
        Ok(guild) => guild,
        Err(message) => return reply(ctx, command, message, true).await,
    };
    if !is_dj(command, state) {
        return reply(
            ctx,
            command,
            "Kamu tidak memiliki izin untuk menghentikan lagu.",
            true,
        )
        .await;
    }
    {
        let _gate = state.gate(guild).await;
        let mut queues = state.queues.lock().await;
        if let Some(queue) = queues.get_mut(&guild) {
            queue.clear();
        }
        queues.remove(&guild);
        drop(queues);
        state.stop(ctx, guild).await;
        state.start_idle(ctx, guild).await;
    }
    state.refresh_panel(ctx, guild).await;
    reply(
        ctx,
        command,
        "Pemutaran dihentikan dan antrian dikosongkan.",
        false,
    )
    .await
}

async fn leave(
    ctx: &Context,
    command: &CommandInteraction,
    state: &Arc<Shared>,
) -> serenity::Result<()> {
    let guild = match guild_id(command) {
        Ok(guild) => guild,
        Err(message) => return reply(ctx, command, message, true).await,
    };
    if !is_dj(command, state) {
        return reply(
            ctx,
            command,
            "Kamu tidak memiliki izin untuk mengeluarkan bot.",
            true,
        )
        .await;
    }
    {
        let _gate = state.gate(guild).await;
        state.forget(ctx, guild).await;
    }
    reply(
        ctx,
        command,
        "Rustify telah keluar dari kanal suara.",
        false,
    )
    .await
}

async fn loop_queue(
    ctx: &Context,
    command: &CommandInteraction,
    state: &Arc<Shared>,
) -> serenity::Result<()> {
    let guild = match guild_id(command) {
        Ok(guild) => guild,
        Err(message) => return reply(ctx, command, message, true).await,
    };
    if !is_dj(command, state) {
        return reply(
            ctx,
            command,
            "Kamu tidak memiliki izin untuk mengubah mode loop.",
            true,
        )
        .await;
    }
    let looping = {
        let mut queues = state.queues.lock().await;
        // An empty queue still records the mode so the next `/play` honors it.
        queues
            .entry(guild)
            .or_insert_with(GuildQueue::new)
            .toggle_loop()
    };
    state.refresh_panel(ctx, guild).await;
    let message = if looping {
        "Mode loop diaktifkan."
    } else {
        "Mode loop dimatikan."
    };
    reply(ctx, command, message, false).await
}

async fn shuffle(
    ctx: &Context,
    command: &CommandInteraction,
    state: &Arc<Shared>,
) -> serenity::Result<()> {
    let guild = match guild_id(command) {
        Ok(guild) => guild,
        Err(message) => return reply(ctx, command, message, true).await,
    };
    if !is_dj(command, state) {
        return reply(
            ctx,
            command,
            "Kamu tidak memiliki izin untuk mengacak antrian.",
            true,
        )
        .await;
    }
    let shuffled = {
        let mut queues = state.queues.lock().await;
        queues.get_mut(&guild).is_some_and(|queue| {
            let had_pending = queue.pending().next().is_some();
            queue.shuffle();
            had_pending
        })
    };
    if !shuffled {
        return reply(ctx, command, "Antrian kosong, tidak ada yang diacak.", true).await;
    }
    state.refresh_panel(ctx, guild).await;
    reply(ctx, command, "Antrian diacak.", false).await
}

/// Handles the panel's buttons. Unknown components are ignored.
pub async fn handle_component(
    ctx: &Context,
    component: &ComponentInteraction,
    state: &Arc<Shared>,
) {
    let Some(action) = panel::action(&component.data.custom_id) else {
        return;
    };
    let Some(guild) = component.guild_id.map(GuildId::get) else {
        return;
    };
    if !panel_is_current(state.panel_message(guild).await, component.message.id) {
        let response = CreateInteractionResponseMessage::new()
            .content("Panel sudah kedaluwarsa, pakai /play lagi.")
            .ephemeral(true);
        if let Err(error) = component
            .create_response(&ctx.http, CreateInteractionResponse::Message(response))
            .await
        {
            error!("Gagal membalas interaksi tombol: {error}");
        }
        return;
    }
    if !member_is_dj(component.member.as_ref(), state) {
        let response = CreateInteractionResponseMessage::new()
            .content("Kamu tidak memiliki izin untuk mengontrol pemutaran.")
            .ephemeral(true);
        if let Err(error) = component
            .create_response(&ctx.http, CreateInteractionResponse::Message(response))
            .await
        {
            error!("Gagal membalas interaksi tombol: {error}");
        }
        return;
    }
    if let Err(error) = component
        .create_response(&ctx.http, CreateInteractionResponse::Acknowledge)
        .await
    {
        error!("Gagal mengakui interaksi tombol: {error}");
        return;
    }

    match action {
        Action::Pause => toggle_core(ctx, state, guild).await,
        Action::Skip => {
            if let Some(channel) = state.channel(guild).await {
                skip_core(ctx, state, guild, channel).await;
            }
        }
        Action::Loop => {
            let mut queues = state.queues.lock().await;
            queues
                .entry(guild)
                .or_insert_with(GuildQueue::new)
                .toggle_loop();
            drop(queues);
            state.refresh_panel(ctx, guild).await;
        }
        Action::Shuffle => {
            let mut queues = state.queues.lock().await;
            if let Some(queue) = queues.get_mut(&guild) {
                queue.shuffle();
            }
            drop(queues);
            state.refresh_panel(ctx, guild).await;
        }
    }
}

/// Pauses a playing track or resumes a paused one. No-op when idle.
async fn toggle_core(ctx: &Context, state: &Arc<Shared>, guild: u64) {
    match state.playback(guild).await {
        Playback::Playing(handle) => {
            let paused = handle
                .get_info()
                .await
                .is_ok_and(|info| matches!(info.playing, PlayMode::Pause));
            if let Err(error) = apply_pause(ctx, state, guild, &handle, !paused).await {
                error!("Gagal mengubah status jeda di guild {guild}: {error}");
            }
        }
        _ => state.refresh_panel(ctx, guild).await,
    }
}

#[cfg(test)]
mod radio_tests {
    use super::*;

    #[test]
    fn seed_matches_resolved_canonical_title() {
        assert!(same_song_title("Slowdive - Alison", "Alison"));
    }

    #[test]
    fn radio_uses_remaining_queue_capacity() {
        assert_eq!(available_radio_tracks(MAX_TRACKS - 1, 3), 1);
        assert_eq!(available_radio_tracks(MAX_TRACKS, 3), 0);
        assert_eq!(available_radio_tracks(0, 2), 2);
    }
}
