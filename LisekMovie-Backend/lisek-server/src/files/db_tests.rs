//! Faza 46: file management against PostgreSQL (opt-in like the other
//! database tests: `LISEK_TEST_DATABASE_URL`).

use chrono::{Duration, Utc};
use sqlx::{AssertSqlSafe, ConnectOptions};
use uuid::Uuid;

async fn database() -> Option<(sqlx::PgPool, sqlx::PgPool, String)> {
    let url = std::env::var("LISEK_TEST_DATABASE_URL").ok()?;
    let options: sqlx::postgres::PgConnectOptions = url.parse().unwrap();
    let admin = sqlx::postgres::PgPoolOptions::new().max_connections(1).connect_with(options.clone()).await.unwrap();
    let name = format!("lisek_files_{}", Uuid::new_v4().simple());
    sqlx::query(AssertSqlSafe(format!("CREATE DATABASE {name}"))).execute(&admin).await.unwrap();
    let pool = sqlx::postgres::PgPoolOptions::new().max_connections(12).connect_with(options.database(&name).disable_statement_logging()).await.unwrap();
    lisek_db::run_migrations(&pool).await.unwrap();
    Some((admin, pool, name))
}

async fn drop_database(admin: sqlx::PgPool, pool: sqlx::PgPool, name: String) {
    pool.close().await;
    sqlx::query(AssertSqlSafe(format!("DROP DATABASE IF EXISTS {name} WITH (FORCE)"))).execute(&admin).await.unwrap();
}

const LIB: &str = "00000000-0000-4000-8000-00000000a001";

async fn seed(pool: &sqlx::PgPool) -> (Uuid, Uuid) {
    let user = "00000000-0000-4000-8000-000000000a01";
    sqlx::raw_sql(AssertSqlSafe(format!(
        "INSERT INTO users (id, username, password_hash, is_admin) VALUES ('{user}', 'widz', 'x', false); \
         INSERT INTO libraries (id, name, library_type, root_paths) VALUES ('{LIB}', 'Filmy', 'movies', ARRAY['/lib']); \
         INSERT INTO media_items (id, library_id, item_type, title, file_path, file_size, duration_seconds) VALUES \
           ('00000000-0000-4000-8000-00000000b001', '{LIB}', 'movie', 'Lis', '/lib/Lis (2020)/Lis.mkv', 4000, 6000);"
    )))
    .execute(pool)
    .await
    .unwrap();
    (user.parse().unwrap(), "00000000-0000-4000-8000-00000000b001".parse().unwrap())
}

async fn expectation(pool: &sqlx::PgPool, user: Uuid, expires_in: Duration) -> Uuid {
    let id = Uuid::new_v4();
    let data = serde_json::json!({"states": [{"user_id": user, "position_seconds": 600.0, "duration_seconds": 6000.0, "watched": true, "favorite": true}], "collections": []});
    sqlx::query(
        "INSERT INTO reupload_expectations (id, group_id, library_id, scope, item_type, title, old_path, mode, expires_at, user_data, created_at) \
         VALUES ($1, $1, $2, 'movie', 'movie', 'Lis', '/lib/Lis (2020)/Lis.avi', 'delete_file', $3, $4, now() - interval '1 hour')",
    )
    .bind(id)
    .bind(LIB.parse::<Uuid>().unwrap())
    .bind(Utc::now() + expires_in)
    .bind(data)
    .execute(pool)
    .await
    .unwrap();
    id
}

#[tokio::test]
async fn a_reupload_is_fulfilled_once_even_with_parallel_scans_and_expiry() {
    let Some((admin, pool, name)) = database().await else { return };
    let (user, item) = seed(&pool).await;
    let exp = expectation(&pool, user, Duration::days(7)).await;
    let data = lisek_db::files::expectation_user_data(&pool, exp).await.unwrap();
    let states = data.states.clone();
    let mut tasks = Vec::new();
    for _ in 0..6 {
        let pool = pool.clone();
        let states = states.clone();
        tasks.push(tokio::spawn(async move {
            lisek_db::files::fulfil(
                &pool,
                &lisek_db::files::Fulfil { expectation: exp, item_id: item, change: serde_json::json!({}), states: &states, collections: &[], playlists: &[], now: Utc::now() },
            )
            .await
            .unwrap()
        }));
    }
    let expiring = {
        let pool = pool.clone();
        tokio::spawn(async move { lisek_db::files::expire(&pool, Utc::now()).await.unwrap() })
    };
    let mut wins = 0;
    for t in tasks {
        wins += usize::from(t.await.unwrap());
    }
    let _ = expiring.await.unwrap();
    assert_eq!(wins, 1, "exactly one scan fulfils it");
    let (watched, favorite, position): (bool, bool, f64) = sqlx::query_as("SELECT watched, favorite, position_seconds FROM user_media_state WHERE user_id = $1 AND item_id = $2")
        .bind(user)
        .bind(item)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert!(watched && favorite && position == 600.0, "the users' data is back");
    let reuploaded: Option<chrono::DateTime<Utc>> = sqlx::query_scalar("SELECT reuploaded_at FROM media_items WHERE id = $1").bind(item).fetch_one(&pool).await.unwrap();
    assert!(reuploaded.is_some());
    drop_database(admin, pool, name).await;
}

