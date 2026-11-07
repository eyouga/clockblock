# 0010 — Most-restrictive wins + prioritised exceptions

- Status: Accepted
- Amended by: 0022, 0024 (scopes are instance/circle/personal/device; exceptions applied per rule, rules.md §4)
- Date: 2026-11-06
- Related: [rules.md](../rules.md#4-precedence)

## Context
Rules from several scopes (global, group, household, user, device) apply at
once. Need predictable, safe results with a way to allow legitimate needs
(school app during a block).

## Decision
- Blocks/budgets/schedules/focus: most restrictive wins; all budgets must hold.
- Explicit `exception` rules are the only relaxation. Ordered by integer
  `priority` among exceptions only. An exception overrides only rules from
  scopes its author has permission over. Equal priority → more restrictive
  exception wins.
- Results are order-independent and explainable.

## Alternatives considered
- Ordered firewall rules only — tedious for non-technical users.
- Specificity (CSS-like) — a narrower rule could loosen a guardian's rule.

## Consequences
- Property tests for order independence.
- UI must show the winning rule and any exception.
