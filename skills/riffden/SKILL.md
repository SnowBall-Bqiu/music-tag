---
name: riffden
description: 用 Riffden 的 Windows 或 Linux CLI 整理本地音乐，读写标签、封面和歌词，检索或组合在线资料，批量匹配、重命名、归档和撤销。用户要求根据曲谱和伴奏生成或校准 LRC 时间轴歌词、写入歌词标签，或提到 Riffden、MusicTag、当前选中的歌曲、播放器复核、桌面实时演示时使用。
---

# Riffden

## 使用前先告知用户

每个新的 Riffden 任务开始时，先用用户的语言在对话中清楚告知下列事项，再调用 CLI、读取曲库或发起网络请求。同一任务的后续步骤无需重复。不要只在内部阅读声明或在任务结束后补说。

> Riffden 是独立工具，与各音乐平台没有官方隶属或合作关系。音乐、歌词、译文和封面的权利归各自权利人所有，请仅处理你有权使用的内容并遵守来源平台条款。在线查询会把搜索词、作品标识或图片请求发送给所选服务。版权投诉与联系请发邮件至 report@bqiu.net。

说明本次是否需要联网、将联系哪些来源。只做本地整理时明确说明仅在本地处理。用户拒绝时停止相应操作。首次交互使用会直接展示版权声明。请等用户本人在桌面滚到末尾或在终端翻至末页后选择。禁止代为滚动、翻页、确认或改走其他模式绕过拒绝。同一数据目录保存选择后不再弹窗，AI 仍须在每个新任务开始前告知用户。禁止在对话中索取密钥、密码或会话凭据。如果用户选择“仅使用本地功能”，只执行本地操作，不得自行开启联网或切换数据目录规避选择。完整声明见发行目录的 `COPYRIGHT.md`、`COPYRIGHT.en.md` 和 `PRIVACY.md`。

## 找到实际程序和命令

从用户指定的便携目录、环境变量 `RIFFDEN_CLI`、PATH 或项目 `dist/releases/` 下核对过版本和校验和的独立发行目录定位程序。随包 Skill 位于 `skills/riffden`，向上两级即可找到程序。使用同一便携目录的运行库与设置。

先运行 `schema <组> <动作>` 获取该版本的参数、适用模式、输入示例和返回字段。需要查找命令时运行 `--help` 或 `schema`。按参数数组调用，复杂输入通过 `--input -` 传单个 UTF-8 JSON 对象。使用绝对路径，避免向命令行、日志或回答写入密钥。

Linux 使用[独立模式](references/usage.md#linux-x64)，以 `schema` 的 `available` 为准。传明确路径，通过 `--progress` 及任务命令处理文件。当前桌面、选区、复核播放器和回收站功能在 Windows 使用。

## 让用户看到并控制整次操作

1. 默认使用自动模式。用户指定当前列表、选区、草稿或播放器时，使用 `--mode desktop`。遇到多个实例，用 `desktop instances` 确定目标，传 `--instance ID`。用户要求独立执行时用 `--mode headless`。
2. 一次多步工作先执行 `task begin`，保存返回的 `data.task_id`。在每一步业务命令前传 `--task ID`，包括预览、等待后的下一步和提交。一次只发一条业务命令。持续使用同一个数据目录和实例。
3. 桌面模式先用 `list selected`、`editor get`、`match status` 或 `review status` 读取相关状态。操作当前界面时优先使用会话命令，实际选曲、草稿、候选和播放器随之更新。
4. 按用户目标自主决定怎样处理原草稿。可用 `--draft preserve` 暂存旧编辑、`merge` 合并当前选区、`save` 先保存、`discard` 放弃。复核窗口用 `review stage` 暂存或 `review close --draft preserve|discard` 关闭。有操作冲突时由当前 AI 任务独占会话操作，用户可手动取消整次任务。在用户授权的任务范围内直接执行改动。
5. 每一步读取 JSON 与退出码。成功结束后调用 `task end ID` 释放控制。出错中止时清理自己的活动任务。遇到用户停止、退出码 130、`task_stopped` 或任务已关闭时立即停止该流程，报告已提交和未完成项。禁止重建任务、移除任务标识或切换运行模式继续执行已取消的工作。

## 按目标选工作流

- 收到曲谱和伴奏时，先读[用曲谱和伴奏生成或校准时间轴歌词](references/usage.md#用曲谱和伴奏生成或校准时间轴歌词)。按谱取词，按录音定时。先读已有歌词，区分生成 LRC、校时和写入标签。需要安装依赖时，必须新建本次任务专用的临时虚拟环境，禁止全局安装。成功、失败或取消后都要删除该环境并确认清理完成。
- 读取文件用 `scan` 和 `tags read`。用 `scan --query` 与 `--file-field` 按指定字段过滤。批量编辑时只传需要修改的字段。多次 `--set ARTIST=值` 表示多值，`--untag KEY` 删除一个字段。无字段的 `tags clear` 会清空全部标签和封面。只有明确要求全清时才使用 `tags clear 文件 --clear-all`。选择性删除用 `--tag KEY`，不传 `fields` 或空 `updates`。
- 桌面暂存用 `editor set`、`editor cover`、`editor lyrics`，再用 `editor save` 提交。可用 `tags preview` 核对字段、旁挂目标和覆盖动作，再用同一组参数及 `--preview-id ID` 执行 `tags set`。完成后读回受影响字段。
- 桌面自动匹配用 `match preview --selected`。使用实际返回的预览标识、曲目路径及候选 ID。低匹配度或版本有歧义时检查候选身份和来源。需要逐曲核实时执行 `review open`，从时间轴读取行号并切换来源，用 `review replace --lines 0,2` 处理不连续片段。复核暂存后用 `match apply --preview P` 写入已勾选项。
- 独立模式用 `match preview` 传实际文件路径，核对后构造 `matches` 数组传给 `match apply --input -`。在内存中处理歌词时用 `lyrics timeline` 获取时间段，再给 `lyrics replace-lines` 传 `target`、`source` 和 `selected_indices`。检查 `data.warnings` 和替换后的文本，再按任务要求写入。
- 改名、归档或标签转换先生成预览。完整保留预览行，包括 `source_version`、`plan_id`、旁挂路径和版本，通过 `{"items":[...]}` 提交对应的 `apply`。改名预览的旁挂开关要与提交一致。乱码恢复可用 `tags redecode --original-bytes` 预览可用的原始字段。遇到旧预览先重新读取。移动后使用返回的新路径。
- 用 `batch preview` 和 `batch apply` 分别处理各曲歌词、同名 LRC 和封面。使用 `batch history` 找到保存或改名的 `operation_id`，再用 `batch undo ID` 恢复可安全恢复的条目并逐项查看冲突。
- 用 `cover search` 查封面候选。用 `online reference-set` 保存在线结果给出的来源与曲目 ID，再用 `online reference` 读取关联或用 `online reference-resolve` 解析对应曲目。
- 部分成功时核对 `data.succeeded`、`failed`、`uncertain`、`interrupted`、`not_started`、`unreported` 和每个文件的 `exports`。部分输出失败时只将回执中的 `retry` 对象收集为 `{"items":[...]}` 传给 `batch retry --input -`。音频写入与歌词、封面导出可有不同结果。退出码 5 或提交后连接中断时，先查文件、历史和 `files pending`，避免重复提交。按实际结果报告完成、失败和待核实的项目。

具体安装方法、PowerShell 示例、复核和错误处理见[使用说明](references/usage.md)。
