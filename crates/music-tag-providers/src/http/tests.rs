use super::*;
use crate::{fetch_cover, get_json, updates::fetch_release};
use reqwest::{Client, Url};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};

struct Fixture {
    url: Url,
    count: Arc<AtomicUsize>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Fixture {
    async fn serve(sequence: &[&'static str]) -> Self {
        let sequence = sequence.to_vec();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = Url::parse(&format!(
            "http://{}/fixture?search=PRIVATE",
            listener.local_addr().unwrap()
        ))
        .unwrap();
        let count = Arc::new(AtomicUsize::new(0));
        let seen = count.clone();
        let task = tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let mut buffer = [0; 2048];
                if stream.read(&mut buffer).await.unwrap_or(0) == 0 {
                    continue;
                }
                let index = seen.fetch_add(1, Ordering::SeqCst).min(sequence.len() - 1);
                let response = sequence[index];
                if !response.is_empty() {
                    let bytes = format!("HTTP/1.1 {response}");
                    let _ = stream.write_all(bytes.as_bytes()).await;
                }
            }
        });
        Self { url, count, task }
    }

    fn calls(&self) -> usize {
        self.count.load(Ordering::SeqCst)
    }
}

fn client() -> Client {
    Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap()
}

const BUSY: &str = "503 Service Unavailable\r\nContent-Length: 0\r\n\r\n";
const TRUNCATED: &str = "200 OK\r\nContent-Length: 80\r\n\r\npartial";
const MISSING: &str = "404 Not Found\r\nContent-Length: 0\r\n\r\n";
const OK: &str = "200 OK\r\nContent-Length: 2\r\n\r\n{}";

#[tokio::test]
async fn album_lookup_recovers_from_early_close_and_busy_service() {
    let f = Fixture::serve(&["", BUSY, OK]).await;
    let result = get_json(&client(), "fixture", f.url.as_str(), &[])
        .await
        .unwrap();
    assert!(result.is_object());
    assert_eq!(f.calls(), 3);
}

#[tokio::test]
async fn artwork_discards_partial_body_and_does_not_retry_missing_art() {
    let f = Fixture::serve(&[TRUNCATED, "200 OK\r\nContent-Length: 6\r\n\r\nGIF89a"]).await;
    assert_eq!(
        fetch_cover(&client(), f.url.clone()).await.unwrap(),
        b"GIF89a"
    );
    assert_eq!(f.calls(), 2);
    let missing = Fixture::serve(&[MISSING, OK]).await;
    let message = fetch_cover(&client(), missing.url.clone())
        .await
        .unwrap_err();
    assert!(message.contains("404") && !message.contains("PRIVATE"));
    assert_eq!(missing.calls(), 1);
}

#[tokio::test]
async fn github_retries_gateway_errors_but_preserves_distinct_terminal_states() {
    let f = Fixture::serve(&["502 Bad Gateway\r\nContent-Length: 0\r\n\r\n", OK]).await;
    assert!(
        fetch_release(&client(), f.url.as_str(), f.url.as_str())
            .await
            .unwrap()
            .is_some()
    );
    assert_eq!(f.calls(), 2);
    let missing = Fixture::serve(&[MISSING, OK]).await;
    assert!(
        fetch_release(&client(), missing.url.as_str(), missing.url.as_str())
            .await
            .unwrap()
            .is_none()
    );
    assert_eq!(missing.calls(), 1);
    for (reply, expected) in [
        ("403 Forbidden\r\nContent-Length: 0\r\n\r\n", "限制"),
        ("429 Too Many Requests\r\nContent-Length: 0\r\n\r\n", "限制"),
        (
            "302 Found\r\nLocation: /elsewhere\r\nContent-Length: 0\r\n\r\n",
            "重定向",
        ),
        ("200 OK\r\nContent-Length: 1\r\n\r\n<", "JSON"),
    ] {
        let f = Fixture::serve(&[reply, OK]).await;
        let message = fetch_release(&client(), f.url.as_str(), f.url.as_str())
            .await
            .unwrap_err();
        assert!(message.contains(expected) && !message.contains("PRIVATE"));
        assert_eq!(f.calls(), 1);
    }
}

