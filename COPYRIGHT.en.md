# Riffden copyright and third-party content notice

[中文](COPYRIGHT.md) · [Privacy and network use](PRIVACY.md) · [Software license](LICENSE)

## Project and acknowledgments

Riffden is an open-source, local-first tool for editing music tags and organizing music libraries. It uses Rust and WinUI 3. You can edit tags, organize files, manage lyrics and artwork locally, and look up online information when needed.

Some features and workflows draw on the design of [《音乐标签》 (MusicTag)](https://www.cnblogs.com/vinlxc/p/11347744.html), developed by vinlxc. We thank vinlxc for creating and sharing that work. Riffden is developed and maintained independently. It has no official affiliation or partnership with vinlxc or MusicTag and is not an officially authorized edition of MusicTag.

## Software and component licenses

Riffden's project code is licensed under the [GNU Affero General Public License, version 3 only](LICENSE) (`AGPL-3.0-only`). Subject to its terms, you may use the software, including commercially, and modify and redistribute it. When distributing the software or making a modified version available to users over a network, check the applicable requirements for preserving notices and providing corresponding source code. This notice imposes no additional restrictions on the rights granted by the open-source license.

The `music-tag-taglib` Rust crate retains its MIT license. TagLib, zlib, utfcpp, OpenCC and other third-party components and dictionaries retain their respective licenses. In the source repository, the component notice is at `scripts/THIRD-PARTY-NOTICES.txt`. A release package includes `THIRD-PARTY-NOTICES.txt`, `DEPENDENCIES.txt` and `licenses/` at its root. For source code and build scripts, see the version or commit matching the build in the [project repository](https://github.com/SnowBall-Bqiu/music-tag).

## Third-party material, services and trademarks

Rights in compositions, recordings, lyrics, translations, album covers, artist images and trademarks remain with their respective holders. Riffden's software license grants no rights to this material or to third-party trademarks. Open data remains subject to its own terms.

Riffden has no official affiliation, partnership, sponsorship or endorsement relationship with the services below. Platform and product names and trademarks identify the sources. Some interfaces are unofficial. Providers may change access requirements, availability or interfaces. See [Privacy and network use](PRIVACY.md) for the information sent during a lookup.

| Source | Material and terms |
| --- | --- |
| [NetEase Cloud Music](https://music.163.com/) | Unofficial interfaces provide track, album and artist information, artwork and, where available, lyrics and translations. |
| [QQ Music](https://y.qq.com/) | Unofficial interfaces provide track, album and artist information, images and, where available, lyrics and translations. Some searches may return only a short list of suggestions. |
| [KuGou Music](https://www.kugou.com/) | Unofficial interfaces provide track and album information, covers and, where available, lyrics and translations. |
| [Kuwo Music](https://www.kuwo.cn/) | Unofficial interfaces provide track, album and artist information, images and lyrics. When the source does not identify translations, Riffden preserves lines with the same timestamp without assigning languages or guessing which is the original. |
| [MusicBrainz](https://musicbrainz.org/) | Core database entries are released under CC0. The rest of the database is licensed under CC BY-NC-SA 3.0 (Attribution, NonCommercial, ShareAlike). See the [MusicBrainz data license](https://musicbrainz.org/doc/About/Data_License). |
| [Cover Art Archive](https://coverartarchive.org/) | This [joint project of MusicBrainz and the Internet Archive](https://musicbrainz.org/doc/Cover_Art_Archive) provides cover images hosted by the [Internet Archive](https://archive.org/). Image rights are separate from the MusicBrainz database licenses. |
| [Apple iTunes](https://itunes.apple.com/) | Apple and iTunes are trademarks of Apple Inc. The [iTunes Search API](https://performance-partners.apple.com/search-api) provides track and album information, store links and artwork. Apple limits the use of promotional assets such as album art to promoting the corresponding content and requires, among other conditions, a nearby approved badge linking directly to the relevant store page. See [Apple's conditions](https://developer.apple.com/library/archive/documentation/AudioVideo/Conceptual/iTuneSearchAPI/). Attribution or a link alone does not authorize saving, embedding, exporting or redistributing an image. |
| [Last.fm](https://www.last.fm/) | Music data provided by Last.fm. Use your own authorized application API key for music metadata and available images through the [Last.fm API](https://www.last.fm/api). Follow its [terms of service](https://www.last.fm/api/tos). |
| [VGMdb](https://vgmdb.net/) | Album and track information, sometimes including cover links, comes through [vgmdb.info](https://vgmdb.info/). This [third-party service](https://github.com/hufman/vgmdb) operates independently of VGMdb and may be unavailable. |

## Responsible use and release contents

Use Riffden to organize local files you are entitled to process. Before copying, adapting, embedding, exporting or sharing material, check the relevant rights, open licenses, source terms and applicable law. Access to search results or previews does not grant unrestricted reuse. Without permission or another lawful basis, please do not copy or distribute third-party content, build collections of it in bulk or exploit it commercially. Respect sign-in, payment and other access controls.

Riffden release packages do not distribute unauthorized music, lyrics collections or artwork libraries, and contain no user credentials or personal data. A portable installation that has been used may contain personal settings, file paths, history and full audio backups. Use a clean release package when sharing the software.

## Copyright reports and contact

Email [report@bqiu.net](mailto:report@bqiu.net). To help us investigate, please include the following where possible.

- The work, material or trademark involved and the rights you claim.
- Specific files, URLs, versions, features or steps to reproduce the issue.
- Relevant evidence of ownership or authority to act on the rightsholder's behalf.
- Your requested remedy and a way to reach you.

Redact unrelated personal information. Keep sensitive evidence out of public issues. Please do not send passwords, API keys or entire music libraries. We will review the report promptly and take appropriate action.
