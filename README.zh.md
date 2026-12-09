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

用 Rust 编写的 Discord 音乐机器人：元数据来自 Apple Music (iTunes) 与 Deezer，音频来自 YouTube Music 或 SoundCloud，经 songbird + yt-dlp 播放，每个服务器独立队列。

## 快速开始

- 使用 MSVC 工具链的 Rust（`x86_64-pc-windows-msvc`）、`yt-dlp`，以及 `PATH` 中的 CMake（用于构建 `libopus`）。
- 用 `bot` 和 `applications.commands` 授权范围邀请机器人 — 不需要 Server Members intent，语音由 songbird 处理。
- 复制 `.env.example` 为 `.env`（`cp .env.example .env`）并填写：

| 变量 | 必填 | 用途 |
| --- | --- | --- |
| `DISCORD_TOKEN` | 是 | 机器人令牌。 |
| `GUILD_ID` | 否 | 在该服务器内即时注册斜杠命令，而非全局注册。 |
| `DJ_ROLE_ID` | 否 | 允许使用 `/stop`、`/leave`、`/loop`、`/shuffle` 及面板按钮的角色。 |
| `YTDLP_COOKIES` | 否 | Netscape cookie 文件路径，用于有年龄/地区限制的视频。 |
| `HF_SPACE` | 否 | 可选的 `/radio` 后备：公开 HF Gradio Space ID，多个用逗号分隔为有序链；留空则仅用免费的 Pollinations。 |

运行 `cargo run --release`。
若 CMake 不在 `PATH` 中，请显式传入：`CMAKE='C:\Users\USER\scoop\apps\cmake\current\bin\cmake.exe' cargo run --release`。
每台电脑只能运行一个实例 — 第二次启动会立即退出（64719 仅是内部保护端口，不是用户配置）。

## 命令

| 命令 | 说明 |
| --- | --- |
| `/ping` | 检查 Rustify 是否仍在运行 |
| `/play <query>` | 按标题或链接搜索歌曲并加入队列 |
| `/radio <query>`（可选） | 播放与参考歌曲相似的后续歌曲 |
| `/skip` | 跳过当前播放的歌曲 |
| `/pause` | 暂停当前播放的歌曲 |
| `/resume` | 恢复已暂停的歌曲 |
| `/queue` | 查看歌曲队列 |
| `/stop` | 停止播放并清空队列 |
| `/leave` | 让 Rustify 离开语音频道 |
| `/loop` | 切换队列循环 |
| `/shuffle` | 打乱队列中的歌曲顺序 |

## 工作原理

- 队列最多 100 首；`/play` 搜索上限 15 分钟，时长已知时队列拒绝超过 30 分钟的歌曲。
- `/play` 从 Apple Music (iTunes) 与 Deezer 取标题、艺术家、时长和封面，再从 YouTube Music（Songs 筛选）取音频，SoundCloud 作为后备。
- `/radio` 用免费的 Pollinations 生成后续歌曲，经 Apple Music/Deezer 验证，`HF_SPACE` 作为后备。
- `/stop`、`/leave`、`/loop`、`/shuffle` 及面板按钮需要 Manage Server 或 DJ 角色；空闲 5 秒后机器人离开。

## 详情

<details><summary>详情</summary>

**搜索**

- 音频：`music.youtube.com/search`，Songs 筛选 `sp`，`--playlist-items 1-3`。
- 后备：SoundCloud `scsearch3:` — 不用 `ytsearch:`/`ytsearch3:`。
- 拒绝：音乐视频标记（`music video`、`musik video`、`video musik`、`official video`、`official mv`、`mv`/`m/v`、`video klip`/`video clip`）。
- 拒绝：超过 15 分钟，以及非歌曲内容（预告片、反应视频、教程、完整专辑、直播、播客）。
- 时长：已知时与规范元数据相差不超过 `±25 s`。
- 链接：Deezer 与 Apple Music 仅用于元数据（yt-dlp 拒绝 DRM）。
- 链接：YouTube Music、YouTube 与 SoundCloud 可播放，包括粘贴的音乐视频 URL。

**电台**

- `text.pollinations.ai`（`openai` 模型），无需令牌，每 IP 每 45 秒 1 次请求。
- 该时间窗内的下一次请求返回 `402 FREE_LIMIT`，直到冷却结束。
- 候选歌曲经 Apple Music/Deezer 验证，伪造的会被丢弃。
- 全部候选为伪造时：「Model hanya menghasilkan lagu yang tidak ditemukan di katalog. Coba lagi.」
- `HF_SPACE` 为有序后备；空闲时若全部失败，则播放队列中最相似的歌曲，否则只发消息。

**队列**

- 下一首按相似度挑选（同一艺术家、标题中的词、相近时长）；分数相同时保持队列顺序。
- `/shuffle` 仍是纯随机，`/skip` 仍是 FIFO。

**面板**

- 每个服务器一个嵌入消息，就地更新，另加一行按钮。
- 作者：`SEDANG DIPUTAR` / `DIJEDA` / `MENYIAPKAN…` / `IDLE`。
- 侧边色：播放 `#F74C00`，暂停 `#5865F2`，准备 `#8B93A1`，空闲 `#2B2D31`。
- 进度条：24 格，已播放部分为 `━`，一个 `●` 播放头，前方留空，两端 `m:ss`，时长未知时显示 `--:--`。
- 封面：使用 iTunes（600×600）或 YouTube Music 的全宽嵌入图片。
- `Player` 在运行机器人的机器上打开 `http://127.0.0.1:64720/{token}/{guild_id}/`：实时位置，可拖动的进度条。
- 说明文字：`Sisa m:ss` / `Menyiapkan audio` / `Durasi belum diketahui`。
- 标题最多 80 个字符，为空时使用 `TANPA JUDUL`。
- `Berikutnya` 最多列出 3 首；队列为空时显示 `ANTREAN KOSONG` 与 `Jalankan /play untuk memutar lagu.`。
- 按钮：`Jeda`/`Lanjut`、`Lewati`、`Loop`/`Loop aktif`、`Acak`；本地播放器启动时追加 `Player` 链接。
- 旧面板回复「Panel sudah kedaluwarsa, pakai /play lagi.」。
- 原型：`prototype/panel.html`，字形相同，遵循 `prefers-reduced-motion`。

</details>

## 测试

`cargo test --bin rustify` — 76 个单元测试（1 个网络测试标记 `#[ignore]`）。
实时 `/radio` 路径：`cargo test --bin rustify radio_pipeline_live -- --ignored --nocapture`（需要 `yt-dlp`，会调用 Pollinations 与 Apple Music/Deezer，两次运行间隔 45 秒）。

手动 E2E：填写 `DISCORD_TOKEN`，运行 `cargo run --release`，邀请机器人，运行 `/play` 再 `/radio`，检查面板与 `/queue`。

## 许可证

基于 MIT 许可证分发。参见 [LICENSE](LICENSE)。源代码：[github.com/Lang-png-droid/rustify](https://github.com/Lang-png-droid/rustify)。
