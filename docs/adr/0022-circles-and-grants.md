# 0022 — Circles and grants instead of fixed roles

- Status: Accepted
- Date: 2026-11-07
- Supersedes: [0006](0006-households-in-app.md)
- Amended by: [0026](0026-guardian-permission-and-minor-accounts.md) (guardianship is an explicit permission; self-grant reductions limited)
- Related: [permissions.md](../permissions.md)

## Context
Users need parental control (several guardians per child), flat peer
oversight (couples, friends), control groups where members manage each other
but not themselves, and later votes. Fixed roles (guardian/member) and
one-off relation kinds don't cover these without special cases. A user may
belong to several groups at once, and a child may join some groups freely but
not leave the managing ones.

## Decision
- Model everything with **circles** (groups, many-to-many membership),
  **memberships** (`open` or `locked`) and **grants** (grantee, permissions,
  subject, source circle).
- Self-management is a **self-grant** that can be reduced.
- **Managed accounts**: guardians are the holders of `manage_grants` in a
  circle where the child's membership is locked. Grants from non-managing
  circles are capped by a guardian-defined **incoming cap**; joins can require
  guardian approval.
- Effective permissions = union of grants per grantee, each intersected with
  the subject's cap; every permission keeps its source.
- The UI offers presets (Personal, Family, Accountability partners, Mutual
  control, Control group).

## Alternatives considered
- Fixed roles (admin/guardian/member) — can't express flat or control-group
  setups.
- Relation kinds (`guardian`, `peer`) — every new setup becomes a new kind.
- OIDC groups for relationships — flat groups can't express "A manages B".

## Consequences
- One permission evaluator for every setup; property tests on it.
- The raw model is powerful, so UI presets and "why can X do this" views are
  required, not optional.
- Outgoing caps for children deferred.
