<p align="center">
  <img src="assets/banner.svg" alt="Rustify — Discord music bot in Rust" width="880">
</p>

<p align="center">
  <a href="https://github.com/Lang-png-droid/rustify/blob/main/LICENSE"><img alt="License: MIT" src="https://img.shields.io/github/license/Lang-png-droid/rustify"></a>
  <img alt="Rust 2024 edition" src="https://img.shields.io/badge/rust-2024%20edition-CE422B?logo=rust&logoColor=white">
  <img alt="Discord" src="https://img.shields.io/badge/discord-songbird%200.6-5865F2?logo=discord&logoColor=white">
  <a href="https://github.com/Lang-png-droid/rustify"><img alt="Repository" src="https://img.shields.io/badge/repo-Lang--png--droid%2Frustify-181717?logo=github"></a>
</p>

<p align="center">
  <a href="README.md">English</a> ·
  <a href="README.id.md">Bahasa Indonesia</a> ·
  <a href="README.zh.md">中文</a> ·
  <a href="README.es.md">Español</a> ·
  <a href="README.pt.md">Português</a>
</p>

A Discord music bot written in Rust: song metadata from Apple Music (iTunes) and Deezer, audio from YouTube Music (Songs filter) with SoundCloud fallback via songbird + yt-dlp, with a per-guild queue.

## Prerequisites

- Rust with the MSVC toolchain (`x86_64-pc-windows-msvc`).
- CMake on `PATH` — required to build `libopus`.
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
| `GUILD_ID` | no | Registers the slash commands in that guild instantly instead of globally. |
| `DJ_ROLE_ID` | no | Role allowed to use `/stop`, `/leave`, `/loop`, `/shuffle`, and panel buttons besides Manage Server. |
| `YTDLP_COOKIES` | no | Path to a Netscape cookie file, for age/region-restricted videos. |
| `HF_SPACE` | no | Optional fallback for `/radio`: ID of a public HF Gradio Space, several may be comma-separated as an ordered chain. Leave empty to use only the free Pollinations AI. No token. |

## Running

```sh
cargo run --release
```

If CMake is not on `PATH`, pass its path explicitly:

```sh
CMAKE='C:\Users\USER\scoop\apps\cmake\current\bin\cmake.exe' cargo run --release
```

Only one Rustify instance may run per computer: a second launch exits immediately, so stop the first process before running again (64719 is only an internal guard port, not user configuration).

## Commands

| Command | Description |
| --- | --- |
| `/ping` | Check whether Rustify is still up |
| `/play <query>` | Search for a song by title or link, then add it to the queue |
| `/radio <query>` (optional) | Play follow-up songs similar to a reference song |
| `/skip` | Skip the song currently playing |
| `/pause` | Pause the song currently playing |
| `/resume` | Resume the paused song |
| `/queue` | View the song queue |
| `/stop` | Stop playback and clear the queue |
| `/leave` | Remove Rustify from the voice channel |
| `/loop` | Toggle queue looping |
| `/shuffle` | Shuffle the song order in the queue |

## Behavior

- At most 100 songs in the queue. `/play` searches are capped at 15 minutes; direct YouTube Music/YouTube/SoundCloud links are also rejected when the duration reported by yt-dlp is known and exceeds 15 minutes; Apple Music links use the metadata duration without the 15-minute check; the queue still rejects songs over 30 minutes when their duration is known.
- `/play <query>` takes canonical metadata (title, artist, duration, cover) from Apple Music via the iTunes Search API and Deezer, then looks for audio on YouTube Music first via `music.youtube.com/search` with the Songs filter `sp` and `--playlist-items 1-3`, with SoundCloud's `scsearch3:` as fallback — not the usual `ytsearch:`/`ytsearch3:`. Results whose title contains a music-video marker (`music video`, `musik video`, `video musik`, `official video`, `official mv`, the `mv`/`m/v` tokens, `video klip`/`video clip`) are rejected. The duration is still checked against the canonical metadata (±25 s) when available. Results longer than 15 minutes and titles that are clearly not songs (trailers, reactions, tutorials, full albums, livestreams, podcasts) are also rejected.
- `/play` also accepts Deezer, SoundCloud, YouTube, and YouTube Music links directly. Deezer links cannot be played because yt-dlp rejects DRM and the bot reports that the link cannot be opened; Deezer metadata is still used for `/play`'s canonical metadata search. Apple Music links are metadata only as well. YouTube Music, YouTube, and SoundCloud links play normally, including music-video URLs the user pasted explicitly. Sources outside that list are not supported yet.
- `/radio` uses `text.pollinations.ai` as its main backend (the `openai` model): no token, no SLA, and limited to 1 request per 45 seconds per IP — the next request inside that window is rejected with `402 FREE_LIMIT` until the cooldown ends. Suggestions are verified against Apple Music/Deezer before playing; fake candidates are dropped. If every candidate is fake, `/radio` returns the message "Model hanya menghasilkan lagu yang tidak ditemukan di katalog. Coba lagi." If Pollinations fails, `/radio` tries the Gradio Space at `HF_SPACE` as an ordered fallback (leave `HF_SPACE` empty if unused); if all of them fail and the bot is idle, it plays the song from the queue that is most similar to the reference. If a song is already playing, a `/radio` backend failure does not change playback; the bot only sends a fallback message instead of actually playing a song from the queue.
- When a song ends, the next one is picked from the queue by similarity (same artist, words in the title, similar duration), and tied scores keep queue order; `/shuffle` stays plain random and `/skip` stays FIFO.
- The bot leaves after 5 seconds idle, or when only it remains in the voice channel.
- `/stop`, `/leave`, `/loop`, `/shuffle`, and every panel button require Manage Server or the DJ role.
- The other commands require the caller to be in the bot's voice channel.

