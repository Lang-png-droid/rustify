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

Un bot de música de Discord escrito en Rust: metadatos de canciones de Apple Music (iTunes) y Deezer, audio de YouTube Music (filtro Songs) con SoundCloud como respaldo mediante songbird + yt-dlp, con una cola por servidor.

## Requisitos previos

- Rust con la cadena de herramientas MSVC (`x86_64-pc-windows-msvc`).
- CMake en `PATH` — necesario para compilar `libopus`.
- `yt-dlp` en `PATH`.
- Un token de bot de Discord. Invita al bot con los ámbitos `bot` y `applications.commands`.

El intent de Server Members **no** es necesario. Los intents de voz los gestiona songbird.

## Preparación

```sh
cp .env.example .env
```

Luego rellena `.env`:

| Variable | Obligatoria | Propósito |
| --- | --- | --- |
| `DISCORD_TOKEN` | sí | Token del bot. |
| `GUILD_ID` | no | Registra los comandos de barra en ese servidor al instante en lugar de hacerlo globalmente. |
| `DJ_ROLE_ID` | no | Rol autorizado a usar `/stop`, `/leave`, `/loop`, `/shuffle` y los botones del panel además de Manage Server. |
| `YTDLP_COOKIES` | no | Ruta a un archivo de cookies Netscape, para vídeos restringidos por edad o región. |
| `HF_SPACE` | no | Respaldo opcional para `/radio`: ID de un Space público de HF Gradio; varios pueden separarse con comas como cadena ordenada. Déjalo vacío para usar solo la IA gratuita de Pollinations. Sin token. |

## Ejecución

```sh
cargo run --release
```

Si CMake no está en `PATH`, indica su ruta explícitamente:

```sh
CMAKE='C:\Users\USER\scoop\apps\cmake\current\bin\cmake.exe' cargo run --release
```

Solo puede ejecutarse una instancia de Rustify por ordenador: un segundo inicio sale inmediatamente, así que detén el primer proceso antes de volver a ejecutarlo (64719 es solo un puerto de guardia interno, no una configuración del usuario).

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

## Comportamiento

- Máximo 100 canciones en la cola. Las búsquedas de `/play` están limitadas a 15 minutos; los enlaces directos de YouTube Music/YouTube/SoundCloud también se rechazan cuando yt-dlp informa de una duración conocida superior a 15 minutos; los enlaces de Apple Music usan la duración de los metadatos sin la comprobación de 15 minutos; la cola sigue rechazando canciones de más de 30 minutos cuando se conoce su duración.
- `/play <query>` toma los metadatos canónicos (título, artista, duración, portada) de Apple Music mediante la iTunes Search API y Deezer, y después busca audio primero en YouTube Music a través de `music.youtube.com/search` con el filtro Songs `sp` y `--playlist-items 1-3`, usando `scsearch3:` de SoundCloud como respaldo, no los habituales `ytsearch:`/`ytsearch3:`. Se rechazan los resultados cuyo título contenga un marcador de vídeo musical (`music video`, `musik video`, `video musik`, `official video`, `official mv`, los tokens `mv`/`m/v`, `video klip`/`video clip`). La duración se sigue comprobando con los metadatos canónicos (±25 s) cuando está disponible. También se rechazan los resultados de más de 15 minutos y los títulos que claramente no son canciones (tráilers, reacciones, tutoriales, álbumes completos, transmisiones en directo, pódcasts).
- `/play` también acepta enlaces directos de Deezer, SoundCloud, YouTube y YouTube Music. Los enlaces de Deezer no se pueden reproducir porque yt-dlp rechaza DRM y el bot informa de que el enlace no se puede abrir; los metadatos de Deezer se siguen usando para la búsqueda de metadatos canónicos de `/play`. Los enlaces de Apple Music también son solo de metadatos. Los enlaces de YouTube Music, YouTube y SoundCloud se reproducen normalmente, incluidas las URLs de vídeos musicales que el usuario pega explícitamente. Las fuentes fuera de esa lista aún no se admiten.
- `/radio` usa `text.pollinations.ai` como backend principal (el modelo `openai`): sin token, sin SLA y limitado a 1 petición cada 45 segundos por IP — la siguiente petición dentro de esa ventana se rechaza con `402 FREE_LIMIT` hasta que termine el enfriamiento. Las sugerencias se verifican en Apple Music/Deezer antes de reproducirse; se descartan los candidatos falsos. Si todos los candidatos son falsos, `/radio` devuelve el mensaje "Model hanya menghasilkan lagu yang tidak ditemukan di katalog. Coba lagi." Si Pollinations falla, `/radio` prueba el Space de Gradio en `HF_SPACE` como respaldo ordenado (deja `HF_SPACE` vacío si no se usa); si todos fallan y el bot está inactivo, reproduce la canción de la cola más similar a la de referencia. Si ya se está reproduciendo una canción, un fallo del backend de `/radio` no cambia la reproducción; el bot solo envía un mensaje de respaldo en lugar de reproducir realmente una canción de la cola.
- Cuando una canción termina, la siguiente se elige de la cola por similitud (mismo artista, palabras del título, duración similar), y los empates conservan el orden de la cola; `/shuffle` sigue siendo aleatorio simple y `/skip` sigue siendo FIFO.
- El bot sale después de 5 segundos inactivo, o cuando solo queda él en el canal de voz.
- `/stop`, `/leave`, `/loop`, `/shuffle` y todos los botones del panel requieren Manage Server o el rol DJ.
- Los demás comandos exigen que quien los invoque esté en el canal de voz del bot.

