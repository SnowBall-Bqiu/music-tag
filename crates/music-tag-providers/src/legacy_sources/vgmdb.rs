//! vgmdb.info is an independent metadata adapter. A failed lookup must not
//! silently transfer the user's search text or track references to another site.
use super::{
    Client, Completeness, Duration, Instant, ProviderResponse, ProviderResult, SearchResult,
    VGMDB_NOTICE, Value, json, localized, nonempty, numeric, public_url, string, year,
};
use tokio::time::{timeout, timeout_at};

const REQUEST_TIMEOUT: Duration = Duration::from_secs(8);
const MAX_DISCS: usize = 100;
const MAX_TRACKS_PER_DISC: usize = 1000;
const TIMEOUT_MESSAGE: &str = "VGMdb 第三方服务 vgmdb.info 请求超时，请稍后再试或改选其他来源";

async fn request(client: &Client, url: &str, params: &[(&str, &str)]) -> ProviderResult<Value> {
    timeout(REQUEST_TIMEOUT, json(client, "vgmdb", url, params))
        .await
        .map_err(|_| TIMEOUT_MESSAGE.to_owned())?
        .map_err(|reason| format!("第三方服务 vgmdb.info 请求失败，可改选其他来源（{reason}）"))
}

fn album_id(link: &str) -> Option<&str> {
    // Only take the identifier. No request follows a provider-supplied link.
    let id = [
        "album/",
        "/album/",
        "https://vgmdb.net/album/",
        "https://vgmdb.info/album/",
        "http://vgmdb.net/album/",
        "http://vgmdb.info/album/",
    ]
    .into_iter()
    .find_map(|prefix| link.trim_end_matches('/').strip_prefix(prefix))?;
    (numeric(id) && !id.starts_with('0')).then_some(id)
}

pub(super) async fn search(
    client: &Client,
    query: &str,
    limit: usize,
) -> ProviderResult<ProviderResponse<Vec<SearchResult>>> {
    if query.chars().count() < 3 {
        return Err("VGMdb 专辑搜索至少需要 3 个字符".into());
    }
    // Finish before the legacy provider's outer timeout. A slow final album
    // should never discard tracks already received from earlier albums.
    let deadline = Instant::now() + Duration::from_secs(25);
    let root = request(
        client,
        "https://vgmdb.info/search/albums",
        &[("q", query), ("format", "json")],
    )
    .await?;
    expand(&root, limit, deadline, async |id| album(client, id).await).await
}

async fn expand(
    root: &Value,
    limit: usize,
    deadline: Instant,
    load: impl AsyncFn(&str) -> ProviderResult<Value>,
) -> ProviderResult<ProviderResponse<Vec<SearchResult>>> {
    let albums = root
        .pointer("/results/albums")
        .and_then(Value::as_array)
        .ok_or("VGMdb 第三方服务 vgmdb.info 未返回预期的专辑列表")?;
    let mut songs = Vec::new();
    let mut errors = Vec::new();
    let mut seen = Vec::new();
    for row in albums {
        if songs.len() >= limit || seen.len() == 3 {
            break;
        }
        let Some(id) = row["link"].as_str().and_then(album_id) else {
            continue;
        };
        if seen.contains(&id) {
            continue;
        }
        seen.push(id);
        let Ok(result) = timeout_at(deadline, load(id)).await else {
            errors.push(TIMEOUT_MESSAGE.to_owned());
            break;
        };
        match result.and_then(|data| tracks(&data, id, limit - songs.len(), None)) {
            Ok(mut items) => songs.append(&mut items),
            Err(error) if !errors.contains(&error) => errors.push(error),
            Err(_) => (),
        }
    }
    if seen.is_empty() && !albums.is_empty() {
        return Err("VGMdb 第三方服务未返回有效的专辑编号".into());
    }
    if errors.is_empty() {
        return Ok(ProviderResponse::complete(songs));
    }
    let message = errors.join("；");
    if songs.is_empty() {
        return Err(message);
    }
    for song in &mut songs {
        song.warnings
            .push(format!("部分 VGMdb 专辑无法展开：{message}"));
    }
    Ok(ProviderResponse {
        value: songs,
        completeness: Completeness::Partial,
    })
}

