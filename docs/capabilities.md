# Riffden 格式、字段与命令

版本 2.0.1，核心 ABI 1，命令目录版本 1。
此页由 `scripts/update-capabilities.py` 读取 `music-tag-cli schema` 生成。可用 `music-tag-cli schema tags set` 等命令查看参数、枚举、条件、示例与结果字段。

## 扫描与选择器支持 19 个后缀

`.aac`、`.aiff`、`.aif`、`.aifc`、`.ape`、`.dff`、`.dsf`、`.flac`、`.mpc`、`.mp3`、`.mp4`、`.m4a`、`.ogg`、`.opus`、`.wav`、`.wma`、`.wv`、`.tta`、`.tak`。

后缀只决定扫描范围。实际能否读写取决于容器和标签。用 `tags read` 查看 `capabilities`，用 `tags preview` 查看规范化值、预警和外部文件目标。TAK 支持 APEv2。MP3 可用 `tags redecode --original-bytes` 预览指定 ID3 字段，不可恢复的项见 `skipped_fields`。

## 列表共 23 列

`scan --file-field` 另支持 `any` 和 `path`。列表排序和列设置采用同一套键名。

| 键 | 名称 | 标签键 | 可按此字段筛选 |
| --- | --- | --- | --- |
| `title` | 标题 / 文件名 | TITLE | 是 |
| `name` | 文件名 | — | 是 |
| `artist` | 艺术家 | ARTIST | 是 |
| `album` | 专辑 | ALBUM | 是 |
| `albumartist` | 专辑艺术家 | ALBUMARTIST | 是 |
| `year` | 年份 | DATE | 是 |
| `track` | 音轨 | TRACKNUMBER | 是 |
| `disc` | 碟号 | DISCNUMBER | 是 |
| `genre` | 流派 | GENRE | 是 |
| `duration` | 时长 | — | 否 |
| `format` | 格式 | — | 否 |
| `bitrate` | 比特率 | — | 否 |
| `sample_rate` | 采样率 | — | 否 |
| `directory` | 目录 | — | 否 |
| `tag_formats` | 标签类型 | — | 否 |
| `composer` | 作曲 | COMPOSER | 是 |
| `lyricist` | 作词 | LYRICIST | 是 |
| `comment` | 备注 | COMMENT | 是 |
| `has_picture` | 有无封面 | — | 否 |
| `lyrics` | 歌词 | LYRICS | 是 |
| `bits_per_sample` | 位深 | — | 否 |
| `channels` | 声道 | — | 否 |
| `modified` | 修改时间 | — | 否 |

在线资料与自动匹配各自保存以下字段策略。

`COVER`、`LYRICS`、`TITLE`、`ARTIST`、`ALBUM`、`DATE`、`TRACKNUMBER`、`DISCNUMBER`、`GENRE`、`COMMENT`。

## 命令目录共 106 项

Windows 桌面控制需要已启动的会话。独立命令使用显式输入，不能使用当前选区或播放状态。自动模式在 Windows 优先连接当前数据目录的桌面实例。