## Panel musical

- `/play` crea un embed de panel persistente por servidor; el panel se actualiza en el lugar, no se reenvía.
- Un panel consta de un embed y una fila de cuatro botones; no hay una segunda fila de componentes.
- La etiqueta de estado en mayúsculas aparece como autor del embed: `SEDANG DIPUTAR`, `DIJEDA`, `MENYIAPKAN…`, o `IDLE`. El título de la canción se muestra en mayúsculas, los espacios y saltos de línea se reducen a un solo espacio y se corta en 80 caracteres con `…` al final; un título vacío usa `TANPA JUDUL` (o `MENYIAPKAN LAGU…` mientras se prepara).
- El borde lateral del embed representa el estado: naranja `#F74C00` durante la reproducción, azul blurple `#5865F2` en pausa, gris `#8B93A1` al preparar y carbón `#2B2D31` inactivo. Los colores de fondo y texto del embed siguen siendo los de Discord.
- La tira de progreso de 24 celdas usa bloques de 1/8 (`▏▎▍▌▋▊▉`), un único cabezal `●` y marcas de tiempo `m:ss` en ambos extremos, todo dentro de código en línea. Cuando se desconoce la duración, la tira coloca el cabezal en la primera celda, rellena el resto con `─` y escribe `--:--`.
- Debajo de la tira hay una línea de leyenda: `Sisa m:ss` cuando se conoce la duración, `Menyiapkan audio` mientras se prepara o `Durasi belum diketahui` cuando la duración nunca estuvo disponible.
- Los metadatos (`Diminta oleh <@id>` y `Loop aktif`) aparecen en una línea y se omiten cuando están vacíos. La miniatura solo se adjunta cuando su URL empieza por `http://` o `https://`; otras URLs se ignoran para que las ediciones del panel no fallen.
- La lista de siguientes canciones está en el campo `Berikutnya`, numerada, con un máximo de 3, y el campo se omite cuando no hay ningún título que se pueda mostrar.
- Cuando la cola está vacía, el panel muestra el autor `IDLE`, el título `ANTREAN KOSONG` y la descripción `Jalankan /play untuk memutar lagu.`, sin tira, miniatura ni campo.
- La posición de la canción se actualiza cada 10 segundos mientras la reproducción está en marcha.
- Los botones son texto sin emoji: `Jeda` durante la reproducción / `Lanjut` en pausa, `Lewati`, `Loop` / `Loop aktif` y `Acak`; todos requieren el rol DJ o Manage Server. Inactivo, los cuatro están desactivados; al preparar, solo `Jeda` está desactivado.
- Los botones antiguos del panel se rechazan —tras un reinicio, `/leave` o cuando el bot sale automáticamente por inactividad— con la respuesta efímera "Panel sudah kedaluwarsa, pakai /play lagi."
- `prototype/panel.html` es una maqueta interactiva autónoma: cuatro estados con bordes laterales que coinciden con la paleta anterior, además de un deslizador manejable con el teclado en el estado Playing, con las mismas reglas de glifos que el panel real y respetando `prefers-reduced-motion`. Los embeds de Discord no pueden mostrar un deslizador interactivo; solo se muestra la tira de texto que se actualiza en cada ciclo.
- Los enlaces de Apple Music no se reproducen directamente: el bot obtiene sus metadatos y luego busca audio coincidente mediante la búsqueda de YouTube Music con filtro Songs o SoundCloud.

## Estructura de archivos

- `src/queue.rs` — cola pura, con pruebas unitarias.
- `src/audio.rs` — songbird + yt-dlp.
- `src/catalog.rs` — búsqueda de metadatos iTunes/Deezer y resolución de audio con yt-dlp.
- `src/commands.rs` — comandos de barra.
- `src/config.rs` — configuración del entorno.
- `src/main.rs` — configuración del cliente y manejo de eventos.

## Pruebas

```sh
cargo test --bin rustify
```

Ejecuta 76 pruebas unitarias (1 prueba de red marcada con `#[ignore]`).

Las pruebas unitarias no usan la red. Para probar la ruta real de `/radio`, ejecuta `cargo test --bin rustify radio_pipeline_live -- --ignored --nocapture`. Esta prueba necesita `yt-dlp` en `PATH` y llama a Pollinations y a Apple Music/Deezer; deja 45 segundos entre ejecuciones para no alcanzar el límite gratuito.

Prueba E2E manual (necesita una cuenta de Discord, no se puede ejecutar automáticamente):

1. Rellena `DISCORD_TOKEN` en `.env` y ejecuta `cargo run --release`.
2. Invita al bot a un servidor y comprueba que aparecen los comandos de barra.
3. Ejecuta `/play` para una canción y después `/radio` sin opciones.
4. Comprueba que el panel y `/queue` muestran las canciones posteriores.

## Licencia

Distribuido bajo la licencia MIT. Consulta [LICENSE](LICENSE).

Código fuente: [github.com/Lang-png-droid/rustify](https://github.com/Lang-png-droid/rustify).
