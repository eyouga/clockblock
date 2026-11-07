# 0006 — Households and guardians live in the app

- Status: Superseded by [0022](0022-circles-and-grants.md)
- Date: 2026-11-06
- Related: [auth.md](../permissions.md)

## Context
Parental control needs relationships with fine permissions (guardian A may
edit rules for child B but not see titles).

## Decision
Households, membership, guardian relations and per-relation permissions are
stored and managed in clockblock. Guardians handle decisions for managed users
(e.g. data on removal).

## Consequences
- Admin UI and API for households required from M1.
- A user may belong to several households; rules stack.
