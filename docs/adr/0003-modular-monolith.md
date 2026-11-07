# 0003 — Server as a modular monolith

- Status: Accepted
- Date: 2026-11-06
- Related: [server.md](../server.md)

## Context
Auth, rules, budgets, ingest and sync are tightly coupled (auth affects data
access everywhere). Self-hosters prefer one container.

## Decision
One server binary with clear internal modules, each owning its tables and
exposing Rust interfaces. No cross-module table access.

## Alternatives considered
- Microservices — operational cost for self-hosters, premature.
- Unstructured monolith — hard to split later.

## Consequences
- Simple deployment. A module can be extracted later if needed.
