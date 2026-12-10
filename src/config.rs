use std::{env, time::Duration};

/// How long the bot stays in an empty voice channel.
pub const IDLE_LEAVE_DELAY: Duration = Duration::from_secs(180);

fn var(name: &str) -> Option<String> {
    env::var(name).ok().filter(|value| !value.trim().is_empty())
}

pub struct Config {
    pub token: String,
    pub guild_id: Option<u64>,
    pub dj_role_id: Option<u64>,
    pub ytdlp_cookies: Option<String>,
    pub hf_space: String,
}

impl Config {
    pub fn from_env() -> Self {
        Self {
            token: var("DISCORD_TOKEN").expect("DISCORD_TOKEN is missing"),
            guild_id: var("GUILD_ID").map(|id| id.parse().expect("GUILD_ID must be a u64")),
            dj_role_id: var("DJ_ROLE_ID").and_then(|id| id.parse().ok()),
            ytdlp_cookies: var("YTDLP_COOKIES"),
            // Empty means Pollinations only; Spaces are an optional fallback.
            hf_space: var("HF_SPACE").unwrap_or_default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idle_leave_delay_is_three_minutes() {
        assert_eq!(IDLE_LEAVE_DELAY, Duration::from_secs(180));
    }
}
