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

Bot musik Discord yang ditulis dalam Rust: metadata lagu dari Apple Music (iTunes) dan Deezer, audio dari YouTube Music (filter Songs) dengan cadangan SoundCloud melalui songbird + yt-dlp, dengan antrian per-guild.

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
| `DJ_ROLE_ID` | tidak | Role yang diizinkan memakai `/stop`, `/leave`, `/loop`, `/shuffle`, dan tombol panel selain Manage Server. |
| `YTDLP_COOKIES` | tidak | Path ke file cookie Netscape, untuk video yang dibatasi usia/wilayah. |
| `HF_SPACE` | tidak | Cadangan opsional untuk `/radio`: ID Space HF Gradio publik, boleh beberapa dipisah koma sebagai rantai berurutan. Kosongkan untuk hanya memakai AI gratis Pollinations. Tanpa token. |

## Menjalankan

```sh
cargo run --release
```

Jika CMake tidak ada di `PATH`, berikan path-nya secara eksplisit:

```sh
CMAKE='C:\Users\USER\scoop\apps\cmake\current\bin\cmake.exe' cargo run --release
```

Hanya satu instance Rustify yang boleh berjalan per komputer: peluncuran kedua langsung keluar, jadi hentikan proses pertama sebelum menjalankan ulang (64719 hanya port pengaman internal, bukan konfigurasi pengguna).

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

## Perilaku

- Maksimal 100 lagu dalam antrian. Pencarian `/play` dibatasi 15 menit; tautan YouTube Music/YouTube/SoundCloud langsung juga ditolak bila durasi dari yt-dlp diketahui dan melebihi 15 menit; tautan Apple Music memakai durasi metadata tanpa cek 15 menit; antrian tetap menolak lagu di atas 30 menit bila durasinya diketahui.
- `/play <query>` mengambil metadata kanonik (judul, artis, durasi, sampul) dari Apple Music lewat iTunes Search API dan Deezer, lalu mencari audio dari YouTube Music terlebih dahulu lewat `music.youtube.com/search` dengan filter Songs `sp` dan `--playlist-items 1-3`, dengan `scsearch3:` SoundCloud sebagai cadangan — bukan `ytsearch:`/`ytsearch3:` biasa. Hasil yang judulnya mengandung penanda video musik (`music video`, `musik video`, `video musik`, `official video`, `official mv`, token `mv`/`m/v`, `video klip`/`video clip`) ditolak. Durasi tetap dicek terhadap metadata kanonik (±25 s) bila tersedia. Hasil lebih dari 15 menit dan judul yang jelas bukan lagu (trailer, reaksi, tutorial, album penuh, siaran langsung, podcast) juga ditolak.
- `/play` juga menerima tautan Deezer, SoundCloud, YouTube, dan YouTube Music secara langsung. Tautan Deezer tidak dapat diputar karena yt-dlp menolak DRM dan bot melaporkan tautan tidak bisa dibuka; metadata Deezer tetap dipakai untuk pencarian metadata kanonik `/play`. Tautan Apple Music juga hanya untuk metadata. Tautan YouTube Music, YouTube, dan SoundCloud diputar normal, termasuk URL video musik yang ditempel pengguna secara eksplisit. Sumber lain di luar daftar itu belum didukung.
- `/radio` memakai backend utama `text.pollinations.ai` (model `openai`): tanpa token, tanpa SLA, dan dibatasi 1 permintaan per 45 detik per IP — permintaan berikutnya dalam jendela itu ditolak dengan `402 FREE_LIMIT` sampai jeda habis. Saran diverifikasi ke Apple Music/Deezer sebelum diputar; kandidat palsu dibuang. Bila semua kandidat palsu, `/radio` mengembalikan pesan "Model hanya menghasilkan lagu yang tidak ditemukan di katalog. Coba lagi." Bila Pollinations gagal, `/radio` mencoba Space Gradio pada `HF_SPACE` sebagai cadangan berurutan (kosongkan `HF_SPACE` bila tidak dipakai); bila semuanya gagal dan bot sedang idle, ia memutar lagu dari antrean yang paling mirip dengan acuan. Bila ada lagu yang sedang diputar, kegagalan backend `/radio` tidak mengubah pemutaran; bot hanya mengirim pesan fallback, bukan benar-benar memutar lagu dari antrean.
- Saat lagu berakhir, lagu berikutnya dipilih dari antrean berdasarkan kemiripan (artis sama, kata pada judul, durasi mirip), dan skor seri mempertahankan urutan antrean; `/shuffle` tetap acak biasa dan `/skip` tetap FIFO.
- Bot keluar setelah 5 detik menganggur, atau saat hanya tersisa dirinya di kanal suara.
- `/stop`, `/leave`, `/loop`, `/shuffle`, dan semua tombol panel memerlukan Manage Server atau role DJ.
- Perintah lainnya mengharuskan pemanggil berada di kanal suara bot.

## Panel Musik

