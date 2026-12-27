//! Album and artist artwork queries. Never use a release or artist ID as a
//! track ID. The caller explicitly labels song-based fallbacks.
use super::*;

pub(super) fn parse_item(provider: &str, kind: &str, row: &Value) -> Option<SearchResult> {
    let artist = kind == "artist";
    let mut result = SearchResult {
        provider: provider.into(),
        ..Default::default()
    };
    let (id, image) = match provider {
        "itunes" => {
            result.album = text(row, "collectionName");
            result.artists = nonempty(text(row, "artistName")).into_iter().collect();
            result.year = year(&text(row, "releaseDate"));
            result.url = nonempty(text(row, "collectionViewUrl"));
            (
                number(row, "collectionId")?,
                itunes_image(row)?.replace("100x100bb", "600x600bb"),
            )
        }
        "musicbrainz" => {
            let id = text(row, "id");
            // A known missing front image should not become a broken link.
            // Search responses without this field are still usable.
            if !valid_mbid(&id)
                || row
                    .pointer("/cover-art-archive/front")
                    .and_then(Value::as_bool)
                    == Some(false)
            {
                return None;
            }
            result.album = text(row, "title");
            result.year = year(&text(row, "date"));
            result.artists = row["artist-credit"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|c| {
                    nonempty(text(c, "name")).or_else(|| nonempty(text(&c["artist"], "name")))
                })
                .collect();
            result.url = Some(format!("https://musicbrainz.org/release/{id}"));
            let image = format!("https://coverartarchive.org/release/{id}/front-500");
            (id, image)
        }
        "netease" => {
            let name = text(row, "name");
            if artist {
                result.artists = vec![name];
            } else {
                result.album = name;
                result.artists = artists(row, "artists");
                if result.artists.is_empty() {
                    result.artists = nonempty(text(&row["artist"], "name")).into_iter().collect();
                }
                result.year = row
                    .get("publishTime")
                    .and_then(Value::as_i64)
                    .and_then(year_from_millis);
            }
            (netease::item_id(row)?, netease::cover_url(row, artist)?)
        }
        "qq" => {
            let mid = nonempty(text(row, "mid"))
                .or_else(|| nonempty(text(row, if artist { "singerMID" } else { "albumMID" })))?;
            if !valid_qq_mid(&mid) {
                return None;
            }
            let name = nonempty(text(row, "name"))
                .or_else(|| nonempty(text(row, if artist { "singerName" } else { "albumName" })))?;
            let prefix = if artist { "T001" } else { "T002" };
            if artist {
                result.artists = vec![name]
            } else {
                result.album = name;
                result.year = year(&text(row, "publicTime"));
                result.artists = artists(row, "singer");
                if result.artists.is_empty() {
                    result.artists = artists(row, "singer_list");
                }
                if result.artists.is_empty() {
                    result.artists = nonempty(text(row, "singerName"))
                        .or_else(|| nonempty(text(row, "singer")))
                        .into_iter()
                        .collect();
                }
            }
            let image = format!("https://y.gtimg.cn/music/photo_new/{prefix}R500x500M000{mid}.jpg");
            (mid, image)
        }
        "kuwo" => legacy_sources::kuwo::parse_artwork(kind, row, &mut result)?,
        "lastfm" => {
            let name = text(row, "name");
            if artist {
                result.artists = vec![name.clone()]
            } else {
                result.album = name.clone();
                result.artists = nonempty(text(row, "artist")).into_iter().collect();
            }
            result.url = nonempty(text(row, "url"));
            let image = legacy_sources::lastfm_image(row)?;
            (nonempty(text(row, "mbid")).unwrap_or(name), image)
        }
        _ => return None,
    };
    let image = image.replacen("http://", "https://", 1);
    if !allowed_cover_url(&Url::parse(&image).ok()?) {
        return None;
    }
    result.id = format!("artwork:{kind}:{id}");
    result.title = if result.album.is_empty() {
        result.artists.join(" / ")
    } else {
        result.album.clone()
    };
    result.cover_url = Some(image);
    (!result.title.is_empty()).then_some(result)
}

