//! A request budget shared by all providers within one operation.
//!
//! The scope follows directly awaited/joined futures. Tokio spawned tasks do not
//! inherit task locals: wrap each spawned future in `network_scope` with the same
//! `Arc` when an operation schedules its own tasks.

use std::{
    future::Future,
    sync::{Arc, OnceLock},
};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use tokio::{
    sync::Mutex,
    time::{Duration, Instant},
};

/// Serialize only the start of requests for one platform. Waiting for a rate
/// window never holds global network capacity, while waiting for that capacity
/// keeps the platform turn so already-throttled requests cannot later burst.
struct SendGate {
    last: Mutex<Option<Instant>>,
    interval: Duration,
}
impl SendGate {
    const fn new(interval: Duration) -> Self {
        Self {
            last: Mutex::const_new(None),
            interval,
        }
    }
    async fn acquire(&self) -> Result<OwnedSemaphorePermit, String> {
        let mut last = self.last.lock().await;
        if let Some(sent) = *last {
            tokio::time::sleep_until(sent + self.interval).await;
        }
        let permit = acquire().await?;
        *last = Some(Instant::now());
        Ok(permit)
    }
}

pub(crate) async fn acquire_for(provider: &str) -> Result<OwnedSemaphorePermit, String> {
    static GATES: OnceLock<[SendGate; 8]> = OnceLock::new();
    let index = match provider {
        "musicbrainz" => 0,
        "itunes" => 1,
        "netease" => 2,
        "qq" => 3,
        "kugou" => 4,
        "kuwo" => 5,
        "lastfm" => 6,
        "vgmdb" => 7,
        _ => return acquire().await,
    };
    let gates = GATES.get_or_init(|| {
        [1100, 3100, 300, 300, 500, 500, 500, 1100]
            .map(|millis| SendGate::new(Duration::from_millis(millis)))
    });
    gates[index].acquire().await
}

tokio::task_local! {
    static NETWORK_LIMIT: Arc<Semaphore>;
}

/// Create one budget for an entire batch, including search, details and artwork.
/// Core validates user input; clamping also makes this public API safe to call.
pub fn create_network_limit(limit: usize) -> Arc<Semaphore> {
    Arc::new(Semaphore::new(limit.clamp(1, 12)))
}

/// Run a future with an existing shared budget. No permit is held by the scope.
pub async fn network_scope<F: Future>(limit: Arc<Semaphore>, future: F) -> F::Output {
    NETWORK_LIMIT.scope(limit, future).await
}

/// Create an operation budget, or inherit the enclosing budget when nested.
/// Calling this per song inside an already scoped batch cannot multiply limits.
pub async fn with_network_concurrency<F: Future>(limit: usize, future: F) -> F::Output {
    let shared = NETWORK_LIMIT
        .try_with(Arc::clone)
        .unwrap_or_else(|_| create_network_limit(limit));
    network_scope(shared, future).await
}

