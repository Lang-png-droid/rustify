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

A Discord music bot in Rust: metadata from Apple Music (iTunes) and Deezer, audio from YouTube Music or SoundCloud via songbird + yt-dlp, one queue per guild.

## Quick start

- Rust with the MSVC toolchain (`x86_64-pc-windows-msvc`), `yt-dlp`, and CMake on `PATH` (builds `libopus`).
- Invite the bot with the `bot` and `applications.commands` scopes — no Server Members intent, songbird handles voice.
- Copy `.env.example` to `.env` (`cp .env.example .env`) and fill in:

| Variable | Required | Purpose |
| --- | --- | --- |
| `DISCORD_TOKEN` | yes | Bot token. |
| `GUILD_ID` | no | Registers slash commands in that guild instantly instead of globally. |
| `DJ_ROLE_ID` | no | Role allowed to use `/stop`, `/leave`, `/loop`, `/shuffle`, and panel buttons. |
| `YTDLP_COOKIES` | no | Path to a Netscape cookie file, for age/region-restricted videos. |
| `HF_SPACE` | no | Optional `/radio` fallback: public HF Gradio Space ID, comma-separated as an ordered chain; empty = free Pollinations only. |

Run `cargo run --release`.
If CMake is not on `PATH`, pass it: `CMAKE='C:\Users\USER\scoop\apps\cmake\current\bin\cmake.exe' cargo run --release`.
Only one instance per machine — a second launch exits at once (64719 is only an internal guard port, not user configuration).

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

## How it works

- At most 100 songs in the queue; `/play` searches are capped at 15 minutes and the queue rejects songs over 30 minutes when the duration is known.
- `/play` takes title, artist, duration, and cover from Apple Music (iTunes) and Deezer, then audio from YouTube Music (Songs filter) with SoundCloud fallback.
- `/radio` generates follow-ups with free Pollinations, verified against Apple Music/Deezer, with `HF_SPACE` as fallback.
- `/stop`, `/leave`, `/loop`, `/shuffle`, and panel buttons need Manage Server or the DJ role; the bot leaves after 5 seconds idle.

## Details

<details><summary>Details</summary>

**Search**

- Audio: `music.youtube.com/search`, Songs filter `sp`, `--playlist-items 1-3`.
- Fallback: SoundCloud `scsearch3:` — never `ytsearch:`/`ytsearch3:`.
- Rejected: music-video markers (`music video`, `musik video`, `video musik`, `official video`, `official mv`, `mv`/`m/v`, `video klip`/`video clip`).
- Rejected: over 15 minutes, and non-songs (trailers, reactions, tutorials, full albums, livestreams, podcasts).
- Duration: ±25 s of the canonical metadata when known.
- Links: Deezer and Apple Music are metadata only (yt-dlp rejects DRM).
- Links: YouTube Music, YouTube, and SoundCloud play, including pasted music-video URLs.

**Radio**

- `text.pollinations.ai` (`openai` model), no token, 1 request per 45 seconds per IP.
- Next request inside that window: `402 FREE_LIMIT` until the cooldown ends.
- Candidates are verified against Apple Music/Deezer; fakes are dropped.
- All candidates fake: "Model hanya menghasilkan lagu yang tidak ditemukan di katalog. Coba lagi."
- `HF_SPACE` is an ordered fallback; if all fail while idle, the most similar queued song plays, else only a message.

**Queue**

- The next song is picked by similarity (same artist, words in the title, close duration); ties keep queue order.
- `/shuffle` stays plain random, `/skip` stays FIFO.

**Panel**

- One embed per guild, updated in place, plus one row of buttons.
- Author: `SEDANG DIPUTAR` / `DIJEDA` / `MENYIAPKAN…` / `IDLE`.
- Side border: `#F74C00` playing, `#5865F2` paused, `#8B93A1` preparing, `#2B2D31` idle.
- Strip: 24 cells, `━` for played time, one `●` playhead, blank cells ahead, `m:ss` ends, `--:--` when the duration is unknown.
- Artwork: full-width embed image from iTunes (600×600) or YouTube Music.
- `Player` opens `http://127.0.0.1:64720/{token}/{guild_id}/` on the machine running the bot: live position, draggable seek.
- Caption: `Sisa m:ss` / `Menyiapkan audio` / `Durasi belum diketahui`.
- Title is capped at 80 characters; empty uses `TANPA JUDUL`.
- `Berikutnya` lists up to 3; an empty queue shows `ANTREAN KOSONG` and `Jalankan /play untuk memutar lagu.`.
- Buttons: `Jeda`/`Lanjut`, `Lewati`, `Loop`/`Loop aktif`, `Acak`; a `Player` link is added when the local player is up.
- A stale panel replies "Panel sudah kedaluwarsa, pakai /play lagi."
- Mockup: `prototype/panel.html`, same glyphs, honours `prefers-reduced-motion`.

</details>

## Tests

`cargo test --bin rustify` — 76 unit tests (1 network test marked `#[ignore]`).
Live `/radio` path: `cargo test --bin rustify radio_pipeline_live -- --ignored --nocapture` (needs `yt-dlp`, hits Pollinations and Apple Music/Deezer, leave 45 seconds between runs).

Manual E2E: fill `DISCORD_TOKEN`, run `cargo run --release`, invite the bot, run `/play` then `/radio`, and check the panel and `/queue`.

## License

Distributed under the MIT license. See [LICENSE](LICENSE). Source: [github.com/Lang-png-droid/rustify](https://github.com/Lang-png-droid/rustify).
