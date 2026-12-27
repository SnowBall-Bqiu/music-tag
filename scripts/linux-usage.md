# Riffden CLI · Linux x86_64

适用于使用 glibc 的 Linux x86_64，构建基线为 Debian 12（Bookworm）。需要系统的 glibc、libgcc 和 libstdc++。解压后保留 `music-tag-cli` 与 `libmusic_tag_native.so` 在同一目录，运行时无需 Docker、Rust 或图形桌面。

## 开始使用

将压缩包和校验文件放入同一目录后执行以下命令。

```sh
sha256sum -c MusicTag-Linux-x64.tar.gz.sha256
tar -xzf MusicTag-Linux-x64.tar.gz
cd MusicTag-Linux-x64
./music-tag-cli --help
./music-tag-cli info
./music-tag-cli schema tags set
```

默认将设置、数据库、备份和日志放在可执行文件旁边。程序目录只读或多人共用时，每次调用都用同一个可写的 `--data-dir`。下例使用用户自己的数据目录，并读取指定目录中的音乐。

```sh
export RIFFDEN_CLI="$PWD/music-tag-cli"
state="$HOME/.local/share/riffden"
"$RIFFDEN_CLI" --data-dir "$state" scan "$HOME/Music" --recursive
"$RIFFDEN_CLI" --data-dir "$state" tags read "$HOME/Music/示例.wav"
```

## 使用前确认

首次在交互式终端中执行操作时，版权声明会自动按页展示。按回车翻页，输入 `q` 可随时退出。到达末页后，输入 `y`、`yes` 或 `确认` 启用在线功能，输入 `l`、`local` 或 `本地` 仅使用本地功能。末页直接回车、关闭输入或输入其他内容会取消本次操作（退出码 130）。保存选择后，在同一数据目录下不再提醒。帮助与 `schema` 无需确认。

使用非交互式管道时保持 JSON 协议，未选择时仍可按请求联网。AI 使用随包 Skill 须在每个新任务前告知。选择仅本地后，命令行和桌面都会阻止音乐资料、封面及更新请求。

需要切换时，使用相同的 `--data-dir`，向 `settings set --input -` 传入 `{"settings":{"network_choice":"local"}}`。将 `local` 改为 `online` 允许联网，改为 `ask` 则下次人工使用时重新询问。

## Agent 与自动化

- 随包提供 [Riffden Skill](skills/riffden/SKILL.md) 和[使用说明](skills/riffden/references/usage.md)。将程序绝对路径传给 Agent，或让它继承 `RIFFDEN_CLI`。
- 使用 UTF-8 路径。Linux 自动采用独立模式。通过 `schema` 的 `available`、`available_modes` 和 `unavailable_reason` 识别本平台命令。桌面选区、播放器和 Windows 回收站仅在 Windows 可用。简繁转换采用 OpenCC，适用于文件名、标签和译文。批量匹配时直接传文件路径和匹配数据。
- 多步操作从 `task begin` 取得 `data.task_id`，每次业务调用带 `--task ID`。结束用 `task end ID`，中止用 `task cancel ID`。取消不会撤销已经提交的修改。用 `tags history 文件` 查看备份，按需用 `tags undo 文件` 恢复。
- 标签修改直接写入音频。批量操作先预览，再检查返回的 `status` 和失败项。使用 `--progress` 查看进度，标准输出保留 JSON。
- 用 `batch preview` 和 `batch apply` 逐首导入、清理或导出歌词，提取或调整封面。按 `operation_id` 运行 `batch undo ID` 可撤销标签保存和普通改名。冲突项保留，重试会跳过已经恢复的文件。独立导出的文件不会随标签撤销被删除。
- TAK 支持 APEv2 标签读取、写入和清空。旧编码 MP3 可用 `tags redecode --original-bytes` 指定字段和原始编码进行预览。在线歌词译文通过 OpenCC 转换简繁，可在 Linux 使用。

## 预览、输出与恢复

- `tags preview` 可以列出写入内容与旁挂目标。提交相同参数时传 `--preview-id ID` 可验证预览。改名、标签转换和归档均须提交完整的已核对预览行。
- 默认不覆盖旧文件。`lyrics export` 和 `cover export` 只在明确确认覆盖时使用 `--overwrite`。全清采用 `tags clear 文件 --clear-all`，注意省略字段的 `tags clear 文件` 也会全清内嵌标签。
- `scan --no-use-preferences` 忽略已保存的筛选规则。`--skip-hardlinks` 可以跳过多硬链接音频，避免替换式写入使各路径指向不同内容。
- `files pending` 用于核对未决写入、撤销或移动。退出码 5 时先保留所有副本。退出码 3 时检查每项的 `tag_saved` 和 `exports`。仅将回执提供的 `retry` 对象放入 `{"items":[...]}` 后传给 `batch retry --input -`。
- Last.fm 密钥保存于用户配置目录下的 `Riffden/credentials`。目录权限为 0700，凭据权限为 0600。复制程序数据不会迁移密钥。

## 更新检查与在线封面

运行 `./music-tag-cli update check` 可以查询 GitHub 正式版。`source` 为 `github_api` 时使用了发行接口，为 `github_releases_latest` 时使用了同一仓库的正式版页面。命令只返回版本信息，不下载更新。

如果本机能访问 GitHub 而容器或 WSL 失败，可在运行 CLI 的 Linux 环境用 `getent ahosts api.github.com github.com` 查看解析结果。回环地址只指向当前网络环境。宿主机上的本地服务不一定能从容器访问。封面档案库的图片还可能从 `coverartarchive.org` 跳转至 `archive.org`，只连通前者不足以下载图片。

需要指定网络出口时，可以仅为启动程序的进程设置 `RIFFDEN_UPDATE_PROXY`（GitHub 更新）或 `RIFFDEN_CAA_PROXY`（封面档案库）。只接受可信且可从当前环境访问的 HTTP 或 HTTPS 代理地址，省略账号、密码、路径、查询串和片段。`NO_PROXY` 仍然有效。未设置时沿用默认网络设置。其他音乐源不使用这两项专用设置。

## 第三方内容与版权投诉

Riffden 与各音乐平台没有官方隶属或合作关系。音乐、歌词和专辑封面等内容的权利归各自权利人所有。详见[版权声明](COPYRIGHT.md)、[English notice](COPYRIGHT.en.md)和[隐私说明](PRIVACY.md)。版权投诉与联系请发邮件至 [report@bqiu.net](mailto:report@bqiu.net)。

## 随包组件

Riffden 采用 [AGPL-3.0-only](LICENSE)。music-tag-taglib 保留 MIT 许可。[随包声明](THIRD-PARTY-NOTICES.txt)列出源码位置和第三方组件。

原生桥静态链接 TagLib 2.3.2 和 zlib 1.3.2。对应源码见 [TagLib](https://taglib.org/releases/taglib-2.3.2.tar.gz) 和 [zlib](https://github.com/madler/zlib/releases/download/v1.3.2/zlib-1.3.2.tar.gz)，授权文件见 `licenses/`。
简繁转换使用 opencc-fmmseg，相关词典与授权声明见 `licenses/OpenCC/`。
