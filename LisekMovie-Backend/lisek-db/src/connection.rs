//! Connecting to PostgreSQL and running the embedded migrations.

use std::time::Duration;

use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use serde::Deserialize;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};

use crate::{DbError, PgPool};

/// How long we're willing to wait for a database to respond before giving
/// up — both during the wizard's "test connection" step and at normal
/// startup. Long enough for a slow local Postgres to wake up, short enough
/// that a wrong host doesn't leave the admin staring at a spinner forever.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);

/// Discrete connection fields, as collected by the First-Run Wizard form.
/// Kept separate from a raw connection-string type so the wizard never has
/// to build (or the frontend parse) a `postgres://` URL by hand.
#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
pub struct DatabaseConfig {
    pub host: String,
    pub port: u16,
    pub database: String,
    pub username: String,
    pub password: String,
}

impl DatabaseConfig {
    /// A `postgres://` URL suitable for persisting as `DATABASE_URL` in
    /// `.env`, so a later plain `connect()` can reconnect without needing
    /// the discrete fields again. Username/password are percent-encoded so
    /// special characters in either don't break the URL.
    pub fn to_connection_url(&self) -> String {
        let user = utf8_percent_encode(&self.username, NON_ALPHANUMERIC);
        let pass = utf8_percent_encode(&self.password, NON_ALPHANUMERIC);
        format!(
            "postgres://{user}:{pass}@{}:{}/{}",
            self.host, self.port, self.database
        )
    }

    fn to_connect_options(&self) -> PgConnectOptions {
        with_slow_log(
            PgConnectOptions::new()
                .host(&self.host)
                .port(self.port)
                .database(&self.database)
                .username(&self.username)
                .password(&self.password),
        )
    }
}

/// Connects using discrete fields — used by both the wizard's "test
/// connection" step and its final "finish" step.
pub async fn connect_with_config(config: &DatabaseConfig) -> Result<PgPool, DbError> {
    connect_with_timeout(pool_options().connect_with(config.to_connect_options())).await
}

/// Faza 41: the pool's size and how long a request waits for a free
/// connection, explicit instead of sqlx's defaults (10 connections, 30 s).
/// Streams never hold a connection (Faza 31), so connections serve short
/// queries; four per core, 10 to 32. `LISEK_DB_MAX_CONNECTIONS` (2-200) and
/// `LISEK_DB_ACQUIRE_TIMEOUT_SECS` (1-120) override them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PoolLimits {
    pub max_connections: u32,
    pub acquire_timeout: Duration,
}

impl PoolLimits {
    pub fn from_env() -> Self {
        let cores = std::thread::available_parallelism().map_or(2, |n| n.get()) as u32;
        let env = |name: &str| std::env::var(name).ok().and_then(|v| v.trim().parse::<u64>().ok());
        Self {
            max_connections: env("LISEK_DB_MAX_CONNECTIONS").map_or((cores * 4).clamp(10, 32), |v| v.clamp(2, 200) as u32),
            acquire_timeout: Duration::from_secs(env("LISEK_DB_ACQUIRE_TIMEOUT_SECS").map_or(10, |v| v.clamp(1, 120))),
        }
    }
}

static LIMITS: std::sync::OnceLock<PoolLimits> = std::sync::OnceLock::new();

/// The limits in effect (for the panel and the "pool exhausted" message).
pub fn pool_limits() -> PoolLimits {
    *LIMITS.get_or_init(PoolLimits::from_env)
}

fn pool_options() -> PgPoolOptions {
    let limits = pool_limits();
    PgPoolOptions::new()
        .max_connections(limits.max_connections)
        .acquire_timeout(limits.acquire_timeout)
}

/// Connects using a full `postgres://` URL — used at normal server startup,
/// once a connection has already been saved from a completed wizard run.
pub async fn connect(database_url: &str) -> Result<PgPool, DbError> {
    let options: PgConnectOptions = database_url
        .parse()
        .map_err(|err: sqlx::Error| DbError::ConnectionFailed(err.to_string()))?;
    connect_with_timeout(pool_options().connect_with(with_slow_log(options))).await
}

/// Faza 41: queries slower than `LISEK_DB_SLOW_MS` (default 1000; 100 for
/// a diagnosis) are logged as warnings with their SQL; every other
/// statement only at `trace`.
fn with_slow_log(options: PgConnectOptions) -> PgConnectOptions {
    use sqlx::ConnectOptions as _;
    let millis = std::env::var("LISEK_DB_SLOW_MS")
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok())
        .unwrap_or(1000)
        .max(1);
    options
        .log_statements(log::LevelFilter::Trace)
        .log_slow_statements(log::LevelFilter::Warn, Duration::from_millis(millis))
}

