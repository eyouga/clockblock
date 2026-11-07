# Design overview

## 1. Problem

Existing tools split the job:

- **ActivityWatch** tracks well and is open source, but does not block, and its
  sync is peer-to-peer and file-based.
- **Blockers** (LeechBlock, Mindful, DigiPaws, SelfControl…) block one
  platform each, with no shared rules and no combined budgets.
- **TimeLimit** does multi-device parental control but is Android-centric.
- Commercial tools (Screen Time, RescueTime, Freedom…) are closed and cloud
  hosted.

Nobody offers open-source, self-hosted tracking + blocking with rules and
budgets shared across Linux, macOS, Android (and later iOS/Windows), for
several people.

## 2. Goals

1. **Track** usage on every supported device (apps, domains, AFK).
2. **Enforce** budgets and schedules on every supported device.
3. **Combined budgets**: one budget spent across all of a user's devices.
4. **Synchronised rules**: defined once, applied everywhere.
5. **Multi-user**: families, couples, friend groups and control groups, built
   from circles and grants ([permissions.md](permissions.md)).
6. **Customizable above all**: behaviours are options with safe defaults.
7. **Self-hosted** and privacy-respecting; no project-run cloud required
   (except an optional iOS push relay, see [push.md](push.md)).
8. **Works offline**: enforcement never depends on reaching the server.
9. **Easy for non-technical users**: a parent sets a limit in a UI, no git, no
   YAML.

## 3. Non-goals

- Covert monitoring / spyware. Every enforced device clearly shows clockblock
  is running.
- Unbypassable enforcement. Tamper resistance raises friction; it does not
  promise to defeat a determined admin of the device. An emergency bypass
  always exists.
- Enterprise employee productivity scoring.
- A project-hosted SaaS.
- Windows support in the first releases (no test hardware).

## 4. Principles

| Principle | Meaning |
|---|---|
| Customizable, safe defaults | Every policy knob exists; defaults are the conservative, least surprising choice |
| Local enforcement | Clients enforce from local state; the network only refreshes it |
| UI never decides | All logic in core/server; UIs are views + intents |
| Declarative enforcement | Adapters reconcile toward a desired state |
| Honest capabilities | Devices declare what they can do; gaps are visible |
| Version everything | Every format has a version and a migration path |
| Explainable | Every block can answer "which rule, from which scope, why" |
| Privacy at the source | Data not allowed is never collected |
| Testable time | Clocks are injected; no real-time sleeps in tests |

## 5. Big picture

```
                    ┌─────────────────────────────┐
  OIDC provider ───►│        clockblock server     │◄── Web UI (admins,
 (Authentik, ...)   │  auth · rules · budgets ·    │     guardians, users)
                    │  ingest · api · audit · push │
                    │        PostgreSQL            │
                    └──────▲──────────▲────────────┘
            WebSocket/HTTPS│          │ UnifiedPush / APNs relay
                ┌──────────┴───┐  ┌───┴──────────┐
                │ Desktop      │  │ Mobile app   │
                │ core daemon  │  │ core (lib)   │
                │ + adapters   │  │ + adapters   │
                │ + thin UI    │  │ + thin UI    │
                │ SQLite       │  │ SQLite       │
                └──────────────┘  └──────────────┘
                 + browser extension (talks to local core)
```

- **Server**: source of truth for users, circles, grants, rules, devices, and
  aggregated usage. Stores raw events too (retention configurable).
- **Client core**: one Rust codebase. Runs as a daemon on desktop, embedded
  library on mobile. Holds a local event buffer, cached rules, server
  aggregates, and does all local decisions.
- **Adapters**: per platform: observe activity, enforce, notify, receive push.
- **UIs**: thin. Web UI for management; local UIs for status, warnings,
  bypass.

Details: [architecture.md](architecture.md).

## 6. Key decisions at a glance

- Central server ([ADR 0001](adr/0001-central-server.md)), modular monolith
  ([0003](adr/0003-modular-monolith.md)), PostgreSQL ([0004](adr/0004-storage.md)).
- Generic OIDC, provider only decides admins
  ([0005](adr/0005-generic-oidc-admin-claim-only.md)); circles and grants in
  the app ([0022](adr/0022-circles-and-grants.md)), rules owned by circles
  ([0024](adr/0024-rules-owned-by-circles.md)), adults can always leave
  ([0025](adr/0025-adult-consent-and-revocation.md)).
- Offline allowance and overuse handling are options
  ([0008](adr/0008-configurable-offline-allowance.md),
  [0009](adr/0009-overuse-report-or-debt.md)).
- Most-restrictive wins + prioritised exceptions
  ([0010](adr/0010-rule-precedence.md)); every change is a change request with a policy
  ([0023](adr/0023-change-requests-and-policies.md)); emergency bypass
  ([0012](adr/0012-emergency-bypass.md)).
- Shared Rust core with adapters ([0013](adr/0013-shared-rust-core.md)),
  declarative enforcement ([0014](adr/0014-declarative-enforcement-capabilities.md)).
- Everything versioned, handshake negotiation
  ([0015](adr/0015-version-everything-handshake.md)).
- Native push first, UnifiedPush, APNs relay ([0016](adr/0016-push-transports.md)).

## 7. Personas

- **Self-limiter**: one person, several devices, wants combined budgets on
  social media/video. Is their own admin.
- **Guardian**: parent managing children's devices from their own phone/web.
  Not technical. Needs clear UI, alerts, explanations.
- **Peer**: accountability partner, partner in a couple, member of a friend
  or control group. Sets and approves limits for others with their consent;
  may have handed control of their own loosening to the others.
- **Managed user**: child or other managed person. Sees remaining time, can
  request more time, can use emergency bypass.
- **Instance admin**: runs the server, configures the OIDC provider, global
  defaults, retention, privacy policy.

## 8. Example scenarios (acceptance-level)

1. Alice sets "Social: 60 min/day, combined". She spends 40 min on her phone
   and 20 on her laptop; at 60 min both devices block Social.
2. Alice's phone is offline on a plane. With the default offline allowance it
   enforces from its last known state; on landing the usage is reported and
   (if debt is enabled) overuse is deducted from tomorrow.
3. Bob (guardian) blocks games after 21:00 for Léo. Léo cannot loosen it. Léo
   uses an emergency bypass at 21:30 with reason "homework app glitch"; Bob gets
   a push notification and sees it in the audit view.
4. Alice relaxes her own social limit from 1h to 2h. The change shows as
   pending for 24 h before taking effect; tightening back to 1h is immediate.
   (Bob relaxing Léo's limit applies immediately: guardian default.)
5. Léo's tablet runs an old client without the `schedules` feature. Bob's UI
   shows "rule 'No games after 21:00' cannot be enforced on Léo's tablet".
6. Alice and Sam use *Mutual control*. Sam relaxes Alice's limit, applied
   immediately; Alice can only send a request, which Sam approves or not. Alice starts leaving the
   circle; Sam is notified; after 48 h her rules from that circle stop
   applying.
7. Léo (managed) joins the open circle *Study buddies*, which grants members
   `loosen_rules`. His incoming cap allows only `tighten_rules`, so friends can
   add limits but not relax any. Léo leaves the circle whenever he wants; the
   *Family* rules still apply.
8. Léo set a rule on his friend Maya with only `tighten_rules`. He retracts it;
   the retraction follows the owning circle's `loosen` policy.