- `/play` membuat satu embed panel persisten per guild; panel diperbarui di tempat, bukan dikirim ulang.
- Satu panel terdiri dari satu embed dan satu baris berisi empat tombol; tidak ada baris komponen kedua.
- Label status kapital tampil sebagai author embed: `SEDANG DIPUTAR`, `DIJEDA`, `MENYIAPKAN…`, atau `IDLE`. Judul lagu ditampilkan kapital, spasi/baris baru dirapatkan jadi satu spasi, dan dipotong pada 80 karakter dengan akhiran `…`; judul kosong memakai `TANPA JUDUL` (atau `MENYIAPKAN LAGU…` saat menyiapkan).
- Garis tepi embed mewakili state: oranye `#F74C00` saat memutar, blurple `#5865F2` saat dijeda, abu `#8B93A1` saat menyiapkan, dan charcoal `#2B2D31` saat idle. Warna latar dan teks embed tetap milik Discord.
- Strip progres 24 sel memakai blok 1/8 (`▏▎▍▌▋▊▉`), satu playhead `●`, dan timestamp `m:ss` di kedua ujungnya, seluruhnya di dalam inline code. Bila durasi tidak diketahui, strip menaruh playhead di sel pertama, mengisi sisanya dengan `─`, dan menulis `--:--`.
- Di bawah strip ada satu baris keterangan: `Sisa m:ss` saat durasi diketahui, `Menyiapkan audio` saat menyiapkan, atau `Durasi belum diketahui` bila durasi tidak pernah tersedia.
- Metadata (`Diminta oleh <@id>` dan `Loop aktif`) tampil satu baris dan dihilangkan saat kosong. Thumbnail hanya dipasang bila URL-nya diawali `http://` atau `https://`; URL lain diabaikan agar edit panel tidak gagal.
- Daftar lagu berikutnya ada di field `Berikutnya`, bernomor, maksimal 3, dan field-nya dihilangkan bila tidak ada judul yang bisa ditampilkan.
- Saat antrean kosong, panel menampilkan author `IDLE`, judul `ANTREAN KOSONG`, dan deskripsi `Jalankan /play untuk memutar lagu.` tanpa strip, thumbnail, maupun field.
- Posisi lagu disegarkan setiap 10 detik saat pemutaran berjalan.
- Tombol teks tanpa emoji: `Jeda` saat memutar / `Lanjut` saat dijeda, `Lewati`, `Loop` / `Loop aktif`, dan `Acak`; semuanya memerlukan role DJ atau Manage Server. Saat idle keempatnya nonaktif, saat menyiapkan hanya `Jeda` yang nonaktif.
- Tombol panel lama ditolak — setelah restart, `/leave`, maupun saat bot keluar otomatis karena idle — dengan balasan ephemeral "Panel sudah kedaluwarsa, pakai /play lagi."
- `prototype/panel.html` adalah mockup interaktif mandiri: empat state dengan garis tepi sesuai palet di atas, serta scrubber yang bisa dioperasikan keyboard di state Playing, memakai aturan glyph yang sama dengan panel asli, dan menghormati `prefers-reduced-motion`. Embed Discord tidak bisa merender slider interaktif; yang tampil hanya strip teks yang disegarkan tiap tick.
- Tautan Apple Music tidak diputar langsung: bot mengambil metadatanya, lalu mencari audio yang cocok lewat pencarian YouTube Music filter Songs atau SoundCloud.

## Struktur Berkas

- `src/queue.rs` — antrian murni, diuji unit.
- `src/audio.rs` — songbird + yt-dlp.
- `src/catalog.rs` — pencarian metadata iTunes/Deezer dan resolusi audio yt-dlp.
- `src/commands.rs` — slash command.
- `src/config.rs` — konfigurasi environment.
- `src/main.rs` — penyiapan client dan penanganan event.

## Pengujian

```sh
cargo test --bin rustify
```

Menjalankan 76 unit test (1 test jaringan ditandai `#[ignore]`).

Unit test tidak memanggil jaringan. Untuk menguji jalur `/radio` sungguhan jalankan `cargo test --bin rustify radio_pipeline_live -- --ignored --nocapture`. Test ini butuh `yt-dlp` di `PATH` dan memanggil Pollinations serta Apple Music/Deezer; beri jeda 45 detik antar run agar tidak kena batas gratis.

Uji E2E manual (butuh akun Discord, tidak bisa dijalankan otomatis):

1. Isi `DISCORD_TOKEN` di `.env`, lalu jalankan `cargo run --release`.
2. Undang bot ke server dan pastikan slash command muncul.
3. Jalankan `/play` untuk satu lagu, lalu `/radio` tanpa opsi.
4. Periksa panel dan `/queue` menampilkan lagu lanjutan.

## License

Didistribusikan di bawah lisensi MIT. Lihat [LICENSE](LICENSE).

Kode sumber: [github.com/Lang-png-droid/rustify](https://github.com/Lang-png-droid/rustify).