#[tokio::test]
async fn the_window_ends_and_nothing_is_kept() {
    let Some((admin, pool, name)) = database().await else { return };
    let (user, item) = seed(&pool).await;
    let exp = expectation(&pool, user, Duration::days(7)).await;
    // A second before the end: still waiting; at the end: gone with its data.
    let just_before = Utc::now() + Duration::days(7) - Duration::seconds(5);
    assert!(lisek_db::files::expire(&pool, just_before).await.unwrap().is_empty());
    let expired = lisek_db::files::expire(&pool, Utc::now() + Duration::days(7) + Duration::seconds(1)).await.unwrap();
    assert_eq!(expired.len(), 1);
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM reupload_expectations").fetch_one(&pool).await.unwrap();
    assert_eq!(left, 0, "rows and users' data deleted");
    let late = lisek_db::files::fulfil(&pool, &lisek_db::files::Fulfil { expectation: exp, item_id: item, change: serde_json::json!({}), states: &[], collections: &[], playlists: &[], now: Utc::now() })
        .await
        .unwrap();
    assert!(!late, "never fulfilled after its window");
    // Extending moves the end, at most 30 days from now.
    let exp2 = expectation(&pool, user, Duration::days(1)).await;
    assert_eq!(lisek_db::files::extend(&pool, exp2, 100, Utc::now()).await.unwrap(), 1);
    let end: chrono::DateTime<Utc> = sqlx::query_scalar("SELECT expires_at FROM reupload_expectations WHERE id = $1").bind(exp2).fetch_one(&pool).await.unwrap();
    assert!(end <= Utc::now() + Duration::days(30) + Duration::seconds(5));
    assert_eq!(lisek_db::files::cancel(&pool, exp2).await.unwrap(), 1);
    drop_database(admin, pool, name).await;
}

#[tokio::test]
async fn missing_states_on_old_rows_and_relink() {
    let Some((admin, pool, name)) = database().await else { return };
    let (user, item) = seed(&pool).await;
    sqlx::query("INSERT INTO user_media_state (user_id, item_id, position_seconds, duration_seconds, watched, favorite) VALUES ($1, $2, 900, 6000, false, true)")
        .bind(user)
        .bind(item)
        .execute(&pool)
        .await
        .unwrap();
    // An older row reads as present (NULLs).
    let stored = lisek_db::files::stored_states(&pool, LIB.parse().unwrap()).await.unwrap();
    assert_eq!(stored[0].file_state, None);
    let now = Utc::now();
    lisek_db::files::apply_file_states(&pool, &[lisek_db::files::FileStateUpdate { id: item, state: Some("missing"), since: Some(now), checked: Some(now), reason: Some("not_found") }]).await.unwrap();
    assert_eq!(lisek_db::files::missing_count(&pool, now).await.unwrap(), 1);
    assert_eq!(lisek_db::files::snooze(&pool, &[item], now + Duration::days(7)).await.unwrap(), 1);
    assert_eq!(lisek_db::files::missing_count(&pool, now).await.unwrap(), 0, "snoozed");
    // The moved file was scanned as a new item of the same size: relink keeps the data.
    let moved = Uuid::new_v4();
    sqlx::query("INSERT INTO media_items (id, library_id, item_type, title, file_path, file_size, duration_seconds) VALUES ($1, $2, 'movie', 'Lis', '/lib/Inne/Lis.mkv', 4000, 6000.4)")
        .bind(moved)
        .bind(LIB.parse::<Uuid>().unwrap())
        .execute(&pool)
        .await
        .unwrap();
    let candidates = lisek_db::files::relink_candidates(&pool).await.unwrap();
    assert_eq!(candidates.len(), 1);
    assert!(lisek_db::files::relink(&pool, item, moved).await.unwrap());
    let (path, state): (String, Option<String>) = sqlx::query_as("SELECT file_path, file_state FROM media_items WHERE id = $1").bind(item).fetch_one(&pool).await.unwrap();
    assert_eq!((path.as_str(), state), ("/lib/Inne/Lis.mkv", None));
    let position: f64 = sqlx::query_scalar("SELECT position_seconds FROM user_media_state WHERE item_id = $1").bind(item).fetch_one(&pool).await.unwrap();
    assert_eq!(position, 900.0, "progress kept");
    assert!(!lisek_db::files::relink(&pool, item, moved).await.unwrap(), "the duplicate is gone");
    // Card flags: a re-uploaded item with no file state (NULL) reads, not fails.
    sqlx::query("UPDATE media_items SET reuploaded_at = now(), file_state = NULL WHERE id = $1").bind(item).execute(&pool).await.unwrap();
    let flags = lisek_db::files::flags(&pool, now - Duration::days(7)).await.unwrap();
    assert_eq!(flags.len(), 1);
    assert!(!flags[0].missing && flags[0].reuploaded_at.is_some());
    drop_database(admin, pool, name).await;
}

#[tokio::test]
async fn settings_are_clamped_and_old_rows_read_defaults() {
    let Some((admin, pool, name)) = database().await else { return };
    let s = lisek_db::files::settings(&pool).await.unwrap();
    assert_eq!((s.reupload_days, s.badge_days, s.check_schedule.as_str(), s.stable_seconds), (7, 7, "daily", 60));
    let wild = lisek_db::files::FileSettings { reupload_days: 99, check_schedule: "often".into(), temp_suffixes: vec![".PART".into(), "../x".into(), "".into()], ..s.clone() }.clean();
    assert_eq!((wild.reupload_days, wild.check_schedule.as_str(), wild.temp_suffixes.clone()), (30, "daily", vec![".part".to_string()]));
    lisek_db::files::save_settings(&pool, &wild).await.unwrap();
    assert_eq!(lisek_db::files::settings(&pool).await.unwrap(), wild);
    drop_database(admin, pool, name).await;
}
