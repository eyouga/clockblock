# 0004 — PostgreSQL on the server, SQLite on clients

- Status: Accepted
- Date: 2026-11-06
- Related: [server.md](../server.md#2-storage-schema-logical), [client.md](../client.md)

## Context
Multi-user server with concurrent writers, time-partitioned events, and
relational data. Clients need an embedded store working offline.

## Decision
- Server: **PostgreSQL only**. Events partitioned by month; rollups and
  counters as tables; relational tables for the rest.
- Client: **SQLite** (as aw-server-rust).
- TimescaleDB not required.

## Alternatives considered
- SQLite on server for small installs — two backends to maintain; rejected.
- TimescaleDB required — extra dependency; native partitioning suffices.

## Consequences
- Self-hosters need Postgres (Helm/Nix can provision it).
