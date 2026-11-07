# 0012 — Always-available, logged emergency bypass

- Status: Accepted
- Amended by: 0022 ("guardians" = holders of `receive_alerts`)
- Date: 2026-11-06
- Related: [budgets.md](../budgets.md#7-emergency-bypass)

## Context
Blocking must never prevent someone from reaching something in an emergency,
even though bypasses weaken enforcement.

## Decision
A bypass is always reachable, works offline, requires a typed reason, is
time-limited, logged, visible to the user and to guardians (push for managed
users by default). Optional friction, rate-limit alerts, and debt counting.
The enforcer never blocks the bypass path.

## Consequences
- Bypass misuse is visible rather than prevented.