async fn album(client: &Client, id: &str) -> ProviderResult<Value> {
    request(
        client,
        &format!("https://vgmdb.info/album/{id}"),
        &[("format", "json")],
    )
    .await
}

pub(super) async fn details(client: &Client, id: &str) -> ProviderResult<SearchResult> {
    let parts: Vec<_> = id.split(':').collect();
    if parts.len() != 3 || parts.iter().any(|s| !numeric(s) || s.starts_with('0')) {
        return Err("VGMdb 曲目 ID 必须包含专辑、碟号和曲目序号".into());
    }
    if !parts[1].parse::<usize>().is_ok_and(|n| n <= MAX_DISCS)
        || !parts[2]
            .parse::<usize>()
            .is_ok_and(|n| n <= MAX_TRACKS_PER_DISC)
    {
        return Err("VGMdb 碟号或曲目序号超出可读取范围".into());
    }
    let data = album(client, parts[0]).await?;
    tracks(&data, parts[0], 1, Some(id))?
        .into_iter()
        .next()
        .ok_or_else(|| "VGMdb 未找到该曲目".into())
}

fn duration_ms(value: &str) -> Option<u64> {
    let (minutes, seconds) = value.split_once(':')?;
    if !numeric(minutes) || !numeric(seconds) || seconds.len() != 2 {
        return None;
    }
    let seconds = seconds.parse::<u64>().ok()?;
    if seconds >= 60 {
        return None;
    }
    minutes
        .parse::<u64>()
        .ok()?
        .checked_mul(60)?
        .checked_add(seconds)?
        .checked_mul(1000)
        .filter(|ms| *ms > 0)
}

