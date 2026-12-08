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

Um bot de música para Discord escrito em Rust: metadados das músicas vindos do Apple Music (iTunes) e do Deezer, áudio do YouTube Music (filtro Songs) com fallback do SoundCloud via songbird + yt-dlp, com uma fila por guild.

## Pré-requisitos

- Rust com o toolchain MSVC (`x86_64-pc-windows-msvc`).
- CMake no `PATH` — necessário para compilar o `libopus`.
- `yt-dlp` no `PATH`.
- Um token de bot do Discord. Convide o bot com os escopos `bot` e `applications.commands`.

A intent Server Members **não** é necessária. As intents de voz são tratadas pelo songbird.

## Configuração

```sh
cp .env.example .env
```

Depois preencha o `.env`:

| Variável | Obrigatória | Finalidade |
| --- | --- | --- |
| `DISCORD_TOKEN` | sim | Token do bot. |
| `GUILD_ID` | não | Registra os slash commands naquela guild na hora, em vez de globalmente. |
| `DJ_ROLE_ID` | não | Cargo autorizado a usar `/stop`, `/leave`, `/loop`, `/shuffle` e os botões do painel além de Manage Server. |
| `YTDLP_COOKIES` | não | Caminho para um arquivo de cookies Netscape, para vídeos restritos por idade/região. |
| `HF_SPACE` | não | Fallback opcional para `/radio`: ID de um HF Gradio Space público, vários podem ser separados por vírgula como uma cadeia ordenada. Deixe vazio para usar apenas a AI gratuita Pollinations. Sem token. |

## Execução

```sh
cargo run --release
```

Se o CMake não estiver no `PATH`, informe o caminho dele explicitamente:

```sh
CMAKE='C:\Users\USER\scoop\apps\cmake\current\bin\cmake.exe' cargo run --release
```

Só uma instância do Rustify pode rodar por computador: uma segunda execução sai imediatamente, então pare o primeiro processo antes de rodar de novo (64719 é apenas uma porta de proteção interna, não configuração do usuário).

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

## Comportamento

- No máximo 100 músicas na fila. As buscas do `/play` são limitadas a 15 minutos; links diretos do YouTube Music/YouTube/SoundCloud também são rejeitados quando a duração informada pelo yt-dlp é conhecida e passa de 15 minutos; links do Apple Music usam a duração dos metadados sem a checagem de 15 minutos; a fila ainda rejeita músicas acima de 30 minutos quando a duração é conhecida.
- `/play <query>` pega metadados canônicos (título, artista, duração, capa) do Apple Music via iTunes Search API e do Deezer, e então procura o áudio primeiro no YouTube Music via `music.youtube.com/search` com o filtro Songs `sp` e `--playlist-items 1-3`, tendo o `scsearch3:` do SoundCloud como fallback — e não o `ytsearch:`/`ytsearch3:` de sempre. Resultados cujo título contenha um marcador de clipe (`music video`, `musik video`, `video musik`, `official video`, `official mv`, os tokens `mv`/`m/v`, `video klip`/`video clip`) são rejeitados. A duração ainda é conferida contra os metadados canônicos (±25 s) quando disponível. Resultados com mais de 15 minutos e títulos que claramente não são músicas (trailers, reações, tutoriais, álbuns completos, transmissões ao vivo, podcasts) também são rejeitados.
- `/play` também aceita links do Deezer, SoundCloud, YouTube e YouTube Music diretamente. Links do Deezer não podem ser tocados porque o yt-dlp recusa DRM e o bot informa que o link não pode ser aberto; os metadados do Deezer continuam sendo usados na busca de metadados canônicos do `/play`. Links do Apple Music também são apenas metadados. Links do YouTube Music, YouTube e SoundCloud tocam normalmente, inclusive URLs de clipes que o usuário colou explicitamente. Fontes fora dessa lista ainda não são suportadas.
- `/radio` usa `text.pollinations.ai` como backend principal (o modelo `openai`): sem token, sem SLA, e limitado a 1 requisição por 45 segundos por IP — a requisição seguinte dentro dessa janela é rejeitada com `402 FREE_LIMIT` até o cooldown terminar. As sugestões são verificadas no Apple Music/Deezer antes de tocar; candidatos falsos são descartados. Se todos os candidatos forem falsos, o `/radio` retorna a mensagem "Model hanya menghasilkan lagu yang tidak ditemukan di katalog. Coba lagi." Se o Pollinations falhar, o `/radio` tenta o Gradio Space em `HF_SPACE` como fallback ordenado (deixe `HF_SPACE` vazio se não usar); se todos falharem e o bot estiver idle, ele toca da fila a música mais parecida com a de referência. Se já houver uma música tocando, uma falha do backend do `/radio` não muda a reprodução; o bot apenas envia uma mensagem de fallback em vez de realmente tocar uma música da fila.
- Quando uma música termina, a próxima é escolhida da fila por similaridade (mesmo artista, palavras no título, duração parecida), e pontuações empatadas mantêm a ordem da fila; `/shuffle` continua sendo aleatório puro e `/skip` continua FIFO.
- O bot sai após 5 segundos idle, ou quando só ele resta no canal de voz.
- `/stop`, `/leave`, `/loop`, `/shuffle` e todos os botões do painel exigem Manage Server ou o cargo de DJ.
- Os demais comandos exigem que quem chama esteja no canal de voz do bot.

