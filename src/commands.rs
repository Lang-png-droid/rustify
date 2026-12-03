use std::sync::Arc;

use serenity::all::{
    ChannelId, Command, CommandDataOptionValue, CommandInteraction, CommandOptionType, Context,
    CreateCommand, CreateCommandOption, CreateInteractionResponse,
    CreateInteractionResponseMessage, EditInteractionResponse, GuildId, Permissions, RoleId,
};
use tracing::error;

use crate::{
    audio::{Playback, Shared},
    queue::{QueueError, MAX_DURATION, MAX_TRACKS},
};

pub fn builders() -> Vec<CreateCommand> {
    vec![
        CreateCommand::new("ping").description("Cek apakah Rustify masih aktif"),
        CreateCommand::new("play").description("Putar lagu dari YouTube").add_option(
            CreateCommandOption::new(
                CommandOptionType::String,
                "query",
                "Judul lagu atau URL YouTube",
            )
            .required(true),
        ),
        CreateCommand::new("skip").description("Lewati lagu yang sedang diputar"),
        CreateCommand::new("pause").description("Jeda lagu yang sedang diputar"),
        CreateCommand::new("resume").description("Lanjutkan lagu yang dijeda"),
        CreateCommand::new("queue").description("Lihat antrian lagu"),
        CreateCommand::new("stop").description("Hentikan pemutaran dan kosongkan antrian"),
        CreateCommand::new("leave").description("Keluarkan Rustify dari kanal suara"),
    ]
}

pub async fn register(ctx: &Context, guild_id: Option<u64>) {
    const NAMES: [&str; 8] = [
        "ping", "play", "skip", "pause", "resume", "queue", "stop", "leave",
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
        "skip" => skip(ctx, command, state).await,
        "pause" => toggle(ctx, command, state, true).await,
        "resume" => toggle(ctx, command, state, false).await,
        "queue" => queue(ctx, command, state).await,
        "stop" => stop(ctx, command, state).await,
        "leave" => leave(ctx, command, state).await,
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
    command.data.options.first().and_then(|option| match &option.value {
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
    let Some(member) = command.member.as_deref() else {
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
                    format!("Gagal memutar lagu: {error}")
                }
            },
            Err(QueueError::Full) => format!("Antrian penuh, maksimal {MAX_TRACKS} lagu."),
            Err(QueueError::TrackTooLong) => format!(
                "Lagu terlalu panjang, maksimal {} menit.",
                MAX_DURATION.as_secs() / 60
            ),
        }
    };
    edit(ctx, command, message).await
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
                },
                _ => "Antrian kosong.".to_string(),
            }
        },
        Err(message) => message.to_string(),
    };
    edit(ctx, command, message).await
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
    let message = {
        let _gate = state.gate(guild).await;
        let has_pending = state
            .queues
            .lock()
            .await
            .get(&guild)
            .is_some_and(|queue| queue.pending().next().is_some());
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
    match message {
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
        },
        Playback::Preparing => {
            return reply(
                ctx,
                command,
                "Lagu sedang disiapkan, coba lagi sebentar.",
                true,
            )
            .await;
        },
        Playback::Playing(handle) => handle,
    };
    let result = if pause { handle.pause() } else { handle.play() };
    let message = match result {
        Ok(()) if pause => "Lagu dijeda.",
        Ok(()) => "Lagu dilanjutkan.",
        Err(error) => return reply(ctx, command, format!("Gagal: {error}"), true).await,
    };
    reply(ctx, command, message, false).await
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
        return reply(ctx, command, "Kamu tidak memiliki izin untuk menghentikan lagu.", true).await;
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
    reply(ctx, command, "Pemutaran dihentikan dan antrian dikosongkan.", false).await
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
        return reply(ctx, command, "Kamu tidak memiliki izin untuk mengeluarkan bot.", true).await;
    }
    {
        let _gate = state.gate(guild).await;
        state.forget(ctx, guild).await;
    }
    reply(ctx, command, "Rustify telah keluar dari kanal suara.", false).await
}
