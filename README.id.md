<p align="center">
  <img src="assets/banner.svg" alt="Rustify — bot musik Discord dalam Rust" width="880">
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

Bot musik Discord dalam Rust: metadata dari Apple Music (iTunes) dan Deezer, audio dari YouTube Music atau SoundCloud lewat songbird + yt-dlp, satu antrean per guild.

## Mulai

- Rust dengan toolchain MSVC (`x86_64-pc-windows-msvc`), `yt-dlp`, dan CMake di `PATH` (untuk `libopus`).
- Undang bot dengan scope `bot` dan `applications.commands` — intent Server Members tidak diperlukan, songbird menangani voice.
- Salin `.env.example` ke `.env` (`cp .env.example .env`), lalu isi:

| Variabel | Wajib | Kegunaan |
| --- | --- | --- |
| `DISCORD_TOKEN` | ya | Token bot. |
| `GUILD_ID` | tidak | Mendaftarkan slash command di guild itu secara instan, bukan global. |
| `DJ_ROLE_ID` | tidak | Role yang boleh memakai `/stop`, `/leave`, `/loop`, `/shuffle`, dan tombol panel. |
| `YTDLP_COOKIES` | tidak | Path file cookie Netscape, untuk video terbatas usia/wilayah. |
| `HF_SPACE` | tidak | Cadangan `/radio` opsional: ID Space HF Gradio publik, dipisah koma sebagai rantai berurutan; kosong = hanya Pollinations gratis. |

Jalankan `cargo run --release`.
Bila CMake tidak di `PATH`, berikan path-nya: `CMAKE='C:\Users\USER\scoop\apps\cmake\current\bin\cmake.exe' cargo run --release`.
Hanya satu instance per komputer — peluncuran kedua langsung keluar (64719 hanya port pengaman internal, bukan konfigurasi pengguna).

## Perintah

| Perintah | Deskripsi |
| --- | --- |
| `/ping` | Cek apakah Rustify masih aktif |
| `/play <query>` | Cari lagu berdasarkan judul atau tautan, lalu masukkan ke antrian |
| `/radio <query>` (opsional) | Putar lagu lanjutan yang mirip dengan lagu acuan |
| `/skip` | Lewati lagu yang sedang diputar |
| `/pause` | Jeda lagu yang sedang diputar |
| `/resume` | Lanjutkan lagu yang dijeda |
| `/queue` | Lihat antrian lagu |
| `/stop` | Hentikan pemutaran dan kosongkan antrian |
| `/leave` | Keluarkan Rustify dari kanal suara |
| `/loop` | Aktifkan/matikan pengulangan antrian |
| `/shuffle` | Acak urutan lagu di antrian |

## Cara kerja

- Maksimal 100 lagu dalam antrean; pencarian `/play` dibatasi 15 menit dan antrean menolak lagu di atas 30 menit bila durasinya diketahui.
- `/play` mengambil judul, artis, durasi, dan sampul dari Apple Music (iTunes) dan Deezer, lalu audio dari YouTube Music (filter Songs) dengan cadangan SoundCloud.
- `/radio` membuat lagu lanjutan dengan Pollinations gratis, diverifikasi ke Apple Music/Deezer, dengan `HF_SPACE` sebagai cadangan.
- `/stop`, `/leave`, `/loop`, `/shuffle`, dan tombol panel butuh Manage Server atau role DJ; bot keluar setelah 5 detik idle.

## Detail

<details><summary>Detail</summary>

**Pencarian**

- Audio: `music.youtube.com/search`, filter Songs `sp`, `--playlist-items 1-3`.
- Cadangan: SoundCloud `scsearch3:` — bukan `ytsearch:`/`ytsearch3:`.
- Tolak: `music video`, `musik video`, `video musik`, `official video`, `official mv`, `mv`/`m/v`, `video klip`/`video clip`.
- Ditolak: hasil di atas 15 menit, dan bukan lagu (trailer, reaksi, tutorial, album penuh, siaran langsung, podcast).
- Durasi harus tetap dalam `±25 s` dari metadata kanonik bila diketahui.
- Tautan: Deezer dan Apple Music hanya metadata (yt-dlp menolak DRM).
- Tautan: YouTube Music, YouTube, dan SoundCloud bisa diputar, termasuk URL video musik yang ditempel.

**Radio**

- `text.pollinations.ai` (model `openai`), tanpa token, 1 permintaan per 45 detik per IP.
- Permintaan berikutnya dalam jendela itu mendapat `402 FREE_LIMIT` sampai jeda habis.
- Kandidat diverifikasi ke Apple Music/Deezer; yang palsu dibuang.
- Semua kandidat palsu: "Model hanya menghasilkan lagu yang tidak ditemukan di katalog. Coba lagi."
- `HF_SPACE` cadangan berurutan; bila semua gagal saat idle, lagu antrean paling mirip diputar, selain itu hanya pesan.

**Antrean**

- Lagu berikutnya dipilih menurut kemiripan (artis, kata judul, durasi); skor seri menjaga urutan antrean.
- `/shuffle` tetap acak biasa, `/skip` tetap FIFO.

**Panel**

- Satu embed per guild, diperbarui di tempat, plus satu baris tombol.
- Author: `SEDANG DIPUTAR` / `DIJEDA` / `MENYIAPKAN…` / `IDLE`.
- Garis tepi: `#F74C00` saat putar, `#5865F2` jeda, `#8B93A1` menyiapkan, `#2B2D31` idle.
- Strip: 24 sel, `━` untuk bagian terisi, satu playhead `●`, sel sisa kosong, `m:ss` di kedua ujung, `--:--` bila durasi tidak diketahui.
- Artwork: gambar embed selebar embed dari iTunes (600×600) atau YouTube Music.
- `Player` membuka `http://127.0.0.1:64720/{token}/{guild_id}/` di mesin yang menjalankan bot: posisi langsung, seek bisa di-drag.
- Keterangan: `Sisa m:ss` / `Menyiapkan audio` / `Durasi belum diketahui`.
- Judul dibatasi 80 karakter; yang kosong memakai `TANPA JUDUL`.
- `Berikutnya` maksimal 3; antrean kosong: `ANTREAN KOSONG` + `Jalankan /play untuk memutar lagu.`.
- Tombol: `Jeda`/`Lanjut`, `Lewati`, `Loop`/`Loop aktif`, `Acak`; tautan `Player` ditambahkan saat player lokal aktif.
- Panel lama dibalas "Panel sudah kedaluwarsa, pakai /play lagi."
- Mockup: `prototype/panel.html`, glyph sama, menghormati `prefers-reduced-motion`.

</details>

## Pengujian

`cargo test --bin rustify` — 76 unit test (1 test jaringan ditandai `#[ignore]`).
Jalur `/radio` live: `cargo test --bin rustify radio_pipeline_live -- --ignored --nocapture` (butuh `yt-dlp`, memanggil Pollinations dan Apple Music/Deezer, beri jeda 45 detik antar run).

E2E manual: isi `DISCORD_TOKEN`, jalankan `cargo run --release`, undang bot, jalankan `/play` lalu `/radio`, dan cek panel serta `/queue`.

## Lisensi

Didistribusikan di bawah lisensi MIT. Lihat [LICENSE](LICENSE). Kode sumber: [github.com/Lang-png-droid/rustify](https://github.com/Lang-png-droid/rustify).
