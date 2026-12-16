//! `clockblock-server`: run the sync server or manage its database.

use std::error::Error;
use std::io::IsTerminal;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use clockblock_server::config::Config;
use clockblock_server::db::{self, migrate};
use clockblock_server::{AppState, ops};
use tokio::net::TcpListener;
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
}

fn main() -> ExitCode {
    // Logs on stderr (stdout is for `schema`), colored only on a terminal:
    // journald and container logs get plain text.
    let filter =
        EnvFilter::try_from_env("CLOCKBLOCK_LOG").unwrap_or_else(|_| EnvFilter::new("info"));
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
            tracing::error!("{e}");
            ExitCode::FAILURE
        }
    }
}

async fn run(command: Cmd, config: Config) -> Result<ExitCode, Box<dyn Error>> {
    let pool = db::pool(&config.postgres()?, config.database.max_connections)?;
    match command {
        Cmd::Serve { migrate } => {
            migrate::prepare(&pool, migrate).await?;
            let instance = ops::instance_id(&*pool.get().await?).await?;
            let listener = TcpListener::bind(config.listen).await?;
            tracing::info!(
                %instance,
                listen = %config.listen,
                version = env!("CARGO_PKG_VERSION"),
                "clockblock-server ready"
            );
            clockblock_server::serve(listener, AppState { pool }, shutdown_signal()).await?;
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
