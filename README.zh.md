<p align="center">
  <img src="assets/banner.svg" alt="Rustify — 用 Rust 编写的 Discord 音乐机器人" width="880">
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

用 Rust 编写的 Discord 音乐机器人：歌曲元数据来自 Apple Music (iTunes) 与 Deezer，音频来自 YouTube Music（Songs 筛选）并以 SoundCloud 作为后备，通过 songbird + yt-dlp 播放，每个服务器拥有独立队列。

## 前置条件

- 使用 MSVC 工具链的 Rust（`x86_64-pc-windows-msvc`）。
- `PATH` 中的 CMake — 构建 `libopus` 所必需。
- `PATH` 中的 `yt-dlp`。
- 一个 Discord 机器人令牌。使用 `bot` 和 `applications.commands` 授权范围邀请机器人。

**不**需要 Server Members intent。语音 intent 由 songbird 处理。

## 配置

```sh
cp .env.example .env
```

然后填写 `.env`：

| 变量 | 必填 | 用途 |
| --- | --- | --- |
| `DISCORD_TOKEN` | 是 | 机器人令牌。 |
| `GUILD_ID` | 否 | 在该 guild 中即时注册斜杠命令，而非全局注册。 |
| `DJ_ROLE_ID` | 否 | 除 Manage Server 外，允许使用 `/stop`、`/leave`、`/loop`、`/shuffle` 以及面板按钮的角色。 |
| `YTDLP_COOKIES` | 否 | Netscape cookie 文件的路径，用于有年龄/地区限制的视频。 |
| `HF_SPACE` | 否 | `/radio` 的可选后备：公开 HF Gradio Space 的 ID，多个可用逗号分隔为有序链。留空则仅使用免费的 Pollinations AI。无需令牌。 |

## 运行

```sh
cargo run --release
```

如果 CMake 不在 `PATH` 中，请显式传入其路径：

```sh
CMAKE='C:\Users\USER\scoop\apps\cmake\current\bin\cmake.exe' cargo run --release
```

每台电脑只能运行一个 Rustify 实例：第二次启动会立即退出，因此再次运行前请先停止第一个进程（64719 仅是内部保护端口，不是用户配置）。

## 命令

| 命令 | 说明 |
| --- | --- |
| `/ping` | 检查 Rustify 是否仍在运行 |
| `/play <query>` | 按标题或链接搜索歌曲，然后加入队列 |
| `/radio <query>`（可选） | 播放与参考歌曲相似的后续歌曲 |
| `/skip` | 跳过当前播放的歌曲 |
| `/pause` | 暂停当前播放的歌曲 |
| `/resume` | 恢复已暂停的歌曲 |
| `/queue` | 查看歌曲队列 |
| `/stop` | 停止播放并清空队列 |
| `/leave` | 将 Rustify 移出语音频道 |
| `/loop` | 切换队列循环 |
| `/shuffle` | 打乱队列中的歌曲顺序 |

## 行为

- 队列中最多 100 首歌曲。`/play` 搜索上限为 15 分钟；当 yt-dlp 报告的时长已知且超过 15 分钟时，直接的 YouTube Music/YouTube/SoundCloud 链接同样会被拒绝；Apple Music 链接使用元数据时长，不做 15 分钟检查；当时长已知时，队列仍会拒绝超过 30 分钟的歌曲。
- `/play <query>` 通过 iTunes Search API 和 Deezer 从 Apple Music 获取规范元数据（标题、艺术家、时长、封面），然后优先在 YouTube Music 上查找音频：经由 `music.youtube.com/search`，使用 Songs 筛选 `sp` 与 `--playlist-items 1-3`，并以 SoundCloud 的 `scsearch3:` 作为后备 — 而不是通常的 `ytsearch:`/`ytsearch3:`。标题包含音乐视频标记（`music video`、`musik video`、`video musik`、`official video`、`official mv`、`mv`/`m/v` 标记、`video klip`/`video clip`）的结果会被拒绝。可用时，时长仍会与规范元数据比对（±25 s）。超过 15 分钟的结果以及明显不是歌曲的标题（预告片、反应视频、教程、完整专辑、直播、播客）也会被拒绝。
- `/play` 也直接接受 Deezer、SoundCloud、YouTube 和 YouTube Music 链接。Deezer 链接无法播放，因为 yt-dlp 拒绝 DRM，机器人会报告该链接无法打开；Deezer 元数据仍用于 `/play` 的规范元数据搜索。Apple Music 链接同样仅用于元数据。YouTube Music、YouTube 和 SoundCloud 链接可正常播放，包括用户显式粘贴的音乐视频 URL。该列表之外的来源尚不支持。
- `/radio` 以 `text.pollinations.ai` 作为主要后端（`openai` 模型）：无需令牌、无 SLA，且限制为每 IP 每 45 秒 1 次请求 — 该时间窗内的下一次请求会被拒绝并返回 `402 FREE_LIMIT`，直到冷却结束。建议会先经 Apple Music/Deezer 验证再播放；虚假候选会被丢弃。若所有候选都是假的，`/radio` 返回消息 "Model hanya menghasilkan lagu yang tidak ditemukan di katalog. Coba lagi."。若 Pollinations 失败，`/radio` 会尝试 `HF_SPACE` 上的 Gradio Space 作为有序后备（未使用时请将 `HF_SPACE` 留空）；若全部失败且机器人处于空闲状态，它会播放队列中与参考歌曲最相似的歌曲。若已有歌曲正在播放，`/radio` 后端失败不会改变播放；机器人只会发送一条后备消息，而不会真正从队列播放歌曲。
- 歌曲结束后，下一首会按相似度从队列中挑选（同一艺术家、标题中的词、相近时长），得分相同时保持队列顺序；`/shuffle` 仍是纯随机，`/skip` 仍是 FIFO。
- 机器人空闲 5 秒后离开，或当语音频道中只剩它自己时离开。
- `/stop`、`/leave`、`/loop`、`/shuffle` 以及每个面板按钮都需要 Manage Server 或 DJ 角色。
- 其他命令要求调用者位于机器人所在的语音频道。

