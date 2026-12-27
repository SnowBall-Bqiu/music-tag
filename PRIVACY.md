# Riffden 隐私与联网说明 / Privacy and network use

[中文版权声明](COPYRIGHT.md) · [Copyright notice in English](COPYRIGHT.en.md) · [English](#english)

## 中文

Riffden 优先在本机处理音乐。扫描本地文件、读写标签、编辑已有歌词和封面、改名、备份与撤销都可以离线完成。**如果你不希望向在线服务发送查询，请选择“仅使用本地功能”。**

### 如何选择和更改

首次使用时，Riffden 会自动展示版权声明全文。**保存选择后，下次使用同一数据目录时不再提醒。** 桌面和命令行共用这项设置。程序只保存最终选择，不记录滚动行为。

- **Windows 桌面**会以当前界面语言展示全文。请向下滚动至声明末尾，届时才能点击“仅使用本地功能”或“确认并继续”。你可以随时退出。
- **交互式终端**会按系统语言分屏展示全文。按回车查看下一页，输入 `q` 退出。只有到达末页才能输入下表中的选项。在末页直接按回车会取消本次操作。

| 选择 | 交互式终端输入 | 效果 |
| --- | --- | --- |
| 仅使用本地功能 | `l`、`local` 或 `本地` | 阻止 Riffden 的在线检索、资料和图片请求，以及 GitHub 更新检查。 |
| 确认并继续 | `y`、`yes` 或 `确认` | 允许使用在线功能。查询内容取决于执行的操作、选择的来源和设置。 |

你可以随时在桌面的“关于与隐私”中更改选择，或点击“查看版权声明”重新阅读。

命令行可用 `settings set --input` 提交 JSON。`MusicTag.settings.json` 中的 `network_choice` 可取 `local`（仅本地）、`online`（允许联网）或 `ask`（下次交互使用时询问）。要改为仅本地，可向 `settings set --input -` 的标准输入传入以下内容。

```json
{"settings":{"network_choice":"local"}}
```

**脚本和 AI 调用不会弹出交互提示。** 未作选择时，非交互式请求沿用原有命令协议，执行在线命令可能联网。随包提供的 Riffden Skill 要求在任务开始前告知使用者版权及联网范围。需要限制自动化任务时，请先在它实际使用的数据目录中设为 `local`。如果你另行授权其他工具或 AI 读取文件或命令回执，它们对这些数据的处理取决于各自的设置和隐私政策。

### 联网时发送什么

- **查询与匹配**可能向所选来源发送手动输入的关键词，或由歌名、艺术家、专辑名拼成的查询。缺少标题或选择按文件名搜索时，部分或全部不含扩展名的文件名可能成为关键词。文件名可能含个人信息，请在检索前检查。批量匹配和多来源组合可能发出多次查询。
- **曲目详情、歌词和图片**可能用到来源提供的歌曲、专辑、艺人或发行版本标识、曲名、时长、图片地址和尺寸。解析已保存的曲目关联时，会使用其中的来源和标识。图片可能由平台的内容分发网络或归档站提供。
- 这些请求不需要上传本地音频文件、整份音乐库、备份或完整目录路径。自行输入的搜索词会作为查询内容发送，请勿在其中填写密码、密钥或敏感路径。

下表列出八个音乐资料来源，并单列为 MusicBrainz 提供封面的 Cover Art Archive。只有使用相关功能时才需要相应的服务。实际返回内容取决于来源及其访问条件。

| 来源 | 请求方式与所用资料 |
| --- | --- |
| [网易云音乐](https://music.163.com/) | 非官方接口按关键词或曲目 ID 查询曲目、专辑、艺术家、封面及可用的歌词和译文。补全封面时可能一次查询多个曲目 ID。 |
| [QQ 音乐](https://y.qq.com/) | 非官方接口按关键词、歌曲或专辑等标识查询元数据、图片、歌词及可用译文。可能使用公开联想候选，再按歌曲标识补查详情。 |
| [酷狗音乐](https://www.kugou.com/) | 非官方接口使用关键词、平台歌曲标识（hash），按需使用曲名和时长，查询曲目、专辑、封面、歌词及可用译文。 |
| [酷我音乐](https://www.kuwo.cn/) | 非官方接口使用关键词或歌曲 ID 查询曲目、专辑、艺术家、图片和歌词。同一时间的多行歌词若未标明译文，会按原样保留。 |
| [MusicBrainz](https://musicbrainz.org/) | 通过[公开 API](https://musicbrainz.org/doc/MusicBrainz_API) 按关键词或 MusicBrainz 标识（MBID）查询录音、艺人和发行资料。 |
| [Cover Art Archive](https://coverartarchive.org/) | 按发行版本 MBID 和图片规格请求[专辑封面](https://musicbrainz.org/doc/Cover_Art_Archive/API)，可能跳转到 [Internet Archive](https://archive.org/) 下载图片。 |
| [Apple iTunes](https://itunes.apple.com/) | 通过 [iTunes Search API](https://performance-partners.apple.com/search-api) 按关键词或条目 ID 和商店地区查询歌曲、专辑、艺人发行资料、商店链接及图片。 |
| [Last.fm](https://www.last.fm/) | 通过 [Last.fm API](https://www.last.fm/api) 向 `ws.audioscrobbler.com` 发送自备的应用 API Key 和搜索词，或艺术家与曲名组合，查询曲目、专辑、艺人和可用图片。Music data provided by Last.fm. |
| [VGMdb](https://vgmdb.net/) | 第三方 [vgmdb.info](https://vgmdb.info/) 解析服务按关键词检索专辑，再按专辑 ID 查询曲目表和封面链接。该服务可能不可用。 |

### 更新检查和网络连接

手动检查更新，或在桌面启用“启动时检查更新”后，Riffden 会通过 `api.github.com` 查询本项目的最新正式版本。部分连接或网关故障下，程序可能改查同一仓库的 [GitHub 最新发行页](https://github.com/SnowBall-Bqiu/music-tag/releases/latest)。程序在本机比较版本，不会在检查时上传音乐资料、自动下载安装包或安装更新。启动检查默认关闭，可在设置中更改。

服务方通常能看到连接的出口 IP 地址、请求时间、请求内容及包含应用版本的客户端标识。请求使用 HTTPS。配置代理时，代理可能获知目标主机和连接信息。`RIFFDEN_UPDATE_PROXY` 仅用于更新检查，`RIFFDEN_CAA_PROXY` 仅用于 Cover Art Archive 及其归档图片。请只使用可信代理。

各服务按自己的条款和隐私政策处理请求。有关更新检查的服务方说明，请参阅 [GitHub 隐私声明](https://docs.github.com/en/site-policy/privacy-policies/github-general-privacy-statement)。切回仅本地可以阻止后续在线请求，无法撤回已经发出的查询。外部链接、系统查看器以及自行使用的云盘或网络共享由相应程序或服务处理。

### 保存在本机的资料

默认数据目录位于可执行文件所在目录。独立命令行可用 `--data-dir` 指定其他位置。

- `MusicTag.settings.json` 保存联网选择、启用的来源和其他偏好。`MusicTag.db` 可能记录文件路径、标签、修改历史和批次状态。`backups/` 中的撤销副本可能是完整音频文件。未完成的移动可能留下 `move-recovery/` 恢复记录。
- `cache/` 用于本地任务、会话等运行数据，`logs/` 中的诊断信息可能包含文件路径或错误详情。查看原图时，Windows 可能在系统临时目录的 `Riffden-ViewedCovers` 下生成图片副本，程序会尝试清理超过两天的临时图片。
- 为减少重复请求，当前进程会短时缓存搜索词、查询结果、资料、封面和更新信息。一般搜索及详情可复用约 5 分钟，部分来源和更新结果约 10 分钟，封面约 30 分钟。这些时间是可复用期限。关闭进程会释放内存缓存。已经保存到音频标签、外置歌词或图片、历史及备份中的内容仍会保留。
- Last.fm API Key 作为 HTTPS 查询参数发送给 Last.fm，运行期间可能保存在内存中。保存的密钥独立于普通设置。Windows 默认使用 `%LOCALAPPDATA%\Riffden\credentials`，由当前用户的 DPAPI 保护。Linux 默认使用 `$XDG_CONFIG_HOME/Riffden/credentials` 或 `~/.config/Riffden/credentials`，依靠目录 `0700` 和文件 `0600` 权限保护，程序不另行加密。`RIFFDEN_CREDENTIAL_DIR` 可指定其他私有目录。可在设置中移除已保存的密钥，若怀疑泄露，请同时向 Last.fm 申请撤销或更换。

清理历史或备份前，请先核对待恢复操作和撤销需求。分享诊断信息前请遮盖路径、密钥和个人资料。分发软件请使用干净的发行包，避免分享运行过的整个目录。更改联网选择不会删除本地资料。

如有隐私疑问，请联系 [report@bqiu.net](mailto:report@bqiu.net)。请勿在公开 Issue 中提交密钥、完整日志或其他敏感资料。

## English

Riffden processes music locally first. You can scan local files, read and write tags, edit existing lyrics and artwork, rename files, create backups and undo edits offline. **Choose “Use local features only” to keep Riffden from sending online queries.**

### Choosing and changing network access

Riffden automatically displays the full copyright notice on first use. **Once you save a choice, you won't be prompted again when using the same data directory.** The desktop app and command line share this preference. Riffden saves only your final choice and does not record your scrolling activity.

- **Windows desktop** displays the full notice in the current interface language. Scroll to the end to enable “Use local features only” and “Confirm and continue”. You can exit at any time.
- **Interactive terminals** display the full notice one screen at a time in the system language. Press Enter to advance or type `q` to quit. The options below are available only on the final screen. Pressing Enter there without a selection cancels the operation.

| Choice | Interactive terminal input | Effect |
| --- | --- | --- |
| Use local features only | `l`, `local` or `本地` | Blocks Riffden's online searches, metadata, lyrics and image requests, and GitHub update checks. |
| Confirm and continue | `y`, `yes` or `确认` | Allows online features. Requests depend on the operation, selected sources and settings. |

On the desktop, you can open “About and privacy” at any time to change your choice or select “View copyright notice” to read the notice again.

The CLI accepts JSON through `settings set --input`. The `network_choice` field in `MusicTag.settings.json` accepts `local` for local features only, `online` to allow network access, or `ask` to prompt on the next interactive use. For local features only, send the following JSON to the standard input of `settings set --input -`.

```json
{"settings":{"network_choice":"local"}}
```

**Scripts and AI clients do not receive an interactive prompt.** With no choice recorded, non-interactive calls follow the existing command protocol and online commands may send requests. The bundled Riffden Skill instructs the agent to explain copyright and network use before starting a task. To restrict automation, set `local` in the data directory it actually uses. If you separately authorize other tools or AI services to read files or command output, their own settings and privacy policies govern that processing.

### What online features send

- **Search and matching** may send keywords you enter or a query built from a track title, artist and album. If the title is missing or filename search is enabled, some or all of the filename without its extension may form part of the query. Check filenames for personal details before searching. Batch matching and combining multiple sources may send several queries.
- **Track details, lyrics and images** may use provider identifiers for a track, album, artist or release, a track title, duration, image URL or requested size. Resolving a saved track reference uses the source and identifier in that reference. Images may come from a content delivery network or an archive.
- These operations do not require uploading local audio files, your entire library, backups or full directory paths. Text entered in a search field is sent as query text. Keep passwords, keys and sensitive paths out of searches.

The table lists eight music information sources and, separately, the Cover Art Archive used with MusicBrainz. Each service is involved when you use the relevant features. Results depend on the provider and its access conditions.

| Source | Request and information |
| --- | --- |
| [NetEase Cloud Music](https://music.163.com/) | Unofficial interfaces use keywords or track IDs to look up tracks, albums, artists, artwork and available lyrics and translations. Resolving missing covers may involve a batch of track IDs. |
| [QQ Music](https://y.qq.com/) | Unofficial interfaces use keywords or identifiers such as track and album IDs to look up metadata, images, lyrics and available translations. Public search suggestions may be followed by requests for track details. |
| [KuGou Music](https://www.kugou.com/) | Unofficial interfaces use keywords, the provider's track identifier (hash) and, where needed, the title and duration to look up tracks, albums, covers, lyrics and available translations. |
| [Kuwo Music](https://www.kuwo.cn/) | Unofficial interfaces use keywords or a track ID for track, album and artist information, images and lyrics. Lines sharing a timestamp are preserved when translations are not identified. |
| [MusicBrainz](https://musicbrainz.org/) | The [public API](https://musicbrainz.org/doc/MusicBrainz_API) uses keywords or a MusicBrainz identifier (MBID) to look up recordings, artists and releases. |
| [Cover Art Archive](https://coverartarchive.org/) | The [cover request](https://musicbrainz.org/doc/Cover_Art_Archive/API) uses a release MBID and an image size. It may redirect to the [Internet Archive](https://archive.org/) for the image. |
| [Apple iTunes](https://itunes.apple.com/) | The [iTunes Search API](https://performance-partners.apple.com/search-api) uses keywords or item IDs and the storefront region to look up tracks, albums, releases by an artist, store links and images. |
| [Last.fm](https://www.last.fm/) | The [Last.fm API](https://www.last.fm/api) receives your application API key and keywords or an artist and track title at `ws.audioscrobbler.com` to look up tracks, albums, artists and available images. Music data provided by Last.fm. |
| [VGMdb](https://vgmdb.net/) | The third-party [vgmdb.info](https://vgmdb.info/) service receives album search terms, then album IDs for track listings and cover links. The service may be unavailable. |

### Update checks and connections

When you check for updates manually or enable the desktop startup check, Riffden requests the latest stable release for this project from `api.github.com`. Following certain connection or gateway failures, it may check the same repository's [latest release page on GitHub](https://github.com/SnowBall-Bqiu/music-tag/releases/latest). It compares versions locally. The check does not send music metadata, download installation packages or install updates. Startup checks are off by default and can be changed in settings.

A service can typically see the connection's public IP address, request time and contents, and a client identifier that includes the app version. Requests use HTTPS. A configured proxy may see the destination host and connection information. `RIFFDEN_UPDATE_PROXY` applies only to update checks. `RIFFDEN_CAA_PROXY` applies only to the Cover Art Archive and its archived images. Use only proxies you trust.

Each service handles requests under its own terms and privacy policy, including the [GitHub privacy statement](https://docs.github.com/en/site-policy/privacy-policies/github-general-privacy-statement). Switching to local features only blocks future requests but cannot retract queries already sent. Other applications and services handle links you open, external image viewing, cloud storage and network shares you choose to use.

### What stays on your device

The data directory defaults to the folder containing the executable. The standalone CLI accepts an alternative location through `--data-dir`.

- `MusicTag.settings.json` stores your network choice, enabled sources and other preferences. `MusicTag.db` may record paths, tags, edit history and batch status. Undo copies in `backups/` may contain full audio files. An unfinished move may leave recovery records in `move-recovery/`.
- `cache/` holds local task and session data. Diagnostics in `logs/` may include paths or error details. Viewing an original image on Windows can create a copy under `Riffden-ViewedCovers` in the system temporary directory. Riffden attempts to clean up temporary images more than two days old.
- To reduce repeat requests, the current process temporarily caches query text, results, metadata, covers and release information. Typical reuse windows are about five minutes for searches and details, ten minutes for some sources and update results, and thirty minutes for artwork. Exiting the process releases the in-memory caches. Content already saved in tags, sidecar files, image files, history or backups remains.
- Last.fm receives your API key as an HTTPS query parameter. The key may be held in memory during use. Saved keys are kept separately from regular settings. Windows uses the current user's DPAPI protection and defaults to `%LOCALAPPDATA%\Riffden\credentials`. Linux defaults to `$XDG_CONFIG_HOME/Riffden/credentials` or `~/.config/Riffden/credentials` and uses private permissions (`0700` for directories and `0600` for files). Riffden does not additionally encrypt the Linux key file. `RIFFDEN_CREDENTIAL_DIR` can specify another private location. You can remove a saved key in settings. If it may have been exposed, also revoke or rotate it with Last.fm.

Check for pending recovery and undo needs before clearing history or backups. Redact paths, keys and personal details before sharing diagnostics. Share a clean release package instead of a used installation directory. Changing the network preference does not delete local data.

For privacy questions, contact [report@bqiu.net](mailto:report@bqiu.net). Keep API keys, full logs and other sensitive information out of public issues.
