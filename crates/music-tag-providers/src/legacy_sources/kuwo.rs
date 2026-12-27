//! Kuwo exposes distinct search lists for recordings, albums and artists.
//! The metadata-only endpoint also works for public IDs outside a search session.

use super::*;

pub(super) fn valid_id(id: &str) -> bool {
    numeric(id) && id.parse::<u64>().is_ok_and(|n| n > 0)
}

async fn request(client: &Client, kind: &str, query: &str, limit: usize) -> ProviderResult<Value> {
    json(
        client,
        "kuwo",
        "https://search.kuwo.cn/r.s",
        &[
            ("all", query),
            ("client", "kt"),
            ("pn", "0"),
            ("rn", &limit.to_string()),
            ("ft", kind),
            ("cluster", "0"),
            ("encoding", "utf8"),
            ("rformat", "json"),
            ("mobi", "1"),
            ("issubtitle", "1"),
        ],
    )
    .await
}

pub(crate) async fn request_artwork(
    client: &Client,
    kind: &str,
    query: &str,
    limit: usize,
) -> ProviderResult<(Value, &'static str)> {
    let path = match kind {
        "album" => "/albumlist",
        "artist" => "/abslist",
        _ => return Err("无效的酷我封面类型".into()),
    };
    Ok((request(client, kind, query, limit).await?, path))
}

fn image(row: &Value, keys: &[&str], path: &str) -> Option<String> {
    keys.iter().find_map(|key| {
        let url = public_url(&string(row, &[key]), &["kuwo.cn"])?;
        Url::parse(&url)
            .ok()?
            .path()
            .starts_with(path)
            .then_some(url)
    })
}

// Tracks without an album can have an artist portrait even in the "albumpic"
// field. Never silently write that portrait as the recording's front cover.
pub(super) fn album_cover(row: &Value) -> Option<String> {
    if number(row, &["albumid", "ALBUMID"]) == Some(0) {
        return None;
    }
    image(row, &["albumpic", "pic", "pic120"], "/star/albumcover/").or_else(|| {
        let path = row.get("web_albumpic_short")?.as_str()?;
        let (stem, ext) = path.rsplit_once('.')?;
        if !matches!(ext, "jpg" | "jpeg" | "png" | "webp")
            || !stem.split('/').all(|part| {
                !part.is_empty()
                    && part
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
            })
        {
            return None;
        }
        Some(format!("https://img2.kuwo.cn/star/albumcover/{path}"))
    })
}

pub(crate) fn parse_artwork(
    kind: &str,
    row: &Value,
    result: &mut SearchResult,
) -> Option<(String, String)> {
    let (id, url) = match kind {
        "album" => {
            result.album = nonempty(string(row, &["name", "title"]))?;
            result.artists = split_artists(&string(row, &["artist"]));
            result.year = year(&string(row, &["pub"]));
            (
                string(row, &["albumid", "id"]),
                image(row, &["hts_img", "img"], "/star/albumcover/")?,
            )
        }
        "artist" => {
            result.artists = vec![nonempty(string(row, &["ARTIST", "artist"]))?];
            (
                string(row, &["ARTISTID", "DC_TARGETID"]),
                image(row, &["hts_PICPATH", "PICPATH"], "/star/starheads/")?,
            )
        }
        _ => return None,
    };
    valid_id(&id).then_some((id, url))
}

fn parse_song(item: &Value) -> Option<SearchResult> {
    let raw_id = string(item, &["MUSICRID", "musicrid", "rid", "DC_TARGETID"]);
    let id = raw_id.strip_prefix("MUSIC_").unwrap_or(&raw_id);
    if !valid_id(id) || (item.get("rid").is_some() && string(item, &["rid"]) != id) {
        return None;
    }
    Some(SearchResult {
        provider: "kuwo".into(),
        id: id.into(),
        title: nonempty(string(item, &["SONGNAME", "NAME", "name"]))?,
        artists: split_artists(&string(item, &["ARTIST", "artist"])),
        album: string(item, &["ALBUM", "album"]),
        year: year(&string(item, &["RELEASEDATE", "releaseDate"])),
        duration_ms: number(item, &["DURATION", "duration"])
            .filter(|n| *n > 0)
            .and_then(|n| n.checked_mul(1000)),
        track: number(item, &["track"])
            .filter(|n| *n > 0)
            .map(|n| n.to_string()),
        cover_url: album_cover(item),
        url: Some(format!("https://www.kuwo.cn/play_detail/{id}")),
        ..Default::default()
    })
}

pub(super) async fn search(
    client: &Client,
    query: &str,
    limit: usize,
) -> ProviderResult<Vec<SearchResult>> {
    let root = request(client, "music", query, limit).await?;
    let items = root["abslist"]
        .as_array()
        .ok_or("酷我响应缺少 abslist，接口可能受限或已变化")?;
    let songs: Vec<_> = items.iter().filter_map(parse_song).take(limit).collect();
    if !items.is_empty() && songs.is_empty() {
        return Err("酷我搜索结果缺少有效歌曲编号或标题，接口结构可能已变化".into());
    }
    Ok(songs)
}