## 音乐面板

- `/play` 为每个服务器创建一个持久的面板嵌入消息；面板就地更新，不会重复发送。
- 一个面板由一条嵌入消息和一行四个按钮组成；没有第二行组件。
- 大写的状态标签作为嵌入消息的作者显示：`SEDANG DIPUTAR`、`DIJEDA`、`MENYIAPKAN…` 或 `IDLE`。歌曲标题以大写显示，空格/换行折叠为单个空格，并在 80 个字符处截断并加上 `…`；标题为空时使用 `TANPA JUDUL`（准备中时为 `MENYIAPKAN LAGU…`）。
- 嵌入消息的侧边边框表示状态：播放时为橙色 `#F74C00`，暂停时为 blurple 紫 `#5865F2`，准备时为灰色 `#8B93A1`，空闲时为炭灰 `#2B2D31`。嵌入消息的背景色和文字颜色保持 Discord 默认。
- 24 格的进度条使用 1/8 方块（`▏▎▍▌▋▊▉`）、一个 `●` 播放头，以及两端的 `m:ss` 时间戳，全部位于行内代码中。时长未知时，进度条把播放头放在第一格，其余用 `─` 填充，并显示 `--:--`。
- 进度条下方有一行说明文字：时长已知时为 `Sisa m:ss`，准备中为 `Menyiapkan audio`，时长从未获取到时为 `Durasi belum diketahui`。
- 元数据（`Diminta oleh <@id>` 和 `Loop aktif`）显示在一行，为空时省略。仅当缩略图 URL 以 `http://` 或 `https://` 开头时才会附加；其他 URL 会被忽略，以免面板编辑失败。
- 即将播放的歌曲列表位于 `Berikutnya` 字段，带编号，最多 3 首；没有可显示的标题时省略该字段。
- 队列为空时，面板显示作者 `IDLE`、标题 `ANTREAN KOSONG` 和描述 `Jalankan /play untuk memutar lagu.`，不含进度条、缩略图或字段。
- 播放期间歌曲位置每 10 秒刷新一次。
- 按钮为纯文本、无 emoji：播放时 `Jeda` / 暂停时 `Lanjut`、`Lewati`、`Loop` / `Loop aktif` 和 `Acak`；它们都需要 DJ 角色或 Manage Server。空闲时四个按钮均禁用，准备中只有 `Jeda` 禁用。
- 旧面板按钮会被拒绝 — 重启后、`/leave` 后，或机器人因空闲自动离开时 — 并以临时消息回复 "Panel sudah kedaluwarsa, pakai /play lagi."
- `prototype/panel.html` 是自包含的交互式原型：四种状态，侧边边框与上面的配色一致，播放状态还带有可用键盘操作的拖动条，使用与真实面板相同的字形规则，并遵循 `prefers-reduced-motion`。Discord 嵌入消息无法渲染交互式滑块；实际只显示每次刷新时更新的文本进度条。
- Apple Music 链接不会直接播放：机器人获取其元数据，然后通过 YouTube Music 的 Songs 筛选搜索或 SoundCloud 查找匹配的音频。

## 文件结构

- `src/queue.rs` — 纯队列，含单元测试。
- `src/audio.rs` — songbird + yt-dlp。
- `src/catalog.rs` — iTunes/Deezer 元数据搜索与 yt-dlp 音频解析。
- `src/commands.rs` — 斜杠命令。
- `src/config.rs` — 环境配置。
- `src/main.rs` — 客户端设置与事件处理。

## 测试

```sh
cargo test --bin rustify
```

运行 76 个单元测试（1 个网络测试标记为 `#[ignore]`）。

单元测试不访问网络。要测试真实的 `/radio` 路径，运行 `cargo test --bin rustify radio_pipeline_live -- --ignored --nocapture`。该测试需要 `PATH` 中的 `yt-dlp`，并会调用 Pollinations 以及 Apple Music/Deezer；两次运行之间请间隔 45 秒，以免触及免费额度上限。

手动 E2E 测试（需要 Discord 账号，无法自动运行）：

1. 在 `.env` 中填写 `DISCORD_TOKEN`，然后运行 `cargo run --release`。
2. 邀请机器人加入服务器，并确认斜杠命令已出现。
3. 为一首歌运行 `/play`，然后不带选项运行 `/radio`。
4. 检查面板和 `/queue` 是否显示后续歌曲。

## 许可证

基于 MIT 许可证分发。参见 [LICENSE](LICENSE)。

源代码：[github.com/Lang-png-droid/rustify](https://github.com/Lang-png-droid/rustify)。
