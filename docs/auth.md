# Authentication and identity

## 1. OIDC

- Any standards-compliant OIDC provider (Authentik, Keycloak, Kanidm,
  Pocket ID, Authelia, Zitadel…). Nothing provider-specific in code
  ([ADR 0005](adr/0005-generic-oidc-admin-claim-only.md)); which standards,
  and what is checked:
  [ADR 0041](adr/0041-web-sign-in-and-hardening.md).
- Web UI: authorization code flow + PKCE. At the provider, register a client
  with the redirect address `<public_url>/api/v1/auth/callback`, the code flow
  and, as you like, a secret (without one: a public client). Settings:
  [server.md §5](server.md#5-configuration).
- The provider decides who may sign in, per client. If it lets everyone in,
  everyone gets an account.
- Desktop/mobile apps: authorization code + PKCE via system browser
  (RFC 8252), then exchange for a device token.
- Users are provisioned just-in-time on first login (`iss` + `sub` is the key;
  email is display only, never an identifier).
- Exception: **child profiles** created by a guardian have no IdP account;
  they exist only in the app and use device tokens. An OIDC identity can be
  linked later with a link code ([permissions.md §5](permissions.md#5-minors-and-managed-accounts)).
- Exception: an **operator** (shell access to the server and its database)
  can create an adult account without a login with `clockblock-server user
  add`, e.g. their own before any identity provider works. A link code adds
  the login later ([ADR 0038](adr/0038-operator-bootstrap-and-token-hashing.md)).
- Optional minor detection: `oidc.minor_claim` (e.g. `groups` contains
  `minors`) or `oidc.birthdate_claim` + `minor_below_age`. Off by default.

### Admin claim
- The identity provider decides one thing: who is an **admin**.
- Configured as, for example, `oidc.admin_claim = "groups"` +
  `oidc.admin_value = "clockblock-admins"` (any claim or path to one, any
  value). No standard names such a claim, so there is no default, and the
  provider may want a scope for it in `oidc.scopes`. Without both, nobody is
  an admin.
- Read from the ID token and userinfo. Re-evaluated at every login and every
  re-validation.

### Optional group → in-app mapping (deferred, off by default)
- Map an OIDC group to a circle membership or grant (e.g. a school's
  teachers group). Not in v1; listed in
  [open-questions.md](open-questions.md#deferred-ideas).

## 2. Who manages whom

Not in the identity provider. Circles, memberships, grants, managed accounts
and guardians are all in-app: see [permissions.md](permissions.md)
([ADR 0022](adr/0022-circles-and-grants.md)).

## 3. Devices

- One device = one enrolled client install, owned by one user.
- Anyone with `manage_devices` over a user can enroll a device for them
  without that user logging in (typically a guardian for a child). An
  operator can too, from the command line (`clockblock-server device code`).
- Device tokens: `cbd_` + 256 random bits, stored as SHA-256 server-side
  ([ADR 0038](adr/0038-operator-bootstrap-and-token-hashing.md)), scoped to
  that device (it can only write its own events/counters and read its user's
  rules and aggregates). A revoked device's token answers `revoked`; a
  suspended account's answers `user_inactive` and its devices stay enrolled.
- Rotation: server rotates tokens periodically on sync (configurable).
- Revocation: in UI by the owner, anyone with `manage_devices` over them, an
  admin, or an operator (`clockblock-server device revoke`). Revoked device
  is told on next contact, shows "unenrolled", and stops enforcing only if the
  policy `devices.on_revoke` (`stop` | `keep_last_state`) for that user allows it (managed users' devices keep the last state
  and show "contact your guardian").

## 4. Deprovisioning (user removed in the identity provider)

OIDC has no built-in "user deleted" push, and device tokens are independent
from the OIDC session ([ADR 0007](adr/0007-device-tokens-and-deprovisioning.md)).
Three mechanisms, all supported:

1. **Back-channel logout** (OIDC Back-Channel Logout 1.0) where the provider
   supports it (e.g. Authentik). On a logout token for a `sub`, server
   re-checks the user and acts per policy.
2. **Re-validation**: server keeps the user's refresh token (encrypted) and
   refreshes it periodically (default every 24 h). Refresh failure with
   `invalid_grant` → user marked `suspended` pending admin review or policy
   action. Providers without refresh tokens for this client → rely on 1 and 3.
3. **Admin action** in clockblock: disable/delete user, revoke all devices.

Built so far: the operator's `clockblock-server user disable` (signed out at
once, can't sign in, devices answered `user_inactive`; `user enable` undoes
it), and web sessions that end within 12 hours whatever happens.

### Data on removal
Policy setting `users.on_removal`:
- `delete` — delete events, rollups, rules owned by the user.
- `archive` — keep, mark user removed, hide from non-admins.
- `ask` — a self-managed user decides for themselves (peers never decide for
  each other). For a managed user, the holders of `decide_data_on_removal`
  in a managing circle decide (the guardians). A default applies if nobody
  answers within N days.

GDPR: an erasure request always wins over `archive` (admin action
"erase user" exists regardless of policy). See
[security-privacy.md](security-privacy.md).

## 5. Sessions

- Web sessions: server-side, HttpOnly secure cookies, CSRF protection. They
  end after 30 minutes without use and 12 hours at most
  ([ADR 0041](adr/0041-web-sign-in-and-hardening.md)).
- Signing out ends clockblock's session, not the provider's.
- Re-authentication required for sensitive actions (loosening another user's
  rules, accepting or changing grants, viewing titles/URLs of others, changing privacy settings) if session
  older than a threshold.
