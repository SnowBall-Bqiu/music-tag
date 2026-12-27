//! Additional v1 providers. Their unpublished endpoints remain experimental.
//! Last.fm uses a caller-supplied application key. VGMdb uses the same third-party
//! vgmdb.info adapter as v1; it is not described as an official VGMdb API.
//! No credentials, cookies, native DLL keys or playable audio are bundled here.

use super::{
    Completeness, LyricNeeds, ProviderInfo, ProviderResponse, SearchResult, decode_lyric_entities,
};
use reqwest::{Client, Url};
use serde_json::Value;
use std::{
    collections::{BTreeSet, HashSet},
    sync::OnceLock,
    time::Duration,
};
use tokio::{sync::Mutex, time::Instant};

const VGMDB_NOTICE: &str =
    "VGMdb 资料经旧版使用的第三方 vgmdb.info 解析服务获取，服务可用性与结构可能变化。";
type ProviderResult<T> = Result<T, String>;

pub fn canonical_provider(provider: &str) -> Option<&'static str> {
    match provider.trim().to_ascii_lowercase().as_str() {
        "kugou" | "酷狗" | "酷狗音乐" => Some("kugou"),
        "kuwo" | "酷我" | "酷我音乐" => Some("kuwo"),
        "lastfm" | "last.fm" => Some("lastfm"),
        "vgmdb" => Some("vgmdb"),
        _ => None,
    }
}

pub fn available_providers() -> Vec<ProviderInfo> {
    [
        ("kugou", "酷狗音乐", true),
        ("kuwo", "酷我音乐", true),
        ("lastfm", "Last.fm（需 API key）", false),
        ("vgmdb", "VGMdb（第三方接口）", false),
    ]
    .into_iter()
    .map(|(id, name, supports_lyrics)| ProviderInfo {
        id: id.into(),
        name: name.into(),
        supports_lyrics,
        supports_cover: true,
        experimental: true,
    })
    .collect()
}

pub async fn search(
    client: &Client,
    provider: &str,
    query: &str,
    lastfm_api_key: Option<&str>,
    limit: usize,
) -> ProviderResult<ProviderResponse<Vec<SearchResult>>> {
    let provider = canonical_provider(provider).ok_or("不支持的数据源")?;
    let query = query.trim();
    if query.is_empty() || query.chars().count() > 512 {
        return Err("搜索词不能为空，且不得超过 512 个字符".into());
    }
    tokio::time::timeout(Duration::from_secs(28), async {
        let mut response = match provider {
            "kugou" => search_kugou(client, query, limit)
                .await
                .map(ProviderResponse::complete),
            "kuwo" => kuwo::search(client, query, limit)
                .await
                .map(ProviderResponse::complete),
            "lastfm" => search_lastfm(client, query, lastfm_api_key, limit)
                .await
                .map(ProviderResponse::complete),
            "vgmdb" => vgmdb::search(client, query, limit).await,
            _ => unreachable!(),
        }?;
        response.value.truncate(limit);
        for song in &response.value {
            cache_song(song.clone(), 0, response.completeness).await;
        }
        Ok(response)
    })
    .await
    .map_err(|_| format!("{provider} 搜索超时，已停止等待；可保留其他来源的搜索结果"))?
}

pub async fn fetch_details(
    client: &Client,
    provider: &str,
    id: &str,
    include_lyrics: bool,
    lastfm_api_key: Option<&str>,
) -> ProviderResult<ProviderResponse<SearchResult>> {
    let provider = canonical_provider(provider).ok_or("不支持的数据源")?;
    if id.is_empty() || id.len() > 4096 || id.contains('\0') {
        return Err("无效的歌曲 ID".into());
    }
    let cached = cached_song(provider, id).await;
    tokio::time::timeout(Duration::from_secs(28), async {
        match provider {
            "kugou" => details_kugou(client, id, include_lyrics.into(), cached).await,
            "kuwo" => details_kuwo(client, id, include_lyrics, cached).await,
            "lastfm" => details_lastfm(client, id, lastfm_api_key)
                .await
                .map(ProviderResponse::complete),
            "vgmdb" => {
                if let Some(cached) = cached {
                    return Ok(ProviderResponse {
                        value: cached.song,
                        completeness: cached.completeness,
                    });
                }
                vgmdb::details(client, id)
                    .await
                    .map(ProviderResponse::complete)
            }
            _ => unreachable!(),
        }
    })
    .await
    .map_err(|_| format!("{provider} 详情请求超时，已有搜索资料仍可使用"))?
}

