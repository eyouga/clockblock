# 0037 — Server stack: axum, tokio-postgres, own migrations

- Status: Proposed
- Date: 2026-12-16
- Related: [server.md](../server.md), [0003](0003-modular-monolith.md), [0004](0004-storage.md), [versioning.md](../versioning.md), [roadmap.md M4](../roadmap.md#m4--sync-server)

## Context
M4 starts the sync server. AGENTS.md fixes Rust, PostgreSQL only and an
OpenAPI spec written first; libraries are chosen when work starts. Other
constraints: one binary for self-hosters (Docker, NixOS, Kubernetes); the
owner builds only through the Nix dev shell; `cargo test --workspace` must
pass there; the client core in the same workspace uses rusqlite.

## Decision
- Crate `server/` (`clockblock-server`), one binary: `serve [--migrate]`,
  `migrate`, `schema`.
- **HTTP** (and the `/sync/v1` WebSocket later): axum 0.8 on tokio, request
  logs through tower-http.
- **PostgreSQL**: tokio-postgres with a deadpool-postgres pool. Plain SQL in
  each module, which owns its tables. No ORM, no compile-time query checks:
  every query runs in a test against a real PostgreSQL instead.
- **Migrations**: our own runner. `server/migrations/NNNN_name.sql` files are
  compiled in and listed in order. Table `schema_migrations(version, name,
  checksum)`. Each migration runs in one transaction with its row, under an
  advisory lock. The server refuses a database with a migration it does not
  know (a newer server ran there), one whose SQL changed, or a gap.
  `serve` refuses pending migrations unless started with `--migrate`.
- **Configuration**: optional TOML file (`--config`, `CLOCKBLOCK_CONFIG`),
  then `CLOCKBLOCK_*` variables, which win. Unknown keys are refused. The
  database URL is never printed.
- **Logs**: `tracing` to stderr, filter in `CLOCKBLOCK_LOG` (default
  `info,tokio_postgres=warn`), colors only on a terminal.
- **Probes**: `/healthz` never touches the database; `/readyz` checks it
  answers within 2 s with this server's schema, with a generic reason.
- **Tests**: each test binary starts a throwaway PostgreSQL from the
  `initdb`/`postgres` on `PATH` (the dev shell has PostgreSQL 17), Unix
  socket only, and gives every test a fresh database. A shell watching the
  test process stops it and removes its directory on exit.
  `CLOCKBLOCK_TEST_DATABASE_URL` uses an existing server instead (CI).
  Without either, the tests fail and say why; they are never skipped.
- **API spec**: `proto/openapi.yaml`. A test calls every path and method in
  it and checks the status is one the spec lists.
- No TLS to PostgreSQL yet: it runs next to the server (same host, pod
  network or Unix socket). TLS becomes a setting when someone needs it.

## Alternatives considered
- sqlx: checked queries, migrations and test databases built in. But its
  SQLite driver sits in the lockfile even when unused, linking another
  `libsqlite3-sys` than the core's rusqlite, and Cargo refuses the
  workspace. Pinning rusqlite to sqlx's range would tie client upgrades to
  the server's. Its checked queries also need a database or a checked-in
  query cache to build.
- diesel or sea-orm: an ORM layer over a schema written by hand anyway
  (partitions, jsonb); more to learn for little gain.
- refinery for migrations: works with tokio-postgres, but refusing a newer
  database, checksums and the lock are about a hundred lines we control.
- actix-web: fine too; axum shares tower middleware and tokio's maintainers.
- testcontainers or downloaded PostgreSQL binaries: need Docker or a
  download during tests; the dev shell already has PostgreSQL.

## Consequences
- `cargo build` needs no database, anywhere.
- Queries are only checked by tests: each new query comes with one.
- Server tests need PostgreSQL binaries (the dev shell) or a test server.
- Open question Q8 (device token hashing) is decided with device tokens,
  in the next slice.
