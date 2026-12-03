use std::{env, time::Duration};

/// How long the bot stays in an empty voice channel.
pub const IDLE_LEAVE_DELAY: Duration = Duration::from_secs(5);

pub struct Config {
    pub token: String,
    pub guild_id: Option<u64>,
    pub dj_role_id: Option<u64>,
    pub ytdlp_cookies: Option<String>,
}

impl Config {
    pub fn from_env() -> Self {
        Self {
            token: env::var("DISCORD_TOKEN")
                .expect("DISCORD_TOKEN is missing"),
            guild_id: env::var("GUILD_ID")
                .ok()
                .map(|id| id.parse().expect("GUILD_ID must be a u64")),
            dj_role_id: env::var("DJ_ROLE_ID").ok().and_then(|id| id.parse().ok()),
            ytdlp_cookies: env::var("YTDLP_COOKIES").ok(),
        }
    }
}