| 命令 | 操作名 | Windows 独立 | Linux 独立 | 影响 |
| --- | --- | --- | --- | --- |
| `info` | `info` | 是 | 是 | read |
| `scan` | `scan` | 是 | 是 | read |
| `tags read` | `read` | 是 | 是 | read |
| `tags preview` | `save_preview` | 是 | 是 | preview |
| `batch retry` | `retry_exports` | 是 | 是 | file_write |
| `tags set` | `save` | 是 | 是 | file_write |
| `tags clear` | `save` | 是 | 是 | file_write |
| `tags history` | `history` | 是 | 是 | read |
| `tags undo` | `undo` | 是 | 是 | file_write |
| `batch history` | `batch_operations` | 是 | 是 | read |
| `batch cleanup` | `batch_cleanup` | 是 | 是 | file_write |
| `batch check` | `batch_check` | 是 | 是 | read |
| `batch undo` | `undo_batch` | 是 | 是 | file_write |
| `batch preview` | `media_batch_preview` | 是 | 是 | preview |
| `batch apply` | `media_batch_apply` | 是 | 是 | file_write |
| `files recycle` | `recycle` | 是 | 否 | file_write |
| `files pending` | `pending_moves` | 是 | 是 | read |
| `files confirm` | `confirm_write` | 是 | 是 | file_write |
| `rename preview` | `rename_preview` | 是 | 是 | preview |
| `rename apply` | `rename_apply` | 是 | 是 | file_write |
| `rename transform` | `filename_transform_preview` | 是 | 是 | preview |
| `organize preview` | `organize_preview` | 是 | 是 | preview |
| `organize apply` | `organize_apply` | 是 | 是 | file_write |
| `tags from-filename` | `filename_tags_preview` | 是 | 是 | preview |
| `tags transform` | `tags_transform_preview` | 是 | 是 | preview |
| `tags redecode` | `tags_redecode_preview` | 是 | 是 | preview |
| `tags apply` | `tags_apply` | 是 | 是 | file_write |
| `text encodings` | `text_encodings` | 是 | 是 | read |
| `text redecode` | `text_redecode` | 是 | 是 | read |
| `online search` | `search` | 是 | 是 | network |
| `online details` | `fetch_details` | 是 | 是 | network |
| `online reference` | `track_reference` | 是 | 是 | read |
| `online reference-set` | `write_track_reference` | 是 | 是 | file_write |
| `online reference-resolve` | `resolve_track_reference` | 是 | 是 | network |
| `online compose` | `source_merge_preview` | 是 | 是 | preview、network |
| `online preview` | `online_preview` | 是 | 是 | preview、network |
| `match preview` | `batch_match` | 是 | 是 | preview、network |
| `match apply` | `batch_apply` | 是 | 是 | file_write、network |
| `cover import` | `cover_import` | 是 | 是 | read |
| `cover search` | `cover_search` | 是 | 是 | network |
| `cover download` | `cover_download` | 是 | 是 | network |
| `cover export` | `cover_export` | 是 | 是 | file_write |
| `cover resize` | `cover_resize` | 是 | 是 | read |
| `lyrics transform` | `lyrics_transform` | 是 | 是 | read |
| `lyrics find` | `lyrics_find` | 是 | 是 | read |
| `lyrics timeline` | `lyrics_timeline` | 是 | 是 | read |
| `lyrics replace-lines` | `lyrics_replace_lines` | 是 | 是 | read |
| `lyrics merge` | `lyrics_merge` | 是 | 是 | read |
| `lyrics import` | `lyrics_import` | 是 | 是 | read |
| `lyrics export` | `lyrics_export` | 是 | 是 | file_write |
| `settings get` | `settings_get` | 是 | 是 | read |
| `settings set` | `settings_save` | 是 | 是 | settings_or_history_write |
| `migration preview` | `migration_preview` | 是 | 是 | preview |
| `migration import` | `migration_import` | 是 | 是 | settings_or_history_write |
| `update check` | `check_update` | 是 | 是 | network |
| `desktop instances` | `desktop_instances` | 是 | 是 | read |
| `task begin` | `task_begin` | 是 | 是 | task_state |
| `task status` | `task_status` | 是 | 是 | task_state |
| `task end` | `task_end` | 是 | 是 | task_state |
| `task cancel` | `task_cancel` | 是 | 是 | task_state |
| `window status` | `window_status` | 否 | 否 | desktop_state |
| `window show` | `window_show` | 否 | 否 | desktop_state |
| `window hide` | `window_hide` | 否 | 否 | desktop_state |
| `window folder` | `window_folder` | 否 | 否 | desktop_state、open_explorer |
| `window locate` | `window_locate` | 否 | 否 | desktop_state |
| `window details` | `window_details` | 否 | 否 | desktop_state |
| `list get` | `list_get` | 否 | 否 | desktop_state |
| `list selected` | `list_selected` | 否 | 否 | desktop_state |
| `list select` | `list_select` | 否 | 否 | desktop_state |
| `list all` | `list_all` | 否 | 否 | desktop_state |
| `list clear` | `list_clear` | 否 | 否 | desktop_state |
| `list invert` | `list_invert` | 否 | 否 | desktop_state |
| `list import` | `list_import` | 否 | 否 | desktop_state |
| `list refresh` | `list_refresh` | 否 | 否 | desktop_state |
| `list remove` | `list_remove` | 否 | 否 | desktop_state |
| `list filter` | `list_filter` | 否 | 否 | desktop_state |
| `list sort` | `list_sort` | 否 | 否 | desktop_state |
| `list columns` | `list_columns` | 否 | 否 | desktop_state |
| `editor get` | `editor_get` | 否 | 否 | desktop_state |
| `editor set` | `editor_set` | 否 | 否 | desktop_state |
| `editor save` | `editor_save` | 否 | 否 | desktop_state、file_write |
| `editor discard` | `editor_discard` | 否 | 否 | desktop_state |
| `editor history` | `editor_history` | 否 | 否 | desktop_state |
| `editor cover` | `editor_cover` | 否 | 否 | desktop_state、file_write_on_export |
| `editor lyrics` | `editor_lyrics` | 否 | 否 | desktop_state、file_write_on_export |
| `online stage` | `online_stage` | 否 | 否 | desktop_state、network |
| `online compose-stage` | `source_merge_stage` | 否 | 否 | desktop_state |
| `match status` | `match_status` | 否 | 否 | desktop_state |
| `match select` | `match_select` | 否 | 否 | desktop_state |
| `match candidate` | `match_candidate` | 否 | 否 | desktop_state |
| `match stage` | `match_stage` | 否 | 否 | desktop_state、network |
| `review open` | `review_open` | 否 | 否 | desktop_state、network |
| `review status` | `review_status` | 否 | 否 | desktop_state |
| `review source` | `review_source` | 否 | 否 | desktop_state、network |
| `review select` | `review_select` | 否 | 否 | desktop_state |
| `review replace` | `review_replace` | 否 | 否 | desktop_state |
| `review edit` | `review_edit` | 否 | 否 | desktop_state |
| `review undo` | `review_undo` | 否 | 否 | desktop_state |
| `review stage` | `review_stage` | 否 | 否 | desktop_state |
| `review close` | `review_close` | 否 | 否 | desktop_state |
| `playback status` | `playback_status` | 否 | 否 | desktop_state |
| `playback play` | `playback_play` | 否 | 否 | desktop_state |
| `playback pause` | `playback_pause` | 否 | 否 | desktop_state |
| `playback seek` | `playback_seek` | 否 | 否 | desktop_state |
| `playback volume` | `playback_volume` | 否 | 否 | desktop_state |
| `playback follow` | `playback_follow` | 否 | 否 | desktop_state |

## 退出状态

| 退出码 | 状态 |
| --- | --- |
| 0 | `success` |
| 1 | `failed` |
| 2 | `invalid` |
| 3 | `partial` |
| 4 | `unavailable` |
| 5 | `uncertain` |
| 130 | `cancelled` |