#[derive(Clone)]
struct CachedSong {
    song: SearchResult,
    duration_ms: u64,
    time: Instant,
    completeness: Completeness,
}
static CACHE: OnceLock<Mutex<Vec<CachedSong>>> = OnceLock::new();

async fn cache_song(song: SearchResult, duration_ms: u64, completeness: Completeness) {
    let bytes = super::response_cache::song_bytes(&song);
    const BUDGET: usize = 8 * 1024 * 1024;
    if bytes > BUDGET {
        return;
    }
    let mut entries = CACHE.get_or_init(|| Mutex::new(Vec::new())).lock().await;
    entries.retain(|entry| entry.time.elapsed() < Duration::from_secs(600));
    let mut total = entries
        .iter()
        .map(|c| super::response_cache::song_bytes(&c.song))
        .sum::<usize>();
    while total + bytes > BUDGET {
        total -= super::response_cache::song_bytes(&entries.remove(0).song);
    }
    if let Some(entry) = entries
        .iter_mut()
        .find(|entry| entry.song.provider == song.provider && entry.song.id == song.id)
    {
        if duration_ms > 0 {
            entry.duration_ms = duration_ms;
        }
        entry.song = song;
        entry.time = Instant::now();
        entry.completeness = completeness;
    } else {
        if entries.len() >= 128 {
            entries.remove(0);
        }
        entries.push(CachedSong {
            song,
            duration_ms,
            time: Instant::now(),
            completeness,
        });
    }
}

async fn cached_song(provider: &str, id: &str) -> Option<CachedSong> {
    CACHE
        .get_or_init(|| Mutex::new(Vec::new()))
        .lock()
        .await
        .iter()
        .find(|entry| {
            entry.song.provider == provider
                && entry.song.id == id
                && entry.time.elapsed() < Duration::from_secs(600)
        })
        .cloned()
}

fn fallback_song(mut cached: CachedSong, warning: String) -> ProviderResponse<SearchResult> {
    cached.song.warnings.push(warning);
    ProviderResponse {
        value: cached.song,
        completeness: Completeness::Partial,
    }
}

async fn json(
    client: &Client,
    provider: &str,
    url: &str,
    params: &[(&str, &str)],
) -> ProviderResult<Value> {
    let referer = match provider {
        "kugou" => "https://www.kugou.com/",
        "kuwo" => "https://www.kuwo.cn/",
        "lastfm" => "https://www.last.fm/",
        _ => "https://vgmdb.net/",
    };
    let request = client
        .get(url)
        .header("Referer", referer)
        .header("Accept", "application/json")
        .query(params)
        .timeout(Duration::from_secs(8));
    let bytes = super::http::get(
        request,
        provider,
        super::MAX_JSON_BYTES,
        Duration::from_secs(12),
    )
    .await
    .map_err(|err| format!("{provider}：{}", err.message()))?;
    super::parse_json(&bytes).map_err(|message| format!("{provider}：{message}"))
}

mod kugou;

async fn search_kugou(
    client: &Client,
    query: &str,
    limit: usize,
) -> ProviderResult<Vec<SearchResult>> {
    kugou::search(client, kugou::Kind::Song, query, limit).await
}

