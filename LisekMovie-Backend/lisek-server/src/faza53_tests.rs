//! Faza 53: the administrator's panel from the apps, over the real router and
//! a real database (opt-in, `LISEK_TEST_DATABASE_URL`).

use axum::http::{Method, StatusCode, header};
use serde_json::{Value, json};

use crate::faza52_tests::{Reply, World};

const APP: &str = "LisekMovie Client=\"LisekMovie Android\", Device=\"Pixel 9\", DeviceId=\"telefon-lemona-1\", Version=\"0.6.0\", Token=";

impl World {
    async fn ticket(&self, token: &str, in_app: bool) -> Reply {
        self.call(Method::POST, "/api/admin/panel-ticket", &[("authorization", &format!("{APP}{token}"))], "127.0.0.1", Some(json!({"in_app": in_app}))).await
    }

    /// What the page `/open-panel` does with a ticket.
    async fn trade(&self, ticket: &str, headers: &[(&str, &str)]) -> Reply {
        let all: Vec<(&str, &str)> = [("x-lisek-session", "cookie"), ("host", "tv.lan"), ("origin", "http://tv.lan")].into_iter().chain(headers.iter().copied()).collect();
        self.call(Method::POST, "/api/auth/device/token", &all, "127.0.0.1", Some(json!({"device_code": ticket, "refresh": false}))).await
    }
}

/// The ticket in a page's address, after the `#`.
fn ticket_of(reply: &Reply) -> (String, String) {
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
    assert_eq!(reply.headers[header::CACHE_CONTROL], "no-store");
    let path = reply.json()["path"].as_str().unwrap().to_owned();
    let (page, ticket) = path.split_once('#').unwrap();
    (page.to_owned(), ticket.to_owned())
}

fn cookie(reply: &Reply) -> String {
    let set: Vec<&str> = reply.headers.get_all(header::SET_COOKIE).iter().map(|v| v.to_str().unwrap()).collect();
    let session = set.iter().find(|c| c.starts_with("lisek_session=")).unwrap_or_else(|| panic!("no cookie: {set:?} {}", reply.text()));
    assert!(session.contains("HttpOnly") && set.iter().any(|c| c.starts_with("lisek_signed_in=1")), "{set:?}");
    session.split(';').next().unwrap().to_owned()
}

#[tokio::test]
async fn the_panel_opens_signed_in_once_and_only_for_administrators() {
    let Some(w) = World::new().await else { return };
    let reply = w.ticket(&w.user, true).await;
    assert_eq!(reply.status, StatusCode::FORBIDDEN, "not an administrator");
    let anonymous = w.call(Method::POST, "/api/admin/panel-ticket", &[], "127.0.0.1", Some(json!({}))).await;
    assert_eq!(anonymous.status, StatusCode::UNAUTHORIZED);

    // Inside an app: the session belongs to the app's own device.
    let (page, ticket) = ticket_of(&w.ticket(&w.admin, true).await);
    assert_eq!(page, "/open-panel?app=1");
    let stored: String = sqlx::query_scalar("SELECT device_code_hash FROM device_codes ORDER BY created_at DESC LIMIT 1").fetch_one(&w.pool).await.unwrap();
    assert_ne!(stored, ticket, "the database has only its hash");
    let first = w.trade(&ticket, &[]).await;
    assert_eq!((first.status, first.json()["token"].as_str()), (StatusCode::OK, Some("cookie")), "{}", first.text());
    let session = cookie(&first);
    let as_page = [("cookie", session.as_str()), ("authorization", "LisekMovie Client=\"Web\", Token=cookie"), ("host", "tv.lan"), ("origin", "http://tv.lan")];
    let me = w.call(Method::GET, "/api/auth/me", &as_page, "127.0.0.1", None).await;
    assert_eq!(me.json()["is_admin"], Value::Bool(true));
    assert_eq!(w.call(Method::GET, "/api/admin/users", &as_page, "127.0.0.1", None).await.status, StatusCode::OK);
    let devices: Vec<(String, String)> = sqlx::query_as("SELECT d.app, d.device_key FROM sessions s JOIN devices d ON d.id = s.device_ref WHERE s.login_method = 'device_code'").fetch_all(&w.pool).await.unwrap();
    assert_eq!(devices, [("android".to_owned(), "telefon-lemona-1".to_owned())]);
    // Closing the panel ends that session.
    let raw = session.strip_prefix("lisek_session=").unwrap();
    assert_eq!(w.call(Method::POST, "/api/auth/logout", &[("authorization", &format!("{APP}{raw}"))], "127.0.0.1", Some(json!({}))).await.status, StatusCode::OK);
    assert_eq!(w.call(Method::GET, "/api/auth/me", &as_page, "127.0.0.1", None).await.status, StatusCode::UNAUTHORIZED);

    // Once; and not after its minute.
    let again = w.trade(&ticket, &[]).await;
    assert_eq!((again.status, again.code().as_str()), (StatusCode::BAD_REQUEST, "expired_token"));
    let (_, old) = ticket_of(&w.ticket(&w.admin, true).await);
    let left: f64 = sqlx::query_scalar("SELECT extract(epoch FROM max(expires_at) - now())::float8 FROM device_codes").fetch_one(&w.pool).await.unwrap();
    assert!((50.0..=60.0).contains(&left), "{left}");
    sqlx::query("UPDATE device_codes SET expires_at = now() - interval '1 second'").execute(&w.pool).await.unwrap();
    assert_eq!(w.trade(&old, &[]).await.code(), "expired_token");

    // In a browser: a device of its own, named by the page.
    let (page, ticket) = ticket_of(&w.ticket(&w.admin, false).await);
    assert_eq!(page, "/open-panel");
    let other_site = w.trade(&ticket, &[("sec-fetch-site", "cross-site")]).await;
    assert!(other_site.headers.get(header::SET_COOKIE).is_none(), "another site gets no cookie");
    let (_, ticket) = ticket_of(&w.ticket(&w.admin, false).await);
    cookie(&w.trade(&ticket, &[("x-lisek-client", "Web"), ("x-lisek-device-id", "przegladarka-1")]).await);
    let app: String = sqlx::query_scalar("SELECT app FROM devices WHERE device_key = 'przegladarka-1'").fetch_one(&w.pool).await.unwrap();
    assert_eq!(app, "web");
    w.close().await;
}
