//! `clockblock-server`: run the sync server, manage its database, and the
//! operator's commands (accounts, enrollment codes, devices, audit log;
//! ADR 0038).

use std::error::Error;
use std::io::IsTerminal;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

use clap::{Parser, Subcommand};
use clockblock_model::localtime::{LocalDateTime, iso_date};
use clockblock_model::time::{Clock, SystemClock, UnixMillis};
use clockblock_model::{duration_text, ids::UserId};
use clockblock_server::audit::{self, Actor};
use clockblock_server::check::{self, Level};
use clockblock_server::config::Config;
use clockblock_server::db::{self, Pool, migrate};
use clockblock_server::{AppState, directory, ops};
use tokio::net::TcpListener;
use tokio_postgres::Client;
use tracing_subscriber::EnvFilter;

#[derive(Parser)]
#[command(version, about = "clockblock sync server")]
struct Args {
    /// Configuration file (TOML). Without one, settings come from the
    /// CLOCKBLOCK_* environment variables alone; those win over the file.
    #[arg(long, global = true, env = "CLOCKBLOCK_CONFIG")]
    config: Option<PathBuf>,
    #[command(subcommand)]
    command: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Run the server.
    Serve {
        /// Apply pending database migrations first. Without it the server
        /// refuses to start while any are pending.
        #[arg(long)]
        migrate: bool,
    },
    /// Apply pending database migrations, then exit.
    Migrate,
    /// Show the database schema state; exit status 1 unless it is current.
    Schema,
    /// Check the settings, the database and the identity provider; exit
    /// status 1 if something is broken. Changes nothing.
    Check,
    /// Accounts.
    #[command(subcommand)]
    User(UserCmd),
    /// Devices and enrollment codes.
    #[command(subcommand)]
    Device(DeviceCmd),
    /// Show the latest audit log entries, newest first.
    Audit {
        #[arg(long, default_value_t = 20)]
        limit: i64,
    },
}

#[derive(Subcommand)]
enum UserCmd {
    /// Create an account without an identity-provider login (yours, while
    /// there is none; a link code adds the login later).
    Add {
        /// Display name.
        name: String,
    },
    /// List accounts.
    List,
    /// Shut an account: signed out at once, can't sign in, devices refused.
    /// Nothing is deleted.
    Disable {
        /// User id, or name if only one user has it.
        user: String,
    },
    /// Open a disabled account again.
    Enable {
        /// User id, or name if only one user has it.
        user: String,
    },
}

#[derive(Subcommand)]
enum DeviceCmd {
    /// Issue a single-use code that enrolls one device for USER.
    Code {
        /// User id, or name if only one user has it.
        user: String,
        /// How long the code stays valid, 1m to 24h.
        #[arg(long, default_value = "15m")]
        ttl: String,
    },
    /// List devices.
    List {
        /// Only this user's (id or name).
        #[arg(long)]
        user: Option<String>,
    },
    /// Unenroll a device and revoke its token.
    Revoke {
        /// Device id, or name if only one device has it.
        device: String,
    },
}

fn main() -> ExitCode {
    // Logs on stderr (stdout is for command output), colored only on a
    // terminal: journald and container logs get plain text. PostgreSQL's
    // notices ("already exists, skipping") stay out unless asked for.
    let filter = EnvFilter::try_from_env("CLOCKBLOCK_LOG")
        .unwrap_or_else(|_| EnvFilter::new("info,tokio_postgres=warn"));
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr)
        .with_ansi(std::io::stderr().is_terminal())
        .init();
    let args = Args::parse();
    let config = match Config::load(args.config.as_deref()) {
        Ok(c) => c,
        Err(e) => {
            tracing::error!("configuration: {e}");
            return ExitCode::FAILURE;
        }
    };
    let runtime = match tokio::runtime::Runtime::new() {
        Ok(r) => r,
        Err(e) => {
            tracing::error!("cannot start the runtime: {e}");
            return ExitCode::FAILURE;
        }
    };
    match runtime.block_on(run(args.command, config)) {
        Ok(code) => code,
        Err(e) => {
            tracing::error!("{}", db::whole(&*e));
            ExitCode::FAILURE
        }
    }
}

