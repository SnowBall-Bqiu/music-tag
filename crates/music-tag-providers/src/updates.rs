//! Read-only update notices from this application's GitHub releases.
//! This module never downloads assets, installs updates, or opens a browser.

use reqwest::{Client, Url};
use serde_json::{Value, json};
use std::{sync::OnceLock, time::Duration};
use tokio::{sync::Mutex, time::Instant};

const RELEASES: &str = "https://github.com/SnowBall-Bqiu/music-tag/releases";
const ENDPOINT: &str = "https://api.github.com/repos/SnowBall-Bqiu/music-tag/releases/latest";

/// The caller passes its running application version. Only stable, three-part
/// version tags are compared. A missing or unparseable release is a distinct
/// successful state, so the UI cannot mistake it for a confirmed up-to-date build.
pub async fn check_update(version: &str) -> Result<Value, String> {
    let Some(current) = stable_version(version) else {
        return Ok(json!({"available":false,"status":"invalid_current_version",
            "current_version":version,"url":RELEASES,
            "message":"当前版本不是稳定的三段版本号，未比较更新。"}));
    };
    Ok(release_status(version, current, latest().await?))
}

fn release_status(version: &str, current: [u64; 3], release: Option<Value>) -> Value {
    let Some(release) = release else {
        return json!({"available":false,"status":"no_release","current_version":version,
            "url":RELEASES,"message":"仓库尚无可读取的正式发行版本。"});
    };
    if release["draft"].as_bool() == Some(true) || release["prerelease"].as_bool() == Some(true) {
        return json!({"available":false,"status":"no_stable_release","current_version":version,
            "url":RELEASES,"message":"最新条目为草稿或预发行版本，未作为正式更新。"});
    }
    let tag = release["tag_name"].as_str().unwrap_or("");
    let Some(latest) = stable_version(tag) else {
        return json!({"available":false,"status":"invalid_release_version","current_version":version,
            "latest_version":tag,"url":RELEASES,"message":"发行标签不是稳定的三段版本号，未作为更新。"});
    };
    let available = latest > current;
    let url = release["html_url"]
        .as_str()
        .and_then(release_url)
        .unwrap_or_else(|| RELEASES.into());
    json!({"available":available,"status":if available {"update_available"}else{"up_to_date"},
        "current_version":version,"latest_version":tag,
        "name":release["name"].as_str().unwrap_or(tag),"url":url,
        "published_at":release["published_at"].as_str(),
        "notes":release["body"].as_str().unwrap_or("").chars().take(32_768).collect::<String>(),
        "message":if available {"发现新的正式版本，可打开仓库发行页查看。"}else{"当前已是最新正式版本。"}})
}

async fn latest() -> Result<Option<Value>, String> {
    static CLIENT: OnceLock<Result<Client, String>> = OnceLock::new();
    type RecentRelease = Option<(Instant, Option<Value>)>;
    static CACHE: OnceLock<Mutex<RecentRelease>> = OnceLock::new();
    let mut cache = CACHE.get_or_init(|| Mutex::new(None)).lock().await;
    if let Some((time, value)) = &*cache
        && time.elapsed() < Duration::from_secs(600)
    {
        return Ok(value.clone());
    }
    let client = CLIENT
        .get_or_init(|| {
            Client::builder()
                .user_agent(super::USER_AGENT)
                .connect_timeout(Duration::from_secs(5))
                .timeout(Duration::from_secs(12))
                .redirect(reqwest::redirect::Policy::none())
                .build()
                .map_err(|error| format!("无法初始化更新客户端：{error}"))
        })
        .as_ref()
        .map_err(Clone::clone)?;
    let value = fetch_release(client, ENDPOINT).await?;
    *cache = Some((Instant::now(), value.clone()));
    Ok(value)
}

pub(super) async fn fetch_release(
    client: &Client,
    endpoint: &str,
) -> Result<Option<Value>, String> {
    use super::http::{Failure, get};
    use reqwest::StatusCode;

    let request = client
        .get(endpoint)
        .header("Accept", "application/vnd.github+json")
        .header("X-GitHub-Api-Version", "2026-03-10");
    let bytes = match get(request, "github", 1024 * 1024, Duration::from_secs(12)).await {
        Ok(bytes) => bytes,
        Err(Failure::Status(StatusCode::NOT_FOUND, _)) => return Ok(None),
        Err(Failure::Status(StatusCode::FORBIDDEN | StatusCode::TOO_MANY_REQUESTS, _)) => {
            return Err("GitHub 暂时限制匿名请求，请稍后重试；无需登录即可检查公开发行版本".into());
        }
        Err(Failure::Status(status, _)) if status.is_redirection() => {
            return Err("GitHub 更新端点发生重定向，未向其他仓库发起请求".into());
        }
        Err(Failure::Transport(error)) if error.is_connect() => {
            if let Some(issue) = super::certificate_issue(&error) {
                return Err(format!("GitHub：{issue}"));
            }
            if endpoint == ENDPOINT && github_on_loopback().await {
                return Err("无法连接 GitHub 更新服务。api.github.com 仅解析到本机回环地址，请检查 hosts、容器 DNS 和本地代理是否可用".into());
            }
            return Err(format!("GitHub 更新服务：{}", super::network_error(error)));
        }
        Err(error) => return Err(format!("GitHub 更新服务：{}", error.message())),
    };
    let value: Value =
        serde_json::from_slice(&bytes).map_err(|_| "GitHub 更新服务未返回有效 JSON")?;
    if !value.is_object() {
        return Err("GitHub 发行信息不是有效对象".into());
    }
    Ok(Some(value))
}

