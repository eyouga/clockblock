# CLAUDE.md

Read [AGENTS.md](AGENTS.md) first: it holds the coding rules and invariants.
This file is the condensed context of the design session that produced this
repo (2026-11-06 → 2026-11-07), so a new session can pick up without it.

## The owner

- Computer science student in France; writes in English or French. Answer in
  whichever fits; keep guidance concise and direct, with explicit commands.
- Runs a homelab: K3s cluster (`def-jam`, one node, Flux from the public
  `home-ops` repo), Authelia as OIDC provider (the move to Authentik was
  scrapped, 2026-12-24), NixOS desktop and server, macOS laptop, Android
  phone.
- Wants the project public, self-hostable, and **customizable above all**
  with safe defaults.

## What clockblock is

Open-source, self-hosted screen time tracking **and blocking**, with rules
synchronized across devices, **combined budgets** across devices, and
multi-user setups (families, couples, friend groups, control groups).
Started as "ActivityWatch with blocking and sync"; it is now its own design
(ActivityWatch code may be reused where it fits, MPL-2.0 per file).

## How the design got here (short)

1. Central server (modular monolith, Rust, PostgreSQL) instead of
   peer-to-peer sync. Clients enforce **locally** (SQLite), sync rules and
   aggregates; leases split budgets across devices.
2. Offline: configurable allowance (full / fraction / fixed); overuse becomes a
   report or **debt**. Emergency bypass always available, logged, optionally
   counted as debt.
3. Rules: categories with per-platform matchers; budgets, schedules, focus;
   **most-restrictive wins**, exceptions applied **per rule** and only within
   their author's reach.
4. Client = shared Rust **core** + thin platform **adapters**
   (`ActivitySource`, `Enforcer`, `Notifier`, `PushTransport`) + thin UI.
   Desktop: daemon + IPC; mobile: embedded via UniFFI. Push: native
   connection, UnifiedPush (ntfy etc.), APNs relay later.
5. Auth: generic OIDC; the IdP only decides who is an instance admin.
   Devices get revocable per-device tokens.
6. Permissions: no fixed roles. **Circles** (many-to-many), **memberships**
   (open / locked), **grants** (grantee, permissions, subject, circle),
   a computed **self-grant**. Checks for rule changes go **through the owning
   circle**. Adults consent to every grant and can always leave (bounded
   cooldown). Explicit **`guardian`** permission via guardianship grants;
   `minor` account flag, `managed` derived from guardianship (ADR 0027:
   nobody ends someone else's guardianship); child profiles need no IdP account.
7. Every rule/policy/setting mutation is a **change request**: a *change*
   (requester has the permission; owner's policy: immediate / delayed /
   approval) or a *request* (needs someone else's approval).
8. Everything is versioned (protocol handshake with feature flags, rule
   schema, DB, exports, presets).
9. Two independent reviews were run and their findings fixed (see git log).

Deferred past v0: CBOR encoding, git mode for rules, votes/vetoes (k > 1),
outgoing caps for children, OIDC group → circle mapping. Windows and iOS
come after Linux, macOS and Android.

## Where things are

| Path | What |
|---|---|
| `docs/README.md` | Index of all specs and decision records (ADRs 0001–0043) |
| `docs/permissions.md`, `docs/rules.md` | The two most intricate specs |
| `docs/open-questions.md` | Open decisions + small v0 items |
| `model/` | Pure shared logic: clock, levels, permission evaluator, precedence, rule specs (tests incl. property tests) |
| `core/` | Adapter traits, SQLite store, standalone engine, category presets |
| `desktop/` | `clockblockd`, `clockblockctl`, `clockblock-nmh` (JSON-RPC IPC) |
| `clients/macos/`, `clients/browser/` | Swift menu-bar helper and control center window; Zen/Firefox extension |
| `mobile/`, `clients/android/` | UniFFI bindings of the core; Android app (Kotlin, Compose, accessibility service) |
| `server/`, `proto/` | Sync server (axum, tokio-postgres, own migrations, container image; ADRs 0037–0042); OpenAPI spec |

Status: since 2026-12-14 the order is **local first** (ADR 0028): M1
standalone core + macOS helper, M2 Zen (Firefox-family) extension, M3
Android, then the sync server. M1–M3 are built and on the owner's Mac and
phone: a working prototype since 2026-12-16. M4 (sync server) started the
same day, in slices (roadmap.md); the Mac UI rework waits for the owner's
list. Claude writes the code (the owner
needs the tool to concentrate); since 2026-12-16 the owner is also learning
the repo to code on it themself.

Decisions still open for the owner: license (Q1, before the first public
release), option defaults (Q4). Q7 (IPC) is proposed in ADR 0029.

## Working rules

- Docs are the source of truth; change behaviour → update docs (and an ADR)
  in the same commit.
- `cargo fmt --all`, `cargo clippy --workspace --all-targets --all-features -- -D warnings`,
  `cargo test --workspace` must pass.
- Commit finished, tested pieces freely, in logical commits on a feature branch
  (owner, 2026-12-14). Ask before pushing or adding a remote.

## First task for a new session

See [HANDOFF.md](HANDOFF.md).
