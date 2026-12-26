# Riffden 五阶段统一验收记录

> 这是 2026-12-19 的历史记录。后续排查发现新的边界问题。请先查看[本轮验收](riffden-fixes-2026-12-27.md)和[当前命令及格式](capabilities.md)。以下测试数字及分发目录仅适用于当时的构建。

本次按[旧版差异清单](music-tag-v1-gap-audit.md)中的 31 个编号核对实现和证据。五个阶段合并验收。桌面专用操作在 Windows 检查，独立业务用 Windows 和 Linux x64 两份实际发行包跑同一套脚本。原差异清单保留为改动前的基线。

## 交付和测试结果

| 项目 | 结果 |
| --- | --- |
| Windows x64 | `dist/MusicTag/MusicTag.WinUI.exe` 和同目录 `music-tag-cli.exe`。Rust 及原生测试 112 项通过，C# 调用层 57/57 通过。另通过真实窗口联动和跨平台脚本。 |
| Linux x64 | `dist/MusicTag-Linux-x64.tar.gz`。Docker 中重新执行 Rust 及原生测试 117 项通过，普通用户断网解压执行两套发行包测试通过。共同目录列出 100 项命令，其中 52 项在 Linux 可用。 |
| AI 和当前桌面 | 真实会话中核对 AI 活动提示，调用可见的「取消任务」按钮。旧任务状态为 stopped，迟到的写入以 130 退出且音频哈希未变。新任务可接管，原草稿可恢复。 |
| 交付文件 | 逐一比对暂存与发布目录的 563 份文件，更新 33 份。核对原有设置及数据库内容哈希、备份等数据目录的文件路径、大小和修改时间。两份 Skill 和使用说明与源码一致。 |

Linux 归档 SHA-256 为 `dc2393bd66c53351282b3c7fd8c1fb87529719e5476a3dea0f9ab18408f9a4dd`。Windows CLI 的 SHA-256 为 `5cda6bfc107515c32b70e64c5fc0a7df968cca63d12c797b48db55e458cd51d2`。

### 证据与复跑

- [共同用例](../scripts/test-portable.py)使用 Python 标准库，在临时目录创建三首 WAV、独立的图片和 LRC，逐命令启动新进程。覆盖保存、撤销、模板、改名、编码、关联、TAK 和 MP3。运行结束清理临时目录。
- [真实桌面](../scripts/test-cli-desktop.ps1)使用隔离的便携程序副本、命名管道、Windows UI Automation 和资源管理器实际选中项。[调用层](../tests/MusicTag.ImportRegression/Program.cs)包含固定屏幕范围和更新响应。调用层测试不会代替人工界面观感检查。
- [Rust 及原生测试](../scripts/test.ps1)使用生成音频、[TAK 夹具](../crates/music-tag-taglib/tests/fixtures/README.md)与上游 TagLib 样本。[Linux 构建](../scripts/linux.Dockerfile)执行 Rust 工作区、[归档检查](../scripts/test-linux.py)及共同用例。未使用个人曲库的四首 FLAC 可选测试。外部在线检查独立记录。
- 本机运行日志保存在 `.build/riffden-unified-release/` 下的 `windows-acceptance.log`、`linux-rust.log`、`linux-release.log` 和 `delivery.json`。日志为本机构建产物。

在 Windows 项目根目录执行以下命令。复跑前需具备项目构建工具链、已下载的原生依赖和 Python 3。第一次构建依赖的步骤见[项目说明](../README.md)。

```powershell
./scripts/test.ps1 -Offline
./scripts/test-cli-desktop.ps1 -PackageDirectory ./dist/MusicTag -Explorer
python -X utf8 scripts/test-portable.py ./dist/MusicTag/music-tag-cli.exe ./crates/music-tag-taglib/tests/fixtures/synthetic.tak ./.build/deps/taglib-2.3.2/tests/data/lame_cbr.mp3
./scripts/build-linux.ps1 -OutputDirectory ./.build/linux-acceptance
```

## 31 项操作核对

