//! Native-messaging host for the browser extension: relays framed messages
//! (4-byte native-endian length + JSON) between the browser and the
//! daemon's line-delimited JSON-RPC socket. It decides nothing.

use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::process::ExitCode;
use std::thread;
use std::time::Duration;

use clockblock_desktop::paths;

/// Browsers refuse larger messages from a host.
const MAX_TO_BROWSER: usize = 1024 * 1024;

fn write_frame(out: &mut impl Write, msg: &[u8]) -> std::io::Result<()> {
    out.write_all(&(msg.len() as u32).to_ne_bytes())?;
    out.write_all(msg)?;
    out.flush()
}

fn connect() -> Option<UnixStream> {
    let path = paths::socket();
    for _ in 0..10 {
        if let Ok(s) = UnixStream::connect(&path) {
            return Some(s);
        }
        thread::sleep(Duration::from_millis(500));
    }
    None
}

fn main() -> ExitCode {
    let Some(sock) = connect() else {
        let msg = br#"{"jsonrpc":"2.0","method":"host.error","params":{"message":"clockblockd is not running"}}"#;
        let _ = write_frame(&mut std::io::stdout().lock(), msg);
        return ExitCode::FAILURE;
    };
    let mut to_daemon = match sock.try_clone() {
        Ok(s) => s,
        Err(_) => return ExitCode::FAILURE,
    };

    // Browser → daemon.
    thread::spawn(move || {
        let mut stdin = std::io::stdin().lock();
        loop {
            let mut len = [0u8; 4];
            if stdin.read_exact(&mut len).is_err() {
                break;
            }
            let n = u32::from_ne_bytes(len) as usize;
            let mut buf = vec![0u8; n];
            if stdin.read_exact(&mut buf).is_err() {
                break;
            }
            // JSON from the browser is compact: no raw newlines.
            buf.retain(|b| *b != b'\n' && *b != b'\r');
            buf.push(b'\n');
            if to_daemon.write_all(&buf).is_err() {
                break;
            }
        }
        // The browser closed the port: stop everything.
        std::process::exit(0);
    });

    // Daemon → browser.
    let mut stdout = std::io::stdout().lock();
    for line in BufReader::new(sock).lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() || line.len() > MAX_TO_BROWSER {
            continue;
        }
        if write_frame(&mut stdout, line.as_bytes()).is_err() {
            break;
        }
    }
    ExitCode::SUCCESS
}
