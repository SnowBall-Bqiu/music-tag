//! Optional per-process routes. Unset variables preserve reqwest's normal
//! HTTPS_PROXY/ALL_PROXY and NO_PROXY behaviour. Never read a disabled proxy,
//! change host settings, log a proxy URL or send a service key to a new origin.
use reqwest::{Client, ClientBuilder, NoProxy, Proxy, Url};
use std::{env, sync::OnceLock, time::Duration};

pub(super) const UPDATE: &str = "RIFFDEN_UPDATE_PROXY";
pub(super) const ARTWORK: &str = "RIFFDEN_CAA_PROXY";

pub(super) fn scoped(builder: ClientBuilder, name: &'static str) -> Result<ClientBuilder, String> {
    let Some(setting) = env::var_os(name).filter(|v| !v.is_empty()) else {
        return Ok(builder);
    };
    let invalid = || format!("{name} 需要无账号、密码和路径的 HTTP(S) 代理地址");
    let endpoint = setting
        .to_str()
        .and_then(proxy_endpoint)
        .ok_or_else(invalid)?;
    let proxy = Proxy::https(endpoint)
        .map_err(|_| invalid())?
        .no_proxy(NoProxy::from_env());
    Ok(builder.proxy(proxy))
}

fn proxy_endpoint(value: &str) -> Option<Url> {
    if value.chars().any(|c| c.is_whitespace() || c.is_control())
        || !value.starts_with("http://") && !value.starts_with("https://")
        || value.contains(['@', '\\', '?', '#'])
        || value
            .trim_end_matches('/')
            .split_once("://")?
            .1
            .contains('/')
    {
        return None;
    }
    let url = Url::parse(value).ok()?;
    (url.host().is_some()
        && url.port_or_known_default()? != 0
        && url.username().is_empty()
        && url.password().is_none()
        && url.path() == "/")
        .then_some(url)
}

pub(super) const ARCHIVE_BUDGET: Duration = Duration::from_secs(20);
pub(super) const ARCHIVE_ERROR: &str = "无法连接封面档案服务。请检查 coverartarchive.org 和 archive.org 的连接，也可选择其他来源或设置 RIFFDEN_CAA_PROXY";

pub(super) fn archive(url: &Url) -> bool {
    url.host_str().is_some_and(|host| {
        host == "coverartarchive.org"
            || host.ends_with(".coverartarchive.org")
            || host == "archive.org"
            || host.ends_with(".archive.org")
    })
}

fn allowed_redirect(is_archive: bool, url: &Url) -> bool {
    super::allowed_cover_url(url) && archive(url) == is_archive
}

pub(super) fn cover_client(url: &Url) -> Result<&'static Client, String> {
    static STANDARD: OnceLock<Result<Client, String>> = OnceLock::new();
    static ARCHIVE: OnceLock<Result<Client, String>> = OnceLock::new();
    let is_archive = archive(url);
    let cache = if is_archive { &ARCHIVE } else { &STANDARD };
    cache
        .get_or_init(|| {
            let mut builder = Client::builder()
                .user_agent(super::USER_AGENT)
                .connect_timeout(Duration::from_secs(if is_archive { 7 } else { 5 }))
                .timeout(if is_archive {
                    ARCHIVE_BUDGET
                } else {
                    Duration::from_secs(12)
                })
                .redirect(reqwest::redirect::Policy::custom(move |attempt| {
                    if attempt.previous().len() >= 5 {
                        attempt.error("封面重定向过多")
                    } else if !allowed_redirect(is_archive, attempt.url()) {
                        attempt.error("封面重定向到不支持的地址")
                    } else {
                        attempt.follow()
                    }
                }));
            if is_archive {
                builder = scoped(builder, ARTWORK)?;
            }
            builder
                .build()
                .map_err(|_| "无法初始化封面下载客户端".into())
        })
        .as_ref()
        .map_err(Clone::clone)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn archive_only_proxy_does_not_receive_unrelated_artwork_or_redirects() {
        for (raw, caa, regular) in [
            ("https://coverartarchive.org/release/id", true, false),
            ("https://archive.org/download/id.jpg", true, false),
            ("https://ia600000.us.archive.org/id.jpg", true, false),
            ("https://p1.music.126.net/id.jpg", false, true),
            ("https://archive.org.example.invalid/id", false, false),
            ("https://fakearchive.org/id", false, false),
            ("http://archive.org/id", false, false),
            ("https://archive.org:444/id", false, false),
        ] {
            let url = Url::parse(raw).unwrap();
            assert_eq!(allowed_redirect(true, &url), caa);
            assert_eq!(allowed_redirect(false, &url), regular);
        }
    }

    #[test]
    fn scoped_proxy_settings_reject_credentials_files_and_paths() {
        for s in [
            "http://127.0.0.1:3128",
            "https://proxy.invalid/",
            "http://[::1]:1080",
        ] {
            assert!(proxy_endpoint(s).is_some(), "{s}");
        }
        for s in [
            "",
            "https:",
            "file:///tmp/proxy",
            "proxy.invalid",
            "socks5://proxy.invalid",
            "https://proxy.invalid:0",
            "http://user:pass@proxy.invalid",
            "http://proxy.invalid?x=1",
            "https://proxy.invalid#f",
            "http://proxy.invalid/../",
            "http://proxy.invalid/abc",
            "http://proxy.invalid\\x",
            "http://proxy.invalid \n",
            "http:///proxy.invalid",
        ] {
            assert!(proxy_endpoint(s).is_none(), "{s}");
        }
    }
}
