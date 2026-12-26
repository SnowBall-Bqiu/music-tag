//! Short-lived successful metadata cache shared by search, composition and batch
//! matching. Failed requests are never cached or retried here. The bounded cache
//! is process-local; credentials and keys are never logged or serialized.

use super::SearchResult;
use std::{sync::OnceLock, time::Duration};
use tokio::{sync::Mutex, time::Instant};

#[derive(PartialEq, Eq, Clone, Hash)]
pub(super) struct Key {
    operation: &'static str,
    provider: String,
    value: String,
    country: String,
    credential: String,
    include_lyrics: bool,
    search_limit: Option<usize>,
}
pub(super) static SEARCH: super::flight::Flights<Key, Vec<SearchResult>> =
    super::flight::Flights::new();
pub(super) static DETAILS: super::flight::Flights<Key, SearchResult> =
    super::flight::Flights::new();
impl Key {
    pub fn search(
        provider: &str,
        query: &str,
        country: Option<&str>,
        credential: Option<&str>,
        limit: usize,
    ) -> Self {
        Self {
            operation: "search",
            provider: provider.into(),
            value: query.into(),
            country: country.unwrap_or("US").to_ascii_uppercase(),
            credential: credential.unwrap_or("").trim().into(),
            include_lyrics: false,
            search_limit: Some(limit),
        }
    }
    pub fn details(
        provider: &str,
        id: &str,
        lyrics: bool,
        country: Option<&str>,
        credential: Option<&str>,
    ) -> Self {
        Self {
            operation: "details",
            provider: provider.into(),
            value: id.into(),
            country: country.unwrap_or("US").to_ascii_uppercase(),
            credential: credential.unwrap_or("").trim().into(),
            include_lyrics: lyrics,
            search_limit: None,
        }
    }
}
struct Entry {
    key: Key,
    songs: Vec<SearchResult>,
    added: Instant,
    weight: usize,
}
static CACHE: OnceLock<Mutex<Vec<Entry>>> = OnceLock::new();
const BUDGET: usize = 8 * 1024 * 1024;
const MAX_ENTRIES: usize = 64;
const TTL: Duration = Duration::from_secs(300);

/// Transport/optional-endpoint failures remain retriable independently of the
/// localized warning text shown to users.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Completeness {
    Complete,
    Partial,
}

pub(super) async fn get(key: &Key) -> Option<Vec<SearchResult>> {
    let mut entries = CACHE.get_or_init(|| Mutex::new(Vec::new())).lock().await;
    entries.retain(|entry| entry.added.elapsed() < TTL);
    entries
        .iter()
        .find(|entry| &entry.key == key)
        .map(|entry| entry.songs.clone())
}
pub(super) fn song_bytes(song: &SearchResult) -> usize {
    std::mem::size_of::<SearchResult>()
        + song.id.len()
        + song.title.len()
        + song.provider.len()
        + song.album.len()
        + [
            &song.year,
            &song.track,
            &song.disc,
            &song.genre,
            &song.comment,
            &song.lyrics,
            &song.translated_lyrics,
            &song.cover_url,
            &song.url,
        ]
        .iter()
        .map(|v| v.as_ref().map_or(0, String::len))
        .sum::<usize>()
        + song
            .artists
            .iter()
            .chain(song.warnings.iter())
            .map(|s| s.len() + std::mem::size_of::<String>())
            .sum::<usize>()
}

pub(super) async fn put(key: Key, songs: Vec<SearchResult>, completeness: Completeness) {
    if completeness == Completeness::Partial {
        return;
    }
    let weight =
        songs.iter().map(song_bytes).sum::<usize>() + key.value.len() + key.credential.len() + 256;
    if weight > BUDGET / 2 {
        return;
    }
    let mut entries = CACHE.get_or_init(|| Mutex::new(Vec::new())).lock().await;
    entries.retain(|entry| entry.added.elapsed() < TTL && entry.key != key);
    while !entries.is_empty()
        && (entries.len() >= MAX_ENTRIES
            || entries.iter().map(|entry| entry.weight).sum::<usize>() + weight > BUDGET)
    {
        entries.remove(0);
    }
    entries.push(Entry {
        key,
        songs,
        added: Instant::now(),
        weight,
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn search_cache_distinguishes_result_limits() {
        let key = |limit| Key::search("itunes", "limit-cache-fixture", Some("US"), None, limit);
        let song = SearchResult {
            title: "Track".into(),
            ..Default::default()
        };
        put(key(1), vec![song.clone()], Completeness::Complete).await;
        assert_eq!(get(&key(1)).await.unwrap(), vec![song]);
        assert!(get(&key(4)).await.is_none());
    }

    #[tokio::test]
    async fn partial_fallback_is_retried_regardless_of_localized_warning_text() {
        let key = || Key::details("kuwo", "cache-partial-503-fixture", true, None, None);
        let mut song = SearchResult {
            provider: "kuwo".into(),
            id: "cache-partial-503-fixture".into(),
            title: "Track".into(),
            warnings: vec!["酷我详情未刷新，保留搜索资料：kuwo：数据源返回 HTTP 503".into()],
            ..Default::default()
        };
        put(key(), vec![song.clone()], Completeness::Partial).await;
        assert!(get(&key()).await.is_none());
        song.lyrics = Some("[00:01]Recovered".into());
        song.warnings.clear();
        put(key(), vec![song.clone()], Completeness::Complete).await;
        assert_eq!(get(&key()).await.unwrap(), vec![song]);
    }

    #[tokio::test]
    async fn complete_response_cache_does_not_interpret_warning_words() {
        let key = || {
            Key::details(
                "fixture",
                "cache-complete-warning-fixture",
                false,
                None,
                None,
            )
        };
        let song = SearchResult {
            title: "Track".into(),
            warnings: vec!["显示说明：这些歌词讲述一次失败；资料获取完整。".into()],
            ..Default::default()
        };
        put(key(), vec![song.clone()], Completeness::Complete).await;
        assert_eq!(get(&key()).await.unwrap(), vec![song]);
    }
}