pub(super) async fn kugou_artwork(
    client: &Client,
    kind: &str,
    query: &str,
    limit: usize,
) -> ProviderResult<Vec<SearchResult>> {
    if kind != "album" {
        return Ok(Vec::new());
    }
    kugou::search(client, kugou::Kind::Album, query, limit).await
}

async fn details_kugou(
    client: &Client,
    id: &str,
    needs: LyricNeeds,
    cached: Option<CachedSong>,
) -> ProviderResult<ProviderResponse<SearchResult>> {
    if !hash_id(id) {
        return Err("酷狗歌曲 hash 必须是 32 位十六进制".into());
    }
    // The older detail endpoint can return lyrics even for a metadata-only
    // selection. A search hit already supplies the fields used by the editor.
    if !needs.original
        && !needs.translation
        && let Some(mut hit) = cached
    {
        hit.song.lyrics = None;
        hit.song.translated_lyrics = None;
        return Ok(ProviderResponse {
            value: hit.song,
            completeness: hit.completeness,
        });
    }
    let detail = json(
        client,
        "kugou",
        "https://wwwapi.kugou.com/yy/index.php",
        &[("r", "play/getdata"), ("hash", id)],
    )
    .await
    .and_then(|root| {
        require_success(&root, "status", 1, "酷狗详情接口拒绝匿名请求，可能需要登录")?;
        let item = root.get("data").ok_or("酷狗详情缺少 data")?;
        let hash = string(item, &["hash"]);
        if !hash.is_empty() && !hash.eq_ignore_ascii_case(id) {
            return Err("酷狗返回的歌曲编号与请求不符".into());
        }
        let title = string(item, &["song_name", "audio_name"]);
        if title.is_empty() {
            return Err("酷狗未返回歌曲标题，接口可能需要登录".into());
        }
        Ok(SearchResult {
            provider: "kugou".into(),
            id: id.into(),
            title,
            duration_ms: number(item, &["timelength"]).filter(|ms| *ms > 0),
            artists: split_artists(&string(item, &["author_name"])),
            album: string(item, &["album_name"]),
            year: year(&string(item, &["publish_date"])),
            cover_url: image_url(&string(item, &["img"])),
            lyrics: if needs.original {
                nonempty(string(item, &["lyrics"]))
            } else {
                None
            },
            url: Some(format!("https://www.kugou.com/song/#hash={id}")),
            ..Default::default()
        })
    });
    let cached_duration = cached.as_ref().and_then(|entry| {
        entry
            .song
            .duration_ms
            .or(Some(entry.duration_ms).filter(|ms| *ms > 0))
    });
    let mut completeness = Completeness::Complete;
    let mut song = match (detail, cached) {
        (Ok(mut detail), Some(cached)) => {
            fill_missing(&mut detail, &cached.song);
            detail
        }
        (Ok(detail), None) => detail,
        (Err(error), Some(cached)) => {
            let fallback = fallback_song(cached, format!("酷狗详情未刷新，保留搜索资料：{error}"));
            completeness = fallback.completeness;
            fallback.value
        }
        (Err(error), None) => return Err(error),
    };
    song.duration_ms = song.duration_ms.or(cached_duration);
    let duration = song.duration_ms.unwrap_or_default();
    if needs_kugou_lyrics(&song, needs) {
        let duration = duration.to_string();
        match json(
            client,
            "kugou",
            "https://m3ws.kugou.com/api/v1/krc/get_krc",
            &[
                ("keyword", &song.title),
                ("hash", id),
                ("timelength", &duration),
            ],
        )
        .await
        {
            Ok(root) => {
                apply_kugou_lyrics(&mut song, &root, needs);
                if needs.original && song.lyrics.is_none() {
                    song.warnings
                        .push("酷狗未返回可用 LRC；加密 KRC 不会当作普通歌词写入".into());
                }
            }
            Err(error) => {
                completeness = Completeness::Partial;
                song.warnings
                    .push(format!("酷狗歌词获取失败，歌曲资料仍可使用：{error}"));
            }
        }
    }
    cache_song(song.clone(), duration, completeness).await;
    Ok(ProviderResponse {
        value: song,
        completeness,
    })
}

