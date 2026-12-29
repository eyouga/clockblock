//! Forward-only migrations ([versioning.md](../../../docs/versioning.md),
//! [server.md §6](../../../docs/server.md#6-operations)).
//!
//! The SQL files in `server/migrations/` are compiled into the binary and
//! listed in [`MIGRATIONS`]. Each runs in its own transaction together with
//! its row in `schema_migrations`, so a failed migration leaves nothing
//! half done. The server refuses a database that has a migration it does not
//! know (a newer server ran there) or one whose text changed.

use sha2::{Digest, Sha256};
use tokio_postgres::Client;

use super::DbError;

pub struct Migration {
    pub version: i32,
    pub name: &'static str,
    pub sql: &'static str,
}

/// Every migration, oldest first. File `NNNN_name.sql` is version `NNNN`.
/// Never edit or remove one that was released: add a new one.
pub const MIGRATIONS: &[Migration] = &[
    Migration {
        version: 1,
        name: "instance",
        sql: include_str!("../../migrations/0001_instance.sql"),
    },
    Migration {
        version: 2,
        name: "audit",
        sql: include_str!("../../migrations/0002_audit.sql"),
    },
    Migration {
        version: 3,
        name: "directory",
        sql: include_str!("../../migrations/0003_directory.sql"),
    },
    Migration {
        version: 4,
        name: "auth",
        sql: include_str!("../../migrations/0004_auth.sql"),
    },
    Migration {
        version: 5,
        name: "personal_scope",
        sql: include_str!("../../migrations/0005_personal_scope.sql"),
    },
    Migration {
        version: 6,
        name: "web_sessions",
        sql: include_str!("../../migrations/0006_web_sessions.sql"),
    },
    Migration {
        version: 7,
        name: "usage",
        sql: include_str!("../../migrations/0007_usage.sql"),
    },
    Migration {
        version: 8,
        name: "history",
        sql: include_str!("../../migrations/0008_history.sql"),
    },
    Migration {
        version: 9,
        name: "hours",
        sql: include_str!("../../migrations/0009_hours.sql"),
    },
    Migration {
        version: 10,
        name: "away",
        sql: include_str!("../../migrations/0010_away.sql"),
    },
];

/// Held while migrating, so two servers (or a server and a migration job)
/// never interleave. "clockblk" in ASCII.
const LOCK_KEY: i64 = 0x636c_6f63_6b62_6c6b;

const CREATE_TABLE: &str = "CREATE TABLE IF NOT EXISTS schema_migrations (
    version integer PRIMARY KEY,
    name text NOT NULL,
    checksum bytea NOT NULL,
    applied_at timestamptz NOT NULL DEFAULT now()
)";

/// The database's schema compared with this server's migrations.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Status {
    /// Applied and known to this server.
    pub applied: Vec<i32>,
    /// Known, not applied yet.
    pub pending: Vec<i32>,
    /// Applied but unknown here: the database is newer than this server.
    pub unknown: Vec<i32>,
    /// Applied under another name or with other SQL than this server's.
    pub changed: Vec<i32>,
}

impl Status {
    pub fn is_current(&self) -> bool {
        self.pending.is_empty() && self.unknown.is_empty() && self.changed.is_empty()
    }

    /// Why this server must not run on, nor migrate, this database.
    pub fn blocker(&self) -> Option<String> {
        if let Some(v) = self.unknown.first() {
            return Some(format!(
                "the database is newer than this server (it has migration {v}): run a newer clockblock-server"
            ));
        }
        if let Some(v) = self.changed.first() {
            return Some(format!(
                "migration {v} in the database differs from this server's copy"
            ));
        }
        match (self.pending.first(), self.applied.last()) {
            (Some(p), Some(a)) if p < a => Some(format!(
                "migration {p} is missing from the database, which already has {a}"
            )),
            _ => None,
        }
    }
}

fn checksum(sql: &str) -> Vec<u8> {
    Sha256::digest(sql.as_bytes()).to_vec()
}