## Painel de Música

- `/play` cria um embed de painel persistente por guild; o painel é atualizado no lugar, não reenviado.
- Um painel consiste em um embed e uma linha de quatro botões; não existe segunda linha de componentes.
- O rótulo de status em maiúsculas aparece como autor do embed: `SEDANG DIPUTAR`, `DIJEDA`, `MENYIAPKAN…` ou `IDLE`. O título da música é exibido em maiúsculas, espaços/quebras de linha são colapsados em um único espaço, e ele é cortado em 80 caracteres com um `…` no final; um título vazio usa `TANPA JUDUL` (ou `MENYIAPKAN LAGU…` enquanto prepara).
- A borda lateral do embed representa o estado: laranja `#F74C00` enquanto toca, blurple `#5865F2` enquanto pausado, cinza `#8B93A1` enquanto prepara, e charcoal `#2B2D31` enquanto idle. As cores de fundo e de texto do embed continuam sendo as do Discord.
- A barra de progresso de 24 células usa blocos de 1/8 (`▏▎▍▌▋▊▉`), um playhead `●` e timestamps `m:ss` nas duas pontas, tudo dentro de inline code. Quando a duração é desconhecida, a barra coloca o playhead na primeira célula, preenche o resto com `─` e escreve `--:--`.
- Abaixo da barra há uma linha de legenda: `Sisa m:ss` quando a duração é conhecida, `Menyiapkan audio` enquanto prepara, ou `Durasi belum diketahui` quando a duração nunca esteve disponível.
- Os metadados (`Diminta oleh <@id>` e `Loop aktif`) aparecem em uma linha e são omitidos quando vazios. A thumbnail só é anexada quando a URL dela começa com `http://` ou `https://`; outras URLs são ignoradas para que as edições do painel não falhem.
- A lista das próximas músicas fica no campo `Berikutnya`, numerada, no máximo 3, e o campo é omitido quando não há título que possa ser exibido.
- Quando a fila está vazia, o painel mostra o autor `IDLE`, o título `ANTREAN KOSONG` e a descrição `Jalankan /play untuk memutar lagu.`, sem barra, thumbnail ou campo.
- A posição da música é atualizada a cada 10 segundos enquanto a reprodução está rodando.
- Os botões são texto sem emoji: `Jeda` enquanto toca / `Lanjut` enquanto pausado, `Lewati`, `Loop` / `Loop aktif` e `Acak`; todos exigem o cargo de DJ ou Manage Server. Enquanto idle os quatro ficam desativados, e enquanto prepara apenas `Jeda` fica desativado.
- Botões de painéis antigos são rejeitados — depois de um restart, de um `/leave`, ou quando o bot sai sozinho por ficar idle — com a resposta ephemeral "Panel sudah kedaluwarsa, pakai /play lagi."
- `prototype/panel.html` é um mockup interativo autocontido: quatro estados com bordas laterais seguindo a paleta acima, mais um scrubber operável por teclado no estado Playing, usando as mesmas regras de glyph do painel real e respeitando `prefers-reduced-motion`. Embeds do Discord não conseguem renderizar um slider interativo; só a barra de texto atualizada a cada tick é mostrada.
- Links do Apple Music não são tocados diretamente: o bot busca os metadados deles e depois procura o áudio correspondente pela busca do YouTube Music com filtro Songs ou pelo SoundCloud.

## Estrutura de Arquivos

- `src/queue.rs` — fila pura, testada em unidade.
- `src/audio.rs` — songbird + yt-dlp.
- `src/catalog.rs` — busca de metadados no iTunes/Deezer e resolução de áudio pelo yt-dlp.
- `src/commands.rs` — slash commands.
- `src/config.rs` — configuração de ambiente.
- `src/main.rs` — preparação do client e tratamento de eventos.

## Testes

```sh
cargo test --bin rustify
```

Roda 76 testes de unidade (1 teste de rede marcado com `#[ignore]`).

Os testes de unidade não acessam a rede. Para testar o caminho real do `/radio`, rode `cargo test --bin rustify radio_pipeline_live -- --ignored --nocapture`. Esse teste precisa de `yt-dlp` no `PATH` e chama o Pollinations além do Apple Music/Deezer; deixe 45 segundos entre execuções para não estourar o limite gratuito.

Teste E2E manual (precisa de uma conta do Discord, não pode ser executado automaticamente):

1. Preencha `DISCORD_TOKEN` no `.env` e rode `cargo run --release`.
2. Convide o bot para um servidor e confirme que os slash commands aparecem.
3. Rode `/play` para uma música e depois `/radio` sem opções.
4. Confira que o painel e o `/queue` mostram as músicas seguintes.

## Licença

Distribuído sob a licença MIT. Veja [LICENSE](LICENSE).

Código-fonte: [github.com/Lang-png-droid/rustify](https://github.com/Lang-png-droid/rustify).