#[tokio::test]
async fn a_single_official_page_check_can_recover_an_outage_but_never_follows_locations() {
    const WEB: &str = "302 Found\r\nLocation: https://github.com/SnowBall-Bqiu/music-tag/releases/tag/v2.1.0\r\nContent-Length: 0\r\n\r\n";
    let api = Fixture::serve(&[BUSY]).await;
    let web = Fixture::serve(&[WEB, OK]).await;
    let result = network::with_network_concurrency(
        1,
        fetch_release(&client(), api.url.as_str(), web.url.as_str()),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(api.calls(), 3);
    assert_eq!(web.calls(), 1);
    assert_eq!(result["source"], "github_releases_latest");
    assert_eq!(result["tag_name"], "v2.1.0");
    assert_eq!(
        result["html_url"],
        "https://github.com/SnowBall-Bqiu/music-tag/releases/tag/v2.1.0"
    );

    let healthy = Fixture::serve(&[OK]).await;
    assert_eq!(
        fetch_release(&client(), healthy.url.as_str(), web.url.as_str())
            .await
            .unwrap()
            .unwrap()["source"],
        "github_api"
    );
    for stop in [
        MISSING,
        "429 Limited\r\nContent-Length: 0\r\n\r\n",
        "503 Busy\r\nRetry-After: 8\r\nContent-Length: 0\r\n\r\n",
        "200 OK\r\nContent-Length: 3\r\n\r\nbad",
        "200 OK\r\nContent-Length: 2\r\n\r\n[]",
        "200 OK\r\nContent-Length: 9999999\r\n\r\n",
        WEB,
    ] {
        let rejected = Fixture::serve(&[stop]).await;
        let reply = fetch_release(&client(), rejected.url.as_str(), web.url.as_str()).await;
        assert!(reply.is_err() || (stop == MISSING && reply.unwrap().is_none()));
        assert_eq!(rejected.calls(), 1);
        assert_eq!(web.calls(), 1);
    }
}

#[tokio::test]
async fn web_release_rejects_ambiguous_redirects_and_cannot_invent_a_version() {
    let api = Fixture::serve(&[""]).await;
    for reply in [
        OK,
        "302 Found\r\nLocation: /wrong/repo/releases/tag/v3.0.0\r\nContent-Length: 0\r\n\r\n",
        "302 Found\r\nLocation: /SnowBall-Bqiu/music-tag/releases/tag/v3.0.0\r\nLocation: /other\r\nContent-Length: 0\r\n\r\n",
    ] {
        let web = Fixture::serve(&[reply, OK]).await;
        let error = fetch_release(&client(), api.url.as_str(), web.url.as_str())
            .await
            .unwrap_err();
        assert!(!error.contains("PRIVATE") && !error.contains("wrong"));
        assert_eq!(web.calls(), 1);
    }
}

#[tokio::test]
async fn retry_budget_does_not_overrun_or_keep_a_permit_while_sleeping() {
    let f = Fixture::serve(&[
        "503 Busy\r\nRetry-After: 5\r\nContent-Length: 0\r\n\r\n",
        OK,
    ])
    .await;
    let limit = network::create_network_limit(1);
    let request = get(
        client().get(f.url.clone()),
        "fixture",
        128,
        Duration::from_millis(650),
    );
    let result = network::network_scope(limit.clone(), async {
        tokio::pin!(request);
        tokio::select! {
            _ = sleep(Duration::from_millis(250)) => (),
            _ = &mut request => panic!("retry completed before Retry-After"),
        }
        assert_eq!(f.calls(), 1);
        assert_eq!(limit.available_permits(), 1);
        request.await
    })
    .await;
    assert!(matches!(result, Err(Failure::Timeout)));
    assert_eq!(limit.available_permits(), 1);
    assert_eq!(f.calls(), 1);
}

#[tokio::test]
async fn retry_limits_respect_server_instructions_and_reject_writes_and_oversize() {
    let f = Fixture::serve(&[BUSY]).await;
    let message = fetch_cover(&client(), f.url.clone()).await.unwrap_err();
    assert!(message.contains("503"));
    assert_eq!(f.calls(), 3);
    for value in [None, Some(Duration::from_secs(30))] {
        assert!(
            Failure::Status(StatusCode::SERVICE_UNAVAILABLE, value)
                .delay("cover", 0)
                .is_none()
        );
    }
    let f = Fixture::serve(&[OK]).await;
    let budget = Duration::from_secs(2);
    assert!(matches!(
        get(client().post(f.url.clone()), "fixture", 8, budget).await,
        Err(Failure::Other(_))
    ));
    assert_eq!(f.calls(), 0);
    assert!(matches!(
        get(client().get(f.url.clone()), "fixture", 1, budget).await,
        Err(Failure::Limit(1))
    ));
    assert_eq!(f.calls(), 1);
}