下表中「两端」指 Windows 和 Linux x64 的独立 CLI。标为「界面未逐项操作」的部分已有入口，只记录对应的实际测试范围。

| 编号 | 桌面与 CLI 入口 | 结果和边界 |
| --- | --- | --- |
| A01 | 批量操作历史，两端 `rename apply`、`batch undo` | 跨进程恢复音频及随行歌词和图片。原路径占用时先恢复另一首，解除占用再重试。桌面列表实测随改名和撤销更新。 |
| A02 | 乱码修复，两端 `tags redecode --original-bytes` | MP3 中错误声明为 UTF-8 的 GB18030 标题恢复成「启航」，保留艺术家。原始读取支持 ID3v1、v2.3、v2.4 的常见单字节及 UTF-8 字段。完整发行包写回实测为 v2.4 的 TIT2 和 TPE1。未把 UTF-16、复杂重复帧或其他容器列为可恢复。 |
| A03 | 导入及标签编辑，两端 `tags read/set/clear` | 真实编码的双声道 TAK 无标签、写入 APEv2、读回、删单字段、保留其他字段及封面、清空后逐字节恢复均通过。拒绝截断样本和 WAV 改后缀。 |
| A04 | 在线设置，两端 `settings set`、`online search` | 校验上限、按源继承、缓存分隔和设置持久化。联网实测全局 3 条、iTunes 2 条均受限。 |
| A05 | 曲目关联，两端 `online reference-set/reference/reference-resolve` | 保存、重读、清除、保留备注以及 iTunes 在线回查均已验证。使用公开来源 ID 和独立的 RIFFDEN_TRACK_REFERENCE 字段。没有识别或生成旧版网易云专用备注。 |
| A06 | 多人艺术家连接符，两端设置和改名模板 | 旧配置导入空格与 & 组合，ARTIST 仍为两个值，文件名按偏好拼接。 |
| A07 | Windows 窗口位置 | 调用层验证普通和最大化状态持久化、负坐标和越界回收。未实际拔插显示器。 |
| A08 | Windows 启动更新设置，两端 `update check` | 用固定响应验证关闭时无请求、跳过指定版本、后续新版本与离线启动。手动检查保留，未安装任何更新。 |
| B01 | 批量操作历史，两端 `batch history/undo` | 三首中一首被外部改写，其余两首恢复原始字节。重复撤销标记 skipped。另有交叉历史、部分保存失败及锁冲突回归。 |
| B02 | 批量歌词和封面，两端 `lyrics_transform` | 不同歌词分别清除时间戳、头标签和空行，核对导出内容未串曲。 |
| B03 | 同上，`lyrics_import` | UTF-8 BOM 和无 BOM UTF-16LE 同名 LRC 正确配对。缺失和显式解码失败逐项报告。Linux 另测 .lrc 与 .LRC 并存时歧义。 |
| B04 | 同上，`lyrics_export` | 逐首核对输出路径、UTF-8 内容和已有目标保护。 |
| B05 | 同上，`cover_export` | 逐字节核对两张不同 PNG，缺图和目标已存在各自报告。 |
| B06 | 同上，`cover_resize` | 逐首缩放转 JPEG，验证结果各异并可撤销。共同用例另按图片索引只处理正面，核对背面封面完整保留。 |
| B07 | Windows 文件参数和实例转发 | 未启动时以相对路径打开 WAV，再从另一工作目录向原窗口传入重复 TAK 路径。单一窗口只保留各一首。 |
| C01 | 桌面列表列选择和 `list columns`，两端 `scan` | 实测九列可配置、宽度回读和对应行数据，覆盖标签类型、作曲、作词、备注、封面、歌词、位深、声道和修改时间。 |
| C02 | 桌面筛选和 `list filter`，两端 `scan --file-field` | 艺术家与标题分别命中不同歌曲，任意字段命中两首。筛选偏好经调用层重新载入。 |
| C03 | 桌面列表与选区摘要，两端 `scan` 的 totals | 实测全表及选区的数量、时长和体积。跨平台用例按磁盘实际大小校验字节数。 |
| C04 | 桌面重读所选和 `list refresh --selected-only`，两端显式读取 | 从外部改两首，选区重读仅更新第一首，整表刷新再更新第二首。 |
| C05 | 多选字段已有值菜单，桌面 `editor set`，两端 `tags set` | 实测异值默认保留、单字段暂存及文件不变。已有值菜单的点选未自动操作。 |
| C06 | 标签历史，桌面暂存和两端 `tags history` | 实测历史时间、标题、艺术家、专辑、年份、音轨、碟号和仅暂存。界面按所选历史与当前文件对比。 |
| C07 | 歌词查找与替换，两端 `lyrics find/transform` | 核对含表情字符的 UTF-16 位置、忽略大小写与只替换第二处。未逐次点击上一处和下一处。 |
| C08 | 导入歌词编码，两端 `lyrics import` | 覆盖有无 BOM、显式 GB18030 和非法 UTF-8。无法确定时可指定编码。 |
| C09 | 在线及匹配选项，两端 `online preview` | 固定候选含原译文，时间轴对齐后清理，原文「后台」保留，译文转为「漢字」。 |
| C10 | 封面设置，两端 `cover resize` | PNG 自动格式、64×48 缩至 32×24、JPEG 质量和大小限制均有验证。1 字节上限下失败且原图不变。 |
| C11 | 在线查找封面，两端 `cover search/download` | 固定候选验证按字段筛选、去重。联网实测歌曲、专辑、艺术家查图和下载。未逐项点击缩略图。 |
| C12 | 打开原始封面，两端 `cover export` | 两端核对完整原图与源数据字节一致。Windows 外部图片查看器的最终显示未目测。 |
| C13 | 批量命名，两端 `rename preview/apply` | 核对音轨补零、专辑艺术家、备注、多艺术家拼接及提交目标。 |
| C14 | 模板与正则偏好，桌面设置与两端显式参数 | 调用层复建模型后检查模板、正则与筛选偏好。两端均可复用模板。 |
| C15 | 重名编号与旁挂同步，两端 `--number-conflicts`、`--sidecars`、`--no-sidecars` | 同名输入和已占用目标均不覆盖。开关分别核对歌词和图片位置，撤销及重试通过。 |
| C16 | 列表 F2 和资源管理器定位，桌面 `window locate`，两端单曲改名 | 实测改名、Shell 选中的精确文件路径、撤销及列表同步。F2 行内键盘操作未单独自动化。 |

