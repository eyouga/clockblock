# 0005 — Generic OIDC; identity provider only decides admins

- Status: Accepted
- Amended by: 0022 (households → circles and grants)
- Date: 2026-11-06
- Related: [auth.md](../auth.md)

## Context
Users run various providers (Authentik, Authelia, Keycloak, Kanidm…). Group
structures in providers rarely match household relationships.

## Decision
- Support any compliant OIDC provider; no provider-specific code.
- The provider decides only **who is admin**, via one configurable claim.
- Users created just-in-time keyed by (`iss`, `sub`).
- Optional group → in-app role mapping may come later, off by default.

## Alternatives considered
- Roles/relations from OIDC groups — flat groups cannot express "A manages B".
- Built-in user database — duplicates what the provider does.

## Consequences
- Deprovisioning must be handled explicitly ([0007](0007-device-tokens-and-deprovisioning.md)).
