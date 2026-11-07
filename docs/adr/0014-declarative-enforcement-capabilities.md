# 0014 — Declarative enforcement and capability reporting

- Status: Accepted
- Date: 2026-11-06
- Related: [client.md](../client.md#4-adapter-interfaces)

## Decision
- Core sends the `Enforcer` a versioned `DesiredState`; the adapter reconciles
  idempotently and reports what it could not apply.
- Every adapter declares capabilities; core forwards them in the handshake;
  server computes per-device enforceability of each rule.

## Consequences
- Restart-safe enforcement (reapply last state).
- Users and guardians see gaps instead of silent failures.
