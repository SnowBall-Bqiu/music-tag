//! Read-only update notices from this application's GitHub releases.
//! This module never downloads assets, installs updates, or opens a browser.

use super::{
    http::{self, Failure},
    routes,
};
use reqwest::{Client, StatusCode, header::LOCATION};
use serde_json::{Value, json};
use std::{sync::OnceLock, time::Duration};
use tokio::{sync::Mutex, time::Instant};

const RELEASES: &str = concat!(env!("CARGO_PKG_REPOSITORY"), "/releases");
const LATEST: &str = concat!(env!("CARGO_PKG_REPOSITORY"), "/releases/latest");
const BUDGET: Duration = Duration::from_secs(12);
const ENDPOINT: &str = "https://api.github.com/repos/SnowBall-Bqiu/riffden/releases/latest";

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
        .filter(|value| *value == format!("{RELEASES}/tag/{tag}"))
        .unwrap_or(RELEASES);
    json!({"available":available,"status":if available {"update_available"}else{"up_to_date"},
        "current_version":version,"latest_version":tag,
        "source":release["source"].as_str().unwrap_or("github_api"),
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
            routes::scoped(Client::builder(), routes::UPDATE)?
                .user_agent(super::USER_AGENT)
                .connect_timeout(Duration::from_secs(5))
                .timeout(Duration::from_secs(12))
                .redirect(reqwest::redirect::Policy::none())
                .build()
                .map_err(|_| "无法初始化更新客户端".into())
        })
        .as_ref()
        .map_err(Clone::clone)?;
    let value = fetch_release(client, ENDPOINT, LATEST).await?;
    *cache = Some((Instant::now(), value.clone()));
    Ok(value)
}

pub(super) async fn fetch_release(
    client: &Client,
    endpoint: &str,
    web: &str,
) -> Result<Option<Value>, String> {
    let start = Instant::now();
    let request = client
        .get(endpoint)
        .header("Accept", "application/vnd.github+json")
        .header("X-GitHub-Api-Version", "2026-03-10");
    // Reserve a portion of the original budget for a single official web check.
    // Neither endpoint may redirect the client to a different page or repository.
    let bytes = match http::get(request, "github", 1024 * 1024, Duration::from_secs(8)).await {
        Ok(bytes) => bytes,
        Err(Failure::Status(StatusCode::NOT_FOUND, _)) => return Ok(None),
        Err(Failure::Status(StatusCode::FORBIDDEN | StatusCode::TOO_MANY_REQUESTS, _)) => {
            return Err("GitHub 暂时限制匿名请求，请稍后重试；无需登录即可检查公开发行版本".into());
        }
        Err(Failure::Status(status, _)) if status.is_redirection() => {
            return Err("GitHub 更新端点发生重定向，未向其他仓库发起请求".into());
        }
        Err(error) if allow_web_check(&error) => {
            let remaining = BUDGET.saturating_sub(start.elapsed());
            if !remaining.is_zero() {
                match tokio::time::timeout(remaining, web_release(client, web)).await {
                    Ok(Ok(release)) => return Ok(Some(release)),
                    Ok(Err(e)) if !allow_web_check(&e) => {
                        return Err(format!("GitHub 发行页：{}", e.message()));
                    }
                    _ => (),
                }
            }
            if endpoint == ENDPOINT && web == LATEST && github_on_loopback().await {
                return Err("GitHub API 和发行页都只解析到回环地址，当前环境无法连接宿主机服务。请检查本机 DNS 或设置 RIFFDEN_UPDATE_PROXY".into());
            }
            return Err(format!("无法访问 GitHub API 和发行页。{}", error.message()));
        }
        Err(error) => return Err(format!("GitHub 更新服务：{}", error.message())),
    };
    let mut value: Value =
        serde_json::from_slice(&bytes).map_err(|_| "GitHub 更新服务未返回有效 JSON")?;
    if !value.is_object() {
        return Err("GitHub 发行信息不是有效对象".into());
    }
    value["source"] = json!("github_api");
    Ok(Some(value))
}

fn allow_web_check(error: &Failure) -> bool {
    match error {
        Failure::Timeout => true,
        Failure::Transport(e) => {
            !e.is_redirect()
                && !e.is_builder()
                && super::certificate_issue(e).is_none()
                && (e.is_connect()
                    || e.is_timeout()
                    || e.is_body()
                    || e.is_decode()
                    || e.is_request())
        }
        Failure::Status(status, Some(wait)) => {
            matches!(status.as_u16(), 502..=504) && wait.is_zero()
        }
        _ => false,
    }
}

