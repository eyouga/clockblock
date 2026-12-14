//! clockblock daemon: the core in standalone mode (ADR 0028).

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

use chrono::TimeZone;
use clap::Parser;
use clockblock_core::engine::{Engine, EngineConfig};
use clockblock_desktop::daemon::{self, MACOS_ESSENTIALS, Shared};
use clockblock_desktop::paths;
use clockblock_model::time::{Clock, SystemClock, UnixMillis};

#[derive(Parser)]
#[command(
    version,
    about = "clockblock daemon (local rules, usage and enforcement state)"
)]
struct Args {
    /// Socket path (default: in the data directory).
    #[arg(long)]
    socket: Option<PathBuf>,
    /// Database path (default: in the data directory).
    #[arg(long)]
    db: Option<PathBuf>,
}

fn local_offset(ms: UnixMillis) -> i32 {
    chrono::Local
        .timestamp_millis_opt(ms.0)
        .single()
        .map(|d| d.offset().local_minus_utc())
        .unwrap_or(0)
}

fn main() -> ExitCode {
    let args = Args::parse();
    let socket = args.socket.unwrap_or_else(paths::socket);
    let db = args.db.unwrap_or_else(paths::database);
    if let Some(dir) = db.parent() {
        if let Err(e) = std::fs::create_dir_all(dir) {
            eprintln!("clockblockd: cannot create {}: {e}", dir.display());
            return ExitCode::FAILURE;
        }
    }
    let essentials = if cfg!(target_os = "macos") {
        MACOS_ESSENTIALS.iter().map(|s| (*s).to_owned()).collect()
    } else {
        Vec::new()
    };
    let config = EngineConfig {
        essentials,
        ..EngineConfig::default()
    };
    let clock: Arc<dyn Clock> = Arc::new(SystemClock::new());
    let engine = match Engine::open_path(&db, clock, Box::new(local_offset), config) {
        Ok(e) => e,
        Err(e) => {
            eprintln!("clockblockd: cannot open {}: {e}", db.display());
            return ExitCode::FAILURE;
        }
    };
    let rt = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(e) => {
            eprintln!("clockblockd: {e}");
            return ExitCode::FAILURE;
        }
    };
    match rt.block_on(daemon::run(socket, Shared::new(engine))) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("clockblockd: {e}");
            ExitCode::FAILURE
        }
    }
}