async fn connect_with_timeout<F>(connect_future: F) -> Result<PgPool, DbError>
where
    F: std::future::Future<Output = Result<PgPool, sqlx::Error>>,
{
    match tokio::time::timeout(CONNECT_TIMEOUT, connect_future).await {
        Ok(Ok(pool)) => Ok(pool),
        Ok(Err(err)) => Err(DbError::ConnectionFailed(err.to_string())),
        Err(_elapsed) => Err(DbError::ConnectionTimeout),
    }
}

/// Applies every migration in `migrations/` that hasn't already run.
/// Embedded at compile time — no filesystem access needed at runtime.
pub async fn run_migrations(pool: &PgPool) -> Result<(), DbError> {
    let migrator = sqlx::migrate!("./migrations");
    let healed = heal_line_ending_checksums(pool, &migrator).await?;
    if healed > 0 {
        tracing::info!(
            migrations = healed,
            "updated checksums of applied migrations whose files differ only in line endings"
        );
    }
    migrator
        .run(pool)
        .await
        .map_err(|err| DbError::MigrationFailed(err.to_string()))
}

/// Faza 42: applies the migrations up to and including `version` only. For
/// upgrade tests: a database left by an older server, filled with that
/// server's data, then migrated with `run_migrations`.
pub async fn run_migrations_to(pool: &PgPool, version: i64) -> Result<(), DbError> {
    sqlx::migrate!("./migrations")
        .run_to(version, pool)
        .await
        .map_err(|err| DbError::MigrationFailed(err.to_string()))
}

/// sqlx checksums a migration file byte for byte, so the same migration
/// checked out with CRLF (Windows `core.autocrlf`) and LF hashes
/// differently, and the server would refuse to start ("migration was
/// previously applied but has been modified"). For every applied migration
/// whose stored checksum matches the current file with the other line
/// ending, the stored checksum is updated. Any real content change still
/// fails as before.
async fn heal_line_ending_checksums(
    pool: &PgPool,
    migrator: &sqlx::migrate::Migrator,
) -> Result<u64, DbError> {
    let table_exists: bool =
        sqlx::query_scalar("SELECT to_regclass('_sqlx_migrations') IS NOT NULL")
            .fetch_one(pool)
            .await?;
    if !table_exists {
        return Ok(0);
    }
    let applied: Vec<(i64, Vec<u8>)> =
        sqlx::query_as("SELECT version, checksum FROM _sqlx_migrations")
            .fetch_all(pool)
            .await?;

    let mut healed = 0;
    for migration in migrator.iter() {
        let Some((_, stored)) = applied.iter().find(|(v, _)| *v == migration.version) else {
            continue;
        };
        if stored.as_slice() == &*migration.checksum {
            continue;
        }
        let lf = migration.sql.as_str().replace("\r\n", "\n");
        let crlf = lf.replace('\n', "\r\n");
        if [lf, crlf].into_iter().any(|sql| sql_checksum(migration, sql) == *stored) {
            sqlx::query("UPDATE _sqlx_migrations SET checksum = $1 WHERE version = $2")
                .bind(&*migration.checksum)
                .bind(migration.version)
                .execute(pool)
                .await?;
            healed += 1;
        }
    }
    Ok(healed)
}

/// The checksum sqlx would store for `migration` if its file contained `sql`.
fn sql_checksum(migration: &sqlx::migrate::Migration, sql: String) -> Vec<u8> {
    use sqlx::SqlSafeStr;
    sqlx::migrate::Migration::new(
        migration.version,
        migration.description.clone(),
        migration.migration_type,
        sqlx::AssertSqlSafe(sql).into_sql_str(),
        migration.no_tx,
    )
    .checksum
    .into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn connection_url_percent_encodes_credentials() {
        let config = DatabaseConfig {
            host: "localhost".to_string(),
            port: 5432,
            database: "lisekmovie".to_string(),
            username: "lisek movie".to_string(),
            password: "p@ss/word".to_string(),
        };
        let url = config.to_connection_url();
        assert_eq!(
            url,
            "postgres://lisek%20movie:p%40ss%2Fword@localhost:5432/lisekmovie"
        );
    }

    #[tokio::test]
    async fn connecting_to_an_unreachable_host_times_out_or_fails_cleanly() {
        let config = DatabaseConfig {
            host: "127.0.0.1".to_string(),
            port: 1, // nothing listens here
            database: "lisekmovie".to_string(),
            username: "lisekmovie".to_string(),
            password: "wrong".to_string(),
        };
        let result = connect_with_config(&config).await;
        assert!(matches!(
            result,
            Err(DbError::ConnectionFailed(_)) | Err(DbError::ConnectionTimeout)
        ));
    }
}
