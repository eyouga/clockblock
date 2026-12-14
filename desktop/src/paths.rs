//! Where the daemon keeps its files.
//!
//! macOS: `~/Library/Application Support/clockblock/`. Linux:
//! `$XDG_DATA_HOME/clockblock/` (or `~/.local/share/clockblock/`).
//! `CLOCKBLOCK_DIR` overrides both (tests, several instances).

use std::path::PathBuf;

pub fn data_dir() -> PathBuf {
    if let Some(d) = std::env::var_os("CLOCKBLOCK_DIR") {
        return PathBuf::from(d);
    }
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/tmp"));
    if cfg!(target_os = "macos") {
        home.join("Library/Application Support/clockblock")
    } else if let Some(x) = std::env::var_os("XDG_DATA_HOME") {
        PathBuf::from(x).join("clockblock")
    } else {
        home.join(".local/share/clockblock")
    }
}

pub fn socket() -> PathBuf {
    data_dir().join("clockblockd.sock")
}

pub fn database() -> PathBuf {
    data_dir().join("core.sqlite")
}

pub fn log_dir() -> PathBuf {
    data_dir().join("logs")
}
