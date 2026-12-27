# Riffden

![Riffden 品牌标志](branding/Riffden/riffden-wordmark.png)

**[简体中文](README.md) · [English](README.en.md)**

**文件索引**

| 想了解什么 | 相关文件 |
| --- | --- |
| 使用与下载 | [中文说明](README.md) · [English guide](README.en.md) · [v2.0.0 版本说明](docs/releases/v2.0.0.md) · [下载与校验文件](https://github.com/SnowBall-Bqiu/music-tag/releases/tag/v2.0.0) · [Linux 使用说明](scripts/linux-usage.md) |
| 版权与隐私 | [软件许可证](LICENSE) · [版权声明](COPYRIGHT.md) · [Copyright notice](COPYRIGHT.en.md) · [隐私说明](PRIVACY.md) · [第三方组件声明](scripts/THIRD-PARTY-NOTICES.txt) |
| 操作与自动化 | [格式和命令](docs/capabilities.md) · [Riffden Skill](skills/riffden/SKILL.md) · [操作示例](skills/riffden/references/usage.md) |
| 开发与测试 | [WinUI 开发](apps/MusicTag.WinUI/README.md) · [音乐源实现](crates/music-tag-providers/README.md) · [测试说明](TESTING.md) · [GitHub Actions](https://github.com/SnowBall-Bqiu/music-tag/actions) |

**章节目录**

[项目简介](#项目简介) · [下载与校验](#下载与校验) · [首次使用与隐私](#首次使用与隐私) · [编辑与整理](#编辑与整理) · [在线资料来源](#在线资料来源) · [匹配与封面](#匹配与封面) · [播放器复核](#播放器复核) · [命令行与自动化](#命令行与自动化) · [保存与恢复](#保存与恢复) · [更新与连接](#更新与连接) · [构建与测试](#构建与测试) · [致谢与版权](#致谢与版权)

## 项目简介

**给每首歌一个小窝。ฅ(•ω•)ฅ**

Riffden 是一款开源、本地优先的音乐标签编辑与音乐库整理工具，采用 Rust 与 WinUI 3 开发。你可以离线补齐整张专辑的标签，校准本地歌词，整理封面，再按标签批量命名或移动文件。想查资料时，可以选择在线来源，核对候选后再保存。

Windows x64 提供桌面版和命令行工具，界面可选简体中文、繁体中文或英文。Linux x64 提供独立命令行工具。两端共用 Rust 核心。名称里的 **riff** 是一段音乐动机，**den** 是安放收藏的小空间。[品牌标志](branding/Riffden/README.md)融合了字母 R、文件标签和唱片纹路。

## 下载与校验

**已安装初版 v2.0.0（`d78dfb6`）的用户，请手动重新下载。** 本次重新发布沿用 `v2.0.0` 标签，版本号相同，应用内的更新检查不会提示此次替换。请从 [GitHub 发布页](https://github.com/SnowBall-Bqiu/music-tag/releases/tag/v2.0.0) 重新下载对应平台的程序包和同名 `.sha256` 文件。Linux 包名没有变化，也要重新下载这两个文件。详见[双语版本说明](docs/releases/v2.0.0.md)。

| 平台 | 程序包 | 校验文件 |
| --- | --- | --- |
| Windows x64 桌面版与 CLI | [Riffden-2.0.0-win-x64.zip](https://github.com/SnowBall-Bqiu/music-tag/releases/download/v2.0.0/Riffden-2.0.0-win-x64.zip) | [ZIP 的 SHA-256](https://github.com/SnowBall-Bqiu/music-tag/releases/download/v2.0.0/Riffden-2.0.0-win-x64.zip.sha256) |
| Linux x64 CLI | [MusicTag-Linux-x64.tar.gz](https://github.com/SnowBall-Bqiu/music-tag/releases/download/v2.0.0/MusicTag-Linux-x64.tar.gz) | [TAR.GZ 的 SHA-256](https://github.com/SnowBall-Bqiu/music-tag/releases/download/v2.0.0/MusicTag-Linux-x64.tar.gz.sha256) |

**Windows**　把 ZIP 和校验文件放在同一个目录，在该目录打开 PowerShell。校验通过后，完整解压到新的可写目录，运行 `MusicTag.WinUI.exe`。保留 `MusicTag` 文件名是为了兼容已有安装和脚本。

```powershell
$zip = 'Riffden-2.0.0-win-x64.zip'
$expected = (Get-Content -LiteralPath "$zip.sha256" -Raw).Trim().Split(' ')[0]
if ((Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash -ne $expected) {
    throw 'SHA-256 mismatch'
}
Expand-Archive -LiteralPath $zip -DestinationPath .\Riffden-2.0.0-reissue
```

**Linux**　使用基于 glibc 的 x86_64 发行版，构建基线为 Debian 12。系统须有 glibc、libgcc 和 libstdc++。将新下载的压缩包和校验文件放入同一个新目录，用 `tar` 保留执行权限，保持 `music-tag-cli` 与 `libmusic_tag_native.so` 同目录。

```sh
sha256sum -c MusicTag-Linux-x64.tar.gz.sha256 &&
  tar -xzf MusicTag-Linux-x64.tar.gz &&
  cd MusicTag-Linux-x64 &&
  ./music-tag-cli --help
```

**升级前**请关闭旧程序，完整备份旧目录，在单独目录解压新包。迁移设置、数据库、备份及待恢复记录后，先确认能读取历史和恢复文件，再清理旧目录。请勿分发使用过的便携目录，里面可能有个人设置和完整音频备份。

## 首次使用与隐私

首次使用时，程序会用当前语言直接展示[版权声明](COPYRIGHT.md)全文。**读到末尾并明确选择后，程序会记住你的选择，下次启动不再提示。** 桌面版与交互式终端在同一数据目录中共用这项选择。有关网络请求和本地数据的详情，见[隐私说明](PRIVACY.md)。

- **Windows 桌面**　向下滚动，读到声明末尾后，“仅使用本地功能”和“确认并继续”才会启用。你随时可以点击“退出”或关闭窗口。未作选择时，下次启动仍会显示声明。
- **交互式终端**　声明按页显示。按回车翻到下一页，输入 `q` 退出。读到末页后才能在下表中选择。末页直接回车或输入其他内容会退出。查看帮助和 `schema` 无需确认。

| 桌面按钮 | 终端末页输入 | 效果 |
| --- | --- | --- |
| 仅使用本地功能 | `l`、`local` 或 `本地` | 允许本地整理，阻止在线检索、在线取图和更新检查 |
| 确认并继续 | `y`、`yes` 或 `确认` | 允许使用在线功能。开启启动检查时也会查询 GitHub |

以后可在“关于与隐私”中点击“查看版权声明”，或更改联网选择。两端也可以将以下内容保存为 `settings.json`，在程序目录运行 `music-tag-cli settings set --input settings.json`，按平台补上 `.\` 或 `./`。`network_choice` 可取 `local`（仅本地）、`online`（允许联网）或 `ask`（再次询问）。

```json
{"settings":{"network_choice":"local"}}
```

**管道和 AI 调用沿用 JSON 协议，不弹出交互提示。尚未作出选择时，非交互式在线命令仍可联网。** 如需限制自动化任务，请先在实际使用的数据目录中选择 `local`。使用 [Riffden Skill](skills/riffden/SKILL.md) 时，AI 须在每个新任务开始时，先告知第三方内容权利、投诉方式、是否联网以及会联系哪些来源，再读取曲库或调用 CLI。AI 应尊重用户的选择，不得代为确认或绕过拒绝。

在线查询可能向所选服务发送检索词、作品标识和图片请求。按设置，检索词可能包括文件名、艺术家或专辑名。Last.fm 查询需要你自己的应用密钥。请勿把密钥、密码或会话凭据发给 AI 或写进公开日志。更新检查会联系 GitHub。详情见[隐私说明](PRIVACY.md)。

## 编辑与整理

1. **添加音乐。** 拖入文件或文件夹，或用选择器添加。列表只保留在当前会话。新增路径会合并进列表并保留未保存编辑。“重新读取”只重读列表中的文件。程序不订阅目录、不在启动时恢复列表，也不导入旧版 `.dat` 目录清单。
2. **编辑标签。** 右侧依次是基本标签、歌词和封面。“保留”沿用每首歌的原值，“写入”提交新值，“清空”移除字段。多选时可以只改专辑名，让每一首歌保留自己的标题。标签批处理还支持查找替换、大小写、空白处理和简繁转换。
3. **处理歌词和封面。** 支持歌词导入导出、时间调整和规范化。可以从图片文件或其他音频读取封面，预览原图，调整尺寸、格式和质量。MP4 和 M4A 只能保存图片内容，无法保存封面类型和描述，保存结果会说明限制。
4. **重命名与归档。** 列表按 F2 修改单个文件名，回车提交，Esc 取消。批量命名可从标签生成文件名，也能从文件名按模板或正则提取标签。整理到目录时可同步同名歌词和 JPG、PNG、GIF、WebP、BMP 图片。更改选区或参数、生成预览失败时，需要重新预览并核对。
5. **区分移除与删除。** 从列表移除会保留磁盘文件。Windows 的“移到回收站”会请你确认，保留旁挂文件和备份。回收失败时不会改为永久删除。

扫描器识别 [19 个音频后缀](docs/capabilities.md)，实际读写能力取决于文件容器与标签。可过滤带有明确视频轨的 MP4 和 M4A，无法确认时保留。两端支持 TAK 的 APEv2 标签读写和清空，`tags redecode --original-bytes` 可以预览能还原的 MP3 ID3 字段。文件名、标签和歌词译文的简繁转换使用 OpenCC。

## 在线资料来源

八个可选音乐源的接入方式与功能如下。“支持”表示当前程序能处理来源提供的内容。单曲缺图、无译文、地区限制、接口变化或限流都可能影响实际结果。Cover Art Archive 单独列出，供 MusicBrainz 查询封面时使用。

| 来源 | 接入方式 | 元数据 | 封面或图片 | 歌词 | 独立译文 |
| --- | --- | --- | --- | --- | --- |
| [MusicBrainz](https://musicbrainz.org/) | [官方 API](https://musicbrainz.org/doc/MusicBrainz_API) | 支持 | 经封面档案库 | — | — |
| [Apple iTunes](https://itunes.apple.com/) | [官方 Search API](https://performance-partners.apple.com/search-api) | 支持 | 专辑图 | — | — |
| [网易云音乐](https://music.163.com/) | 非官方接入 | 支持 | 支持 | 支持 | 有则读取 |
| [QQ 音乐](https://y.qq.com/) | 非官方接入 | 支持 | 支持 | 支持 | 有则读取 |
| [酷狗音乐](https://www.kugou.com/) | 非官方接入 | 支持 | 支持 | 支持 | 有则读取 |
| [酷我音乐](https://www.kuwo.cn/) | 非官方接入 | 支持 | 支持 | 支持 | 不自动区分同一时间的多行文本 |
| [Last.fm](https://www.last.fm/) | [官方 API](https://www.last.fm/api)，自备 API Key | 支持 | 有则读取 | — | — |
| [VGMdb](https://vgmdb.net/) | 经第三方 [vgmdb.info](https://vgmdb.info/) | 专辑与曲目表 | 有则读取 | — | — |
| [Cover Art Archive](https://coverartarchive.org/) | [官方封面接口](https://musicbrainz.org/doc/Cover_Art_Archive/API)，按发行版标识查询 | — | 发行版封面 | — | — |

- **MusicBrainz** 数据库的核心数据采用 CC0，其他部分采用 CC BY-NC-SA 3.0，使用时请核对[数据许可](https://musicbrainz.org/doc/About/Data_License)及署名、非商业和相同方式共享条件。
- **[Cover Art Archive](https://musicbrainz.org/doc/Cover_Art_Archive)** 由 MusicBrainz 与 [Internet Archive](https://archive.org/) 合作建设。图片权利独立于数据库许可，公开可访问的封面仍可能受版权保护。
- **Apple 与 iTunes** 是 [Apple Inc. 的商标](https://www.apple.com/legal/intellectual-property/trademark/appletmlist.html)。可通过 [iTunes Store](https://www.apple.com/itunes/) 或结果中的商店链接查阅作品。按 Apple 的[使用条件](https://performance-partners.apple.com/search-api)，封面等推广素材限用于推广相应内容，需在附近放置经批准、直达作品商店页面的徽章等。仅署名或附链接不构成保存、嵌入、导出或分发图片的授权。
- **[Music data provided by Last.fm.](https://www.last.fm/)** 请使用[自己的应用密钥](https://www.last.fm/api/account/create)，保留作品来源链接，并遵守 [Last.fm API 条款](https://www.last.fm/api/tos)。
- 四个非官方接入的服务可能拒绝匿名请求。QQ 搜索建议会单独标注。酷我同一时间的多行歌词会按原样保留。[VGMdb 解析服务](https://github.com/hufman/vgmdb)依赖第三方维护，专辑演出者不会自动填成每首曲目的艺术家。

Riffden 与上述平台和服务没有官方隶属、合作、赞助或背书关系。平台名称与商标归各自权利人所有。参阅[第三方内容版权声明](COPYRIGHT.md)。

## 匹配与封面

“在线资料”和“自动匹配”分别保存十项字段的选择、写入方式及覆盖策略，包含封面、歌词、标题、艺术家、专辑、年份、音轨、碟号、流派和备注。窄窗口会重新排列选项，内容较多时可以滚动。

- 歌词和封面可写入标签、同名旁挂文件或两者。其他字段写入标签。选择只补空值时，程序在保存前逐文件重读最新内容，保留有值的字段和已有旁挂文件。手动编辑的字段以你的修改为准。
- “在线资料”先把候选放进编辑区，点击“保存标签”才写入。“自动匹配”先生成预览，核对并勾选，再点击“保存选中匹配”。可以按字段调整来源优先级，查看每一项的出处。批量匹配仅在明确选择多来源组合后扩展查询，曲目身份或发行版本不明时会分开候选。
- “在线查找封面”可按歌曲、专辑或艺术家搜索。有的来源按艺术家的专辑找图，有的从歌曲结果中筛选。先查看图片，再点击“加入编辑区”。只有下载成功才能预览，找不到图时可以改选其他来源或导入本地图片。
- 歌词可以只保留原文或译文，也可分行、同行、译文在前或错开显示。可跳过伴奏和纯音乐标题的歌词。自动匹配的网络并发数范围为 1–12，默认 4，整批搜索、详情与封面请求共享上限，各平台限速仍然有效。

## 播放器复核

1. 在 Windows 的“批量自动匹配”预览里，点击某首歌的“复核”，或右键选择“播放器复核…”。逐项对比本地标签、候选值、封面和歌词。复核沿用本次匹配的字段及来源设置。
2. 播放器只读本地音频。可以播放、暂停、调节音量或拖动进度条。双击带时间的歌词定位到对应位置。“跟随播放”自动滚动并高亮，不改变手动选中的行。小窗口可滚动正文，播放控制留在底部。
3. 在“歌词对照来源（按需读取）”选择本地原歌词或在线候选。切换来源只更新对照区。选中一个或多个有时间的段落，点击“用此来源替换选中时间段”。未选中的间隔会保留。缺少时间或对应文本时会提示原因。
4. 可以“撤销歌词修改”或“编辑完整歌词”。修改后需要重新选行。点击“确认并暂存”将修改保存在本次匹配项中并释放播放器，回到批量窗口点击“保存选中匹配”才写入文件。关闭前可暂存、放弃或继续复核，清空歌词需再次确认。
5. 确认过的手动歌词修改会覆盖这一曲的对应歌词，继续按所选标签或旁挂方式写入。只查看并确认不会覆盖歌词。禁用歌词字段时仍能播放和查看，要修改请先启用歌词并重新打开复核。

播放器使用 `Windows.Media.Playback.MediaPlayer`。能否播放取决于系统媒体组件和解码器。即使系统无法播放某种格式，仍可核对该文件中程序能读取的标签与歌词。

## 命令行与自动化

**Windows**　桌面已打开时，CLI 默认连接同一数据目录下的会话。选曲、编辑、匹配、逐曲复核和播放能在窗口中同步。指定 `--mode headless` 后可以使用明确路径独立处理文件。以下命令分别用于查看帮助、查看参数、列出会话、读取当前选区和扫描目录。读取选区需要先打开桌面。

```powershell
.\music-tag-cli.exe --help
.\music-tag-cli.exe schema tags set
.\music-tag-cli.exe desktop instances
.\music-tag-cli.exe list selected
.\music-tag-cli.exe --mode headless scan 'D:\音乐' --recursive
```

**Linux**　使用文件路径和独立模式。支持扫描、标签及歌词读写、匹配、改名、归档、备份撤销和任务控制。桌面选区、播放器和系统回收站仅限 Windows。`schema` 中的 `available` 标明命令是否可用。只读安装或多用户共用时，每次传入同一个可写的 `--data-dir`。

```sh
state="$HOME/.local/share/riffden"
./music-tag-cli --data-dir "$state" scan "$HOME/Music" --recursive
./music-tag-cli --data-dir "$state" tags read "$HOME/Music/Example.flac"
```

**批处理与 AI**　先用 `batch preview` 生成逐曲方案，再把核对过的完整成功行交给 `batch apply`。`online reference-set` 可保存来源和公开曲目标识。多步任务用 `task begin` 取得 ID，每条业务命令带同一个 `--task ID`，最后运行 `task end ID`。AI 可在授权范围内处理草稿和提交修改。任务期间用户可点击“取消任务”或运行 `task cancel ID` 阻止后续操作，已提交的改动需另行撤销。

程序支持 UTF-8 JSON 标准输入、`--input -` 和原有 `--request` 入口。随包提供 [Riffden Skill](skills/riffden/SKILL.md) 和[命令示例](skills/riffden/references/usage.md)。请先查询实际程序的 `schema`，再按可用命令操作。

## 保存与恢复

数据默认保存在实际运行的程序旁，包括 `MusicTag.settings.json`、`MusicTag.db`、`backups/`、`cache/` 和 `logs/`。Last.fm 密钥与普通设置分开保存。Windows 使用当前用户的 DPAPI，Linux 使用用户私有目录。换账户或迁移时请检查密钥配置，切勿复制他人的凭据。

| 目的 | 操作和注意事项 |
| --- | --- |
| 写入前确认 | `tags preview` 显示规范化值、容器限制和旁挂动作。可用同样的参数和 `--preview-id ID` 调用 `tags set`，拒绝已经过期的预览。写入先修改并校验副本，再替换原件。 |
| 清除标签 | `tags clear 文件 --tag TITLE` 只删标题。**`tags clear 文件 --clear-all` 和省略字段的 `tags clear 文件` 都会清除全部内嵌标签与封面。** 已有外置文件保留。 |
| 处理输出失败 | 歌词和封面导出的扩展名须与实际格式相符。默认保护同名文件。确认覆盖后再用 `--overwrite`。部分成功时，检查 `tag_saved` 和 `exports`，只将回执中的 `retry` 项交给 `batch retry`。 |
| 查历史与撤销 | “历史”显示备份状态及写入前后的字段差异。旧记录缺少写后值时会注明与当前值比较。`batch history` 可分页查找保存或改名的操作 ID。先运行 `batch check ID`，再用 `batch undo ID` 恢复安全项。冲突解决后可按原 ID 重试。单独导出的文件不会随撤销删除。`batch cleanup` 默认预览不可再撤销的已结束旧批次。 |
| 中断恢复 | 同卷移动写入 `move-recovery/` 记录，跨卷移动还会校验副本。操作中断或退出码为 5 时，用 `files pending` 查明状态并保留所有副本。核对后可用 `files confirm`、历史 ID 和当前文件版本修复写入记录，音频内容保持不变。 |
| 导入旧设置 | 先运行 `migration preview 旧版目录`，再用 `migration import 旧版目录 --preview-id ID` 导入支持的设置和历史。新版中明确选择过的值优先，包括手动选择的默认值。 |

## 更新与连接

允许联网后，`music-tag-cli update check` 可以查询 GitHub 正式版，不会自动下载安装。程序先请求发行 API。遇到符合条件的连接或网关故障时，还可以通过 GitHub 官方发行页核对正式版标签。证书校验失败、访问被拒绝或限流时会报告错误。更新检查比较版本号，同一版本的重新发布请到[发布页](https://github.com/SnowBall-Bqiu/music-tag/releases/tag/v2.0.0)手动下载。

- Docker 或 WSL 中若 `api.github.com` 与 `github.com` 都解析到 `127.0.0.1`，该地址可能只指向当前环境，无法连接宿主机的服务。在运行程序的环境中检查域名解析和代理设置。
- [封面档案服务](https://musicbrainz.org/doc/Cover_Art_Archive/API)可能把请求转到 `archive.org`。能访问检索入口仍可能取不到图片。连接超时与发行版缺图是不同情况。
- 需要代理时，可只为程序进程设置 `RIFFDEN_UPDATE_PROXY`（更新）或 `RIFFDEN_CAA_PROXY`（封面档案库及其图片）。两项都只接受可信的 HTTP 或 HTTPS 代理地址，省略凭据、路径、查询和片段。`NO_PROXY` 仍生效。未设置时沿用默认网络。程序不会自动启用已停用的代理、改写 hosts 或关闭证书校验。详见[连接说明](scripts/linux-usage.md#更新检查与在线封面)。

## 构建与测试

Rust 负责标签、联网、文件操作、备份、历史和设置。桌面使用 C# 与 XAML，通过 UTF-8 JSON C ABI 调用 Rust。核心依赖 TagLib 2.3.2、Tokio、reqwest、rustls、serde、SQLite、rusqlite、image、regex、encoding_rs 和 tracing。界面使用 .NET 10、Windows App SDK 1.8 和 CommunityToolkit.Mvvm。

**Windows x64**　准备 .NET 10 SDK、Rust MSVC 工具链、Visual Studio C++ Build Tools、Windows SDK 和 CMake。首次构建会下载并校验 TagLib 与 zlib 源码。在仓库根目录用 PowerShell 运行以下命令。第二行用于开发预览。

```powershell
./scripts/build.ps1 -Configuration Debug
./scripts/dev.ps1 -NoInitialBuild
```

预览脚本监视 C# 和 XAML，保存后编译并重开窗口。遇到未保存编辑时等待用户处理。可用 `-PreviewDirectory apps/MusicTag.WinUI/.build/preview` 隔离输出。需要保留窗口状态的 XAML Hot Reload 时，使用完整 Visual Studio 的调试器。详见 [WinUI 开发说明](apps/MusicTag.WinUI/README.md)。

正式构建运行 `./scripts/build.ps1 -Configuration Release`。每次使用 `dist/releases/` 下的独立目录，或通过 `-PackageDirectory` 指定新的或空的目录。脚本会处理编译路径，检查发布文件是否含本机目录，并核对 `App.xbf`、`MainWindow.xbf`、`MatchReviewWindow.xbf` 和 `MusicTag.WinUI.pri`。分发时使用生成的 ZIP 和 SHA-256 文件。

**Linux x64**　在支持 Linux 容器的 Docker Desktop 中运行 `./scripts/build-linux.ps1`。它会构建并测试独立 CLI，在 `dist/releases/` 下生成 `MusicTag-Linux-x64/`、TAR.GZ 和 SHA-256 文件。运行已解压的 CLI 不需要 Docker、Rust 或图形桌面。

本次重新发布的测试和打包流程在 [GitHub Actions](https://github.com/SnowBall-Bqiu/music-tag/actions) 运行，步骤见 [TESTING.md](TESTING.md)。历史记录包括[功能迁移清单](apps/MusicTag.WinUI/MIGRATION_STATUS.md)、[95 条问题与 31 项计划](docs/riffden-fixes-2026-12-27.md)及[初版 v2.0.0 的验收报告](docs/riffden-release-recheck-2026-12-27.md)。初版报告中的校验值和实测结果只对应当时的构建。请用本次下载的 `.sha256` 核对新包。

## 致谢与版权

Riffden 的部分功能设计与操作流程参照了 vinlxc 开发的[《音乐标签》（MusicTag）](https://www.cnblogs.com/vinlxc/p/11347744.html)。感谢原作者带来的设计启发。Riffden 独立开发和维护，与 MusicTag 原作者及其产品无官方隶属、合作或授权关系。也感谢开源组件维护者、资料贡献者以及反馈问题的用户。

当前项目代码采用 [GNU Affero 通用公共许可证第 3 版](LICENSE)（`AGPL-3.0-only`）。[`music-tag-taglib`](crates/music-tag-taglib/Cargo.toml) 保留 MIT 许可。第三方库、组件和词典沿用各自的许可，详见[第三方组件声明](scripts/THIRD-PARTY-NOTICES.txt)。

软件许可不授予音乐、歌词、译文、封面或其他第三方内容的使用权。请只处理有权使用的内容，并遵守来源平台条款。参阅[版权声明](COPYRIGHT.md)、[英文版权声明](COPYRIGHT.en.md)和[隐私说明](PRIVACY.md)。版权投诉与联系请发邮件至 [report@bqiu.net](mailto:report@bqiu.net)。
