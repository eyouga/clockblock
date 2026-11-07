# 0025 — Adults consent to grants and can always leave

- Status: Accepted
- Date: 2026-11-07
- Related: [permissions.md](../permissions.md#5-consent-and-leaving-adults)

## Context
Mutual control between adults is a commitment device, but the same features
could support coercive control by a partner. Customisability is a goal; this
is the one place where safety beats it.

## Decision
Not configurable away:
- Grants over a self-managed user need that user's acceptance (also when
  increased).
- Every user can see all grants over them and their use.
- A self-managed user can always revoke grants over themselves or leave a
  circle. Effect after the circle's `revoke_cooldown` (default 48 h), capped by
  the instance `revoke_cooldown_max` (default 7 days). No approval or veto can
  block it.
- Other members are notified of departures.
- Only an admin can make an adult a managed account (default).

## Consequences
- Commitment strength is bounded by the cooldown, by design.
- Managed accounts are the only exception, and creating them is an admin
  power by default.
