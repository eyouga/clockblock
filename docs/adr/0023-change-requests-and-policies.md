# 0023 — Every change is a change request with a policy

- Status: Accepted
- Date: 2026-11-07
- Supersedes: [0011](0011-asymmetric-rule-changes.md)
- Related: [rules.md](../rules.md#6-change-requests)

## Context
ADR 0011 made tightening immediate and loosening delayed. Circles add more
needs: approvals by peers, more-time requests, later votes and vetoes.
Building each as a separate mechanism would duplicate logic.

## Decision
- Rules, policies and settings change only through `ChangeRequest`s of two
  kinds: a **change** (requester holds the permission through the owner; the
  owner's policy for that direction applies) or a **request** (requester
  lacks it; always `approval(1)` by others holding `approve_requests` through
  the owner).
- Direction (`tighten`, `loosen`, `neutral`) is computed structurally per
  action; unknown → `loosen`.
- Policies: `immediate`, `delayed(d)`, `approval(k, timeout, on_timeout)`,
  `delayed_unless_vetoed(d)` (reserved). Copied into the request.
- Bounds: instance `policy_delay_max`, mandatory approval timeouts, no empty
  approver sets, personal scope limited to `immediate`/`delayed`.
- v1: `immediate`, `delayed`, `approval` with k = 1.
- Not change requests: grants, memberships, locks, managed-account
  conversion/release, exits (fixed flows, ADR 0025), emergency bypass.

## Alternatives considered
- Separate queues for pending loosenings, requests and approvals — three
  implementations of the same thing.

## Consequences
- `changes` module in the server; pending-changes UI covers all kinds.
- Votes become a new policy implementation, not a schema change.
