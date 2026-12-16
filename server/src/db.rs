//! PostgreSQL: the connection pool and the schema
//! ([ADR 0004](../../docs/adr/0004-storage.md),
//! [ADR 0037](../../docs/adr/0037-server-stack.md)).
//!
//! Each module owns its tables and its queries; this module only hands out
//! connections and keeps the schema current ([`migrate`]).

pub mod migrate;

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use clockblock_model::time::UnixMillis;
pub use deadpool_postgres::Pool;
use deadpool_postgres::{Manager, Runtime};
use tokio_postgres::NoTls;

#[derive(Debug, thiserror::Error)]
pub enum DbError {
    #[error("database: {0}")]
    Postgres(#[from] tokio_postgres::Error),
    #[error("database: {0}")]
    Pool(#[from] deadpool_postgres::PoolError),
    #[error("database pool: {0}")]
    Build(#[from] deadpool_postgres::BuildError),
    #[error("migration {version} ({name}): {source}")]
    Migration {
        version: i32,
        name: &'static str,
        source: tokio_postgres::Error,
    },
    /// The schema is not one this server can run on or migrate.
    #[error("{0}")]
    Schema(String),
    /// A stored definition this server cannot read.
    #[error("stored data could not be read: {0}")]
    Corrupt(String),
}

/// How long a request waits for a connection, and for a new one to open.
const POOL_TIMEOUT: Duration = Duration::from_secs(10);

/// A pool of up to `max_size` connections. Connections open lazily: this
/// does not reach the database.
pub fn pool(config: &tokio_postgres::Config, max_size: usize) -> Result<Pool, DbError> {
    // TLS to the database is not supported yet: run Postgres next to the
    // server (same host, pod network or Unix socket).
    let manager = Manager::new(config.clone(), NoTls);
    Ok(Pool::builder(manager)
        .max_size(max_size)
        .runtime(Runtime::Tokio1)
        .wait_timeout(Some(POOL_TIMEOUT))
        .create_timeout(Some(POOL_TIMEOUT))
        .build()?)
}

/// A clock reading as a `timestamptz` parameter. Times written to the
/// database come from the injected clock, never from `now()`, so tests can
/// move time.
pub fn sql_time(t: UnixMillis) -> SystemTime {
    UNIX_EPOCH + Duration::from_millis(u64::try_from(t.0).unwrap_or(0))
}

/// A `timestamptz` column back as a clock reading.
pub fn from_sql_time(t: SystemTime) -> UnixMillis {
    UnixMillis(
        t.duration_since(UNIX_EPOCH)
            .map(|d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
            .unwrap_or(0),
    )
}