fn needs_kugou_lyrics(song: &SearchResult, needs: LyricNeeds) -> bool {
    (needs.original
        && song
            .lyrics
            .as_deref()
            .is_none_or(|text| text.trim().is_empty()))
        || (needs.translation
            && song
                .translated_lyrics
                .as_deref()
                .is_none_or(|text| text.trim().is_empty()))
}

fn apply_kugou_lyrics(song: &mut SearchResult, root: &Value, needs: LyricNeeds) {
    // A supplementary translation must never replace the already selected
    // original. Align the ordered translation against that original's times.
    if needs.original
        && song
            .lyrics
            .as_deref()
            .is_none_or(|text| text.trim().is_empty())
    {
        song.lyrics = root
            .pointer("/data/lrc")
            .and_then(Value::as_str)
            .and_then(|value| nonempty(decode_lyric_entities(value)));
    }
    if needs.translation
        && song
            .translated_lyrics
            .as_deref()
            .is_none_or(|text| text.trim().is_empty())
        && let Some(translations) = root.pointer("/data/landata").and_then(Value::as_array)
    {
        song.translated_lyrics = translations
            .iter()
            .filter(|item| number(item, &["type"]) == Some(1))
            .find_map(|item| {
                song.lyrics
                    .as_deref()
                    .and_then(|original| kugou_translation(original, &string(item, &["content"])))
            });
    }
}

fn kugou_translation(original: &str, content: &str) -> Option<String> {
    // v1's landata type=1 stores a bracketed, ordered translation list rather
    // than LRC. It must match the original's distinct timestamp count exactly.
    let content = content.trim().strip_prefix('[')?.strip_suffix(']')?;
    let translations = content
        .split(',')
        .map(|item| {
            item.trim()
                .strip_prefix('[')?
                .strip_suffix(']')
                .map(str::trim)
        })
        .collect::<Option<Vec<_>>>()?;
    let mut times = BTreeSet::new();
    for line in original.lines() {
        let mut remaining = line.trim_start();
        while let Some(after) = remaining.strip_prefix('[') {
            let end = after.find(']')?;
            let tag = &after[..end];
            let Some((minutes, seconds)) = tag.split_once(':') else {
                break;
            };
            let Some(minutes) = minutes
                .parse::<u64>()
                .ok()
                .filter(|minutes| *minutes <= 1440)
            else {
                break;
            };
            let Some(seconds) = seconds
                .parse::<f64>()
                .ok()
                .filter(|seconds| seconds.is_finite() && (0.0..60.0).contains(seconds))
            else {
                break;
            };
            times.insert(minutes * 60_000 + (seconds * 1000.0).round() as u64);
            remaining = &after[end + 1..];
        }
    }
    if times.len() != translations.len() || times.is_empty() {
        return None;
    }
    nonempty(
        times
            .into_iter()
            .zip(translations)
            .map(|(ms, text)| {
                format!(
                    "[{:02}:{:02}.{:03}]{}",
                    ms / 60_000,
                    ms / 1000 % 60,
                    ms % 1000,
                    text
                )
            })
            .collect::<Vec<_>>()
            .join("\n"),
    )
}

pub(super) mod kuwo;

