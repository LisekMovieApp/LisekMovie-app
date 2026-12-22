//! Faza 37 — devices, sessions with refresh tokens, the sign-in log,
//! lockouts, device codes, permissions and the application in the
//! statistics.
//!
//! Opt-in: see `common/mod.rs`.

use lisek_db::devices::{self, DeviceInfo, LoginEvent, LoginFilter, NewSession, RefreshGrant, RefreshOutcome, SessionOutcome};
use lisek_db::users::LoginResult;
use uuid::Uuid;

mod common;
use common::TestDb;

async fn user(pool: &lisek_db::PgPool, name: &str) -> Uuid {
    sqlx::query_scalar("INSERT INTO users (username, password_hash) VALUES ($1, 'hash') RETURNING id").bind(name).fetch_one(pool).await.unwrap()
}

fn device(key: &str, app: &str) -> DeviceInfo {
    DeviceInfo {
        device_key: key.into(),
        app: app.into(),
        client: format!("LisekMovie {app}"),
        platform: app.into(),
        app_version: Some("0.5.0".into()),
        reported_name: Some("Salon".into()),
        ip: Some("192.168.1.x".into()),
        ip_local: Some(true),
        ..DeviceInfo::default()
    }
}

fn session<'a>(hash: &'a str, d: &'a DeviceInfo, refresh: Option<&str>) -> NewSession<'a> {
    NewSession {
        token_hash: hash,
        access_ttl_seconds: if refresh.is_some() { 3600 } else { 2_592_000 },
        method: "password",
        device: d,
        legacy_client: &d.client,
        legacy_device: "Salon",
        legacy_device_id: &d.device_key,
        refresh: refresh.map(|r| RefreshGrant { token_hash: r.into(), ttl_seconds: 60 * 86400 }),
    }
}

