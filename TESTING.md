# 回归验证

## 2026-12-27 当前验收入口

当前版本为 [v2.0.1](https://github.com/SnowBall-Bqiu/riffden/releases/tag/v2.0.1)。仓库更名后，程序、桌面发布页入口和打包脚本统一使用 [SnowBall-Bqiu/riffden](https://github.com/SnowBall-Bqiu/riffden)。[上版 v2.0.0](https://github.com/SnowBall-Bqiu/riffden/releases/tag/v2.0.0) 的构建和验收记录仅对应上版附件。[逐项修复表](docs/riffden-fixes-2026-12-27.md)覆盖 95 条问题和 31 项原计划。[能力表](docs/capabilities.md)来自 CLI 命令目录。[初版验收记录](docs/riffden-release-recheck-2026-12-27.md)保留了旧构建 `d78dfb6` 的结果和校验值。

### 线上验收流程

常规推送和拉取请求会执行文档、构建与离线回归。推送到 `main` 时，两个平台各自保留程序包和校验文件 1 天。完整验收保留 14 天，无需保留临时分支。在 GitHub 的 [Riffden release verification](https://github.com/SnowBall-Bqiu/riffden/actions/workflows/verification.yml) 页面选择 **Run workflow**，选中 `main` 后启动。此模式也会执行桌面、实网及双平台交付检查，不会自动发布。独立验收分支 `riffden-acceptance-*` 的推送使用相同的完整流程。

- `documents` 核对问题编号、计划条目、发布附件链接、两份 README 的文件索引、图片及章节锚点。编号对照仅验证覆盖范围，不能代替行为测试。
- `windows` 和 `linux` 使用锁定依赖构建发行包，在解包后验证命令、设置迁移、终端声明、文件保护、19 种格式、独立读取和原始复现用例。四份 FLAC 副本由 TagLib 测试样本与合成数据构成。Linux 另在无网络的 Debian 12、13 精简容器内使用普通用户执行写入、读回和撤销。
- `desktop` 从 Windows 构建产物启动四个隔离测试组，覆盖声明、批量、键盘和布局。声明测试核对滚到末尾直接关闭后仍需再确认，以及保存选择后重启免提示。中英文首屏与末尾的预览只截取托管机上隔离的声明窗口，单独保留 14 天，不进入发行包。实际双显示器、混合物理 DPI、系统托盘、资源管理器、回收站、默认看图程序、音频输出和听感不计为托管通过项。
- `sources` 在两个平台用同一次构建的 CLI 核实 GitHub 版本和真实专辑图片回读。`scripts/test-release-sources.py` 用公开关键词逐源记录元数据、详情、歌曲图、专辑图和艺人图。来源限制、缺少密钥、歌曲筛选回退和固定档案图的可达性单列。实网步骤不请求歌曲音频、歌词或译文，不使用个人曲库、密钥和本机代理。
- `delivery` 在前面各组通过后重新下载两份 CI 产物，按校验文件和源码复核全部随包声明，生成 `verified-downloads`。工作流对仓库仅有读取权限，发布动作另行执行。更新正式标签后，`published` 核对当前发行版、对应提交、公开下载、校验值和声明，并在隔离容器内再次启动公开的 Linux 包。

### 开发者复现说明

以下命令供开发者了解各流程和复现特定历史环境。发布使用线上构建产物。Windows x64 需要项目所用的 Rust、.NET 10、VS C++ 工具链及 Python 3.11 以上版本。TagLib 测试素材解压到 `.build/deps`，所有写入都使用临时副本。

```powershell
cargo fetch --locked
dotnet restore apps/MusicTag.WinUI/MusicTag.WinUI.csproj -r win-x64 -p:Platform=x64 --locked-mode
dotnet restore tests/MusicTag.ImportRegression/MusicTag.ImportRegression.csproj --locked-mode
dotnet restore tests/MusicTag.InteropRegression/MusicTag.InteropRegression.csproj --locked-mode
dotnet restore tests/MusicTag.PlaybackFixtures/MusicTag.PlaybackFixtures.csproj --locked-mode
./scripts/build-native.ps1
python scripts/check-localization.py
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked --offline -- -D warnings
./scripts/test.ps1 -Offline
./scripts/test-package-guards.ps1
./scripts/build.ps1 -SkipNative -Offline -PackageDirectory .build/package-win
$package = '.build/解压 测试'
Expand-Archive .build/package-win.zip -DestinationPath $package
$cli = Join-Path $package 'music-tag-cli.exe'
$native = '.build/deps/taglib-2.3.2/tests/data'
$mp3 = Join-Path $native 'lame_cbr.mp3'
$tak = 'crates/music-tag-taglib/tests/fixtures/synthetic.tak'
python scripts/update-capabilities.py $cli --check
python scripts/test-portable.py $cli $tak $mp3
python scripts/test-protection.py $cli $tak $mp3
python scripts/test-formats.py $cli $native $tak
# 在独立 Python 环境中安装 mutagen==1.47.0 后执行
python scripts/test-formats.py $cli $native $tak --independent
python docs/riffden-audit-repro.py $cli --strict --during-write --fixtures $tak $mp3
./scripts/test-interop.ps1 -PackageDirectory $package
./scripts/test-desktop-timeout.ps1 -Cli $cli
./scripts/test-cli-desktop.ps1 -PackageDirectory $package -Extended
./scripts/build-linux.ps1
```

- 每次发布使用新的空目录。`-Offline` 的原生依赖需要已校验的源码归档，Rust 单元测试会使用本机回环 HTTP 服务器。真实本地四首 FLAC 的回归可加 `-TestFilesDirectory`，只对测试副本写入。仓库、容器及压缩包不含私人素材。
- Windows Release 构建会对 Rust 依赖路径、账户目录和项目目录做路径重映射。打包阶段对应用自身的可执行文件和动态库检查 UTF-8、UTF-16 两种编码的本机目录。`test-package-guards.ps1` 覆盖 11 类个人文件、6 例二进制路径、许可证及第三方内容声明缺失或被改动，以及已有目录或归档保护。调试配置保留源码定位信息，仅供开发使用。
- `./scripts/test-cli-desktop.ps1 -PackageDirectory $package -NoticeOnly` 用临时副本检查版权声明直接展示、开头与中途禁用两个选项、滚到底才解锁、滚动不写入选择、退出与关闭不建立数据、仅本地模式拦截更新，以及两种选择保存后重启不再提示。Linux 可执行 `python3 scripts/test-terminal-notice.py <cli>`，用伪终端逐行核对中英文声明、提前输入无效、末页选择、取消、重启、切换、本地限制和管道输入。
- `test-protection.py` 需要允许在临时目录创建硬链接和本机互斥锁。在 Windows 上，若临时目录和工作目录位于不同 NTFS 卷，会额外核对真实跨卷移动及两份文件的备用数据流。Linux 在 `/dev/shm` 可用时验证跨文件系统的用户扩展属性。
- 桌面脚本只操作自己创建的副本，需要交互式 Windows 会话。`-Extended` 会启动并重开测试软件，在测试窗口执行键盘与控件操作，导入一万首临时静音文件。`-Explorer` 会在资源管理器打开临时目录并选中测试文件。另加 `-Recycle` 会将一个本次新建的 WAV 移入系统回收站，按随机文件名、原始目录和大小确认后还原，要求回收站可用。它不会清空回收站。
- 完整桌面验收运行 `./scripts/test-cli-desktop.ps1 -PackageDirectory $package -Extended -Explorer -Recycle -Platform`。其中 `-Platform` 检查托盘退出与草稿保护、设置落盘、全选与半选、三种窗口尺寸、实际显示器切换、默认图片查看器的四色图和五种格式的静音定位。它使用 Windows 系统媒体组件、桌面自动化和已配置的本地 PNG 查看器。视当前设备和解码器而定，运行前请完成系统应用的首次使用设置。测试不会修改系统音量、分辨率或缩放设置。
- 实网单独执行 `python scripts/test-live-metadata.py $cli`。它使用内置测试关键词、空的凭据目录、公开元数据和封面，不请求音频或歌词，不上传用户文件。请按返回的每个来源状态判读结果，脚本正常退出不代表所有服务均可达。
- 用 `python scripts/test-live-metadata.py $cli --release-check` 单独验证稳定版查询与专辑图片。要求 GitHub 返回与当前版本可比较的三段正式版标签、匹配的发行页地址与正确的版本比较结果，并从直接专辑候选下载图片，导出再导入后字节必须相同。只有歌曲回退候选、空响应或连接错误都会让这一步失败。独立验收分支的推送会在 GitHub 托管 Windows、Linux 环境自动执行此项。
- 使用 `python scripts/test-live-metadata.py $cli --matrix --archive-sample` 逐源检查元数据、可独立获取的详情及三种封面搜索。`--archive-sample` 单独记录固定 MusicBrainz 封面的耗时、结果和校验值，不纳入任一来源可通过的专辑门槛。酷狗旧详情接口混合了播放和歌词信息，不在本测试调用范围内。
- Windows 与 Linux 都要从解压后的程序目录检查 `LICENSE` 和随包声明。`test-portable.py` 核对 GNU AGPL 第 3 版全文，打包脚本另行核对项目中的原始文件。
- Windows 与 Linux 共同的离线验证还包括原始复现器、设置迁移、故障恢复和命令回执。Linux 容器内以普通用户运行解包后的 CLI。详见 [.github/workflows/verification.yml](.github/workflows/verification.yml) 及[本轮记录](docs/riffden-fixes-2026-12-27.md)。

## 2026-11-08 品牌更新

项目展示名称更新为 **Riffden**，使用新生成的 R 字母／标签图形。主界面、标题栏、复核窗口、托盘及 EXE 产品元数据已接入，原有内部程序集、数据文件和旧版导入来源名称继续兼容。

- PNG 为 512 × 512，边角 alpha 为 0；ICO 的 16/20/24/32/40/48/64/128/256 九档 PNG 帧已检查尺寸、签名及偏移范围。
- 从发布 EXE 提取的图标已人工查看，确认为 Riffden 图形；产品名称和文件描述均为 Riffden。
- WinUI 自包含 Release 发布通过；PNG/ICO 在生成的内容清单各出现一次，发布文件 SHA-256 与源资产一致。日志：`.build/regression/riffden-brand-publish.log`。
- 441 个顶层发布项目已同步到 `dist/MusicTag`，11 个必需程序／资源文件通过 SHA-256 核对；设置、数据库及保护目录校验不变。报告：`.build/regression/riffden-brand-deploy.json`。

本轮为品牌及图标接入，未重复执行下述业务回归，也没有启动或自动操作 UI。品牌源图、字标和最终生成提示词保存在 `branding/Riffden/`。

## 2026-11-01 功能回归

2026-11-01，按用户授权使用 `testfile` 中的四首 FLAC。自动回归的所有音频写入在 `.build` 内的独立副本完成，原件只读。没有执行回收站删除、真实跨卷移动或第三方线上服务自动测试。用户随后决定自行人工测试 UI 实际交互；自动界面操作已停止。

## 本次修复

- 已确认问题修复：重命名、文件名转换、标签处理和归档预览绑定选区与代次，参数变化或预览失败即失效；迟到响应不能恢复旧批次。多来源组合保留字段及封面补空保护到最终保存，明确手工编辑仅解除对应保护。
- 自动匹配重开时恢复保存按钮状态；对话框条目事件订阅在关闭时释放；全选和全部覆盖显示三态。重命名、标签工具、归档及来源组合统一采用可缩放的滚动正文。
- 网络限速在真实发送边界统一执行，平台冷却不占全局网络容量；详情降级采用明确的完整性状态，临时失败结果不进入成功缓存；酷狗已有原文时仍可补译文，并核对译文对齐。
- 同卷移动在首次改名前持久化完整恢复计划，回滚校验文件身份并避免覆盖外部文件；直接导出及保存中的旁挂输出均检查最终目标，保护待恢复的歌词和图片。JPG、PNG、GIF、WebP、BMP 使用同一旁挂扩展名定义。
- 封面保存校验图片内容、MIME、类型及描述；MP4/M4A 不支持的类型、描述在保存结果明确提示，并验证图片内容回读。Unicode 数字 LRC 时间戳不再触发解析 panic。
- 在线资料与自动匹配弹窗显式设置可用宽高，采用有限高度滚动正文和固定底部按钮；来源选项、字段写入方式及覆盖列随宽度重排，空结果不占据大块列表高度。
- 批量匹配每曲增加“复核”按钮及右键播放器入口，使用系统 MediaPlayer 播放本地音频，显示封面、全部标签对照和跟随播放的歌词；确认仅暂存当前歌曲，批量保存才写入。
- 复核可从本地原歌词或其它在线候选选择来源，Rust 按选中有效时间段替换，支持多时间戳、双语同刻、非连续选择、offset 与换行保留；无对应来源保留并提示。提供撤销及全文编辑；人工确认的歌词仅对本曲解除补空限制。
- 复核绑定实际配置快照及组合来源开关，切换候选、修改配置或关闭会话后阻止陈旧提交；失败或取消重新匹配保留旧人工歌词。复核存在时冻结父弹窗并阻止其关闭；确认前释放播放资源。
- 自动匹配与在线资料复用十项字段策略：启用、标签/文件/两者及逐字段覆盖；两处配置独立记忆。网络并发数仅显示在自动匹配，范围 1–12、默认 4，整批 HTTP 请求共用限额。
- 在线资料的旁挂导出暂存到保存时提交；仅导出不修改音频，同时写入标签与文件时跟随后续编辑。填空在锁内读取最新标签，各文件独立判定；部分导出失败保留编辑并报告音频是否已经保存。
- 两处复用六种歌词形式；需要译文却未返回译文时保留旧歌词并提示。本地标题或文件名的伴奏标记只跳过歌词，不阻止其他字段。
- 按用户最新要求移除“音乐来源与目录”窗口、菜单、模型、启用/禁用、排除项恢复及目录列表持久化；删除旧 `.dat` 来源导入和专用 NRBF 解析模块。
- 音乐列表只保留在当前会话，启动不扫描旧来源。`ImportAsync` 仅展开本次明确传入的路径，合并原列表并保留选择及未保存编辑。
- “重新读取”只读当前列表的精确文件，不扫描父目录、不发现新歌；从列表移除不删除文件，也不留下永久排除记录。明确再次导入才能加回。
- 旧 `workspaces` / `excluded_paths` 键在读取和保存规则中过滤，不为删除功能直接修改用户原配置。其它设置、历史、备份、手动添加与在线资料来源保留。

## 已通过

| 范围 | 通过数 | 验证内容 |
|---|---:|---|
| Rust 工作区 | 65 | 歌词时间轴与替换、同卷移动日志/回滚/历史一致性、导出保护、平台发送间隔/共享容量/取消、降级缓存、酷狗译文等 |
| 原生 TagLib 桥 | 4 | 多格式标签往返、多封面、未知帧保留等 |
| 核心原生工作流 | 4 | 保存、备份、撤销、重命名、来源不持久化，以及 M4A 封面元数据限制警告和图片回读 |
| 补空及导出保护 | 2 | 以最新文件内容判断填空；仅旁挂、音频提交后旁挂及自定义歌词输出保护待恢复文件 |
| 在线策略原生保存 | 2 | 逐字段补空、旁挂不覆盖、仅文件模式、批量与手动策略一致、部分提交及 UTF-16 BOM |
| 人工歌词原生保存 | 1 | 逐曲歌词覆盖、空串删除、标签/文件/两者、其它字段补空不变、不重复合并或联网 |
| MP4 视频过滤 | 1 | 根据真实视频 handler 过滤，保留纯音频 |
| 四首 FLAC 副本 | 1 | 每首独立扫描为 1；目录扫描及重复路径去重为 4；保存标题、撤销及完整性 |
| C# 真实调用层 | 50 | 原 40 项，加失效/失败/迟到预览、合法应用、归档目标及旁挂策略、来源组合补空/手工覆盖/两者导出跟随 10 项 |
| **合计** | **130** | **0 项失败，重复执行同一测试不重复计数** |

四首副本保存后，未编辑标签、全部封面、音频帧 SHA-256、时长、码率、采样率、通道数及位深保持一致。撤销后整个副本 SHA-256 恢复为原始值；四首原件在本轮自动回归前后 SHA-256 全部一致。最新报告在 `.build/fixture-regressions/1793495335745-27284-1/report.json`。整轮 78 项 Rust / 原生测试日志在 `.build/regression/confirmed-fixes-rust-tests.log`；导出保护补齐后重跑核心 lib、workflows、online_application，共 37 项通过，日志在 `confirmed-fixes-core-final.log`，合并去重后为 80 项。C# 调用层 50 项全部通过。回归不依赖外部在线服务。

导入调用层链接生产 ViewModel 源码，仅将原生传输、图像渲染及本地化等外围替换为测试替身，不创建 WinUI 窗口。验证启动忽略旧目录、刷新不会加入后来新增的同目录文件、移除不复活歌曲和设置不保留来源。旧 `-VerifyLegacyFailure` 变异点随目录管理删除，已移除该选项。

WinUI 自包含 Release 发布成功，输出在 `.build/publish-confirmed-fixes`，日志在 `.build/regression/confirmed-fixes-ui-publish.log`；`cargo fmt --all -- --check` 通过。构建成功不计作界面交互测试。

本轮已重新构建 Rust Release 核心并同步 440 个顶层发布项目到 `dist/MusicTag`。9 个必需程序/资源文件的 SHA-256 与隔离发布目录一致，原有设置、数据库哈希及备份、缓存、日志、恢复记录目录清单保持不变。记录在 `.build/regression/confirmed-fixes-deploy.json`，核心构建日志在 `confirmed-fixes-rust-release.log`。本轮没有启动或自动操作 UI，界面实际交互由用户人工测试。

2026-11-01 播放器与弹窗更新完成 Rust Release 构建及 WinUI 自包含 Release 发布，包含 `MatchReviewWindow.xbf`；资源检查同时纳入项目发布目标和构建脚本。首次已运行的隔离包占用 DLL，因此最终发布改用全新 `.build/publish-review-player-final`，没有关闭或替换人工测试中的进程。最终日志在 `.build/regression/review-player-release-rust-build.log`、`review-player-release-ui-publish-final.log`，部署校验记录在 `review-player-deploy.json`。440 个顶层发布项目已同步到 `dist/MusicTag`，9 个必需文件的 SHA-256 与隔离包一致；现有设置、数据库及保护目录校验不变。隔离发布目录的原名 `MusicTag.WinUI.exe` 已实际显示空白主窗口。曾尝试给测试 apphost 改名，改名副本未显示窗口，不作为正式文件启动失败的证据，也不纳入交付目录。

## 发布包启动回归

修复发布目录启动即退出的问题：原发布流程漏掉 `App.xbf`、`MainWindow.xbf`、`MusicTag.WinUI.pri`。仅补齐与 Release DLL 配套的这三个文件，同一 `dist/MusicTag/MusicTag.WinUI.exe` 即可显示可响应主窗口；实际退出前的错误码为 `0xC000027B`。核心 DLL、原生桥及 VC CRT 实际加载正常。

项目发布阶段按 WinUI 官方生成清单加入 XBF 和应用 PRI，按发布相对路径去重；构建脚本增加必需资源检查。修复后的普通 Release `dotnet publish` 在全新目录 `.build/publish-startup-final` 生成三个资源，SHA-256 与构建输出一致，构建 0 错误、0 警告。该隔离发布包从不同工作目录启动，5 秒后主窗口有有效句柄且 `Responding=True`；验证窗口正常关闭，退出码 0。启动验证报告在 `.build/release-startup/publish-startup-result.json`。用户数据与音乐未作为此次发布修复的修改目标。

2026-11-01 在线配置更新已重新完成 Release Rust 构建和 WinUI 发布。`.build/publish-match-options` 包含配套 XBF/PRI；更新到 `dist/MusicTag` 后，应用 DLL、核心 DLL、原生桥及资源 SHA-256 与隔离包一致，原有设置与数据库哈希保持一致。该隔离包再次从工程根目录启动，5 秒后 `Responding=True` 且有主窗口句柄，正常关闭后退出码 0；记录在 `.build/regression/online-options-startup.json` 和 `online-options-deploy.json`。这是启动冒烟，不代表自动点击验证了新配置弹窗。

## 复验

先按 README 构建原生桥与依赖，再执行：

```powershell
# 本地 Rust 与原生回归；原始 FLAC 只读，写入全部使用副本。
./scripts/test.ps1 -SkipUI -Offline -TestFilesDirectory ./testfile

# 真实 C# 会话调用层；不需要打开应用。
./scripts/test-import-regression.ps1
```

不传 `-TestFilesDirectory` 时不会自动读取用户的 `testfile`。不传 `-SkipUI` 时统一脚本还运行导入调用层及 Release UI 构建。本地 HTTP mock 仅使用 `127.0.0.1`；若沙箱禁止本机 TCP，需要允许本机回环连接才能完成该项，不能把权限阻止当成服务回归。

## 旧版记录中的未验证范围

- 用户用物理 Esc 停止界面自动操作，并明确选择自行人工测试 UI。已观察到配置弹窗完整宽度和复核播放器封面、标签、歌词及播放状态；尚未完成自动端到端按钮/右键、seek、滚动、替换/撤销及关闭确认交互，不列为自动测试通过。
- `live_search_details_and_artwork` 保持忽略；没有验证 MusicBrainz 等外部服务当前的可用性、503 或网络超时。
- 没有对用户原音乐库写入、真实跨卷移动或执行回收站删除。当时的版本尚未支持 TAK，当前支持情况见[能力表](docs/capabilities.md)。

## 旧版人工界面检查入口

1. 启动 `dist/MusicTag/MusicTag.WinUI.exe`，生成批量匹配预览，分别用每曲“复核”和右键“播放器复核…”打开同一首歌。
2. 检查完整封面、原值/待暂存标签及歌词；播放、暂停、拖动进度、双击歌词定位、音量与跟随滚动；缩窄或缩矮窗口后检查正文滚动与底部按钮。
3. 对照来源分别选“本地原歌词”和其它在线候选，选一行、多行及非连续行替换，再撤销；无对应时间段应保留并提示，不能替换中间未选中的段落。
4. 确认仅暂存此曲，返回列表显示人工歌词已暂存；重新打开应保留结果。批量保存后检查字段写入位置；只是查看后确认不应生成手工覆盖。
5. 全文修改、清空确认、未暂存关闭的三种选择；歌词禁用时只能查看而不能暂存修改。复核打开时父弹窗不能继续更改配置或关闭。
6. 在在线资料和自动匹配弹窗分别检查所有来源、十项配置、图词写入下拉项、覆盖列和底部按钮，以及窄屏/矮屏滚动。
7. 自动匹配已有候选时关闭并重开弹窗，检查选中项仍可保存；逐项切换字段和覆盖，检查“全选字段”“全部覆盖”的部分选中状态。
8. 重命名、标签处理及归档生成预览后修改参数，检查应用按钮失效；新预览报错后应清除旧预览。来源组合选择“只补齐空字段”后，明确手工编辑某字段应只解除该字段的补空限制。

已按用户要求停止 Computer Use，包括物理 Esc 中断后的进一步操作。开发监视器暂时暂停，避免人工测试时自动重启窗口；需要恢复时按 README 手动运行 `scripts/dev.ps1`。
