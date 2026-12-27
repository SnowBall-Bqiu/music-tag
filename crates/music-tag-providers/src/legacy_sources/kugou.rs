//! KuGou's public web searches return distinct song and album record shapes.
//! The obsolete mobile CDN does not present a certificate for its hostname.

use super::{
    Client, ProviderResult, SearchResult, Value, hash_id, json, nonempty, number, numeric,
    public_url, split_artists, string, year,
};

#[derive(Clone, Copy)]
pub(super) enum Kind {
    Song,
    Album,
}

pub(super) async fn search(
    client: &Client,
    kind: Kind,
    query: &str,
    limit: usize,
) -> ProviderResult<Vec<SearchResult>> {
    let endpoint = match kind {
        Kind::Song => "https://songsearch.kugou.com/song_search_v2",
        Kind::Album => "https://albumsearch.kugou.com/album_search",
    };
    let root = json(
        client,
        "kugou",
        endpoint,
        &[
            ("keyword", query),
            ("page", "1"),
            ("pagesize", &limit.to_string()),
            ("platform", "WebFilter"),
        ],
    )
    .await?;
    parse(&root, kind, limit)
}

fn parse(root: &Value, kind: Kind, limit: usize) -> ProviderResult<Vec<SearchResult>> {
    if let Some(code) = number(root, &["error_code"]).filter(|code| *code != 0) {
        return Err(format!("酷狗搜索受限或协议已变化（错误码 {code}）"));
    }
    if number(root, &["status"]) != Some(1) {
        return Err("酷狗搜索未返回成功状态".into());
    }
    let items = root
        .pointer("/data/lists")
        .and_then(Value::as_array)
        .ok_or("酷狗搜索响应缺少 data.lists 列表")?;
    let parse_item = match kind {
        Kind::Song => song,
        Kind::Album => album,
    };
    let results = items
        .iter()
        .filter_map(parse_item)
        .take(limit)
        .collect::<Vec<_>>();
    if !items.is_empty() && results.is_empty() {
        return Err(match kind {
            Kind::Song => "酷狗搜索结果缺少有效 hash 或歌曲标题",
            Kind::Album => "酷狗搜索结果缺少有效专辑编号、标题或封面",
        }
        .into());
    }
    Ok(results)
}

fn artists(row: &Value, list: &str, fallback: &str) -> Vec<String> {
    // A band name can contain an ampersand. Prefer the structured credits.
    let names = row[list]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|credit| nonempty(string(credit, &["name"])))
        .collect::<Vec<_>>();
    if names.is_empty() {
        split_artists(&string(row, &[fallback]))
    } else {
        names
    }
}

fn image(row: &Value, field: &str) -> Option<String> {
    let value = string(row, &[field]).replace("{size}", "800");
    let url = public_url(&value, &["kugou.com"])?;
    // Song results may carry a portrait when no album art is available.
    if field == "Image"
        && !super::Url::parse(&url)
            .ok()?
            .path()
            .starts_with("/stdmusic/")
    {
        return None;
    }
    Some(url)
}

fn song(row: &Value) -> Option<SearchResult> {
    let id = string(row, &["FileHash"]);
    if !hash_id(&id) {
        return None;
    }
    Some(SearchResult {
        provider: "kugou".into(),
        url: Some(format!("https://www.kugou.com/song/#hash={id}")),
        id,
        title: nonempty(string(row, &["SongName", "OriSongName"]))?,
        artists: artists(row, "Singers", "SingerName"),
        album: string(row, &["AlbumName"]),
        year: year(&string(row, &["PublishDate"])),
        duration_ms: number(row, &["Duration"])
            .filter(|seconds| *seconds > 0)
            .and_then(|seconds| seconds.checked_mul(1000)),
        cover_url: image(row, "AlbumImage").or_else(|| image(row, "Image")),
        ..Default::default()
    })
}