async fn web_release(client: &Client, web: &str) -> Result<Value, Failure> {
    let _permit = super::network::acquire_for("github")
        .await
        .map_err(Failure::Other)?;
    let response = client.get(web).send().await.map_err(Failure::Transport)?;
    if !matches!(response.status().as_u16(), 301 | 302 | 303 | 307 | 308) {
        return Err(Failure::Status(response.status(), None));
    }
    let mut locations = response.headers().get_all(LOCATION).iter();
    let tag = locations
        .next()
        .filter(|_| locations.next().is_none())
        .and_then(|header| header.to_str().ok())
        .and_then(tag_from_location)
        .ok_or_else(|| Failure::Other("无法核实此仓库的正式版标签，未跟随重定向".into()))?;
    Ok(
        json!({"tag_name":tag,"html_url":format!("{RELEASES}/tag/{tag}"),"source":"github_releases_latest"}),
    )
}

fn tag_from_location(raw: &str) -> Option<&str> {
    // Compare the raw value before any URL parser can normalize slashes or "..".
    let path = raw.strip_prefix("https://github.com").unwrap_or(raw);
    let releases_path = RELEASES.strip_prefix("https://github.com")?;
    let tag = path.strip_prefix(releases_path)?.strip_prefix("/tag/")?;
    if tag.trim() != tag {
        return None;
    }
    stable_version(tag)?;
    Some(tag)
}

// Diagnostic only. Never replace the resolver or assume a working local proxy
// is unavailable just because the domain resolves to a loopback address.
async fn github_on_loopback() -> bool {
    if [
        routes::UPDATE,
        "HTTPS_PROXY",
        "https_proxy",
        "ALL_PROXY",
        "all_proxy",
    ]
    .iter()
    .any(|name| std::env::var_os(name).is_some_and(|v| !v.is_empty()))
    {
        return false;
    }
    async fn local(name: &str) -> bool {
        tokio::net::lookup_host((name, 443))
            .await
            .is_ok_and(|addresses| only_loopback(addresses.map(|addr| addr.ip())))
    }
    matches!(
        tokio::time::timeout(Duration::from_millis(500), async {
            tokio::join!(local("api.github.com"), local("github.com"))
        })
        .await,
        Ok((true, true))
    )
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
    fn update_urls_match_the_application_repository() {
        let repository = "SnowBall-Bqiu/riffden";
        let page = format!("https://github.com/{repository}");
        assert_eq!(env!("CARGO_PKG_REPOSITORY"), page);
        assert_eq!(LATEST, format!("{page}/releases/latest"));
        assert_eq!(
            ENDPOINT,
            format!("https://api.github.com/repos/{repository}/releases/latest")
        );
        assert!(crate::USER_AGENT.contains(page.as_str()));
    }

    #[test]
    fn web_release_accepts_only_an_exact_stable_tag_in_this_repository() {
        let root = "/SnowBall-Bqiu/riffden/releases/tag/";
        for prefix in [root.to_owned(), format!("https://github.com{root}")] {
            for tag in ["v2.0.1", "v2.0.0", "1.20.3"] {
                assert_eq!(tag_from_location(&format!("{prefix}{tag}")), Some(tag));
            }
            for tag in [
                "v2.0.0-rc1",
                "v0.02.3",
                "v2.0.0+build",
                "../v2.0.0",
                "v2.0.0/../v2.0.0",
                "%762.0.0",
                "v2.0.0?a",
                "v2.0.0#x",
                "v2.0.0 ",
                " v2.0.0",
                "v2.0.0\\",
                "",
                "v2.0.0/",
            ] {
                assert!(tag_from_location(&format!("{prefix}{tag}")).is_none());
            }
        }
        for wrong in [
            "http://github.com",
            "//github.com",
            "https://github.com:444",
            "https://github.com.malicious.invalid",
            "https://github.com@invalid.invalid",
            "https://other.invalid",
            "https://github.com/a/..",
            "https://github.com//",
        ] {
            assert!(tag_from_location(&format!("{wrong}{root}v2.0.0")).is_none());
        }
        assert!(tag_from_location("/another/riffden/releases/tag/v2.0.0").is_none());
        assert!(tag_from_location("/SnowBall-Bqiu/other/releases/tag/v2.0.1").is_none());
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
