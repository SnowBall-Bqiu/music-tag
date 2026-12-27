# Riffden CLI 和 Agent Skill 使用说明

## 使用前告知

AI 在每个新任务首次调用前，须用用户的语言说明 Riffden 独立于各音乐平台、第三方内容权利归属、按授权和平台条款使用，以及本次联网范围和版权投诉邮箱 [report@bqiu.net](mailto:report@bqiu.net)。具体话术见 [Skill 说明](../SKILL.md#使用前先告知用户)。仅在本地操作时不发送联网请求。首次交互使用时会直接展示版权声明。由用户本人滚到末尾或在终端翻至末页后作出选择，AI 不代为操作。用户取消或关闭时停止该流程。保存选择后不再弹窗，AI 的使用前告知仍照常执行。仅使用本地功能的选择按数据目录保存，AI 不得替用户更改。详见发行目录中的 `COPYRIGHT.md`、`COPYRIGHT.en.md` 和 `PRIVACY.md`。

## Linux x64

解压后在包含 `music-tag-cli` 和 `libmusic_tag_native.so` 的目录运行。默认使用独立模式，程序目录只读时指定可写数据目录。保持所有调用使用同一个目录。

```sh
export RIFFDEN_CLI="$PWD/music-tag-cli"
state="$HOME/.local/share/riffden"
"$RIFFDEN_CLI" --data-dir "$state" schema tags set
"$RIFFDEN_CLI" --data-dir "$state" --progress scan "$HOME/Music" --recursive
"$RIFFDEN_CLI" --data-dir "$state" tags read "$HOME/Music/示例.wav"
```

可复制整个 `skills/riffden` 到 Agent 的技能目录，并将 `RIFFDEN_CLI` 传给 Agent。Linux 用 `schema` 的 `available` 筛选命令。以下桌面和 PowerShell 演示适用于 Windows。Linux 生成时间轴歌词时按相同步骤读谱、对拍和校验，改用显式路径与独立模式。若需安装依赖，用 `python3 -m venv "$work/venv"` 在本次新建的临时目录创建环境，使用 `"$work/venv/bin/python" -m pip` 安装，退出时清理，即使失败或取消也要删除该环境。

## Windows 便携包

解压完整的 Windows x64 便携包，在包含 `music-tag-cli.exe` 和 `MusicTag.WinUI.exe` 的目录打开 PowerShell。源码构建的便携程序在 `dist/releases/` 下按版本和时间分目录保存。程序目录需要可写，设置、数据库、备份和缓存随目录保存。

```powershell
$cli = (Resolve-Path -LiteralPath .\music-tag-cli.exe).Path
$OutputEncoding = [Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)
& $cli --help
& $cli schema tags set
& $cli info
& $cli desktop instances
```

显示帮助和查询 schema 可以直接在空白数据目录中运行。命令输出使用 UTF-8。下面的示例沿用 `$cli`，请把示例音乐路径替换为实际路径。

### 让 Agent 使用 Skill

可以直接让 Agent 读取便携包中的 `skills/riffden/SKILL.md`，并提供可执行文件的绝对路径。要在 Codex 中重复使用，可将整个 `riffden` 文件夹复制到个人技能目录。首次安装可以运行下列命令。

```powershell
$skillsDirectory = Join-Path $env:USERPROFILE '.codex\skills'
$null = New-Item -ItemType Directory -Path $skillsDirectory -Force
$skillTarget = Join-Path $skillsDirectory 'riffden'
if (Test-Path -LiteralPath $skillTarget) { throw "已存在 $skillTarget，请先核对版本。" }
Copy-Item -LiteralPath .\skills\riffden -Destination $skillTarget -Recurse
```

新会话中指定程序路径，或在启动 Agent 的环境中配置 `RIFFDEN_CLI` 指向该 EXE。使用其他支持 `SKILL.md` 的客户端时，将同一个技能文件夹放进该客户端的技能目录。

可以直接这样向 Agent 描述任务。

> 使用 $riffden，先读取桌面选中的歌曲，按已有配置补齐缺失的封面和歌词。低分候选逐曲复核。完成后告诉我哪些歌曲已保存、哪些仍需处理。

> 使用 $riffden，按我提供的 PDF 曲谱和 WAV 伴奏制作逐句 LRC。如果已有歌词就校准时间，在 Riffden 里展示草稿，最后只把歌词写进音频。

## 选择执行位置

| 选项 | 行为 |
| --- | --- |
| `--mode auto` | 默认连接同一数据目录、同一 Windows 登录会话中的 Riffden。桌面关闭时直接调用 Rust 核心。 |
| `--mode desktop` | 要求连接桌面。操作选区、草稿、复核、播放器时可强制指定。 |
| `--mode headless` | 独立处理显式路径。可以在桌面关闭时运行。 |
| `--instance ID` | 从 `desktop instances` 返回的 `data.instances` 中选择对应实例。 |
| `--data-dir DIR` | 指定数据目录。多步任务的每次调用都使用同一目录。 |
| `--progress` | 把可用的阶段、已处理数量和当前项写入标准错误流，标准输出保留最终 JSON。 |

运行 CLI 与桌面程序的 Windows 用户和权限级别应相同。若 Agent 沙箱阻止连接本地命名管道，应让 Agent 在当前桌面用户会话中调用 CLI。遇到连接失败或返回结果不明，先检查界面与文件状态。

## 独立处理文件

```powershell
$track = 'D:\音乐\曲目 01.flac'
& $cli --mode headless scan (Split-Path -Parent $track) --recursive
& $cli --mode headless tags read $track
& $cli --mode headless tags set $track --set 'TITLE=曲目 01' --set 'ARTIST=甲' --set 'ARTIST=乙'
& $cli --mode headless tags history $track
```

`tags set` 直接保存。省略的字段保留原值，`--untag COMMENT` 清空备注。执行 `tags clear 文件 --tag GENRE` 清空流派，省略字段选择会清空所有标签及封面。脚本要全清时明确传 `--clear-all`，不要与 `--tag`、`updates` 混用。删除内嵌歌词或全清会保留外置文件。需要恢复最近的文件备份时执行 `& $cli tags undo $track`。

按字段筛选时，在目录后传 `--query` 和 `--file-field`。可选 `any`、`path`、`name`、`title`、`artist`、`album`、`albumartist`、`year`、`track`、`disc`、`genre`、`composer`、`lyricist`、`comment` 或 `lyrics`。下例筛选艺术家字段。

```powershell
& $cli --mode headless scan (Split-Path -Parent $track) --recursive --query '艺术家名' --file-field artist
```

多行歌词、复杂字段或候选可通过 UTF-8 JSON 文件传递。下例以标准输入提交完整对象，`--input -` 表示读取到输入结束。显式命令行参数优先。

```powershell
$payload = @{
    paths = @($track)
    updates = @{ LYRICS = @("[00:01.00]第一句`n[00:05.00]第二句") }
    fill_empty_fields = @('LYRICS')
}
$payload | ConvertTo-Json -Depth 8 -Compress | & $cli --mode headless tags set --input -
```

### 在内存中替换歌词片段

下面的例子可直接运行。先读取时间轴，然后从另一份歌词替换第 1 和第 3 段。检查返回的 `text`、`replaced_count` 与 `warnings`。最后一段的时间范围可能覆盖来源后面的多行，实际写入前可再次核对时间轴。

```powershell
$originalLyrics = "[00:01.00]甲`n[00:05.00]乙`n[00:09.00]丙"
$alternateLyrics = "[00:01.00]新甲`n[00:05.00]新乙`n[00:09.00]新丙"
& $cli --mode headless lyrics timeline --text $originalLyrics
$lines = @{target = $originalLyrics; source = $alternateLyrics; selected_indices = @(0, 2)}
$lines | ConvertTo-Json -Compress | & $cli --mode headless lyrics replace-lines --input -
```

## 用曲谱和伴奏生成或校准时间轴歌词

按用户要求选择交付形式。只要 LRC 时，输出 UTF-8 的 `.lrc` 文件，保留原音频。要求打歌词标签时，将带时间戳的全文写入 `LYRICS`。曲谱识别和音频分析由 Agent 在本地完成，Riffden 负责解析时间轴、展示草稿和保存。

### 准备文件和临时环境

- 需要实时演示时，连接当前桌面的 Riffden，未运行时打开可见窗口。用 `--mode desktop task begin` 开始任务，后续业务命令均带同一 `--task ID`。必要时用 `list import` 导入，再用 `list select 文件 --draft preserve` 单选目标。用 `editor get` 核对路径和草稿，用 `tags read --selected` 读取原歌词。要改音频时，分析前记录文件哈希。应用未开启备份时，将原件另存到临时目录之外并校验副本。
- 优先用现有工具。**需要安装依赖时，只能安装到本次新建的临时虚拟环境，用完即删。** 在可写位置新建唯一的任务目录 `$work`，用 `python -m venv "$work\venv"` 创建环境。指定 `$py = Join-Path $work 'venv\Scripts\python.exe'`，检查创建成功后再用 `& $py -m pip install --no-cache-dir numpy mutagen` 按需安装。NumPy 可分析节拍，Mutagen 可独立回读标签。缺少 PDF 渲染工具时可在同一环境安装 PyMuPDF。分析脚本也用 `& $py` 运行，禁止全局安装或使用 `--user`，不要改动已有环境。
- 用 `try/finally` 覆盖创建环境、分析、写入和验收。无论成功、失败还是用户取消，先结束本次启动的分析进程，核实待删目录的绝对路径确属本次任务，再删除虚拟环境及临时谱图、分析数据和草稿文件，确认目录已消失。保留原件、备份和交付文件。清理失败时说明残留位置。

### 从谱面定位到录音

1. **提取歌词。** 逐页渲染曲谱，对照谱下文字校对文本提取或 OCR 结果。纯伴奏没有可供转写的人声。已有歌词时逐句核对，保留正确文字和版本特有的用词。按实际演奏顺序展开反复段及其不同结尾，计入间奏和尾声，给每句标出第一个唱词所在的小节和拍位，留意弱起、休止和延音。
2. **找实际拍点。** 读取录音时长，从鼓点、低音或频谱能量突变估计拍距。结合前奏结束、和声转换和重复段落定位首句，核对强拍，排除速度减半或加倍的误判。谱面 BPM 只作参考。用全曲多个拍点拟合拍距，检查开头、中段和结尾。遇到变速、自由延长或增删小节，分段重新定位。
3. **逐句换算。** 在速度稳定的段落中，用 `起句秒数 = 已知拍点秒数 + 相隔拍数 × 60 / 实测 BPM`，拍数和 BPM 使用相同的拍单位。以四四拍、每分钟 120 个四分音符为例，第 1 小节第 1 拍在 17.46 秒，第 9 小节第 4 拍相隔 35 拍，对应 `[00:34.96]`。每首歌重新测量，保留计算精度直到输出时再取整。
4. **生成并检查 LRC。** 每次重复都写独立的 `[mm:ss.xx]歌词` 行。长间奏或尾奏可在上一句唱完后插入只有时间戳的清屏行。按原始行序检查时间递增、无漏句且不超出音频时长。对照录音抽查首句、各段副歌入口和末句。无法确定的拍位要标明，避免用猜测覆盖已有歌词。

### 在 Riffden 中预览和验收

1. 将完整 LRC 放进 UTF-8 JSON 的 `text` 字段，例如 `{"text":"[00:17.46]第一句\n[00:21.46]第二句"}`。用 `lyrics timeline --input 文件.json` 核对 `data.lines` 的时间、文本和行数。返回行按时间排序，`synchronized` 为真只表示至少一行有时间戳。
2. 仅导出 LRC 时跳过写盘标签的步骤。桌面写入用 `editor lyrics --action set --draft preserve --input 文件.json` 展示草稿。`editor save` 会提交整个选区的所有改动，先用 `editor get` 确认 `paths` 仅含目标、歌词全文正确、`fields.LYRICS.mode` 为 `write`，其余字段为 `keep`、`pictures_edited` 为假、`pending_exports` 为空。核对原文件哈希未变后再保存。独立模式使用 `tags set`，仅提交目标路径和 `updates.LYRICS`。
3. 保存后检查 `data.succeeded` 中对应文件的 `tag_saved` 和失败项。编辑器可能恢复人工草稿，用 `tags read --selected` 或独立模式的 `tags read 文件` 从磁盘回读 `data.tags.LYRICS[0]`，统一换行后逐字比较。对 PCM WAV，比较写入前后 `fmt ` 和 `data` 块的内容或哈希，确认格式与音频采样不变。仅导出 LRC 时直接回读交付文件。
4. 长时间分析期间及提交前，用 `task status ID` 检查 `data.state`。仅在任务仍为 `active` 时继续。用户取消时停止整次任务，只做清理，禁止换任务或模式继续写入。正常完成后用 `task end ID` 交还控制。报告交付位置、校时依据、存疑段落和清理结果，注明纯伴奏的时间来自谱面和实测节拍。

## 批量预览与应用

下例从文件名提取标签。只将已核对的预览项传给 `tags apply`。原始预览中的文件版本随条目一同传回，文件被替换或修改后应重新预览。

```powershell
$preview = & $cli --mode headless tags from-filename $track --pattern '{title}' | ConvertFrom-Json
if ($LASTEXITCODE -ne 0) { throw ($preview | ConvertTo-Json -Depth 6) }
$preview.data | Format-Table path, updates, error
$items = @($preview.data | Where-Object { !$_.error })
if ($items.Count -gt 0) {
    @{items = $items} | ConvertTo-Json -Depth 12 -Compress | & $cli --mode headless tags apply --input -
}
```

| 目标 | 生成预览 | 提交 |
| --- | --- | --- |
| 批量改名与文件名简繁转换 | `rename preview`、`rename transform` | `rename apply` |
| 以模板和正则提取、查找替换、简繁、乱码修复 | `tags from-filename`、`tags transform`、`tags redecode` | `tags apply` |
| 按标签归档 | `organize preview` | `organize apply` |
| 自动匹配 | `match preview` | 桌面传 `--preview ID`，独立模式用 `--input` 传 `matches` 数组 |

移动成功后使用返回的 `from` 和 `path` 更新后续操作路径。`files pending` 可检查待恢复的移动。`list remove` 从当前列表移除，`files recycle` 将明确指定的本机文件移入回收站。

保留预览行中的 `source_version`、`plan_id`、`destination_root`、`include_sidecars` 和 `sidecars`，不要只手写起点和终点。改名预览可用 `--number-conflicts` 为重名追加编号。旁挂同步在预览和提交时使用相同选项。同步用 `--sidecars`，关闭用 `--no-sidecars`。`{artist}` 按配置连接全部艺术家，`{first_artist}` 只使用首位。模板可用 `{albumartist}`、`{comment}`、`{composer}`、`{lyricist}`、`{disc}`、`{genre}` 和两位音轨序号 `{track:02}`。

```powershell
$rename = & $cli --mode headless rename preview $track --pattern '{track:02} - {title}' --sidecars --number-conflicts | ConvertFrom-Json
$rename.data | Format-Table from, to, error
# 核对预览后，把 data 中成功的条目放入 {"items":[...]}。
# 将该 JSON 交给 rename apply --sidecars --input -。
```

损坏的标签文本可能在初次读取时丢失信息。用原始字节模式预览仍能取得的字段，检查解码结果和逐项错误。确认后将成功的预览条目交给 `tags apply`。

```powershell
& $cli --mode headless tags redecode $track --field TITLE --original-bytes --to-encoding gb18030
```

### 保存前核对与重试

`tags preview` 使用与 `tags set` 相同的参数。下例只生成预览，核对字段、输出和警告后再执行最后一行。

```powershell
$edit = @($track, '--set', 'COMMENT=Side A; Side B')
$plan = & $cli --mode headless tags preview @edit | ConvertFrom-Json
if (!$plan.ok) { throw ($plan | ConvertTo-Json -Depth 8) }
$plan.data.items | ConvertTo-Json -Depth 8
# $saved = & $cli --mode headless tags set @edit --preview-id $plan.data.preview_id | ConvertFrom-Json
```

- `--mp3-layers sync` 同步旧标签中已有且可表示的字段。`primary` 只写 ID3v2。`remove_legacy` 明确移除旧层，需先确认希望删除。`--skip-hardlinks` 跳过多硬链接文件。
- 图片可传字节数组或 Base64。`--compact-pictures` 使返回使用 Base64。`picture_mode` 支持 `append`、`replace_front`、`replace_all`。独立写入图片数组的默认行为为整体替换，多选桌面编辑默认追加。
- 自动歌词输出、直接导出和批量导出默认保护已有目标。直接导出仅在用户要求覆盖同类文件时才传 `--overwrite`。在线策略中明确选择覆盖的输出按逐项策略执行。
- 音频已提交但旁挂失败时，检查 `data.succeeded` 和 `data.failed` 中的 `retry` 对象，将它们原样装入 `{"items":[...]}` 传给 `batch retry --input -`。它只处理失败的输出。若目标已存在，应先核对文件，不要为重试移除他人文件。
- `online preview` 仅凭候选和现有字段可以预览。要绑定具体音频，先用 `tags read 文件 --versioned-preview`，再将相同的 `path` 和返回的 `source_version` 一起传给预览。文件变化后重新读取、生成并核对预览，禁止把旧复核结果套到同路径的新文件。
- `tags history` 的 `tags` 是保存前的文字标签。`tag_changes` 仅含当次核验后的变化字段，其中单个字段值为 `null` 代表被移除。整个 `tag_changes` 为 `null` 时缺少可验证的写后值。`backup_status` 与 `can_undo` 表示实际可恢复性。
- `files recycle` 仅限 Windows。显式路径可用 `source_versions` 传入每份文件的 `source_version`，与 `tags read 文件 --versioned-preview` 配套使用。桌面选区会复核载入时的文件身份。已变化的文件需要重新读取和确认。回收不处理旁挂，程序没有永久删除回退。
- `files pending` 显示尚未核实的写入及移动。仅对 `kind=write`，检查文件与备份后可执行 `files confirm 文件 --history-id N --source-version VERSION`。`--keep-current` 明确接受外部修改并保留备份，不能跨越该记录继续撤销。移动未决时须单独核对原件、目标和恢复副本。
- `migration preview 目录` 生成旧配置导入确认单，传 `migration import 目录 --preview-id ID` 执行同一计划。`settings set --input -` 可通过标准输入设置 `lastfm_api_key`。普通设置读取只返回配置状态，不返回密钥。

### 按曲处理歌词与封面

`batch preview` 和 `batch apply` 使用相同操作名和选项。可按曲导入同名歌词文件（`lyrics_import`）、导出内嵌歌词（`lyrics_export`）、清理原词（`lyrics_transform`）、提取封面（`cover_export`）或调整各曲图片（`cover_resize`）。检查 `data.items` 和 `data.failed` 后，再提交要处理的预览行。保留每行的版本、输出路径和预览参数。遇到 `requires_confirmation` 时先显式指定文件编码再生成预览。空歌词不能隐式清空原标签。

```powershell
$tracks = @($track, 'D:\音乐\曲目 02.flac')
$preview = & $cli --mode headless batch preview @tracks --operation lyrics_import | ConvertFrom-Json
$preview.data.items | Format-Table path, sidecar
$preview.data.failed | Format-Table path, code, message
if ($preview.data.items.Count -gt 0) {
    @{operation = 'lyrics_import'; items = @($preview.data.items)} |
        ConvertTo-Json -Depth 12 -Compress | & $cli --mode headless --progress batch apply --input -
}
```

### 撤销整批保存或改名

完成批量写标签或普通改名后，保留结果中的 `data.operation_id`。后续可用 `batch history` 在同一数据目录查询记录。用实际操作 ID 执行 `batch undo`。每首歌独立检查，安全项会先恢复。已变更的文件、被占用的原路径和失败原因会单独报告。已恢复项在重试时显示为 `skipped`。标签撤销恢复音频中的标签、歌词和封面。改名撤销恢复当时随音频移走的旁挂文件。

```powershell
$operations = & $cli --mode headless batch history | ConvertFrom-Json
$operations.data.operations | Format-Table operation_id, kind, created_at, items, restored
# 将 $operationId 设为要恢复的那次操作，再提交。
& $cli --mode headless --progress batch undo $operationId
```

## 封面检索和在线曲目关联

`cover search` 使用 `song`、`album` 或 `artist` 区分歌曲、专辑和艺术家。查看返回的候选和图片来源，再按任务选择和导入图片。

```powershell
& $cli --mode headless cover search '专辑名' --kind album --provider itunes
```

曲目关联使用搜索或详情结果给出的 `provider` 和 `id`。先检查匹配是否指向正确版本，再把关联写入文件。关联存于 `RIFFDEN_TRACK_REFERENCE`，普通备注继续由 `COMMENT` 字段承载。查询关联可在离线时完成，解析关联需要相应的在线来源。

```powershell
& $cli --mode headless online reference-set $track --provider $candidate.provider --id $candidate.id
& $cli --mode headless online reference $track
& $cli --mode headless online reference-resolve $track
```

用 `online reference-set 文件 --clear` 清除关联。只处理公开曲目 ID，不会解读或改写旧版网易云专用备注。在线搜索按来源使用 `online_search_limit`，`online_provider_search_limits` 中指定的来源可覆盖默认条数。下例将各来源默认条数设为 15，把 iTunes 设为 8。

```powershell
@{settings = @{online_search_limit = 15; online_provider_search_limits = @{itunes = 8}}} |
    ConvertTo-Json -Depth 5 -Compress | & $cli --mode headless settings set --input -
