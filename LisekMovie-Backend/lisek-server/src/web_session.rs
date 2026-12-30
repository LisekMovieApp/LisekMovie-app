//! Faza 49 (SEC-003): the web app's session lives in a cookie that scripts
//! cannot read.
//!
//! The token used to sit in a cookie the page itself wrote and read, so any
//! script running in the page could take the account away with it. Now:
//!
//! - The web app signs in with the header `X-Lisek-Session: cookie`. The
//!   answer then sets `lisek_session` (`HttpOnly`, `SameSite=Lax`, `Secure`
//!   over HTTPS) and its body says `"token": "cookie"` instead of the token.
//!   The same goes for a password change, which starts a new session, and
//!   for a ticket to the panel (`panel_ticket`).
//! - Beside it goes `lisek_signed_in=1`, which scripts may read. It says only
//!   that somebody is signed in.
//! - A request with `Authorization: LisekMovie …, Token=cookie` takes its
//!   token from the cookie. The first frame of a WebSocket does the same.
//!
//! Against requests forged by other sites: the cookie never counts by itself
//! (except for reading pictures and media files, as before). The request
//! needs the `Authorization` header, which another site cannot send without
//! this server's consent (CORS preflight), and an `Origin` and
//! `Sec-Fetch-Site`, when present, must say it comes from this site.
//!
//! Nothing changes for the other clients: a real token in the header works
//! as it always did, and nobody gets a cookie without asking for one.

use axum::body::Body;
use axum::extract::Request;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::middleware::Next;
use axum::response::Response;

/// Stands for "the token is in the cookie". Real tokens are 43 characters.
pub const COOKIE_TOKEN: &str = "cookie";
pub const SESSION_COOKIE: &str = "lisek_session";
pub const MARKER_COOKIE: &str = "lisek_signed_in";
const ASKS_FOR_COOKIE: &str = "x-lisek-session";

