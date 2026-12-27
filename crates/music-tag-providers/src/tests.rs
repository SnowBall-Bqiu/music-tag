use super::*;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};

fn fixture(provider: &str) -> Value {
    let source = match provider {
        "musicbrainz" => include_str!("../tests/fixtures/musicbrainz.json"),
        "itunes" => include_str!("../tests/fixtures/itunes.json"),
        "netease" => include_str!("../tests/fixtures/netease.json"),
        "qq" => include_str!("../tests/fixtures/qq.json"),
        _ => unreachable!(),
    };
    serde_json::from_str(source).unwrap()
}

#[test]
fn maps_four_distinct_platform_shapes_without_fabricating_lyrics() {
    for provider in ["musicbrainz", "itunes", "netease", "qq"] {
        let results = parse_search(provider, &fixture(provider), DEFAULT_SEARCH_LIMIT).unwrap();
        assert_eq!(results.len(), 1, "{provider}");
        let song = &results[0];
        assert!(!song.id.is_empty());
        assert!(!song.title.is_empty());
        assert_eq!(
            song.track.as_deref(),
            Some(if provider == "musicbrainz" { "03" } else { "3" })
        );
        assert!(song.lyrics.is_none());
        assert!(
            song.cover_url
                .as_ref()
                .is_some_and(|url| url.starts_with("https://"))
        );
    }
    let song = &parse_search("netease", &fixture("netease"), DEFAULT_SEARCH_LIMIT).unwrap()[0];
    assert_eq!(song.artists, ["示例歌手", "合作歌手"]);
    assert_eq!(song.year.as_deref(), Some("2009"));
}

#[test]
fn distinguishes_empty_results_from_changed_and_denied_responses() {
    assert!(
        parse_search(
            "netease",
            &json!({"code": 200, "result": {"songCount": 0}}),
            DEFAULT_SEARCH_LIMIT
        )
        .unwrap()
        .is_empty()
    );
    assert!(
        parse_search(
            "itunes",
            &json!({"resultCount": 0, "results": []}),
            DEFAULT_SEARCH_LIMIT
        )
        .unwrap()
        .is_empty()
    );
    assert!(
        parse_search(
            "qq",
            &json!({"code": 0, "req_0": {"code": 1001}}),
            DEFAULT_SEARCH_LIMIT
        )
        .unwrap_err()
        .contains("1001")
    );
    assert!(
        parse_search("netease", &json!({"code": 301}), DEFAULT_SEARCH_LIMIT)
            .unwrap_err()
            .contains("凭据")
    );
    assert!(
        parse_search(
            "musicbrainz",
            &json!({"error": "bad query"}),
            DEFAULT_SEARCH_LIMIT
        )
        .is_err()
    );
    assert!(
        parse_search(
            "musicbrainz",
            &json!({"recordings": [{"new_id_field": "1"}]}),
            DEFAULT_SEARCH_LIMIT,
        )
        .is_err()
    );
    assert!(
        parse_search(
            "qq",
            &json!({"code": 0, "req_0": {"code": 0, "data": {}}}),
            DEFAULT_SEARCH_LIMIT
        )
        .is_err()
    );
}

#[test]
fn parser_honors_counts_above_and_below_previous_default() {
    let fixture = fixture("itunes");
    let item = fixture["results"][0].clone();
    let results: Vec<_> = (1..=30)
        .map(|id| {
            let mut item = item.clone();
            item["trackId"] = json!(id);
            item
        })
        .collect();
    let response = json!({"resultCount":results.len(),"results":results});
    assert_eq!(parse_search("itunes", &response, 3).unwrap().len(), 3);
    assert_eq!(parse_search("itunes", &response, 25).unwrap().len(), 25);
}

#[test]
fn netease_empty_and_unavailable_lists_are_distinct() {
    for (kind, key, count) in [
        ("song", "songs", "songCount"),
        ("album", "albums", "albumCount"),
        ("artist", "artists", "artistCount"),
    ] {
        let visible = json!({"code":200,"result":{key:[{"id":1}]}});
        assert_eq!(netease_list(&visible, kind).unwrap().len(), 1);
        let empty = json!({"code":200,"result":{count:0}});
        assert!(netease_list(&empty, kind).unwrap().is_empty());
        let hidden = json!({"code":200,"abroad":true,"result":"TEST_OPAQUE"});
        let message = netease_list(&hidden, kind).unwrap_err();
        assert!(message.contains("未返回可读列表") && !message.contains("TEST_OPAQUE"));
        assert!(netease_list(&json!({"code":200,"result":{count:1}}), kind).is_err());
    }
}

