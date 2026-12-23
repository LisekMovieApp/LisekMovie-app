//! Faza 50: HTTP for provider extensions. Every extension goes through
//! these few functions, so the same rules hold for all of them:
//!
//! - one kind of client ([`client`]): LisekMovie's User-Agent, limits on
//!   connecting and on the whole request, redirects only within the same
//!   host and never from `https` down to `http`;
//! - an answer is read up to a size limit ([`body`]), never without one;
//! - an error never carries the request's address: some APIs (TMDB v3,
//!   OMDb) take the API key in the query, and `reqwest::Error` prints the
//!   whole URL ([`request_error`]);
//! - `429` becomes [`ProviderError::RateLimited`] with the provider's own
//!   `Retry-After` ([`check`]).

use std::time::Duration;

use reqwest::{Response, StatusCode, header};

use crate::ProviderError;

/// What LisekMovie calls itself. No address of the server, no user data.
pub const USER_AGENT: &str = concat!(
    "LisekMovie/",
    env!("CARGO_PKG_VERSION"),
    " (+https://github.com/LisekMovieApp/LisekMovie-app)"
);
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(20);
/// The largest answer read (JSON or XML). The biggest real ones (a long
/// anime's aniDB page, a TheTVDB series with all its artwork) stay well
/// below it.
pub const MAX_BODY: usize = 16 * 1024 * 1024;
const MAX_REDIRECTS: usize = 3;

/// The HTTP client of an extension. Keep it for the provider's life: the
/// connections and TLS sessions are in it.
pub fn client() -> reqwest::Client {
    let redirects = reqwest::redirect::Policy::custom(|attempt| {
        let Some(from) = attempt.previous().last() else {
            return attempt.stop();
        };
        let same_host = from.host_str() == attempt.url().host_str();
        let downgrade = from.scheme() == "https" && attempt.url().scheme() != "https";
        if attempt.previous().len() > MAX_REDIRECTS || !same_host || downgrade {
            attempt.stop()
        } else {
            attempt.follow()
        }
    });
    reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .connect_timeout(CONNECT_TIMEOUT)
        .timeout(REQUEST_TIMEOUT)
        .redirect(redirects)
        .build()
        .unwrap_or_default()
}

/// A failed request as text an administrator may see: what went wrong,
/// without the address.
pub fn request_error(err: reqwest::Error) -> ProviderError {
    let what = if err.is_timeout() {
        "timed out"
    } else if err.is_connect() {
        "cannot connect"
    } else if err.is_body() || err.is_decode() {
        "the connection was cut"
    } else {
        "the request could not be sent"
    };
    ProviderError::Request(what.to_owned())
}

/// `Retry-After` in seconds (the date form is not used by any provider
/// here), at most a day.
pub fn retry_after(headers: &header::HeaderMap) -> Option<Duration> {
    let seconds: u64 = headers
        .get(header::RETRY_AFTER)?
        .to_str()
        .ok()?
        .trim()
        .parse()
        .ok()?;
    Some(Duration::from_secs(seconds.min(86_400)))
}

/// Turns an error status into a [`ProviderError`]; `Ok(None)` for a 404
/// ("the provider has no such thing" is not a failure).
pub fn check(response: Response) -> Result<Option<Response>, ProviderError> {
    let status = response.status();
    match status {
        StatusCode::NOT_FOUND | StatusCode::GONE => Ok(None),
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => Err(ProviderError::Unauthorized),
        StatusCode::TOO_MANY_REQUESTS => Err(ProviderError::RateLimited {
            retry_after: retry_after(response.headers()),
        }),
        s if s.is_success() => Ok(Some(response)),
        s => Err(ProviderError::Request(format!("HTTP {}", s.as_u16()))),
    }
}

/// The answer's bytes, at most `max`.
pub async fn body(mut response: Response, max: usize) -> Result<Vec<u8>, ProviderError> {
    let too_large = || ProviderError::UnexpectedResponse("the answer is too large".into());
    if response
        .content_length()
        .is_some_and(|len| len > max as u64)
    {
        return Err(too_large());
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(request_error)? {
        if bytes.len() + chunk.len() > max {
            return Err(too_large());
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

/// The answer as JSON. serde_json itself refuses more than 128 levels.
pub async fn json<T: serde::de::DeserializeOwned>(response: Response) -> Result<T, ProviderError> {
    let bytes = body(response, MAX_BODY).await?;
    parse(&bytes)
}

/// JSON bytes as `T`. The error names the place, never the content.
pub fn parse<T: serde::de::DeserializeOwned>(bytes: &[u8]) -> Result<T, ProviderError> {
    serde_json::from_slice(bytes).map_err(|err| {
        let what = match err.classify() {
            serde_json::error::Category::Data => "unexpected fields",
            _ => "not valid JSON",
        };
        ProviderError::UnexpectedResponse(format!(
            "{what} (line {}, column {})",
            err.line(),
            err.column()
        ))
    })
}

/// `text` with every appearance of `secret` replaced: the last line of
/// defence for logs and error messages.
pub fn mask(text: &str, secret: &str) -> String {
    let secret = secret.trim();
    if secret.len() < 4 {
        text.to_owned()
    } else {
        text.replace(secret, "***")
    }
}
