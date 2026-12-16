//! Faza 41: database notices for the notification sockets (migration 0045).
//!
//! Opt-in: see `common/mod.rs`.

use std::time::Duration;

use lisek_db::live::{LiveEvent, listen};
use uuid::Uuid;

mod common;
use common::TestDb;

async fn next(listener: &mut lisek_db::live::Listener) -> LiveEvent {
    tokio::time::timeout(Duration::from_secs(5), listener.next()).await.expect("a notice in time").unwrap()
}

#[tokio::test]
async fn deleted_sessions_and_new_items_are_announced() {
    let Some(db) = TestDb::create().await else { return };
    let pool = &db.pool;
    let mut listener = listen(pool).await.unwrap();
    let user: Uuid = sqlx::query_scalar("INSERT INTO users (username, password_hash) VALUES ('ola', 'x') RETURNING id").fetch_one(pool).await.unwrap();
    sqlx::query("INSERT INTO sessions (user_id, token_hash, expires_at) VALUES ($1, 'h1', now() + interval '1 day'), ($1, 'h2', now() + interval '1 day')")
        .bind(user)
        .execute(pool)
        .await
        .unwrap();
    // Logout: one session goes, the account is named.
    sqlx::query("DELETE FROM sessions WHERE token_hash = 'h1'").execute(pool).await.unwrap();
    assert_eq!(next(&mut listener).await, LiveEvent::SessionGone(user));
    // New items: one notice for the whole insert, however many rows.
    let library: Uuid = sqlx::query_scalar("INSERT INTO libraries (name, library_type, root_paths) VALUES ('Filmy', 'movies', ARRAY['/f']) RETURNING id").fetch_one(pool).await.unwrap();
    sqlx::query("INSERT INTO media_items (library_id, item_type, title, file_path) SELECT $1, 'movie', 'Film ' || n, '/f/' || n || '.mkv' FROM generate_series(1, 50) n")
        .bind(library)
        .execute(pool)
        .await
        .unwrap();
    assert_eq!(next(&mut listener).await, LiveEvent::ItemsAdded);
    // A deleted account takes its sessions (cascade): announced too.
    sqlx::query("DELETE FROM users WHERE id = $1").bind(user).execute(pool).await.unwrap();
    assert_eq!(next(&mut listener).await, LiveEvent::SessionGone(user));
    assert!(tokio::time::timeout(Duration::from_millis(300), listener.next()).await.is_err(), "nothing more");
    // The listener holds a pool connection; closing the pool waits for it.
    drop(listener);
    db.drop().await;
}