async fn details_kuwo(
    client: &Client,
    id: &str,
    include_lyrics: bool,
    cached: Option<CachedSong>,
) -> ProviderResult<ProviderResponse<SearchResult>> {
    if !kuwo::valid_id(id) {
        return Err("无效的酷我歌曲编号".into());
    }
    if !include_lyrics {
        return kuwo::metadata_only(client, id, cached).await;
    }
    let root = match json(
        client,
        "kuwo",
        "https://m.kuwo.cn/newh5/singles/songinfoandlrc",
        &[("musicId", id)],
    )
    .await
    {
        Ok(root) => root,
        Err(error) => {
            return cached
                .map(|entry| fallback_song(entry, format!("酷我详情未刷新，保留搜索资料：{error}")))
                .ok_or(error);
        }
    };
    let data = root
        .get("data")
        .ok_or("酷我详情响应缺少 data，接口可能受限")?;
    let info = &data["songinfo"];
    let mut song = SearchResult {
        provider: "kuwo".into(),
        id: id.into(),
        title: string(info, &["songName", "name", "songname"]),
        artists: split_artists(&string(info, &["artist", "artistName"])),
        album: string(info, &["album", "albumName"]),
        year: year(&string(info, &["releaseDate", "publishDate"])),
        cover_url: kuwo::album_cover(info),
        url: Some(format!("https://www.kuwo.cn/play_detail/{id}")),
        ..Default::default()
    };
    if let Some(cached) = cached {
        fill_missing(&mut song, &cached.song);
        song.duration_ms = cached.song.duration_ms;
    }
    if song.title.is_empty() {
        return Err("酷我未返回歌曲详情；匿名接口可能受限".into());
    }
    if let Some(lines) = data.get("lrclist").and_then(Value::as_array) {
        let mut original = Vec::new();
        let mut seen = HashSet::new();
        let mut multiline = false;
        for line in lines.iter().take(20_000) {
            let time = string(line, &["time"])
                .parse::<f64>()
                .ok()
                .filter(|time| time.is_finite() && (0.0..=86_400.0).contains(time));
            let text = decode_lyric_entities(&string(line, &["lineLyric"]));
            if let Some(time) = time {
                if text.trim().is_empty() {
                    continue;
                }
                let ms = (time * 1000.0).round() as u64;
                let formatted = format!(
                    "[{:02}:{:02}.{:03}]{}",
                    ms / 60_000,
                    ms / 1000 % 60,
                    ms % 1000,
                    text
                );
                if !seen.insert(ms) {
                    multiline = true;
                }
                original.push(formatted);
            }
        }
        song.lyrics = nonempty(original.join("\n"));
        if multiline {
            song.warnings.push(
                "酷我同一时间的多行歌词已原样保留，接口未标明原文/译文关系，未自动推断".into(),
            );
        }
    }
    if song.lyrics.is_none() {
        song.warnings
            .push("酷我未返回可用歌词，歌曲资料仍可使用".into());
    }
    cache_song(song.clone(), 0, Completeness::Complete).await;
    Ok(ProviderResponse::complete(song))
}

pub(super) fn lastfm_key(key: Option<&str>) -> ProviderResult<&str> {
    key.map(str::trim)
        .filter(|key| {
            !key.is_empty() && key.len() <= 128 && key.bytes().all(|c| c.is_ascii_alphanumeric())
        })
        .ok_or(
            "Last.fm 官方接口需要应用 API key；请在设置中填入自己的 key，旧程序内置 key 不会被复用"
                .into(),
        )
}
pub(super) async fn lastfm_json(
    client: &Client,
    method: &str,
    params: &[(&str, &str)],
    key: &str,
) -> ProviderResult<Value> {
    let mut args = vec![("method", method), ("format", "json"), ("api_key", key)];
    args.extend_from_slice(params);
    let root = json(
        client,
        "lastfm",
        "https://ws.audioscrobbler.com/2.0/",
        &args,
    )
    .await?;
    lastfm_response(root)
}

fn lastfm_response(root: Value) -> ProviderResult<Value> {
    if let Some(value) = root.get("error") {
        // Never echo a service message that may contain the complete request or key.
        return Err(
            match value.as_u64().or_else(|| value.as_str()?.parse().ok()) {
                Some(10) => "Last.fm API key 无效，请检查设置（错误码 10）".into(),
                Some(26) => "Last.fm API key 已停用（错误码 26）".into(),
                Some(29) => "Last.fm 请求频率受限，请稍后重试（错误码 29）".into(),
                Some(code) => format!("Last.fm 请求失败（错误码 {code}）"),
                None => "Last.fm 返回了无法识别的错误".into(),
            },
        );
    }
    Ok(root)
}

