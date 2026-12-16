# 0038 — Operator bootstrap, enrollment codes and device token hashing

- Status: Proposed
- Date: 2026-12-16
- Related: [auth.md](../auth.md), [protocol.md §5](../protocol.md#5-rest-for-enrollment-and-sync), [0005](0005-generic-oidc-admin-claim-only.md), [0007](0007-device-tokens-and-deprovisioning.md), [0037](0037-server-stack.md), [open-questions.md Q8](../open-questions.md)

## Context
M4 goes "own devices first": the owner's Mac and phone enroll on the
server before circles and grants exist. In the design, accounts come from
OIDC logins (just in time) or from guardians (child profiles), and codes
are issued in the web UI. The owner's identity provider runs on a NAS
that is unreachable for now, and any new instance has the same
chicken-and-egg problem: nothing can be tried before an identity provider
works. Q8 (how device tokens are hashed) is open.

## Decision
- **Operator commands** on the server binary: `user add`, `user list`,
  `device code`, `device list`, `device revoke`, `audit`. The operator is
  whoever can run `clockblock-server` with the database's credentials:
  they can already change anything, so the commands add no power. Each
  change is audited with the actor `operator`.
- `user add` creates an **adult account without an identity-provider
  login** (`oidc_*` NULL), not a minor, managed by nobody. It gets a login
  later with a link code (`account_links`, kind `link_oidc`), keeping its
  devices, rules and history. Signing in on the web stays OIDC only.
- **Enrollment codes**: 8 characters of Crockford's base 32 (40 bits),
  shown `ABCD-EFGH`. Typing is forgiving: case, dashes and spaces don't
  matter, O, I and L read as 0, 1 and 1. Single use; valid 15 minutes by
  default, 1 minute to 24 hours. Stored as SHA-256. Unknown, used,
  expired, and codes for an inactive account all get the same answer
  (`invalid_code`). A row lock makes sure two devices can't use one code.
- **Device tokens** (Q8): `cbd_` and 256 random bits in hex; the server
  keeps SHA-256 only, with no pepper and no slow hash. The last use is
  written at most once a minute. Revoking a device revokes its tokens. A
  revoked device's token answers `revoked` (401) so it can show
  "unenrolled"; a suspended or disabled account answers `user_inactive`
  (403), and its devices stay enrolled.
- Times written or compared come from the injected clock, not `now()`.

## Alternatives considered
- Wait for OIDC: blocks the owner while the NAS is down, and every new
  instance would need a working identity provider before trying anything.
- A local identity provider (Dex) in the dev shell: real OIDC, but one more
  service to keep running for daily use, and no answer for bootstrap.
- Built-in passwords: a second identity system, which ADR 0005 rules out.
- A bootstrap admin token in the configuration: a long-lived secret that
  opens the web side, more exposure than shell access.
- argon2id for tokens: it protects low-entropy secrets. A 256-bit token
  can't be guessed from its SHA-256, and every request would pay for a slow
  hash. A pepper protects nothing more at that entropy.
- 6-digit codes: 20 bits, within reach of guessing in 15 minutes without a
  rate limit.

## Consequences
- Devices enroll with no identity provider. Accounts made this way get a
  login through a link code once OIDC sign-in exists.
- No rate limit on enrollment yet: 40 bits in a code's lifetime is out of
  reach, but a limit per address comes with the web endpoints.
- Re-enrollment codes (`device_id` set) and unenrolling from the device
  itself come later.
