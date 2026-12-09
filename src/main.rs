mod audio;
mod catalog;
mod commands;
mod config;
mod hf;
mod instance;
mod panel;
mod queue;
mod web;

use std::sync::Arc;

use serenity::{
    all::{Interaction, VoiceState},
    async_trait,
    model::gateway::Ready,
    prelude::*,
};
use songbird::SerenityInit;
use tracing::{error, info, warn};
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
        match interaction {
            Interaction::Command(command) => {
                commands::handle(&ctx, &command, &self.state).await;
            }
            Interaction::Component(component) => {
                commands::handle_component(&ctx, &component, &self.state).await;
            }
            _ => {}
        }
    }

    async fn voice_state_update(&self, ctx: Context, _old: Option<VoiceState>, new: VoiceState) {
        let Some(guild) = new.guild_id else {
            return;
        };
        let guild_id = guild.get();
        let bot = ctx.cache.current_user().id;

        if new.user_id == bot && new.channel_id.is_none() {
            self.state.forget_unless_active(&ctx, guild_id).await;
            return;
        }

        self.state.forget_if_empty(&ctx, guild_id).await;
    }
}

#[tokio::main]
async fn main() {
    dotenvy::dotenv().ok();

    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    let _instance = match instance::InstanceLock::acquire(instance::PORT) {
        Ok(lock) => lock,
        Err(error) => {
            eprintln!(
                "Rustify sudah berjalan di komputer ini. Hentikan instance lain sebelum menjalankan ulang. (port {}: {error})",
                instance::PORT
            );
            std::process::exit(1);
        }
    };
    let settings = config::Config::from_env();
    let token = settings.token.clone();
    let guild_id = settings.guild_id;
    let state = Shared::new(settings);

    if let Err(error) = web::spawn(Arc::clone(&state)).await {
        warn!("Player web tidak tersedia: {error}");
    }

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