/// The session token in the request's cookies.
pub fn token_from_cookie(headers: &HeaderMap) -> Option<String> {
    headers.get_all(header::COOKIE).iter().filter_map(|v| v.to_str().ok()).flat_map(|v| v.split(';')).find_map(|pair| {
        let (key, value) = pair.trim().split_once('=')?;
        let value = value.trim().trim_matches('"');
        (key == SESSION_COOKIE && !value.is_empty() && value.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'))
            .then(|| value.to_owned())
    })
}

/// Whether the request comes from this site's own pages, as far as the
/// browser says. `Sec-Fetch-Site` decides when it is there: no page can
/// write it, and it is right even behind a reverse proxy that changes
/// `Host`. Browsers leave it out over plain HTTP; then `Origin` must match.
fn same_site(headers: &HeaderMap) -> bool {
    match headers.get("sec-fetch-site").and_then(|v| v.to_str().ok()) {
        Some(site) => matches!(site, "same-origin" | "none"),
        None => crate::client_addr::origin_allowed(headers, &[]),
    }
}

/// What a client sent as its token: the token itself, or for the web app
/// the one in its cookie. `None`: no cookie, or another site's request.
pub fn resolve(sent: String, headers: &HeaderMap) -> Option<String> {
    if sent != COOKIE_TOKEN {
        return Some(sent);
    }
    token_from_cookie(headers).filter(|_| same_site(headers))
}

fn over_https(headers: &HeaderMap) -> bool {
    let starts = |name: &str, with: &str| headers.get(name).and_then(|v| v.to_str().ok()).is_some_and(|v| v.trim_start().starts_with(with));
    starts("x-forwarded-proto", "https") || starts("origin", "https://")
}

fn cookies(token: Option<&str>, secure: bool) -> [HeaderValue; 2] {
    let age = if token.is_some() { lisek_auth::SESSION_TTL.as_secs() } else { 0 };
    let rest = format!("; Path=/; Max-Age={age}; SameSite=Lax{}", if secure { "; Secure" } else { "" });
    let session = format!("{SESSION_COOKIE}={}{rest}; HttpOnly", token.unwrap_or_default());
    let marker = format!("{MARKER_COOKIE}={}{rest}", if token.is_some() { "1" } else { "" });
    [session, marker].map(|c| HeaderValue::from_str(&c).unwrap_or(HeaderValue::from_static("")))
}

/// Around the API: moves a new session's token from the body into the
/// cookie, for the web app only, and takes the cookie away at sign-out.
pub async fn keep_in_cookie(req: Request, next: Next) -> Response {
    let path = req.uri().path();
    let starts = matches!(path, "/api/auth/login" | "/api/auth/password" | "/api/auth/device/token");
    let ends = path == "/api/auth/logout";
    let asked = req.headers().get(ASKS_FOR_COOKIE).is_some_and(|v| v == COOKIE_TOKEN);
    if !(starts || ends) || !asked || !same_site(req.headers()) {
        return next.run(req).await;
    }
    let secure = over_https(req.headers());
    let response = next.run(req).await;
    if ends {
        // 401: the session was gone already, and the cookie with it.
        return if response.status().is_success() || response.status() == StatusCode::UNAUTHORIZED {
            with_cookies(response, cookies(None, secure))
        } else {
            response
        };
    }
    if !response.status().is_success() {
        return response;
    }
    let (mut parts, body) = response.into_parts();
    let Ok(bytes) = axum::body::to_bytes(body, 1 << 20).await else {
        parts.status = StatusCode::INTERNAL_SERVER_ERROR;
        return Response::from_parts(parts, Body::empty());
    };
    let mut value: serde_json::Value = serde_json::from_slice(&bytes).unwrap_or_default();
    let Some(token) = value.get("token").and_then(|t| t.as_str()).map(str::to_owned) else {
        return Response::from_parts(parts, Body::from(bytes));
    };
    value["token"] = COOKIE_TOKEN.into();
    parts.headers.remove(header::CONTENT_LENGTH);
    with_cookies(Response::from_parts(parts, Body::from(value.to_string())), cookies(Some(&token), secure))
}

fn with_cookies(mut response: Response, cookies: [HeaderValue; 2]) -> Response {
    for cookie in cookies {
        response.headers_mut().append(header::SET_COOKIE, cookie);
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::Router;
    use axum::routing::post;
    use tower::ServiceExt;

    fn headers(pairs: &[(&'static str, &str)]) -> HeaderMap {
        pairs.iter().map(|(k, v)| (axum::http::HeaderName::from_static(k), v.parse().unwrap())).collect()
    }

    #[test]
    fn the_cookie_counts_only_for_this_sites_own_requests() {
        let cookie = ("cookie", "theme=dark; lisek_session=abc_DEF-123; other=1");
        let asks = |more: &[(&'static str, &str)]| {
            let all: Vec<_> = [cookie, ("host", "tv.example.com")].into_iter().chain(more.iter().copied()).collect();
            resolve(COOKIE_TOKEN.into(), &headers(&all))
        };
        assert_eq!(asks(&[]).as_deref(), Some("abc_DEF-123"));
        assert_eq!(asks(&[("origin", "https://tv.example.com"), ("sec-fetch-site", "same-origin")]).as_deref(), Some("abc_DEF-123"));
        for forged in [
            &[("origin", "https://evil.example")][..],
            &[("origin", "null")],
            &[("sec-fetch-site", "cross-site")],
            // Another application under the same domain is another site too.
            &[("origin", "https://blog.example.com"), ("sec-fetch-site", "same-site")],
        ] {
            assert_eq!(asks(forged), None, "{forged:?}");
        }
        // A proxy that sends its own Host: the browser still knows.
        assert!(asks(&[("origin", "https://filmy.example.pl"), ("sec-fetch-site", "same-origin")]).is_some());
        assert_eq!(asks(&[("origin", "https://filmy.example.pl")]), None);
        assert_eq!(resolve(COOKIE_TOKEN.into(), &headers(&[])), None, "no cookie");
        // A real token is taken as it is, whatever the origin says.
        assert_eq!(resolve("real".into(), &headers(&[cookie, ("origin", "https://evil.example")])).as_deref(), Some("real"));
    }

    async fn ask(path: &str, more: &[(&'static str, &str)]) -> (Vec<String>, serde_json::Value) {
        let app: Router = Router::new()
            .route("/api/auth/login", post(|| async { axum::Json(serde_json::json!({"token": "secret-1", "user": {"id": 1}})) }))
            .route("/api/auth/logout", post(|| async { axum::Json(serde_json::json!({"ok": true})) }))
            .layer(axum::middleware::from_fn(keep_in_cookie));
        let mut req = Request::post(path).body(Body::empty()).unwrap();
        req.headers_mut().extend(headers(more));
        let response = app.oneshot(req).await.unwrap();
        let set = response.headers().get_all(header::SET_COOKIE).iter().map(|v| v.to_str().unwrap().to_owned()).collect();
        let body = axum::body::to_bytes(response.into_body(), 10_000).await.unwrap();
        (set, serde_json::from_slice(&body).unwrap())
    }

    #[tokio::test]
    async fn signing_in_from_the_web_app_never_shows_the_token_to_scripts() {
        let (set, body) = ask("/api/auth/login", &[("x-lisek-session", "cookie"), ("host", "tv.lan:3000"), ("origin", "http://tv.lan:3000")]).await;
        assert_eq!((&body["token"], &body["user"]["id"]), (&"cookie".into(), &1.into()));
        assert_eq!(set.len(), 2);
        assert!(set[0].starts_with("lisek_session=secret-1; Path=/; Max-Age=") && set[0].contains("SameSite=Lax") && set[0].ends_with("HttpOnly"), "{set:?}");
        assert!(set[1].starts_with("lisek_signed_in=1;") && !set[1].contains("HttpOnly") && !set[1].contains("secret"), "{set:?}");
        assert!(!set[0].contains("Secure"), "plain HTTP at home");
        for https in [("x-forwarded-proto", "https"), ("origin", "https://tv.lan:3000")] {
            let (set, _) = ask("/api/auth/login", &[("x-lisek-session", "cookie"), ("host", "tv.lan:3000"), https]).await;
            assert!(set.iter().all(|c| c.contains("; Secure")), "{set:?}");
        }
    }

    #[tokio::test]
    async fn other_clients_get_their_token_and_no_cookie() {
        for more in [&[][..], &[("x-lisek-session", "cookie"), ("host", "tv.lan"), ("origin", "https://evil.example")]] {
            let (set, body) = ask("/api/auth/login", more).await;
            assert_eq!((set.len(), &body["token"]), (0, &"secret-1".into()), "{more:?}");
        }
        assert!(ask("/api/auth/logout", &[]).await.0.is_empty());
        let (set, _) = ask("/api/auth/logout", &[("x-lisek-session", "cookie")]).await;
        assert!(set.len() == 2 && set.iter().all(|c| c.contains("Max-Age=0")), "{set:?}");
    }
}