async fn run(command: Cmd, config: Config) -> Result<ExitCode, Box<dyn Error>> {
    let pool = db::pool(&config.postgres()?, config.database.max_connections)?;
    let clock: Arc<dyn Clock> = Arc::new(SystemClock::new());
    match command {
        Cmd::Serve { migrate } => {
            let state = AppState::new(pool.clone(), clock, &config)?;
            db::wait(&pool, db::START_PATIENCE).await?;
            migrate::prepare(&pool, migrate).await?;
            let instance = ops::instance_id(&*pool.get().await?).await?;
            let listener = TcpListener::bind(config.listen).await?;
            tracing::info!(
                %instance,
                listen = %config.listen,
                version = env!("CARGO_PKG_VERSION"),
                "clockblock-server ready"
            );
            check::settings(&config)
                .iter()
                .for_each(check::Finding::log);
            if let Some(provider) = state.oidc.clone() {
                // Aside: devices don't need the provider, so nor does starting.
                let now = state.clock.now().wall;
                tokio::spawn(async move {
                    let found = check::provider(&provider, now).await;
                    found.iter().for_each(check::Finding::log);
                });
            }
            tokio::spawn(clockblock_server::keep_house(state.clone()));
            clockblock_server::serve(listener, state, shutdown_signal()).await?;
            tracing::info!("stopped");
            Ok(ExitCode::SUCCESS)
        }
        Cmd::Migrate => {
            let done = migrate::migrate(&mut *pool.get().await?).await?;
            if done.is_empty() {
                tracing::info!("nothing to migrate");
            }
            Ok(ExitCode::SUCCESS)
        }
        Cmd::Schema => {
            let s = migrate::status(&*pool.get().await?).await?;
            let list = |v: &[i32]| {
                if v.is_empty() {
                    "none".to_owned()
                } else {
                    v.iter().map(i32::to_string).collect::<Vec<_>>().join(", ")
                }
            };
            println!("applied: {}", list(&s.applied));
            println!("pending: {}", list(&s.pending));
            println!("unknown: {}", list(&s.unknown));
            println!("changed: {}", list(&s.changed));
            if let Some(why) = s.blocker() {
                println!("{why}");
            }
            Ok(if s.is_current() {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            })
        }
        Cmd::Check => {
            let mut found = check::settings(&config);
            found.push(check::database(&pool).await);
            let state = AppState::new(pool, clock, &config)?;
            if let Some(provider) = &state.oidc {
                found.extend(check::provider(provider, state.clock.now().wall).await);
            }
            for f in &found {
                let level = match f.level {
                    Level::Ok => "ok     ",
                    Level::Warning => "warning",
                    Level::Broken => "BROKEN ",
                };
                println!("{level}  {}: {}", f.about, f.message);
            }
            Ok(if found.iter().any(|f| f.level == Level::Broken) {
                ExitCode::FAILURE
            } else {
                ExitCode::SUCCESS
            })
        }
        Cmd::User(cmd) => {
            migrate::prepare(&pool, false).await?;
            user_command(&pool, clock.now().wall, cmd).await?;
            Ok(ExitCode::SUCCESS)
        }
        Cmd::Device(cmd) => {
            migrate::prepare(&pool, false).await?;
            device_command(&pool, clock.now().wall, cmd).await?;
            Ok(ExitCode::SUCCESS)
        }
        Cmd::Audit { limit } => {
            migrate::prepare(&pool, false).await?;
            let entries = audit::latest(&**pool.get().await?, limit).await?;
            let rows = entries
                .iter()
                .map(|e| {
                    vec![
                        when(e.at),
                        actor(e.actor),
                        e.action.clone(),
                        match e.object_id {
                            Some(id) => format!("{} {id}", e.object_kind),
                            None => e.object_kind.clone(),
                        },
                        e.details.to_string(),
                    ]
                })
                .collect();
            table(&["AT", "ACTOR", "ACTION", "OBJECT", "DETAILS"], rows);
            Ok(ExitCode::SUCCESS)
        }
    }
}

async fn user_command(pool: &Pool, now: UnixMillis, cmd: UserCmd) -> Result<(), Box<dyn Error>> {
    let mut db = pool.get().await?;
    match cmd {
        UserCmd::Add { name } => {
            let user = directory::create_user(&mut db, now, Actor::Operator, &name).await?;
            println!("Created {} ({})", user.display_name, user.id.0);
            println!(
                "Enroll a device: clockblock-server device code {:?}",
                user.display_name
            );
        }
        UserCmd::List => {
            let rows = directory::users(&**db)
                .await?
                .into_iter()
                .map(|u| {
                    vec![
                        u.id.0.to_string(),
                        u.display_name,
                        u.status,
                        if u.has_login { "yes" } else { "no" }.into(),
                        if u.is_admin { "yes" } else { "no" }.into(),
                        when(u.created_at),
                    ]
                })
                .collect();
            table(&["ID", "NAME", "STATUS", "LOGIN", "ADMIN", "CREATED"], rows);
        }
        UserCmd::Disable { user } => enable(&mut db, now, &user, false).await?,
        UserCmd::Enable { user } => enable(&mut db, now, &user, true).await?,
    }
    Ok(())
}