async fn direct(
    client: &Client,
    provider: &str,
    kind: &str,
    query: &str,
    api_key: Option<&str>,
    region: &str,
    limit: usize,
) -> Result<Vec<SearchResult>, String> {
    if !(matches!(
        provider,
        "itunes" | "musicbrainz" | "netease" | "qq" | "kuwo" | "lastfm"
    ) || (provider == "kugou" && kind == "album"))
    {
        return Ok(Vec::new());
    }
    let key = response_cache::Key::search(
        &format!("artwork:{kind}:{provider}"),
        query,
        Some(region),
        api_key,
        limit,
    );
    response_cache::SEARCH
        .run(key.clone(), async {
            if let Some(hit) = response_cache::get(&key).await {
                return Ok(hit);
            }
            if provider == "qq" {
                return qq::search(client, query, kind, limit, key).await;
            }
            if provider == "kugou" {
                let hits = legacy_sources::kugou_artwork(client, kind, query, limit).await?;
                response_cache::put(key, hits.clone(), Completeness::Complete).await;
                return Ok(hits);
            }
            let (body, path) =
                request_artwork(client, provider, kind, query, api_key, region, limit).await?;
            let list = if provider == "netease" {
                netease_list(&body, kind)?
            } else {
                match body.pointer(path) {
                    Some(Value::Array(rows)) => rows.as_slice(),
                    Some(row @ Value::Object(_)) if provider == "lastfm" => {
                        std::slice::from_ref(row)
                    }
                    _ => return Err("封面检索未返回预期的专辑或艺术家列表".into()),
                }
            };
            let hits = list
                .iter()
                .filter_map(|item| parse_item(provider, kind, item))
                .take(limit)
                .collect::<Vec<_>>();
            response_cache::put(key, hits.clone(), Completeness::Complete).await;
            Ok(hits)
        })
        .await
}

async fn request_artwork(
    client: &Client,
    provider: &str,
    kind: &str,
    query: &str,
    api_key: Option<&str>,
    region: &str,
    limit: usize,
) -> Result<(Value, &'static str), String> {
    let count = limit.to_string();
    let artist = kind == "artist";
    Ok(match provider {
        "itunes" => {
            // Request collections directly. Artist queries target the
            // artist attribute of an album, so no top-song cutoff applies.
            let params = [
                ("term", query),
                ("media", "music"),
                ("entity", "album"),
                ("country", region),
                ("attribute", if artist { "artistTerm" } else { "albumTerm" }),
                ("limit", &count),
            ];
            (
                get_json(client, provider, "https://itunes.apple.com/search", &params).await?,
                "/results",
            )
        }
        "musicbrainz" => {
            let term = query.replace('\\', "\\\\").replace('"', "\\\"");
            let filter = format!("{}:\"{}\"", if artist { "artist" } else { "release" }, term);
            (
                get_json(
                    client,
                    provider,
                    "https://musicbrainz.org/ws/2/release/",
                    &[("query", &filter), ("fmt", "json"), ("limit", &count)],
                )
                .await?,
                "/releases",
            )
        }
        "netease" => {
            let body = get_json(
                client,
                provider,
                "https://music.163.com/api/search/get/web",
                &[
                    ("s", query),
                    ("type", if artist { "100" } else { "10" }),
                    ("limit", &count),
                    ("offset", "0"),
                ],
            )
            .await?;
            (body, "/result")
        }
        "kuwo" => legacy_sources::kuwo::request_artwork(client, kind, query, limit).await?,
        "lastfm" => {
            let body = legacy_sources::lastfm_json(
                client,
                if artist {
                    "artist.search"
                } else {
                    "album.search"
                },
                &[(kind, query), ("limit", &count)],
                legacy_sources::lastfm_key(api_key)?,
            )
            .await?;
            (
                body,
                if artist {
                    "/results/artistmatches/artist"
                } else {
                    "/results/albummatches/album"
                },
            )
        }
        _ => unreachable!(),
    })
}

