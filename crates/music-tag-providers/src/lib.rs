//! Anonymous metadata queries against four independently maintained services.
//! Missing lyrics/artwork stay `None`; unavailable services produce explicit errors.
mod artwork;
pub use artwork::search_artwork;
mod flight;
mod http;
mod legacy_sources;
mod netease;
mod network;
mod qq;
mod response_cache;
mod routes;
pub mod updates;

pub use network::{create_network_limit, network_scope, with_network_concurrency};

use reqwest::{Client, Response, Url};
use response_cache::Completeness;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashSet},
    sync::{Arc, OnceLock},
    time::Duration,
};
use tokio::{sync::Mutex, time::Instant};

struct ProviderResponse<T> {
    value: T,
    completeness: Completeness,
}
impl<T> ProviderResponse<T> {
    fn complete(value: T) -> Self {
        Self {
            value,
            completeness: Completeness::Complete,
        }
    }
}

/// Existing `include_lyrics=true` requests both forms, preserving the public API.
#[derive(Clone, Copy)]
struct LyricNeeds {
    original: bool,
    translation: bool,
}
impl From<bool> for LyricNeeds {
    fn from(include: bool) -> Self {
        Self {
            original: include,
            translation: include,
        }
    }
}

const USER_AGENT: &str = concat!(
    "MusicTagRust/",
    env!("CARGO_PKG_VERSION"),
    " (",
    env!("CARGO_PKG_REPOSITORY"),
    ")"
);
const MAX_JSON_BYTES: usize = 4 * 1024 * 1024;
/// Covers exceeding 12 MiB are rejected before they reach the tag writer.
pub const MAX_COVER_BYTES: usize = 12 * 1024 * 1024;
pub const DEFAULT_SEARCH_LIMIT: usize = 15;
pub const MAX_SEARCH_LIMIT: usize = 50;

#[derive(Clone, Debug)]
pub struct SearchLimits {
    pub default: usize,
    pub providers: BTreeMap<String, usize>,
}

impl Default for SearchLimits {
    fn default() -> Self {
        Self {
            default: DEFAULT_SEARCH_LIMIT,
            providers: BTreeMap::new(),
        }
    }
}