#[test]
fn maps_modern_netease_details_and_missing_optional_fields() {
    let song = parse_song(
        "netease",
        &json!({"id": 9, "name": "Minimal", "ar": [{"name": "Artist"}], "al": {"name": "Album"}}),
    )
    .unwrap();
    assert_eq!(song.artists, ["Artist"]);
    assert_eq!(song.album, "Album");
    assert!(song.year.is_none());
    assert!(song.cover_url.is_none());
    assert!(parse_song("netease", &json!({"id": 9})).is_none());
}

#[test]
fn maps_verified_disc_genre_and_comment_fields_without_guessing() {
    let song = parse_song(
        "itunes",
        &json!({
            "kind":"song", "trackId":1, "trackName":"Track", "discNumber":2,
            "primaryGenreName":"Alternative", "longDescription":"not a track comment"
        }),
    )
    .unwrap();
    assert_eq!(song.disc.as_deref(), Some("2"));
    assert_eq!(song.genre.as_deref(), Some("Alternative"));
    assert!(song.comment.is_none());

    for (cd, expected) in [
        (json!("2/3"), Some("2")),
        (json!(1), Some("1")),
        (json!("0"), None),
        (json!("4/2"), None),
        (json!("CD A"), None),
    ] {
        let song = parse_song("netease", &json!({"id":1,"name":"Track","cd":cd})).unwrap();
        assert_eq!(song.disc.as_deref(), expected);
        assert!(song.genre.is_none());
        assert!(song.comment.is_none());
    }
    let song = parse_song(
        "qq",
        &json!({
            "mid":"SongMid", "title":"Track", "index_cd":2,
            "genre":36, "subtitle":"Live version"
        }),
    )
    .unwrap();
    assert_eq!(song.disc.as_deref(), Some("2"));
    assert_eq!(song.genre.as_deref(), Some("Rock"));
    assert_eq!(song.comment.as_deref(), Some("Live version"));
    assert!(qq_genre(&json!(9999)).is_none());
    assert!(qq_genre(&json!("unknown")).is_none());
    assert!(qq_genre(&json!(-1)).is_none());
    let song = parse_song(
        "musicbrainz",
        &json!({
            "id":"11111111-2222-4333-8444-555555555555", "title":"Track",
            "genres":[{"name":"rock","count":2}],
            "disambiguation":"do not write this as a comment",
            "releases":[{"title":"Album","media":[{"position":3}]}]
        }),
    )
    .unwrap();
    assert_eq!(song.disc.as_deref(), Some("3"));
    assert_eq!(song.genre.as_deref(), Some("rock"));
    assert!(song.comment.is_none());

    let mut old_json = serde_json::to_value(song).unwrap();
    for field in ["disc", "genre", "comment"] {
        old_json.as_object_mut().unwrap().remove(field);
    }
    let old: SearchResult = serde_json::from_value(old_json).unwrap();
    assert!(old.disc.is_none() && old.genre.is_none() && old.comment.is_none());
}

#[test]
fn metadata_redirects_and_images_respect_the_selected_origin() {
    let origin = Url::parse("https://ws.audioscrobbler.com/2.0/").unwrap();
    assert!(metadata_redirect(&origin, &origin.join("next").unwrap()));
    for url in [
        "http://ws.audioscrobbler.com/",
        "https://wrong.invalid/",
        "https://ws.audioscrobbler.com:444/",
    ] {
        assert!(!metadata_redirect(&origin, &Url::parse(url).unwrap()));
    }
    assert_eq!(
        itunes_image(&json!({"artworkUrl100":"http://is1.mzstatic.com/cover.jpg"})).as_deref(),
        Some("https://is1.mzstatic.com/cover.jpg")
    );
    assert!(itunes_image(&json!({"artworkUrl100":"https://img2.kuwo.cn/wrong.jpg"})).is_none());
    let item = json!({"id":"00000000-1111-4444-8888-aaaaaaaaaaaa","title":"Example",
        "releases":[{"id":"00000000-2222-4444-8888-aaaaaaaaaaaa","cover-art-archive":{"front":false}}]});
    assert!(
        parse_song("musicbrainz", &item)
            .unwrap()
            .cover_url
            .is_none()
    );
}