async fn enable(
    db: &mut Client,
    now: UnixMillis,
    user: &str,
    enabled: bool,
) -> Result<(), Box<dyn Error>> {
    let user = directory::find_user(db, user).await?;
    let changed = directory::set_user_enabled(db, now, Actor::Operator, user.id, enabled).await?;
    let state = if enabled { "enabled" } else { "disabled" };
    let already = if changed { "now" } else { "already" };
    println!("{} ({}) is {already} {state}", user.display_name, user.id.0);
    Ok(())
}

async fn device_command(
    pool: &Pool,
    now: UnixMillis,
    cmd: DeviceCmd,
) -> Result<(), Box<dyn Error>> {
    let mut db = pool.get().await?;
    match cmd {
        DeviceCmd::Code { user, ttl } => {
            let ttl = duration_text::parse(&ttl).map_err(|e| format!("--ttl: {e}"))?;
            let user = directory::find_user(&**db, &user).await?;
            let code = directory::issue_code(&mut db, now, Actor::Operator, user.id, ttl).await?;
            println!("Enrollment code for {}: {}", user.display_name, code.code);
            println!(
                "Single use, valid until {} ({}).",
                when(code.expires_at),
                duration_text::format(ttl)
            );
        }
        DeviceCmd::List { user } => {
            let user: Option<UserId> = match user {
                Some(key) => Some(directory::find_user(&**db, &key).await?.id),
                None => None,
            };
            let rows = directory::devices(&**db, user)
                .await?
                .into_iter()
                .map(|d| {
                    vec![
                        d.id.0.to_string(),
                        d.user_name,
                        d.name,
                        d.platform,
                        d.status,
                        when(d.created_at),
                        d.last_seen_at.map_or_else(|| "never".into(), when),
                    ]
                })
                .collect();
            table(
                &[
                    "ID",
                    "USER",
                    "NAME",
                    "PLATFORM",
                    "STATUS",
                    "ENROLLED",
                    "LAST SEEN",
                ],
                rows,
            );
        }
        DeviceCmd::Revoke { device } => {
            let device = directory::find_device(&**db, &device).await?;
            if directory::revoke_device(&mut db, now, Actor::Operator, device.id).await? {
                println!(
                    "Revoked {} ({}) of {}",
                    device.name, device.id.0, device.user_name
                );
            } else {
                println!("{} was already revoked", device.name);
            }
        }
    }
    Ok(())
}

/// `2026-12-16 11:45 UTC`.
fn when(t: UnixMillis) -> String {
    let t = LocalDateTime::from_unix_millis(t.0, 0);
    format!(
        "{} {:02}:{:02} UTC",
        iso_date(t.day),
        t.secs / 3600,
        t.secs / 60 % 60
    )
}

fn actor(a: Actor) -> String {
    match a {
        Actor::Operator => "operator".into(),
        Actor::System => "system".into(),
        Actor::User(u) => format!("user {}", u.0),
        Actor::Device { device, .. } => format!("device {}", device.0),
    }
}

/// Columns padded to their widest cell.
fn table(headers: &[&str], rows: Vec<Vec<String>>) {
    if rows.is_empty() {
        println!("(none)");
        return;
    }
    let mut widths: Vec<usize> = headers.iter().map(|h| h.chars().count()).collect();
    for row in &rows {
        for (w, cell) in widths.iter_mut().zip(row) {
            *w = (*w).max(cell.chars().count());
        }
    }
    let line = |cells: Vec<String>| {
        let padded: Vec<String> = cells
            .iter()
            .zip(&widths)
            .map(|(c, w)| format!("{c:<w$}"))
            .collect();
        println!("{}", padded.join("  ").trim_end());
    };
    line(headers.iter().map(|h| (*h).to_owned()).collect());
    for row in rows {
        line(row);
    }
}

/// Ctrl-C, or SIGTERM from systemd or Kubernetes.
async fn shutdown_signal() {
    let interrupt = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut s) => {
                s.recv().await;
            }
            Err(_) => std::future::pending::<()>().await,
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! {
        () = interrupt => {}
        () = terminate => {}
    }
    tracing::info!("shutting down");
}
