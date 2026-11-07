# 0021 — Budget checks read rollups, not raw events

- Status: Accepted
- Date: 2026-11-06
- Related: [server.md](../server.md#rollups)

## Decision
Ingest updates per-device counters and rollups transactionally. Budgets,
aggregates and leases read counters/rollups only. Raw events serve history,
explain and rebuilds.

## Consequences
- Fast budget checks regardless of history size.
- Rebuild job needed after retroactive recategorisation.