async fn login(pool: &lisek_db::PgPool, id: Uuid, s: &NewSession<'_>) -> (Uuid, devices::DeviceRef) {
    match lisek_db::users::login_session(pool, id, "hash", s).await.unwrap() {
        LoginResult::Created { session_id, device } => (session_id, device),
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn devices_sessions_and_refresh() {
    let Some(db) = TestDb::create().await else { return };
    let pool = &db.pool;
    let ola = user(pool, "ola").await;
    let ewa = user(pool, "ewa").await;
    let tv = device("dev-tv", "androidtv");

    // The same installation signing in twice is one device.
    let (s1, d1) = login(pool, ola, &session("a1", &tv, None)).await;
    assert!(d1.new);
    let (s2, d2) = login(pool, ola, &session("a2", &tv, Some("r1"))).await;
    assert_eq!(d1.id, d2.id);
    assert!(!d2.new);
    // A wrong expected password hash creates nothing.
    assert!(matches!(lisek_db::users::login_session(pool, ola, "other", &session("a3", &tv, None)).await.unwrap(), LoginResult::Rejected));

    // The request context names the session and the device.
    let (_, _, ctx) = lisek_db::access::find_session_context(pool, "a2").await.unwrap().unwrap();
    assert_eq!((ctx.session_id, ctx.device_ref, ctx.app.as_str()), (s2, Some(d1.id), "androidtv"));

    // Refresh: rotation, then the spent token again revokes the session.
    let RefreshOutcome::Refreshed { user, session_id, .. } = devices::refresh(pool, "r1", "a2b", 3600, "r2", 86400, Some("0.6.0")).await.unwrap() else {
        panic!("refresh failed")
    };
    assert_eq!((user.id, session_id), (ola, s2));
    assert!(lisek_db::access::find_session(pool, "a2").await.unwrap().is_none(), "the old access token is gone");
    assert!(lisek_db::access::find_session(pool, "a2b").await.unwrap().is_some());
    let version: Option<String> = sqlx::query_scalar("SELECT app_version FROM devices WHERE id = $1").bind(d1.id).fetch_one(pool).await.unwrap();
    assert_eq!(version.as_deref(), Some("0.6.0"), "the app updated in place");
    assert!(matches!(devices::refresh(pool, "r1", "x", 3600, "y", 86400, None).await.unwrap(), RefreshOutcome::Reused));
    assert!(lisek_db::access::find_session(pool, "a2b").await.unwrap().is_none(), "reuse revoked the family");
    assert!(matches!(devices::refresh(pool, "r2", "x", 3600, "y", 86400, None).await.unwrap(), RefreshOutcome::Invalid));
    assert!(matches!(devices::refresh(pool, "nope", "x", 3600, "y", 86400, None).await.unwrap(), RefreshOutcome::Invalid));

    // An expired refresh token ends its session.
    let (_, _) = login(pool, ola, &session("a4", &tv, Some("r4"))).await;
    sqlx::query("UPDATE refresh_tokens SET expires_at = now() - interval '1 second' WHERE token_hash = 'r4'").execute(pool).await.unwrap();
    assert!(matches!(devices::refresh(pool, "r4", "x", 3600, "y", 86400, None).await.unwrap(), RefreshOutcome::Expired));

    // The old 30-day token still works (backward compatible).
    assert!(lisek_db::access::find_session(pool, "a1").await.unwrap().is_some());

    // Lists: each account sees only its own; another account cannot touch them.
    let phone = device("dev-phone", "android");
    login(pool, ola, &session("p1", &phone, None)).await;
    login(pool, ewa, &session("e1", &device("dev-e", "ios"), None)).await;
    let mine = devices::list_devices(pool, ola).await.unwrap();
    assert_eq!(mine.len(), 2);
    assert!(mine.iter().all(|d| d.user_id == ola));
    let tv_entry = mine.iter().find(|d| d.id == d1.id).unwrap();
    assert_eq!(tv_entry.sessions.len(), 1);
    assert_eq!(tv_entry.sessions[0].id, s1);
    assert_eq!(devices::sign_out_device(pool, ewa, d1.id).await.unwrap(), None, "not ewa's device");
    assert!(!devices::rename_device(pool, ewa, d1.id, "x").await.unwrap());
    assert!(!devices::sign_out_session(pool, ewa, s1).await.unwrap());
    assert!(devices::rename_device(pool, ola, d1.id, "Salon - Shield TV").await.unwrap());

    // "Wyloguj pozostałe" keeps only this session.
    assert_eq!(devices::sign_out_others(pool, ola, "p1").await.unwrap(), 1);
    assert!(lisek_db::access::find_session(pool, "p1").await.unwrap().is_some());
    assert!(lisek_db::access::find_session(pool, "a1").await.unwrap().is_none());
    assert!(lisek_db::access::find_session(pool, "e1").await.unwrap().is_some(), "other accounts untouched");

    // A blocked device: its sessions end and it cannot sign in again.
    let phone_id = devices::list_devices(pool, ola).await.unwrap().into_iter().find(|d| d.app == "android").unwrap().id;
    assert!(devices::set_blocked(pool, phone_id, true).await.unwrap());
    assert!(lisek_db::access::find_session(pool, "p1").await.unwrap().is_none());
    assert!(matches!(lisek_db::users::login_session(pool, ola, "hash", &session("p2", &phone, None)).await.unwrap(), LoginResult::DeviceBlocked { .. }));
    devices::set_blocked(pool, phone_id, false).await.unwrap();
    login(pool, ola, &session("p3", &phone, None)).await;

    // A guess from the User-Agent never replaces a declared app.
    let mut guess = device("dev-phone", "unknown");
    guess.guessed = true;
    guess.platform = "unknown".into();
    let mut conn = pool.acquire().await.unwrap();
    devices::upsert_device(&mut conn, ola, &guess).await.unwrap();
    drop(conn);
    let app: String = sqlx::query_scalar("SELECT app FROM devices WHERE id = $1").bind(phone_id).fetch_one(pool).await.unwrap();
    assert_eq!(app, "android");
    db.drop().await;
}

#[tokio::test]
async fn sign_in_log_and_lockouts() {
    let Some(db) = TestDb::create().await else { return };
    let pool = &db.pool;
    let ola = user(pool, "ola").await;
    for (success, app) in [(true, "web"), (false, "androidtv"), (false, "androidtv"), (true, "desktop")] {
        let e = LoginEvent {
            user_id: success.then_some(ola),
            username: "ola",
            success,
            reason: (!success).then_some("invalid_credentials"),
            method: "password",
            app,
            platform: app,
            ip: Some("10.0.0.x"),
            ..LoginEvent::default()
        };
        devices::record_login(pool, &e).await.unwrap();
    }
    let failed = devices::list_logins(pool, &LoginFilter { success: Some(false), ..LoginFilter::default() }, 100, None).await.unwrap();
    assert_eq!(failed.len(), 2);
    assert!(failed.iter().all(|l| !l.success && l.app == "androidtv"));
    let by_app = devices::list_logins(pool, &LoginFilter { apps: vec!["desktop".into()], ..LoginFilter::default() }, 100, None).await.unwrap();
    assert_eq!(by_app.len(), 1);
    let days = devices::login_days(pool, &LoginFilter::default(), "Europe/Warsaw").await.unwrap();
    assert_eq!((days[0].succeeded, days[0].failed, days[0].failing_addresses), (2, 2, 1));
    let page = devices::list_logins(pool, &LoginFilter::default(), 2, None).await.unwrap();
    let next = devices::list_logins(pool, &LoginFilter::default(), 2, Some(page[1].id)).await.unwrap();
    assert_eq!(page.len() + next.len(), 4);

    // Retention.
    sqlx::query("UPDATE login_events SET at = now() - interval '200 days' WHERE app = 'web'").execute(pool).await.unwrap();
    assert_eq!(devices::purge(pool).await.unwrap(), 1);

    // Faza 49: refused sign-ins are one row with a counter.
    let refused = LoginEvent { username: &"y".repeat(100), reason: Some("too_many_attempts"), method: "password", app: "web", platform: "web", ..LoginEvent::default() };
    let id = devices::record_login(pool, &refused).await.unwrap();
    devices::count_logins(pool, id, 500).await.unwrap();
    devices::count_logins(pool, id, 3).await.unwrap();
    let row = devices::list_logins(pool, &LoginFilter::default(), 1, None).await.unwrap().remove(0);
    assert_eq!((row.id, row.attempts, row.username.len()), (id, 500, 64), "the counter never goes back");
    assert!(row.last_at.is_some());
    assert_eq!(devices::login_days(pool, &LoginFilter::default(), "Europe/Warsaw").await.unwrap().iter().map(|d| d.failed).sum::<i64>(), 502);

    // Locks survive a restart; a shorter one never shortens a longer one.
    assert!(devices::locked_for(pool, &["pair:1.2.3.4|ola".into()]).await.unwrap().is_none());
    devices::save_lock(pool, "pair:1.2.3.4|ola", std::time::Duration::from_secs(900)).await.unwrap();
    devices::save_lock(pool, "pair:1.2.3.4|ola", std::time::Duration::from_secs(60)).await.unwrap();
    let locked = devices::locked_for(pool, &["pair:1.2.3.4|ola".into(), "ip:1.2.3.4".into()]).await.unwrap().unwrap();
    assert!(locked.as_secs() > 800 && locked.as_secs() <= 900);
    assert!(devices::locked_for(pool, &["pair:5.6.7.8|ola".into()]).await.unwrap().is_none(), "the same account from elsewhere");
    db.drop().await;
}

#[tokio::test]
async fn device_codes() {
    let Some(db) = TestDb::create().await else { return };
    let pool = &db.pool;
    let ola = user(pool, "ola").await;
    let tv = device("dev-tv", "androidtv");
    let expires = devices::create_device_code(pool, "dc1", "ACDEFGHJ", &tv, Some("dev-tv"), 600, 5).await.unwrap();
    assert!(expires.is_some());
    // The same user code cannot be live twice.
    assert!(devices::create_device_code(pool, "dc2", "ACDEFGHJ", &tv, None, 600, 5).await.unwrap().is_none());

    let first = devices::poll_device_code(pool, "dc1").await.unwrap().unwrap();
    assert_eq!((first.status.as_str(), first.since_poll), ("pending", None));
    let second = devices::poll_device_code(pool, "dc1").await.unwrap().unwrap();
    assert!(second.since_poll.unwrap() < 5.0, "polling too fast is visible");

    let info = devices::find_user_code(pool, "ACDEFGHJ").await.unwrap().unwrap();
    assert_eq!((info.app.as_str(), info.device_name.as_deref()), ("androidtv", Some("Salon")));
    assert!(devices::find_user_code(pool, "ACDEFGHK").await.unwrap().is_none());

    // Not approved yet: nothing to redeem.
    let s = session("tv-access", &tv, Some("tv-refresh"));
    assert!(devices::redeem_device_code(pool, info.id, &s).await.unwrap().is_none());
    assert!(devices::decide_user_code(pool, "ACDEFGHJ", ola, true).await.unwrap());
    assert!(!devices::decide_user_code(pool, "ACDEFGHJ", ola, true).await.unwrap(), "only once");
    let (user, outcome) = devices::redeem_device_code(pool, info.id, &s).await.unwrap().unwrap();
    assert_eq!(user.id, ola);
    assert!(matches!(outcome, SessionOutcome::Created { .. }));
    assert!(devices::redeem_device_code(pool, info.id, &s).await.unwrap().is_none(), "a code signs in once");
    assert!(lisek_db::access::find_session(pool, "tv-access").await.unwrap().is_some());

    // Declined and expired codes.
    devices::create_device_code(pool, "dc3", "KMNPQRTW", &tv, None, 600, 5).await.unwrap();
    assert!(devices::decide_user_code(pool, "KMNPQRTW", ola, false).await.unwrap());
    assert_eq!(devices::poll_device_code(pool, "dc3").await.unwrap().unwrap().status, "denied");
    devices::create_device_code(pool, "dc4", "XY346797", &tv, None, 600, 5).await.unwrap();
    sqlx::query("UPDATE device_codes SET expires_at = now() - interval '1 second' WHERE device_code_hash = 'dc4'").execute(pool).await.unwrap();
    assert!(devices::poll_device_code(pool, "dc4").await.unwrap().unwrap().expired);
    assert!(devices::find_user_code(pool, "XY346797").await.unwrap().is_none());
    assert!(!devices::decide_user_code(pool, "XY346797", ola, true).await.unwrap());
    db.drop().await;
}

#[tokio::test]
async fn statistics_by_application() {
    let Some(db) = TestDb::create().await else { return };
    let pool = &db.pool;
    let ola = user(pool, "ola").await;
    let tv = device("dev-tv", "androidtv");
    login(pool, ola, &session("tv-token", &tv, None)).await;
    // A music session from the TV app and one from the web.
    for (app, seconds) in [("androidtv", 600.0), ("web", 120.0)] {
        sqlx::query(
            "INSERT INTO activity_sessions (user_id, kind, subject_id, title, active_seconds, app, started_at, last_heartbeat_at) \
             VALUES ($1, 'music', gen_random_uuid(), 'x', $2, $3, now() - interval '1 hour', now() - interval '1 hour')",
        )
        .bind(ola)
        .bind(seconds)
        .bind(app)
        .execute(pool)
        .await
        .unwrap();
    }
    lisek_db::analytics::rollup::refresh(pool, "UTC").await.unwrap();
    let rows: Vec<(String, f64)> = sqlx::query_as("SELECT app, sum(seconds) FROM stats_hourly GROUP BY app ORDER BY app").fetch_all(pool).await.unwrap();
    assert_eq!(rows, vec![("androidtv".to_string(), 600.0), ("web".to_string(), 120.0)]);
    let now = chrono::Utc::now();
    let mut f = lisek_db::analytics::Filter::range(now - chrono::TimeDelta::days(1), now, "UTC");
    f.apps = vec!["androidtv".into()];
    let total: f64 = lisek_db::bind_filter!(
        sqlx::query_scalar(sqlx::AssertSqlSafe(format!("SELECT COALESCE(sum(h.seconds), 0)::float8 FROM stats_hourly h WHERE {}", lisek_db::analytics::where_hourly()))),
        f
    )
    .fetch_one(pool)
    .await
    .unwrap();
    assert_eq!(total, 600.0);
    let raw: f64 = lisek_db::bind_filter!(
        sqlx::query_scalar(sqlx::AssertSqlSafe(format!("SELECT COALESCE(sum(s.active_seconds), 0)::float8 FROM stat_sessions s WHERE {}", lisek_db::analytics::where_raw()))),
        f
    )
    .fetch_one(pool)
    .await
    .unwrap();
    assert_eq!(raw, 600.0);
    db.drop().await;
}
