# Riffden

![Riffden brand signature](branding/Riffden/riffden-wordmark.png)

Riffden 是由 MusicTag 重构而来的本地音乐标签与歌词整理工具，使用 Rust + WinUI 3。名称由 **riff**（音乐动机）与 **den**（私人收藏空间）组合而来。品牌图形把字母 R、文件标签和唱片弧线融为一体；素材及规范见 [品牌目录](branding/Riffden/README.md)。

Rust 负责音频标签、在线资料、文件操作、备份、历史及设置；C# / XAML 通过 UTF-8 JSON C ABI 调用 Rust，负责原生桌面交互。

## 许可证 / License

Riffden 的项目代码采用 [GNU Affero 通用公共许可证第 3 版](LICENSE)（`AGPL-3.0-only`）。[music-tag-taglib](crates/music-tag-taglib/Cargo.toml) 保留原有的 MIT 许可。第三方组件及词典沿用各自的许可，详见[随包声明](scripts/THIRD-PARTY-NOTICES.txt)。

Riffden is licensed under the [GNU Affero General Public License, version 3 only](LICENSE). The `music-tag-taglib` crate retains its MIT license. Third-party components and dictionaries keep their own licenses.

## 下载 Riffden 2.0.0

[中英文发布说明与校验文件](https://github.com/SnowBall-Bqiu/music-tag/releases/tag/v2.0.0) · [Windows x64 便携版](https://github.com/SnowBall-Bqiu/music-tag/releases/download/v2.0.0/Riffden-2.0.0-win-x64-d78dfb6.zip) · [Linux x64 CLI](https://github.com/SnowBall-Bqiu/music-tag/releases/download/v2.0.0/MusicTag-Linux-x64.tar.gz)

Windows 请完整解压到新的可写目录后运行 `MusicTag.WinUI.exe`。Linux 请使用 `tar -xzf MusicTag-Linux-x64.tar.gz` 保留可执行权限。旧版本的设置、数据库和备份存放在原程序目录内，升级前请先完整备份。

## CLI 与 Agent

桌面和 CLI 共用逐曲歌词与封面处理、改名和整批撤销、TAK 读写清空、MP3 原始字节修复及公开曲目 ID 关联。使用 `batch preview` 生成逐曲方案，核对后把选中行交给 `batch apply`。用 `batch history` 查找保存或改名记录，`batch check ID` 按需核验音频、备份和旁挂，再用 `batch undo ID` 恢复安全项。发生冲突时保留外部改动，解决冲突后可用原 ID 重试。

桌面列表中按 F2 修改单曲文件名，回车提交，Esc 取消。改名同步歌词和图片的开关与批量命名共用。可查阅 [95 条修复与 31 项计划对照](docs/riffden-fixes-2026-12-27.md) 和 [发布验收、已知限制与下载](docs/riffden-release-recheck-2026-12-27.md)。[能力表](docs/capabilities.md)随 CLI 目录生成。

### Linux x64

在支持 Linux 容器的 Docker Desktop 中执行 `./scripts/build-linux.ps1`。脚本从项目中读取源码和依赖，构建并测试 Linux x86_64 独立 CLI，在 `dist/releases/Riffden-版本-linux-x64-时间/` 生成 `MusicTag-Linux-x64/`、`.tar.gz` 以及 SHA-256 校验文件。发布到 Linux 时使用压缩包以保留执行权限。具体要求见 [Linux 使用说明](scripts/linux-usage.md)。

Linux 使用显式文件路径，支持扫描、标签和歌词读写、匹配、重命名、归档、备份撤销与任务控制。`schema` 的 `available` 标明当前平台能力。桌面选区、播放器和回收站仅在 Windows 提供。标签、文件名及译文的简繁转换在两端共用 OpenCC。

运行 `./music-tag-cli update check` 查询 GitHub 上的稳定版。提示域名只解析到回环地址时，请在运行程序的环境里检查 `api.github.com` 的解析和代理设置。容器中的 `127.0.0.1` 指向容器自身。程序不会改写 hosts 或关闭证书校验。网络暂不可用时可继续整理本地文件。

### Windows x64

从 Windows x64 便携目录运行 `music-tag-cli.exe`。桌面已开启时，CLI 默认接入当前会话，选曲、编辑、匹配、逐曲复核和播放会实时呈现在现有界面。桌面关闭时可用显式路径独立处理文件。

```powershell
.\music-tag-cli.exe --help
.\music-tag-cli.exe schema tags set
.\music-tag-cli.exe desktop instances
.\music-tag-cli.exe list selected
.\music-tag-cli.exe --mode headless scan 'D:\音乐' --recursive
```

多步流程用 `task begin` 建立任务，每次调用带上同一个 `--task ID`，结束时执行 `task end ID`。AI 可以自主处理草稿并直接提交修改。任务期间由 AI 控制相关操作，用户可点击「取消任务」阻止后续命令。原有 JSON 标准输入和 `--request` 入口仍可使用。

便携包包含 [Agent Skill](skills/riffden/SKILL.md) 和[中文使用说明](skills/riffden/references/usage.md)。从源码构建后，可运行 `./scripts/test-cli-desktop.ps1`，使用隔离的临时便携目录和生成的音频检查实际桌面联动。

### 更新与封面连接

`music-tag-cli update check` 查询 GitHub 正式版。程序支持为启动进程单独设置 `RIFFDEN_UPDATE_PROXY`（仅更新检查）或 `RIFFDEN_CAA_PROXY`（仅 Cover Art Archive 及其归档图片），不会自动启用已停用的系统代理。配置格式和容器网络排查见[在线连接说明](scripts/linux-usage.md#更新检查与在线封面)。

## 运行环境与编辑流程

已确认的技术栈为 Rust、TagLib 2.3.2 C ABI 桥、Tokio、reqwest / rustls、serde、SQLite / rusqlite、image、regex、encoding_rs、tracing，以及 .NET 10、Windows App SDK 1.8 和 CommunityToolkit.Mvvm。数据保存在**实际启动的可执行文件所在目录**，包括 `MusicTag.settings.json`、`MusicTag.db`、`backups/`、`cache/` 和 `logs/`。

右侧编辑区采用同一滚动页面，依次排列基本标签、歌词和封面。字段区分保留、写入、清空；多选时保留每个文件自己的未改字段。在线结果先填入编辑区，检查后保存。标签写入先处理副本并校验，再替换原件；保存历史和完整文件备份用于撤销。

自动匹配与在线资料共用十项字段配置：封面、歌词、标题、艺术家、专辑、年份、音轨、碟号、流派和备注。每项独立选择是否启用、写入方式和覆盖；歌词、封面可存到标签、同名文件或两者，其余字段写入标签。不覆盖时，在最终保存时逐文件读取最新内容，只补空值，并保留已有旁挂文件。在线资料的文件输出先暂存，点击保存标签才提交；自动匹配则随“保存选中匹配”提交。导出失败会明确报告，保留未完成内容。

两处分别记忆配置，均可选择原文、译文、分行、同一行、译文在前或错开显示，并可跳过伴奏、纯音乐标题的歌词。**网络并发数仅在自动匹配中设置**，范围 1–12，默认 4；整批搜索、详情和封面请求共用上限，MusicBrainz 等平台自身的限速仍然生效。

在线资料和自动匹配的配置弹窗会随可用窗口宽度调整字段表及来源选项排列；内容超出可用高度时可在弹窗内滚动。缩小窗口时仍可查看全部字段、写入方式、覆盖选项和八个来源，不必依靠横向拖动查看被裁掉的内容。

## 保存、恢复与升级

- 历史表显示记录时间、标题、艺术家、专辑、年份、音轨、碟号与备份状态。新记录显示该次实际写入前后的字段差异。对旧版或迁入的记录，若无写后值，界面会明确说明正在与当前载入值比较。升级时保留原有文件和记录，建议先备份整个数据目录。

- `tags preview` 显示规范化后的字段、容器限制和旁挂文件动作。给 `tags set` 传回相同请求和 `--preview-id`，可阻止确认后已经变化的保存。标签批处理、改名和归档须直接提交预览中的完整成功行。
- `tags clear 文件 --tag TITLE` 只删除标题。`tags clear 文件 --clear-all` 删除全部内嵌标签和封面。为兼容旧脚本，不带字段的 `tags clear 文件` 也会全清。两种操作都保留已有的外置文件。
- 直接导出只接受歌词或实际图片格式相符的后缀。默认保护已有文件。仅在确认覆盖时传 `--overwrite`。自动导出遇到同名文件会报告冲突。标签成功而导出失败时，可用回执里的 `retry` 只重试输出。
- `files pending` 列出未完成的移动、保存或撤销。保留所有恢复副本。核对写入记录后可用 `files confirm` 对应的历史 ID 和当前版本修复记录，操作不会改写音频。`batch history` 可以分页。`batch cleanup` 默认预览已结束且无法再撤销的旧批次。
- `migration preview 旧版目录` 会列出旧设置和历史的导入计划。核对后用 `migration import 旧版目录 --preview-id ID`。已明确设置的值优先，包括显式选择的默认值。
- Last.fm 密钥与普通设置分开保存。Windows 使用当前用户的 DPAPI，Linux 使用用户私有目录。移动数据目录或更换账户后须重新配置密钥。请勿分发用过的数据目录或旧设置副本。

## 播放器复核

1. 在“批量自动匹配”中生成匹配预览后，点击每首歌曲右侧的“复核”，或右键该条目选择“播放器复核…”。窗口展示本地封面或已准备的候选封面、全部标签的本地原值与待暂存值，以及本次配置准备的歌词。封面、标签和歌词输出仍遵循本次匹配的字段策略；开启多来源组合时，复核预览沿用同一选择。
2. 播放器只读取这首**本地音频**，不会自动播放或下载试听音频。底部提供播放／暂停、进度拖动、时长和音量；双击带时间的歌词可定位播放。播放时高亮当前歌词，勾选“跟随播放”可自动滚动；高亮不会改变手动选中的行。窗口缩小时会重新排列内容，矮窗口可滚动正文，播放控制保留在底部。
3. 在“歌词对照来源（按需读取）”中选择本地原歌词，或当前及其它在线候选。在线歌词按需加载，右侧显示所选来源的完整歌词供核对；仅切换来源不会修改当前歌词。在当前歌词列表中选中一个或多个**带有效时间的段落**，可以选择非连续段落，再点击“用此来源替换选中时间段”。替换按各选中时间段分别匹配来源歌词，不会把首尾之间未选中的段落一并覆盖；没有可用时间信息或对应来源内容时会报告原因。
4. 可用“撤销歌词修改”回退，或展开“编辑完整歌词”直接修改。歌词变化后会清除旧行选择，继续替换前需重新选择目标段落。点击“确认并暂存”只将人工修改暂存到当前匹配项，**不会保存音频或旁挂文件**；返回批量窗口点击“保存选中匹配”才实际写入。关闭尚未暂存的修改时，可选择暂存、放弃或继续复核；清空歌词需再次确认。
5. 人工修改并确认的歌词仅对此曲解除“不覆盖／只补空值”限制，按该曲歌词的标签、文件或两者配置写入，其它字段继续遵循原策略。只是查看后确认不会生成歌词覆盖。歌词字段未启用时仍可播放、查看并关闭，但不能暂存修改；需先启用歌词，再重新打开复核。确认会释放播放器占用，以便之后保存本地文件。

复核播放使用 Windows 自带的 `Windows.Media.Playback.MediaPlayer`，没有引入新的媒体库。能否播放取决于当前 Windows 安装的媒体组件和解码器；标签支持某种格式不代表系统播放器一定能解码。播放失败仍可查看、编辑和复核标签及歌词。

## 列表与文件操作

音乐列表只保留在**当前会话**。拖放、添加文件和添加文件夹仅扫描本次选中的路径，合并到已有列表并保留未保存编辑；“重新读取”只读当前列表中的文件，不发现同目录新文件。音乐来源与目录管理、来源启用/禁用、目录列表持久化、启动恢复和旧 `.dat` 目录导入已移除。旧来源设置会被忽略；音乐文件、其它设置、备份、历史及在线标签来源功能保留。

旧版常用批量功能、来源与具体迁移状态见 [界面迁移清单](apps/MusicTag.WinUI/MIGRATION_STATUS.md)。在线平台返回错误时单独报告，不能将“适配代码已迁移”理解为第三方服务可用性保证。Last.fm 需要用户自己的 API key；VGMdb 沿用旧版第三方解析服务。尚未支持的音频格式会明确拒绝。

来源组合可分别设置标题、艺术家、专辑、日期、音轨、碟号、流派、备注、歌词和封面的来源优先级，按“补空”或“覆盖”生成预览并显示每个字段的来源。手动选定候选可作为歌曲身份锚点；不同曲名、艺术家或无法确认的发行版本会隔离。批量匹配默认沿用已选资料，仅明确勾选多来源组合时扩展其它来源查询。MP4 / M4A 可按真实视频轨过滤，无法确定时保留文件。

目录整理支持跨卷复制校验及同名歌词、图片同步，包含 JPG、PNG、GIF、WebP、BMP 封面旁挂。同卷重命名和目录整理也会在移动前写入 `move-recovery/` 恢复记录；预提交失败会尝试回退，需要人工核对时保留文件和记录，并在界面显示相关路径。恢复记录没有确认前，不应删除源恢复副本。任务进度按实际处理项目报告，未知总量保持忙碌指示；任务栏使用系统的 [ITaskbarList3](https://learn.microsoft.com/windows/win32/api/shobjidl_core/nf-shobjidl_core-itaskbarlist3-setprogressvalue) 同步进度。

重命名、标签处理和归档预览绑定生成时的选区与参数。重新生成失败、修改参数或切换选区后，需要重新生成并核对，才可应用。多来源组合的“只补齐空字段”会一直保留到最终保存，并在写入时检查文件的最新内容；之后明确手工编辑的字段按手工修改保存。

MP4 / M4A 封面只能保存图片内容，不能保存封面类型和描述；提交这两项信息时会在保存结果中明确提示。其它支持这些信息的格式会在替换原件前一并校验。

Windows x64 构建需要 .NET 10 SDK、Rust MSVC 工具链、Visual Studio C++ Build Tools、Windows SDK 和 CMake。首次构建会下载并校验 TagLib 和 zlib 源码。

```powershell
powershell -ExecutionPolicy Bypass -File scripts/build.ps1 -Configuration Debug
```

构建与验收分开运行。Windows 每次使用 `dist/releases/Riffden-版本-win-x64-配置-时间/` 独立目录，可用 `-PackageDirectory` 指定新的或空的输出目录。正式分发请使用 `Release` 配置生成的同名 `.zip` 和 `.zip.sha256`。该配置在编译时替换本机路径，打包前会核对程序中是否仍有本机目录。解压后运行 `MusicTag.WinUI.exe`。不要重新压缩运行过的便携目录，其中可能含设置、密钥、数据库和音频备份。升级时关闭旧版，完整备份原目录，在单独目录解压新版，再将旧版设置、数据库、备份和待恢复记录一起迁入，保留原目录直到确认恢复功能正常。

发布目录必须包含 `App.xbf`、`MainWindow.xbf`、`MatchReviewWindow.xbf` 和 `MusicTag.WinUI.pri`，它们是主界面和播放器所需的编译资源。项目已显式将 WinUI 生成资源纳入 `dotnet publish`，构建脚本会检查四个文件非空，避免出现编译成功但发布程序启动即退出的情况。

开发预览：

```powershell
powershell -ExecutionPolicy Bypass -File scripts/dev.ps1 -NoInitialBuild
```

此脚本监听 C# / XAML，保存后编译并重开窗口。遇到未保存编辑时等待窗口内的处理，不强制结束程序。它是自动重启预览；保留窗口状态的 XAML Hot Reload 需要完整 Visual Studio 的调试器。可用 `-PreviewDirectory apps/MusicTag.WinUI/.build/preview` 指定独立预览输出，详见 [界面开发说明](apps/MusicTag.WinUI/README.md)。

回归测试与本次验证范围见 [TESTING.md](TESTING.md)。显式使用提供的四首 FLAC 时，测试只写 `.build` 下的副本，并校验原文件 SHA-256：

```powershell
./scripts/test.ps1 -SkipUI -Offline -TestFilesDirectory ./testfile
./scripts/test-import-regression.ps1
```
