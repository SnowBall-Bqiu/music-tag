//! One in-flight operation per key. Work remains owned by callers rather than
//! a detached task. A cancelled initializer releases the cell to another waiter.
//! Failure can be shared by current waiters but never enters the success cache.
use std::{
    collections::HashMap,
    future::Future,
    hash::Hash,
    sync::{Arc, Mutex, OnceLock, Weak},
};
use tokio::sync::OnceCell;

type Shared<T> = OnceCell<Result<T, String>>;
type Registry<K, T> = Mutex<HashMap<K, Weak<Shared<T>>>>;
pub(super) struct Flights<K, T>(OnceLock<Registry<K, T>>);
impl<K: Eq + Hash, T: Clone> Flights<K, T> {
    pub const fn new() -> Self {
        Self(OnceLock::new())
    }
    pub fn run<'a>(
        &'a self,
        key: K,
        work: impl Future<Output = Result<T, String>> + 'a,
    ) -> impl Future<Output = Result<T, String>> + 'a {
        // Nested HTTP, metadata and artwork futures can otherwise be copied
        // into every parent state machine, including the synchronous ABI.
        let work = Box::pin(work);
        let cell = {
            let mut map = self
                .0
                .get_or_init(Default::default)
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            map.retain(|_, entry| entry.strong_count() != 0);
            if let Some(cell) = map.get(&key).and_then(Weak::upgrade) {
                cell
            } else {
                let cell = Arc::new(OnceCell::new());
                map.insert(key, Arc::downgrade(&cell));
                cell
            }
        };
        async move { cell.get_or_init(|| work).await.clone() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        future::{pending, poll_fn},
        sync::atomic::{AtomicUsize, Ordering},
        task::Poll,
    };
    use tokio::sync::{Barrier, Notify};

    #[tokio::test]
    async fn simultaneous_album_artwork_calls_share_a_single_transfer() {
        const TRACKS: usize = 48;
        let flights = Arc::new(Flights::new());
        let started = Arc::new(AtomicUsize::new(0));
        let barrier = Arc::new(Barrier::new(TRACKS));
        let first = Arc::new(Notify::new());
        let mut tasks = tokio::task::JoinSet::new();
        for _ in 0..TRACKS {
            let flights = Arc::clone(&flights);
            let started = Arc::clone(&started);
            let barrier = Arc::clone(&barrier);
            let first = Arc::clone(&first);
            tasks.spawn(async move {
                // The default single-thread test runtime polls all callers to
                // pending before the test below releases the one producer.
                barrier.wait().await;
                let bytes: Vec<u8> = flights
                    .run("album/cover", async {
                        started.fetch_add(1, Ordering::SeqCst);
                        first.notified().await;
                        Ok(vec![19; 256 * 1024])
                    })
                    .await
                    .unwrap();
                assert_eq!(bytes.len(), 256 * 1024);
                assert_eq!(bytes[12345], 19);
            });
        }
        // Wait until every future actually owns a strong reference to the cell.
        tokio::time::timeout(std::time::Duration::from_secs(5), async {
            loop {
                if let Some(registry) = flights.0.get() {
                    let n = registry
                        .lock()
                        .unwrap()
                        .get("album/cover")
                        .map_or(0, Weak::strong_count);
                    if n == TRACKS {
                        break;
                    }
                }
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        assert_eq!(started.load(Ordering::SeqCst), 1);
        first.notify_one();
        while let Some(task) = tasks.join_next().await {
            task.unwrap()
        }
        assert_eq!(started.load(Ordering::SeqCst), 1);
        assert_eq!(
            flights.0.get().unwrap().lock().unwrap()["album/cover"].strong_count(),
            0
        );
    }

    async fn poll_pending<F: Future>(mut f: std::pin::Pin<&mut F>) {
        poll_fn(|cx| {
            assert!(f.as_mut().poll(cx).is_pending());
            Poll::Ready(())
        })
        .await
    }

    #[tokio::test]
    async fn cancelled_owner_releases_work_and_cancelled_waiter_does_not_abort_owner() {
        let calls: Flights<_, usize> = Flights::new();
        let mut owner = Box::pin(calls.run("A", pending()));
        poll_pending(owner.as_mut()).await;
        let mut waiting = Box::pin(calls.run("A", async { Ok(2) }));
        poll_pending(waiting.as_mut()).await;
        assert_eq!(calls.run("B", async { Ok(3) }).await, Ok(3));
        drop(owner);
        assert_eq!(waiting.await, Ok(2));
        let (tx, rx) = tokio::sync::oneshot::channel();
        let mut next = Box::pin(calls.run("A", async { Ok(rx.await.unwrap()) }));
        poll_pending(next.as_mut()).await;
        let mut abandoned = Box::pin(calls.run("A", async { Ok(99) }));
        poll_pending(abandoned.as_mut()).await;
        drop(abandoned);
        tx.send(4).unwrap();
        assert_eq!(next.await, Ok(4));
    }

    #[tokio::test]
    async fn completed_failures_are_not_negative_cached() {
        let calls: Flights<_, usize> = Flights::new();
        assert_eq!(
            calls.run(1, async { Err("offline".into()) }).await,
            Err("offline".into())
        );
        assert_eq!(calls.run(1, async { Ok(7) }).await, Ok(7));
        for i in 2..=2000 {
            assert_eq!(calls.run(i, async { Ok(i) }).await, Ok(i));
        }
        assert_eq!(calls.0.get().unwrap().lock().unwrap().len(), 1);
    }
}
