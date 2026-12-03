# Rustify

Bot musik Discord yang ditulis dalam Rust: pemutaran YouTube melalui songbird + yt-dlp, dengan antrian per-guild.

## Prasyarat

- Rust dengan toolchain MSVC (`x86_64-pc-windows-msvc`).
- CMake di `PATH` — dibutuhkan untuk build `libopus`.
- `yt-dlp` di `PATH`.
- Token bot Discord. Undang bot dengan scope `bot` dan `applications.commands`.

Intent Server Members **tidak** diperlukan. Intent suara ditangani oleh songbird.

## Persiapan

```sh
cp .env.example .env
```

Lalu isi `.env`:

| Variabel | Wajib | Kegunaan |
| --- | --- | --- |
| `DISCORD_TOKEN` | ya | Token bot. |
| `GUILD_ID` | tidak | Mendaftarkan slash command di guild tersebut secara instan, bukan global. |
| `DJ_ROLE_ID` | tidak | Role yang diizinkan memakai `/stop` dan `/leave` selain Manage Server. |
| `YTDLP_COOKIES` | tidak | Path ke file cookie Netscape, untuk video yang dibatasi usia/wilayah. |

## Menjalankan

```sh
cargo run --release
```

Jika CMake tidak ada di `PATH`, berikan path-nya secara eksplisit:

```sh
CMAKE='C:\Users\USER\scoop\apps\cmake\current\bin\cmake.exe' cargo run --release
```

## Perintah

| Perintah | Deskripsi |
| --- | --- |
| `/ping` | Cek apakah Rustify masih aktif |
| `/play <query>` | Putar lagu dari YouTube |
| `/skip` | Lewati lagu yang sedang diputar |
| `/pause` | Jeda lagu yang sedang diputar |
| `/resume` | Lanjutkan lagu yang dijeda |
| `/queue` | Lihat antrian lagu |
| `/stop` | Hentikan pemutaran dan kosongkan antrian |
| `/leave` | Keluarkan Rustify dari kanal suara |

## Perilaku

- Maksimal 100 lagu dalam antrian, maksimal 30 menit per lagu.
- Bot keluar setelah 5 detik menganggur, atau saat hanya tersisa dirinya di kanal suara.
- `/stop` dan `/leave` memerlukan Manage Server atau role DJ.
- Perintah lainnya mengharuskan pemanggil berada di kanal suara bot.

## Struktur Berkas

- `src/queue.rs` — antrian murni, diuji unit.
- `src/audio.rs` — songbird + yt-dlp.
- `src/commands.rs` — slash command.
- `src/config.rs` — konfigurasi environment.
- `src/main.rs` — penyiapan client dan penanganan event.

## Pengujian

```sh
cargo test --bin rustify
```

Menjalankan 7 unit test antrian.
