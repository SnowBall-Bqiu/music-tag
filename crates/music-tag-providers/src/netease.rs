//! NetEase song search often returns only a numeric picture ID. Request the
//! public album image URL from song metadata, without guessing a CDN path.
use super::*;

pub(super) fn valid_id(id: &str) -> bool {
    valid_numeric_id(id) && !id.starts_with('0') && id.parse::<u64>().is_ok()
}

pub(super) fn item_id(row: &Value) -> Option<String> {
    number(row, "id").filter(|id| valid_id(id))
}

pub(super) fn check_response(root: &Value) -> Result<(), String> {
    require_code(root, "/code", 200)?;
    if root.get("abroad").is_some() && (root["result"].is_string() || root["songs"].is_string()) {
        return Err("网易云在当前网络未返回可读列表，可能有地区限制，请尝试其他来源".into());
    }
    Ok(())
}

pub(super) fn cover_url(row: &Value, artist: bool) -> Option<String> {
    let image = |key: &str| {
        let mut url = Url::parse(row[key].as_str()?).ok()?;
        if url.scheme() == "http" {
            url.set_scheme("https").ok()?;
        }
        let host = url.host_str()?;
        let netease = matches!(host, "music.126.net" | "music.163.com")
            || host.ends_with(".music.126.net")
            || host.ends_with(".music.163.com");
        (netease && allowed_cover_url(&url) && url.path() != "/").then(|| url.to_string())
    };
    image("picUrl").or_else(|| if artist { image("img1v1Url") } else { None })
}

fn parse_details(root: &Value, ids: &[&str]) -> Result<Vec<SearchResult>, String> {
    check_response(root)?;
    let rows = root["songs"]
        .as_array()
        .ok_or("网易云未返回可读的歌曲详情列表")?;
    let mut found = Vec::new();
    let mut seen = HashSet::new();
    for row in rows {
        if let Some(song) = parse_song("netease", row)
            && ids.contains(&song.id.as_str())
            && seen.insert(song.id.clone())
        {
            found.push(song);
        }
    }
    if found.is_empty() {
        return Err("网易云未返回与所选歌曲 ID 匹配的详情".into());
    }
    Ok(found)
}

async fn lookup(client: &Client, ids: &[&str]) -> Result<Vec<SearchResult>, String> {
    if ids.is_empty() || ids.len() > MAX_SEARCH_LIMIT || !ids.iter().all(|id| valid_id(id)) {
        return Err("无效的网易云歌曲 ID 列表".into());
    }
    let packed = format!("[{}]", ids.join(","));
    let body = get_json(
        client,
        "netease",
        "https://music.163.com/api/song/detail/",
        &[("id", ids[0]), ("ids", &packed)],
    )
    .await?;
    parse_details(&body, ids)
}

pub(super) async fn detail(client: &Client, id: &str) -> Result<SearchResult, String> {
    lookup(client, &[id])
        .await?
        .pop()
        .ok_or_else(|| "未找到歌曲详情".into())
}

fn needs_cover(song: &SearchResult) -> bool {
    song.provider == "netease" && song.cover_url.is_none() && valid_id(&song.id)
}

fn apply_covers(songs: &mut [SearchResult], details: &[SearchResult]) {
    for song in songs.iter_mut().filter(|song| needs_cover(song)) {
        if let Some(detail) = details.iter().find(|detail| {
            detail.id == song.id
                && detail.title.trim() == song.title.trim()
                && (song.album.trim().is_empty() || detail.album.trim() == song.album.trim())
        }) {
            song.cover_url.clone_from(&detail.cover_url);
        }
    }
}