/// Compares `known` migrations with the `applied` rows
/// `(version, name, checksum)`.
fn compare(known: &[Migration], applied: &[(i32, String, Vec<u8>)]) -> Status {
    let mut s = Status::default();
    for m in known {
        match applied.iter().find(|(v, _, _)| *v == m.version) {
            None => s.pending.push(m.version),
            Some((_, name, sum)) if name != m.name || *sum != checksum(m.sql) => {
                s.changed.push(m.version);
            }
            Some(_) => s.applied.push(m.version),
        }
    }
    for (v, _, _) in applied {
        if !known.iter().any(|m| m.version == *v) {
            s.unknown.push(*v);
        }
    }
    s
}

async fn applied(client: &Client) -> Result<Vec<(i32, String, Vec<u8>)>, DbError> {
    let exists: bool = client
        .query_one("SELECT to_regclass('schema_migrations') IS NOT NULL", &[])
        .await?
        .get(0);
    if !exists {
        return Ok(Vec::new());
    }
    let rows = client
        .query(
            "SELECT version, name, checksum FROM schema_migrations ORDER BY version",
            &[],
        )
        .await?;
    Ok(rows
        .iter()
        .map(|r| (r.get(0), r.get(1), r.get(2)))
        .collect())
}

/// Reads the schema state. Changes nothing.
pub async fn status(client: &Client) -> Result<Status, DbError> {
    Ok(compare(MIGRATIONS, &applied(client).await?))
}

/// Applies the pending migrations; returns their versions.
pub async fn migrate(client: &mut Client) -> Result<Vec<i32>, DbError> {
    client
        .execute("SELECT pg_advisory_lock($1)", &[&LOCK_KEY])
        .await?;
    let result = migrate_locked(client).await;
    // The lock also ends with the session, should this fail.
    let unlocked = client
        .execute("SELECT pg_advisory_unlock($1)", &[&LOCK_KEY])
        .await;
    let done = result?;
    unlocked?;
    Ok(done)
}

async fn migrate_locked(client: &mut Client) -> Result<Vec<i32>, DbError> {
    client.batch_execute(CREATE_TABLE).await?;
    let status = status(client).await?;
    if let Some(why) = status.blocker() {
        return Err(DbError::Schema(why));
    }
    let mut done = Vec::new();
    for m in MIGRATIONS
        .iter()
        .filter(|m| status.pending.contains(&m.version))
    {
        let tx = client.transaction().await?;
        tx.batch_execute(m.sql)
            .await
            .map_err(|source| DbError::Migration {
                version: m.version,
                name: m.name,
                source,
            })?;
        tx.execute(
            "INSERT INTO schema_migrations (version, name, checksum) VALUES ($1, $2, $3)",
            &[&m.version, &m.name, &checksum(m.sql)],
        )
        .await?;
        tx.commit().await?;
        tracing::info!(version = m.version, name = m.name, "migration applied");
        done.push(m.version);
    }
    Ok(done)
}

