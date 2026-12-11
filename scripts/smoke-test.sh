#!/usr/bin/env bash
# Human-in-the-loop Discord smoke test for Rustify (Git Bash on Windows).
#
# Usage: bash scripts/smoke-test.sh [--overwrite]
# Idempotency: refuses to start when smoke-summary.md exists; pass --overwrite to replace it.
# The bot never invokes its own commands: the operator runs each slash command in Discord
# and confirms y/n with an optional note. No user token is used and no token is printed.
# .env is sourced only to check configuration; the bot reads it again through dotenvy.

set -u

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)" || exit 1
cd "$REPO_ROOT" || exit 1

SUMMARY="$REPO_ROOT/smoke-summary.md"
OVERWRITE=0
for arg in "$@"; do
  case "$arg" in
    --overwrite) OVERWRITE=1 ;;
    *) printf 'Argumen tidak dikenal: %s\n' "$arg" >&2; exit 2 ;;
  esac
done

if [ -e "$SUMMARY" ] && [ "$OVERWRITE" -eq 0 ]; then
  printf 'smoke-summary.md sudah ada. Pakai --overwrite untuk menimpa.\n' >&2
  exit 1
fi

STEP_NAMES=(
  '/ping'
  '/play keyword #1'
  '/play keyword #2 (antrian)'
  '/queue'
  '/pause'
  '/resume'
  '/skip'
  '/play URL YouTube'
  '/stop'
  'Auto-leave (3 menit: kosongkan kanal, tunggu bot keluar sendiri)'
  'Batal timer: /play lagu, tunggu 10 detik, bot tetap di kanal'
  'Gabung lagi + /leave'
)
STEP_RESULTS=()
STEP_NOTES=()
for _name in "${STEP_NAMES[@]}"; do
  STEP_RESULTS+=('TERLEWAT')
  STEP_NOTES+=('')
done
unset _name

LOG_FILE=''
BOT_PID=''

write_summary() {
  local i note
  {
    printf '# Rustify smoke test\n\n'
    printf 'Waktu: %s\n\n' "$(date '+%Y-%m-%d %H:%M:%S')"
    printf '| # | Langkah | Hasil | Catatan |\n'
    printf '| --- | --- | --- | --- |\n'
    for i in "${!STEP_NAMES[@]}"; do
      note="${STEP_NOTES[$i]}"
      note="${note//|/\\|}"
      printf '| %d | %s | %s | %s |\n' "$((i + 1))" "${STEP_NAMES[$i]}" "${STEP_RESULTS[$i]}" "$note"
    done
    printf '\nArtifact untracked: smoke-summary.md (tidak ditambahkan ke .gitignore; jangan di-commit).\n'
    printf '\n## Log terakhir (~40 baris)\n\n```text\n'
    if [ -n "$LOG_FILE" ] && [ -f "$LOG_FILE" ]; then
      tail -n 40 "$LOG_FILE"
    fi
    printf '```\n'
  } > "$SUMMARY"
}

cleanup() {
  trap - EXIT INT TERM
  if [ -n "$BOT_PID" ] && kill -0 "$BOT_PID" 2>/dev/null; then
    kill "$BOT_PID" 2>/dev/null || true
    for _ in 1 2 3 4 5; do
      kill -0 "$BOT_PID" 2>/dev/null || break
      sleep 1
    done
    kill -9 "$BOT_PID" 2>/dev/null || true
  fi
  # Preflight failures happen before LOG_FILE exists; nothing worth summarizing then.
  if [ -n "$LOG_FILE" ]; then
    write_summary
    rm -f "$LOG_FILE"
    printf '\nRingkasan: %s (untracked, jangan di-commit)\n' "$SUMMARY"
  fi
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

die() {
  printf 'Gagal: %s\n' "$1" >&2
  exit 1
}

ask() {
  local index="$1" label="$2" instruction="$3" answer note
  printf '\n[%d/%d] %s\n' "$index" "${#STEP_NAMES[@]}" "$label"
  printf '%s\n' "$instruction"
  while :; do
    printf 'Lulus? [y/n] + catatan opsional: '
    read -r answer note || exit 130
    case "${answer,,}" in
      y|ya)
        STEP_RESULTS[$((index - 1))]='LULUS'
        break
        ;;
      n|tidak)
        STEP_RESULTS[$((index - 1))]='GAGAL'
        break
        ;;
      *)
        printf 'Jawab y atau n.\n'
        ;;
    esac
  done
  STEP_NOTES[$((index - 1))]="${note:-}"
}

