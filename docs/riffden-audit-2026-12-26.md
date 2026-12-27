# Riffden 项目调查报告与原计划复核

调查日期为 2026-12-26。覆盖 Windows 工作区、Windows x64 便携包和 Linux x64 归档。本次仅增加调查材料，未修改生产代码或原验收结论。

后续代码和发行物以 2026-12-27 的修复验收记录为准。本页保留修复前的调查、编号和复现证据。 [逐项修复与统一验收](riffden-fixes-2026-12-27.md)

## 先看结论

**建议在修复下列文件保护问题前，暂停对唯一副本执行批量写入。** 核心通常会先改副本、再校验、最后替换音频，格式不支持时能保护原件。这套保护没有完整覆盖独立歌词、直接导出、过期预览和多次操作之间的状态变化。

共记录 **95 条调查发现**，按影响分为 **3 条 P0、37 条 P1、48 条 P2、7 条 P3**。其中 64 条有程序、文件或仓库实测，另有 9 条以调用层实验确认，1 条通过注入数据库状态复核，21 条来自源码、文档及工程比对。按触发方式和修复验收点编号，同一处代码可能引出多条现象。数字包含边界条件、风险和改进建议，不代表互相独立的缺陷数或发生率。

- 三条阻断风险都能返回成功。启用自动输出 LRC 后，清除音频标签可能清空独立歌词。直接导出歌词或封面可以覆盖已有音频。不同歌曲的自动输出还可能落到同一文件，后者覆盖前者。音频撤销无法挽回这些外部写入。
- 文件未必在用户确认时仍是预览里的那一首。普通改名只预先检查音频版本，多种桌面标签工具不传文件版本。实测原路径换成另一份音频后，旧复核的人工歌词被写进新文件。
- 有些修改会波及用户没勾选的内容。给多选曲目「添加」一张封面后，两首的原图都被替换。仅改 MP3 的流派可能清掉旧 ID3v1 中独有的艺人、专辑、年份和备注。仅改标题也可能丢掉多语言歌词帧的语言信息。见 U02、M16、M17。
- 31 项旧版差异已有对应入口或替代方案。按旧版实际行为衡量，11 项主流程已接通，19 项仍有功能或边界缺口，1 项是计划允许的替代。**这不表示正式计划中有 19 项完全未做。** A03 的可靠 TAK 支持是明确发布条件，131 字节合法标签漏读已在两端复现。C14 用复选框保存模式，但只记一份表达式，未完全接续旧版页签与各自内容。旧配置 52 个键中 36 个在迁移代码中有直接映射，16 个没有，其中 2 个是旧版内部状态。不能把键数当成功能完成率。
- Git 当前分支与本地 `origin/main` 指针均在 `48166d9`。`git ls-files` 只有 `README.md`，提交版只有名称和一句简介。生产代码、依赖锁、脚本、测试、文档均在未跟踪工作区。**按当前提交无法还原这次受测项目**。未向远端发起推送或修改 Git 索引。

**在修复前使用现版本**，建议先单独备份音频、歌词、图片和使用中的数据目录。关闭「保存时自动输出 LRC」，导出到空目录中的新文件，避免向已有文件写入。批量写入、改名和迁移只在副本上试。若需要交付，请使用干净的暂存目录，先排除个人测试文件，再按清单收录源码。

先看原计划可直接查第 7 节，实测方法和复现脚本见第 8 节，修复顺序见第 9 节。第 1 至 6 节按模块列出问题，编号在报告、筛选表和复现数据中通用。

## 如何看证据

