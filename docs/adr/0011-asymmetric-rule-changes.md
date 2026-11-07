# 0011 — Tighten immediately, loosen with delay

- Status: Superseded by [0023](0023-change-requests-and-policies.md)
- Date: 2026-11-06
- Related: [rules.md](../rules.md#6-change-requests)

## Decision
Changes classified by effect. Tightening applies immediately; loosening
becomes a pending change effective after `loosen_delay` (default 24 h for
self-managed users, 0 for guardian changes to managed users; configurable).
Changing the delay is itself a loosening when it shortens it.

## Consequences
- Pending change queue in server and UI.
- Import and git mode go through the same classification.
