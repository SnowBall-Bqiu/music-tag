# Riffden · 下一版发布说明草稿 / Draft release notes

[中文说明](../../README.md) · [English guide](../../README.en.md) · [已发布的双语说明 / Published notes](v2.0.0.md)

## 中文

**给每首歌一个小窝。ฅ(•ω•)ฅ**

这份草稿介绍当前源码中的改动。新版本尚未发布，[上次发布的程序包](https://github.com/SnowBall-Bqiu/music-tag/releases/tag/v2.0.0)保持原样。

- **首次直接展示版权声明。** 桌面会自动显示当前语言的声明全文，滚动到底后才能选择“仅使用本地功能”或“确认并继续”。随时可以退出或关闭窗口。交互式终端按回车翻页，输入 `q` 退出。末页输入 `y`、`yes` 或 `确认` 允许联网，输入 `l`、`local` 或 `本地` 仅使用本地功能。末页直接回车或输入其他内容会退出。
- **选择一次，以后不再提醒。** 桌面与交互式终端在同一数据目录共用已保存的选择。可在“关于与隐私”重新查看声明或更改选择。仅本地模式也会阻止更新检查。使用随包 Skill 时，AI 在每个新任务开始前都应说明资料权利和联网范围。
- **把资料和封面分开核对。** 酷狗的歌曲与专辑检索、酷我的专辑与艺人图片、QQ 音乐的搜索建议都有调整。在线候选可能缺图或只包含部分信息。选中后请先核对发行版本和封面，再保存。
- **更新与封面可分开连接。** 更新检查在符合条件的连接故障下可通过 GitHub 官方发行页核对版本。更新服务和封面档案库可以分别指定代理。网络限制、限流和个人密钥要求仍可能影响单个来源。详见[连接说明](../../README.md#更新与连接)。

Riffden 是采用 Rust 与 WinUI 3 开发的开源、本地优先的音乐标签编辑与音乐库整理工具。部分功能设计和操作流程参照了 vinlxc 开发的[《音乐标签》（MusicTag）](https://www.cnblogs.com/vinlxc/p/11347744.html)，感谢原作者带来的设计启发。Riffden 独立开发和维护，与原作者及其产品无官方隶属、合作或授权关系，与各音乐平台无官方隶属、合作、赞助或背书关系。

项目采用 [AGPL-3.0-only](../../LICENSE)，`music-tag-taglib` 保留 MIT 许可。音乐、歌词、译文和封面的权利归各自权利人所有。请查阅[版权声明](../../COPYRIGHT.md)、[隐私与联网说明](../../PRIVACY.md)以及[资料来源和使用条件](../../README.md#在线资料来源)。版权投诉与联系请发邮件至 [report@bqiu.net](mailto:report@bqiu.net)。

## English

**A cozy little home for every song you love.**

This draft describes changes in the current source tree. A new release is still pending. The [previously published downloads](https://github.com/SnowBall-Bqiu/music-tag/releases/tag/v2.0.0) are unchanged.

- **Read the copyright notice on first use.** The desktop app automatically displays the full notice in the current language. Scroll to the end to enable **Use local features only** and **Confirm and continue**. You can quit or close the window at any time. In the interactive terminal, press Enter to advance through the notice or type `q` to quit. On the last page, enter `y`, `yes` or `确认` to allow network access, or `l`, `local` or `本地` for local features only. A blank or unrecognized response on that page exits the operation.
- **Choose once.** Once saved, your choice carries over to future launches of the desktop app and interactive CLI in the same data directory. You can reread the notice or change your choice under **About and privacy**. Local-only mode also blocks update checks. AI tools using the bundled Skill must explain content rights and the scope of network use at the start of each new task.
- **Review metadata and artwork separately.** This update revises KuGou track and album searches, Kuwo album and artist images, and QQ Music suggestions. Some results may have missing pictures or incomplete information. Check the edition and cover before saving.
- **Manage update and artwork connections separately.** After eligible connection failures, Riffden can check the version using GitHub’s official release page. Updates and Cover Art Archive can use separate proxies. Network restrictions, rate limits and API key requirements may still affect individual sources. See [connection guidance](../../README.en.md#updates-and-connectivity).

Riffden is an open-source, local-first music tag editor and library organizer built with Rust and WinUI 3. Some features and workflows draw on the design of [《音乐标签》 (MusicTag)](https://www.cnblogs.com/vinlxc/p/11347744.html), developed by vinlxc. Thank you, vinlxc, for the inspiration. Riffden is independently developed and maintained. It has no official affiliation, partnership or authorization relationship with the original author or product. Music platforms are independent of Riffden and do not partner with, sponsor or endorse it.

The project uses [AGPL-3.0-only](../../LICENSE). The `music-tag-taglib` crate retains its MIT license. Rights in music, lyrics, translations and artwork remain with their respective holders. Read the [copyright notice](../../COPYRIGHT.en.md), [privacy statement](../../PRIVACY.md) and [source terms](../../README.en.md#online-sources). For copyright reports or questions, email [report@bqiu.net](mailto:report@bqiu.net).
