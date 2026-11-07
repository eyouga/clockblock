# 0007 — Per-device tokens and user deprovisioning

- Status: Accepted
- Date: 2026-11-06
- Related: [auth.md](../auth.md#3-devices)

## Context
Devices need long-lived, revocable credentials independent of browser
sessions. OIDC does not notify the app when a user is removed.

## Decision
- Device token per device after OIDC login or guardian enrollment; hashed,
  scoped, rotated, revocable in the app.
- Deprovisioning via (1) OIDC back-channel logout when supported, (2)
  periodic refresh-token re-validation otherwise, (3) admin action.
- Data on removal decided by admin policy: delete / archive / ask (user, or
  guardian for managed users). GDPR erasure always possible.

## Alternatives considered
- Use OIDC refresh tokens on devices directly — couples devices to provider
  session lifetimes; hard for guardian-enrolled devices.
- SCIM — not widely supported by self-hosted providers.

## Consequences
- Server stores encrypted refresh tokens.
- Authelia (no back-channel logout) relies on re-validation; Authentik supports
  back-channel logout.
