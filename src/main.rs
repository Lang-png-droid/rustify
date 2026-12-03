mod audio;
mod commands;
mod config;
mod queue;

use std::sync::Arc;

use serenity::{
    all::{Interaction, VoiceState},
    async_trait,
    model::gateway::Ready,
    prelude::*,
};
use songbird::SerenityInit;
use tracing::{error, info};
use tracing_subscriber::EnvFilter;

use crate::audio::Shared;

struct Handler {
    guild_id: Option<u64>,
    state: Arc<Shared>,
}

#[async_trait]
impl EventHandler for Handler {
    async fn ready(&self, ctx: Context, ready: Ready) {
        info!("Rustify aktif sebagai {}", ready.user.name);
        commands::register(&ctx, self.guild_id).await;
    }

    async fn interaction_create(&self, ctx: Context, interaction: Interaction) {
        if let Interaction::Command(command) = interaction {
            commands::handle(&ctx, &command, &self.state).await;
        }
    }

    async fn voice_state_update(
        &self,
        ctx: Context,
        _old: Option<VoiceState>,
        new: VoiceState,
    ) {
        let Some(guild) = new.guild_id else {
            return;
        };
        let guild_id = guild.get();
        let bot = ctx.cache.current_user().id;

        if new.user_id == bot && new.channel_id.is_none() {
            self.state.forget(&ctx, guild_id).await;
            return;
        }

        let Some(channel) = self.state.channel(guild_id).await else {
            return;
        };
        let occupied = ctx.cache.guild(guild).is_some_and(|guild| {
            guild
                .voice_states
                .values()
                .any(|state| state.user_id != bot && state.channel_id == Some(channel))
        });

        if occupied {
            self.state.cancel_idle(guild_id).await;
        } else {
            info!("Kanal suara kosong, Rustify keluar dari guild {guild_id}");
            self.state.forget(&ctx, guild_id).await;
        }
    }
}

#[tokio::main]
async fn main() {
    dotenvy::dotenv().ok();

    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    let settings = config::Config::from_env();
    let token = settings.token.clone();
    let guild_id = settings.guild_id;
    let state = Shared::new(settings);

    let intents = GatewayIntents::GUILDS | GatewayIntents::GUILD_VOICE_STATES;

    let mut client = Client::builder(&token, intents)
        .event_handler(Handler {
            guild_id,
            state: Arc::clone(&state),
        })
        .register_songbird()
        .await
        .expect("Gagal membuat klien Discord");

    info!("Menjalankan Rustify...");

    if let Err(error) = client.start().await {
        error!("Klien error: {error}");
    }
}
