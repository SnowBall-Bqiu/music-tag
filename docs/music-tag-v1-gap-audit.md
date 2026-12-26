# Riffden 与 MusicTag v1.0.9.0 功能差异核查

> 本文保留 2026-12-19 的改动前基线。当前状态见[本轮验收](riffden-fixes-2026-12-27.md)和[能力表](capabilities.md)。

**按旧版 Windows 用户的操作习惯，共确认 31 组差异。** 其中 8 组缺少等效能力，7 组可通过现有功能逐项操作或编写 CLI 脚本完成主要步骤，16 组已有相应入口但少了部分选项。最影响大批量整理的是撤销范围、每首歌独立处理歌词和封面，以及文件命名规则。

对照对象为 [MusicTag v1.0.9.0 还原工程](../MusicTag_v1.0.9.0_源码工程/MusicTag_源码工程/README.md) 和本工作区 Riffden 的 Windows 桌面、Rust 核心及 CLI。每行按一个用户目标计数，同一命令在工具栏和右键菜单重复出现只计一次。未把界面布局、纯快捷键调整、新版新增能力或主动移除项算入缺口。这里统计的是差异清单，没有把所有功能按复杂度折算成百分比。

## 覆盖情况

| 核查项 | 核查结果 | 依据 |
|---|---|---|
| 常用标签 | 标题、艺术家、专辑、年份、音轨、碟号、流派、专辑艺术家、作曲、作词、备注、歌词，12 项都有对应字段。 | [主窗 13647](../MusicTag_v1.0.9.0_源码工程/MusicTag_源码工程/src/MusicTagWinApp.Instances.StateFieldInstance.cs#L13647)、[编辑 83](../apps/MusicTag.WinUI/MainViewModel.cs#L83)、[编辑 121](../apps/MusicTag.WinUI/MainViewModel.cs#L121) |
| 音频后缀 | 各列出 18 个，17 个相同。旧版独有 TAK，新版独有 TTA。这里比较声明和扫描逻辑，未对每种编码和容器做双版本往返测试。 | [主窗 12782](../MusicTag_v1.0.9.0_源码工程/MusicTag_源码工程/src/MusicTagWinApp.Instances.StateFieldInstance.cs#L12782)、[文件 16](../crates/music-tag-core/src/files.rs#L16)、[文件 296](../crates/music-tag-core/src/files.rs#L296)、[测试 254](../crates/music-tag-taglib/tests/native_roundtrip.rs#L254) |
| 在线来源 | 旧版实际配置的 8 个来源都能在新版找到适配器。旧版综合资料、歌词、封面分别列出 6、4、6 个来源，去重后为 8 个。 | [设置窗 540](../MusicTag_v1.0.9.0_源码工程/MusicTag_源码工程/src/MusicTag.Importers.WorkerComparatorImporter.cs#L540)、[旧综合源 470](../MusicTag_v1.0.9.0_源码工程/MusicTag_源码工程/src/MusicTagWinApp.Roles.TokenSystemRole.cs#L470)、[旧歌词 210](../MusicTag_v1.0.9.0_源码工程/MusicTag_源码工程/src/MusicTagWinApp.Adapter.GlobalDescriptorAdapter.cs#L210)、[旧封面源 50](../MusicTag_v1.0.9.0_源码工程/MusicTag_源码工程/src/MusicTagWinApp.Listeners.FilterDescriptor.cs#L50)、[来源 101](../crates/music-tag-providers/src/lib.rs#L101)、[其他来源 34](../crates/music-tag-providers/src/legacy_sources.rs#L34) |
| 列表展示 | 旧版 22 列，新版 14 列，13 列对应。一个新增和九个缺项见 C01。 | [列配置 570](../MusicTag_v1.0.9.0_源码工程/MusicTag_源码工程/src/MusicTagWinApp.Common.SetterObject.cs#L570)、[列表 11](../apps/MusicTag.WinUI/FileColumnWindows.cs#L11) |
| 自动匹配 | 10 项字段策略、歌词与封面的输出位置、覆盖开关、跳过伴奏歌词和 1–12 并发均有实现。字段优先级核心支持 10 项，桌面设置开放 7 项。 | [应用选项 15](../apps/MusicTag.WinUI/OnlineApplicationOptions.cs#L15)、[应用选项 33](../apps/MusicTag.WinUI/OnlineApplicationOptions.cs#L33)、[字段 17](../crates/music-tag-core/src/source_composition.rs#L17)、[优先级 91](../apps/MusicTag.WinUI/SourceCompositionWindow.cs#L91) |

在线来源包括网易云、QQ 音乐、酷狗、酷我、iTunes、MusicBrainz、Last.fm 和 VGMdb。旧版的 [旧枚举 7](../MusicTag_v1.0.9.0_源码工程/MusicTag_源码工程/src/MusicTagWinApp.Web.SOURCE.cs#L7) 还含虾米、MiniLyrics，但旧版可选列表没有这两项，不能据枚举直接算作缺失。Last.fm 需要用户配置 API Key。来源代码存在与服务当天可用是两件事，本次没有请求第三方平台。

## A　缺少等效能力的 8 组

| 编号 | 工作流 | 对日常操作的影响 | v1 证据 | 当前实现 |
|---|---|---|---|---|
| A01 | 成功改名后的撤销 | 旧版记录新旧路径，可撤销已完成的改名。现有 `tags undo` 是还原标签备份，改名失败时的自动回滚也不能撤销已成功的批次。 | [主窗 8302](../MusicTag_v1.0.9.0_源码工程/MusicTag_源码工程/src/MusicTagWinApp.Instances.StateFieldInstance.cs#L8302)、[主窗 18525](../MusicTag_v1.0.9.0_源码工程/MusicTag_源码工程/src/MusicTagWinApp.Instances.StateFieldInstance.cs#L18525) | [命令 220](../crates/music-tag-core/src/cli/catalog/commands.rs#L220)、[文件 1106](../crates/music-tag-core/src/files.rs#L1106) |
| A02 | 按原始字节修复乱码 | 旧版可用字段保留的原始字节重新解码。新版按所选编码重新解释当前字符串，首次解码已丢失的信息不能借此找回。 | [主窗 19245](../MusicTag_v1.0.9.0_源码工程/MusicTag_源码工程/src/MusicTagWinApp.Instances.StateFieldInstance.cs#L19245)、[原始标签 809](../MusicTag_v1.0.9.0_源码工程/MusicTag_源码工程/src/MusicTag.States.ConfigDescriptorState.cs#L809)、[乱码 252](../MusicTag_v1.0.9.0_源码工程/MusicTag_源码工程/src/MusicTag.Serialization.ListStubSerializer.cs#L252) | [工具 114](../apps/MusicTag.WinUI/ToolWindows.cs#L114)、[批量 812](../crates/music-tag-core/src/batch_tools.rs#L812)、[编码 73](../crates/music-tag-core/src/text_encoding.rs#L73) |
| A03 | TAK 文件 | 旧版在后缀表和默认筛选中列出 `.tak`。新版明确报不支持。新版新增 `.tta`，两者格式不同。未用真实 TAK 样本验证旧版写入。 | [主窗 12782](../MusicTag_v1.0.9.0_源码工程/MusicTag_源码工程/src/MusicTagWinApp.Instances.StateFieldInstance.cs#L12782)、[旧设置 693](../MusicTag_v1.0.9.0_源码工程/MusicTag_源码工程/src/MusicTagWinApp.Properties.Settings.cs#L693) | [文件 16](../crates/music-tag-core/src/files.rs#L16)、[文件 296](../crates/music-tag-core/src/files.rs#L296) |
| A04 | 搜索条数偏好 | 旧版可设全局与各来源返回条数。新版接口采用固定的查询限制，主要常量为 15，缺少相应设置。 | [设置窗 1384](../MusicTag_v1.0.9.0_源码工程/MusicTag_源码工程/src/MusicTag.Importers.WorkerComparatorImporter.cs#L1384)、[设置窗 1412](../MusicTag_v1.0.9.0_源码工程/MusicTag_源码工程/src/MusicTag.Importers.WorkerComparatorImporter.cs#L1412)、[旧来源 181](../MusicTag_v1.0.9.0_源码工程/MusicTag_源码工程/src/MusicTagWinApp.Web.SourceItem.cs#L181) | [来源 53](../crates/music-tag-providers/src/lib.rs#L53)、[其他来源 19](../crates/music-tag-providers/src/legacy_sources.rs#L19)、[迁移 460](../crates/music-tag-core/src/migration.rs#L460) |
| A05 | 网易云备注标识联动 | 旧版可选择将网易云专用标识写入备注，并尝试从已有标识识别歌曲。新版保留普通备注字段，未发现等效的标识读写与匹配流程。 | [旧网易 616](../MusicTag_v1.0.9.0_源码工程/MusicTag_源码工程/src/MusicTagWinApp.Exporters.DispatcherTokenExporter.cs#L616)、[旧检索 170](../MusicTag_v1.0.9.0_源码工程/MusicTag_源码工程/src/MusicTagWinApp.Containers.ExceptionDescriptor.cs#L170) | [来源 655](../crates/music-tag-providers/src/lib.rs#L655)、[匹配 80](../crates/music-tag-core/src/matching.rs#L80) |
| A06 | 多人艺术家自定义连接符 | 旧版可指定合并多位艺术家的字符。新版保留多值艺术家，界面按分号处理，未见可配置的全局拼接规则。歌词连接符是另一项设置。 | [设置窗 1369](../MusicTag_v1.0.9.0_源码工程/MusicTag_源码工程/src/MusicTag.Importers.WorkerComparatorImporter.cs#L1369)、[旧艺人 128](../MusicTag_v1.0.9.0_源码工程/MusicTag_源码工程/src/MusicTag.Attributes.ComposerDescriptor.cs#L128) | [字段 912](../crates/music-tag-core/src/source_composition.rs#L912)、[编辑 346](../apps/MusicTag.WinUI/MainViewModel.cs#L346) |
| A07 | 主窗口位置记忆 | 旧版恢复窗口大小、位置和最大化状态。新版启动时指定初始尺寸，未见该组状态的保存与还原。 | [主窗 11556](../MusicTag_v1.0.9.0_源码工程/MusicTag_源码工程/src/MusicTagWinApp.Instances.StateFieldInstance.cs#L11556)、[主窗 20345](../MusicTag_v1.0.9.0_源码工程/MusicTag_源码工程/src/MusicTagWinApp.Instances.StateFieldInstance.cs#L20345) | [交互 32](../apps/MusicTag.WinUI/MainWindow.xaml.cs#L32)、[编辑 882](../apps/MusicTag.WinUI/MainViewModel.cs#L882) |
| A08 | 启动更新策略 | 旧版可在启动时检查更新并忽略指定版本。新版有手动检查及 `update check`，未见两个自动策略。 | [主窗 20538](../MusicTag_v1.0.9.0_源码工程/MusicTag_源码工程/src/MusicTagWinApp.Instances.StateFieldInstance.cs#L20538)、[旧更新 330](../MusicTag_v1.0.9.0_源码工程/MusicTag_源码工程/src/MusicTag.Services.AccountGlobalService.cs#L330)、[旧更新 477](../MusicTag_v1.0.9.0_源码工程/MusicTag_源码工程/src/MusicTag.Services.AccountGlobalService.cs#L477) | [交互 746](../apps/MusicTag.WinUI/MainWindow.xaml.cs#L746)、[命令 283](../crates/music-tag-core/src/cli/catalog/commands.rs#L283) |

## B　需要逐项操作或脚本组合的 7 组

**注意多选保存。** 主编辑区编辑的是一份共同草稿。如果想让每首歌曲都清理自己的原歌词，应先分别读取、变换并按路径提交，不能把一份歌词文本批量写给所有曲目。

| 编号 | 工作流 | 对日常操作的影响 | v1 证据 | 当前实现 |
|---|---|---|---|---|
| B01 | 整批保存撤销 | 旧版按上一批保存记录撤销。新版界面要求单选，CLI 可逐首 `tags history`、`tags undo`。要准确还原某批操作，需自行保存本批路径和保存记录，并核对每首最近一次操作。 | [主窗 7536](../MusicTag_v1.0.9.0_源码工程/MusicTag_源码工程/src/MusicTagWinApp.Instances.StateFieldInstance.cs#L7536)、[主窗 18551](../MusicTag_v1.0.9.0_源码工程/MusicTag_源码工程/src/MusicTagWinApp.Instances.StateFieldInstance.cs#L18551) | [编辑 383](../apps/MusicTag.WinUI/MainViewModel.cs#L383)、[存储 191](../crates/music-tag-core/src/store.rs#L191)、[命令 219](../crates/music-tag-core/src/cli/catalog/commands.rs#L219) |
| B02 | 按每首原词批量清理 | 旧版对每首歌分别规范或移除时间戳、删空行、去头标签。新版歌词框处理一个文本值。CLI 可逐首读、调用 `lyrics transform`、再仅写该首的 `LYRICS`。 | [主窗 6048](../MusicTag_v1.0.9.0_源码工程/MusicTag_源码工程/src/MusicTagWinApp.Instances.StateFieldInstance.cs#L6048)、[主窗 18565](../MusicTag_v1.0.9.0_源码工程/MusicTag_源码工程/src/MusicTagWinApp.Instances.StateFieldInstance.cs#L18565)、[主窗 19010](../MusicTag_v1.0.9.0_源码工程/MusicTag_源码工程/src/MusicTagWinApp.Instances.StateFieldInstance.cs#L19010) | [编辑 311](../apps/MusicTag.WinUI/MainViewModel.cs#L311)、[编辑 346](../apps/MusicTag.WinUI/MainViewModel.cs#L346)、[编辑 483](../apps/MusicTag.WinUI/MainViewModel.cs#L483)、[命令 268](../crates/music-tag-core/src/cli/catalog/commands.rs#L268) |
| B03 | 批量导入配套 LRC | 旧版按每首歌查找配套文件。新版手动导入选定一份歌词，CLI 可按路径配对后逐一 `lyrics import` 和 `tags set`。 | [主窗 6025](../MusicTag_v1.0.9.0_源码工程/MusicTag_源码工程/src/MusicTagWinApp.Instances.StateFieldInstance.cs#L6025)、[主窗 18591](../MusicTag_v1.0.9.0_源码工程/MusicTag_源码工程/src/MusicTagWinApp.Instances.StateFieldInstance.cs#L18591)、[旧文件 1649](../MusicTag_v1.0.9.0_源码工程/MusicTag_源码工程/src/MusicTagWinApp.Instances.DatabaseMapper.cs#L1649) | [编辑 499](../apps/MusicTag.WinUI/MainViewModel.cs#L499)、[命令 278](../crates/music-tag-core/src/cli/catalog/commands.rs#L278) |
| B04 | 批量导出已有内嵌歌词 | 旧版有独立的批量另存 LRC。新版可随保存输出，也可以逐首读取后调用 `lyrics export`，未见直接批量提取原有歌词的同等菜单。 | [主窗 23163](../MusicTag_v1.0.9.0_源码工程/MusicTag_源码工程/src/MusicTagWinApp.Instances.StateFieldInstance.cs#L23163)、[旧文件 1510](../MusicTag_v1.0.9.0_源码工程/MusicTag_源码工程/src/MusicTagWinApp.Instances.DatabaseMapper.cs#L1510) | [编辑 506](../apps/MusicTag.WinUI/MainViewModel.cs#L506)、[文件 631](../crates/music-tag-core/src/files.rs#L631)、[命令 279](../crates/music-tag-core/src/cli/catalog/commands.rs#L279) |
| B05 | 批量提取已有封面 | 旧版直接批量提取。新版主编辑器一次导出选中的图片，CLI 可逐曲读取 `pictures`，按图调用 `cover export`。 | [主窗 23172](../MusicTag_v1.0.9.0_源码工程/MusicTag_源码工程/src/MusicTagWinApp.Instances.StateFieldInstance.cs#L23172)、[主窗 24131](../MusicTag_v1.0.9.0_源码工程/MusicTag_源码工程/src/MusicTagWinApp.Instances.StateFieldInstance.cs#L24131) | [编辑 442](../apps/MusicTag.WinUI/MainViewModel.cs#L442)、[命令 266](../crates/music-tag-core/src/cli/catalog/commands.rs#L266) |
| B06 | 批量调整各曲原有封面 | 旧版可选多首并按各自封面处理。新版多选共用编辑内容，按曲保留各自图片需要循环读取、调整并回写完整图片列表。 | [主窗 17193](../MusicTag_v1.0.9.0_源码工程/MusicTag_源码工程/src/MusicTagWinApp.Instances.StateFieldInstance.cs#L17193)、[主窗 18024](../MusicTag_v1.0.9.0_源码工程/MusicTag_源码工程/src/MusicTagWinApp.Instances.StateFieldInstance.cs#L18024) | [编辑 322](../apps/MusicTag.WinUI/MainViewModel.cs#L322)、[编辑 448](../apps/MusicTag.WinUI/MainViewModel.cs#L448)、[命令 267](../crates/music-tag-core/src/cli/catalog/commands.rs#L267) |
| B07 | 外部程序送入当前窗口 | 旧版桌面程序接收启动路径并向已有实例转发。新版 WinUI 启动入口没有消费这些参数，Windows 有桌面会话时可用 `list import` 送入。 | [旧入口 767](../MusicTag_v1.0.9.0_源码工程/MusicTag_源码工程/src/MusicTag.Schemes.ParameterMapper.cs#L767)、[旧入口 1017](../MusicTag_v1.0.9.0_源码工程/MusicTag_源码工程/src/MusicTag.Schemes.ParameterMapper.cs#L1017)、[主窗 21232](../MusicTag_v1.0.9.0_源码工程/MusicTag_源码工程/src/MusicTagWinApp.Instances.StateFieldInstance.cs#L21232) | [启动 9](../apps/MusicTag.WinUI/App.xaml.cs#L9)、[命令 300](../crates/music-tag-core/src/cli/catalog/commands.rs#L300) |

## C　部分覆盖的 16 组

| 编号 | 工作流 | 对日常操作的影响 | v1 证据 | 当前实现 |
|---|---|---|---|---|
| C01 | 可选列表列 | 旧 22 项与新 14 项有 13 项语义相同。缺少标签类型、作曲、作词、备注、有无封面、歌词、位深、声道、修改时间 9 列。新加的音频格式列表示文件格式。作曲等仍可编辑。 | [列配置 570](../MusicTag_v1.0.9.0_源码工程/MusicTag_源码工程/src/MusicTagWinApp.Common.SetterObject.cs#L570) | [列表 11](../apps/MusicTag.WinUI/FileColumnWindows.cs#L11)、[格式 203](../native/taglib-bridge/src/bridge.cpp#L203)、[编辑 121](../apps/MusicTag.WinUI/MainViewModel.cs#L121) |
| C02 | 按字段筛选与记忆 | 旧版可选任意或指定 14 个字段，并保存类型和关键词。新版合并匹配文件名、标题、艺术家、专辑、路径，并保留当前选中项。 | [主窗 12907](../MusicTag_v1.0.9.0_源码工程/MusicTag_源码工程/src/MusicTagWinApp.Instances.StateFieldInstance.cs#L12907)、[主窗 13559](../MusicTag_v1.0.9.0_源码工程/MusicTag_源码工程/src/MusicTagWinApp.Instances.StateFieldInstance.cs#L13559)、[主窗 15565](../MusicTag_v1.0.9.0_源码工程/MusicTag_源码工程/src/MusicTagWinApp.Instances.StateFieldInstance.cs#L15565) | [编辑 801](../apps/MusicTag.WinUI/MainViewModel.cs#L801)、[界面 32](../apps/MusicTag.WinUI/MainWindow.xaml#L32) |
| C03 | 选区与全列表统计 | 旧版有列表和选中项的时长、体积。新版显示整表时长和选中首数，缺选区时长及容量统计。 | [主窗 14889](../MusicTag_v1.0.9.0_源码工程/MusicTag_源码工程/src/MusicTagWinApp.Instances.StateFieldInstance.cs#L14889)、[主窗 14930](../MusicTag_v1.0.9.0_源码工程/MusicTag_源码工程/src/MusicTagWinApp.Instances.StateFieldInstance.cs#L14930) | [编辑 74](../apps/MusicTag.WinUI/MainViewModel.cs#L74) |
| C04 | 只重读选中歌曲 | 旧版 Ctrl+T 重读所选，F5 刷新。新版两键都刷新当前列表。CLI 可单独读指定路径，但与仅重新载入所选行的体验有差别。 | [主窗 17715](../MusicTag_v1.0.9.0_源码工程/MusicTag_源码工程/src/MusicTagWinApp.Instances.StateFieldInstance.cs#L17715)、[主窗 22643](../MusicTag_v1.0.9.0_源码工程/MusicTag_源码工程/src/MusicTagWinApp.Instances.StateFieldInstance.cs#L22643) | [界面 12](../apps/MusicTag.WinUI/MainWindow.xaml#L12)、[编辑 269](../apps/MusicTag.WinUI/MainViewModel.cs#L269) |
| C05 | 多选字段取已有值 | 旧版多选时能从各曲的已有字段值中下拉挑选。新版遇到不同值时显示空并默认保留，仍可手动统一填写。 | [主窗 3844](../MusicTag_v1.0.9.0_源码工程/MusicTag_源码工程/src/MusicTagWinApp.Instances.StateFieldInstance.cs#L3844)、[主窗 13647](../MusicTag_v1.0.9.0_源码工程/MusicTag_源码工程/src/MusicTagWinApp.Instances.StateFieldInstance.cs#L13647) | [编辑 311](../apps/MusicTag.WinUI/MainViewModel.cs#L311)、[界面 20](../apps/MusicTag.WinUI/MainWindow.xaml#L20) |
| C06 | 历史记录对比 | 旧版有标题、艺术家、专辑、年份、音轨、碟号和记录时间等列。新版列表主要显示时间与标题，可填回字段，CLI 能读取记录详情。 | [旧历史 612](../MusicTag_v1.0.9.0_源码工程/MusicTag_源码工程/src/MusicTag.Composer.TestAccountComp.cs#L612)、[旧历史 710](../MusicTag_v1.0.9.0_源码工程/MusicTag_源码工程/src/MusicTag.Composer.TestAccountComp.cs#L710) | [交互 383](../apps/MusicTag.WinUI/MainWindow.xaml.cs#L383)、[模型 86](../apps/MusicTag.WinUI/Models.cs#L86)、[编辑 412](../apps/MusicTag.WinUI/MainViewModel.cs#L412) |
| C07 | 歌词逐处查找与替换 | 旧版有上一处、下一处、区分大小写和逐处替换。新版能进行普通或正则替换，未见对应的逐处查找与确认控件。 | [歌词编辑 1549](../MusicTag_v1.0.9.0_源码工程/MusicTag_源码工程/src/MusicTagWinApp.Instances.BaseFieldInstance.cs#L1549)、[歌词编辑 1600](../MusicTag_v1.0.9.0_源码工程/MusicTag_源码工程/src/MusicTagWinApp.Instances.BaseFieldInstance.cs#L1600)、[查找窗 579](../MusicTag_v1.0.9.0_源码工程/MusicTag_源码工程/src/MusicTag.Consumers.ClientToken.cs#L579)、[查找窗 668](../MusicTag_v1.0.9.0_源码工程/MusicTag_源码工程/src/MusicTag.Consumers.ClientToken.cs#L668) | [交互 362](../apps/MusicTag.WinUI/MainWindow.xaml.cs#L362)、[编辑 491](../apps/MusicTag.WinUI/MainViewModel.cs#L491) |
| C08 | LRC 编码识别 | 旧版读取时尝试多种编码。新版按 BOM、UTF-8、GB18030 回退读取，界面提供 5 个导出编码选项。少见的无 BOM 文件需要额外核对。 | [歌词编辑 1075](../MusicTag_v1.0.9.0_源码工程/MusicTag_源码工程/src/MusicTagWinApp.Instances.BaseFieldInstance.cs#L1075)、[歌词工具 7298](../MusicTag_v1.0.9.0_源码工程/MusicTag_源码工程/src/MusicTagWinApp.Common.Tokenizer.cs#L7298) | [歌词 242](../crates/music-tag-core/src/lyrics.rs#L242)、[交互 705](../apps/MusicTag.WinUI/MainWindow.xaml.cs#L705) |
| C09 | 歌词下载后的自动处理 | 旧版可预设下载时清理时间戳、空行和头标签，以及译文简繁转换。新版保留六种原译文排版和手动清洗，缺少等效的下载自动规则。 | [旧歌词 479](../MusicTag_v1.0.9.0_源码工程/MusicTag_源码工程/src/MusicTagWinApp.Adapter.GlobalDescriptorAdapter.cs#L479)、[旧歌词 516](../MusicTag_v1.0.9.0_源码工程/MusicTag_源码工程/src/MusicTagWinApp.Adapter.GlobalDescriptorAdapter.cs#L516)、[设置窗 1425](../MusicTag_v1.0.9.0_源码工程/MusicTag_源码工程/src/MusicTag.Importers.WorkerComparatorImporter.cs#L1425) | [迁移 407](../crates/music-tag-core/src/migration.rs#L407)、[应用选项 32](../apps/MusicTag.WinUI/OnlineApplicationOptions.cs#L32)、[界面 112](../apps/MusicTag.WinUI/MainWindow.xaml#L112) |
| C10 | 封面格式与大小策略 | 旧版有自动或指定 JPG、可选不限及多档压缩。新版可手动选 JPEG 或 PNG，自动处理按最大边缩放，超过字节上限仍可能拒绝。 | [主窗 18024](../MusicTag_v1.0.9.0_源码工程/MusicTag_源码工程/src/MusicTagWinApp.Instances.StateFieldInstance.cs#L18024)、[主窗 18210](../MusicTag_v1.0.9.0_源码工程/MusicTag_源码工程/src/MusicTagWinApp.Instances.StateFieldInstance.cs#L18210) | [封面 92](../crates/music-tag-core/src/covers.rs#L92)、[封面 112](../crates/music-tag-core/src/covers.rs#L112)、[迁移 374](../crates/music-tag-core/src/migration.rs#L374) |
| C11 | 封面专项检索 | 旧版可按专辑、歌曲、艺术家找图，在候选中看缩略图和提取图片。新版通用在线资料支持只取封面，主搜索结果以标题和副标题为主。 | [旧封面 2210](../MusicTag_v1.0.9.0_源码工程/MusicTag_源码工程/src/MusicTagWinApp.Listeners.ParserTagListener.cs#L2210)、[旧封面 2902](../MusicTag_v1.0.9.0_源码工程/MusicTag_源码工程/src/MusicTagWinApp.Listeners.ParserTagListener.cs#L2902) | [交互 394](../apps/MusicTag.WinUI/MainWindow.xaml.cs#L394)、[交互 408](../apps/MusicTag.WinUI/MainWindow.xaml.cs#L408)、[应用选项 15](../apps/MusicTag.WinUI/OnlineApplicationOptions.cs#L15) |
| C12 | 直接打开完整封面 | 旧版可直接调用外部程序打开选中图片。新版主编辑器有预览和导出，未发现相同的一键打开入口。 | [主窗 17698](../MusicTag_v1.0.9.0_源码工程/MusicTag_源码工程/src/MusicTagWinApp.Instances.StateFieldInstance.cs#L17698)、[主窗 23124](../MusicTag_v1.0.9.0_源码工程/MusicTag_源码工程/src/MusicTagWinApp.Instances.StateFieldInstance.cs#L23124) | [界面 116](../apps/MusicTag.WinUI/MainWindow.xaml#L116)、[编辑 442](../apps/MusicTag.WinUI/MainViewModel.cs#L442) |
| C13 | 命名模板和预设 | 旧版有常用预设、备注、专辑艺术家、音轨补两位等。新版普通批量命名有模板预览，但占位符更少。文件名反向提取和按标签归档支持的字段范围不同。 | [命名窗 627](../MusicTag_v1.0.9.0_源码工程/MusicTag_源码工程/src/MusicTag.Schemes.EventRulesSchema.cs#L627)、[命名窗 4412](../MusicTag_v1.0.9.0_源码工程/MusicTag_源码工程/src/MusicTag.Schemes.EventRulesSchema.cs#L4412) | [文件 1044](../crates/music-tag-core/src/files.rs#L1044)、[批量 98](../crates/music-tag-core/src/batch_tools.rs#L98)、[工具 68](../apps/MusicTag.WinUI/ToolWindows.cs#L68) |
| C14 | 命名与正则记忆 | 旧版记住自定义模板、正则及所选页。新版能用模板和正则，但未见这些工作参数的跨会话恢复。 | [命名窗 3165](../MusicTag_v1.0.9.0_源码工程/MusicTag_源码工程/src/MusicTag.Schemes.EventRulesSchema.cs#L3165)、[命名窗 3790](../MusicTag_v1.0.9.0_源码工程/MusicTag_源码工程/src/MusicTag.Schemes.EventRulesSchema.cs#L3790)、[命名窗 3921](../MusicTag_v1.0.9.0_源码工程/MusicTag_源码工程/src/MusicTag.Schemes.EventRulesSchema.cs#L3921) | [编辑 92](../apps/MusicTag.WinUI/MainViewModel.cs#L92)、[编辑 882](../apps/MusicTag.WinUI/MainViewModel.cs#L882)、[工具 61](../apps/MusicTag.WinUI/ToolWindows.cs#L61) |
| C15 | 同名文件与旁挂开关 | 旧版普通改名可选择是否同步旁挂，遇重名可追加序号。新版普通改名同步旁挂并提示冲突。按标签整理另有旁挂开关。 | [命名窗 655](../MusicTag_v1.0.9.0_源码工程/MusicTag_源码工程/src/MusicTag.Schemes.EventRulesSchema.cs#L655)、[命名窗 665](../MusicTag_v1.0.9.0_源码工程/MusicTag_源码工程/src/MusicTag.Schemes.EventRulesSchema.cs#L665) | [文件 1090](../crates/music-tag-core/src/files.rs#L1090)、[文件 1106](../crates/music-tag-core/src/files.rs#L1106)、[工具 16](../apps/MusicTag.WinUI/ToolWindows.cs#L16) |
| C16 | 单曲改名和资源管理器定位 | 旧版允许列表内改名，并能在资源管理器定位到文件。新版可选一首用批量命名窗口改名，打开目录时只打开父文件夹。 | [主窗 20793](../MusicTag_v1.0.9.0_源码工程/MusicTag_源码工程/src/MusicTagWinApp.Instances.StateFieldInstance.cs#L20793)、[旧文件 1350](../MusicTag_v1.0.9.0_源码工程/MusicTag_源码工程/src/MusicTagWinApp.Instances.DatabaseMapper.cs#L1350) | [交互 248](../apps/MusicTag.WinUI/MainWindow.xaml.cs#L248)、[交互 494](../apps/MusicTag.WinUI/MainWindow.xaml.cs#L494) |

## 旧设置能否直接沿用

旧版 [Settings 定义](../MusicTag_v1.0.9.0_源码工程/MusicTag_源码工程/src/MusicTagWinApp.Properties.Settings.cs#L30) 共 52 个实例配置属性。核查 [迁移 204](../crates/music-tag-core/src/migration.rs#L204)、[迁移 319](../crates/music-tag-core/src/migration.rs#L319)、[迁移 422](../crates/music-tag-core/src/migration.rs#L422) 后，23 个旧键参与生成新版有效设置，29 个没有直接映射。一个旧键可展开为多个字段，多个旧键也可合并。没有映射的键包括内部版本号等，不能将 29 个键直接当成 29 个功能缺口。

在独立临时目录构造一份所有 52 个键均有值的 `MusicTag.config`，用已发布的 Windows CLI 运行 `--mode headless --data-dir <临时目录> migration import <样例目录>`。检查实际生成的设置文件后删除样例及数据目录。52 个键都出现在 `legacy_settings`。命令返回 `settings_imported = 26`，这是转换后统计的目标设置项数。再次导入同一目录返回 0。

| 合成旧配置 | 实际结果 |
|---|---|
| ID3v2 版本 4、iTunes 地区 JP、封面最大边 900 | 对应新版配置为 4、JP、900 |
| 原译文形式 2 且启用翻译 | 转成 `delayed_translation` |
| 歌词、封面、综合源都指定 QQ | 生成 7 个字段的 QQ 优先级 |
| 匹配并发 9 | 仍为默认 4 |
| 只载入 FLAC、最短 75 秒 | 未生成 `restrict_extensions` 和 `minimum_duration_seconds`。新版界面可重新设置。 |
| 列布局、排序 | 未生成 `visible_columns`、`column_widths` 和 `file_sort_key` |
| 每源条数与下载清洗 | 导入器提示保留原始值，需按新版规则处理 |

### 未直接映射的 29 个旧键

下表按旧配置键名列出，供从旧版迁移的用户核对。它与前面的用户操作清单存在交集，两组数字不能相加。

| 分组 | 数量 | 旧键 |
|---|---:|---|
| 当前界面可重设的列表和导入偏好 | 4 | `ListviewColumnHeader`、`SortSetting`、`FileFilterByDuration`、`RestrictFileExts` |
| 匹配与覆盖策略，新版有相近设置 | 5 | `AutoMatchTagsWebSearchThreadCount`、`DontDownloadLyricWithInstrumentInTitle`、`AutoMatchTagsCondition`、`CombTagsSearchOverwriteOptions`、`OverwritePictureboxPicture` |
| 命名模板和正则状态 | 4 | `FilenameCustomPattern`、`FilenameRelCondition`、`FilenameRelRegexCondition`、`FilenameRelSelectedTab` |
| 窗口和筛选状态 | 3 | `MainFormPosSizeInfo`、`FilterListViewType`、`FilterListViewKeyword` |
| 歌词下载规则 | 5 | `LyricDownload_DownloadTrans_ChineseConvMode`、`LyricDownload_ReformatTimetag`、`LyricDownload_RemoveTimetag`、`LyricDownload_DeleteLinesOfBlankText`、`LyricDownload_DeleteHeadTag` |
| 在线结果、封面及标签偏好 | 4 | `WebSearchItemsLimit`、`PictureFormatLimits`、`ConnectorsArtists`、`CommentTagWrite163Key` |
| 检查更新 | 2 | `CheckForUpdatesOnStartup`、`IgnoreCheckSpecAppVersion` |
| 旧版内部状态 | 2 | `LastVersionCode`、`DatabaseVersion` |

## 单独列出的差异

- **目录与来源管理已主动移除。** 旧版保存本地目录、排除项和启动恢复状态。新版只保留当前会话，通过明确导入更新歌曲。此行为在 [迁移表 3](../apps/MusicTag.WinUI/MIGRATION_STATUS.md#L3)、[设置 26](../crates/music-tag-core/src/settings.rs#L26)、[编辑 208](../apps/MusicTag.WinUI/MainViewModel.cs#L208) 中有说明和实现。在线音乐服务仍在。
- **只读文件处理已改变。** 旧版可询问是否解除只读，新版拒绝改写。恢复这项行为需要权衡文件保护，故未并入 A–C。见 [主窗 14159](../MusicTag_v1.0.9.0_源码工程/MusicTag_源码工程/src/MusicTagWinApp.Instances.StateFieldInstance.cs#L14159)、[旧文件 1776](../MusicTag_v1.0.9.0_源码工程/MusicTag_源码工程/src/MusicTagWinApp.Instances.DatabaseMapper.cs#L1776)、[文件 480](../crates/music-tag-core/src/files.rs#L480)。
- **清空全部标签历史待核实。** 旧工程有按钮和数据库清理方法，但未确认还原工程里按钮到处理方法的完整事件绑定，暂不计为确定缺口。见 [设置窗 1859](../MusicTag_v1.0.9.0_源码工程/MusicTag_源码工程/src/MusicTag.Importers.WorkerComparatorImporter.cs#L1859)、[设置窗 2618](../MusicTag_v1.0.9.0_源码工程/MusicTag_源码工程/src/MusicTag.Importers.WorkerComparatorImporter.cs#L2618)、[历史库 816](../MusicTag_v1.0.9.0_源码工程/MusicTag_源码工程/src/MusicTagWinApp.Listeners.WrapperTagListener.cs#L816)。旧作者网站和捐赠入口也未计入。
- **CLI 与平台。** Windows CLI 的 `schema` 列出 90 项命令。Linux x64 包的 43 项可用命令已在此前构建验收时核实，其余主要依赖 Windows 桌面、回收站或 NLS。该平台范围与旧版 Windows 应用的功能差异分开统计。独立 `scan` 也不会自动套用 WinUI 中的最短时长和自定义后缀过滤，见 [调度 250](../crates/music-tag-core/src/lib.rs#L250)、[编辑 239](../apps/MusicTag.WinUI/MainViewModel.cs#L239)、[Linux 295](../crates/music-tag-core/src/cli/catalog.rs#L295)。
- **新版已有的扩展。** Agent 任务与桌面接管、逐曲播放复核、歌词分段替换、按标签归档、备份与移动异常恢复均有独立价值。新增功能未用于抵销旧版缺口。

## 建议实现顺序

1. **先解决批量误写和恢复。** 为每首歌分别生成变更预览，记录成功项、原路径及对应备份，覆盖 B01–B06 与 A01。验收时混用两首不同歌词和封面的音频，检查清洗后仍各自保留内容，冲突与取消时不覆盖外部变更。
2. **再补列表与命名效率。** 优先恢复按列过滤、缺失列、改名冲突处理和模板记忆，覆盖 C01–C04、C13–C16。
3. **最后按实际曲库决定专项适配。** 有大量旧编码标签或 TAK 文件时，先以副本验证原始字节读取和格式写回，再决定是否扩展原生桥。在线工作量大时优先考虑 A04、C09–C11。

本次对照以源码、命令定义及隔离配置实测为依据。旧工程是还原代码，部分事件名和控制流受混淆影响。没有启动旧版逐项点击，没有用真实音乐测试写入或删除，也没有改变现有应用设置。
