# 0041 — Web sign-in, sessions and a hardened edge

- Status: Proposed
- Date: 2026-12-25
- Related: [auth.md](../auth.md), [server.md §4–6](../server.md#4-api-surface-outline), [security-privacy.md](../security-privacy.md), [0005](0005-generic-oidc-admin-claim-only.md), [0007](0007-device-tokens-and-deprovisioning.md), [0038](0038-operator-bootstrap-and-token-hashing.md), [0040](0040-container-image.md)

## Context
Devices enroll with codes, and only an operator with a shell could make one.
The server is about to run for real, behind a reverse proxy, next to other
sites that sign in through an identity provider. It needs a web sign-in,
limits on what an anonymous visitor can do, and a way to see that a
deployment is set up right before a person finds out that it isn't.

## Decision

**Sign-in follows the standards, not a provider** (ADR 0005)
- OpenID Connect Core and Discovery, authorization code flow, with PKCE S256
  (RFC 7636), `state` and `nonce`. The `openidconnect` crate checks the ID
  token: signature, issuer, audience, expiry, nonce, and `at_hash` when there
  is one.
- The practice RFC 9700 asks of clients: PKCE always, an exact redirect
  address, and the `iss` of the answer (RFC 9207) checked when it is there and
  required when the provider announces it.
- Claims come from the ID token **and** userinfo: in this flow, Core §5.4 puts
  what the scopes ask for in userinfo, and the ID token need not repeat it.
  Userinfo must be about the same subject (Core §5.3.2). If the provider
  offers it and it fails, sign-in fails, rather than quietly losing the admin
  claim.
- Client authentication: Basic, the standard's default; in the body only for
  a provider that lists that and not Basic; none for a public client.
- Defaults hold only what is standard: the scopes `openid profile`. No
  standard names a claim for groups or roles, nor a scope that gives it, so
  `admin_claim` and `admin_value` have no default and go together.
- The first sign-in creates the account, keyed by issuer and subject. Who may
  sign in at all is the provider's decision, per client.
- One random secret in a 10-minute cookie ties the callback to the browser
  that started; state, nonce and PKCE verifier are derived from it. Nothing
  is stored for a visitor who has not signed in.
- The provider is read when somebody signs in and kept for 10 minutes. It is
  never needed to start, to be ready, or by devices: when it is down, only
  signing in stops working.
- Requests to it go over HTTPS (plain HTTP on a loopback address only), follow
  no redirect, and trust the public authorities or those in `oidc.ca_file`.

**Sessions**
- In PostgreSQL: 256 random bits in a cookie, SHA-256 in the table. Ends
  after 30 minutes without use, 12 hours at most, at sign-out, or as soon as
  the account is not active.
- Cookies are `__Host-`, `Secure`, `HttpOnly`, `SameSite=Lax`. Each form
  carries a token derived from the session (CSRF).
- OIDC therefore requires an `https://` `public_url`; `http://` works on a
  loopback address only.

**The page**: one page of server-rendered HTML with no JavaScript: a
person's devices, a code for a new one, removing one. It goes away when the
real web UI comes. `maud` writes the HTML, so every value is escaped.

**The edge**
- Limits per client address: 10 enrollment attempts and 30 sign-in or page
  actions a minute, then `429` with `Retry-After`. In memory: one instance.
- `trusted_proxies` lists the networks whose `X-Forwarded-For` is believed;
  empty by default, so nobody can choose their own address.
- Every answer carries a CSP that allows nothing but the page's own
  stylesheet and forms, `nosniff`, `no-referrer` and `no-store`. HSTS is the
  proxy's: it owns the certificate.
- 30 seconds per request; bodies up to 16 KiB, except sync (2 MiB). Request
  logs have the path, never the query (it can hold a sign-in code).

**Sanity checks**
- `clockblock-server check` tests the settings, the database and its schema,
  and the identity provider, and prints the redirect address to register.
  Exit status 1 if something is broken; warnings don't count. It changes
  nothing.
- `serve` logs the same findings when it starts.
- Before publishing an image, GitHub looks the dependencies up in the RustSec
  database (`cargo audit`) and runs the image's binary: it must start and
  reach a public provider over HTTPS.

**Accounts**: `user disable` and `user enable`. The provider decides who
gets an account, so the operator needs a way to shut one.

**Build**: HTTPS needs `ring`, which has C and assembly. Nix's bare clang
compiles it for Linux without a sysroot, so the image still builds on macOS
and is still one static binary (0040).

## Alternatives considered
- Settings or presets per provider: each product changes on its own schedule,
  and ADR 0005 rules them out. What differs is a setting any provider may need.
- Forward-auth at the proxy: no standard, no accounts in clockblock, trusts a
  header, and devices would need holes in it.
- Signed or encrypted cookies instead of a sessions table: no server key to
  keep and rotate this way, and a session can be ended at once.
- A table of started sign-ins: every anonymous visit would write a row.
- Reading the provider at startup: an outage there would stop devices from
  syncing.
- Hand-written ID token checks: that is where sign-in bugs become
  break-ins.
- `reqwest`, the crate's default client: a second HTTP stack next to the one
  the core uses (`ureq`).
- Limits left to the proxy: not every self-hoster has one that does it, and
  enrollment codes rely on them.

## Consequences
- A person can enroll a device without the operator.
- Tried on 2026-12-25 with two unrelated providers, Authelia 4.39 and Dex
  2.44, with nothing but settings between them. The tests use a provider of
  their own that can misbehave.
- Removing someone at the provider stops new sign-ins, and an open session
  ends within 12 hours; their devices stay enrolled until `user disable`.
  Re-validation (0007) and back-channel logout come later.
- An account made with `user add` still has no login: link codes (0038) come
  later. Until then, someone who signs in gets a separate account.
- The admin claim is stored and shown, but nothing uses it yet.
- Image 0.0.1 must not be used: a crafted 2 MB enrollment request, with no
  code, crashes it (RUSTSEC-2026-0650 in `serde_json`). Fixed by the update,
  and out of reach within the new body limit.