## 独立校验和在线限制

TAK 夹具由原始 PCM 经参考编码器生成。用参考工具分别解码无标签和已写标签的样本，均得到与生成公式一致的 17,640 字节 PCM，SHA-256 为 `b221002d27e73b862679d7ecaee655bcd9352aaac4fc0f4a7d10328301e1468f`。两端另核对写入后的编码流前缀、图片载荷和清空后的整文件。参考工具不随包发布。标签能力不保证 Windows 播放器具备 TAK 解码器。

公开曲名查询中，Windows 的 iTunes、MusicBrainz、网易云、酷我返回结果，QQ 音乐返回 2001，酷狗解析失败，VGMdb 超时。Linux 的 iTunes、MusicBrainz、酷我返回结果，网易云响应缺歌曲列表，QQ 音乐返回 2001，酷狗和 VGMdb 连接失败。两端均成功用公开 iTunes ID 回查并下载封面，Linux 有间歇性连接失败，重试后成功。Last.fm 未提供 API Key，未做在线实测。以上结果只反映该次请求。

设置迁移覆盖首次导入、已导入旧记录的补迁和幂等重试。主动保存过的值及显式默认值仍优先。配套 [Skill](../skills/riffden/SKILL.md) 与[使用说明](../skills/riffden/references/usage.md)包含 AI 接管、整任务取消、逐项结果、撤销，以及按曲谱和伴奏制作时间轴歌词时使用临时虚拟环境并清理的流程。