fn tracks(
    root: &Value,
    id: &str,
    limit: usize,
    wanted: Option<&str>,
) -> ProviderResult<Vec<SearchResult>> {
    if root["link"].as_str().and_then(album_id) != Some(id) {
        return Err("VGMdb 返回的专辑编号与请求不符，已忽略该专辑".into());
    }
    let album = localized(&root["names"])
        .or_else(|| nonempty(string(root, &["name"])))
        .filter(|name| name.len() <= 4096)
        .ok_or("VGMdb 专辑名称缺失或过长")?;
    let date = year(&string(root, &["release_date"]));
    let cover = ["picture_full", "picture_small", "picture_thumb"]
        .into_iter()
        .filter_map(|key| root[key].as_str())
        .filter(|url| url.len() <= 4096)
        .find_map(|url| public_url(url, &["vgmdb.net", "vgm.io"]));
    let mut warnings = vec![VGMDB_NOTICE.into()];
    if root["performers"].as_array().is_some_and(|p| !p.is_empty()) {
        warnings.push(
            "VGMdb 提供的是整张专辑演出者，未将其当作每曲艺术家写入；请保留或另行确认原 ARTIST。"
                .into(),
        );
    }
    let discs = root["discs"].as_array().ok_or("VGMdb 专辑详情没有曲目表")?;
    let mut songs = Vec::new();
    for (disc_index, disc) in discs.iter().take(MAX_DISCS).enumerate() {
        let Some(items) = disc["tracks"].as_array() else {
            continue;
        };
        for (track_index, item) in items.iter().take(MAX_TRACKS_PER_DISC).enumerate() {
            let track_id = format!("{id}:{}:{}", disc_index + 1, track_index + 1);
            if wanted.is_some_and(|selected| selected != track_id) {
                continue;
            }
            // Missing track names must not be replaced with an album title.
            let Some(title) = localized(&item["names"])
                .or_else(|| nonempty(string(item, &["name"])))
                .filter(|title| title.len() <= 4096)
            else {
                continue;
            };
            songs.push(SearchResult {
                provider: "vgmdb".into(),
                id: track_id,
                title,
                duration_ms: item["track_length"].as_str().and_then(duration_ms),
                // Album-level performers cannot establish track credits.
                album: album.clone(),
                year: date.clone(),
                track: Some((track_index + 1).to_string()),
                disc: Some((disc_index + 1).to_string()),
                cover_url: cover.clone(),
                url: Some(format!("https://vgmdb.net/album/{id}")),
                warnings: warnings.clone(),
                ..Default::default()
            });
            if songs.len() >= limit {
                return Ok(songs);
            }
        }
    }
    if songs.is_empty() && wanted.is_none() {
        return Err("VGMdb 专辑没有可读取的曲目表".into());
    }
    Ok(songs)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::cell::Cell;

    fn fixture() -> Value {
        json!({
            "link": "album/17", "names": {"en": "Fixture"}, "release_date": "2017-01-01",
            "picture_full": "https://vgmdb.net.invalid/cover.jpg",
            "picture_small": "http://media.vgm.io/cover.jpg",
            "performers": [{"name": "Album guest"}],
            "discs": [{"tracks": [{}, {"names": {"English": "Two"}, "track_length": "03:02"}]},
                      {"tracks": [{"name":"Three","track_length":"Unknown"}]}]
        })
    }

    #[test]
    fn tracks_keep_their_positions_and_use_only_valid_cover_and_track_fields() {
        let root = fixture();
        let songs = tracks(&root, "17", 5, None).unwrap();
        assert_eq!(songs.len(), 2);
        let song = &songs[0];
        assert_eq!(song.id, "17:1:2");
        assert_eq!(song.title, "Two");
        assert_eq!(song.album, "Fixture");
        assert_eq!(song.duration_ms, Some(182000));
        assert_eq!(song.year.as_deref(), Some("2017"));
        assert_eq!(
            song.cover_url.as_deref(),
            Some("https://media.vgm.io/cover.jpg")
        );
        assert!(song.artists.is_empty() && song.warnings.len() == 2);
        assert_eq!(songs[1].duration_ms, None);
        assert_eq!(tracks(&root, "17", 1, Some("17:2:1")).unwrap(), songs[1..]);
        assert!(tracks(&root, "17", 1, Some("17:1:1")).unwrap().is_empty());
        assert!(tracks(&root, "18", 1, None).is_err());
        for invalid in [
            "0:00",
            "0:88",
            "3:1",
            "-1:01",
            "3:02:01",
            "18446744073709551615:59",
        ] {
            assert_eq!(duration_ms(invalid), None);
        }
    }

    #[tokio::test]
    async fn invalid_or_unreadable_references_fail_before_consulting_the_network() {
        let client = Client::builder().no_proxy().build().unwrap();
        for id in ["17:0:1", "17:+1:1", "17:101:1", "17:1:1001", "album/17:1:1"] {
            let error = details(&client, id).await.unwrap_err();
            assert!(error.starts_with("VGMdb ") && !error.contains("vgmdb.info"));
        }
    }

    #[tokio::test]
    async fn search_rejects_unrelated_links_and_stops_at_the_requested_limit() {
        let deadline = Instant::now() + Duration::from_secs(1);
        let calls = Cell::new(0);
        let load = async |id: &str| {
            assert_eq!(id, "17");
            calls.set(calls.get() + 1);
            Ok(fixture())
        };
        let mut root = json!({"results":{"albums":[]}});
        assert!(
            expand(&root, 1, deadline, &load)
                .await
                .unwrap()
                .value
                .is_empty()
        );
        root["results"]["albums"] =
            json!([{"link":"artist/17"},{"link":"https://example.invalid/album/17"}]);
        assert!(expand(&root, 1, deadline, &load).await.is_err());
        root["results"]["albums"] =
            json!([{"link":"album/17"},{"link":"/album/17/"},{"link":"album/23"}]);
        let result = expand(&root, 1, deadline, &load).await.unwrap();
        assert_eq!(calls.get(), 1);
        assert_eq!(result.value.len(), 1);
        assert_eq!(result.completeness, Completeness::Complete);
    }

    #[tokio::test]
    async fn an_unresponsive_later_album_keeps_results_and_marks_them_partial() {
        let root = json!({"results":{"albums":[{"link":"album/17"},{"link":"album/17"},{"link":"album/23"}]}});
        let deadline = Instant::now() + Duration::from_millis(80);
        let result = expand(&root, 5, deadline, async |id: &str| {
            if id == "17" {
                Ok(fixture())
            } else {
                std::future::pending().await
            }
        })
        .await
        .unwrap();
        assert_eq!(result.value.len(), 2);
        assert_eq!(result.completeness, Completeness::Partial);
        assert!(
            result.value[0]
                .warnings
                .iter()
                .any(|w| w.contains("vgmdb.info") && w.contains("超时"))
        );
    }
}