async fn search_lastfm(
    client: &Client,
    query: &str,
    key: Option<&str>,
    limit: usize,
) -> ProviderResult<Vec<SearchResult>> {
    let key = lastfm_key(key)?;
    let page_size = limit.to_string();
    let root = lastfm_json(
        client,
        "track.search",
        &[("track", query), ("limit", &page_size)],
        key,
    )
    .await?;
    let tracks = root
        .pointer("/results/trackmatches/track")
        .ok_or("Last.fm 响应缺少 trackmatches")?;
    let items = if let Some(array) = tracks.as_array() {
        array.iter().collect::<Vec<_>>()
    } else if tracks.is_object() {
        vec![tracks]
    } else {
        return Err("Last.fm 曲目列表格式无效".into());
    };
    let mut songs = Vec::new();
    for item in items.into_iter().take(limit) {
        let title = string(item, &["name"]);
        let artist = string(item, &["artist"]);
        if title.is_empty() || artist.is_empty() {
            continue;
        }
        songs.push(SearchResult {
            provider: "lastfm".into(),
            id: serde_json::to_string(&[&artist, &title]).map_err(|error| error.to_string())?,
            title,
            artists: vec![artist],
            cover_url: lastfm_image(item),
            url: public_url(&string(item, &["url"]), &["last.fm"]),
            ..Default::default()
        });
    }
    Ok(songs)
}
async fn details_lastfm(
    client: &Client,
    id: &str,
    key: Option<&str>,
) -> ProviderResult<SearchResult> {
    let key = lastfm_key(key)?;
    let identity: [String; 2] =
        serde_json::from_str(id).map_err(|_| "Last.fm ID 必须是搜索结果提供的艺术家/歌曲组合")?;
    if identity
        .iter()
        .any(|part| part.trim().is_empty() || part.chars().count() > 512)
    {
        return Err("无效的 Last.fm 歌曲标识".into());
    }
    let root = lastfm_json(
        client,
        "track.getInfo",
        &[
            ("artist", &identity[0]),
            ("track", &identity[1]),
            ("autocorrect", "1"),
        ],
        key,
    )
    .await?;
    let track = root.get("track").ok_or("Last.fm 未找到歌曲详情")?;
    let album = &track["album"];
    let title = string(track, &["name"]);
    if title.is_empty() {
        return Err("Last.fm 歌曲详情没有标题".into());
    }
    Ok(SearchResult {
        provider: "lastfm".into(),
        id: id.into(),
        title,
        artists: vec![
            nonempty(string(&track["artist"], &["name"])).unwrap_or_else(|| identity[0].clone()),
        ],
        album: string(album, &["title"]),
        track: album.pointer("/@attr/position").and_then(|v| {
            v.as_str()
                .map(str::to_owned)
                .or_else(|| v.as_u64().map(|n| n.to_string()))
        }),
        cover_url: lastfm_image(album),
        url: public_url(&string(track, &["url"]), &["last.fm"]),
        ..Default::default()
    })
}
pub(super) fn lastfm_image(item: &Value) -> Option<String> {
    let images = item.get("image")?.as_array()?;
    images
        .iter()
        .filter_map(|image| {
            let raw = string(image, &["#text"]);
            if raw
                .to_ascii_lowercase()
                .contains("2a96cbd8b46e442fc41c2b86b821562f")
            {
                return None;
            }
            let url = public_url(
                &raw,
                &["lastfm.freetls.fastly.net", "lastfm-img2.akamaized.net"],
            )?;
            let score = match image["size"].as_str() {
                Some("mega") => 5,
                Some("extralarge") => 4,
                Some("large") => 3,
                Some("medium") => 2,
                Some("small") => 1,
                _ => 0,
            };
            Some((score, url))
        })
        .max_by_key(|(rank, _)| *rank)
        .map(|(_, url)| url)
}

