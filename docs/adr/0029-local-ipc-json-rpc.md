# 0029 — Local IPC: JSON-RPC 2.0 over a Unix socket

- Status: Proposed
- Date: 2026-12-14
- Resolves: [open-questions.md](../open-questions.md) Q7
- Related: [architecture.md §3](../architecture.md#3-local-ipc-desktop), [protocol.md §6](../protocol.md#6-local-ipc-desktop)

## Context
On desktop, the core daemon talks to the CLI, the platform helper (macOS
menu-bar app, later the KDE helper) and the browser extension through its
native-messaging host. The choice was JSON-RPC or gRPC.

## Decision
- **JSON-RPC 2.0**, one JSON object per line (newline-delimited), over a Unix
  socket. The macOS v0 socket is
  `~/Library/Application Support/clockblock/clockblockd.sock`, mode 0600.
  The location moves when the daemon becomes a system service.
- The first call is `ipc.hello` with `{min, max}` versions, the same pattern
  as the network handshake. The current version is `ipc 1.0`.
- The daemon can also send notifications (requests without an `id`) to
  connected clients, for example a new desired state for a helper.
- Out-of-process adapters (the macOS helper, the browser extension) are
  JSON-RPC clients. Inside the daemon, they are proxy implementations of the
  `ActivitySource` and `Enforcer` traits.

## Alternatives considered
- gRPC. It needs code generation and HTTP/2 in Swift, Kotlin and the
  extension's native host. That's heavy for a local socket with a handful of
  calls.

## Consequences
- Every client language can speak it with its standard JSON library.
- Message shapes are documented as JSON schemas in `proto/`, like the network
  protocol.
