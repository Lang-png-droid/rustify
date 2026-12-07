# Aturan kerja — Rustify

## Branch & publikasi
- Kerja harian di `develop`. Jangan pindah, rename, atau hapus branch tanpa perintah eksplisit.
- `main` adalah yang dilihat publik (default branch GitHub). Hanya menerima merge saat siap rilis.
- Jangan push ke remote, jangan ubah default branch, jangan buat PR — kecuali diminta.
- Jangan commit tanpa diminta. Kalau diminta, pakai Conventional Commits (`feat:`, `fix:`, `chore:`).

## Verifikasi
- Setelah edit terakhir, jalankan: `cargo test --bin rustify`, `cargo clippy --all-targets -- -D warnings`, `cargo check`.
- Laporkan baris `test result:` dan `Finished` persis apa adanya. Jangan mengarang output.
- Jangan jalankan `cargo fmt` — repo ini diformat tangan.
- Jangan menambah dependency tanpa persetujuan.

## Rahasia
- Jangan pernah membaca, mencetak, atau menyalin isi `.env`, `DISCORD_TOKEN`, `HF_TOKEN`, header, atau body mentah yang memuat token.
- Kalau perlu memanggil API, baca variabel di dalam subshell tanpa `echo`/`set -x`, jangan simpan ke file.
- Jangan commit `.env`, `target/`, `cookies.txt`, atau artefak lokal.

## Arsitektur yang tidak boleh diubah diam-diam
- API publik `src/catalog.rs` — hanya boleh ditambah.
- Signature `audio::resolve`, nama/opsi slash command yang sudah ada, string UI panel.
- Apple Music hanya untuk metadata/pencarian — bukan klaim pemutaran ber-DRM.

## Backend /radio
- Utama: `text.pollinations.ai` (gratis, tanpa token, batas 1 req/45s/IP → `402 FREE_LIMIT`).
- Cadangan: Space Gradio dari `HF_SPACE` (opsional, default kosong).
- Terakhir: degradasi ke lagu antrean terdekat.
- Setiap kandidat wajib lolos `catalog::is_known_song` sebelum resolve.
- Jangan klaim sesuatu "gratis" tanpa pengukuran.

## Gaya jawab
- Bahasa Indonesia untuk diskusi, Inggris untuk kode/komentar/log.
- Tersurat, tanpa basa-basi. Sebut file, simbol, dan angka persis.
- Bedakan yang sudah diverifikasi dari yang masih dugaan.
