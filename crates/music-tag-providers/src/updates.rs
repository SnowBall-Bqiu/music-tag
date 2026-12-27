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
    let _network = super::network::acquire().await?;
    let response = client
        .get(ENDPOINT)
        .header("Accept", "application/vnd.github+json")
        .header("X-GitHub-Api-Version", "2026-03-10")
        .send()
        .await
        .map_err(|error| {
            if let Some(issue) = super::certificate_issue(&error) {
                format!("GitHub：{issue}")
            } else if error.is_timeout() {
                "检查更新超时，请稍后重试".to_owned()
            } else if error.is_connect() {
                "无法连接 GitHub 更新服务，请检查网络".to_owned()
            } else {
                "GitHub 更新请求失败".to_owned()
            }
        })?;
    let status = response.status();
    if status == reqwest::StatusCode::FORBIDDEN || status == reqwest::StatusCode::TOO_MANY_REQUESTS
    {
        return Err("GitHub 暂时限制匿名请求，请稍后重试；无需登录即可检查公开发行版本".into());
    }
    if status.is_redirection() {
        return Err("GitHub 更新端点发生重定向，未向其他仓库发起请求".into());
    }
    let value = if status == reqwest::StatusCode::NOT_FOUND {
        None
    } else {
        let bytes = super::read_limited(response, 1024 * 1024).await?;
        let value: Value =
            serde_json::from_slice(&bytes).map_err(|_| "GitHub 更新服务未返回有效 JSON")?;
        if !value.is_object() {
            return Err("GitHub 发行信息不是有效对象".into());
        }
        Some(value)
    };
    *cache = Some((Instant::now(), value.clone()));
    Ok(value)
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