原定范围以已确认的 [Riffden 功能完善计划](https://chatgpt.com/space/page_1e01de56394c81918f4fa7c82bb23f81)、[31 组差距的统一验收清单](https://chatgpt.com/space/page_a7928d704538819184d5aad9a6cb0588)、[Riffden CLI 规划](https://chatgpt.com/space/page_794c12eebec481919fcdca330abf125e)、[CLI 命令与验收清单](https://chatgpt.com/space/page_6fd15f1529b48191a53f7900e35a83ce) 和本项目两段需求记录为依据。后续用户明确变更优先，草案中的示例命令名不强求逐字相同。两份规划页面的状态均为 done，没有更改页面或任务状态。

再对照 [当前 README](../README.md)、[迁移状态表](../apps/MusicTag.WinUI/MIGRATION_STATUS.md)、[旧版 31 项差异基线](music-tag-v1-gap-audit.md)、[本地统一验收记录](riffden-unified-acceptance.md)、[CLI 使用说明](../skills/riffden/references/usage.md) 和旧版还原源码。旧代码有混淆，仅采用能核实的实际入口、设置和读写方式。

| 标记 | 含义 |
|---|---|
| P0 | 可造成文件损失且常规撤销无法补救，建议阻断对应操作的发布 |
| P1 | 可能误改、丢草稿、阻断恢复或违背核心保存策略 |
| P2 | 功能或兼容性缺口、错误反馈、预览和输出不一致 |
| P3 | 易用性、维护或文档问题 |
| 实测 | 在本机程序、文件或仓库中直接观察。除特别注明外为 Windows。写入测试使用隔离副本与测试数据 |
| 调用层 | 编译生产 ViewModel，复用项目的 RecordingCoreClient，检查实际请求或状态。没有把模拟响应算作真实磁盘写入 |
| 代码 | 可沿代码路径核对，未实际诱发该界面或并发条件 |
| 注入 | 只在临时数据库或测试替身构造指定状态。说明这一状态下的行为，未测发生频率 |

## 1　文件、标签和恢复

| 编号 | 级别与证据 | 复现、影响及位置 | 建议修改及验收 |
|---|---|---|---|
| F01 | P0 实测，Windows 和 Linux | 开启 `save_sidecar_lyrics`，给没有内嵌歌词的 WAV 放一份同名非空 LRC，再 `tags clear`。LRC 变 0 字节，返回成功。Windows 再 `batch undo` 恢复音频，LRC 仍为空。桌面确认只提标签和封面。[files.rs L720](../crates/music-tag-core/src/files.rs#L720)、[lyrics.rs L371](../crates/music-tag-core/src/lyrics.rs#L371)、[MainWindow.xaml.cs L292](../apps/MusicTag.WinUI/MainWindow.xaml.cs#L292) | 区分删除内嵌歌词与清空外部文件。默认不动已有旁挂，明确要求同步删除时单列目标、备份、撤销。分别测清全部、只删 LYRICS、音频本来无歌词。 |
| F02 | P0 实测 | `lyrics export` 将已存在的 16,044 字节 WAV 替换成 4 字节文本，`cover export` 也可以用 PNG 替换 WAV。两次均退出 0。目标路径只检查移动恢复，没检查音频类型或备份。[lib.rs L482](../crates/music-tag-core/src/lib.rs#L482)、[lib.rs L537](../crates/music-tag-core/src/lib.rs#L537)、[files.rs L87](../crates/music-tag-core/src/files.rs#L87) | 音频路径拒绝作为导出目标。普通目标默认不覆盖，明确覆盖时核对类型和内容，写入前再次检查目标。不要依赖文件选择器过滤。 |
| F03 | P0 实测 | 两个目录都有 `test.wav`，歌词不同。设公共歌词输出目录，`tags transform` 将两首歌词转小写再 `tags apply`。都成功，`exports` 都为空，只剩第二首的 `test.lrc`。自定义同名模板也可复现。独立 `batch preview` 导出已做冲突检查，普通保存没有。[files.rs L720](../crates/music-tag-core/src/files.rs#L720)、[lyrics.rs L102](../crates/music-tag-core/src/lyrics.rs#L102)、[batch_media.rs L137](../crates/music-tag-core/src/batch_media.rs#L137) | 提交前对整批解析所有最终路径，标出批内冲突、已有目标和实际覆盖动作。让自动输出和主动导出共用保护及逐项结果。 |
| F04 | P1 实测 | 空 LRC 和已有内嵌歌词配对，`batch preview` 给出可用行和空预览，`batch apply` 成功删除 LYRICS。桌面默认勾选该行，空预览没有清空提示。清洗后只剩空串也走删除分支。[batch_media.rs L267](../crates/music-tag-core/src/batch_media.rs#L267)、[batch_media.rs L375](../crates/music-tag-core/src/batch_media.rs#L375)、[MainWindow.BatchOperations.cs L97](../apps/MusicTag.WinUI/MainWindow.BatchOperations.cs#L97) | 空内容默认跳过，删除需明确选择。预览显示原长度、新长度和删除标志。 |
| F05 | P1 实测 | 改名 A→B，修改 B 标签，先撤销标签再撤销改名。音频 SHA-256 已回到原值，第二次仍报 `file_changed`。标签撤销用新文件替换，改名快照仍检查旧文件身份。两份 Windows 程序均复现。Linux 复用同一 inode 的 4 次通过，另一个读取者仍开着旧文件而 inode 变化的 4 次失败，含有无旁挂对照。[files.rs L1044](../crates/music-tag-core/src/files.rs#L1044)、[files.rs L2354](../crates/music-tag-core/src/files.rs#L2354)、[store.rs L373](../crates/music-tag-core/src/store.rs#L373) | 在受信任的撤销事务内，确认历史顺序、内容和附加流后更新关联快照，保留外部替换检测。测试多次保存、两次改名、外部改动及逐步撤销。 |
| F06 | P1 注入 | 历史上限 1，模拟最近一笔为 `undo_pending`，其备份存在。下次普通保存成功并删掉该记录和备份。撤销入口检查状态，后续保存及按条数清理没有保护待确认记录。[store.rs L330](../crates/music-tag-core/src/store.rs#L330)、[store.rs L419](../crates/music-tag-core/src/store.rs#L419)、[files.rs L762](../crates/music-tag-core/src/files.rs#L762) | 未决的 `pending` 和 `undo_pending` 不计入清理额度。启动显示待确认写入，恢复前拦截同文件的普通覆盖。 |
| F07 | P1 实测 | 在音频原路径不变的情况下，将整个便携数据目录改名，`batch undo` 找不到备份，移回即成功。`backup_path` 存绝对路径，校验又要求备份位于当前根目录。[store.rs L123](../crates/music-tag-core/src/store.rs#L123)、[store.rs L296](../crates/music-tag-core/src/store.rs#L296) | 保存相对备份标识，在当前根内解析并验证原有哈希。为旧记录增加可核实的迁移机制，禁止跨目录误认。 |
| F08 | P1 实测 | `tags clear 文件 --tag TITLE` 和输入 JSON 的 `clear=true` 同时出现时，ARTIST、LYRICS 也被清空。命名字段分支直接返回，旧的全清标志没有取消。[catalog.rs L614](../crates/music-tag-core/src/cli/catalog.rs#L614)、[catalog.rs L773](../crates/music-tag-core/src/cli/catalog.rs#L773) | 拒绝「全清」与「仅清指定字段」同时出现。空 updates、未知字段和拼写错误不得扩大删除范围。 |
| F09 | P1 实测 | 已有 TITLE，写入使用 `updates.TITLE`，补空名单给 `title` 或误写 `TITEL`，旧标题被覆盖。命令行标签键会转大写，补空名单按原字符串比较。[catalog.rs L746](../crates/music-tag-core/src/cli/catalog.rs#L746)、[lib.rs L275](../crates/music-tag-core/src/lib.rs#L275)、[files.rs L530](../crates/music-tag-core/src/files.rs#L530) | 所有输入统一规范键名，名单中与更新无对应关系的键应报错。对任意大小写组合验证已有值不变。 |
| F10 | P1 实测 | 自动输出的模板设为 `{unknown}` 可以保存。之后歌词落入音频但导出失败，结果仍为 `success`、`partial=false`、`exports=[]`，只有 warnings。桌面会按完整成功重载草稿。[settings.rs L123](../crates/music-tag-core/src/settings.rs#L123)、[files.rs L741](../crates/music-tag-core/src/files.rs#L741)、[outcome.rs L72](../crates/music-tag-core/src/cli/outcome.rs#L72)、[MainViewModel.cs L415](../apps/MusicTag.WinUI/MainViewModel.cs#L415) | 保存设置即验证模板。音频已提交而文件失败时返回部分成功、失败目标和原因，支持只重试文件。 |
| F11 | P2 实测 | 同一次 `tags set` 传入同一路径两次，汇总成功 2，实际只写 1 次。设置相同值也返回成功数 1 和操作 ID，但在历史列表查不到该 ID。空操作仍插入 batch_operations。[files.rs L512](../crates/music-tag-core/src/files.rs#L512)、[files.rs L565](../crates/music-tag-core/src/files.rs#L565)、[store.rs L138](../crates/music-tag-core/src/store.rs#L138)、[outcome.rs L117](../crates/music-tag-core/src/cli/outcome.rs#L117) | 拆分 written、unchanged、duplicate 和 failed。无可恢复项时不分配可撤销 ID，或显示为何不能撤销。 |
| F12 | P2 实测及代码 | 保持修改时间和长度、改变文件内容，`tags history` 仍显示 `can_undo=true`，实际撤销正确拒绝。批次 `remaining_candidates` 和 `remaining` 也分别只表示记录候选数和未遍历数，失败后后者可为 0。[store.rs L269](../crates/music-tag-core/src/store.rs#L269)、[store.rs L153](../crates/music-tag-core/src/store.rs#L153)、[batch_undo.rs L117](../crates/music-tag-core/src/files/batch_undo.rs#L117) | 区分「可尝试」「已验证可撤销」「冲突待重试」「尚未处理」。列表按需验证选中的记录，不要为刷新列表哈希整库。 |
| F13 | P2 代码 | 每首上限只清理 history 与备份，未清理过期 batch_items、batch_operations 和改名快照。列表只展示最近 1000 批。[store.rs L150](../crates/music-tag-core/src/store.rs#L150)、[store.rs L419](../crates/music-tag-core/src/store.rs#L419) | 建立批次保留与过期策略，保留未决项和可恢复项，支持分页和清理预览。 |
| F14 | P1 实测 | 合成一条旧版历史，创建时间比当前机器晚一小时，正常迁入，对同路径启用备份、历史上限 1。新保存成功，旧记录留下，新备份却立即被清理，`batch undo` 报 `history_conflict`。历史按系统时间排序，旧记录没有备份也参与最新项选择。[store.rs L12](../crates/music-tag-core/src/store.rs#L12)、[store.rs L312](../crates/music-tag-core/src/store.rs#L312)、[store.rs L423](../crates/music-tag-core/src/store.rs#L423)、[migration.rs L1062](../crates/music-tag-core/src/migration.rs#L1062) | 可撤销的本地操作按单调提交顺序管理，迁移进来的历史仅参与浏览，清理至少保护刚提交项。加上系统时钟回拨、跨机导入、同毫秒两次写入回归。 |
| F15 | P1 实测，Linux | 给临时 WAV 设置扩展属性 `user.fixture`。保存标签后属性丢失，成功撤销也未恢复，未见警告。非 Windows 的副本只复制字节及普通权限，附加数据校验也是空集合。[files.rs L174](../crates/music-tag-core/src/files.rs#L174)、[files.rs L1713](../crates/music-tag-core/src/files.rs#L1713)、[files.rs L1821](../crates/music-tag-core/src/files.rs#L1821) | 对支持的文件系统保留并验证用户扩展属性，不能保留的内容提前提示。分别测保存、备份、还原、跨卷。未验证 ACL，不据此断言 ACL 也会丢失。 |
| F16 | P2 实测，Linux | 两个硬链接原先指向同一首歌。写入其中一个成功且无提示，链接数从 2 变为 1，另一路径仍是旧标签。替换式保存会改变链接关系。[files.rs L165](../crates/music-tag-core/src/files.rs#L165)、[files.rs L522](../crates/music-tag-core/src/files.rs#L522) | 检出多硬链接并提示此次只更新当前路径，提供跳过。不要以破坏原子写入的方式悄悄改掉所有别名。 |
| F17 | P1 实测，Linux | 用与核心写入相同的独占目录锁占住独立歌词目录。直接导出正确拒绝，另一个目录的音频保存却能自动输出到已锁的目录。写入锁只覆盖请求路径，未含配置推导的公共歌词目录。[writer.rs L81](../crates/music-tag-core/src/writer.rs#L81)、[lib.rs L224](../crates/music-tag-core/src/lib.rs#L224)、[files.rs L730](../crates/music-tag-core/src/files.rs#L730) | 确定所有目标后按一致顺序获取目录锁，包含自动导出目录。验证两份便携数据目录同时操作同一输出目录时能明确报告忙碌。 |

## 2　预览、改名和归档

| 编号 | 级别与证据 | 复现、影响及位置 | 建议修改及验收 |
|---|---|---|---|
| R01 | P1 调用层 + 实测 | 桌面文件名提取、标签转换、文件名简繁、归档未要求带版本的预览，归档提交还只投影 from/to。普通改名、乱码工具已传版本。实测给无版本旧转换结果提交前改标题，提交成功且新标题被旧结果覆盖。完整 CLI 版本在同场景会正确拒绝。[BatchToolsViewModel.cs L103](../apps/MusicTag.WinUI/BatchToolsViewModel.cs#L103)、[BatchToolsViewModel.cs L133](../apps/MusicTag.WinUI/BatchToolsViewModel.cs#L133)、[BatchToolsViewModel.cs L191](../apps/MusicTag.WinUI/BatchToolsViewModel.cs#L191)、[lib.rs L230](../crates/music-tag-core/src/lib.rs#L230) | 统一预览模型，桌面和 CLI 全程保留并要求版本。若需兼容直接写入，另行区分有意直接提交和已审核的预览。 |
| R02 | P1 两端实测及代码 | 就算保留版本，应用时也只先整批检查。32 首都有版本，第一首被提交后外部改写第 32 首。`tags apply` 仍覆盖新标题，`rename apply` 仍移动已改动文件，均报 32 成功。对照组 `batch apply` 正确保留末项并报 31 成功、1 失败。另从代码看到多数预览生成完整批次后才补读版本。[lib.rs L555](../crates/music-tag-core/src/lib.rs#L555)、[lib.rs L230](../crates/music-tag-core/src/lib.rs#L230)、[batch_tools.rs L51](../crates/music-tag-core/src/batch_tools.rs#L51)、[batch_tools.rs L493](../crates/music-tag-core/src/batch_tools.rs#L493) | 读取时获取版本并复核，真正写入或移动前在保护范围内再次比对，仿照 media_batch_apply 的逐首检查。加入可控的异步变更测试。 |
| R03 | P1 实测 | 改名预览后新增或改写同名 LRC，应用时新文件也被搬走。`--no-sidecars` 预览后若提交时遗漏该参数，同样会搬走。文档要求重复开关，但预览没有绑定开关、旁挂清单和版本。[files.rs L1275](../crates/music-tag-core/src/files.rs#L1275)、[files.rs L1298](../crates/music-tag-core/src/files.rs#L1298)、[files.rs L1424](../crates/music-tag-core/src/files.rs#L1424) | 展示并绑定每个音频、旁挂和目的地。预览后新增、消失、内容改变、开关改变均要求重新核对。 |
| R04 | P1 实测 | 媒体批量预览版本只含文件身份、长度、mtime，歌词只取前 240 字符。保持长度和时间不变，把同一 LRC 长前缀后的 ONE 改为 TWO，原预览可提交并写入 TWO。[files.rs L2224](../crates/music-tag-core/src/files.rs#L2224)、[batch_media.rs L278](../crates/music-tag-core/src/batch_media.rs#L278)、[batch_media.rs L358](../crates/music-tag-core/src/batch_media.rs#L358) | 对实际处理的歌词和图片绑定原始内容摘要，对大文件可只绑定相关标签与文件版本。 |
| R05 | P2 实测 | 不同目录的 `track.wav` 和 `track.tak` 各有自己的 LRC，归入同一目录。两个预览均无错误，执行只搬走第一首，第二首才报歌词目标冲突。没有覆盖目标，但造成部分搬迁。[batch_tools.rs L708](../crates/music-tag-core/src/batch_tools.rs#L708) | 把所有旁挂目标也纳入整批占用表，预览显示冲突双方和可选解决方案。 |
| R06 | P2 实测，Linux | `batch preview --operation lyrics_import` 能认 `upper.LRC`，`rename apply --sidecars` 改完后原 LRC 留在旧名。图片也按固定小写后缀枚举。[batch_media.rs L399](../crates/music-tag-core/src/batch_media.rs#L399)、[files.rs L34](../crates/music-tag-core/src/files.rs#L34)、[files.rs L1298](../crates/music-tag-core/src/files.rs#L1298) | 复用同一查找规则，保留实际后缀大小写，同名多份时报告歧义。 |
| R07 | P2 实测 | `{ext} - {filename}` 预览为 `wav - g`，无错误，提交才因扩展名变更被拒。`{title_foo}` 则成为字面量。[files.rs L1153](../crates/music-tag-core/src/files.rs#L1153)、[files.rs L1228](../crates/music-tag-core/src/files.rs#L1228)、[files.rs L1407](../crates/music-tag-core/src/files.rs#L1407) | 以生成结果校验后缀，统一识别未闭合或未知占位符。预览通过应保证静态规则全部通过。 |
| R08 | P2 调用层 + 实测 | Windows CLI 的 `A.wav → a.wav` 成功，批量命名界面 `CanApply=false`，提交又做一次忽略大小写的过滤。[Models.cs L139](../apps/MusicTag.WinUI/Models.cs#L139)、[MainViewModel.cs L823](../apps/MusicTag.WinUI/MainViewModel.cs#L823) | 路径去重与「名字是否发生变化」分开。只有完全相同的显示名才跳过。 |
| R09 | P2 实测 | 多人艺术家设为 AAA、BBB，连接符设为 ` & `。普通改名为 `AAA & BBB.wav`，歌词名为 `AAA; BBB.lrc`，归档为 `AAA.wav`。普通改名成功后直接新增的列表对象也未设置 ArtistSeparator。[files.rs L1208](../crates/music-tag-core/src/files.rs#L1208)、[lyrics.rs L129](../crates/music-tag-core/src/lyrics.rs#L129)、[batch_tools.rs L623](../crates/music-tag-core/src/batch_tools.rs#L623)、[MainViewModel.cs L833](../apps/MusicTag.WinUI/MainViewModel.cs#L833) | 统一展示与模板拼接，另提供显式「首位艺术家」选项。保存仍保留多值。 |
| R10 | P2 实测 | 手工构造 `rename apply` 的 from/to，普通 TXT 也能改名，核心只验证是文件和后缀一致。Linux 同卷 `organize apply` 可移动 0444 只读音频，普通改名则明确拒绝只读。[files.rs L1376](../crates/music-tag-core/src/files.rs#L1376)、[files.rs L1432](../crates/music-tag-core/src/files.rs#L1432)、[files.rs L2335](../crates/music-tag-core/src/files.rs#L2335) | 明确哪些命令允许非音频、只读文件和旁挂操作。音频命令在核心校验来源，不能只靠选择器和预览。 |
| R11 | P2 代码 | 目录整理在预览时核对目录范围，提交结构仅保留 items 和 include_sidecars，未保留用户选择的根目录。`organize` 不生成普通改名撤销记录。[batch_tools.rs L77](../crates/music-tag-core/src/batch_tools.rs#L77)、[batch_tools.rs L696](../crates/music-tag-core/src/batch_tools.rs#L696)、[files.rs L1354](../crates/music-tag-core/src/files.rs#L1354)、[files.rs L1388](../crates/music-tag-core/src/files.rs#L1388) | 提交时再次确认最终父目录位于所选根目录内。归档后明确告知能否撤销。若要支持整批回退，单独设计跨卷撤销。此项未列入原 A01 的普通改名验收。 |
| R12 | P2 代码 | 普通批量命名和文件名简繁的预览列表可高亮一行，提交仍遍历全部有效不重名行，没有使用 `RenameItem.Selected`。归档与标签工具可逐项勾选，操作体验容易混淆。[MainWindow.xaml.cs L718](../apps/MusicTag.WinUI/MainWindow.xaml.cs#L718)、[ToolWindows.cs L136](../apps/MusicTag.WinUI/ToolWindows.cs#L136)、[MainViewModel.cs L823](../apps/MusicTag.WinUI/MainViewModel.cs#L823)、[Models.cs L137](../apps/MusicTag.WinUI/Models.cs#L137) | 支持显式勾选并按勾选结果重新检查冲突，或关闭高亮选择且明确显示将应用的总数和清单。 |
| R13 | P2 实测，Linux | 同目录的 `sameSong.wav` 和 `sameSong.tak` 共用一个 LRC。归档预览两行都没有报错，只勾第一首，歌词被搬走，另一首仍留在原地。普通改名预览已能识别这种共享输入。[batch_tools.rs L562](../crates/music-tag-core/src/batch_tools.rs#L562)、[files.rs L1243](../crates/music-tag-core/src/files.rs#L1243)、[files.rs L1424](../crates/music-tag-core/src/files.rs#L1424) | 归档也先检查旁挂源是否被多条记录共享。预览、改选、提交都应重查，并让用户确定复制、同移或跳过。 |

## 3　桌面编辑、草稿与批量匹配

| 编号 | 级别与证据 | 复现、影响及位置 | 建议修改及验收 |
|---|---|---|---|
| U01 | P1 桌面实测 + 调用层 | 真实窗口通过 Agent 保存单值标题 `A; B` 和备注 `Keep;as text`，回读分别得到两个值。调用层历史回填 `Side A; Side B` 单个标题后，保存请求变成两个值。备注 ` a;b; ` 变成 a、b，艺术家数组 `["A;B","C"]` 变成三个值。Agent 编辑器也会重拆。[MainViewModel.cs L397](../apps/MusicTag.WinUI/MainViewModel.cs#L397)、[MainViewModel.cs L464](../apps/MusicTag.WinUI/MainViewModel.cs#L464)、[MainViewModel.AgentEditor.cs L101](../apps/MusicTag.WinUI/MainViewModel.AgentEditor.cs#L101) | 保留原始值数组并明确区分可多值字段。标题、备注等按完整字符串往返，支持转义或多值控件。 |
| U02 | P1 桌面实测 + 调用层 | 真实窗口给两份 WAV 分别写入红、绿单图，逐字节确认。两首一起执行 `editor cover --action add` 加入蓝图后保存，成功 2，回读各只剩一张蓝图。多选没有加载原有图片集合。Rust 把它解释为完整替换。[MainViewModel.cs L343](../apps/MusicTag.WinUI/MainViewModel.cs#L343)、[MainViewModel.cs L370](../apps/MusicTag.WinUI/MainViewModel.cs#L370)、[BatchToolsViewModel.cs L66](../apps/MusicTag.WinUI/BatchToolsViewModel.cs#L66)、[MainViewModel.cs L407](../apps/MusicTag.WinUI/MainViewModel.cs#L407)、[files.rs L548](../crates/music-tag-core/src/files.rs#L548) | 区分逐首追加、只替换正面和替换全部，默认保留其余图片。显示会删除的原图数量，确认后逐首生成最终集合。 |
| U03 | P1 调用层 | 两首保存一成一败，第二次点击保存仍提交两首，调用参数数量为 `[2,2]`。仅旁挂失败也可能重交已完成的标签。成功项期间若有外部修改，重试可能再次覆盖。[MainViewModel.cs L402](../apps/MusicTag.WinUI/MainViewModel.cs#L402)、[MainViewModel.cs L417](../apps/MusicTag.WinUI/MainViewModel.cs#L417)、[MainViewModel.cs L930](../apps/MusicTag.WinUI/MainViewModel.cs#L930) | 记住逐文件、逐输出的剩余动作。重试只发未完成项，除非用户明确再次编辑已成功项。 |
| U04 | P1 调用层及代码 | 注入 `replace_partial` 后写入被拦截。整表重读返回 `cancelled=true, files=[]`，合并逻辑保留旧列表，随后却从不确定集合移除所有旧路径，重试恢复可用。新增批量媒体和批次撤销入口也未走相同的事前检查。[MainViewModel.cs L286](../apps/MusicTag.WinUI/MainViewModel.cs#L286)、[MainViewModel.cs L314](../apps/MusicTag.WinUI/MainViewModel.cs#L314)、[MainWindow.BatchOperations.cs L31](../apps/MusicTag.WinUI/MainWindow.BatchOperations.cs#L31)、[MainWindow.BatchOperations.cs L123](../apps/MusicTag.WinUI/MainWindow.BatchOperations.cs#L123) | 仅释放已成功重读、用户核实的文件。恢复保护应在核心统一执行，覆盖 Agent、批量媒体及重启。 |
| U05 | P1 调用层及代码 | 当前歌词编辑未保存，点击「移除全部标签」只确认磁盘标签和封面。成功后重载，`IsDirty=false`，未保存歌词也消失，音频备份不含草稿。[MainWindow.xaml.cs L292](../apps/MusicTag.WinUI/MainWindow.xaml.cs#L292)、[MainViewModel.cs L422](../apps/MusicTag.WinUI/MainViewModel.cs#L422) | 和回收站流程一样先处理未保存编辑，再确认文件操作。取消任一步，草稿和文件都应不变。 |
| U06 | P1 桌面实测及代码 | 真实窗口暂存人工草稿后改选另一首，查询当前 `IsDirty=false`、暂存数 1，旧草稿只在内存列表里。重新选中原集合能恢复，但关闭只检查当前 IsDirty，未提示其他暂存草稿。[MainViewModel.AgentEditor.cs L27](../apps/MusicTag.WinUI/MainViewModel.AgentEditor.cs#L27)、[MainViewModel.cs L102](../apps/MusicTag.WinUI/MainViewModel.cs#L102)、[MainWindow.xaml.cs L1099](../apps/MusicTag.WinUI/MainWindow.xaml.cs#L1099) | 关闭时合并检查暂存编辑与未保存的人工复核。列出所属路径与恢复、放弃选项，避免任务结束后草稿不可见。 |
| U07 | P1 实测 + 调用层 | 仅选无 Key 的 Last.fm，真实返回 `errors` 和一条 `candidate=null` 的 matches 行。调用层用这种响应重新匹配，旧人工歌词被清掉，状态称已匹配 1 首。现有「失败时保留」只处理 matches 数量为 0。[matching.rs L176](../crates/music-tag-core/src/matching.rs#L176)、[MainViewModel.cs L725](../apps/MusicTag.WinUI/MainViewModel.cs#L725)、[MainWindow.AgentReview.cs L254](../apps/MusicTag.WinUI/MainWindow.AgentReview.cs#L254) | 按路径区分失败、无候选、成功。全部失败保留旧预览，局部失败保留对应人工修改。有效匹配只数非空候选。 |
| U08 | P1 桌面实测 + 调用层 | 在真实窗口复核 4 秒 WAV，暂存人工歌词。移除 A 并改选 B，在 A 原路径放入 2 秒 WAV。提交原 `match apply --preview`，成功 1，磁盘回读新文件带上了旧歌词。匹配清单未核对被移除的路径和音频版本。[MainViewModel.cs L751](../apps/MusicTag.WinUI/MainViewModel.cs#L751)、[MainViewModel.cs L840](../apps/MusicTag.WinUI/MainViewModel.cs#L840)、[matching.rs L223](../crates/music-tag-core/src/matching.rs#L223)、[matching.rs L260](../crates/music-tag-core/src/matching.rs#L260) | 分离当前选区和持久匹配队列，明确列出本次目标。移除、改名、回收、替换时使受影响项失效或安全迁移，复核与提交比较同一文件版本。 |
| U09 | P1 代码 | 复核窗口执行 online_preview 展示结果，保存只发候选、路径和 reviewed_lyrics，Rust 再次组合、下载。缓存失效、来源排序或远端内容变化时，已查看的标签与封面可能变动。[MatchReviewViewModel.cs L55](../apps/MusicTag.WinUI/MatchReviewViewModel.cs#L55)、[MainViewModel.cs L762](../apps/MusicTag.WinUI/MainViewModel.cs#L762)、[matching.rs L285](../crates/music-tag-core/src/matching.rs#L285) | 提交已审核值及来源、配置版本。补空策略仍需核对最新本地内容，重新获取结果发生变化时显示差异。 |
| U10 | P2 调用层 | 将歌词写入方式选「两者」，有 1 项待输出。全选删除再重输，模式仍为写入但待输出降为 0。临时空文本永久取消了跟随导出。[MainViewModel.cs L178](../apps/MusicTag.WinUI/MainViewModel.cs#L178)、[MainViewModel.cs L654](../apps/MusicTag.WinUI/MainViewModel.cs#L654) | 用户显式改变写入方式或保存清空时再取消。对粘贴、删光后重输、撤销加入回归。 |
| U11 | P2 调用层 | 手动入口调用的 `SelectAsync` 路径中，A 被选中，输入只匹配 B 的筛选，保留 A 合理。随后清空选区，列表仍有 A、B，直到下一次重建。对照实测 Agent 的 `list clear` 会额外重新筛选，无此残留。[MainViewModel.cs L326](../apps/MusicTag.WinUI/MainViewModel.cs#L326)、[MainViewModel.cs L853](../apps/MusicTag.WinUI/MainViewModel.cs#L853)、[MainWindow.xaml.cs L146](../apps/MusicTag.WinUI/MainWindow.xaml.cs#L146) | 选区确认变化后重新过滤，保持防重入。测试反选、清空、全选以及过滤下移除。 |
| U12 | P2 实测及代码 | 伴奏判断在多选手动填入时将整组选中标题拼成一个字符串，一首含伴奏标记即可跳过整组歌词。自动匹配有 TITLE 且未选文件名搜索时又忽略文件名。实测 `foo (伴奏).wav` 内标题 foo，开启跳过，仍写入歌词。[MainViewModel.cs L597](../apps/MusicTag.WinUI/MainViewModel.cs#L597)、[matching.rs L273](../crates/music-tag-core/src/matching.rs#L273)、[online_application.rs L540](../crates/music-tag-core/src/online_application.rs#L540) | 逐文件判断标题、文件名和候选，搜索词偏好与歌词保护分开。明确显示每首被跳过的理由。 |
| U13 | P2 实测 | `match apply` 同一路径交两份不同人工歌词，两次均写入，汇总成功 2，最终只保留第二份。[matching.rs L254](../crates/music-tag-core/src/matching.rs#L254) | 变更前对规范化路径去重，冲突时整组退回核对。 |
| U14 | P2 代码 | 自动匹配评分未用时长，标题与艺术家完全相同而专辑完全不同也可得 0.95，超过 0.9 默认勾选线。多来源组合对发行版本有检查，自动勾选没有等价约束。[matching.rs L152](../crates/music-tag-core/src/matching.rs#L152)、[MainViewModel.cs L732](../apps/MusicTag.WinUI/MainViewModel.cs#L732)、[source_composition.rs L816](../crates/music-tag-core/src/source_composition.rs#L816) | 同名同人但专辑、版本、时长证据冲突，或前两名接近时只展示，不自动勾选。属于匹配策略建议。 |
| U15 | P2 实测 + 调用层 | 同样两位艺术家 `["Ana","Bob"]`，无选区，按 artist 搜 `Ana; Bob`。桌面模型命中 1，独立 `scan` 命中 0。单独搜每个人都能命中。桌面匹配显示字符串，核心逐值匹配，违背 C02 对同参数同结果的要求。[MainViewModel.cs L880](../apps/MusicTag.WinUI/MainViewModel.cs#L880)、[Models.cs L68](../apps/MusicTag.WinUI/Models.cs#L68)、[lib.rs L629](../crates/music-tag-core/src/lib.rs#L629) | 共享匹配规则，兼顾独立值和明确约定的拼接文本。统一处理连接符、大小写、日期和标题缺省。 |
| U16 | P2 调用层 | 音轨升序实际得到 `6、11、3/4、02/12、10/12、2/100、12/100`。对整个文本左补零，分母位数和是否含总数改变了顺序。碟号也用同一规则。[MainViewModel.cs L858](../apps/MusicTag.WinUI/MainViewModel.cs#L858) | 以斜杠前的轨道号或碟号按数字排序，分母及文件名用于稳定次序。明确缺失及非数字值的排序规则。 |


## 4　歌词、封面与格式

| 编号 | 级别与证据 | 复现、影响及位置 | 建议修改及验收 |
|---|---|---|---|
| M01 | P1 实测 | APE、WV、MPC 的测试文件用 `cover import` 提供的有效 PNG，或再转成 JPEG 写入，都报「封面重新读取校验失败」，原件哈希不变。TagLib 的 APE 图片属性未给 MIME，桥仅为 TAK 补全，核心严格对比 MIME。[bridge.cpp L279](../native/taglib-bridge/src/bridge.cpp#L279)、[files.rs L973](../crates/music-tag-core/src/files.rs#L973)、[batch_media.rs L299](../crates/music-tag-core/src/batch_media.rs#L299) | 对所有 APEv2 对应容器按载荷识别缺失 MIME，保留字节、类型、描述校验。补核心写入、批量提取、再次导入和撤销测试，避免放松校验。 |
| M02 | P2 实测 | WMA 的单标题、歌词和单封面可写。多个艺术家、专辑艺术家、流派、作曲、作词分别单独测均被拒，正背两张 PNG 也未通过。`online reference-set` 被 TagLib 拒绝，失败响应还包含本次请求的 reference，不能当成已保存。[online_application.rs L207](../crates/music-tag-core/src/online_application.rs#L207)、[files.rs L963](../crates/music-tag-core/src/files.rs#L963) | 在预览中按容器标记支持的字段与多值能力。失败时区分请求值和实际值，避免无提示地把多值展平。 |
| M03 | P2 实测 | 在项目 TAK 样本尾部加合法长度的 ID3v1 测试块。读取得到空标签，`tags clear` 返回 `tag_saved=true` 但旧块仍在。当前文档限定 APEv2，故为清空语义边界。[takfile.cpp L101](../native/taglib-bridge/src/takfile.cpp#L101)、[takfile.cpp L166](../native/taglib-bridge/src/takfile.cpp#L166) | 至少检测并提示保留的尾标签。若提供全清，须明确区分清 APEv2 与清所有识别出的标签，保留编码流。 |
| M04 | P1 实测 | 批量封面请求 JPEG、最大边 48。预览只显示「1 张」，改全局偏好为 PNG、最大边 32 后提交旧方案，成功写入 PNG 32×24。准备阶段和保存阶段用了两套策略。[batch_media.rs L313](../crates/music-tag-core/src/batch_media.rs#L313)、[files.rs L605](../crates/music-tag-core/src/files.rs#L605)、[covers.rs L121](../crates/music-tag-core/src/covers.rs#L121) | 预览就合并显式参数与全局限制，展示最终格式、尺寸、大小。改变影响输出的设置后要求重新预览，避免两次有损压缩。 |
| M05 | P2 实测 | 输入 PNG 数据、声明 image/jpeg，WAV 写入成功。批量提取得 `demo.jpg`，文件头实为 PNG。未触发重编码时直接保留输入对象。[covers.rs L130](../crates/music-tag-core/src/covers.rs#L130)、[batch_media.rs L299](../crates/music-tag-core/src/batch_media.rs#L299) | 用解码器识别的格式规范化 MIME，再按实际数据选后缀。覆盖来自 CLI、旧标签和在线数据的错标图片。 |
| M06 | P2 实测 | `cover resize` 接受最大边 -1、4294967312 和质量 -1、257，均成功。负数走默认，超大数窄化后再裁限。批量与桌面有不同校验。[lib.rs L493](../crates/music-tag-core/src/lib.rs#L493)、[covers.rs L53](../crates/music-tag-core/src/covers.rs#L53)、[batch_media.rs L65](../crates/music-tag-core/src/batch_media.rs#L65) | 在窄化前校验数值，参数缺省和非法分开处理。对单图、批量、Agent 使用相同规格。 |
| M07 | P2 代码 | 保存偏好允许不限或 100 MiB，直接导入和直接导出仍受 20 MiB 的上限约束。桌面普通导出对 GIF 回退为 .jpg，实际写出原始数据，导入过滤也少 GIF。[covers.rs L6](../crates/music-tag-core/src/covers.rs#L6)、[settings.rs L90](../crates/music-tag-core/src/settings.rs#L90)、[lib.rs L487](../crates/music-tag-core/src/lib.rs#L487)、[MainWindow.xaml.cs L344](../apps/MusicTag.WinUI/MainWindow.xaml.cs#L344)、[MainWindow.xaml.cs L400](../apps/MusicTag.WinUI/MainWindow.xaml.cs#L400) | 明示导入、解码、保存及导出各阶段上限，统一格式表。原图导出按真实格式处理，不能只改后缀。 |
| M08 | P3 代码 | 打开原始封面每次生成新临时文件，只在启动查看器返回 false 时删除。正常打开后未见回收机制。[MainWindow.OnlineExtras.cs L171](../apps/MusicTag.WinUI/MainWindow.OnlineExtras.cs#L171) | 使用应用专属临时目录，按使用期限清理自己的旧文件，兼顾外部查看器的打开时间。 |
| M09 | P1 实测 | 无 BOM 的 UTF-16LE 以换行加时间戳开头，自动导入成功但文本夹杂 NUL。Big5 导出的「天空」自动导入为其他字符，明确选择 Big5 正确。[lyrics.rs L300](../crates/music-tag-core/src/lyrics.rs#L300)、[lyrics.rs L354](../crates/music-tag-core/src/lyrics.rs#L354) | 自动识别先处理前导空白，解码后检测异常 NUL。无法可靠区分的传统编码提示人工复核。批量导入显示编码、可信度及可疑行。 |
| M10 | P2 实测 | `lyrics transform` 将全角 `[１２:３４.５６]` 静默改为 `[00:00.000]`，将 `[00:69.001]` 进位，时间轴接口则拒绝 69 秒。[lyrics.rs L404](../crates/music-tag-core/src/lyrics.rs#L404)、[lyrics.rs L538](../crates/music-tag-core/src/lyrics.rs#L538)、[lyrics_timeline.rs L229](../crates/music-tag-core/src/lyrics_timeline.rs#L229) | 合并、清洗、复核共用同一解析和错误策略。无效数字应保留或明确报错，不能改成零。 |
| M11 | P2 实测 | 同一行合并时，原词 offset=1000、时间 2 秒，译词无偏移、时间 1 秒，按播放器规则是同一时刻，输出却分成两行并共用原偏移。移除头标签也会直接移除 offset。[lyrics.rs L194](../crates/music-tag-core/src/lyrics.rs#L194)、[lyrics.rs L447](../crates/music-tag-core/src/lyrics.rs#L447)、[lyrics_timeline.rs L308](../crates/music-tag-core/src/lyrics_timeline.rs#L308) | 分别解析两份时间轴，换算至共同播放时间后再对齐。清头标签时明确是否把偏移吸收到时间戳中。 |
| M12 | P2 实测 | 「译文错开」以原词物理顺序处理多时间戳。第一行 1 秒和 5 秒、下一行 3 秒，输出出现 5 秒原文在前、2.990 秒译文在后，5 秒对应译文被安排到原文之前。[lyrics.rs L230](../crates/music-tag-core/src/lyrics.rs#L230)、[lyrics.rs L249](../crates/music-tag-core/src/lyrics.rs#L249) | 展开后按有效时间稳定排序、合并同刻行，再计算下一句前的时间。测试多时间戳、同刻双语和少于 10 ms 的间隔。 |
| M13 | P2 代码 | 查找只返回前 10000 处。界面显示加号，但下一处在已有数组里循环，后续命中没有继续检索入口。[lyrics.rs L490](../crates/music-tag-core/src/lyrics.rs#L490)、[MainWindow.xaml.cs L519](../apps/MusicTag.WinUI/MainWindow.xaml.cs#L519)、[MainWindow.xaml.cs L535](../apps/MusicTag.WinUI/MainWindow.xaml.cs#L535) | 支持从字符位置继续查找，或至少明确说明截断边界，避免用户误以为全文均已复核。 |
| M14 | P2 实测 | M4A、音频 MP4 上写 TRACKNUMBER 的 `03/12`、`03` 被拒，`3/12`、`3` 成功。M4A 的 DISCNUMBER 也有同样边界。独立查看 `trkn` 为数字对。核心用用户输入的原始字符串比较，不能保留的前导零会阻断整次标签提交。[files.rs L963](../crates/music-tag-core/src/files.rs#L963)、[bridge.cpp L337](../native/taglib-bridge/src/bridge.cpp#L337) | 预览时明确数值容器无法保留补零文本，提示改成规范值并确认，再进行语义和回读校验。保留文件名模板的补零能力。 |
| M15 | P1 实测 | **TAK 的有效 APEv2 会被误认成 ID3v1。** 用 52、53、54 个 ASCII 字符作唯一标题，标签块共 130、131、132 字节，读回标题长度是 52、0、54。131 字节处，头标记 `APETAGEX` 的 `TAG` 恰落在文件末尾前 128 字节，解析提前截掉尾部。已带该合法标签的文件再补 ARTIST 可成功，Riffden 只见新艺人，Mutagen 只见旧标题。无标签 TAK 直接写这个长度时被校验拒绝，原件未变。[takfile.cpp L101](../native/taglib-bridge/src/takfile.cpp#L101)、[takfile.cpp L174](../native/taglib-bridge/src/takfile.cpp#L174) | 优先验证完整文件末尾的 APEv2 页脚、长度和头，确认无有效尾部后再单独检测旧格式。对歧义布局禁止静默写入。加入 130–132 字节、真实 ID3v1 尾块和双标签回归。 |
| M16 | P1 实测 | **改 MP3 流派可能清除未选的旧字段。** 构造 ID3v2 只有标题，ID3v1 另有艺人、专辑、年份和备注。仅写 `GENRE=folk` 或改标题返回成功、无警告，直接检查末尾 128 字节，四项都被清空。v2.3、v2.4 均复现，有备份时可撤销。当前比较只看优先标签映射。[bridge.cpp L337](../native/taglib-bridge/src/bridge.cpp#L337)、[bridge.cpp L363](../native/taglib-bridge/src/bridge.cpp#L363)、[files.rs L927](../crates/music-tag-core/src/files.rs#L927) | 分标签族读取和核对未编辑的数据。默认保留各自未修改字段，明确让用户选择同步或移除旧层。测试旧层独有数据、双层冲突和无旧层文件。 |
| M17 | P1 实测 | MP3 有英文和中文两个无描述 USLT 歌词帧。仅改标题成功，两个 USLT 变为一个 TXXX:LYRICS，原语言标记丢失，按 USLT 读取的程序找不到歌词。两个 COMM 备注也有同样问题。v2.3 与 v2.4 均复现，单帧对照保留。程序自身回读的值数组一样。[bridge.cpp L272](../native/taglib-bridge/src/bridge.cpp#L272)、[bridge.cpp L337](../native/taglib-bridge/src/bridge.cpp#L337)、[files.rs L927](../crates/music-tag-core/src/files.rs#L927) | 对未编辑帧保留帧种类、语言、描述和重复关系，必要时直接做帧级局部更新。加入独立解析器校验，不能只对比合并后的文本。 |
| M18 | P2 实测 | MP3 同时有 ID3v2 和 APEv2 且两个 TITLE 不同。仅清 TITLE 返回成功，Riffden 回读无标题，独立读取 APEv2 仍见旧值。改标题也只改主层。全清另有专门处理，实测会清掉两层。[bridge.cpp L316](../native/taglib-bridge/src/bridge.cpp#L316)、[bridge.cpp L337](../native/taglib-bridge/src/bridge.cpp#L337)、[files.rs L963](../crates/music-tag-core/src/files.rs#L963) | 明确单字段修改的范围，预览提示次要标签里是否仍有冲突值。提供按字段同步或仅编辑主要标签的选择，不应顺带删除其他私有字段。 |

### Windows 实际发行包的格式矩阵

每种后缀分别执行 6 次独立写入。综合组含标题、双艺术家、专辑、年份、音轨、碟号、流派、备注、专辑艺术家、作曲、作词和多行歌词。另外 5 组分别验证歌词、双艺术家、公开曲目 ID 字段、单张正面 PNG、标题。每次实际写入后用操作 ID 撤销并核对整文件 SHA-256，失败也检查原件。**114 组中 108 组成功，6 组被拒绝，未见失败后原件改变。** 只代表这些样本与取值组合。

| 后缀 | 综合组 | 歌词 | 双艺术家 | 来源 ID | PNG | 标题 |
|---|---|---|---|---|---|---|
| MP3、AAC、FLAC、OGG、OPUS、M4A、MP4、DSF、DFF、TTA、AIFF、AIF、AIFC、WAV、TAK | 通过 | 通过 | 通过 | 通过 | 通过 | 通过 |
| APE、WV、MPC | 通过 | 通过 | 通过 | 通过 | 拒绝 | 通过 |
| WMA | 拒绝 | 通过 | 拒绝 | 拒绝 | 通过 | 通过 |

样本来自项目 TAK 夹具及本机缓存 TagLib 2.3.2 的 tests/data。MP4 使用音频 M4A 副本改后缀，仅验证 MP4 音频路径。AIF 和 AIFC 使用独立的 noise.aif 和 alaw.aifc。没有用这张表推断视频轨、所有壳格式变体、播放器解码或任意封面组合都受支持。项目原有 [原生往返测试](../crates/music-tag-taglib/tests/native_roundtrip.rs#L387) 校验层次不同，能写进底层桥仍可能被核心的回读校验拒绝。
### 扩展用例与结果解释

同一组 19 个后缀又各测 7 组。日期精确到日，音轨和碟号分别给 `03/12`、`01/02`，艺术家及标题含斜线，中日文与表情标题含尾空格且备注跨行，正背两张 PNG 有描述和无描述各一次，最后一组同时测试多值专辑艺术家、流派、作曲与作词。

| 结果 | 组数 | 适用范围 |
|---|---|---|
| 写入成功且撤销后整文件哈希一致 | 121 | 包括全部样本的日期和斜线组 |
| 数字字段校验拒绝 | 2 | M4A、音频 MP4，见 M14 |
| 双封面校验拒绝 | 8 | APE、WV、MPC、WMA，各两种描述设置，见 M01、M02 |
| 多值组拒绝 | 1 | WMA 首先在专辑艺术家处拒绝，见 M02 |
| 标题和备注组合拒绝 | 1 | TAK 触发 131 字节标签边界，见 M15 |

现有 Windows 发行包两轮共 **247 组，229 组成功，18 组安全拒绝**。所有拒绝组的原文件哈希均保持不变。新编译的 Windows 包另跑了基础 114 组，结果相同，未重复计数。这里的成功指程序完成保存及撤销检查。M15–M18 另用结构化样本、原始字节和独立解析器核查，显示仅依赖程序自读无法发现多标签层之间的差异。


## 5　设置、在线来源和自动化接口

| 编号 | 级别与证据 | 复现、影响及位置 | 建议修改及验收 |
|---|---|---|---|
| S01 | P1 实测 | 先主动保存搜索上限 15、启动检查 false、艺术家连接符分号加空格、保留时间 false。首次导入旧配置后分别变成 9、true、` & `、true。首次导入拿值与默认值比，补迁才看键是否已保存，与统一验收中「显式默认值仍优先」有出入。[migration.rs L215](../crates/music-tag-core/src/migration.rs#L215)、[migration.rs L450](../crates/music-tag-core/src/migration.rs#L450)、[migration.rs L571](../crates/music-tag-core/src/migration.rs#L571) | 记录哪些键是用户明确改过的，首次导入和补迁复用同一优先级。只判断配置文件里是否存在也不够，因为保存会写回全量默认值。 |
| S02 | P1 实测及调用层 | 旧版启用翻译且格式为 2，顶层成功迁成 delayed_translation，在线资料和自动匹配各自的模式仍为 original。Load 先设旧值，又被内层默认覆盖。设置窗口的「默认在线歌词形式」也只更新顶层。[migration.rs L401](../crates/music-tag-core/src/migration.rs#L401)、[MainViewModel.cs L1017](../apps/MusicTag.WinUI/MainViewModel.cs#L1017)、[OnlineApplicationOptions.cs L79](../apps/MusicTag.WinUI/OnlineApplicationOptions.cs#L79)、[MainWindow.xaml.cs L1054](../apps/MusicTag.WinUI/MainWindow.xaml.cs#L1054) | 明确全局默认与显式覆盖的继承关系。验证迁移后的实际在线预览及匹配请求，不能只核对顶层设置文件。 |
| S03 | P1 实测 | 保存 `online_application_options` 为仅写歌词、同一行合并。独立 `online preview` 不传策略时还给出标题、艺人、专辑并只给原词。传显式选项才正确。独立匹配应用另有读取 auto_match_options 的路径。[lib.rs L445](../crates/music-tag-core/src/lib.rs#L445)、[online_application.rs L377](../crates/music-tag-core/src/online_application.rs#L377)、[online_application.rs L461](../crates/music-tag-core/src/online_application.rs#L461) | 对各入口先载入对应偏好，再叠加显式参数。校验桌面和两端 CLI 同候选、同配置下的变更集合。 |
| S04 | P1 实测及调用层 | `settings set` 接受列宽字符串、负时长、非布尔 backup_enabled 和非数组 providers。列宽传 `{"name":"str"}` 时初始化抛 JsonException，界面模型报错，可能只加载到部分设置。[settings.rs L70](../crates/music-tag-core/src/settings.rs#L70)、[MainViewModel.cs L1024](../apps/MusicTag.WinUI/MainViewModel.cs#L1024) | 为已知键定义类型、范围及合法枚举，错误定位到具体键。加载旧的坏字段时单项降级且保留原文件。 |
| S05 | P1 代码 | 设置窗口先把备份开关、语言等写进 ViewModel，再校验国家代码。无效时用户取消，内存值没有回滚。之后搜索、预览及关闭会自动保存这些值。[MainWindow.xaml.cs L1034](../apps/MusicTag.WinUI/MainWindow.xaml.cs#L1034)、[MainWindow.xaml.cs L1060](../apps/MusicTag.WinUI/MainWindow.xaml.cs#L1060)、[MainWindow.xaml.cs L1101](../apps/MusicTag.WinUI/MainWindow.xaml.cs#L1101)、[MainViewModel.cs L720](../apps/MusicTag.WinUI/MainViewModel.cs#L720) | 用独立设置草稿，全部校验及落盘成功后发布。测试「关备份、输错国家、取消、重开」仍保留原备份策略。 |
| S06 | P2 调用层及代码 | 已设置的 `combine_sources=true` 在一次桌面加载并保存后从嵌套对象消失。桌面写回整份缓存配置，还会冲掉桌面运行期间其他进程已提交的新设置。[OnlineApplicationOptions.cs L67](../apps/MusicTag.WinUI/OnlineApplicationOptions.cs#L67)、[MainViewModel.cs L1057](../apps/MusicTag.WinUI/MainViewModel.cs#L1057)、[settings.rs L74](../crates/music-tag-core/src/settings.rs#L74) | 保留未知嵌套键，只提交用户变动的字段。多进程并发时读取最新设置并检测同键冲突。 |
| S07 | P2 实测 | 只有损坏 XML 的旧目录，迁移结果 `settings_imported=0`、`history_imported=0`，警告说明解析失败但 CLI 仍成功退出。空目录也报成功。[migration.rs L32](../crates/music-tag-core/src/migration.rs#L32)、[migration.rs L98](../crates/music-tag-core/src/migration.rs#L98)、[outcome.rs L55](../crates/music-tag-core/src/cli/outcome.rs#L55) | 区分无来源、解析失败、部分迁移及已迁移无变更。失败与部分成功提供可供自动化判断的状态。 |
| S08 | P2 实测 | 真实桌面 `list columns` 返回 23 列，`schema list columns` 和 `schema list sort` 仍只列 14 个值。`cover resize`、`editor cover` 的可选值漏 auto。`lyrics find` 未声明 truncated，`editor save` 未改动时实际只返回 unchanged。同一候选省略专辑，桌面 `review open` 接受并用空串补齐，显式 `match apply` 则提示缺 `album`。[MainWindow.AgentReview.cs L422](../apps/MusicTag.WinUI/MainWindow.AgentReview.cs#L422)、[lib.rs L86](../crates/music-tag-providers/src/lib.rs#L86)、[commands.rs L572](../crates/music-tag-core/src/cli/catalog/commands.rs#L572)、[commands.rs L635](../crates/music-tag-core/src/cli/catalog/commands.rs#L635)、[commands.rs L682](../crates/music-tag-core/src/cli/catalog/commands.rs#L682)、[FileColumnWindows.cs L11](../apps/MusicTag.WinUI/FileColumnWindows.cs#L11) | 共享列定义和枚举，按平台做 schema 到真实请求、响应的契约测试，包括无改动、部分失败与取消。 |
| S09 | P1 实测 | `tags clear` 的输入 JSON 使用 `fields:["COMMENT"]` 或 `updates:{}`，实际删除全部标签。前者是错误的参数名，后者是空选择，但命令均未拒绝。schema 将 clear 标为布尔，单独传 `--clear` 实际要求一个键。[catalog.rs L592](../crates/music-tag-core/src/cli/catalog.rs#L592)、[catalog.rs L671](../crates/music-tag-core/src/cli/catalog.rs#L671)、[catalog.rs L773](../crates/music-tag-core/src/cli/catalog.rs#L773)、[commands.rs L188](../crates/music-tag-core/src/cli/catalog/commands.rs#L188) | 显式传入空选择、未知选择字段和冲突参数均应报参数错。保留文档中的无选择全清行为时，应提供清晰的脚本专用显式全清参数。 |
| S10 | P2 代码 | 桌面管道连接有重试，发送后同步读取响应没有总超时，外层每 100 ms 等待，Ctrl+C 又同步发送取消。桌面卡住且不关闭管道时调用方可能一直等。[desktop.rs L139](../crates/music-tag-core/src/cli/desktop.rs#L139)、[desktop.rs L187](../crates/music-tag-core/src/cli/desktop.rs#L187)、[AgentPipe.cs L75](../apps/MusicTag.WinUI/AgentPipe.cs#L75) | 为无进展及取消回执设可配置超时。已发送写请求后保留 outcome_unknown，禁止自动重放。 |
| S11 | P2 代码 | 设置界面显示 10 个应用字段，独立来源优先级界面只列标题、艺术家、专辑、日期、音轨、歌词、封面。核心还支持碟号、流派、备注。[SourceCompositionWindow.cs L91](../apps/MusicTag.WinUI/SourceCompositionWindow.cs#L91)、[source_composition.rs L17](../crates/music-tag-core/src/source_composition.rs#L17) | 若目标是桌面与核心等价，补这 3 项。README 当前只承诺 7 项独立排序，属于功能范围差异。 |
| S12 | P2 代码 | 封面「按专辑/艺术家」先取有限的歌曲搜索结果，再按字段子串过滤，去重键还带来源。未进入歌曲前 N 条的专辑封面无法出现。[online_application.rs L97](../crates/music-tag-core/src/online_application.rs#L97)、[online_application.rs L114](../crates/music-tag-core/src/online_application.rs#L114) | 清楚标注基于歌曲结果的筛选。对支持的服务接入直接专辑或艺人检索，补搜索截断后的召回测试。 |
| S13 | P2 代码 | `track_reference` 只支持独立字段。已有无效或多个关联值时，读取在打开弹窗之前失败，界面里原本可用的清除操作也到不了。[online_application.rs L159](../crates/music-tag-core/src/online_application.rs#L159)、[MainWindow.OnlineExtras.cs L189](../apps/MusicTag.WinUI/MainWindow.OnlineExtras.cs#L189) | 让错误关联可见、可选择清理或重建，不自动删除用户备注。 |
| S14 | P2 实测及代码 | 设置限 FLAC、至少 75 秒，独立 `scan` 仍纳入 1 秒 WAV。它会读取视频过滤开关，但不会套用桌面设置中的后缀范围与最短时长。桌面 `list import` 和从 Agent 普通 scan 合并的路径也不同。[lib.rs L254](../crates/music-tag-core/src/lib.rs#L254)、[MainViewModel.cs L277](../apps/MusicTag.WinUI/MainViewModel.cs#L277)、[MainViewModel.AgentEditor.cs L158](../apps/MusicTag.WinUI/MainViewModel.AgentEditor.cs#L158) | 让调用者明确选择使用桌面偏好或原始扫描，返回分项排除计数。旧差异清单已说明此限制。 |
| S15 | P2 实测 | 仅用临时假值验证 Last.fm 设置。设置文件保存明文，`settings get` 脱敏，兼容 JSON 入口 `settings_get` 却原样返回假值。复制整个已用过的便携目录或附上原始诊断输出时可能将凭据一起带出。[MainViewModel.cs L1073](../apps/MusicTag.WinUI/MainViewModel.cs#L1073)、[settings.rs L154](../crates/music-tag-core/src/settings.rs#L154)、[outcome.rs L130](../crates/music-tag-core/src/cli/outcome.rs#L130)、[main.rs L47](../crates/music-tag-core/src/main.rs#L47) | 发布时只从干净暂存目录打包。除用户明确取回外，所有对外设置查询一致脱敏，支持用户级凭据存储。未读取个人密钥。 |
| S16 | P3 代码 | 本地 headless 任务按 ID 建目录并写 stopped/closed 标记，正常结束后没有保留期清理。桌面进程内也长期保存已处理请求 ID。[local.rs L80](../crates/music-tag-core/src/cli/local.rs#L80)、[MainWindow.Agent.cs L198](../apps/MusicTag.WinUI/MainWindow.Agent.cs#L198) | 约定终态记录保留期，过期 ID 继续拒绝执行，限制长会话的内存和小文件增长。 |
| S17 | P2 实测 | 在旧版三个来源列表中给同一平台分别设为组合资料停用且上限 2、歌词启用上限 9、封面启用上限 5。迁移结果是该平台全局上限 2，无警告。排序跳过了已停用项，提取上限没有跳过，冲突取第一个。[migration.rs L612](../crates/music-tag-core/src/migration.rs#L612)、[migration.rs L644](../crates/music-tag-core/src/migration.rs#L644)、[migration.rs L664](../crates/music-tag-core/src/migration.rs#L664)、[migration.rs L749](../crates/music-tag-core/src/migration.rs#L749) | 忽略停用项的限制，多个启用值冲突时列出选择或迁移规则。若保留按平台单一上限，提示旧的按用途差异。 |
| S18 | P2 实测 | 对已恢复的操作再次执行 `batch undo`，退出 0，明细有 1 个 `skipped`，summary 各值却全为 0。取消时则用 `unreported` 汇总。在三首真实桌面测试中，第二首已开始处理并在替换前中止，第三首尚未开始，二者都归入未报告。旧 CLI 规划希望分项统计。[batch_undo.rs L94](../crates/music-tag-core/src/files/batch_undo.rs#L94)、[outcome.rs L97](../crates/music-tag-core/src/cli/outcome.rs#L97) | 增加跳过原因和取消阶段。让每个输入最终恰好属于一种结局，汇总与逐项明细相符。与 F11 共用计数逻辑。 |


### 在线实测的边界

使用全新数据目录，默认每源 4 条、iTunes 2 条，分别调用项目 CLI 的元数据搜索。未发送用户文件，未请求音频、歌词或个人账号内容。

| 来源 | 第一次查询「晴天 周杰伦」 | 第二次查询「Mozart」 |
|---|---|---|
| 网易云、酷我 | 各 4 条 | 各 4 条 |
| iTunes | 1 条 | 2 条 |
| MusicBrainz | 4 条 | HTTP 503 |
| QQ 音乐 | 2001 | 2001 |
| 酷狗 | 无法连接 | 无法连接 |
| VGMdb | 超时 | 超时 |
| Last.fm | 未配置 Key，客户端提示 | 同左 |

两次整体均为 partial。手动 `update check` 返回无法连接 GitHub。这里记录的是该次环境中的实际结果，不能据此认定服务永久失效或更新逻辑未实现。建议将固定响应回归、在线可达性和业务字段完整性分开统计，避免把未返回数据的来源视为可用。

## 6　工程交付、性能和维护

| 编号 | 级别与证据 | 复现、影响及位置 | 建议修改及验收 |
|---|---|---|---|
| D01 | P1 实测 | `git ls-files` 只有 README.md。`git show HEAD:README.md` 仅两行。`git status --short` 显示项目主体及忽略规则都未跟踪。`testfile/` 的四个个人样本共 251,361,868 字节也未被[忽略规则](../.gitignore)排除。 | 先独立备份工作区，再排除私人音频、用户数据和生成物，按清单纳入源码、资源、依赖锁、夹具及脚本。避免直接全量暂存。用一份全新检出执行两平台构建。 |
| D02 | P1 实测及代码 | Windows 默认发布路径和正在使用的便携目录相同。实测本机该目录已有设置、数据库、备份、缓存、日志。构建复制到目标，不隔离旧文件。[README](../README.md) 又提示发布整个便携目录。若照此打包，会夹带用户数据。未发现已经对外发布这些数据的证据。[build.ps1 L13](../scripts/build.ps1#L13)、[build.ps1 L44](../scripts/build.ps1#L44) | 构建到空的专用暂存目录，按允许清单打包并验证。升级已有安装时另走保留数据的流程。**不要清空正在使用的目录**。 |
| D03 | P2 实测 | 现有 WinUI 可执行文件属性的文件版本为 `1.0.0.0`，产品版本为 `1.0.0+48166d9…`。Rust 核心、更新比较和 manifest 为 2.0.0。错误报告可能混淆两个版本。[Cargo.toml](../Cargo.toml#L6)、[app.manifest L3](../apps/MusicTag.WinUI/app.manifest#L3)、[MusicTag.WinUI.csproj L2](../apps/MusicTag.WinUI/MusicTag.WinUI.csproj#L2)、[lib.rs L381](../crates/music-tag-core/src/lib.rs#L381) | 发布时从同一版本源生成程序集、清单、核心和压缩包版本，再核对可执行文件属性、更新比较值与来源提交。 |
| D04 | P2 代码与字典比对 | 从 XAML 与 C# 常用本地化调用、状态和错误字面量提取 425 个不同的中文候选键，66 个不在 591 项英文表中。例「批量操作历史」「撤销所选操作」「旁挂目录」。英文模式下这些键直接回显中文，繁体转换也以英文键存在为前提。数量是静态筛查结果，不能等同于 66 个独立界面故障。[L10n.cs L17](../apps/MusicTag.WinUI/L10n.cs#L17)、[MainWindow.BatchOperations.cs L24](../apps/MusicTag.WinUI/MainWindow.BatchOperations.cs#L24)、[MainViewModel.cs L724](../apps/MusicTag.WinUI/MainViewModel.cs#L724) | 建立界面键检查并补译。运行时切换语言，覆盖批处理、错误状态和新增工具窗口，保留用户标签原文。 |
| D05 | P2 调用层 | 封面逐字节写入十进制 JSON 数组，跨 C ABI 还开启缩进。用生产 Picture 转换器和相同选项把 1 MiB 的 0–255 循环数据放入单图 save 请求，得到 16,326,932 字节，关缩进后 3,743,895 字节。尚未计入托管字符串、解析树与原生内存。[Models.cs L221](../apps/MusicTag.WinUI/Models.cs#L221)、[CoreClient.cs L34](../apps/MusicTag.WinUI/CoreClient.cs#L34)、[CoreClient.cs L125](../apps/MusicTag.WinUI/CoreClient.cs#L125) | 先关闭传输缩进，再统一二进制传输方式或用缓存引用。压测多图和大图时记录峰值内存、耗时及取消响应，检查回读保持一致。 |
| D06 | P2 文档比对 | [迁移表](../apps/MusicTag.WinUI/MIGRATION_STATUS.md#L12) 仍写 14 类列、18 个后缀和不读原始标签字节。当前为 23 列、19 后缀，已有 MP3 原始字节路径。[旧测试报告](../TESTING.md#L88) 还写 TAK 不支持，README 仍引导读它。旧差异清单已经说明是改动前基线，不计为错误。[MainWindow.xaml.cs L83](../apps/MusicTag.WinUI/MainWindow.xaml.cs#L83)、[files.rs L20](../crates/music-tag-core/src/files.rs#L20) | 给历史报告加日期和当前验收链接。由同一数据源生成格式、字段和命令能力表，避免入口互相矛盾。 |
| D07 | P3 文件比对 | Linux 打包了 TagLib 的 utfcpp 说明，Windows 只复制 TagLib、zlib 和 OpenCC 目录。两份构建的第三方说明清单不一致。[linux.Dockerfile L55](../scripts/linux.Dockerfile#L55)、[build.ps1 L86](../scripts/build.ps1#L86) | 生成统一依赖及随包说明清单，逐平台核对实际使用的组件。此项仅是交付清单差异。 |
| D08 | P3 工程检查 | 本地已有较好的分层测试，但当前目录未见随项目交付的 CI 配置。`cargo clippy --workspace --all-targets` 汇总去重后约 40 条提示，主要集中在 core。提示不计入功能失败。现有成功用例也没有覆盖本报告的多条连续操作和失败恢复。 | 先加入文件保护与旧配置回归，再用干净工作区做 Windows 和 Linux 构建、包内容检查与断网测试。把在线服务检查拆开，逐次消化有明确价值的告警。 |
| D09 | P2 调用层 | 10,000 条模拟歌曲，修改一个筛选字符且全命中时，每次触发 10,001 次集合变更，5 次耗时 21–55 ms，当前线程分配约 3.9 MB/次。无命中一次约 95 ms、25.8 MB。未计 WinUI 控件渲染。恢复大量选区还逐行线性查找。[MainViewModel.cs L853](../apps/MusicTag.WinUI/MainViewModel.cs#L853)、[MainWindow.xaml.cs L182](../apps/MusicTag.WinUI/MainWindow.xaml.cs#L182) | 给筛选输入加短防抖，复用字段和排序结果，集合只更新差异或批量替换。建立路径索引，测一万条真实界面的输入延迟和内存峰值。 |
| D10 | P3 代码 | 在复核窗口手工编辑一处歌词，同时通知 CurrentLyrics、Dirty。两个分支各重建全部标签对照控件一次。[MatchReviewModels.cs L130](../apps/MusicTag.WinUI/MatchReviewModels.cs#L130)、[MatchReviewWindow.xaml.cs L321](../apps/MusicTag.WinUI/MatchReviewWindow.xaml.cs#L321)、[MatchReviewWindow.xaml.cs L350](../apps/MusicTag.WinUI/MatchReviewWindow.xaml.cs#L350) | 稳定绑定已创建的对照行，只更新发生变化的歌词、颜色和按钮。用长歌词和多字段测量每次输入产生的控件数量。 |
| D11 | P2 实测 | 临时数据库在 WAL 下持有 `BEGIN IMMEDIATE`。另一普通 SQL 读取成功，而新 CLI 进程的 info、scan、tags read、tags history 全部等待。0.9 秒后释放即全部成功，持续持锁则读标签约 10.9 秒后失败。启动及每次连接都尝试迁移和取得写锁。[lib.rs L101](../crates/music-tag-core/src/lib.rs#L101)、[store.rs L30](../crates/music-tag-core/src/store.rs#L30)、[store.rs L53](../crates/music-tag-core/src/store.rs#L53) | 将必要的建库升级与正常连接分开，已是当前版本时走只读检查。给锁等待和数据库不存在提供明确诊断，覆盖并发写入时的只读指令。 |
| D12 | P3 代码 | 标签桥在读取和写入入口重复调用 Api::load，逐次解析动态库符号。[native.rs L79](../crates/music-tag-taglib/src/native.rs#L79)、[native.rs L245](../crates/music-tag-taglib/src/native.rs#L245)、[native.rs L326](../crates/music-tag-taglib/src/native.rs#L326) | 在确认路径和 ABI 后按进程或库路径复用接口。先量化大目录扫描和多次回读的开销，再决定是否值得缓存。未测得具体提速比例。 |
| D13 | P3 代码 | 同一来源、曲目或封面并发访问时，缓存未命中后各自发请求，没有合并正在执行的相同请求。通用结果缓存有 8 MiB 限制，封面缓存有 32 MiB 限制，另一个 JSON 缓存只限制 32 项。[lib.rs L476](../crates/music-tag-providers/src/lib.rs#L476)、[lib.rs L898](../crates/music-tag-providers/src/lib.rs#L898)、[lib.rs L1154](../crates/music-tag-providers/src/lib.rs#L1154)、[response_cache.rs L61](../crates/music-tag-providers/src/response_cache.rs#L61) | 相同键共享正在执行的获取，保持取消、限流和失败重试互不干扰。为 JSON 缓存加字节预算，记录批量同专辑时请求数和峰值内存。 |


## 7　原计划完成情况及偏离

### 更早的重构约定与后续变更

| 约定 | 复核结论 |
|---|---|
| Rust 负责业务，C# 与 XAML 负责 WinUI 3 | 技术栈已采用。[CoreClient.cs L26](../apps/MusicTag.WinUI/CoreClient.cs#L26) 通过 `mt_execute`、`mt_free` 调用 Rust，核心使用 TagLib 和 SQLite。**业务边界有偏移。** 桌面仍独立决定字段如何拆分、筛选如何匹配、何时跳过伴奏和按什么顺序重试，导致 U01、U03、U12、U15、S03 这类跨入口差异。建议把会改变待写值或目标的规则统一交给 Rust，界面只留交互状态和显示。 |
| 使用程序目录保存数据，品牌改为 Riffden | 默认从启动程序位置确定根目录，独立 CLI 可显式指定。主界面已用 Riffden 名称和图标。程序文件、设置、数据库和 `info.name` 仍沿用 MusicTag，可兼容原安装。要区分面向用户的产品名和内部标识。见 [lib.rs L86](../crates/music-tag-core/src/lib.rs#L86)、[lib.rs L251](../crates/music-tag-core/src/lib.rs#L251)、[MainWindow.xaml L35](../apps/MusicTag.WinUI/MainWindow.xaml#L35)。 |
| 右侧编辑区合并，拖入单文件不重新扫描整库 | 右侧已有统一滚动区，见 [MainWindow.xaml L131](../apps/MusicTag.WinUI/MainWindow.xaml#L131)。[导入调用层回归](../tests/MusicTag.ImportRegression/Program.cs#L117) 已验证单文件只传本次路径、非递归、保留编辑。选择器有按屏幕可用区和 DPI 限制大小的逻辑，见 [NativePickers.cs L273](../apps/MusicTag.WinUI/NativePickers.cs#L273)。实际弹窗观感仍留给人工核对。 |
| 在线资料与自动匹配各有字段偏好，仅自动匹配显示网络并发 | 两处复用相同的 10 字段设置控件，分别保存。只有自动匹配显示网络并发设置，与后续确认一致。见 [OnlineApplicationOptions.cs L34](../apps/MusicTag.WinUI/OnlineApplicationOptions.cs#L34)、[MainWindow.xaml.cs L630](../apps/MusicTag.WinUI/MainWindow.xaml.cs#L630)、[MainWindow.xaml.cs L777](../apps/MusicTag.WinUI/MainWindow.xaml.cs#L777)。S11 的按来源排序是另一套功能，不能据此认定普通字段少了三项。 |
| 右键或按钮复核，播放器中支持本地原歌词及其他来源 | 两种入口都已绑定，见 [MatchReviewEntryPoints.cs L40](../apps/MusicTag.WinUI/MatchReviewEntryPoints.cs#L40)。复核组合原有和候选字段，加入本地、主候选和替代候选，见 [MatchReviewViewModel.cs L75](../apps/MusicTag.WinUI/MatchReviewViewModel.cs#L75)、[MatchReviewViewModel.cs L95](../apps/MusicTag.WinUI/MatchReviewViewModel.cs#L95)。真实桌面以固定候选测了非连续片段替换和暂存，媒体播放以静音文件验证。复核后的有效性问题见 U07–U09。 |


### 按正式承诺复核

**范围已基本落地，建议重新打开文件保护、跨端一致性和格式可靠性验收。** 已通过的记录能证明当时所列场景成功。本次改变输入、执行顺序或外部状态后，下列条件还没有稳定满足。阶段序号来自计划，未用最终源码倒推开发过程或交付时间。

| 阶段及编号 | 已核实 | 未完成、偏离或需要重新验收的部分 |
|---|---|---|
| 第一阶段 A01、B01–B06 | Rust 批次记录、成功项撤销、逐曲歌词及封面处理已接通。共同脚本覆盖占位冲突、局部恢复和重试。 | 计划明确保留防覆盖和只读保护。直接导出与自动输出未共用保护，空 LRC 可清空内嵌歌词。改名和标签撤销交叉时会卡住。见 F01–F07、F14、R10。专用批量导出 B04 仍有防覆盖。 |
| 第二阶段 C01–C06 | 九列、统计、指定字段筛选、选区重读、已有值菜单和历史差异入口都在。 | C02 对同一组合艺术家关键词，桌面与独立扫描命中不一致。C05 选择含分号的旧值可能拆分。C06 能与当前值比较，但 [Models.cs L143](../apps/MusicTag.WinUI/Models.cs#L143) 的历史对象未接收可撤销状态和操作状态，当前窗口难以核对每条历史对应的可用备份。具体备份对应仍待补验。 |
| 第三阶段 B07、C13–C16 | 文件参数传递、单实例、模板、同名编号和旁挂开关已接通。 | C14 明确要求重启恢复当前工作页，现有提取工具用复选框保留上次预览的模式，单个输入框不能分别恢复两套表达式。C13、C15 的最终目的地、扩展名及旁挂清单未稳定绑定，见 R03、R05–R09、R13。 |
| 第四阶段 A04–A05、C07–C12 | 全局和分源条数、公开曲目 ID、逐处替换、清理与转换、封面检索已有入口。 | A05 允许公开 ID，属于获准的替代。C08 存在成功导入乱码，C09 设置和合并时间轴有偏差，C10 显式要求可能被预览后的偏好覆盖。C11 的专辑和艺人搜索依赖歌曲结果，需明确范围。实网可达性见第 5 节。 |
| 第五阶段 A02–A03、A06–A08 | 有 MP3 原始字节读取、标准 TAK 读写、设置迁移和窗口、更新逻辑。 | **A03 是计划明确的整版发布条件。本次发现两端同样漏读有效 TAK 标签，建议重新判为未通过。** A06 在歌词、归档等合并文本中不一致。旧设置优先级与实际使用不一致。A02 原计划允许按样本限制 MP3 字段范围，未覆盖所有格式只列为能力边界。 |

### CLI 独立规划

| 计划要求 | 复核情况 |
|---|---|
| 可发现、兼容旧入口、桌面优先、可指定独立模式 | Windows 当前目录能映射规划的 39 个业务操作，查询 schema 不创建数据目录。共同命令总数 100，Windows 目录未逐项给出 `available` 字段，按随包脚本默认计 100。Linux 显式标为可用 52。共同目录包含桌面与平台专用命令，不能用 52 除以 100 推断 Linux 业务完成率。 |
| 逐文件结果、退出码与磁盘一致 | 主流程可用，F10、F11、S07、S08、S09、S18 说明输出失败、无改动、错误参数、重复撤销时仍会误导调用者。S15 是新旧入口返回内容不一致。 |
| 现有 UI 联动与接管草稿 | 真实会话验证了手工草稿保留、合并、先保存、丢弃四种策略，检查暂存前后磁盘。验证了恢复复核、非连续片段、播放与定位。U01、U02、U06–U09 仍会改变内容、漏提示或写入不再是原曲的文件。 |
| 独占、取消、断线与重试 | 三首固定候选在第二首写入时用 UI Automation 调用窗口取消按钮，第一首保留、第二和第三首未变，后续归档和重复提交均被拒。另测断开请求端。未覆盖在线自动匹配生成三首候选、人工点击和预先排队归档的完整组合。桌面挂起后管道可能长期等待，见 S10。 |
| 便携包和使用说明 | 中英文路径、旧 JSON、Windows 与 Linux 发行包、配套 Skill 和说明均有验证。Windows 使用中的目录存在用户文件，不能直接作为干净安装包分发。版本和能力说明仍有 D02、D03、D06、D07。 |

### 31 组旧版差异逐条对照


以下 31 行一一对应 [原始差异编号](music-tag-v1-gap-audit.md) 和 [五阶段统一验收](riffden-unified-acceptance.md)。按用户能完成的操作判定。「已接通」表示需求主流程有实现和相应证据，「有缺口」表示现在能做，但有明确兼容、行为或保护缺口，「改用替代」表示目标发生变化。功能边界与验证边界分开列，不把没手动点过的按钮直接判成没开发。

| 编号 | 原目标 | 本次判断 | 现状和余项 |
|---|---|---|---|
| A01 | 已完成改名可撤销 | 有缺口 | 一次改名、旁挂与重试可用。中间插入一次标签保存和撤销后，无法继续撤销改名，见 F05。 |
| A02 | 取原始字节修复乱码 | 有缺口 | 已能修复部分 MP3。ID3v1 有独立处理，v2.3/v2.4 只识别八类文本帧。UTF-16、复杂重复帧和其他容器不在完整恢复范围，指定但无法取到的字段直接跳过，预览宜说明原因。[raw_id3.rs L222](../crates/music-tag-taglib/src/raw_id3.rs#L222)、[text_encoding.rs L43](../crates/music-tag-core/src/text_encoding.rs#L43) |
| A03 | 支持 TAK | 有缺口 | 项目标准样本的读写、封面、清空与撤销通过。另测合法的 131 字节 APEv2 发现漏读和写入分歧，见 M15。其他尾标签边界见 M03，播放仍看系统解码器。 |
| A04 | 全局及分源搜索条数 | 已接通 | 支持 1–50、按源覆盖及继承。实测全局 4、iTunes 2 有效。旧版同一来源在不同用途下的上限无法独立迁入，见 S01、S17。 |
| A05 | 网易云专用备注标识写入、识别 | 改用替代 | 保存公开来源和歌曲 ID 到 `RIFFDEN_TRACK_REFERENCE`。正式计划明确允许这种方式。旧备注标识不参与识别，也不生成。新格式保留普通备注，但不能直接接续依赖旧标识的曲库。WMA 和异常值见 M02、S13。 |
| A06 | 自定义多人艺术家分隔符 | 有缺口 | 普通改名生效，歌词文件、归档、显示及编辑并未统一。见 R09、U01。 |
| A07 | 主窗口位置和状态 | 已接通 | 有普通、最大化及越界恢复逻辑，调用层覆盖负坐标等场景。真实多屏拔插和 DPI 切换未测。 |
| A08 | 启动检查、忽略特定版本 | 已接通 | 关闭、跳过、新版分支有固定响应测试。此次实时请求未成功，另有 D03 版本差异。 |
| B01 | 按批撤销保存 | 有缺口 | 能按操作 ID 逐首撤销、安全项先恢复。外部输出、便携目录移动、待确认历史保护仍缺，见 F01、F05–F07、F12、F14、F15。 |
| B02 | 用每首自己的歌词清理 | 有缺口 | 逐曲清理已实现，时间戳规范和删除偏移仍可能改变时间，见 M10、M11。 |
| B03 | 批量导入同名 LRC | 有缺口 | 能配对与逐项报错，空文件、编码和过期输入保护见 F04、R04、M09。 |
| B04 | 批量导出内嵌歌词 | 已接通 | 专用批量导出能逐项保护已存在目标。自动输出及单独导出另有 F01–F03、F10。 |
| B05 | 批量提取各曲封面 | 有缺口 | 可按图逐份提取，有目标保护。MIME 与实际字节不一致时，输出后缀可能错误，见 M05。 |
| B06 | 逐曲处理原有封面 | 有缺口 | 能按索引处理并保留其他图。全局设置可能改变本批结果，部分容器写入失败，见 M01、M04。 |
| B07 | 外部文件送入当前窗口 | 已接通 | 真实 Windows 进程验证启动传参、不同工作目录转发及去重。 |
| C01 | 列表补齐九列 | 已接通 | 桌面实际 23 列，新九列存在。对外 schema 与文档尚未同步，音轨及碟号排序另见 U16、S08、D06。 |
| C02 | 按字段筛选和记忆 | 有缺口 | 关键词和目标字段可保存。手动清空选区后仍可能残留不命中的行，组合艺术家名跨入口结果不同，见 U11、U15。 |
| C03 | 列表和选区时长、体积、数量 | 已接通 | 真实窗口与两平台扫描统计均有验证。 |
| C04 | 仅重新读取选中项 | 已接通 | 真实窗口验证选区重读与整表刷新有区别。取消刷新后的状态见 U04。 |
| C05 | 多选时选取已有值 | 有缺口 | 11 个普通字段有已有值菜单，歌词单独处理。含分号的原文仍可能被拆分，见 U01。未逐一人工点选。[MainWindow.xaml L25](../apps/MusicTag.WinUI/MainWindow.xaml#L25) |
| C06 | 历史记录比较 | 已接通 | 可选历史，查看与当前文件的字段差异及暂存。用摘要加差异替代旧版并排列出七列的形式。[MainWindow.xaml.cs L586](../apps/MusicTag.WinUI/MainWindow.xaml.cs#L586) |
| C07 | 上一处、下一处与逐处替换 | 有缺口 | 支持大小写、UTF-16 位置和单处替换，超过一万处无法继续查找，见 M13。 |
| C08 | LRC 编码识别 | 有缺口 | BOM、指定编码与部分无 BOM 可用，其余可能静默误判，见 M09。 |
| C09 | 下载后清理、译文转换 | 有缺口 | 有选项和固定候选测试。旧偏好、默认策略、偏移和多时间戳会影响结果，见 S02、S03、M11、M12。 |
| C10 | 封面格式、边长和字节限制 | 有缺口 | 自动格式和缩放已实现。二次处理、输入校验、大小限制不统一，见 M04–M07。 |
| C11 | 按歌曲、专辑、艺人查找封面 | 有缺口 | 有筛选与缩略图，底层先搜歌曲再过滤，见 S12。没有把每个网络来源判定为可用。 |
| C12 | 一键打开原始封面 | 已接通 | 有外部查看器入口，原图导出可验证。临时文件回收见 M08，外部查看器最终显示未目测。 |
| C13 | 文件名模板和预设 | 有缺口 | 已有四个预设、补零、专辑艺术家、备注等。扩展名和不同模板间语义见 R07、R09。[MainWindow.xaml.cs L711](../apps/MusicTag.WinUI/MainWindow.xaml.cs#L711) |
| C14 | 模板、正则与上次工作状态 | 有缺口 | 能记住改名模板、提取模式、布尔开关与分组映射。提取模板和正则共用同一输入值，未分别记住两种表达式，也未接续旧版选页及旧配置。[ToolWindows.cs L65](../apps/MusicTag.WinUI/ToolWindows.cs#L65)、[MainViewModel.cs L1032](../apps/MusicTag.WinUI/MainViewModel.cs#L1032) |
| C15 | 重名编号和伴随文件开关 | 有缺口 | 正常重名和开关可用。新出现的旁挂文件、手工提交遗漏开关、共享歌词、归档冲突和 Linux 大写后缀见 R03、R05、R06、R13。 |
| C16 | 单曲改名、资源管理器定位 | 已接通 | 有 F2 编辑、定位及提交入口。真实桌面复跑了单曲改名和撤销，本次未带 `-Explorer`，也未手动按 F2。定位精确选中仅沿用原验收记录。[MainWindow.xaml.cs L305](../apps/MusicTag.WinUI/MainWindow.xaml.cs#L305) |

### 旧设置迁移遗漏

对照本地旧版 `MusicTagWinApp.Properties.Settings.cs` 里的 52 个 int、bool、string 属性和 [迁移实现](../crates/music-tag-core/src/migration.rs#L274)。用合成 XML 执行首次导入和重复导入。52 个原始键都保存在 `legacy_settings` 中，36 个旧键能在映射代码中找到直接引用，下列 16 个没有。这个输入的 `settings_imported` 返回值也恰好是 36，但计数口径是写入的新设置项，一个旧值可能影响多个新项。保存原始字符串不代表会在新界面生效。

| 范围 | 未直接映射的旧键 | 对用户的含义 |
|---|---|---|
| 列表布局及顺序 | `ListviewColumnHeader`、`SortSetting` | 新版能设列宽、排序和顺序，旧布局不会自动恢复。 |
| 文件过滤 | `FileFilterByDuration`、`RestrictFileExts` | 注入 75 秒、仅 FLAC 后，新配置未出现对应最短时长和后缀限制。可能多导入用户原本排除的文件。 |
| 自动匹配及来源 | `AutoMatchTagsWebSearchThreadCount`、`AutoMatchTagsCondition`、`CombTagsSearchOverwriteOptions` | 设置旧并发为 9，新版仍是 4。旧条件与逐字段覆盖需核对后单独转换，不应猜测覆盖意图。 |
| 歌词及图片 | `DontDownloadLyricWithInstrumentInTitle`、`OverwritePictureboxPicture` | 旧跳过伴奏值 false 没有改变新选项 true。封面覆盖也需重新确认。 |
| 命名工具 | `FilenameCustomPattern`、`FilenameRelCondition`、`FilenameRelRegexCondition`、`FilenameRelSelectedTab` | 新版可保存部分新偏好，但旧模板和表达式未自动进入工作区。 |
| 专用标记 | `CommentTagWrite163Key` | 与 A05 的设计替代一致。应明确提示关联体系变化，并保留用户原备注。 |
| 内部版本信息 | `LastVersionCode`、`DatabaseVersion` | 这两项通常无需照抄，不计为用户功能缺失。 |

推荐给出迁移前差异预览，逐项标明「已采用」「保留新版」「仅存档」「不再支持」「无效」。在首次迁移、对已迁移目录补迁及重复导入三条路径上都检查显式默认值、在线嵌套配置与原始数据留存。旧历史在元数据层可迁移，不能由一条历史记录推导出音频备份一定存在。

### 已有说明的范围变更和待确认项

- **有意移除。** 按迁移状态表，2026-10-31 已按要求删掉本地音乐来源与目录管理、来源启停、启动恢复、持久化列表、旧 `.dat` 导入。会话内列表是现设计，不能把这些功能再记为遗漏。原作者网站和捐赠入口也明确未沿用。
- **服务范围变化。** 虾米、豆瓣、千千等旧来源未全部接续，新增 MusicBrainz、iTunes 等。当前八个适配器中仍有在线访问限制。新版更新流程只检查与打开发布页，不自动安装。Linux 的交付目标是独立 CLI，当前桌面、播放器、回收站及 Windows NLS 命令限 Windows。下载译文另有 OpenCC 转换路径。
- **需确认是否要求旧行为完全相同。** 旧版专用备注兼容、按旧版列布局浏览全部历史、一次清空全部历史，均不应凭「已统一验收」自动推断为完全等价。当前未见独立的全历史清空命令。旧版 `MusicTag.Importers.WorkerComparatorImporter.cs` 第 1859、2618、4318 行有确认逻辑、按钮与调用，`MusicTagWinApp.Listeners.WrapperTagListener.cs` 第 823 行清空全表。还原源码未能确认按钮的实际事件绑定。建议明确当前是否需要清理历史及是否同时处理备份。
- **仍待人工验收。** 实机多屏、不同比例缩放、窄屏及矮屏弹窗、托盘退出、播放器音画同步、外部查看器、F2 键盘操作和真实回收站流程。播放器的命令、定位、暂停和暂存已实测，实际听感、同步观感及不同系统解码器仍需人工验收。项目记录明确保留人工 UI 体验检查。


## 8　实测范围、结果与复跑

### 与既有验收的交叉验证

| 检查 | 本次实际结果 | 证据边界 |
|---|---|---|
| Windows 源码测试 | [test.ps1](../scripts/test.ps1) 加 `-Offline`，最终 Rust 和原生 112 项通过，C# 调用层 57/57，WinUI 构建通过。 | 首次运行时 3 个本地 HTTP 模拟服务用例连接超时。允许本地测试连接后重跑通过。此处不含线上服务。 |
| Windows 隔离重建 | 在独立目录用相同源码、已缓存的 NuGet 及原生依赖预还原，再用 [build.ps1](../scripts/build.ps1) 执行 Release 离线构建。生成 543 个文件，在现有便携目录中都能找到对应路径。复查构建副本，Rust、原生桥、WinUI 生产源文件、脚本与锁文件和当前工作区内容一致。上游 TagLib 发出两处 C4819 代码页警告。 | 未覆盖用户的发行目录。可执行文件哈希不同，测试分别指向两套程序。并未声称可逐字节复现旧构建。 |
| Linux 工作区 | 先将本次 Rust 源码配归档原生库，再从本次源码重编 zlib、TagLib、C++ 桥和 Rust，分别在 Docker 断网运行工作区测试。每轮 117 项通过，包括默认忽略的本地用例。 | 跳过个人 FLAC 与实时查询两项。构建沿用项目 [Linux 流程](../scripts/linux.Dockerfile)，隔离副本预置 CMake 3.31.6 和锁定依赖以便离线执行。未验证从零联网下载全部构建工具。 |
| 实际发行包 | Windows 和 Linux 各自的现有包、隔离重建包共四份程序均通过 [跨端共同脚本](../scripts/test-portable.py)。两份 Linux 归档另以普通用户断网运行并通过 [归档脚本](../scripts/test-linux.py)。在 Linux 不同设备之间移动 WAV 及 LRC 后，修改、撤销音频标签也成功。 | Linux 归档未见本地用户数据。两端随包 `SKILL.md` 和 `references/usage.md` 与工作区一致。未使用 Windows 真正跨盘搬迁作为证据。 |
| Windows 真实桌面 | 用 [test-cli-desktop.ps1](../scripts/test-cli-desktop.ps1) 和隔离会话复核真实列表、选区、双进程转交、草稿、导入、回读、改名、歌词复核、任务停止。另用静音 WAV 验证播放位置推进、定位 1000 ms、暂停约 1090 ms，歌词跟随状态已开。 | 未启用 `-Explorer`。使用了真实 WinUI 进程、UI Automation 和命名管道。调用层模拟与实际桌面在问题表内分开标注。 |
| Windows 连续撤销 | 在已有便携包上把保存（S）与改名（R）组合成所有两步及三步序列，各带一份同名 LRC，逐次反向撤销。SS、SR、RR、SSS、SSR、SRR、RRR 全部恢复。RS、SRS、RSS、RSR、RRS 均在撤销改名时返回 `file_changed`。 | 12 组中 7 组完整恢复，5 组中断。中断组的共同特征为改名后又保存。每次成功都核对原路径、文件字节和 LRC。见 F05。 |
| 断线与取消 | 桌面先后两批各 48 首。第一批主动断开本次测试的 CLI，桌面完成 48 首，抽查第一首的历史，只有一次写入。另一批在写入中取消，实际改动 3 首，回执为 3 成功、45 未报告、退出 130，迟到写入返回 `task_stopped`。另一次独立 128 首，中途取消后改动 3 首，撤销后全部与原始哈希一致。 | 已提交数由机器速度和取消时点决定。分别核对命令终止与磁盘结果，不能把「未报告」统一等同于失败，也未据此推断所有排队场景都能正确终止。 |
| 三首匹配途中用窗口取消 | 在现有与重建的 Windows 便携包上，分别用真实桌面和两组固定候选，给第一首选择另一个歌词来源，替换第 0、2 段，暂存后哈希未变。经 `match apply --input` 明确提交三首，监测到第二首的写入临时文件后，通过 UI Automation 触发同一窗口的 `CancelAgent`。退出 130，1 成功、2 未报告。第一首读回等于人工复核结果，第二、三首哈希未变。旧任务归档及重试都报 `task_stopped`，目的地未创建，新任务能正常接管。 | 用固定候选和显式清单，隔离网络变量。第二首是为观察时间窗生成的较大静音 WAV。后续归档在取消后发送，未模拟已经进入队列的归档。见 S18。 |
| 本地四首 FLAC | 单独执行 [副本回归](../crates/music-tag-core/tests/user_fixture_regression.rs) 中的 `four_flac_copies`，1 项通过。核对原文件哈希、音频内容、其他标签、封面及撤销。 | 使用此前明确指定的本地测试目录，所有修改在复制品中执行。原件未改动。未把个人音频、曲名或路径放入调查附件。 |
| 独立解析 | 用原始字节、帧标识及临时安装的 Mutagen 1.47.0 对照 TAK、MP3 等样本。 | 文本值数组相同，不保证语言、帧类型、其他标签层和元数据都保留。详见 M15–M18。 |

现有 Windows CLI 和 Linux 归档的 SHA-256 与 [原验收记录](riffden-unified-acceptance.md) 一致。完整摘要收录在 [实测数据](riffden-audit-results.json) 的 `runs` 中，可区分发行物与重建程序。`cli_plan_operations` 保留 39 个规划操作的命令映射，`windows_desktop` 摘录隔离窗口的补充试验记录，`windows_undo_sequences` 记录连续撤销结果，`windows_format_matrix` 包含全部格式测试的逐格结论。考虑到当前 Git 提交不能还原工程，另在 `workspace_sha256` 留存本次源码、依赖锁、脚本、测试和基线文档的逐文件摘要，方便判断以后看到的代码是否还是受测版本。这份摘要不能代替源码备份。原测试证明许多正常路径可用，新增异常路径需要分别建立回归。

### 如何复现

[复现脚本](riffden-audit-repro.py) 使用 Python 标准库，先核对独立数据目录，创建临时静音 WAV、PNG、LRC 和模拟旧配置。不会连接运行中的桌面或写入个人曲库。默认 31 个检查，`--during-write` 加入 3 个并发检查，`--fixtures` 另加 4 个格式检查。后者只读两个指定测试夹具，先检查哈希，再对临时副本操作。

在项目根目录可运行以下命令。首条无需额外夹具。第二条要求项目的 TAK 样本和已解包的 TagLib 2.3.2 测试文件。

```powershell
python -X utf8 docs/riffden-audit-repro.py ./dist/MusicTag/music-tag-cli.exe
python -X utf8 docs/riffden-audit-repro.py ./dist/MusicTag/music-tag-cli.exe --during-write --fixtures ./crates/music-tag-taglib/tests/fixtures/synthetic.tak ./.build/deps/taglib-2.3.2/tests/data/lame_cbr.mp3
```

上述四套程序分别完整运行了 38 个检查，逐项观测值一致。**37 个触发了报告里的现象，涵盖 34 个不同编号。余下 1 个是正常对照**，`control/batch` 返回 31 成功、1 失败，保留被外部改动的最后一首。F02、S09、R02 各包含两种触发方式。此处 37 代表本次特意构造的问题样本数，不能用作实际故障率。

默认只打印 JSON。`reproduced=true` 表示复现风险。加 `--strict` 后只要仍复现问题就退出 1，已单独复核。若前置操作异常或并发测试错过目标时间窗，脚本会报错，不能算作修复通过。部分检查只覆盖问题中的一个代表分支。修复后还需按每行最后一列验证其他输入，保留正向功能。

## 9　建议的修改顺序

| 顺序 | 先解决什么 | 最低验收结果 |
|---|---|---|
| 立即保护 | 保全未提交的工程和用户数据，隔离个人样本与打包目录。处理 F01–F04、F08、S09 和 F17。 | 对已有音频、同名 LRC、封面和批内重复目标，未明确允许的覆盖都被阻止。空输入或未知键不能变成全清。任何实际修改都有逐文件结果。 |
| 第一批 | 统一预览和提交的目标。优先处理 R01–R04、U01、U02、U08、U09、M04。 | 提交前逐首核对原件、旁挂、审核内容与策略。对象替换后旧草稿拒绝写入。未编辑字段、每一首的原图和多值数组都保留。 |
| 同一发布前 | 补齐撤销与标签保真，重点是 F05–F07、F14、F15、M01、M15–M18。 | 同批混合操作能依次撤销。旧历史、移动数据目录和外部改动不会破坏应保留的备份。两端对 130、131、132 字节 TAK 分别读写清空，并用独立解析器核对 MP3 未编辑标签。 |
| 第二批 | 修正草稿、失败重试与退出状态，处理 F09–F12、U03–U07、S01–S08、S15、S17、S18。 | 无候选、取消、部分成功、迁移无效和重复执行均可区分。重试只写未完成部分。清空选区、取消和关闭不会无提示丢草稿。首次与重复迁移不改变明确设置。 |
| 收尾验收 | 补足 C02、C06、C08–C11、C14–C16 的使用场景，逐项处理其他 P2、P3。 | 新检出可构建，两端共同脚本与独立结构校验均通过。清洁包不含数据目录。再用真实 Windows 环境检查人工操作和外部设备，把实网失败按服务单列。 |

这些优先级是本次按文件影响、可恢复性和原计划承诺给出的建议。实际修复应以复现用例和用户可观察的结果验收。仅凭静态阅读、有限格式夹具和本机测试，无法保证已穷尽所有输入、设备及并发时序。

