//! A throwaway PostgreSQL for tests.
//!
//! One cluster per test binary, started from the `initdb` and `postgres` on
//! `PATH` (the dev shell has them) in a temporary directory, listening on a
//! Unix socket only; then a fresh database per test. A shell watches the
//! test process: when it exits, however it exits, the cluster stops and its
//! directory is removed.
//!
//! `CLOCKBLOCK_TEST_DATABASE_URL` points the tests at an existing server
//! instead (a CI service container). Its user needs `CREATEDB`; the test
//! databases (`cbtest_*`) are left behind there.

pub mod idp;

use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use clockblock_model::time::{FakeClock, UnixMillis};
use tokio_postgres::NoTls;

use crate::AppState;
use crate::config::Config;
use crate::db::{self, Pool};

struct Cluster {
    /// Connection settings for the maintenance database.
    admin: tokio_postgres::Config,
    /// Holds the watcher's stdin open while the tests run.
    _watcher: Option<Child>,
}

static CLUSTER: OnceLock<Result<Cluster, String>> = OnceLock::new();

fn cluster() -> &'static Cluster {
    match CLUSTER.get_or_init(start) {
        Ok(c) => c,
        Err(e) => panic!("no PostgreSQL for the tests: {e}"),
    }
}

const WATCHER: &str = r#"
postgres -D "$1/data" -k "$1" -c listen_addresses= -c fsync=off \
    -c synchronous_commit=off -c full_page_writes=off >"$1/log" 2>&1 &
pid=$!
read line
kill -INT "$pid"
wait "$pid"
rm -rf "$1"
"#;

fn start() -> Result<Cluster, String> {
    if let Ok(url) = std::env::var("CLOCKBLOCK_TEST_DATABASE_URL") {
        let admin = url
            .parse()
            .map_err(|e| format!("CLOCKBLOCK_TEST_DATABASE_URL: {e}"))?;
        return Ok(Cluster {
            admin,
            _watcher: None,
        });
    }
    // Short: the socket path must fit in about 100 bytes.
    let dir = std::env::temp_dir().join(format!("cbpg-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let out = Command::new("initdb")
        .arg("-D")
        .arg(dir.join("data"))
        .args(["-U", "postgres", "-A", "trust", "-E", "UTF8", "--locale=C"])
        .args(["--no-sync", "--no-instructions"])
        .output()
        .map_err(|e| {
            format!(
                "cannot run initdb ({e}): run the tests in the dev shell \
                 (`nix develop`), or set CLOCKBLOCK_TEST_DATABASE_URL"
            )
        })?;
    if !out.status.success() {
        return Err(format!(
            "initdb failed: {}",
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    let watcher = Command::new("sh")
        .args(["-c", WATCHER, "sh"])
        .arg(&dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("cannot start postgres: {e}"))?;
    wait_for_socket(&dir)?;
    let mut admin = tokio_postgres::Config::new();
    admin.host_path(&dir).user("postgres").dbname("postgres");
    Ok(Cluster {
        admin,
        _watcher: Some(watcher),
    })
}

fn wait_for_socket(dir: &Path) -> Result<(), String> {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !dir.join(".s.PGSQL.5432").exists() {
        if Instant::now() > deadline {
            return Err(format!(
                "postgres did not start, see {}",
                dir.join("log").display()
            ));
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    Ok(())
}

/// The socket shows up before the server takes connections: retry a while.
async fn connect_admin(config: &tokio_postgres::Config) -> tokio_postgres::Client {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        match config.connect(NoTls).await {
            Ok((client, connection)) => {
                tokio::spawn(connection);
                return client;
            }
            Err(e) if Instant::now() > deadline => panic!("cannot reach the test PostgreSQL: {e}"),
            Err(_) => tokio::time::sleep(Duration::from_millis(50)).await,
        }
    }
}

/// Settings for the maintenance database of the test PostgreSQL, once it
/// takes connections.
pub async fn admin() -> tokio_postgres::Config {
    connect_admin(&cluster().admin).await;
    cluster().admin.clone()
}

/// A new, empty database (no migrations).
pub async fn empty_database() -> Pool {
    let cluster = cluster();
    let name = format!("cbtest_{}", uuid::Uuid::new_v4().simple());
    connect_admin(&cluster.admin)
        .await
        .batch_execute(&format!("CREATE DATABASE {name}"))
        .await
        .expect("create a test database");
    let mut config = cluster.admin.clone();
    config.dbname(&name);
    db::pool(&config, 4).expect("test pool")
}

/// A new database with every migration applied.
pub async fn database() -> Pool {
    let pool = empty_database().await;
    db::migrate::migrate(&mut pool.get().await.expect("test connection"))
        .await
        .expect("migrate the test database");
    pool
}

/// When tests start: 2026-06-09 10:13:20 UTC.
pub const T0: UnixMillis = UnixMillis(1_781_000_000_000);

pub fn clock() -> Arc<FakeClock> {
    Arc::new(FakeClock::new(T0))
}

/// Server state on a migrated database, with a fake clock at [`T0`].
pub async fn state() -> (AppState, Arc<FakeClock>) {
    let clock = clock();
    (state_on(database().await, clock.clone()), clock)
}

/// Server state with the default settings.
pub fn state_on(pool: Pool, clock: Arc<FakeClock>) -> AppState {
    AppState::new(pool, clock, &Config::default()).expect("default settings")
}
