# Rustify

Discord music bot written in Rust: YouTube playback through songbird + yt-dlp, with a per-guild queue.

## Requirements

- Rust with the MSVC toolchain (`x86_64-pc-windows-msvc`).
- CMake on `PATH` — the `libopus` build needs it.
- `yt-dlp` on `PATH`.
- A Discord bot token. Invite the bot with the `bot` and `applications.commands` scopes.

The Server Members intent is **not** required. Voice intents are handled by songbird.

## Setup

```sh
cp .env.example .env
```

Then fill in `.env`:

| Variable | Required | Purpose |
| --- | --- | --- |
| `DISCORD_TOKEN` | yes | Bot token. |
| `GUILD_ID` | no | Registers slash commands in that guild instantly instead of globally. |
| `DJ_ROLE_ID` | no | Role allowed to use `/stop` and `/leave` alongside Manage Server. |
| `YTDLP_COOKIES` | no | Path to a Netscape cookie file, for age/region-restricted videos. |

## Run

```sh
cargo run --release
```

If CMake is not on `PATH`, pass it explicitly:

```sh
CMAKE='C:\Users\USER\scoop\apps\cmake\current\bin\cmake.exe' cargo run --release
```

## Commands

| Command | Description |
| --- | --- |
| `/ping` | Cek apakah Rustify masih aktif |
| `/play <query>` | Putar lagu dari YouTube |
| `/skip` | Lewati lagu yang sedang diputar |
| `/pause` | Jeda lagu yang sedang diputar |
| `/resume` | Lanjutkan lagu yang dijeda |
| `/queue` | Lihat antrian lagu |
| `/stop` | Hentikan pemutaran dan kosongkan antrian |
| `/leave` | Keluarkan Rustify dari kanal suara |

## Behaviour

- Maximum 100 tracks in the queue, maximum 30 minutes per track.
- The bot leaves after 5 seconds idle, or when it is alone in the voice channel.
- `/stop` and `/leave` require Manage Server or the DJ role.
- Every other command requires the caller to be in the bot's voice channel.

## Layout

- `src/queue.rs` — pure queue, unit tested.
- `src/audio.rs` — songbird + yt-dlp.
- `src/commands.rs` — slash commands.
- `src/config.rs` — environment configuration.
- `src/main.rs` — client setup and event handling.

## Testing

```sh
cargo test --bin rustify
```

Runs the 7 queue unit tests.
