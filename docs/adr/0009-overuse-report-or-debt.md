# 0009 — Overuse as report or debt, configurable

- Status: Accepted
- Date: 2026-11-06
- Related: [budgets.md](../budgets.md#5-overuse-report-or-debt)

## Decision
Per rule `overuse: report | debt` (default `debt`), with `debt_max_per_window`,
`debt_expiry`, forgiveness (audited). Bypass time can count as debt
(`bypass_counts_as_debt`, default false).

## Consequences
- Debt ledger in server and cached on clients.
- Explain output must show debt's effect on the budget.