pub async fn search_artwork(
    query: &str,
    kind: &str,
    providers: &[String],
    api_key: Option<&str>,
    region: Option<&str>,
    limits: &SearchLimits,
) -> (SearchResponse, BTreeMap<String, String>) {
    let mut response = SearchResponse::default();
    let mut modes = BTreeMap::new();
    let q = query.trim();
    if q.is_empty() || q.chars().count() > 512 || !matches!(kind, "song" | "album" | "artist") {
        response.errors.push(ProviderError {
            provider: "request".into(),
            message: "封面搜索词或搜索类型无效".into(),
        });
        return (response, modes);
    }
    let client = match client() {
        Ok(c) => c,
        Err(message) => {
            response.errors.push(ProviderError {
                provider: "request".into(),
                message,
            });
            return (response, modes);
        }
    };
    let defaults = ["musicbrainz", "itunes", "netease", "qq"].map(String::from);
    let providers = if providers.is_empty() {
        &defaults[..]
    } else {
        providers
    };
    let mut wanted = HashSet::new();
    for p in providers {
        if let Some(id) = canonical_provider(p) {
            wanted.insert(id);
        } else {
            response.errors.push(ProviderError {
                provider: p.clone(),
                message: "不支持的数据源".into(),
            });
        }
    }
    let run = |id: &'static str| {
        let enabled = wanted.contains(id) && kind != "song";
        let client = &client;
        async move {
            if !enabled {
                return Ok(Vec::new());
            }
            direct(
                client,
                id,
                kind,
                q,
                api_key,
                country(region),
                limits.for_provider(id),
            )
            .await
        }
    };
    let (it, mb, ne, qq, lf, kw, kg) = tokio::join!(
        run("itunes"),
        run("musicbrainz"),
        run("netease"),
        run("qq"),
        run("lastfm"),
        run("kuwo"),
        run("kugou")
    );
    for (provider, result) in [
        ("itunes", it),
        ("musicbrainz", mb),
        ("netease", ne),
        ("qq", qq),
        ("lastfm", lf),
        ("kuwo", kw),
        ("kugou", kg),
    ] {
        match result {
            Ok(mut rows) if !rows.is_empty() => {
                wanted.remove(provider);
                let mode = if kind == "artist" && matches!(provider, "itunes" | "musicbrainz") {
                    "artist_albums"
                } else {
                    kind
                };
                modes.insert(provider.to_owned(), mode.to_owned());
                response.results.append(&mut rows);
            }
            Err(message) => {
                // Do not retry a failed direct query as a song search.
                // Song fallback remains available for unsupported or empty lists.
                wanted.remove(provider);
                response.errors.push(ProviderError {
                    provider: provider.into(),
                    message,
                });
            }
            _ => (),
        }
    }
    if !wanted.is_empty() {
        let fallback: Vec<_> = wanted.into_iter().map(str::to_owned).collect();
        for id in &fallback {
            modes.insert(
                id.clone(),
                if kind == "song" {
                    "song"
                } else {
                    "song_filter"
                }
                .into(),
            );
        }
        let mut songs = search_with_limits(q, &fallback, api_key, region, limits).await;
        if let Err(message) = netease::fill_netease_covers(&client, &mut songs.results).await {
            response.errors.push(ProviderError {
                provider: "netease".into(),
                message,
            });
        }
        response.results.append(&mut songs.results);
        response.errors.append(&mut songs.errors);
    }
    order_response(&mut response, providers);
    (response, modes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn missing_lastfm_key_does_not_trigger_a_second_lookup() {
        let closed = create_network_limit(1);
        closed.close();
        let (reply, modes) = network_scope(
            closed,
            search_artwork(
                "sample",
                "album",
                &["lastfm".into()],
                None,
                None,
                &SearchLimits::default(),
            ),
        )
        .await;
        assert_eq!(reply.errors.len(), 1);
        assert!(reply.errors[0].message.contains("API key"));
        assert!(reply.results.is_empty() && modes.is_empty());
    }

    #[test]
    fn musicbrainz_omits_releases_known_to_have_no_front_art() {
        let mut item = json!({"id":"01ab23cd-1234-4567-8090-badcafe01234",
            "title":"Album","cover-art-archive":{"front":false,"back":true}});
        assert!(parse_item("musicbrainz", "album", &item).is_none());
        item["cover-art-archive"]["front"] = json!(true);
        assert!(parse_item("musicbrainz", "album", &item).is_some());
    }

    #[test]
    fn kuwo_direct_results_validate_ids_and_separate_albums_from_portraits() {
        let album = json!({"albumid":"42","artist":"Artist","name":"Album","pub":"2001-01-02",
            "hts_img":"https://img2.kuwo.cn/star/albumcover/240/11/22/33.jpg"});
        let artist = json!({"ARTISTID":45,"ARTIST":"Artist",
            "hts_PICPATH":"https://img2.kuwo.cn/star/starheads/240/11/22/33.png"});
        let release = parse_item("kuwo", "album", &album).unwrap();
        assert_eq!(release.id, "artwork:album:42");
        assert_eq!(release.title, "Album");
        assert_eq!(release.year.as_deref(), Some("2001"));
        assert_eq!(release.artists, ["Artist"]);
        let portrait = parse_item("kuwo", "artist", &artist).unwrap();
        assert_eq!(portrait.id, "artwork:artist:45");
        assert_eq!(portrait.title, "Artist");
        assert_eq!(portrait.artists, ["Artist"]);
        assert!(portrait.album.is_empty());
        assert!(parse_item("kuwo", "artist", &album).is_none());
        assert!(parse_item("kuwo", "album", &artist).is_none());
        for (key, value) in [
            ("albumid", "0"),
            ("albumid", "not-an-id"),
            ("name", "  "),
            ("hts_img", "https://img2.kuwo.cn/star/starheads/120/1.png"),
            (
                "hts_img",
                "https://img2.kuwo.cn.invalid/star/albumcover/a.jpg",
            ),
            (
                "hts_img",
                "https://example.mzstatic.com/star/albumcover/a.jpg",
            ),
        ] {
            let mut invalid = album.clone();
            invalid[key] = json!(value);
            assert!(parse_item("kuwo", "album", &invalid).is_none());
        }
    }

    #[tokio::test]
    async fn kuwo_dispatch_uses_direct_album_and_artist_lists() {
        let query = "fixture-kuwo-direct-art";
        let closed = create_network_limit(1);
        closed.close();
        for kind in ["album", "artist"] {
            let entry = SearchResult {
                provider: "kuwo".into(),
                id: format!("artwork:{kind}:42"),
                title: "Sample".into(),
                ..Default::default()
            };
            let key = response_cache::Key::search(
                &format!("artwork:{kind}:kuwo"),
                query,
                None,
                None,
                DEFAULT_SEARCH_LIMIT,
            );
            response_cache::put(key, vec![entry.clone()], Completeness::Complete).await;
            let (result, modes) = network_scope(
                closed.clone(),
                search_artwork(
                    query,
                    kind,
                    &["酷我".into()],
                    None,
                    None,
                    &SearchLimits::default(),
                ),
            )
            .await;
            assert!(result.errors.is_empty());
            assert_eq!(modes["kuwo"], kind);
            assert_eq!(result.results, [entry]);
        }
    }

    #[test]
    fn direct_artwork_shapes_never_masquerade_as_tracks() {
        let fixtures = [
            (
                "itunes",
                "album",
                json!({"collectionId":17,"artistName":"One","collectionName":"Test","artworkUrl100":"https://is1.mzstatic.com/image/100x100bb.jpg"}),
            ),
            (
                "musicbrainz",
                "album",
                json!({"id":"01ab23cd-1234-4567-8090-badcafe01234","title":"Test","artist-credit":[{"artist":{"name":"One"}}]}),
            ),
            (
                "netease",
                "artist",
                json!({"id":27,"name":"Test","img1v1Url":"http://p1.music.126.net/example.png"}),
            ),
            (
                "qq",
                "artist",
                json!({"singerMID":"abc123","singerName":"Test"}),
            ),
            (
                "qq",
                "album",
                json!({"albumMID":"a1","albumName":"Test","singerName":"One"}),
            ),
            (
                "lastfm",
                "album",
                json!({"name":"Test","artist":"One","image":[{"#text":"https://lastfm.freetls.fastly.net/i/u/300x300/1.jpg"}]}),
            ),
        ];
        for (provider, kind, row) in fixtures {
            let found = parse_item(provider, kind, &row).unwrap();
            assert_eq!(found.title, "Test");
            assert!(found.id.starts_with(&format!("artwork:{kind}:")));
            assert!(found.cover_url.as_deref().unwrap().starts_with("https://"));
            if kind == "album" {
                assert_eq!(found.artists, ["One"])
            }
        }
        assert!(
            parse_item(
                "netease",
                "album",
                &json!({"id":1,"name":"not artwork","picUrl":"https://example.invalid/a.jpg"})
            )
            .is_none()
        );
        assert!(parse_item("qq", "artist", &json!({"mid":"invalid id","name":"Test"})).is_none());
    }

    #[tokio::test]
    async fn collection_lookup_is_distinct_from_an_already_truncated_song_search() {
        let query = "fixture-artist-late-album";
        let mut limits = SearchLimits {
            default: 1,
            providers: BTreeMap::new(),
        };
        limits.providers.insert("itunes".to_owned(), 1);
        let track = SearchResult {
            provider: "itunes".into(),
            title: "Unrelated first result".into(),
            ..Default::default()
        };
        let album=parse_item("itunes","artist",&json!({"collectionId":18,"collectionName":"Later album","artistName":query,"artworkUrl100":"https://is1.mzstatic.com/image/100x100bb.jpg"})).unwrap();
        for (name, row) in [("itunes", track), ("artwork:artist:itunes", album)] {
            response_cache::put(
                response_cache::Key::search(name, query, Some("US"), None, 1),
                vec![row],
                Completeness::Complete,
            )
            .await;
        }
        let (reply, modes) = search_artwork(
            query,
            "artist",
            &["itunes".into()],
            None,
            Some("US"),
            &limits,
        )
        .await;
        assert!(reply.errors.is_empty());
        assert_eq!(modes["itunes"], "artist_albums");
        assert_eq!(reply.results[0].title, "Later album");
        assert_eq!(reply.results.len(), 1);
    }
}