fn parse_metadata(root: &Value, id: &str) -> ProviderResult<SearchResult> {
    if number(root, &["code"]) != Some(200) {
        return Err("酷我未返回歌曲详情，接口可能受限或已变化".into());
    }
    parse_song(&root["data"])
        .filter(|song| song.id == id)
        .ok_or_else(|| "酷我详情缺少标题或歌曲编号不匹配".into())
}

pub(super) async fn metadata_only(
    client: &Client,
    id: &str,
    cached: Option<CachedSong>,
) -> ProviderResult<ProviderResponse<SearchResult>> {
    let response = json(
        client,
        "kuwo",
        "https://wapi.kuwo.cn/api/www/music/musicInfo",
        &[("mid", id), ("httpsStatus", "1")],
    )
    .await
    .and_then(|root| parse_metadata(&root, id));
    match (response, cached) {
        (Ok(mut song), cache) => {
            if let Some(entry) = cache {
                fill_missing(&mut song, &entry.song);
                song.duration_ms = song.duration_ms.or(entry.song.duration_ms);
            }
            Ok(ProviderResponse::complete(song))
        }
        (Err(error), Some(mut entry)) => {
            entry.song.lyrics = None;
            entry.song.translated_lyrics = None;
            Ok(fallback_song(
                entry,
                format!("酷我详情未刷新，保留搜索资料：{error}"),
            ))
        }
        (Err(error), None) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn search_maps_duration_and_only_uses_album_paths() {
        let row = json!({"MUSICRID":"MUSIC_10","SONGNAME":"Example","DURATION":"122",
            "ARTIST":"One&amp;Two","ALBUMID":"11","ALBUM":"Album",
            "web_albumpic_short":"120/s4s54/33/100.jpg"});
        let song = parse_song(&row).unwrap();
        assert_eq!(song.id, "10");
        assert_eq!(song.duration_ms, Some(122_000));
        assert_eq!(song.artists, ["One", "Two"]);
        assert_eq!(
            song.cover_url.as_deref(),
            Some("https://img2.kuwo.cn/star/albumcover/120/s4s54/33/100.jpg")
        );
        let mut invalid = row;
        for path in [
            "../a.jpg",
            "/a.jpg",
            "1/a%2fb.jpg",
            "1/a.jpg?q=1",
            "1/a.exe",
        ] {
            invalid["web_albumpic_short"] = json!(path);
            assert!(parse_song(&invalid).unwrap().cover_url.is_none());
        }
        invalid["DURATION"] = json!(u64::MAX);
        assert!(parse_song(&invalid).unwrap().duration_ms.is_none());
        invalid["MUSICRID"] = json!("MUSIC_0");
        assert!(parse_song(&invalid).is_none());
    }

    #[test]
    fn metadata_requires_matching_recording_and_never_substitutes_portraits() {
        let mut response = json!({"code":200, "data":{"musicrid":"MUSIC_123","rid":123,
            "name":"Example","duration":30,"track":3,"releaseDate":"2023-03-04",
            "albumpic":"https://img2.kuwo.cn/star/albumcover/500/1.jpg"}});
        let song = parse_metadata(&response, "123").unwrap();
        assert_eq!(song.duration_ms, Some(30_000));
        assert_eq!(song.track.as_deref(), Some("3"));
        assert_eq!(song.year.as_deref(), Some("2023"));
        assert!(song.cover_url.is_some());
        assert!(parse_metadata(&response, "456").is_err());
        response["data"]["albumpic"] = json!("https://img4.kuwo.cn/star/starheads/500/1.jpg");
        assert!(
            parse_metadata(&response, "123")
                .unwrap()
                .cover_url
                .is_none()
        );
        response["data"]["rid"] = json!(456);
        assert!(parse_metadata(&response, "123").is_err());
        assert!(parse_metadata(&json!({"code":200,"data":null}), "123").is_err());
    }

    #[tokio::test]
    async fn failed_metadata_only_query_never_returns_previously_cached_lyrics() {
        let cached = CachedSong {
            song: SearchResult {
                provider: "kuwo".into(),
                id: "123".into(),
                title: "Example".into(),
                lyrics: Some("fixture".into()),
                translated_lyrics: Some("translated fixture".into()),
                ..Default::default()
            },
            duration_ms: 0,
            time: Instant::now(),
            completeness: Completeness::Complete,
        };
        let closed = crate::create_network_limit(1);
        closed.close();
        let result = crate::network_scope(
            closed,
            super::super::details_kuwo(&Client::new(), "123", false, Some(cached)),
        )
        .await
        .unwrap();
        assert_eq!(result.completeness, Completeness::Partial);
        assert_eq!(result.value.title, "Example");
        assert!(result.value.lyrics.is_none());
        assert!(result.value.translated_lyrics.is_none());
        assert_eq!(result.value.warnings.len(), 1);
    }
}