/// Call only immediately before an actual HTTP send, and hold through the body.
/// The owned permit is released when a request fails or its future is cancelled.
pub(crate) async fn acquire() -> Result<OwnedSemaphorePermit, String> {
    static DEFAULT_LIMIT: OnceLock<Arc<Semaphore>> = OnceLock::new();
    let shared = NETWORK_LIMIT
        .try_with(Arc::clone)
        .unwrap_or_else(|_| Arc::clone(DEFAULT_LIMIT.get_or_init(|| create_network_limit(4))));
    shared
        .acquire_owned()
        .await
        .map_err(|_| "网络请求队列已关闭".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
        task::JoinSet,
        time::{Duration, timeout},
    };

    #[test]
    fn limits_are_clamped() {
        assert_eq!(create_network_limit(0).available_permits(), 1);
        assert_eq!(create_network_limit(50).available_permits(), 12);
    }

    #[tokio::test]
    async fn platform_dispatches_keep_spacing_after_global_queue_congestion() {
        let shared = create_network_limit(1);
        let blocking = Arc::clone(&shared).acquire_owned().await.unwrap();
        let gate = Arc::new(SendGate::new(Duration::from_millis(40)));
        let sent = Arc::new(Mutex::new(Vec::new()));
        let mut requests = JoinSet::new();
        for _ in 0..3 {
            let gate = Arc::clone(&gate);
            let sent = Arc::clone(&sent);
            requests.spawn(network_scope(Arc::clone(&shared), async move {
                let _permit = gate.acquire().await.unwrap();
                sent.lock().await.push(Instant::now());
            }));
        }
        // The global queue outlives several platform windows. Each dispatch
        // must still start its own interval after capacity actually returns.
        tokio::time::sleep(Duration::from_millis(120)).await;
        assert!(sent.lock().await.is_empty());
        drop(blocking);
        while let Some(done) = requests.join_next().await {
            done.unwrap();
        }
        let sent = sent.lock().await;
        assert_eq!(sent.len(), 3);
        assert!(
            sent.windows(2)
                .all(|pair| pair[1].duration_since(pair[0]) >= Duration::from_millis(40))
        );
        assert_eq!(shared.available_permits(), 1);
    }

    #[tokio::test]
    async fn platform_cooldown_does_not_hold_global_capacity_and_is_cancellable() {
        let shared = create_network_limit(1);
        let gate = Arc::new(SendGate::new(Duration::from_millis(120)));
        drop(
            network_scope(Arc::clone(&shared), gate.acquire())
                .await
                .unwrap(),
        );
        let waiting_gate = Arc::clone(&gate);
        let waiting = tokio::spawn(network_scope(Arc::clone(&shared), async move {
            waiting_gate.acquire().await
        }));
        tokio::task::yield_now().await;
        assert_eq!(shared.available_permits(), 1);
        let unrelated = SendGate::new(Duration::ZERO);
        let permit = timeout(
            Duration::from_millis(50),
            network_scope(Arc::clone(&shared), unrelated.acquire()),
        )
        .await
        .unwrap()
        .unwrap();
        drop(permit);
        waiting.abort();
        assert!(waiting.await.unwrap_err().is_cancelled());
        drop(
            timeout(
                Duration::from_secs(1),
                network_scope(Arc::clone(&shared), gate.acquire()),
            )
            .await
            .unwrap()
            .unwrap(),
        );
        assert_eq!(shared.available_permits(), 1);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn local_http_requests_share_budget_and_hold_permit_through_body() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/fixture", listener.local_addr().unwrap());
        let active = Arc::new(AtomicUsize::new(0));
        let peak = Arc::new(AtomicUsize::new(0));
        let server_active = Arc::clone(&active);
        let server_peak = Arc::clone(&peak);
        let server = tokio::spawn(async move {
            let mut handlers = JoinSet::new();
            for _ in 0..8 {
                let (mut stream, _) = listener.accept().await.unwrap();
                let active = Arc::clone(&server_active);
                let peak = Arc::clone(&server_peak);
                handlers.spawn(async move {
                    let mut request = [0; 2048];
                    assert!(stream.read(&mut request).await.unwrap() > 0);
                    let concurrent = active.fetch_add(1, Ordering::SeqCst) + 1;
                    peak.fetch_max(concurrent, Ordering::SeqCst);
                    stream
                        .write_all(
                            b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n",
                        )
                        .await
                        .unwrap();
                    // Headers arrive immediately, but the permit must stay held
                    // while the response body is still being downloaded.
                    tokio::time::sleep(Duration::from_millis(35)).await;
                    active.fetch_sub(1, Ordering::SeqCst);
                    stream.write_all(b"{}").await.unwrap();
                });
            }
            while let Some(done) = handlers.join_next().await {
                done.unwrap();
            }
        });
        let shared = create_network_limit(2);
        let client = reqwest::Client::new();
        timeout(
            Duration::from_secs(5),
            network_scope(Arc::clone(&shared), async {
                let mut requests = JoinSet::new();
                for _ in 0..8 {
                    let client = client.clone();
                    let url = url.clone();
                    // Spawned tasks explicitly receive the batch's one shared Arc.
                    requests.spawn(network_scope(Arc::clone(&shared), async move {
                        // A nested operation must not replace 2 by its own 12.
                        with_network_concurrency(12, crate::get_json(&client, "fixture", &url, &[]))
                            .await
                    }));
                }
                while let Some(result) = requests.join_next().await {
                    assert_eq!(result.unwrap().unwrap(), serde_json::json!({}));
                }
            }),
        )
        .await
        .unwrap();
        server.await.unwrap();
        assert_eq!(peak.load(Ordering::SeqCst), 2);
        assert_eq!(shared.available_permits(), 2);
    }

    #[tokio::test]
    async fn cancelling_inflight_body_and_queued_request_releases_capacity() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/fixture", listener.local_addr().unwrap());
        let (headers_sent, headers_received) = tokio::sync::oneshot::channel();
        let server = tokio::spawn(async move {
            let (mut first, _) = listener.accept().await.unwrap();
            let mut request = [0; 2048];
            assert!(first.read(&mut request).await.unwrap() > 0);
            first
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n")
                .await
                .unwrap();
            headers_sent.send(()).unwrap();
            // Keep the first body incomplete while a second request queues.
            let (mut second, _) = listener.accept().await.unwrap();
            assert!(second.read(&mut request).await.unwrap() > 0);
            second
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}")
                .await
                .unwrap();
        });
        let shared = create_network_limit(1);
        let client = reqwest::Client::new();
        let first_client = client.clone();
        let first_url = url.clone();
        let first = tokio::spawn(network_scope(Arc::clone(&shared), async move {
            crate::get_json(&first_client, "fixture", &first_url, &[]).await
        }));
        timeout(Duration::from_secs(2), headers_received)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(shared.available_permits(), 0);
        let queued_limit = Arc::clone(&shared);
        let queued = tokio::spawn(network_scope(queued_limit, async {
            let _permit = acquire().await.unwrap();
        }));
        tokio::task::yield_now().await;
        queued.abort();
        assert!(queued.await.unwrap_err().is_cancelled());
        first.abort();
        assert!(first.await.unwrap_err().is_cancelled());
        assert_eq!(shared.available_permits(), 1);
        let response = timeout(
            Duration::from_secs(2),
            network_scope(
                Arc::clone(&shared),
                crate::get_json(&client, "fixture", &url, &[]),
            ),
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(response, serde_json::json!({}));
        server.await.unwrap();
        assert_eq!(shared.available_permits(), 1);
    }

    #[tokio::test]
    async fn cached_search_never_acquires_network_permit() {
        let key = crate::response_cache::Key::search(
            "itunes",
            "network-budget-cache-fixture",
            Some("US"),
            None,
            crate::DEFAULT_SEARCH_LIMIT,
        );
        crate::response_cache::put(
            key,
            vec![crate::SearchResult {
                provider: "itunes".into(),
                id: "1".into(),
                title: "Cached".into(),
                ..Default::default()
            }],
            crate::Completeness::Complete,
        )
        .await;
        let closed = create_network_limit(1);
        closed.close();
        let response = timeout(
            Duration::from_secs(1),
            network_scope(
                closed,
                crate::search("network-budget-cache-fixture", &["itunes".into()]),
            ),
        )
        .await
        .unwrap();
        assert!(response.errors.is_empty());
        assert_eq!(response.results[0].title, "Cached");
    }
}