fn album(row: &Value) -> Option<SearchResult> {
    let id = string(row, &["albumid"]);
    if !numeric(&id) || id == "0" {
        return None;
    }
    let name = nonempty(string(row, &["albumname"]))?;
    Some(SearchResult {
        provider: "kugou".into(),
        id: format!("artwork:album:{id}"),
        title: name.clone(),
        album: name,
        artists: artists(row, "singers", "singer"),
        year: year(&string(row, &["publish_time"])),
        cover_url: Some(image(row, "img")?),
        url: Some(format!("https://www.kugou.com/yy/album/single/{id}.html")),
        ..Default::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn fixture() -> Value {
        json!({
            "FileHash": "0123456789ABCDEF0123456789ABCDEF",
            "SongName": "Example &amp; Test", "Duration": 123,
            "Singers":[{"name":"One &amp; Two"},{"name":"Three"}],
            "SingerName":"One &amp; Two、Three",
            "AlbumName":"Album", "PublishDate":"2025-01-02",
            "AlbumImage":"", "Image":"http://imge.kugou.com/stdmusic/{size}/a.jpg"
        })
    }

    #[test]
    fn song_maps_duration_credits_and_https_album_image() {
        let root = json!({"status":1,"error_code":0,"data":{"lists":[{},fixture(),fixture()]}});
        let songs = parse(&root, Kind::Song, 1).unwrap();
        assert_eq!(songs.len(), 1);
        let track = &songs[0];
        assert_eq!(track.title, "Example & Test");
        assert_eq!(track.artists, ["One & Two", "Three"]);
        assert_eq!(track.year.as_deref(), Some("2025"));
        assert_eq!(track.duration_ms, Some(123000));
        assert_eq!(
            track.cover_url.as_deref(),
            Some("https://imge.kugou.com/stdmusic/800/a.jpg")
        );
        assert!(track.lyrics.is_none() && track.translated_lyrics.is_none());
    }

    #[test]
    fn missing_images_and_invalid_durations_keep_usable_metadata() {
        let mut row = fixture();
        row["Image"] = json!("https://imge.kugou.com/singer/avatar.jpg");
        row["Duration"] = json!(u64::MAX);
        let track = song(&row).unwrap();
        assert!(track.cover_url.is_none() && track.duration_ms.is_none());
        row["AlbumImage"] = json!("https://imge.kugou.com/stdmusic/500/actual.jpg");
        assert!(
            song(&row)
                .unwrap()
                .cover_url
                .unwrap()
                .ends_with("/actual.jpg")
        );
        row["FileHash"] = json!("bad");
        assert!(song(&row).is_none());
    }

    #[test]
    fn album_artwork_cannot_be_used_as_a_song_or_redirected_off_site() {
        let mut row = json!({
            "albumid":27,"albumname":"Album","singer":"One、Two",
            "publish_time":"2024-02-03","img":"http://imge.kugou.com/stdmusic/240/a.jpg"
        });
        let root = json!({"status":1,"error_code":0,"data":{"lists":[row]}});
        let result = parse(&root, Kind::Album, 1).unwrap().remove(0);
        assert_eq!(result.id, "artwork:album:27");
        assert_eq!(result.title, result.album);
        assert_eq!(result.artists, ["One", "Two"]);
        assert_eq!(result.year.as_deref(), Some("2024"));
        assert_eq!(
            result.cover_url.as_deref(),
            Some("https://imge.kugou.com/stdmusic/240/a.jpg")
        );
        assert!(parse(&root, Kind::Song, 1).is_err());
        row["img"] = json!("https://kugou.com.invalid/stdmusic/240/a.jpg");
        assert!(album(&row).is_none());
    }

    #[test]
    fn web_search_distinguishes_empty_results_and_provider_errors() {
        let mut root = json!({"status":1,"error_code":0,"data":{"lists":[]}});
        assert!(parse(&root, Kind::Song, 1).unwrap().is_empty());
        root["error_code"] = json!(20006);
        assert!(parse(&root, Kind::Song, 1).unwrap_err().contains("20006"));
        assert!(parse(&json!({"status":1,"data":{}}), Kind::Album, 1).is_err());
        assert!(parse(&json!({"status":0,"data":{"lists":[]}}), Kind::Song, 1).is_err());
    }

    #[tokio::test]
    async fn metadata_only_selection_reuses_search_and_drops_cached_lyrics() {
        use super::super::{CachedSong, Completeness, Instant, LyricNeeds, details_kugou};
        let mut track = song(&fixture()).unwrap();
        let expected = track.clone();
        track.lyrics = Some("fixture text".into());
        track.translated_lyrics = Some("fixture translation".into());
        let cached = CachedSong {
            song: track,
            duration_ms: 0,
            time: Instant::now(),
            completeness: Completeness::Complete,
        };
        let network = crate::create_network_limit(1);
        network.close();
        let client = Client::builder().no_proxy().build().unwrap();
        let response = crate::network_scope(
            network,
            details_kugou(&client, &expected.id, LyricNeeds::from(false), Some(cached)),
        )
        .await
        .unwrap();
        assert_eq!(response.value, expected);
        assert_eq!(response.completeness, Completeness::Complete);
    }
}
