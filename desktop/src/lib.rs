//! Desktop shell around the core: paths, local IPC (JSON-RPC 2.0 over a
//! Unix socket, [ADR 0029](../../docs/adr/0029-local-ipc-json-rpc.md)) and
//! the daemon itself.

pub mod daemon;
pub mod ipc;
pub mod paths;
