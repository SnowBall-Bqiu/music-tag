# Music Tag online providers

The crate queries MusicBrainz, iTunes, NetEase Music and QQ Music, with legacy adapters for Kugou, Kuwo, Last.fm and VGMdb. It does not bundle legacy native DLL credentials, cookies or login tokens. Last.fm requires the user's application API key. VGMdb uses the third-party vgmdb.info adapter used by v1. Unpublished and third-party endpoints are marked experimental.

`search(query, providers)` combines successful results and reports each failed provider separately. Provider IDs are `musicbrainz`, `itunes`, `netease`, `qq`, `kugou`, `kuwo`, `lastfm`, and `vgmdb`; an empty provider list at this low-level API selects the original four. The application rejects an explicitly empty selection. `search_with_options` and `fetch_details_with_credentials` accept the optional Last.fm key. MusicBrainz/iTunes have no lyric API, so lyrics remain absent. Optional lyric failures return warnings alongside usable metadata.

`download_cover(url)` permits only HTTPS artwork domains used by these providers, checks every redirect, enforces 5-second connection / 12-second total timeouts and a streaming 12 MiB limit, and rejects bodies without an image signature. Successful artwork is cached for 30 minutes with a 32 MiB memory budget. Search JSON has a 4 MiB streaming limit. Missing artwork and service failures are shown separately from usable tags. Cancelling the caller's future cancels its HTTP operations; no provider task is detached.

MusicBrainz requests are spaced by at least 1.1 seconds and iTunes requests by 3.1 seconds across calls in the process. QQ/NetEase use a 300 ms minimum interval. Each source defaults to 15 results. The global and per-source settings accept limits from 1 to 50. Queries are limited to 512 characters. The iTunes storefront is currently US.

Eligible read-only GETs make up to three attempts for transient transport failures and HTTP 502–504. MusicBrainz also handles HTTP 429. A numeric `Retry-After` up to ten seconds sets a minimum delay. Longer or unparsed delays stop retries. The initial queue wait is separate from the request budget of 22 seconds for MusicBrainz, 25 seconds for general metadata and 12 seconds for artwork or updates. A certificate mismatch, missing image or oversized body is terminal. Successful JSON responses are cached for ten minutes. The User-Agent identifies this repository. Filling an existing MusicBrainz/iTunes search record does not request the same metadata again; an optional cover timeout does not prevent filling the selected tags.

## Validation

From the project root run `python scripts/test-live-metadata.py <cli>` to check public metadata and images without user credentials, audio or lyrics. The detailed report separates each provider's response. Add `--release-check` to require a stable release query and a byte-identical image round trip from a direct album result. The [release verification report](../../docs/riffden-release-recheck-2026-12-27.md) distinguishes the default Docker network, an isolated routing check and the GitHub-hosted Linux run. The older smoke-test results below describe earlier builds.

Run `cargo test -p music-tag-providers` for synthetic parser fixtures, input validation and localhost HTTP mocks (valid JSON, changed API shape, denied requests, rate limiting, invalid JSON and both declared/chunked oversize responses). Fixtures contain invented metadata and no copyrighted lyric text.

Run `cargo test -p music-tag-providers live_search_details_and_artwork -- --ignored --nocapture` explicitly for a live smoke test. It contacts all four services, fetches first-result details, verifies lyrics for QQ/NetEase, and downloads covers for iTunes/QQ/NetEase. It is ignored in ordinary CI because network access and platform availability vary.

On 2026-10-31, the initial Rust live smoke passed: all four sources returned 15 real search results and successful song details; NetEase and QQ returned lyrics; iTunes, NetEase and QQ covers downloaded and passed image-signature validation. The seven ordinary tests also passed. A later live run again passed MusicBrainz, iTunes and NetEase, but QQ returned provider code `2001`. QQ anonymous access is therefore intermittent and must not be presented as guaranteed: the crate reports this as a provider error while preserving successful results from the other sources. An obsolete QQ `soso` endpoint returned HTTP 500 in a separate probe and is not used.

## Protocol references

- [MusicBrainz API](https://musicbrainz.org/doc/MusicBrainz_API) and its linked rate-limiting rules: HTTPS recording search, recording lookup, meaningful User-Agent and request spacing.
- [Apple iTunes Search API](https://developer.apple.com/library/archive/documentation/AudioVideo/Conceptual/iTuneSearchAPI/Searching.html): `search`, `lookup`, song entities, country and approximately 20 calls per minute.
- NetEase: HTTPS `music.163.com/api/search/get/web`, `/api/song/detail/`, `/api/song/lyric`, verified against platform responses.
- QQ: HTTPS `u.y.qq.com/cgi-bin/musicu.fcg`, `music.search.SearchCgiService/DoSearchForQQMusicDesktop` and `music.pf_song_detail_svr/get_song_detail_yqq`; HTTPS lyric endpoint at `c.y.qq.com`, verified against platform responses.
