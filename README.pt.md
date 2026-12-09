<p align="center">
  <img src="assets/banner.svg" alt="Rustify — bot de música para Discord em Rust" width="880">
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

Um bot de música para Discord em Rust: metadados do Apple Music (iTunes) e do Deezer, áudio do YouTube Music ou do SoundCloud via songbird + yt-dlp, uma fila por guild.

## Início rápido

- Rust com o toolchain MSVC (`x86_64-pc-windows-msvc`), `yt-dlp` e CMake no `PATH` (compila o `libopus`).
- Convide o bot com os escopos `bot` e `applications.commands` — sem a intent Server Members, o songbird cuida da voz.
- Copie `.env.example` para `.env` (`cp .env.example .env`) e preencha:

| Variável | Obrigatória | Finalidade |
| --- | --- | --- |
| `DISCORD_TOKEN` | sim | Token do bot. |
| `GUILD_ID` | não | Registra os slash commands naquela guild na hora, em vez de globalmente. |
| `DJ_ROLE_ID` | não | Cargo autorizado a usar `/stop`, `/leave`, `/loop`, `/shuffle` e os botões do painel. |
| `YTDLP_COOKIES` | não | Caminho para um arquivo de cookies Netscape, para vídeos restritos por idade/região. |
| `HF_SPACE` | não | Fallback opcional do `/radio`: ID de um HF Gradio Space público, separado por vírgula como cadeia ordenada; vazio = só o Pollinations gratuito. |

Rode `cargo run --release`.
Se o CMake não estiver no `PATH`, informe o caminho: `CMAKE='C:\Users\USER\scoop\apps\cmake\current\bin\cmake.exe' cargo run --release`.
Só uma instância por máquina — a segunda sai na hora (64719 é apenas uma porta interna de proteção, não configuração do usuário).

## Comandos

| Comando | Descrição |
| --- | --- |
| `/ping` | Verifica se o Rustify ainda está no ar |
| `/play <query>` | Busca uma música por título ou link e adiciona à fila |
| `/radio <query>` (opcional) | Toca músicas seguintes parecidas com uma música de referência |
| `/skip` | Pula a música que está tocando |
| `/pause` | Pausa a música que está tocando |
| `/resume` | Retoma a música pausada |
| `/queue` | Mostra a fila de músicas |
| `/stop` | Para a reprodução e limpa a fila |
| `/leave` | Remove o Rustify do canal de voz |
| `/loop` | Liga/desliga o loop da fila |
| `/shuffle` | Embaralha a ordem das músicas na fila |

## Como funciona

- No máximo 100 músicas na fila; as buscas do `/play` são limitadas a 15 minutos e a fila rejeita músicas acima de 30 minutos quando a duração é conhecida.
- `/play` pega título, artista, duração e capa do Apple Music (iTunes) e do Deezer, e o áudio do YouTube Music (filtro Songs) com fallback do SoundCloud.
- `/radio` gera as músicas seguintes com o Pollinations gratuito, verificadas no Apple Music/Deezer, com `HF_SPACE` como fallback.
- `/stop`, `/leave`, `/loop`, `/shuffle` e os botões do painel exigem Manage Server ou o cargo de DJ; o bot sai após 5 segundos idle.

## Detalhes

<details><summary>Detalhes</summary>

**Busca**

- Áudio: `music.youtube.com/search`, filtro Songs `sp`, `--playlist-items 1-3`.
- Fallback: SoundCloud `scsearch3:` — nunca `ytsearch:`/`ytsearch3:`.
- Rejeitados: marcadores de clipe (`music video`, `musik video`, `video musik`, `official video`, `official mv`, `mv`/`m/v`, `video klip`/`video clip`).
- Rejeitados: mais de 15 minutos, e o que não é música (trailers, reações, tutoriais, álbuns completos, lives, podcasts).
- Duração: ±25 s dos metadados canônicos quando conhecida.
- Links: Deezer e Apple Music são só metadados (o yt-dlp recusa DRM).
- Links: YouTube Music, YouTube e SoundCloud tocam, inclusive URLs de clipe coladas.

**Rádio**

- `text.pollinations.ai` (modelo `openai`), sem token, 1 requisição a cada 45 segundos por IP.
- Próxima requisição dentro dessa janela: `402 FREE_LIMIT` até o cooldown acabar.
- Candidatos são verificados no Apple Music/Deezer; os falsos são descartados.
- Todos falsos: "Model hanya menghasilkan lagu yang tidak ditemukan di katalog. Coba lagi."
- `HF_SPACE` é fallback ordenado; se tudo falhar com o bot idle, toca a música da fila mais parecida, senão só uma mensagem.

**Fila**

- A próxima música é escolhida por similaridade (mesmo artista, palavras no título, duração próxima); empates mantêm a ordem da fila.
- `/shuffle` continua aleatório puro, `/skip` continua FIFO.

**Painel**

- Um embed por guild, atualizado no lugar, mais uma linha de botões.
- Autor: `SEDANG DIPUTAR` / `DIJEDA` / `MENYIAPKAN…` / `IDLE`.
- Borda lateral: `#F74C00` tocando, `#5865F2` pausado, `#8B93A1` preparando, `#2B2D31` idle.
- Barra: 24 células, `━` para o tempo tocado, um playhead `●`, células vazias à frente, `m:ss` nas pontas, `--:--` quando a duração é desconhecida.
- Artwork: imagem do embed em largura total do iTunes (600×600) ou YouTube Music.
- `Player` abre `http://127.0.0.1:64720/{token}/{guild_id}/` na máquina que executa o bot: posição ao vivo, seek arrastável.
- Legenda: `Sisa m:ss` / `Menyiapkan audio` / `Durasi belum diketahui`.
- O título é cortado em 80 caracteres; vazio usa `TANPA JUDUL`.
- `Berikutnya` lista até 3; fila vazia mostra `ANTREAN KOSONG` e `Jalankan /play untuk memutar lagu.`.
- Botões: `Jeda`/`Lanjut`, `Lewati`, `Loop`/`Loop aktif`, `Acak`; um link `Player` é adicionado quando o player local está ativo.
- Painel antigo responde "Panel sudah kedaluwarsa, pakai /play lagi."
- Mockup: `prototype/panel.html`, mesmos glyphs, respeita `prefers-reduced-motion`.

</details>

## Testes

`cargo test --bin rustify` — 76 testes de unidade (1 teste de rede marcado com `#[ignore]`).
Caminho `/radio` ao vivo: `cargo test --bin rustify radio_pipeline_live -- --ignored --nocapture` (precisa de `yt-dlp`, chama o Pollinations e o Apple Music/Deezer, deixe 45 segundos entre execuções).

E2E manual: preencha `DISCORD_TOKEN`, rode `cargo run --release`, convide o bot, rode `/play` e depois `/radio`, e confira o painel e o `/queue`.

## Licença

Distribuído sob a licença MIT. Veja [LICENSE](LICENSE). Código-fonte: [github.com/Lang-png-droid/rustify](https://github.com/Lang-png-droid/rustify).
