# 0008 — Configurable offline allowance

- Status: Accepted
- Date: 2026-11-06
- Related: [budgets.md](../budgets.md#4-offline-allowance)

## Context
A disconnected device cannot know other devices' usage. Strict sharing can
lock someone out of something important; generous allowances can be abused
(N offline devices ≈ N× budget).

## Decision
Option `offline_allowance`: `full` (default), `fraction(p)`, `fixed(d)`,
`lease_only`. Overuse discovered on reconnect is handled by [0009](0009-overuse-report-or-debt.md).
Monotonic time for offline accounting; skew detection on reconnect.

## Consequences
- Abuse possible with defaults; mitigated by debt and visibility.
