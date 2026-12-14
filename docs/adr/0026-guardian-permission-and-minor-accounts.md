# 0026 — Explicit `guardian` permission and minor accounts

- Status: Accepted
- Date: 2026-11-07
- Amends: [0022](0022-circles-and-grants.md), [0025](0025-adult-consent-and-revocation.md)
- Amended by: [0027](0027-derived-managed-and-own-guardianship.md) (`managed` is derived; only you end your own guardianship)
- Related: [permissions.md §5](../permissions.md#5-minors-and-managed-accounts)

## Context
ADR 0022 defined guardians indirectly ("holds `manage_grants` in a circle
where the child is locked"). That is hard to explain and to audit, couples
guardianship to circle administration, and made creating managed accounts
admin-only. Families need to create child profiles themselves, minors may
arrive through the identity provider, and some minors have no guardian.

## Decision
- New user-level permission `guardian`, granted over one child. It only
  counts in circles where that child is locked, is never part of an incoming
  cap, and is what allows locking, editing caps and join approval, enrolling
  devices and release. Co-guardians are added by grant + acceptance and can't
  remove each other.
- Split account flags: `minor` (protective caps everywhere outside managing
  circles) and `managed` (has guardians; implies `minor`).
- Three admin-enabled paths: guardian-created child profile (no OIDC needed,
  default on), OIDC claim marking minors (default off), admin conversion.
- Minors without a guardian stay self-managed with the `minor` flag; optional
  `minor_requires_guardian_below_age` limits them to the personal scope.

- `guardian` only comes from **guardianship grants** (created by the
  guardianship flows, subject = one child, accepted by the grantee adult).
- Removing a locked member needs `guardian`; removing a guardian from a
  managing circle needs an admin. When the last guardian's exit takes effect
  the child is released to `minor` and admins are notified.
- OIDC-claim guardian links need admin approval by default.
- Personal-scope rules are always their owner's (bounded by the personal
  policy); self-grant reductions only cover `manage_devices`,
  `decide_data_on_removal` and `receive_alerts`.

## Alternatives considered
- Keep implicit guardianship via `manage_grants` — opaque, ties guardianship
  to circle admin.
- Admin-only managed accounts — doesn't work for families.
- A separate "guardian" role table — breaks "permissions come only from
  grants".

## Consequences
- Child accounts without an identity-provider account (device codes only).
- `directory` needs an account-linking flow (link codes).
- GDPR digital-consent age is an admin setting, not hardcoded.
