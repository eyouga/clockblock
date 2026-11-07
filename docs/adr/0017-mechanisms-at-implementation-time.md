# 0017 — Enforcement mechanisms chosen per platform when implemented

- Status: Accepted
- Date: 2026-11-06
- Related: [platforms.md](../platforms.md), [AGENTS.md](../../AGENTS.md#3-choosing-implementation-details)

## Decision
The design fixes interface contracts and known constraints now. The concrete
mechanism for each platform is chosen at implementation time after a research
spike, recorded as a new ADR. [platforms.md](../platforms.md) lists candidates
only.

## Consequences
- Design stays stable; implementations can use what exists when built.