## Music Panel

- `/play` creates one persistent panel embed per guild; the panel is updated in place, not re-sent.
- A panel consists of one embed and one row of four buttons; there is no second component row.
- The capitalised status label appears as the embed author: `SEDANG DIPUTAR`, `DIJEDA`, `MENYIAPKAN…`, or `IDLE`. The song title is shown capitalised, spaces/newlines are collapsed into a single space, and it is cut at 80 characters with a trailing `…`; an empty title uses `TANPA JUDUL` (or `MENYIAPKAN LAGU…` while preparing).
- The embed side border represents the state: orange `#F74C00` while playing, blurple `#5865F2` while paused, grey `#8B93A1` while preparing, and charcoal `#2B2D31` while idle. The embed background and text colours stay Discord's.
- The 24-cell progress strip uses 1/8 blocks (`▏▎▍▌▋▊▉`), one `●` playhead, and `m:ss` timestamps at both ends, all inside inline code. When the duration is unknown, the strip puts the playhead in the first cell, fills the rest with `─`, and writes `--:--`.
- Below the strip there is one caption line: `Sisa m:ss` when the duration is known, `Menyiapkan audio` while preparing, or `Durasi belum diketahui` when the duration was never available.
- Metadata (`Diminta oleh <@id>` and `Loop aktif`) appears on one line and is omitted when empty. The thumbnail is only attached when its URL starts with `http://` or `https://`; other URLs are ignored so panel edits do not fail.
- The upcoming songs list sits in the `Berikutnya` field, numbered, at most 3, and the field is omitted when there is no title that can be shown.
- When the queue is empty, the panel shows the author `IDLE`, the title `ANTREAN KOSONG`, and the description `Jalankan /play untuk memutar lagu.` with no strip, thumbnail, or field.
- The song position is refreshed every 10 seconds while playback is running.
- The buttons are text without emoji: `Jeda` while playing / `Lanjut` while paused, `Lewati`, `Loop` / `Loop aktif`, and `Acak`; all of them require the DJ role or Manage Server. While idle all four are disabled, while preparing only `Jeda` is disabled.
- Old panel buttons are rejected — after a restart, `/leave`, or when the bot leaves automatically because of idle — with the ephemeral reply "Panel sudah kedaluwarsa, pakai /play lagi."
- `prototype/panel.html` is a self-contained interactive mockup: four states with side borders matching the palette above, plus a keyboard-operable scrubber in the Playing state, using the same glyph rules as the real panel, and honouring `prefers-reduced-motion`. Discord embeds cannot render an interactive slider; only the text strip refreshed every tick is shown.
- Apple Music links are not played directly: the bot fetches their metadata, then looks for matching audio via the YouTube Music Songs-filter search or SoundCloud.

## File Layout

- `src/queue.rs` — pure queue, unit-tested.
- `src/audio.rs` — songbird + yt-dlp.
- `src/catalog.rs` — iTunes/Deezer metadata search and yt-dlp audio resolution.
- `src/commands.rs` — slash commands.
- `src/config.rs` — environment configuration.
- `src/main.rs` — client setup and event handling.

## Testing

```sh
cargo test --bin rustify
```

Runs 76 unit tests (1 network test marked `#[ignore]`).

The unit tests do not call the network. To test the real `/radio` path run `cargo test --bin rustify radio_pipeline_live -- --ignored --nocapture`. This test needs `yt-dlp` on `PATH` and calls Pollinations as well as Apple Music/Deezer; leave 45 seconds between runs so you do not hit the free limit.

Manual E2E test (needs a Discord account, cannot be run automatically):

1. Fill in `DISCORD_TOKEN` in `.env`, then run `cargo run --release`.
2. Invite the bot to a server and make sure the slash commands appear.
3. Run `/play` for one song, then `/radio` without options.
4. Check that the panel and `/queue` show the follow-up songs.

## License

Distributed under the MIT license. See [LICENSE](LICENSE).

Source code: [github.com/Lang-png-droid/rustify](https://github.com/Lang-png-droid/rustify).