/// What `serve` does before listening: refuse a schema it can't run on,
/// apply pending migrations if `migrate_now`, refuse them otherwise.
pub async fn prepare(pool: &super::Pool, migrate_now: bool) -> Result<Status, DbError> {
    let mut client = pool.get().await?;
    let status = status(&client).await?;
    if let Some(why) = status.blocker() {
        return Err(DbError::Schema(why));
    }
    if status.pending.is_empty() {
        return Ok(status);
    }
    if !migrate_now {
        return Err(DbError::Schema(format!(
            "{} database migration(s) pending: run `clockblock-server migrate`, or `serve --migrate`",
            status.pending.len()
        )));
    }
    migrate(&mut client).await?;
    self::status(&client).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing;

    fn row(m: &Migration) -> (i32, String, Vec<u8>) {
        (m.version, m.name.to_owned(), checksum(m.sql))
    }

    const A: Migration = Migration {
        version: 1,
        name: "a",
        sql: "CREATE TABLE a ()",
    };
    const B: Migration = Migration {
        version: 2,
        name: "b",
        sql: "CREATE TABLE b ()",
    };

    #[test]
    fn compare_sorts_every_case() {
        let s = compare(&[A, B], &[]);
        assert_eq!(s.pending, [1, 2]);
        assert!(s.blocker().is_none());

        let s = compare(&[A, B], &[row(&A)]);
        assert_eq!(
            (s.applied.as_slice(), s.pending.as_slice()),
            (&[1][..], &[2][..])
        );
        assert!(!s.is_current() && s.blocker().is_none());

        let s = compare(&[A], &[row(&A), row(&B)]);
        assert_eq!(s.unknown, [2]);
        assert!(s.blocker().unwrap().contains("newer than this server"));

        let edited = Migration {
            sql: "CREATE TABLE a (x int)",
            ..A
        };
        let s = compare(&[edited, B], &[row(&A), row(&B)]);
        assert_eq!(s.changed, [1]);
        assert!(s.blocker().is_some());

        let s = compare(&[A, B], &[row(&B)]);
        assert!(s.blocker().unwrap().contains("missing"));
    }

    #[test]
    fn every_file_is_listed_in_order() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/migrations");
        let mut files: Vec<String> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        files.sort();
        let listed: Vec<String> = MIGRATIONS
            .iter()
            .map(|m| format!("{:04}_{}.sql", m.version, m.name))
            .collect();
        assert_eq!(files, listed);
        assert!(MIGRATIONS.windows(2).all(|w| w[0].version < w[1].version));
        for m in MIGRATIONS {
            let on_disk = std::fs::read_to_string(format!("{dir}/{:04}_{}.sql", m.version, m.name));
            assert_eq!(on_disk.unwrap(), m.sql);
        }
    }

    #[tokio::test]
    async fn migrates_once_then_is_current() {
        let pool = testing::empty_database().await;
        let mut client = pool.get().await.unwrap();
        let all: Vec<i32> = MIGRATIONS.iter().map(|m| m.version).collect();
        assert_eq!(status(&client).await.unwrap().pending, all);

        assert_eq!(migrate(&mut client).await.unwrap(), all);
        let s = status(&client).await.unwrap();
        assert!(s.is_current());
        assert_eq!(s.applied, all);
        assert!(migrate(&mut client).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn serve_refuses_pending_unless_asked() {
        let pool = testing::empty_database().await;
        let err = prepare(&pool, false).await.unwrap_err();
        assert!(err.to_string().contains("pending"), "{err}");
        assert!(prepare(&pool, true).await.unwrap().is_current());
        assert!(prepare(&pool, false).await.unwrap().is_current());
    }

    #[tokio::test]
    async fn a_newer_or_edited_database_is_refused() {
        let pool = testing::database().await;
        let mut client = pool.get().await.unwrap();
        client
            .execute(
                "INSERT INTO schema_migrations (version, name, checksum) VALUES (9999, 'future', '')",
                &[],
            )
            .await
            .unwrap();
        assert_eq!(status(&client).await.unwrap().unknown, [9999]);
        assert!(matches!(
            migrate(&mut client).await,
            Err(DbError::Schema(_))
        ));
        assert!(matches!(
            prepare(&pool, true).await,
            Err(DbError::Schema(_))
        ));

        client
            .batch_execute(
                "DELETE FROM schema_migrations WHERE version = 9999;
                 UPDATE schema_migrations SET checksum = '\\x00' WHERE version = 1",
            )
            .await
            .unwrap();
        assert_eq!(status(&client).await.unwrap().changed, [1]);
        assert!(matches!(
            migrate(&mut client).await,
            Err(DbError::Schema(_))
        ));
    }

    #[tokio::test]
    async fn a_failed_migration_leaves_no_trace() {
        let pool = testing::empty_database().await;
        let mut client = pool.get().await.unwrap();
        // Occupy the name the first migration creates.
        client
            .batch_execute("CREATE TABLE instance ()")
            .await
            .unwrap();
        let err = migrate(&mut client).await.unwrap_err();
        assert!(
            matches!(err, DbError::Migration { version: 1, .. }),
            "{err}"
        );
        assert_eq!(status(&client).await.unwrap().pending[0], 1);
        // The lock was released: another session can take it at once.
        let other = pool.get().await.unwrap();
        let free: bool = other
            .query_one("SELECT pg_try_advisory_lock($1)", &[&LOCK_KEY])
            .await
            .unwrap()
            .get(0);
        assert!(free);
    }
}
