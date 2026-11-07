# AGENTS.md — instructions for coding agents and contributors

This file tells anyone (human or AI agent) writing code for clockblock how to
work with the design.

## 1. Read before coding

1. [`docs/design.md`](docs/design.md) — goals, non-goals, big picture.
2. The spec for the area you are touching (see [`docs/README.md`](docs/README.md)).
3. The ADRs referenced by that spec ([`docs/adr/`](docs/adr/)).

The docs are the source of truth. If code and docs disagree, the docs win
until an ADR changes them.

## 2. Non-negotiable invariants

Do not break these without a new, accepted ADR:

- **The UI never decides.** UIs display core state and send intents. Rule
  evaluation, budget accounting, debt, leases and bypass logic live in `core/`
  (client) or `server/` — never in an app or adapter.
- **Enforcement is local.** A client must enforce correctly with no network.
  The server is authoritative for rules and aggregates, not a per-check oracle.
- **Enforcement is declarative.** Adapters receive a `DesiredState` and
  reconcile toward it. No imperative "block X now" calls.
- **Everything is versioned.** Protocol, rule schema, DB schema, event format,
  export format, preset lists. Changing a format means bumping its version and
  writing a migration. See [`docs/versioning.md`](docs/versioning.md).
- **Capabilities are honest.** Adapters declare exactly what they can observe
  and enforce. A rule a device cannot enforce is reported, never silently
  ignored.
- **Privacy filtering happens at the source.** Titles/URLs not allowed by
  policy are never collected, not collected-then-dropped.
- **The emergency bypass is always reachable** and is never blocked by the
  enforcer.
- **Most-restrictive wins** for blocks/budgets; only explicit exceptions can
  override, within their author's permission scope.
- **Rules, policies and settings change only through change requests**
  (a *change* follows the owner's policy; a *request* needs approval). The
  directory (grants, memberships, locks, exits) has its own fixed flows in
  `docs/permissions.md`. Neither is ever mutated directly.
- **Permission checks for rules go through the owner.** Use the evaluator's
  per-owner check (`through`) for tighten/loosen/approve/forgive, the merged
  view only for visibility and devices.
- **Adults can always leave.** Consent for grants over self-managed users and
  the bounded exit cooldown are never configurable away
  ([ADR 0025](docs/adr/0025-adult-consent-and-revocation.md)).
- **Permissions come only from grants.** No role checks like `is_guardian`;
  ask the effective-permission evaluator.
- **Time is injectable.** All time-dependent code takes a clock interface;
  tests never sleep on real time.

## 3. Choosing implementation details

Some choices are deliberately left open (enforcement mechanisms per platform,
library choices, UI framework details). When you reach one:

1. Do a short research spike: what exists *today*, maintenance status,
   licensing, platform policy (Play Store, App Store, Wayland compositors).
2. Write a new ADR in `docs/adr/` using
   [`0000-template.md`](docs/adr/0000-template.md), status `Proposed`.
3. Implement against the existing interface contracts
   ([`docs/client.md`](docs/client.md)).
4. Mark the ADR `Accepted` once merged.

Never change an existing `Accepted` ADR's decision in place. Supersede it with
a new ADR and set the old one to `Superseded by NNNN`.

## 4. Language and tooling defaults

- Server and client core: **Rust** (stable). Reuse aw-server-rust code where it
  fits; respect its MPL-2.0 license per file (see open questions).
- Server DB: **PostgreSQL only**. Client DB: **SQLite**.
- Mobile bindings: **UniFFI** (Kotlin, Swift).
- API: **OpenAPI** spec in `proto/`, written first, code generated or checked
  against it.
- Formatting/linting: `cargo fmt`, `cargo clippy -- -D warnings`.

## 5. Testing expectations

- Unit tests for rule evaluation, precedence, budgets, debt, leases with a
  simulated clock.
- Property tests for counter merging and precedence (order independence).
- Multi-device simulations with fake clients.
- Compatibility tests in CI: current server vs previous-major clients and vice
  versa.
- Each adapter ships a fake/in-memory implementation for core tests.

## 6. Commits and PRs

- Small, focused PRs. Reference the doc section or ADR you implement.
- A PR that changes behaviour described in `docs/` updates the docs in the
  same PR.