mod vgmdb;

fn fill_missing(song: &mut SearchResult, fallback: &SearchResult) {
    if song.title.is_empty() {
        song.title = fallback.title.clone();
    }
    if song.artists.is_empty() {
        song.artists = fallback.artists.clone();
    }
    if song.album.is_empty() {
        song.album = fallback.album.clone();
    }
    if song.year.is_none() {
        song.year = fallback.year.clone();
    }
    if song.track.is_none() {
        song.track = fallback.track.clone();
    }
    if song.disc.is_none() {
        song.disc = fallback.disc.clone();
    }
    if song.genre.is_none() {
        song.genre = fallback.genre.clone();
    }
    if song.comment.is_none() {
        song.comment = fallback.comment.clone();
    }
    if song.cover_url.is_none() {
        song.cover_url = fallback.cover_url.clone();
    }
}
fn require_success(root: &Value, key: &str, expected: i64, message: &str) -> ProviderResult<()> {
    let actual = root
        .get(key)
        .and_then(|value| value.as_i64().or_else(|| value.as_str()?.parse().ok()));
    if actual == Some(expected) {
        Ok(())
    } else {
        Err(format!(
            "{message}（{key}={}）",
            root.get(key).unwrap_or(&Value::Null)
        ))
    }
}
fn string(item: &Value, keys: &[&str]) -> String {
    keys.iter()
        .find_map(|key| {
            item.get(key).and_then(|value| match value {
                Value::String(text) => nonempty(decode_lyric_entities(text)),
                Value::Number(number) => Some(number.to_string()),
                _ => None,
            })
        })
        .unwrap_or_default()
}
fn number(item: &Value, keys: &[&str]) -> Option<u64> {
    string(item, keys).parse().ok()
}
fn nonempty(value: String) -> Option<String> {
    (!value.trim().is_empty()).then(|| value.trim().to_owned())
}
fn numeric(id: &str) -> bool {
    !id.is_empty() && id.len() <= 20 && id.bytes().all(|byte| byte.is_ascii_digit())
}
fn hash_id(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|byte| byte.is_ascii_hexdigit())
}
fn year(value: &str) -> Option<String> {
    let year = value.get(..4)?;
    year.bytes()
        .all(|byte| byte.is_ascii_digit())
        .then(|| year.to_owned())
}
fn split_artists(value: &str) -> Vec<String> {
    value
        .split(['、', '&', ';'])
        .filter_map(|value| nonempty(value.to_owned()))
        .collect()
}
fn localized(names: &Value) -> Option<String> {
    for key in ["en", "English", "ja", "Japanese", "ja-latn", "Romaji"] {
        if let Some(name) = names
            .get(key)
            .and_then(Value::as_str)
            .and_then(|name| nonempty(name.into()))
        {
            return Some(name);
        }
    }
    names
        .as_object()?
        .values()
        .find_map(|name| name.as_str().and_then(|name| nonempty(name.into())))
}
fn public_url(value: &str, domains: &[&str]) -> Option<String> {
    let mut url = Url::parse(value).ok()?;
    if url.scheme() == "http" {
        url.set_scheme("https").ok()?;
    }
    let host = url.host_str()?;
    (url.scheme() == "https"
        && url.username().is_empty()
        && url.password().is_none()
        && url.port_or_known_default() == Some(443)
        && domains.iter().any(|domain| {
            host == *domain
                || host
                    .strip_suffix(domain)
                    .is_some_and(|prefix| prefix.ends_with('.'))
        }))
    .then(|| url.to_string())
}
fn image_url(value: &str) -> Option<String> {
    let value = value.replace("{size}", "800");
    public_url(
        &value,
        &[
            "kugou.com",
            "kuwo.cn",
            "lastfm.freetls.fastly.net",
            "lastfm-img2.akamaized.net",
            "vgmdb.net",
            "vgm.io",
        ],
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn lastfm_failures_never_echo_parameters_or_server_messages() {
        for code in [
            json!(10),
            json!("26"),
            json!(29),
            json!("opaque"),
            json!({"key":"opaque"}),
        ] {
            let result = lastfm_response(json!({"error":code,"message":"opaque"})).unwrap_err();
            assert!(!result.contains("opaque"));
            if let Some(status) = code.as_u64() {
                assert!(result.contains(&status.to_string()));
            }
        }
        assert!(lastfm_response(json!({"track":{}})).is_ok());
    }

    #[test]
    fn lastfm_picks_real_images_only_and_respects_size() {
        let mut item = json!({"image":[
            {"size":"mega","#text":"https://lastfm.freetls.fastly.net/i/u/2a96cbd8b46e442fc41c2b86b821562f.png"},
            {"size":"large","#text":"https://img2.kuwo.cn/wrong.jpg"}
        ]});
        assert!(lastfm_image(&item).is_none());
        item["image"].as_array_mut().unwrap().extend([
            json!({"size":"extralarge","#text":"http://lastfm.freetls.fastly.net/i/u/cover.jpg"}),
            json!({"size":"medium","#text":"https://lastfm.freetls.fastly.net/i/u/small.jpg"}),
        ]);
        assert_eq!(
            lastfm_image(&item).as_deref(),
            Some("https://lastfm.freetls.fastly.net/i/u/cover.jpg")
        );
    }

    #[test]
    fn fallback_metadata_is_structurally_partial_even_for_http_503_wording() {
        let cached = CachedSong {
            song: SearchResult {
                title: "Keep search metadata".into(),
                ..Default::default()
            },
            duration_ms: 0,
            time: Instant::now(),
            completeness: Completeness::Complete,
        };
        let response = fallback_song(cached, "酷我详情未刷新，保留搜索资料：HTTP 503".into());
        assert_eq!(response.completeness, Completeness::Partial);
        assert_eq!(response.value.title, "Keep search metadata");
        assert_eq!(response.value.warnings.len(), 1);
    }

    #[test]
    fn kugou_existing_original_still_requests_translation_and_preserves_text() {
        let original = "[00:01.00]Keep original A\n[00:02.00]Keep original B";
        let mut song = SearchResult {
            lyrics: Some(original.into()),
            ..Default::default()
        };
        let needs = LyricNeeds::from(true);
        assert!(needs_kugou_lyrics(&song, needs));
        let response = json!({"data":{
            "lrc":"[00:01]Do not replace A\n[00:02]Do not replace B",
            "landata":[{"type":1,"content":"[[译文一],[译文二]]"}]
        }});
        apply_kugou_lyrics(&mut song, &response, needs);
        assert_eq!(song.lyrics.as_deref(), Some(original));
        assert_eq!(
            song.translated_lyrics.as_deref(),
            Some("[00:01.000]译文一\n[00:02.000]译文二")
        );
        assert!(!needs_kugou_lyrics(&song, needs));
    }

    #[test]
    fn kugou_respects_original_only_and_rejects_unaligned_translation() {
        let original = "[00:01]A\n[00:02]B";
        let mut song = SearchResult {
            lyrics: Some(original.into()),
            ..Default::default()
        };
        let only_original = LyricNeeds {
            original: true,
            translation: false,
        };
        assert!(!needs_kugou_lyrics(&song, only_original));
        let response =
            json!({"data":{"landata":[{"type":1,"content":"[[Only one translation]]"}]}});
        apply_kugou_lyrics(&mut song, &response, LyricNeeds::from(true));
        assert_eq!(song.lyrics.as_deref(), Some(original));
        assert!(song.translated_lyrics.is_none());
        assert!(!needs_kugou_lyrics(&song, LyricNeeds::from(false)));
    }
}
