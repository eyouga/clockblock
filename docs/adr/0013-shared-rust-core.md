# 0013 — Shared Rust core with ports and adapters

- Status: Accepted
- Date: 2026-11-06
- Related: [client.md](../client.md)

## Context
Logic (rules, budgets, sync) must be identical on every platform; writing it
per platform multiplies bugs.

## Decision
- One Rust `core` with all client logic.
- Platform code implements four interfaces: `ActivitySource`, `Enforcer`,
  `Notifier`, `PushTransport`.
- Desktop: core runs as a system daemon; UIs talk over local IPC.
- Mobile: core embedded as a library via UniFFI (Kotlin/Swift).
- UIs are thin: they never decide.

## Alternatives considered
- Per-platform native implementations — duplication.
- Kotlin Multiplatform — weaker desktop/Linux daemon story, no aw-server-rust reuse.

## Consequences
- FFI layer to maintain; Rust toolchain for mobile builds.