// Diagnostic only. A working local proxy must still be allowed. Never replace
// the system resolver, redirect to another host or log proxy values.
async fn github_on_loopback() -> bool {
    if ["HTTPS_PROXY", "https_proxy", "ALL_PROXY", "all_proxy"]
        .iter()
        .any(|name| std::env::var_os(name).is_some_and(|v| !v.is_empty()))
    {
        return false;
    }
    let lookup = tokio::net::lookup_host(("api.github.com", 443));
    match tokio::time::timeout(Duration::from_millis(500), lookup).await {
        Ok(Ok(addresses)) => only_loopback(addresses.map(|addr| addr.ip())),
        _ => false,
    }
}

fn only_loopback(mut addresses: impl Iterator<Item = std::net::IpAddr>) -> bool {
    addresses.next().is_some_and(|addr| addr.is_loopback())
        && addresses.all(|addr| addr.is_loopback())
}

fn stable_version(value: &str) -> Option<[u64; 3]> {
    let value = value
        .trim()
        .strip_prefix('v')
        .or_else(|| value.trim().strip_prefix('V'))
        .unwrap_or(value.trim());
    let parts = value.split('.').collect::<Vec<_>>();
    if parts.len() != 3 {
        return None;
    }
    let mut version = [0; 3];
    for (index, part) in parts.into_iter().enumerate() {
        if part.is_empty()
            || part.len() > 20
            || !part.bytes().all(|byte| byte.is_ascii_digit())
            || (part.len() > 1 && part.starts_with('0'))
        {
            return None;
        }
        version[index] = part.parse().ok()?;
    }
    Some(version)
}

fn release_url(value: &str) -> Option<String> {
    let url = Url::parse(value).ok()?;
    if url.scheme() != "https"
        || url.host_str() != Some("github.com")
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port().is_some_and(|port| port != 443)
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return None;
    }
    let path = url.path().to_ascii_lowercase();
    if path == "/snowball-bqiu/music-tag/releases"
        || path.starts_with("/snowball-bqiu/music-tag/releases/tag/")
    {
        Some(url.to_string())
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loopback_diagnostic_requires_a_nonempty_local_only_answer() {
        let local = std::net::Ipv4Addr::LOCALHOST.into();
        let v6 = std::net::Ipv6Addr::LOCALHOST.into();
        let other = std::net::Ipv4Addr::new(192, 0, 2, 5).into();
        assert!(only_loopback([local, v6].into_iter()));
        assert!(!only_loopback([local, other].into_iter()));
        assert!(!only_loopback([other, v6].into_iter()));
        assert!(!only_loopback(std::iter::empty()));
    }

    #[test]
    fn only_a_newer_stable_release_constitutes_an_update() {
        let evaluate = |release| release_status("2.9.1", [2, 9, 1], release);
        for (entry, status) in [
            (None, "no_release"),
            (
                Some(json!({"tag_name":"v3.0.0","draft":true})),
                "no_stable_release",
            ),
            (
                Some(json!({"tag_name":"v3.0.0","prerelease":true})),
                "no_stable_release",
            ),
            (
                Some(json!({"tag_name":"v2.10.0-beta"})),
                "invalid_release_version",
            ),
            (
                Some(json!({"tag_name":"2.009.1"})),
                "invalid_release_version",
            ),
            (Some(json!({"tag_name":"v2.9.1"})), "up_to_date"),
            (Some(json!({"tag_name":"1.99.9"})), "up_to_date"),
        ] {
            let response = evaluate(entry);
            assert_eq!(response["available"], false);
            assert_eq!(response["status"], status);
            assert_eq!(response["current_version"], "2.9.1");
        }
        let valid_url = format!("{RELEASES}/tag/v2.10.0");
        let response = evaluate(Some(json!({"tag_name":"v2.10.0", "html_url":valid_url})));
        assert_eq!(response["available"], true);
        assert_eq!(response["status"], "update_available");
        assert_eq!(response["url"], valid_url);
        let fallback = evaluate(Some(json!({"tag_name":"v3.0.0",
            "html_url":"https://example.invalid/releases/tag/v3.0.0"})));
        assert_eq!(fallback["url"], RELEASES);
    }
}
