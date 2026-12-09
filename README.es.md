<p align="center">
  <img src="assets/banner.svg" alt="Rustify — bot de música de Discord en Rust" width="880">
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

Un bot de música de Discord en Rust: metadatos de Apple Music (iTunes) y Deezer, audio de YouTube Music o SoundCloud mediante songbird + yt-dlp, una cola por servidor.

## Inicio rápido

- Rust con la cadena de herramientas MSVC (`x86_64-pc-windows-msvc`), `yt-dlp` y CMake en `PATH` (compila `libopus`).
- Invita al bot con los ámbitos `bot` y `applications.commands`; no hace falta el intent de Server Members, songbird gestiona la voz.
- Copia `.env.example` a `.env` (`cp .env.example .env`) y rellena:

| Variable | Obligatoria | Propósito |
| --- | --- | --- |
| `DISCORD_TOKEN` | sí | Token del bot. |
| `GUILD_ID` | no | Registra los comandos de barra en ese servidor al instante, en lugar de hacerlo globalmente. |
| `DJ_ROLE_ID` | no | Rol autorizado a usar `/stop`, `/leave`, `/loop`, `/shuffle` y los botones del panel. |
| `YTDLP_COOKIES` | no | Ruta a un archivo de cookies Netscape, para vídeos restringidos por edad o región. |
| `HF_SPACE` | no | Respaldo opcional de `/radio`: ID público de un Space de HF Gradio, separado por comas como cadena ordenada; vacío = solo Pollinations gratuito. |

Ejecuta `cargo run --release`.
Si CMake no está en `PATH`, indica su ruta: `CMAKE='C:\Users\USER\scoop\apps\cmake\current\bin\cmake.exe' cargo run --release`.
Solo una instancia por ordenador: un segundo inicio sale de inmediato (64719 es solo un puerto de guardia interno, no configuración del usuario).

## Comandos

| Comando | Descripción |
| --- | --- |
| `/ping` | Comprobar si Rustify sigue activo |
| `/play <query>` | Buscar una canción por título o enlace y añadirla a la cola |
| `/radio <query>` (opcional) | Reproducir canciones posteriores similares a una canción de referencia |
| `/skip` | Saltar la canción que se está reproduciendo |
| `/pause` | Pausar la canción que se está reproduciendo |
| `/resume` | Reanudar la canción en pausa |
| `/queue` | Ver la cola de canciones |
| `/stop` | Detener la reproducción y vaciar la cola |
| `/leave` | Sacar a Rustify del canal de voz |
| `/loop` | Activar o desactivar el bucle de la cola |
| `/shuffle` | Mezclar el orden de las canciones en la cola |

## Cómo funciona

- Máximo 100 canciones en la cola; las búsquedas de `/play` están limitadas a 15 minutos y la cola rechaza canciones de más de 30 minutos cuando se conoce su duración.
- `/play` toma título, artista, duración y portada de Apple Music (iTunes) y Deezer, después audio de YouTube Music (filtro Songs) con SoundCloud como respaldo.
- `/radio` genera canciones posteriores con Pollinations gratuito, verificadas en Apple Music/Deezer, con `HF_SPACE` como respaldo.
- `/stop`, `/leave`, `/loop`, `/shuffle` y los botones del panel requieren Manage Server o el rol DJ; el bot sale después de 5 segundos inactivo.

## Detalles

<details><summary>Detalles</summary>

**Búsqueda**

- Audio: `music.youtube.com/search`, filtro Songs `sp`, `--playlist-items 1-3`.
- Respaldo: SoundCloud `scsearch3:`; nunca `ytsearch:`/`ytsearch3:`.
- Rechazados: marcadores de vídeo musical (`music video`, `musik video`, `video musik`, `official video`, `official mv`, `mv`/`m/v`, `video klip`/`video clip`).
- Rechazados: más de 15 minutos y contenido que no es una canción (tráilers, reacciones, tutoriales, álbumes completos, directos, pódcast).
- Duración: `±25 s` respecto a los metadatos canónicos, cuando se conoce.
- Enlaces: Deezer y Apple Music solo aportan metadatos (yt-dlp rechaza DRM).
- Enlaces: YouTube Music, YouTube y SoundCloud se reproducen, incluso URLs de vídeos musicales pegadas.

**Radio**

- `text.pollinations.ai` (modelo `openai`), sin token, 1 petición cada 45 segundos por IP.
- La siguiente petición dentro de esa ventana devuelve `402 FREE_LIMIT` hasta que termine el enfriamiento.
- Los candidatos se verifican en Apple Music/Deezer; se descartan los falsos.
- Todos falsos: "Model hanya menghasilkan lagu yang tidak ditemukan di katalog. Coba lagi."
- `HF_SPACE` es un respaldo ordenado; si todos fallan con el bot inactivo, se reproduce la canción en cola más similar; si no, solo un mensaje.

**Cola**

- La siguiente canción se elige por similitud (mismo artista, palabras del título, duración cercana); los empates conservan el orden de la cola.
- `/shuffle` sigue siendo aleatorio simple; `/skip` sigue siendo FIFO.

**Panel**

- Un embed por servidor, actualizado en el mismo sitio, más una fila de botones.
- Autor: `SEDANG DIPUTAR` / `DIJEDA` / `MENYIAPKAN…` / `IDLE`.
- Borde lateral: `#F74C00` reproduciendo, `#5865F2` en pausa, `#8B93A1` preparando, `#2B2D31` inactivo.
- Barra: 24 celdas, `━` para el tiempo reproducido, un cabezal `●`, celdas vacías por delante, `m:ss` en los extremos y `--:--` si se desconoce la duración.
- Artwork: imagen del embed a todo el ancho desde iTunes (600×600) o YouTube Music.
- `Player` abre `http://127.0.0.1:64720/{token}/{guild_id}/` en la máquina que ejecuta el bot: posición en vivo y búsqueda arrastrable.
- Leyenda: `Sisa m:ss` / `Menyiapkan audio` / `Durasi belum diketahui`.
- El título se corta en 80 caracteres; si está vacío, `TANPA JUDUL`.
- `Berikutnya` muestra hasta 3; con la cola vacía, `ANTREAN KOSONG` y `Jalankan /play untuk memutar lagu.`.
- Botones: `Jeda`/`Lanjut`, `Lewati`, `Loop`/`Loop aktif`, `Acak`; se añade un enlace `Player` cuando el reproductor local está activo.
- Un panel caducado responde "Panel sudah kedaluwarsa, pakai /play lagi."
- Maqueta: `prototype/panel.html`, mismos glifos y respeta `prefers-reduced-motion`.

</details>

## Pruebas

`cargo test --bin rustify` — 76 pruebas unitarias (1 prueba de red marcada con `#[ignore]`).
Ruta real de `/radio`: `cargo test --bin rustify radio_pipeline_live -- --ignored --nocapture` (necesita `yt-dlp`, llama a Pollinations y Apple Music/Deezer; deja 45 segundos entre ejecuciones).

E2E manual: rellena `DISCORD_TOKEN`, ejecuta `cargo run --release`, invita al bot, prueba `/play` y luego `/radio`, y revisa el panel y `/queue`.

## Licencia

Distribuido bajo la licencia MIT. Consulta [LICENSE](LICENSE). Fuente: [github.com/Lang-png-droid/rustify](https://github.com/Lang-png-droid/rustify).
