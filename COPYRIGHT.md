# Riffden 版权与第三方内容声明

[English](COPYRIGHT.en.md) · [隐私与联网说明](PRIVACY.md) · [软件许可证](LICENSE)

## 项目与致谢

Riffden 是一款采用 Rust 和 WinUI 3 的开源音乐标签与音乐库整理工具。它采用本地优先的设计，你可以在本机编辑标签、整理文件、管理歌词和封面，也可以按需查询在线资料。

部分功能设计与操作流程参照了 vinlxc 开发的[《音乐标签》（MusicTag）](https://www.cnblogs.com/vinlxc/p/11347744.html)。感谢 vinlxc 在音乐标签整理工具方面的工作与分享。Riffden 独立开发和维护，与 vinlxc 及《音乐标签》无官方隶属、合作或授权关系。

## 软件与组件许可

Riffden 项目代码采用 [GNU Affero 通用公共许可证第 3 版](LICENSE)（`AGPL-3.0-only`）。在遵守许可证的条件下，你可以使用软件，包括商业使用，也可以修改和分发软件。分发软件或通过网络向用户提供修改版时，请核对许可证关于保留声明、提供对应源代码等适用要求。本声明不对开源许可证授予的权利附加限制。

`music-tag-taglib` Rust 组件保留原有的 MIT 许可。TagLib、zlib、utfcpp、OpenCC 及其他第三方组件和词典各自适用其许可证。源码仓库中的组件声明位于 `scripts/THIRD-PARTY-NOTICES.txt`。发行包根目录提供 `THIRD-PARTY-NOTICES.txt`、`DEPENDENCIES.txt` 和 `licenses/`。可在[项目仓库](https://github.com/SnowBall-Bqiu/music-tag)按构建对应的版本或提交查找源码与构建脚本。

## 第三方资料、服务与商标

音乐作品与录音、歌词、译文、专辑封面、艺人图片和商标等权利归各自权利人所有。Riffden 的软件许可证不授予这些第三方内容或商标的使用权。开放数据适用各自的授权或许可条件。

Riffden 与下列平台及服务提供方无官方隶属、合作、赞助或背书关系。平台名称、产品名称和商标仅用于标识来源。部分接口为非官方接口，服务方可能调整接口、访问条件或可用范围。各来源的查询方式和发送的数据见[隐私与联网说明](PRIVACY.md)。

| 来源 | 资料与使用条件 |
| --- | --- |
| [网易云音乐](https://music.163.com/) | 通过非官方接口查询曲目、专辑、艺术家、封面和可用的歌词及译文。 |
| [QQ 音乐](https://y.qq.com/) | 通过非官方接口查询曲目、专辑、歌手、图片和可用的歌词及译文。部分搜索可能只返回有限的联想结果。 |
| [酷狗音乐](https://www.kugou.com/) | 通过非官方接口查询曲目、专辑、封面和可用的歌词及译文。 |
| [酷我音乐](https://www.kuwo.cn/) | 通过非官方接口查询曲目、专辑、艺术家、图片和歌词。若来源没有标明译文，程序保留同一时间的多行内容，不自行认定原文或译文。 |
| [MusicBrainz](https://musicbrainz.org/) | 核心数据库资料采用 CC0，其余数据库资料适用 CC BY-NC-SA 3.0（署名、非商业性使用、相同方式共享）。详见 [MusicBrainz 数据许可](https://musicbrainz.org/doc/About/Data_License)。 |
| [Cover Art Archive](https://coverartarchive.org/) | 这是 [MusicBrainz 与 Internet Archive 合作的封面档案](https://musicbrainz.org/doc/Cover_Art_Archive)。图片由 [Internet Archive](https://archive.org/) 托管，版权单独适用。MusicBrainz 的数据库许可不涵盖这些图片。 |
| [Apple iTunes](https://itunes.apple.com/) | Apple 和 iTunes 是 Apple Inc. 的商标。通过 [iTunes Search API](https://performance-partners.apple.com/search-api) 查询曲目、专辑、商店链接和封面。Apple 对封面等推广素材的使用设有限制，包括仅推广对应内容、在素材附近放置经认可且直达相应商店条目的徽章等。[具体条件](https://developer.apple.com/library/archive/documentation/AudioVideo/Conceptual/iTuneSearchAPI/)适用于相关素材。仅署名或附上链接不构成保存、嵌入、导出或再分发图片的授权。 |
| [Last.fm](https://www.last.fm/) | Music data provided by Last.fm. 使用 [Last.fm API](https://www.last.fm/api) 查询音乐资料和可用图片时，需自备有权使用的应用 API Key，并遵守其[服务条款](https://www.last.fm/api/tos)。 |
| [VGMdb](https://vgmdb.net/) | 专辑和曲目资料经第三方 [vgmdb.info](https://vgmdb.info/) 解析服务获取，可能包含封面链接。[该服务](https://github.com/hufman/vgmdb)独立于 VGMdb，可能无法访问。 |

## 合理使用与发布内容

请依法整理你有权处理的本地文件。复制、改编、嵌入、导出或分享资料前，请核对相关权利、开放许可、来源条款和适用法律。能在线检索或预览一项资料，并不意味着可以任意复用。没有相应授权或其他合法依据时，请勿复制或传播第三方内容、批量建立资料库或将其用于商业目的。请勿规避登录、付费、访问控制或其他平台限制。

Riffden 的项目发行包不分发未经授权的音乐、歌词库或封面库，也不附带用户凭据或个人数据。运行后的便携目录可能包含个人设置、文件路径、历史记录和完整音频备份。分享软件时，请使用干净的发行包。

## 版权投诉与联系

请发邮件至 [report@bqiu.net](mailto:report@bqiu.net)。为便于核实，请尽量提供以下信息。

- 涉及的作品、资料或商标，以及你主张的权利。
- 具体文件、链接、版本、功能或可复现的操作步骤。
- 必要的权属证明或代理授权证明。
- 期望的处理方式及可回复的联系方式。

请遮盖无关个人信息，勿在公开 Issue 中张贴敏感证明材料，也无需发送账号密码、API Key 或完整曲库。我们会尽快核实，并根据情况采取适当措施。