#[test]
fn dates_and_lyrics_preserve_unicode_and_decode_only_once() {
    assert_eq!(year_from_millis(1), Some("1970".into()));
    assert_eq!(year_from_millis(1_704_067_200_000), Some("2024".into()));
    assert_eq!(year_from_millis(951_782_400_000), Some("2000".into()));
    assert_eq!(year_from_millis(0), None);
    assert_eq!(
        decode_lyric_entities("[00:01]中文&#10;A &amp; B &#x27; &unknown; &amp;lt;"),
        "[00:01]中文\nA & B ' &unknown; &lt;"
    );
}

#[test]
fn rejects_local_or_deceptive_artwork_urls_and_non_images() {
    for bad in [
        "http://y.qq.com/a.jpg",
        "https://localhost/a.jpg",
        "https://127.0.0.1/a.jpg",
        "https://y.qq.com.evil.test/a.jpg",
        "https://evilmzstatic.com/a.jpg",
        "https://user@y.qq.com/a.jpg",
        "https://y.qq.com:444/a.jpg",
        "file:///C:/private.jpg",
    ] {
        assert!(!allowed_cover_url(&Url::parse(bad).unwrap()), "{bad}");
    }
    for good in [
        "https://is1-ssl.mzstatic.com/a.jpg",
        "https://p1.music.126.net/a.jpg",
        "https://y.qq.com/a.jpg",
        "https://coverartarchive.org/a",
        "https://ia800000.us.archive.org/a.jpg",
    ] {
        assert!(allowed_cover_url(&Url::parse(good).unwrap()), "{good}");
    }
    assert!(is_supported_image(b"\x89PNG\r\n\x1a\nfixture"));
    assert!(!is_supported_image(b"<html>blocked</html>"));
}

async fn mock_response(status: &str, headers: &str, body: &str) -> Response {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let wire = format!("HTTP/1.1 {status}\r\nConnection: close\r\n{headers}\r\n{body}");
    tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let mut request = [0; 2048];
        let _ = stream.read(&mut request).await;
        stream.write_all(wire.as_bytes()).await.unwrap();
    });
    Client::new()
        .get(format!("http://{address}/fixture"))
        .send()
        .await
        .unwrap()
}

#[tokio::test]
async fn concurrent_metadata_queries_share_the_actual_http_response() {
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/same-album", listener.local_addr().unwrap());
    let requests = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&requests);
    let service = tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let mut buffer = [0u8; 1024];
            let len = socket.read(&mut buffer).await.unwrap();
            assert!(String::from_utf8_lossy(&buffer[..len]).contains("GET /same-album?limit=1"));
            count.fetch_add(1, Ordering::SeqCst);
            let payload = r#"{"title":"fixture"}"#;
            let header = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                payload.len()
            );
            socket.write_all(header.as_bytes()).await.unwrap();
            socket.write_all(payload.as_bytes()).await.unwrap();
        }
    });
    let client = Client::builder().no_proxy().build().unwrap();
    let mut operations = tokio::task::JoinSet::new();
    for _ in 0..32 {
        let url = url.clone();
        let client = client.clone();
        operations.spawn(async move { musicbrainz_json(&client, &url, &[("limit", "1")]).await });
    }
    while let Some(reply) = operations.join_next().await {
        assert_eq!(reply.unwrap().unwrap()["title"], "fixture");
    }
    assert_eq!(
        musicbrainz_json(&client, &url, &[("limit", "1")])
            .await
            .unwrap()["title"],
        "fixture"
    );
    assert_eq!(requests.load(Ordering::SeqCst), 1);
    service.abort();
    assert!(service.await.unwrap_err().is_cancelled());
}

#[test]
fn json_budget_counts_nested_allocations_and_source_order_is_stable() {
    let row = json!({"data":[{"a":"A".repeat(100_000)},{"b":"B".repeat(200_000)}]});
    assert!(json_weight(&row) > 300_000);
    let mut response = SearchResponse::default();
    for (provider, id) in [
        ("netease", "1"),
        ("itunes", "2"),
        ("qq", "3"),
        ("itunes", "4"),
    ] {
        response.results.push(SearchResult {
            provider: provider.into(),
            id: id.into(),
            ..Default::default()
        });
    }
    order_response(
        &mut response,
        &["itunes".into(), "qq".into(), "netease".into()],
    );
    assert_eq!(
        response
            .results
            .iter()
            .map(|v| v.id.as_str())
            .collect::<Vec<_>>(),
        ["2", "4", "3", "1"]
    );
}

