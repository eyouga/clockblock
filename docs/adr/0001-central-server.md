# 0001 — Central server instead of peer-to-peer sync

- Status: Accepted
- Amended by: 0022 (households → circles)
- Date: 2026-11-06
- Related: [architecture.md](../architecture.md), [0004](0004-storage.md)

## Context
Combined budgets across devices and multi-user management need a consistent
view of usage and rules. ActivityWatch's aw-sync is local-first,
peer-to-peer over a synced folder: no server, but slow propagation, complex
merge logic and no natural place for users, permissions or households.

## Decision
A central, self-hosted server is the source of truth for users, households,
devices, rules and aggregated usage, and stores raw events. Clients enforce
locally from cached state.

## Alternatives considered
- aw-sync P2P folder sync — no authority for budgets, poor multi-user story.
- Pure cloud SaaS — conflicts with self-hosting and privacy goals.

## Consequences
- Requires running a server (accepted; Docker/Helm/Nix packaging).
- Diverges from ActivityWatch's local-first philosophy ([0002](0002-own-project-from-activitywatch.md)).
- Clients must work offline ([0008](0008-configurable-offline-allowance.md)).