# Preflight: quiet .env load, token presence, yt-dlp, build with CMake fallback.
[ -f .env ] || die 'File .env tidak ditemukan. Salin .env.example ke .env dan isi token.'
set -a
# shellcheck disable=SC1091
. ./.env >/dev/null 2>&1
set +a
[ -n "${DISCORD_TOKEN:-}" ] || die 'DISCORD_TOKEN kosong di .env.'
if [ -z "${GUILD_ID:-}" ]; then
  printf 'Peringatan: GUILD_ID kosong; slash command bisa baru muncul setelah ~1 jam.\n'
fi
command -v yt-dlp >/dev/null 2>&1 || die 'yt-dlp tidak ada di PATH.'
yt-dlp --version >/dev/null 2>&1 || die 'yt-dlp --version gagal.'
printf 'Catatan: audio HLS live ditangani lewat extractor client android_vr di ytdl_args; jika /play melaporkan "Requested format is not available", laporkan sebagai bug, jangan pasang runtime JS.\n'
if ! command -v cmake >/dev/null 2>&1; then
  export CMAKE='C:\Users\USER\scoop\apps\cmake\current\bin\cmake.exe'
fi

printf 'Build Rustify...\n'
cargo build || die 'cargo build gagal.'
BOT_BIN='target/debug/rustify.exe'
[ -x "$BOT_BIN" ] || die "$BOT_BIN tidak ditemukan."

LOG_FILE="$(mktemp)" || die 'Gagal membuat file log sementara.'
printf 'Menjalankan bot dengan RUST_LOG=info...\n'
RUST_LOG=info "$BOT_BIN" > >(tee "$LOG_FILE") 2>&1 &
BOT_PID=$!

printf 'Menunggu baris "Rustify aktif sebagai"...\n'
deadline=$((SECONDS + 90))
until grep -q 'Rustify aktif sebagai' "$LOG_FILE" 2>/dev/null; do
  if ! kill -0 "$BOT_PID" 2>/dev/null; then
    tail -n 20 "$LOG_FILE" >&2
    die 'Bot berhenti sebelum siap.'
  fi
  if [ "$SECONDS" -ge "$deadline" ]; then
    die 'Timeout 90 detik menunggu bot siap.'
  fi
  sleep 1
done
printf 'Bot siap. Pastikan akunmu ada di guild uji dan berada di kanal suara.\n'

ask 1 '/ping' 'Jalankan /ping di Discord. Harapkan: "Pong! Rustify masih hidup."'
ask 2 '/play keyword #1' 'Gabung kanal suara, lalu /play daft punk get lucky. Harapkan: "Lagu diputar."'
ask 3 '/play keyword #2 (antrian)' 'Jalankan /play get lucky daft punk. Harapkan: "Lagu ditambahkan ke antrian."'
ask 4 '/queue' 'Jalankan /queue. Harapkan: lagu #1 sedang diputar dan lagu #2 di antrean.'
ask 5 '/pause' 'Jalankan /pause. Harapkan: "Lagu dijeda."'
ask 6 '/resume' 'Jalankan /resume. Harapkan: "Lagu dilanjutkan."'
ask 7 '/skip' 'Jalankan /skip. Harapkan: "Lagu dilewati." lalu lagu #2 diputar.'
ask 8 '/play URL YouTube' 'Jalankan /play https://www.youtube.com/watch?v=dQw4w9WgXcQ. Harapkan: "Lagu ditambahkan ke antrian."'
ask 9 '/stop' 'Jalankan /stop. Harapkan: "Pemutaran dihentikan dan antrian dikosongkan." (butuh DJ/Manage Server).'

printf '\nMenunggu 180 detik untuk auto-leave...\n'
sleep 180
ask 10 'Auto-leave (3 menit: kosongkan kanal, tunggu bot keluar sendiri)' 'Bot harus sudah keluar dari kanal suara setelah idle 180 detik.'
ask 11 'Batal timer: /play lagu, tunggu 10 detik, bot tetap di kanal' 'Setelah bot mulai menunggu auto-leave, jalankan /play lalu hentikan lagu. Harapkan: bot TETAP di kanal (timer batal).'

ask 12 'Gabung lagi + /leave' 'Gabung kanal suara, /play daft punk get lucky, lalu /leave (butuh DJ/Manage Server). Harapkan: "Rustify telah keluar dari kanal suara."'

printf '\nSelesai. Menghentikan bot dan menulis ringkasan...\n'
exit 0