#[tokio::test]
async fn local_mock_checks_json_http_errors_and_both_body_limits() {
    let body = r#"{"results":[],"resultCount":0}"#;
    let response = mock_response(
        "200 OK",
        &format!(
            "Content-Length: {}\r\nContent-Type: application/json\r\n",
            body.len()
        ),
        body,
    )
    .await;
    assert_eq!(read_json(response).await.unwrap()["resultCount"], 0);

    let response = mock_response("403 Forbidden", "Content-Length: 0\r\n", "").await;
    assert!(read_json(response).await.unwrap_err().contains("凭据"));
    let response = mock_response("429 Too Many Requests", "Content-Length: 0\r\n", "").await;
    assert!(read_json(response).await.unwrap_err().contains("频繁"));

    let response = mock_response("200 OK", "Content-Length: 6\r\n", "123456").await;
    assert!(
        read_limited(response, 5)
            .await
            .unwrap_err()
            .contains("超过")
    );
    let response = mock_response(
        "200 OK",
        "Transfer-Encoding: chunked\r\n",
        "6\r\n123456\r\n0\r\n\r\n",
    )
    .await;
    assert!(
        read_limited(response, 5)
            .await
            .unwrap_err()
            .contains("超过")
    );

    let response = mock_response("200 OK", "Content-Length: 7\r\n", "<html/>").await;
    assert!(read_json(response).await.unwrap_err().contains("JSON"));
}

#[test]
fn certificate_failures_have_distinct_sanitized_diagnostics() {
    use rustls::{CertificateError, Error};
    let issue = |reason| {
        let nested = std::io::Error::other(Error::InvalidCertificate(reason));
        certificate_issue(&nested).unwrap()
    };
    assert!(issue(CertificateError::UnknownIssuer).contains("签发机构"));
    assert!(issue(CertificateError::NotValidForName).contains("主机名"));
    assert!(issue(CertificateError::Expired).contains("有效期"));
    assert_eq!(
        certificate_issue(&std::io::Error::other("ordinary error")),
        None
    );
}

#[tokio::test]
async fn invalid_user_input_fails_without_network_requests() {
    assert_eq!(search(" ", &[]).await.errors[0].provider, "request");
    assert_eq!(
        search("query", &["unknown".into()]).await.errors[0].provider,
        "unknown"
    );
    assert!(fetch_details("netease", "../private").await.is_err());
    assert!(fetch_details("qq", "a/b").await.is_err());
    assert!(fetch_details("musicbrainz", "invalid-id").await.is_err());
    assert!(download_cover("https://localhost/private").await.is_err());
}

#[tokio::test]
#[ignore = "Live anonymous provider smoke; requires Internet and contacts four services"]
async fn live_search_details_and_artwork() {
    for provider in ["musicbrainz", "itunes", "netease", "qq"] {
        let response = search("Bohemian Rhapsody", &[provider.into()]).await;
        assert!(
            response.errors.is_empty(),
            "{provider}: {:?}",
            response.errors
        );
        let first = response
            .results
            .first()
            .unwrap_or_else(|| panic!("{provider}: no real results"));
        let details = fetch_details(provider, &first.id)
            .await
            .unwrap_or_else(|error| panic!("{provider} details: {error}"));
        assert_eq!(details.id, first.id);
        assert!(!details.title.is_empty());
        if provider == "netease" || provider == "qq" {
            assert!(
                details
                    .lyrics
                    .as_ref()
                    .is_some_and(|lyrics| !lyrics.is_empty())
            );
        }
        if provider != "musicbrainz" {
            let cover = details.cover_url.as_deref().expect("cover URL");
            let bytes = download_cover(cover)
                .await
                .unwrap_or_else(|error| panic!("{provider} cover: {error}"));
            assert!(is_supported_image(&bytes));
        }
        eprintln!(
            "{provider}: {} results; details {}, lyrics {}, cover {}",
            response.results.len(),
            details.id,
            details.lyrics.is_some(),
            details.cover_url.is_some()
        );
    }
}
