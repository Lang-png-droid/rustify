mod config;

use serenity::{
    all::{
        Command, CommandInteraction, CreateCommand, CreateInteractionResponse,
        CreateInteractionResponseMessage, GuildId, Interaction,
    },
    async_trait,
    model::gateway::Ready,
    prelude::*,
};
use tracing::{error, info};
use tracing_subscriber::EnvFilter;

struct Handler {
    guild_id: Option<u64>,
}

#[async_trait]
impl EventHandler for Handler {
    async fn ready(&self, ctx: Context, ready: Ready) {
        info!("Rustify is online as {}", ready.user.name);

        let command = CreateCommand::new("ping")
            .description("Check whether Rustify is alive");

        let result = match self.guild_id {
            Some(guild_id) => {
                ctx.http
                    .create_guild_command(GuildId::new(guild_id), &command)
                    .await
            },
            None => Command::create_global_command(&ctx.http, command).await,
        };

        match result {
            Ok(_) => info!("Slash command /ping registered!"),
            Err(err) => error!("Failed to register command: {err}"),
        }
    }

    async fn interaction_create(&self, ctx: Context, interaction: Interaction) {
        if let Interaction::Command(command) = interaction {
            if command.data.name == "ping" {
                if let Err(error) = ping_command(&ctx, &command).await {
                    error!("Ping command error: {error}");
                }
            }
        }
    }
}

async fn ping_command(
    ctx: &Context,
    command: &CommandInteraction,
) -> serenity::Result<()> {
    let response = CreateInteractionResponse::Message(
        CreateInteractionResponseMessage::new()
            .content("Pong! Rustify is alive."),
    );

    command.create_response(&ctx.http, response).await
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

    let config = config::Config::from_env();

    let intents =
        GatewayIntents::GUILDS | GatewayIntents::GUILD_VOICE_STATES;

    let mut client = Client::builder(&config.token, intents)
        .event_handler(Handler {
            guild_id: config.guild_id,
        })
        .await
        .expect("Failed to create Discord client");

    info!("Starting Rustify...");

    if let Err(error) = client.start().await {
        error!("Client error: {error}");
    }
}
