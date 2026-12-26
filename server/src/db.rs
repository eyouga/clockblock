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
use tokio_postgres::error::SqlState;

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

/// An error with its causes: "database: error connecting to server" says
/// little without them.
pub fn whole(e: &dyn std::error::Error) -> String {
    let mut text = e.to_string();
    let mut cause = e.source();
    while let Some(c) = cause {
        if !text.contains(&c.to_string()) {
            text = format!("{text}: {c}");
        }
        cause = c.source();
    }
    text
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

/// How long `serve` waits for the database when it starts.
pub const START_PATIENCE: Duration = Duration::from_secs(15);

/// Waits until the database takes connections: it may start at the same time
/// as this server, or the network between them may not be up yet. What
/// waiting can't fix (a wrong password, no such database) fails at once.
pub async fn wait(pool: &Pool, patience: Duration) -> Result<(), DbError> {
    let start = tokio::time::Instant::now();
    let mut pause = Duration::from_millis(250);
    loop {
        let e = match pool.get().await {
            Ok(_) => return Ok(()),
            Err(e) => e,
        };
        if !may_pass(&e) || start.elapsed() + pause > patience {
            return Err(e.into());
        }
        tracing::warn!("{}: trying again", whole(&DbError::from(e)));
        tokio::time::sleep(pause).await;
        pause = (pause * 2).min(Duration::from_secs(2));
    }
}

fn may_pass(e: &deadpool_postgres::PoolError) -> bool {
    match e {
        deadpool_postgres::PoolError::Backend(e) => {
            e.code().is_none_or(|c| *c == SqlState::CANNOT_CONNECT_NOW)
        }
        deadpool_postgres::PoolError::Timeout(_) => true,
        _ => false,
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing;

    const SOON: Duration = Duration::from_secs(10);

    #[tokio::test]
    async fn starting_waits_for_the_database() {
        let admin = testing::admin().await;
        let [tokio_postgres::config::Host::Unix(real)] = admin.get_hosts() else {
            eprintln!("skipped: the test database is not on a Unix socket");
            return;
        };
        let dir = std::env::temp_dir().join(format!("cbwait-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let link = dir.join(".s.PGSQL.5432");
        let _ = std::fs::remove_file(&link);
        let mut config = tokio_postgres::Config::new();
        config.host_path(&dir).user("postgres").dbname("postgres");
        let pool = pool(&config, 1).unwrap();

        // Nobody there: gives up in time, and says why.
        let e = wait(&pool, Duration::from_millis(300)).await.unwrap_err();
        assert!(whole(&e).contains("No such file"), "{}", whole(&e));

        // It comes up while waiting.
        let (waited, ()) = tokio::join!(wait(&pool, SOON), async {
            tokio::time::sleep(Duration::from_millis(400)).await;
            std::os::unix::fs::symlink(real.join(".s.PGSQL.5432"), &link).unwrap();
        });
        waited.unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[tokio::test]
    async fn what_waiting_can_not_fix_fails_at_once() {
        let mut config = testing::admin().await;
        config.dbname("no_such_database");
        let start = tokio::time::Instant::now();
        let e = wait(&pool(&config, 1).unwrap(), SOON).await.unwrap_err();
        assert!(whole(&e).contains("no_such_database"), "{}", whole(&e));
        assert!(start.elapsed() < SOON / 2);
    }
}
