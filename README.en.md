# Riffden

![Riffden wordmark](branding/Riffden/riffden-wordmark.png)

**[简体中文](README.md) · [English](README.en.md)**

**File index**

| Topic | Files |
| --- | --- |
| Getting started | [中文说明](README.md) · [English guide](README.en.md) · [v2.0.0 release notes](docs/releases/v2.0.0.md) · [Downloads and checksums](https://github.com/SnowBall-Bqiu/music-tag/releases/tag/v2.0.0) · [Linux guide](scripts/linux-usage.md) |
| Rights and privacy | [Software license](LICENSE) · [中文版权声明](COPYRIGHT.md) · [Copyright notice](COPYRIGHT.en.md) · [Privacy and network use](PRIVACY.md) · [Third-party notices](scripts/THIRD-PARTY-NOTICES.txt) |
| Usage and automation | [Formats and commands](docs/capabilities.md) · [Riffden Skill](skills/riffden/SKILL.md) · [Examples](skills/riffden/references/usage.md) |
| Development and tests | [WinUI development](apps/MusicTag.WinUI/README.md) · [Provider implementation](crates/music-tag-providers/README.md) · [Testing](TESTING.md) · [GitHub Actions](https://github.com/SnowBall-Bqiu/music-tag/actions) |

**Contents**

[Overview](#overview) · [Download and verify](#download-and-verify) · [First use and privacy](#first-use-and-privacy) · [Edit and organize](#edit-and-organize) · [Online sources](#online-sources) · [Matching and artwork](#matching-and-artwork) · [Review with the player](#review-with-the-player) · [CLI and automation](#cli-and-automation) · [Save and recover](#save-and-recover) · [Updates and connectivity](#updates-and-connectivity) · [Build and test](#build-and-test) · [Acknowledgments and copyright](#acknowledgments-and-copyright)

## Overview

**A cozy little home for every song you love.**

Riffden is an open-source, local-first music tag editor and library organizer built with Rust and WinUI 3. Work offline to fill in album tags, adjust the timing of local lyrics, manage artwork and rename or move files by their tags. For online lookups, choose your sources and review the matches before saving.

Windows x64 includes a desktop app and a command-line tool. The interface supports Simplified Chinese, Traditional Chinese and English. Linux x64 includes a standalone CLI. Both share the same Rust core. A **riff** is a short musical phrase. A **den** is a place for your collection. The [Riffden mark](branding/Riffden/README.md) brings together the letter R, a file tab and a record groove.

## Download and verify

**If you installed the original v2.0.0 build (`d78dfb6`), download the reissue manually.** The tag and version number are still `v2.0.0`, so the app won’t flag this as an update. Get both the archive for your platform and its matching `.sha256` file from the [GitHub release page](https://github.com/SnowBall-Bqiu/music-tag/releases/tag/v2.0.0). Linux users also need fresh copies of both files even though the filenames are unchanged. See the [bilingual release notes](docs/releases/v2.0.0.md).

| Platform | Package | Checksum |
| --- | --- | --- |
| Windows x64 desktop and CLI | [Riffden-2.0.0-win-x64.zip](https://github.com/SnowBall-Bqiu/music-tag/releases/download/v2.0.0/Riffden-2.0.0-win-x64.zip) | [ZIP SHA-256](https://github.com/SnowBall-Bqiu/music-tag/releases/download/v2.0.0/Riffden-2.0.0-win-x64.zip.sha256) |
| Linux x64 CLI | [MusicTag-Linux-x64.tar.gz](https://github.com/SnowBall-Bqiu/music-tag/releases/download/v2.0.0/MusicTag-Linux-x64.tar.gz) | [TAR.GZ SHA-256](https://github.com/SnowBall-Bqiu/music-tag/releases/download/v2.0.0/MusicTag-Linux-x64.tar.gz.sha256) |

**Windows** — Save the ZIP and its checksum in the same folder. Open PowerShell there, verify the archive and extract it into a new writable directory. Run `MusicTag.WinUI.exe` from that directory. The `MusicTag` filenames preserve compatibility with existing installations and scripts.

```powershell
$zip = 'Riffden-2.0.0-win-x64.zip'
$expected = (Get-Content -LiteralPath "$zip.sha256" -Raw).Trim().Split(' ')[0]
if ((Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash -ne $expected) {
    throw 'SHA-256 mismatch'
}
Expand-Archive -LiteralPath $zip -DestinationPath .\Riffden-2.0.0-reissue
```

**Linux** — Use a glibc-based x86_64 distribution with glibc, libgcc and libstdc++. The build targets Debian 12 as a baseline. Place both fresh downloads in a new directory and use `tar` to preserve executable permissions. Keep `music-tag-cli` and `libmusic_tag_native.so` together.

```sh
sha256sum -c MusicTag-Linux-x64.tar.gz.sha256 &&
  tar -xzf MusicTag-Linux-x64.tar.gz &&
  cd MusicTag-Linux-x64 &&
  ./music-tag-cli --help
```

**Before upgrading**, close the old app, back up its entire folder and extract the new package separately. Keep the original installation until you have migrated settings, the database, backups and pending recovery records and verified that history and restoration work. A used portable folder can contain private preferences and complete audio backups. Distribute clean packages only.

## First use and privacy

On first use, Riffden displays the full [copyright notice](COPYRIGHT.en.md) automatically in the current language. **Once you reach the end and make a choice, Riffden remembers it and won’t ask again on subsequent launches.** The desktop app and interactive CLI share that choice in the same data directory. See [Privacy and network use](PRIVACY.md) for details about requests and local data.

- **Windows desktop** — Scroll to the end of the notice to enable **Use local features only** and **Confirm and continue**. You can exit or close the window at any time. If you leave without choosing, the notice appears again next time.
- **Interactive terminal** — The notice appears one page at a time. Press Enter to advance or type `q` to quit. The choices below become available on the last page. On that page, pressing Enter without a response or entering any other value exits the operation. Help and `schema` need no confirmation.

| Desktop button | Input on the last page | Effect |
| --- | --- | --- |
| Use local features only | `l`, `local` or `本地` | Organize local files while blocking online lookups, artwork requests and update checks |
| Confirm and continue | `y`, `yes` or `确认` | Allow online features, including GitHub checks if startup update checks are enabled |

Under **About and privacy**, you can select **View copyright notice** to read it again or change your network choice. On either platform, save the following as `settings.json` and run `music-tag-cli settings set --input settings.json` from the program directory with the appropriate `.\` or `./` prefix. Set `network_choice` to `local` for local features only, `online` to allow network access or `ask` to prompt again.

```json
{"settings":{"network_choice":"local"}}
```

**Pipes and AI calls use the JSON protocol without an interactive prompt. If you have yet to make a choice, noninteractive online commands can still access the network.** To restrict automation, set `local` in the data directory the task will use. At the start of **each new task**, before reading a library or calling the CLI, an AI using the [Riffden Skill](skills/riffden/SKILL.md) must explain third-party rights, how to report concerns, whether the task needs network access and which services it would contact. The AI must respect your choice. It must never confirm on your behalf or bypass a refusal.

Online lookups can send search terms, item identifiers and image requests to the selected services. Depending on settings, queries can include a filename, artist or album. Last.fm requests require your own application key. Keep keys, passwords and session credentials out of AI conversations and public logs. Update checks contact GitHub. See [Privacy and network use](PRIVACY.md) for details.

## Edit and organize

1. **Add music.** Drop files or folders into the window or use the file picker. The list lasts for the current session. Adding paths preserves unsaved edits. **Reload** rereads just the listed files. Riffden does not watch folders, restore the list on startup or import legacy `.dat` directory lists.
2. **Edit tags.** The editor groups basic tags, lyrics and artwork on the right. **Keep** preserves each track’s existing value, **Write** sets a new value and **Clear** removes the field. Select an entire album to change its album name while keeping each track’s title. Batch tools include find and replace, letter case, whitespace cleanup and Chinese script conversion.
3. **Work with lyrics and artwork.** Import, export, retime or normalize lyrics. Import images from files or other audio tracks, open the original artwork and adjust size, format or quality. MP4 and M4A store the image data only. The save result flags unsupported picture types and descriptions.
4. **Rename and organize.** Press F2 to rename a file, Enter to confirm or Esc to cancel. Generate filenames from tags or use templates and regular expressions to extract tags from filenames. When moving tracks into folders, include matching lyrics and JPG, PNG, GIF, WebP or BMP sidecars. Generate and review a fresh preview after changing the selection or options, or if a preview fails.
5. **Remove or recycle.** Removing a track from the list leaves its file on disk. On Windows, sending a file to the Recycle Bin requires confirmation and keeps sidecars and backups. A failed recycle operation never falls back to permanent deletion.

The scanner recognizes [19 audio extensions](docs/capabilities.md). Actual read and write support depends on the container and tags. You can filter out MP4 and M4A files with a confirmed video track. Files of uncertain type stay in the list. Both platforms read, write and clear APEv2 tags on TAK files. Use `tags redecode --original-bytes` to preview recoverable MP3 ID3 fields. OpenCC converts filenames, tags and lyric translations between Simplified and Traditional Chinese.

## Online sources

Eight music providers are selectable. The table describes what the current application can process when a service supplies it. Missing images or translations, regional restrictions, service changes and rate limits can affect results. Cover Art Archive is listed separately as the artwork service used with MusicBrainz.

| Source | Connection | Metadata | Artwork or images | Lyrics | Separate translations |
| --- | --- | --- | --- | --- | --- |
| [MusicBrainz](https://musicbrainz.org/) | [Official API](https://musicbrainz.org/doc/MusicBrainz_API) | Yes | Via Cover Art Archive | — | — |
| [Apple iTunes](https://itunes.apple.com/) | [Official Search API](https://performance-partners.apple.com/search-api) | Yes | Album artwork | — | — |
| [NetEase Cloud Music](https://music.163.com/) | Unofficial | Yes | Yes | Yes | When supplied |
| [QQ Music](https://y.qq.com/) | Unofficial | Yes | Yes | Yes | When supplied |
| [KuGou Music](https://www.kugou.com/) | Unofficial | Yes | Yes | Yes | When supplied |
| [Kuwo Music](https://www.kuwo.cn/) | Unofficial | Yes | Yes | Yes | Lines sharing a timestamp are kept together |
| [Last.fm](https://www.last.fm/) | [Official API](https://www.last.fm/api), your own API key | Yes | When supplied | — | — |
| [VGMdb](https://vgmdb.net/) | Via the third-party [vgmdb.info](https://vgmdb.info/) service | Albums and tracklists | When supplied | — | — |
| [Cover Art Archive](https://coverartarchive.org/) | [Official API](https://musicbrainz.org/doc/Cover_Art_Archive/API) by release ID | — | Release covers | — | — |

- **MusicBrainz** releases its core database under CC0. The rest of the database uses CC BY-NC-SA 3.0. Check the [data license](https://musicbrainz.org/doc/About/Data_License) for attribution, noncommercial use and share-alike conditions.
- **[Cover Art Archive](https://musicbrainz.org/doc/Cover_Art_Archive)** is a joint project of MusicBrainz and the [Internet Archive](https://archive.org/). Image rights are separate from the database licenses. Publicly accessible covers may still be under copyright.
- **Apple and iTunes** are [trademarks of Apple Inc.](https://www.apple.com/legal/intellectual-property/trademark/appletmlist.html) Visit the [iTunes Store](https://www.apple.com/itunes/) or follow an item’s store link. Apple’s [conditions for promotional content](https://performance-partners.apple.com/search-api) limit album artwork and other promotional assets to promoting the corresponding content and require a nearby approved badge linking directly to the item in the store, among other conditions. Attribution or a link alone does not authorize saving, embedding, exporting or distributing images.
- **[Music data provided by Last.fm.](https://www.last.fm/)** Use [your own application key](https://www.last.fm/api/account/create), preserve source links and follow the [Last.fm API terms](https://www.last.fm/api/tos).
- The four unofficial integrations may receive anonymous access errors. QQ suggestions carry a separate label. Kuwo preserves lines with the same timestamp without guessing which is the translation. The [VGMdb adapter](https://github.com/hufman/vgmdb) relies on a third-party service. Album performers are never automatically assigned to individual tracks.

Riffden has no official affiliation or partnership with these platforms and services. They do not sponsor or endorse Riffden. Their names and marks belong to their respective owners. See the [third-party content notice](COPYRIGHT.en.md).

## Matching and artwork

**Online metadata** and **Auto match** each remember separate settings for ten fields — artwork, lyrics, title, artist, album, year, track, disc, genre and comment. Choose which fields to enable, where to write them and whether to overwrite existing values. The controls rearrange in narrow windows and scroll when space is limited.

- Store lyrics and artwork in tags, matching sidecar files or both. Other fields go into tags. When filling blanks, Riffden rereads each file before saving to preserve populated fields and existing sidecars. Your explicit edits take precedence.
- **Online metadata** brings candidates into the editor. Click **Save tags** to write them. With **Auto match**, generate a preview, review your choices and click **Save checked matches**. Set source priorities per field and see where each value came from. Batch matching expands to other providers only when you choose to combine sources. Uncertain track or release matches stay separate.
- **Find artwork online** supports track, album and artist queries. Some sources find albums by the artist, while others filter track results. Check the preview before you choose **Add to editor**. A preview requires a successful image download. If artwork is unavailable, select another source or import a local image.
- Choose original lyrics, translations, separate lines, a combined line, translation first or staggered timing. Skip lyrics for titles marked as backing tracks or instrumentals. Auto match allows 1–12 concurrent requests, with a default of 4 shared across searches, details and artwork for the entire batch. Provider rate limits still apply.

## Review with the player

1. In the Windows **Batch auto match** preview, click **Review** next to a track or right-click and choose **Review with player…**. Compare local tags, proposed values, artwork and lyrics using the field and source settings from the current match.
2. The player reads only local audio. Play, pause, adjust the volume or drag the progress bar. Double-click a timed line to seek. **Follow playback** highlights and scrolls to the current line without changing your manual selection. In a smaller window, the content scrolls while playback controls stay at the bottom.
3. Under **Reference lyrics (loaded on demand)**, select the original local lyrics or an online candidate. Changing sources updates only the comparison view. Select one or more timed passages and choose **Replace selected intervals from this source**. Gaps between selected passages stay untouched. The app reports missing timing or reference text.
4. Use **Undo lyric edit** or **Edit complete lyrics**. Select lines again after an edit. **Confirm and stage** records changes in the current match and releases the player. Return to the batch window and click **Save checked matches** to write the files. Before closing, you can stage, discard or continue reviewing. Clearing lyrics requires an additional confirmation.
5. Confirmed manual edits override existing lyrics for that track using your selected tag or sidecar destinations. Viewing and confirming without edits preserves existing lyrics. When the lyrics field is disabled, you can still play and inspect the track. Enable lyrics and reopen the review to edit them.

The player uses `Windows.Media.Playback.MediaPlayer`. Playback depends on the installed Windows media components and codecs. If playback fails, you can still review readable tags and lyrics.

## CLI and automation

**Windows** — The CLI connects by default to an open desktop session that uses the same data directory. Track selections, edits, matching, review and playback appear in that window. Use `--mode headless` with explicit file paths to work independently. These examples show help, inspect command arguments, list sessions, read the current selection and scan a directory. Reading the selection requires an open desktop session.

```powershell
.\music-tag-cli.exe --help
.\music-tag-cli.exe schema tags set
.\music-tag-cli.exe desktop instances
.\music-tag-cli.exe list selected
.\music-tag-cli.exe --mode headless scan 'D:\Music' --recursive
```

**Linux** — Use explicit paths in standalone mode. You can scan, read and write tags and lyrics, match tracks, rename files, organize folders, restore backups and control tasks. Desktop selections, playback and the system Recycle Bin are Windows-only features. Consult `available` in `schema` for each command. For read-only or shared installations, pass the same writable `--data-dir` on every invocation.

```sh
state="$HOME/.local/share/riffden"
./music-tag-cli --data-dir "$state" scan "$HOME/Music" --recursive
./music-tag-cli --data-dir "$state" tags read "$HOME/Music/Example.flac"
```

**Batch operations and AI** — Generate a per-track plan with `batch preview` and pass complete, reviewed successful rows to `batch apply`. Use `online reference-set` to store a source and public track identifier. For a multistep task, obtain an ID with `task begin`, pass the same `--task ID` on each operation and finish with `task end ID`. AI tools can manage drafts and save changes within the scope you authorize. Click **Cancel task** or run `task cancel ID` to stop further work. Undo any committed changes separately.

Riffden accepts UTF-8 JSON on standard input, `--input -` and the existing `--request` interface. The package includes the [Riffden Skill](skills/riffden/SKILL.md) and [command examples](skills/riffden/references/usage.md). Check `schema` on the actual executable for supported commands.

## Save and recover

By default, data lives next to the running executable, including `MusicTag.settings.json`, `MusicTag.db`, `backups/`, `cache/` and `logs/`. Last.fm keys are stored separately using the current user’s DPAPI on Windows or a private user directory on Linux. Check the key configuration when migrating or switching accounts. Never copy someone else’s credentials.

| Goal | Procedure and safeguards |
| --- | --- |
| Verify before saving | `tags preview` shows normalized values, container restrictions and sidecar actions. Pass the same arguments with `--preview-id ID` to `tags set` to reject a stale preview. Riffden edits and verifies a copy before replacing the original. |
| Clear tags | `tags clear FILE --tag TITLE` removes only the title. **Both `tags clear FILE --clear-all` and `tags clear FILE` without fields remove all embedded tags and artwork.** External files stay in place. |
| Recover failed exports | Lyric and image file extensions must match the data. Existing files are protected by default. Use `--overwrite` only after approving a replacement. On partial success, inspect `tag_saved` and `exports`, then pass only the returned `retry` items to `batch retry`. |
| Inspect history and undo | **History** shows backup availability and field changes before and after each save. Older records without saved values identify comparisons against current values. Page through `batch history` for a save or rename operation ID. Run `batch check ID`, then `batch undo ID` to restore safe items. Retry the same ID after resolving conflicts. Standalone exports remain on disk. By default, `batch cleanup` previews completed older batches that can no longer be undone. |
| Recover interrupted work | Same-volume moves create records in `move-recovery/`. Cross-volume moves also verify the copy. After an interruption or exit code 5, check `files pending` and keep every recovery copy. After inspection, `files confirm` with the history ID and current file version can reconcile the record without changing the audio. |
| Import older settings | Run `migration preview DIRECTORY`, then `migration import DIRECTORY --preview-id ID` for supported settings and history. Explicit preferences in the new installation take precedence, including deliberately selected defaults. |

## Updates and connectivity

With network access enabled, `music-tag-cli update check` checks GitHub for a stable release. It never downloads or installs an update. The app tries the release API first. After eligible connection or gateway failures, it can verify the version tag using GitHub’s official release page. Certificate failures, access denials and rate limits are reported. The check compares version numbers. Download this same-version reissue manually from the [release page](https://github.com/SnowBall-Bqiu/music-tag/releases/tag/v2.0.0).

- If both `api.github.com` and `github.com` resolve to `127.0.0.1` inside Docker or WSL, the loopback address may point only to that environment. Local services on the host may be unreachable. Check DNS and proxy settings where the CLI runs.
- The [cover archive service](https://musicbrainz.org/doc/Cover_Art_Archive/API) can redirect images to `archive.org`. A successful lookup does not guarantee an image download. A connection timeout and a release with no artwork have different causes.
- To specify a proxy just for the running process, use `RIFFDEN_UPDATE_PROXY` for updates or `RIFFDEN_CAA_PROXY` for Cover Art Archive and its images. Both accept trusted HTTP or HTTPS proxy URLs without credentials, paths, queries or fragments. `NO_PROXY` still applies. Leave them unset for default networking. Riffden does not enable disabled system proxies, modify hosts files or disable certificate checks. See [connection guidance](scripts/linux-usage.md#更新检查与在线封面).

## Build and test

Rust handles tags, network requests, file operations, backups, history and settings. The desktop app uses C# and XAML with a UTF-8 JSON C ABI to the Rust core. Dependencies include TagLib 2.3.2, Tokio, reqwest, rustls, serde, SQLite, rusqlite, image, regex, encoding_rs and tracing. The UI uses .NET 10, Windows App SDK 1.8 and CommunityToolkit.Mvvm.

**Windows x64** — Install the .NET 10 SDK, Rust MSVC toolchain, Visual Studio C++ Build Tools, Windows SDK and CMake. The first build downloads and verifies the TagLib and zlib sources. Run these commands in PowerShell from the repository root. The second starts a development preview.

```powershell
./scripts/build.ps1 -Configuration Debug
./scripts/dev.ps1 -NoInitialBuild
```

The preview script watches C# and XAML files, rebuilds after a save and reopens the window. It waits for you to handle unsaved edits. Use `-PreviewDirectory apps/MusicTag.WinUI/.build/preview` to isolate output. For XAML Hot Reload that preserves window state, use the full Visual Studio debugger. See the [WinUI development guide](apps/MusicTag.WinUI/README.md).

For distribution, run `./scripts/build.ps1 -Configuration Release`. Each build uses a separate folder under `dist/releases/`. Use `-PackageDirectory` to select a new or empty output folder. The script remaps compiler paths, checks the output for local directories and verifies `App.xbf`, `MainWindow.xbf`, `MatchReviewWindow.xbf` and `MusicTag.WinUI.pri`. Distribute the generated ZIP and its SHA-256 file.

**Linux x64** — With Docker Desktop configured for Linux containers, run `./scripts/build-linux.ps1`. It builds and tests the standalone CLI and creates `MusicTag-Linux-x64/`, a TAR.GZ archive and its SHA-256 file under `dist/releases/`. The extracted CLI runs without Docker, Rust or a graphical desktop.

Tests and packaging for this reissue run on [GitHub Actions](https://github.com/SnowBall-Bqiu/music-tag/actions). See [TESTING.md](TESTING.md) for the procedures. Historical records cover [feature migration](apps/MusicTag.WinUI/MIGRATION_STATUS.md), [95 findings and 31 planned items](docs/riffden-fixes-2026-12-27.md) and [verification of the original v2.0.0 build](docs/riffden-release-recheck-2026-12-27.md). The checksums and test results in that report apply only to the original build. Verify the new package with the freshly downloaded `.sha256` file.

## Acknowledgments and copyright

Some features and workflows in Riffden draw on the design of [《音乐标签》 (MusicTag)](https://www.cnblogs.com/vinlxc/p/11347744.html), developed by vinlxc. Thank you, vinlxc, for the inspiration. Riffden is independently developed and maintained. It has no official affiliation, partnership or authorization relationship with vinlxc or MusicTag. We also thank the open-source maintainers, data contributors and users who share their feedback.

The current project code is licensed under the [GNU Affero General Public License, version 3 only](LICENSE) (`AGPL-3.0-only`). The [`music-tag-taglib` crate](crates/music-tag-taglib/Cargo.toml) retains its MIT license. Third-party libraries, components and dictionaries retain their own licenses. See the [third-party notices](scripts/THIRD-PARTY-NOTICES.txt).

The software license grants no rights to music, lyrics, translations, artwork or other third-party material. Use only content you have permission to process and follow the source’s terms. See the [Chinese copyright notice](COPYRIGHT.md), [English copyright notice](COPYRIGHT.en.md) and [Privacy and network use](PRIVACY.md). For copyright reports or questions, email [report@bqiu.net](mailto:report@bqiu.net).
