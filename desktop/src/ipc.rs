//! JSON-RPC 2.0 messages, one JSON object per line
//! ([ADR 0029](../../docs/adr/0029-local-ipc-json-rpc.md)).

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::Duration;

use serde_json::{Value, json};

/// IPC protocol version this build speaks.
pub const IPC_VERSION: &str = "1.0";

pub mod codes {
    pub const PARSE_ERROR: i64 = -32700;
    pub const INVALID_REQUEST: i64 = -32600;
    pub const METHOD_NOT_FOUND: i64 = -32601;
    pub const INVALID_PARAMS: i64 = -32602;
    pub const INTERNAL: i64 = -32603;
    /// The request was understood but refused (bad bundle, short reason…).
    pub const REFUSED: i64 = 1;
    pub const NOT_FOUND: i64 = 2;
    pub const VERSION: i64 = 3;
}

#[derive(Debug, Clone, serde::Deserialize)]
pub struct Request {
    #[serde(default)]
    pub id: Option<Value>,
    pub method: String,
    #[serde(default)]
    pub params: Value,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RpcError {
    pub code: i64,
    pub message: String,
}

impl RpcError {
    pub fn new(code: i64, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

impl std::fmt::Display for RpcError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for RpcError {}

pub fn response(id: Value, result: Result<Value, RpcError>) -> Value {
    match result {
        Ok(r) => json!({ "jsonrpc": "2.0", "id": id, "result": r }),
        Err(e) => {
            json!({ "jsonrpc": "2.0", "id": id, "error": { "code": e.code, "message": e.message } })
        }
    }
}

pub fn notification(method: &str, params: Value) -> Value {
    json!({ "jsonrpc": "2.0", "method": method, "params": params })
}

/// Whether a client's `[min, max]` range includes our version.
pub fn version_ok(min: &str, max: &str) -> bool {
    let parse = |s: &str| -> Option<(u32, u32)> {
        let (a, b) = s.split_once('.')?;
        Some((a.parse().ok()?, b.parse().ok()?))
    };
    match (parse(min), parse(max), parse(IPC_VERSION)) {
        (Some(lo), Some(hi), Some(v)) => lo <= v && v <= hi,
        _ => false,
    }
}

/// Blocking client for short-lived tools (the CLI).
pub struct Client {
    reader: BufReader<UnixStream>,
    writer: UnixStream,
    next_id: u64,
}

impl Client {
    pub fn connect(path: &Path, who: &str) -> std::io::Result<Self> {
        let stream = UnixStream::connect(path)?;
        stream.set_read_timeout(Some(Duration::from_secs(30)))?;
        let mut c = Client {
            reader: BufReader::new(stream.try_clone()?),
            writer: stream,
            next_id: 1,
        };
        c.call(
            "ipc.hello",
            json!({ "min": IPC_VERSION, "max": IPC_VERSION, "client": who }),
        )
        .map_err(|e| std::io::Error::other(e.to_string()))?;
        Ok(c)
    }

    pub fn call(&mut self, method: &str, params: Value) -> Result<Value, RpcError> {
        let id = self.next_id;
        self.next_id += 1;
        let msg = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
        let io =
            |e: std::io::Error| RpcError::new(codes::INTERNAL, format!("daemon connection: {e}"));
        writeln!(self.writer, "{msg}").map_err(io)?;
        loop {
            let mut line = String::new();
            if self.reader.read_line(&mut line).map_err(io)? == 0 {
                return Err(RpcError::new(
                    codes::INTERNAL,
                    "daemon closed the connection",
                ));
            }
            let v: Value = serde_json::from_str(&line)
                .map_err(|e| RpcError::new(codes::PARSE_ERROR, e.to_string()))?;
            if v.get("id") != Some(&json!(id)) {
                continue; // a notification
            }
            if let Some(err) = v.get("error") {
                return Err(RpcError::new(
                    err["code"].as_i64().unwrap_or(codes::INTERNAL),
                    err["message"].as_str().unwrap_or("error"),
                ));
            }
            return Ok(v.get("result").cloned().unwrap_or(Value::Null));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions() {
        assert!(version_ok("1.0", "1.0"));
        assert!(version_ok("0.9", "1.5"));
        assert!(!version_ok("1.1", "2.0"));
        assert!(!version_ok("x", "1.0"));
    }
}