/// Only the artwork workflow requests this optional, bounded metadata batch.
/// A failed or partial batch never replaces the original search entries.
pub(super) async fn fill_netease_covers(
    client: &Client,
    songs: &mut [SearchResult],
) -> Result<(), String> {
    let mut seen = HashSet::new();
    let ids: Vec<_> = songs
        .iter()
        .filter(|song| needs_cover(song) && seen.insert(song.id.as_str()))
        .map(|song| song.id.as_str())
        .take(MAX_SEARCH_LIMIT)
        .collect();
    if ids.is_empty() {
        return Ok(());
    }
    let key = response_cache::Key::search(
        "artwork:song:netease",
        &ids.join(","),
        None,
        None,
        ids.len(),
    );
    let details = response_cache::SEARCH
        .run(key.clone(), async {
            if let Some(cached) = response_cache::get(&key).await {
                return Ok(cached);
            }
            let details = lookup(client, &ids).await?;
            if details.len() == ids.len() {
                response_cache::put(key, details.clone(), Completeness::Complete).await;
            }
            Ok(details)
        })
        .await?;
    apply_covers(songs, &details);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song(id: u64) -> Value {
        json!({"id":id, "name":"Song", "album":{"name":"Album","picId":58}})
    }

    #[test]
    fn netease_constrains_image_origins_and_preserves_artist_fallback() {
        let mut row = json!({"picUrl":"http://p2.music.126.net/path/album.jpg?param=500y500",
                             "img1v1Url":"https://p1.music.126.net/artist.jpg"});
        assert_eq!(
            cover_url(&row, false).as_deref(),
            Some("https://p2.music.126.net/path/album.jpg?param=500y500")
        );
        for bad in [
            "https://music.126.net.example.invalid/a.jpg",
            "https://fakemusic.126.net/a.jpg",
            "https://p1.music.126.net:8080/a.jpg",
            "https://y.gtimg.cn/a.jpg",
            "https://p1.music.126.net/",
            "file:///a.jpg",
        ] {
            row["picUrl"] = json!(bad);
            assert!(cover_url(&row, false).is_none());
            assert_eq!(
                cover_url(&row, true).as_deref(),
                Some("https://p1.music.126.net/artist.jpg")
            );
        }
    }

    #[test]
    fn netease_only_matches_requested_numeric_ids_and_readable_results() {
        for bad in ["", "0", "002", "1a", "1,2", "18446744073709551616"] {
            assert!(item_id(&json!({"id":bad})).is_none());
        }
        let rows = json!({"code":200,"songs":[song(2),song(3),song(3)]});
        let found = parse_details(&rows, &["3"]).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].id, "3");
        assert!(parse_details(&rows, &["1"]).is_err());
        let hidden = json!({"code":200,"abroad":true,"result":"TEST_OPAQUE"});
        let error = parse_details(&hidden, &["3"]).unwrap_err();
        assert!(error.contains("未返回可读列表") && !error.contains("TEST_OPAQUE"));
    }

    #[test]
    fn netease_song_cover_batch_does_not_overwrite_other_tracks_or_editions() {
        let mut songs: Vec<_> = (1..=5)
            .map(|id| parse_song("netease", &song(id)).unwrap())
            .collect();
        songs[0].cover_url = Some("https://p2.music.126.net/original.jpg".into());
        songs[1].album = "Other edition".into();
        songs[2].provider = "itunes".into();
        songs[3].title = "Other song".into();
        let mut expected = songs.clone();
        expected[4].cover_url = Some("https://p1.music.126.net/5.jpg".into());
        let rows: Vec<_> = (1..=6)
            .rev()
            .map(|id| {
                let mut data = song(id);
                data["album"]["picUrl"] = json!(format!("http://p1.music.126.net/{id}.jpg"));
                data
            })
            .collect();
        let details = parse_details(
            &json!({"code":200,"songs":rows}),
            &["1", "2", "3", "4", "5"],
        )
        .unwrap();
        apply_covers(&mut songs, &details);
        assert_eq!(songs, expected);
    }

    #[test]
    fn netease_uses_the_available_schema_when_primary_fields_are_null() {
        let row = json!({
            "id":"21","name":"Track","album":null,
            "al":{"name":"Record","picUrl":"http://p1.music.126.net/a.jpg"},
            "artists":[],"ar":[{"name":"Singer"}],"duration":null,"dt":3000,"no":2,"disc":"3/4"
        });
        let parsed = parse_song("netease", &row).unwrap();
        assert_eq!(parsed.artists, ["Singer"]);
        assert_eq!(parsed.album, "Record");
        assert_eq!(parsed.duration_ms, Some(3000));
        assert_eq!(parsed.track.as_deref(), Some("2"));
        assert_eq!(parsed.disc.as_deref(), Some("3"));
        assert_eq!(
            parsed.cover_url.as_deref(),
            Some("https://p1.music.126.net/a.jpg")
        );
    }

    #[tokio::test]
    async fn netease_cover_lookup_only_requests_unique_missing_song_ids() {
        let candidate = parse_song("netease", &song(91234567)).unwrap();
        let mut covered = candidate.clone();
        covered.cover_url = Some("https://p2.music.126.net/art.jpg".into());
        let mut other = candidate.clone();
        other.provider = "itunes".into();
        let mut album = candidate.clone();
        album.id = "artwork:album:91234567".into();
        let mut songs = vec![candidate.clone(), candidate, other.clone(), album.clone()];
        let key = response_cache::Key::search("artwork:song:netease", "91234567", None, None, 1);
        response_cache::put(key, vec![covered.clone()], Completeness::Complete).await;
        let query = "netease-song-cover-cache-fixture";
        let key =
            response_cache::Key::search("netease", query, Some("US"), None, DEFAULT_SEARCH_LIMIT);
        response_cache::put(key, vec![songs[0].clone()], Completeness::Complete).await;
        let client = Client::builder().no_proxy().build().unwrap();
        let closed = create_network_limit(1);
        closed.close();
        network_scope(closed, async {
            let (reply, modes) = search_artwork(
                query,
                "song",
                &["netease".into()],
                None,
                None,
                &SearchLimits::default(),
            )
            .await;
            assert!(reply.errors.is_empty());
            assert_eq!(modes["netease"], "song");
            assert_eq!(reply.results, [covered.clone()]);
            fill_netease_covers(&client, &mut songs).await.unwrap();
            assert_eq!(songs, [covered.clone(), covered, other, album]);
            fill_netease_covers(&client, &mut songs).await.unwrap();
        })
        .await;
    }
}
