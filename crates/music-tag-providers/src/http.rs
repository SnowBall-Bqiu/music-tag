//! Only read-only GETs can be repeated. Keep the response body and the provider
//! cooldown inside the same operation as the request, including on retries.
#[cfg(test)]
mod tests;

use super::{certificate_issue, network, network_error};
use reqwest::{Method, RequestBuilder, Response, StatusCode, header::RETRY_AFTER};
use std::time::Duration;
use tokio::time::{sleep, timeout};

#[derive(Debug)]
pub(super) enum Failure {
    Transport(reqwest::Error),
    Status(StatusCode, Option<Duration>),
    Limit(usize),
    Timeout,
    Other(String),
}

impl Failure {
    pub(super) fn message(self) -> String {
        match self {
            Self::Transport(e) => network_error(e),
            Self::Status(status, _) => match status.as_u16() {
                401 | 403 => "数据源拒绝匿名请求，可能需要凭据或触发了访问限制".into(),
                429 => "数据源请求过于频繁，请稍后重试".into(),
                _ => format!("数据源返回 HTTP {}", status.as_u16()),
            },
            Self::Limit(n) => format!("响应超过 {n} 字节限制"),
            Self::Timeout => "请求超时，请稍后重试".into(),
            Self::Other(message) => message,
        }
    }

    fn delay(&self, provider: &str, attempt: u32) -> Option<Duration> {
        if attempt >= 2 {
            return None;
        }
        let brainz = provider == "musicbrainz";
        let backoff = if brainz {
            Duration::from_secs(2 << attempt)
        } else {
            Duration::from_millis(350 << attempt)
        };
        match self {
            Self::Status(status, wait)
                if matches!(status.as_u16(), 502..=504)
                    || (brainz && *status == StatusCode::TOO_MANY_REQUESTS) =>
            {
                // An absent header permits our own backoff. An HTTP date or
                // invalid value must never be mistaken for a zero-second wait.
                let wait = (*wait)?;
                if provider == "github" && !wait.is_zero() {
                    // A directed cooldown is not a reason to try the web route.
                    return None;
                }
                (wait <= Duration::from_secs(10)).then_some(backoff.max(wait))
            }
            Self::Transport(e)
                if !e.is_redirect()
                    && !e.is_builder()
                    && certificate_issue(e).is_none()
                    && (e.is_connect()
                        || e.is_timeout()
                        || e.is_body()
                        || e.is_decode()
                        || e.is_request()) =>
            {
                Some(backoff)
            }
            _ => None,
        }
    }
}

pub(super) async fn get(
    builder: RequestBuilder,
    provider: &str,
    limit: usize,
    budget: Duration,
) -> Result<Vec<u8>, Failure> {
    let (client, request) = builder.build_split();
    let request = request.map_err(Failure::Transport)?;
    if request.method() != Method::GET || request.body().is_some() {
        return Err(Failure::Other("只允许重试无正文的 GET 请求".into()));
    }
    // Waiting in the original queue should not consume the transfer budget.
    let first = network::acquire_for(provider)
        .await
        .map_err(Failure::Other)?;
    timeout(budget, async {
        let mut permit = first;
        let mut attempt = 0;
        loop {
            let copy = request
                .try_clone()
                .ok_or_else(|| Failure::Other("请求无法重试".into()))?;
            let failure = match client.execute(copy).await {
                Ok(response) => match read(response, limit).await {
                    Ok(bytes) => return Ok(bytes),
                    Err(failure) => failure,
                },
                Err(error) => Failure::Transport(error),
            };
            drop(permit);
            let Some(delay) = failure.delay(provider, attempt) else {
                return Err(failure);
            };
            attempt += 1;
            sleep(delay).await;
            permit = network::acquire_for(provider)
                .await
                .map_err(Failure::Other)?;
        }
    })
    .await
    .map_err(|_| Failure::Timeout)?
}

pub(super) async fn read(mut response: Response, limit: usize) -> Result<Vec<u8>, Failure> {
    let status = response.status();
    if !status.is_success() {
        let wait = match response.headers().get(RETRY_AFTER) {
            Some(value) => value
                .to_str()
                .ok()
                .and_then(|s| s.trim().parse::<u64>().ok())
                .map(Duration::from_secs),
            None => Some(Duration::ZERO),
        };
        return Err(Failure::Status(status, wait));
    }
    if response
        .content_length()
        .is_some_and(|length| length > limit as u64)
    {
        return Err(Failure::Limit(limit));
    }
    let mut data = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(Failure::Transport)? {
        if chunk.len() > limit.saturating_sub(data.len()) {
            return Err(Failure::Limit(limit));
        }
        data.extend_from_slice(&chunk);
    }
    Ok(data)
}
