# Roadmap

Each milestone ends with docs updated and ADRs for decisions taken.

## M0 — Foundations
- Repo layout, CI (fmt, clippy, tests), license decision ([open-questions.md](open-questions.md)).
- `proto/`: OpenAPI skeleton, message JSON schemas, version constants.
- Injectable clock, fake adapters crate.

## M1 — Server core
- `auth`: OIDC login (web), admin claim, JIT users.
- `directory`: users, circles, memberships, grants, incoming caps, effective
  permissions, devices, enrollment codes, device tokens.
- `rules`: categories, matchers, budgets, schedules, ownership, precedence
  engine, explain.
- `changes`: change requests with `immediate`, `delayed`, `approval(k=1)`.
- `budgets`: counters, rollups, leases, debt ledger.
- `sync`: WebSocket, handshake, ruleset/aggregates/leases.
- `audit`, `ops` (migrations, metrics).
- Postgres migrations, partitioned events.
- Docker image + NixOS module (dev).

## M2 — Core + Linux client
- `core`: SQLite store, sync, evaluation loop, offline allowance, bypass.
- Daemon + per-session helper + `clockblockctl`.
- Linux KDE/Wayland adapters (spike + ADR first).
- Dogfooding on the maintainer's NixOS desktop.

## M3 — Browser extension
- Source + domain enforcer + native messaging.

## M4 — Android
- UniFFI bindings, foreground service, adapters (spike + ADR), UnifiedPush.
- F-Droid build.

## M5 — Web UI
- Rule editor with templates and presets, circles with presets, grants and
  "why can X do this" view, devices, explain, enforceability, pending
  changes and approvals, audit, history.
- (A minimal admin/debug UI exists earlier for development.)

## M6 — macOS
- Daemon + agent, adapters (spike + ADR), notarised package.

## M7 — Hardening and 1.0
- Back-channel logout + re-validation, token rotation, GDPR export/erase,
  Helm chart, compatibility CI matrix, docs for self-hosters.

## Later
- iOS prototype (entitlement + threshold reporting) → iOS client + APNs relay.
- Windows.
- Android Device Admin/Owner hardening.
- DNS backstop adapter.
- OIDC group → circle/grant mapping.
- Votes and vetoes (`approval` with k > 1, `delayed_unless_vetoed`).
- `limit_count` rules.