impl SearchLimits {
    fn for_provider(&self, provider: &str) -> usize {
        self.providers
            .get(provider)
            .copied()
            .unwrap_or(self.default)
            .clamp(1, MAX_SEARCH_LIMIT)
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct SearchResult {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
    pub provider: String,
    pub id: String,
    pub title: String,
    pub artists: Vec<String>,
    #[serde(default)]
    pub album: String,
    pub year: Option<String>,
    pub track: Option<String>,
    #[serde(default)]
    pub disc: Option<String>,
    #[serde(default)]
    pub genre: Option<String>,
    #[serde(default)]
    pub comment: Option<String>,
    pub cover_url: Option<String>,
    pub lyrics: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub translated_lyrics: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
    pub url: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct ProviderError {
    pub provider: String,
    pub message: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct SearchResponse {
    pub results: Vec<SearchResult>,
    pub errors: Vec<ProviderError>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct ProviderInfo {
    pub id: String,
    pub name: String,
    pub supports_lyrics: bool,
    pub supports_cover: bool,
    /// QQ and NetEase expose anonymous endpoints without a stable API contract.
    pub experimental: bool,
}

pub fn available_providers() -> Vec<ProviderInfo> {
    let mut providers: Vec<_> = [
        ("musicbrainz", "MusicBrainz", false, true, false),
        ("itunes", "iTunes", false, true, false),
        ("netease", "网易云音乐", true, true, true),
        ("qq", "QQ 音乐", true, true, true),
    ]
    .into_iter()
    .map(
        |(id, name, supports_lyrics, supports_cover, experimental)| ProviderInfo {
            id: id.into(),
            name: name.into(),
            supports_lyrics,
            supports_cover,
            experimental,
        },
    )
    .collect();
    providers.extend(legacy_sources::available_providers());
    providers
}

fn canonical_provider(provider: &str) -> Option<&'static str> {
    match provider.trim().to_ascii_lowercase().as_str() {
        "musicbrainz" | "brainz" => Some("musicbrainz"),
        "itunes" | "apple" => Some("itunes"),
        "netease" | "music163" | "163" | "网易云" | "网易云音乐" => Some("netease"),
        "qq" | "qqmusic" | "qq音乐" | "qq 音乐" => Some("qq"),
        _ => legacy_sources::canonical_provider(provider),
    }
}

fn metadata_redirect(source: &Url, destination: &Url) -> bool {
    destination.scheme() == "https"
        && destination.origin() == source.origin()
        && destination.username().is_empty()
        && destination.password().is_none()
}

fn client() -> Result<Client, String> {
    static CLIENT: OnceLock<Result<Client, String>> = OnceLock::new();
    CLIENT
        .get_or_init(|| {
            Client::builder()
                .user_agent(USER_AGENT)
                .connect_timeout(Duration::from_secs(8))
                .timeout(Duration::from_secs(25))
                .referer(false)
                .redirect(reqwest::redirect::Policy::custom(|attempt| {
                    if attempt.previous().len() >= 5
                        || !attempt
                            .previous()
                            .first()
                            .is_some_and(|source| metadata_redirect(source, attempt.url()))
                    {
                        attempt.error("资料请求的重定向不符合访问规则")
                    } else {
                        attempt.follow()
                    }
                }))
                .build()
                .map_err(|_| "无法初始化 HTTP 客户端".into())
        })
        .clone()
}

/// An empty provider list selects all four. Duplicate aliases are queried once.
/// Each provider fails independently, so one unavailable service cannot hide results.
pub async fn search(query: &str, providers: &[String]) -> SearchResponse {
    search_with_options(query, providers, None, None).await
}

pub async fn search_with_options(
    query: &str,
    providers: &[String],
    lastfm_api_key: Option<&str>,
    itunes_country: Option<&str>,
) -> SearchResponse {
    search_with_limits(
        query,
        providers,
        lastfm_api_key,
        itunes_country,
        &SearchLimits::default(),
    )
    .await
}

pub async fn search_with_limits(
    query: &str,
    providers: &[String],
    lastfm_api_key: Option<&str>,
    itunes_country: Option<&str>,
    limits: &SearchLimits,
) -> SearchResponse {
    let query = query.trim();
    if query.is_empty() || query.chars().count() > 512 {
        return SearchResponse {
            results: vec![],
            errors: vec![ProviderError {
                provider: "request".into(),
                message: "搜索词不能为空，且不得超过 512 个字符".into(),
            }],
        };
    }
    let client = match client() {
        Ok(client) => client,
        Err(message) => {
            return SearchResponse {
                results: vec![],
                errors: vec![ProviderError {
                    provider: "request".into(),
                    message,
                }],
            };
        }
    };
    let defaults = ["musicbrainz", "itunes", "netease", "qq"].map(String::from);
    let requested = if providers.is_empty() {
        &defaults[..]
    } else {
        providers
    };
    let mut response = SearchResponse::default();
    let mut seen = HashSet::new();
    // join! keeps all requests cancellable with this future, without detached tasks.
    let mut selected = [false; 8];
    for provider in requested {
        if let Some(id) = canonical_provider(provider) {
            if seen.insert(id) {
                selected[match id {
                    "musicbrainz" => 0,
                    "itunes" => 1,
                    "netease" => 2,
                    "qq" => 3,
                    "kugou" => 4,
                    "kuwo" => 5,
                    "lastfm" => 6,
                    "vgmdb" => 7,
                    _ => unreachable!(),
                }] = true;
            }
        } else {
            response.errors.push(ProviderError {
                provider: provider.clone(),
                message: "不支持的数据源".into(),
            });
        }
    }
    let (mb, it, ne, qq, kg, kw, lf, vg) = tokio::join!(
        search_selected(
            &client,
            "musicbrainz",
            query,
            selected[0],
            itunes_country,
            limits.for_provider("musicbrainz")
        ),
        search_selected(
            &client,
            "itunes",
            query,
            selected[1],
            itunes_country,
            limits.for_provider("itunes")
        ),
        search_selected(
            &client,
            "netease",
            query,
            selected[2],
            itunes_country,
            limits.for_provider("netease")
        ),
        search_selected(
            &client,
            "qq",
            query,
            selected[3],
            itunes_country,
            limits.for_provider("qq")
        ),
        search_legacy_selected(
            &client,
            "kugou",
            query,
            selected[4],
            lastfm_api_key,
            limits.for_provider("kugou")
        ),
        search_legacy_selected(
            &client,
            "kuwo",
            query,
            selected[5],
            lastfm_api_key,
            limits.for_provider("kuwo")
        ),
        search_legacy_selected(
            &client,
            "lastfm",
            query,
            selected[6],
            lastfm_api_key,
            limits.for_provider("lastfm")
        ),
        search_legacy_selected(
            &client,
            "vgmdb",
            query,
            selected[7],
            lastfm_api_key,
            limits.for_provider("vgmdb")
        ),
    );
    for (provider, outcome) in [
        ("musicbrainz", mb),
        ("itunes", it),
        ("netease", ne),
        ("qq", qq),
        ("kugou", kg),
        ("kuwo", kw),
        ("lastfm", lf),
        ("vgmdb", vg),
    ] {
        match outcome {
            Ok(mut results) => response.results.append(&mut results),
            Err(message) => response.errors.push(ProviderError {
                provider: provider.into(),
                message,
            }),
        }
    }
    order_response(&mut response, requested);
    response
}

fn order_response(response: &mut SearchResponse, providers: &[String]) {
    let rank = |name: &str| {
        providers
            .iter()
            .position(|p| canonical_provider(p) == Some(name))
            .unwrap_or(usize::MAX)
    };
    response.results.sort_by_key(|row| rank(&row.provider));
    response.errors.sort_by_key(|row| rank(&row.provider));
    // Album search and its song fallback can report the same provider failure.
    response
        .errors
        .dedup_by(|a, b| a.provider == b.provider && a.message == b.message);
}

async fn search_legacy_selected(
    client: &Client,
    provider: &str,
    query: &str,
    enabled: bool,
    lastfm_api_key: Option<&str>,
    limit: usize,
) -> Result<Vec<SearchResult>, String> {
    if !enabled {
        return Ok(vec![]);
    }
    let key = response_cache::Key::search(provider, query, None, lastfm_api_key, limit);
    response_cache::SEARCH
        .run(key.clone(), async {
            if let Some(songs) = response_cache::get(&key).await {
                return Ok(songs);
            }
            let response =
                legacy_sources::search(client, provider, query, lastfm_api_key, limit).await?;
            response_cache::put(key, response.value.clone(), response.completeness).await;
            Ok(response.value)
        })
        .await
}

async fn search_selected(
    client: &Client,
    provider: &str,
    query: &str,
    enabled: bool,
    itunes_country: Option<&str>,
    limit: usize,
) -> Result<Vec<SearchResult>, String> {
    if !enabled {
        return Ok(vec![]);
    }
    let key =
        response_cache::Key::search(provider, query, Some(country(itunes_country)), None, limit);
    response_cache::SEARCH
        .run(key.clone(), async {
            if let Some(songs) = response_cache::get(&key).await {
                return Ok(songs);
            }
            if provider == "qq" {
                return qq::search(client, query, "song", limit, key).await;
            }
            let body = song_search_body(client, provider, query, itunes_country, limit).await?;
            let songs = parse_search(provider, &body, limit)?;
            response_cache::put(key, songs.clone(), Completeness::Complete).await;
            Ok(songs)
        })
        .await
}

async fn song_search_body(
    client: &Client,
    provider: &str,
    query: &str,
    itunes_country: Option<&str>,
    limit: usize,
) -> Result<Value, String> {
    let limit_parameter = limit.to_string();
    Ok(match provider {
        "musicbrainz" => {
            get_json(
                client,
                provider,
                "https://musicbrainz.org/ws/2/recording/",
                &[
                    ("query", query),
                    ("fmt", "json"),
                    ("limit", &limit_parameter),
                ],
            )
            .await?
        }
        "itunes" => {
            get_json(
                client,
                provider,
                "https://itunes.apple.com/search",
                &[
                    ("term", query),
                    ("media", "music"),
                    ("entity", "song"),
                    ("limit", &limit_parameter),
                    ("country", country(itunes_country)),
                ],
            )
            .await?
        }
        "netease" => {
            get_json(
                client,
                provider,
                "https://music.163.com/api/search/get/web",
                &[
                    ("s", query),
                    ("type", "1"),
                    ("limit", &limit_parameter),
                    ("offset", "0"),
                ],
            )
            .await?
        }
        _ => return Err("不支持的数据源".into()),
    })
}

fn country(value: Option<&str>) -> &str {
    value
        .filter(|v| v.len() == 2 && v.bytes().all(|b| b.is_ascii_alphabetic()))
        .unwrap_or("US")
}

async fn get_json(
    client: &Client,
    provider: &str,
    url: &str,
    params: &[(&str, &str)],
) -> Result<Value, String> {
    if url.starts_with("https://musicbrainz.org/ws/2/") {
        return musicbrainz_json(client, url, params).await;
    }
    let bytes = http::get(
        client.get(url).query(params),
        provider,
        MAX_JSON_BYTES,
        Duration::from_secs(25),
    )
    .await
    .map_err(http::Failure::message)?;
    parse_json(&bytes)
}

// MusicBrainz uses 503 for rate limits as well as temporary server overload.
// Keep retries within a fixed budget and reuse successful responses instead of
// repeating lookups for the same selected recording.
async fn musicbrainz_json(
    client: &Client,
    url: &str,
    params: &[(&str, &str)],
) -> Result<Value, String> {
    struct CachedJson {
        key: String,
        time: Instant,
        value: Value,
        bytes: usize,
    }
    static CACHE: OnceLock<Mutex<Vec<CachedJson>>> = OnceLock::new();
    static PENDING: flight::Flights<String, Value> = flight::Flights::new();
    const BUDGET: usize = 8 * 1024 * 1024;
    let mut request_url = Url::parse(url).map_err(|e| e.to_string())?;
    request_url
        .query_pairs_mut()
        .extend_pairs(params.iter().copied());
    let key = request_url.to_string();
    PENDING
        .run(key.clone(), async {
            let cache = CACHE.get_or_init(|| Mutex::new(Vec::new()));
            {
                let mut entries = cache.lock().await;
                entries.retain(|e| e.time.elapsed() < Duration::from_secs(600));
                if let Some(entry) = entries.iter().find(|e| e.key == key) {
                    return Ok(entry.value.clone());
                }
            }
            let fetched = fetch_musicbrainz_json(client, request_url).await?;
            let bytes = key.len() + json_weight(&fetched);
            if bytes <= BUDGET {
                let mut entries = cache.lock().await;
                let mut used = entries.iter().map(|entry| entry.bytes).sum::<usize>();
                while entries.len() >= 32 || used + bytes > BUDGET {
                    used -= entries.remove(0).bytes;
                }
                entries.push(CachedJson {
                    key,
                    time: Instant::now(),
                    value: fetched.clone(),
                    bytes,
                });
            }
            Ok(fetched)
        })
        .await
}

async fn fetch_musicbrainz_json(client: &Client, request_url: Url) -> Result<Value, String> {
    use http::Failure;
    let bytes = http::get(
        client.get(request_url).timeout(Duration::from_secs(7)),
        "musicbrainz",
        MAX_JSON_BYTES,
        Duration::from_secs(22),
    )
    .await
    .map_err(|failure| match failure {
        Failure::Timeout => "MusicBrainz 请求超时，已停止等待；已有搜索资料仍可填入".to_owned(),
        Failure::Status(status, wait) if matches!(status.as_u16(), 429 | 502..=504) => {
            if let Some(wait) = wait.filter(|d| d.as_secs() > 10) {
                format!(
                    "MusicBrainz 要求稍后重试（{} 秒），已有搜索资料仍可填入",
                    wait.as_secs()
                )
            } else {
                format!(
                    "MusicBrainz 暂时繁忙（HTTP {status}），请稍后重试；已有搜索资料仍可填入",
                    status = status.as_u16()
                )
            }
        }
        error => format!("MusicBrainz：{}", error.message()),
    })?;
    parse_json(&bytes)
}

fn json_weight(v: &Value) -> usize {
    std::mem::size_of::<Value>()
        + match v {
            Value::String(s) => s.capacity(),
            Value::Array(a) => a.iter().map(json_weight).sum(),
            Value::Object(o) => o
                .iter()
                .map(|(k, v)| k.capacity() + 64 + json_weight(v))
                .sum(),
            _ => 0,
        }
}

// Report actionable categories only. Transport errors may retain a URL with
// the user's search text, metadata or a provider key. Never format those URLs.
fn certificate_issue(mut error: &(dyn std::error::Error + 'static)) -> Option<&'static str> {
    use rustls::CertificateError;
    for _ in 0..16 {
        if let Some(rustls::Error::InvalidCertificate(reason)) =
            error.downcast_ref::<rustls::Error>()
        {
            return Some(match reason {
                CertificateError::UnknownIssuer => "无法验证服务证书的签发机构，已中止连接",
                CertificateError::NotValidForName
                | CertificateError::NotValidForNameContext { .. } => {
                    "服务证书与主机名不匹配，已中止连接"
                }
                CertificateError::Expired
                | CertificateError::ExpiredContext { .. }
                | CertificateError::NotValidYet
                | CertificateError::NotValidYetContext { .. } => {
                    "服务证书不在有效期内，请检查系统时间"
                }
                _ => "服务证书验证失败，已中止连接",
            });
        }
        if let Some(inner) = error
            .downcast_ref::<std::io::Error>()
            .and_then(std::io::Error::get_ref)
        {
            error = inner;
        } else {
            error = error.source()?;
        }
    }
    None
}

fn io_failure(mut error: &(dyn std::error::Error + 'static)) -> Option<&'static str> {
    use std::io::ErrorKind;
    for _ in 0..16 {
        if let Some(io) = error.downcast_ref::<std::io::Error>() {
            match io.kind() {
                ErrorKind::ConnectionRefused => return Some("连接被拒绝，请检查网络或代理设置"),
                ErrorKind::UnexpectedEof
                | ErrorKind::ConnectionReset
                | ErrorKind::ConnectionAborted
                | ErrorKind::BrokenPipe => return Some("连接在响应完成前中断，请稍后重试"),
                _ => (),
            }
            if let Some(inner) = io.get_ref() {
                error = inner;
                continue;
            }
        }
        error = error.source()?;
    }
    None
}

fn network_error(error: reqwest::Error) -> String {
    if let Some(message) = certificate_issue(&error) {
        message.into()
    } else if error.is_timeout() {
        "请求超时，请稍后重试".into()
    } else if error.is_redirect() {
        "重定向次数过多或目标不符合访问规则".into()
    } else if let Some(message) = io_failure(&error) {
        message.into()
    } else if error.is_connect() {
        "无法连接数据源，请检查网络连接".into()
    } else if error.is_decode() || error.is_body() {
        "网络响应不完整或无法解码".into()
    } else {
        "网络请求失败".into()
    }
}

fn parse_json(bytes: &[u8]) -> Result<Value, String> {
    serde_json::from_slice(bytes)
        .map_err(|_| "数据源未返回有效 JSON，接口可能已改变或需要登录".into())
}

async fn read_json(response: Response) -> Result<Value, String> {
    parse_json(&read_limited(response, MAX_JSON_BYTES).await?)
}

async fn read_limited(response: Response, limit: usize) -> Result<Vec<u8>, String> {
    http::read(response, limit)
        .await
        .map_err(http::Failure::message)
}

fn netease_list<'a>(root: &'a Value, kind: &str) -> Result<&'a [Value], String> {
    netease::check_response(root)?;
    let result = &root["result"];
    let (key, count) = match kind {
        "song" => ("songs", "songCount"),
        "album" => ("albums", "albumCount"),
        "artist" => ("artists", "artistCount"),
        _ => return Err("不支持的网易云搜索类型".into()),
    };
    if let Some(values) = result[key].as_array() {
        return Ok(values);
    }
    if result[count].as_u64() == Some(0) {
        return Ok(&[]);
    }
    Err("网易云未返回预期列表，请稍后再试或更换来源".into())
}

fn parse_search(provider: &str, root: &Value, limit: usize) -> Result<Vec<SearchResult>, String> {
    let songs = match provider {
        "musicbrainz" => root
            .get("recordings")
            .and_then(Value::as_array)
            .map(Vec::as_slice),
        "itunes" => root
            .get("results")
            .and_then(Value::as_array)
            .map(Vec::as_slice),
        "netease" => Some(netease_list(root, "song")?),
        "qq" => Some(qq::full_list(root, "song")?),
        _ => return Err("不支持的数据源".into()),
    }
    .ok_or_else(|| "数据源响应缺少歌曲列表，接口可能已改变".to_string())?;
    let results: Vec<_> = songs
        .iter()
        .filter_map(|song| parse_song(provider, song))
        .take(limit)
        .collect();
    if !songs.is_empty() && results.is_empty() {
        // Apple lookup may legitimately return an album/artist for a non-song ID.
        if provider == "itunes" && songs.iter().all(|song| text(song, "kind") != "song") {
            return Ok(results);
        }
        return Err("数据源歌曲记录缺少有效 ID 或标题，接口可能已改变".into());
    }
    Ok(results)
}

fn require_code(root: &Value, path: &str, expected: i64) -> Result<(), String> {
    match root.pointer(path).and_then(Value::as_i64) {
        Some(code) if code == expected => Ok(()),
        Some(code) => Err(format!(
            "数据源返回错误码 {code}，匿名接口可能受限或需要凭据"
        )),
        None => Err("数据源响应缺少状态码，接口可能已改变".into()),
    }
}

fn text(value: &Value, key: &str) -> String {
    value
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}
fn nonempty(value: String) -> Option<String> {
    if value.trim().is_empty() {
        None
    } else {
        Some(value)
    }
}
fn number(value: &Value, key: &str) -> Option<String> {
    let value = value.get(key)?;
    if let Some(number) = value.as_u64().filter(|n| *n > 0) {
        Some(number.to_string())
    } else {
        value.as_str().and_then(|s| nonempty(s.into()))
    }
}
fn year(value: &str) -> Option<String> {
    value
        .get(..4)
        .filter(|s| s.bytes().all(|b| b.is_ascii_digit()))
        .map(str::to_owned)
}
fn artists(value: &Value, key: &str) -> Vec<String> {
    value
        .get(key)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|artist| nonempty(text(artist, "name")))
        .collect()
}

fn itunes_image(item: &Value) -> Option<String> {
    let mut url = Url::parse(item["artworkUrl100"].as_str()?).ok()?;
    if url.scheme() == "http" {
        url.set_scheme("https").ok()?;
    }
    let host = url.host_str()?;
    (allowed_cover_url(&url)
        && (host == "mzstatic.com" || host.ends_with(".mzstatic.com"))
        && url.path() != "/")
        .then(|| url.to_string())
}

fn parse_song(provider: &str, song: &Value) -> Option<SearchResult> {
    let mut result = SearchResult {
        provider: provider.into(),
        ..SearchResult::default()
    };
    result.duration_ms = match provider {
        "musicbrainz" => song.get("length").and_then(Value::as_u64),
        "itunes" => song.get("trackTimeMillis").and_then(Value::as_u64),
        "netease" => song["duration"].as_u64().or_else(|| song["dt"].as_u64()),
        "qq" => song
            .get("interval")
            .and_then(Value::as_u64)
            .and_then(|v| v.checked_mul(1000)),
        _ => None,
    }
    .filter(|v| *v > 0);
    match provider {
        "musicbrainz" => {
            result.id = text(song, "id");
            result.title = text(song, "title");
            result.artists = song
                .get("artist-credit")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|credit| {
                    nonempty(text(credit, "name"))
                        .or_else(|| nonempty(text(&credit["artist"], "name")))
                })
                .collect();
            let release = song
                .get("releases")
                .and_then(Value::as_array)
                .and_then(|v| v.first());
            if let Some(release) = release {
                result.album = text(release, "title");
                result.year = year(&text(release, "date"));
                let release_id = text(release, "id");
                if valid_mbid(&release_id)
                    && release
                        .pointer("/cover-art-archive/front")
                        .and_then(Value::as_bool)
                        != Some(false)
                {
                    result.cover_url = Some(format!(
                        "https://coverartarchive.org/release/{release_id}/front-500"
                    ));
                }
                result.track = release
                    .pointer("/media/0/track/0/number")
                    .and_then(Value::as_str)
                    .and_then(|s| nonempty(s.into()));
                result.disc = release
                    .pointer("/media/0/position")
                    .and_then(positive_number);
            }
            if result.year.is_none() {
                result.year = year(&text(song, "first-release-date"));
            }
            result.genre = song
                .get("genres")
                .and_then(Value::as_array)
                .and_then(|genres| {
                    genres
                        .iter()
                        .find_map(|genre| nonempty(text(genre, "name")))
                });
            result.url = Some(format!("https://musicbrainz.org/recording/{}", result.id));
        }
        "itunes" => {
            if text(song, "kind") != "song" {
                return None;
            }
            result.id = number(song, "trackId")?;
            result.title = text(song, "trackName");
            result.artists = nonempty(text(song, "artistName")).into_iter().collect();
            result.album = text(song, "collectionName");
            result.year = year(&text(song, "releaseDate"));
            result.track = number(song, "trackNumber");
            result.disc = song.get("discNumber").and_then(positive_number);
            result.genre = nonempty(text(song, "primaryGenreName"));
            result.cover_url = itunes_image(song);
            result.url = nonempty(text(song, "trackViewUrl"));
        }
        "netease" => {
            result.id = netease::item_id(song)?;
            result.title = text(song, "name");
            result.artists = artists(song, "artists");
            if result.artists.is_empty() {
                result.artists = artists(song, "ar");
            }
            let album = song
                .get("album")
                .filter(|album| album.is_object())
                .or_else(|| song.get("al"))
                .unwrap_or(&Value::Null);
            result.album = text(album, "name");
            result.cover_url = netease::cover_url(album, false);
            result.year = album
                .get("publishTime")
                .and_then(Value::as_i64)
                .and_then(year_from_millis)
                .or_else(|| song["publishTime"].as_i64().and_then(year_from_millis));
            result.track = positive_number(&song["no"]);
            result.disc = disc_number(&song["cd"]).or_else(|| disc_number(&song["disc"]));
            result.url = Some(format!("https://music.163.com/song?id={}", result.id));
        }
        "qq" => {
            result.id = text(song, "mid");
            if !valid_qq_mid(&result.id) {
                return None;
            }
            result.title = nonempty(text(song, "title")).unwrap_or_else(|| text(song, "name"));
            result.artists = artists(song, "singer");
            if result.artists.is_empty() {
                result.artists = nonempty(text(song, "singer")).into_iter().collect();
            }
            let album = &song["album"];
            result.album = nonempty(text(album, "title")).unwrap_or_else(|| text(album, "name"));
            result.year =
                year(&text(song, "time_public")).or_else(|| year(&text(album, "time_public")));
            result.track = number(song, "index_album");
            result.disc = song.get("index_cd").and_then(positive_number);
            result.genre = song.get("genre").and_then(qq_genre);
            // QQ's subtitle is the same explicit comment source used by v1.
            // Do not use lyrics, album descriptions or fabricated 163 keys.
            result.comment = nonempty(text(song, "subtitle"));
            let album_mid = text(album, "mid");
            if valid_qq_mid(&album_mid) {
                result.cover_url = Some(format!(
                    "https://y.gtimg.cn/music/photo_new/T002R800x800M000{album_mid}.jpg"
                ));
            }
            result.url = Some(format!("https://y.qq.com/n/ryqq/songDetail/{}", result.id));
        }
        _ => return None,
    }
    if result.id.is_empty() || result.title.trim().is_empty() {
        None
    } else {
        Some(result)
    }
}

fn positive_number(value: &Value) -> Option<String> {
    let number = value
        .as_u64()
        .or_else(|| value.as_str()?.trim().parse::<u64>().ok())?;
    (number > 0).then(|| number.to_string())
}

fn disc_number(value: &Value) -> Option<String> {
    if let Some(text) = value.as_str() {
        let text = text.trim();
        if let Some((disc, total)) = text.split_once('/') {
            let disc = disc.trim().parse::<u32>().ok()?;
            let total = total.trim().parse::<u32>().ok()?;
            return (disc > 0 && disc <= total).then(|| disc.to_string());
        }
    }
    positive_number(value)
}

fn qq_genre(value: &Value) -> Option<String> {
    // Numeric mapping preserved from v1's IndexerWriter.InstantiateInfo.
    // Unknown service codes stay absent rather than becoming numeric tag text.
    let code = value.as_u64().or_else(|| value.as_str()?.parse().ok());
    if let Some(code) = code {
        return Some(
            match code {
                1 => "Pop",
                2 => "Classical",
                3 => "Jazz",
                15 => "Blues",
                19 => "Country",
                20 => "Dance",
                21 => "Easy Listening",
                22 => "Electronic",
                23 => "Folk",
                27 => "Latin",
                28 => "Metal",
                31 => "New Age",
                33 => "R&B",
                34 => "Rap",
                36 => "Rock",
                37 => "Soundtrack",
                39 => "World Music",
                50 => "Alternative",
                65 => "Religious",
                _ => return None,
            }
            .into(),
        );
    }
    None
}

// Civil-calendar conversion avoids a heavyweight date dependency for one field.
fn year_from_millis(timestamp: i64) -> Option<String> {
    if timestamp <= 0 {
        return None;
    }
    let days = timestamp.div_euclid(86_400_000) + 719_468;
    let era = days.div_euclid(146_097);
    let doe = days - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let mut y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = mp + if mp < 10 { 3 } else { -9 };
    y += i64::from(m <= 2);
    (1..=9999).contains(&y).then(|| format!("{y:04}"))
}

fn valid_mbid(id: &str) -> bool {
    id.len() == 36
        && id.bytes().enumerate().all(|(index, b)| {
            if [8, 13, 18, 23].contains(&index) {
                b == b'-'
            } else {
                b.is_ascii_hexdigit()
            }
        })
}
fn valid_qq_mid(id: &str) -> bool {
    !id.is_empty() && id.len() <= 32 && id.bytes().all(|b| b.is_ascii_alphanumeric())
}
fn valid_numeric_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 20 && id.bytes().all(|b| b.is_ascii_digit())
}

/// Fetch metadata independently of optional lyric downloads. Optional failures
/// are reported in warnings so usable metadata does not disappear.
pub async fn fetch_details(provider: &str, id: &str) -> Result<SearchResult, String> {
    fetch_details_with_options(provider, id, true).await
}

pub async fn fetch_details_with_options(
    provider: &str,
    id: &str,
    include_lyrics: bool,
) -> Result<SearchResult, String> {
    fetch_details_with_credentials(provider, id, include_lyrics, None, None).await
}

pub async fn fetch_details_with_credentials(
    provider: &str,
    id: &str,
    include_lyrics: bool,
    lastfm_api_key: Option<&str>,
    itunes_country: Option<&str>,
) -> Result<SearchResult, String> {
    let provider = canonical_provider(provider).ok_or("不支持的数据源")?;
    let id = id.trim();
    if id.is_empty() || id.starts_with("artwork:") || id.len() > 4096 || id.contains('\0') {
        return Err("无效的歌曲 ID".into());
    }
    let key = response_cache::Key::details(
        provider,
        id,
        include_lyrics,
        Some(country(itunes_country)),
        lastfm_api_key,
    );
    response_cache::DETAILS
        .run(key.clone(), async {
            if let Some(songs) = response_cache::get(&key).await
                && let Some(song) = songs.into_iter().next()
            {
                return Ok(song);
            }
            let response = fetch_details_uncached(
                provider,
                id,
                include_lyrics,
                lastfm_api_key,
                itunes_country,
            )
            .await?;
            response_cache::put(key, vec![response.value.clone()], response.completeness).await;
            Ok(response.value)
        })
        .await
}

async fn fetch_details_uncached(
    provider: &str,
    id: &str,
    include_lyrics: bool,
    lastfm_api_key: Option<&str>,
    itunes_country: Option<&str>,
) -> Result<ProviderResponse<SearchResult>, String> {
    if matches!(provider, "kugou" | "kuwo" | "lastfm" | "vgmdb") {
        return legacy_sources::fetch_details(
            &client()?,
            provider,
            id,
            include_lyrics,
            lastfm_api_key,
        )
        .await;
    }
    if !match provider {
        "musicbrainz" => valid_mbid(id),
        "netease" => netease::valid_id(id),
        "qq" => valid_qq_mid(id),
        _ => valid_numeric_id(id),
    } {
        return Err("无效的歌曲 ID".into());
    }
    let client = client()?;
    match provider {
        "musicbrainz" => {
            let body = get_json(
                &client,
                provider,
                &format!("https://musicbrainz.org/ws/2/recording/{id}"),
                &[("fmt", "json"), ("inc", "artists+releases")],
            )
            .await?;
            parse_song(provider, &body)
                .filter(|recording| recording.id.eq_ignore_ascii_case(id))
                .map(ProviderResponse::complete)
                .ok_or_else(|| "未找到歌曲详情".into())
        }
        "itunes" => {
            let body = get_json(
                &client,
                provider,
                "https://itunes.apple.com/lookup",
                &[
                    ("id", id),
                    ("entity", "song"),
                    ("country", country(itunes_country)),
                ],
            )
            .await?;
            parse_search(provider, &body, DEFAULT_SEARCH_LIMIT)?
                .into_iter()
                .find(|song| song.id == id)
                .map(ProviderResponse::complete)
                .ok_or_else(|| "未找到歌曲详情".into())
        }
        "netease" => {
            let mut song = netease::detail(&client, id).await?;
            if !include_lyrics {
                return Ok(ProviderResponse::complete(song));
            }
            let mut completeness = Completeness::Complete;
            let lyric_result = get_json(
                &client,
                provider,
                "https://music.163.com/api/song/lyric",
                &[("id", id), ("lv", "-1"), ("kv", "-1"), ("tv", "-1")],
            )
            .await
            .and_then(|lyric| {
                require_code(&lyric, "/code", 200)?;
                Ok(lyric)
            });
            match lyric_result {
                Ok(lyric) => {
                    song.lyrics = lyric
                        .pointer("/lrc/lyric")
                        .and_then(Value::as_str)
                        .and_then(|s| nonempty(s.into()));
                    song.translated_lyrics = lyric
                        .pointer("/tlyric/lyric")
                        .and_then(Value::as_str)
                        .and_then(|s| nonempty(s.into()));
                }
                Err(error) => {
                    completeness = Completeness::Partial;
                    song.warnings
                        .push(format!("歌词获取失败，歌曲资料仍可使用：{error}"));
                }
            }
            Ok(ProviderResponse {
                value: song,
                completeness,
            })
        }
        "qq" => {
            let mut song = qq::details(&client, id).await?;
            if !include_lyrics {
                return Ok(ProviderResponse::complete(song));
            }
            let mut completeness = Completeness::Complete;
            let lyric_result = async {
                let _network = network::acquire_for(provider).await?;
                let response = client
                    .get("https://c.y.qq.com/lyric/fcgi-bin/fcg_query_lyric_new.fcg")
                    .header("Referer", "https://y.qq.com/")
                    .query(&[("songmid", id), ("format", "json"), ("nobase64", "1")])
                    .send()
                    .await
                    .map_err(network_error)?;
                let lyric = read_json(response).await?;
                require_code(&lyric, "/code", 0)?;
                Ok::<Value, String>(lyric)
            }
            .await;
            match lyric_result {
                Ok(lyric) => {
                    song.lyrics = nonempty(decode_lyric_entities(&text(&lyric, "lyric")));
                    song.translated_lyrics =
                        nonempty(decode_lyric_entities(&text(&lyric, "trans")));
                }
                Err(error) => {
                    completeness = Completeness::Partial;
                    song.warnings
                        .push(format!("歌词获取失败，歌曲资料仍可使用：{error}"));
                }
            }
            Ok(ProviderResponse {
                value: song,
                completeness,
            })
        }
        _ => unreachable!(),
    }
}

fn decode_lyric_entities(input: &str) -> String {
    let mut output = String::with_capacity(input.len());
    let mut remaining = input;
    while let Some(index) = remaining.find('&') {
        output.push_str(&remaining[..index]);
        remaining = &remaining[index..];
        if let Some(end) = remaining.find(';').filter(|end| *end <= 12) {
            let entity = &remaining[1..end];
            let decoded = match entity {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                _ if entity.starts_with("#x") || entity.starts_with("#X") => {
                    u32::from_str_radix(&entity[2..], 16)
                        .ok()
                        .and_then(char::from_u32)
                }
                _ if entity.starts_with('#') => {
                    entity[1..].parse::<u32>().ok().and_then(char::from_u32)
                }
                _ => None,
            };
            if let Some(decoded) = decoded {
                output.push(decoded);
                remaining = &remaining[end + 1..];
                continue;
            }
        }
        output.push('&');
        remaining = &remaining[1..];
    }
    output.push_str(remaining);
    output
}

fn allowed_cover_url(url: &Url) -> bool {
    if url.scheme() != "https"
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port().is_some_and(|p| p != 443)
    {
        return false;
    }
    let Some(host) = url.host_str() else {
        return false;
    };
    [
        "mzstatic.com",
        "music.126.net",
        "music.163.com",
        "y.qq.com",
        "y.gtimg.cn",
        "qpic.cn",
        "coverartarchive.org",
        "archive.org",
        "kugou.com",
        "kuwo.cn",
        "lastfm.freetls.fastly.net",
        "lastfm-img2.akamaized.net",
        "vgmdb.net",
        "vgm.io",
    ]
    .iter()
    .any(|domain| {
        host == *domain
            || host
                .strip_suffix(domain)
                .is_some_and(|prefix| prefix.ends_with('.'))
    })
}

/// The network layer recognizes image signatures. The application performs
/// the full decode with its own image limits before previewing or writing.
#[derive(Clone)]
pub struct DownloadedCover(Arc<[u8]>);

type CoverCache = Vec<(String, Instant, DownloadedCover)>;

fn cover_cache() -> std::sync::MutexGuard<'static, CoverCache> {
    static CACHE: std::sync::Mutex<CoverCache> = std::sync::Mutex::new(Vec::new());
    CACHE.lock().unwrap_or_else(|err| err.into_inner())
}

impl DownloadedCover {
    /// Only pass the decoder here. A later write or resize error must not
    /// evict a valid image. A late failure must not evict a newer response.
    pub fn decode<T, E>(self, decode: impl FnOnce(Vec<u8>) -> Result<T, E>) -> Result<T, E> {
        decode(self.0.to_vec()).inspect_err(|_| {
            cover_cache().retain(|(_, _, entry)| !Arc::ptr_eq(&entry.0, &self.0));
        })
    }
}

/// Download signature-checked artwork for callers that only need the bytes.
pub async fn download_cover(url: &str) -> Result<Vec<u8>, String> {
    Ok(download_cover_for_decode(url).await?.0.to_vec())
}

/// Only HTTPS artwork hosts used by supported providers are accepted. Every
/// redirect is checked as well; the body has a hard streaming size limit.
pub async fn download_cover_for_decode(url: &str) -> Result<DownloadedCover, String> {
    let url = Url::parse(url).map_err(|_| "无效的封面 URL")?;
    if !allowed_cover_url(&url) {
        return Err("封面必须使用已支持音乐平台的 HTTPS 图片地址".into());
    }
    cached_cover(url.to_string(), async {
        let client = routes::cover_client(&url)?;
        fetch_cover(client, url).await
    })
    .await
}

async fn cached_cover(
    url: String,
    request: impl Future<Output = Result<Vec<u8>, String>>,
) -> Result<DownloadedCover, String> {
    static PENDING: flight::Flights<String, DownloadedCover> = flight::Flights::new();
    PENDING
        .run(url.clone(), async {
            {
                let mut entries = cover_cache();
                entries.retain(|(_, time, _)| time.elapsed() < Duration::from_secs(1800));
                if let Some((_, _, entry)) = entries.iter().find(|(key, _, _)| key == &url) {
                    return Ok(entry.clone());
                }
            }
            let bytes = request.await?;
            // Validate actual bytes; HTML error pages must never become embedded covers.
            if !is_supported_image(&bytes) {
                return Err("封面响应不是支持的 JPEG、PNG、GIF 或 WebP 图片".into());
            }
            let image = DownloadedCover(bytes.into());
            let mut entries = cover_cache();
            let mut size = entries.iter().map(|(_, _, e)| e.0.len()).sum::<usize>();
            while !entries.is_empty()
                && (entries.len() >= 128 || size + image.0.len() > 32 * 1024 * 1024)
            {
                let (_, _, removed) = entries.remove(0);
                size -= removed.0.len();
            }
            entries.push((url, Instant::now(), image.clone()));
            Ok(image)
        })
        .await
}

async fn fetch_cover(client: &Client, url: Url) -> Result<Vec<u8>, String> {
    use http::Failure;
    use reqwest::StatusCode;
    let archive = routes::archive(&url);
    http::get(
        client.get(url),
        "cover",
        MAX_COVER_BYTES,
        if archive {
            routes::ARCHIVE_BUDGET
        } else {
            Duration::from_secs(12)
        },
    )
    .await
    .map_err(|failure| match failure {
        Failure::Status(StatusCode::NOT_FOUND, _) => {
            "所选发行版本没有可下载的封面（HTTP 404）".into()
        }
        Failure::Status(StatusCode::SERVICE_UNAVAILABLE, _) => {
            "封面服务暂时繁忙（HTTP 503），歌曲标签资料仍可使用".into()
        }
        Failure::Timeout if archive => routes::ARCHIVE_ERROR.into(),
        Failure::Transport(ref e)
            if archive && (e.is_timeout() || e.is_connect()) && certificate_issue(e).is_none() =>
        {
            routes::ARCHIVE_ERROR.into()
        }
        error => format!("封面服务：{}", error.message()),
    })
}

fn is_supported_image(bytes: &[u8]) -> bool {
    bytes.starts_with(&[0xff, 0xd8, 0xff])
        || bytes.starts_with(b"\x89PNG\r\n\x1a\n")
        || bytes.starts_with(b"GIF87a")
        || bytes.starts_with(b"GIF89a")
        || (bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP"))
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod cover_cache_tests {
    use super::*;
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
    };

    #[tokio::test]
    async fn decode_failure_allows_a_fresh_download_and_spares_a_later_valid_image() {
        // Both transfers are complete HTTP 200 responses with a valid GIF
        // signature. Only the second contains the entire single-pixel image.
        const PIXEL: &[u8] = b"GIF89a\x01\0\x01\0\x80\0\0\0\0\0\xff\xff\xff,\
            \0\0\0\0\x01\0\x01\0\0\x02\x02\x44\x01\0;";
        let server = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = Url::parse(&format!("http://{}/cover", server.local_addr().unwrap())).unwrap();
        let task = tokio::spawn(async move {
            for body in [&PIXEL[..6], PIXEL] {
                let (mut connection, _) = server.accept().await.unwrap();
                assert!(connection.read(&mut [0; 2048]).await.unwrap() > 0);
                let headers = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                connection.write_all(headers.as_bytes()).await.unwrap();
                connection.write_all(body).await.unwrap();
            }
        });
        let client = Client::builder().no_proxy().build().unwrap();
        let request = || cached_cover(url.to_string(), fetch_cover(&client, url.clone()));
        let decode = |bytes: Vec<u8>| (bytes == PIXEL).then_some(()).ok_or("broken GIF");
        let broken = request().await.unwrap();
        let delayed = broken.clone();
        assert_eq!(broken.decode(decode), Err("broken GIF"));
        request().await.unwrap().decode(decode).unwrap();
        task.await.unwrap();
        // A second consumer of the old response finishes after the retry.
        // The server is closed, so another success requires the new cache entry.
        assert_eq!(delayed.decode(decode), Err("broken GIF"));
        request().await.unwrap().decode(decode).unwrap();
    }
}