```

## 在现有界面观察 AI

启动桌面并选中歌曲。下例读取选区、暂存流派后提交，已有编辑草稿会保留。每一步都是独立进程，通过同一个任务标识关联。PowerShell 从标准输出解析响应，失败时结束当前流程。

```powershell
$started = & $cli --mode desktop task begin | ConvertFrom-Json
if (!$started.ok) { throw $started.error.message }
$taskId = $started.data.task_id
try {
    $selection = & $cli --task $taskId list selected | ConvertFrom-Json
    if (!$selection.ok -or !$selection.data.files.Count) { throw '请先选中音乐。' }
    $draft = & $cli --task $taskId editor set --set 'GENRE=Jazz' --draft preserve | ConvertFrom-Json
    if (!$draft.ok) { throw $draft.error.message }
    $saved = & $cli --task $taskId editor save | ConvertFrom-Json
    $saved | ConvertTo-Json -Depth 12
} finally {
    & $cli task end $taskId
}
```

在主编辑区使用 `editor get` 读取字段状态。AI 可自主选择 `--draft preserve` 保留当前草稿、`merge` 合并同一选区的编辑、`save` 先保存或 `discard` 放弃。保留的编辑与当前会话的选区关联，回到该选区后恢复。界面中的「取消任务」会让当前操作安全收尾，终止同一任务的后续调用。桌面多步任务连续空闲约十分钟后自动释放控制。

### 逐曲复核

在同一任务中依次调用下表命令，均带 `--task ID`。P 取自匹配结果的 `data.preview`，S 取自歌曲的 `track`，C 取自复核返回的 `sources` 中实际可用的候选标识。

| 操作 | 命令 |
| --- | --- |
| 生成并查看匹配 | `match preview --selected`、`match status` |
| 指定并勾选候选 | `match candidate --track S --candidate C`、`match select --track S --selected` |
| 打开现有复核窗口 | `review open --preview P --track S` |
| 播放本地音频、定位和暂停 | `playback play`、`playback seek 1500`、`playback pause` |
| 对照和替换 | `review source --candidate C`、`review replace --lines 0,2` |
| 撤销复核修改 | `review undo` |
| 仅暂存到当前匹配项 | `review stage` |
| 提交已勾选的匹配 | `match apply --preview P` |

按时间轴实际返回的行号选择片段，行号从 0 开始，定位使用毫秒。也可用 `review open --path 文件 --input candidate.json` 直接复核指定候选。用 `schema review open` 查看输入示例。需要关闭复核窗口时，`review close --draft preserve` 保留复核草稿，`--draft discard` 丢弃。

## 结果、停止和恢复

使用 `task status ID` 查询状态，`task cancel ID` 停止整次任务，`task end ID` 正常交还控制。独立 CLI 支持 Ctrl+C。已提交的操作保留，取消不会自动撤销。单次命令也能直接运行。多个进程需要一起停止时，先创建任务并在每条业务命令传入同一 ID。

| 退出码 | 状态 | 后续处理 |
| --- | --- | --- |
| 0 | `success` | 读取 `data`。查询任务时另看 `data.state`。 |
| 1 | `failed` | 检查 `error.code`、`error.message` 或逐项失败原因。 |
| 2 | `invalid` | 查看对应命令的帮助和 schema，修正参数或 JSON。 |
| 3 | `partial` | 检查已提交项、失败项和旁挂导出的实际结果，只处理未完成的部分。 |
| 4 | `unavailable` | 检查桌面、任务归属、冲突或预览失效。 |
| 5 | `uncertain` | 先查文件、操作记录与恢复状态，再决定如何处理。 |
| 130 | `cancelled` | 终止同一流程，汇报已完成与尚未完成的部分。 |

操作响应包含 `version`、`mode`、`command`、`request_id`、`task_id`、`ok` 和 `status`。批量保存还要核对 `succeeded`、`failed`、`uncertain`、`skipped`、`interrupted`、`not_started`、`unreported`，以及成功项内的 `tag_saved` 和 `exports`。`summary.written` 是实际写入数，`unchanged`、`duplicate`、`partial` 分开统计。`batch history --limit 100 --offset 100` 读取下一页，`batch cleanup --keep 1000` 只预览可清理的旧批次。桌面等待实际进度时可用 `--desktop-idle-ms` 设置空闲时限，用 `--cancel-wait-ms` 设置停止后的回执等待时间。超时仍无回执要先检查结果，不要再次提交。网络来源的可用性、第三方账号设置和系统解码器会影响实际结果。

旧脚本仍可通过 `--request 请求文件.json` 或无子命令的标准输入向核心发送单个 JSON 对象，例如 `{"command":"info"}`。旧入口直接调用核心并保留原来的响应结构。新工作流使用子命令以获得桌面联动、任务管理和细分退出码。
