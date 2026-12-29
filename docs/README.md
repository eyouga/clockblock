# clockblock design docs

Read in this order:

| Doc | Covers |
|---|---|
| [design.md](design.md) | Goals, non-goals, principles, big picture |
| [architecture.md](architecture.md) | Components and how they talk |
| [server.md](server.md) | Server modules, storage schema, retention, API surface |
| [client.md](client.md) | Shared core, adapter interfaces, local store, UI split |
| [auth.md](auth.md) | OIDC, admin claim, devices, deprovisioning |
| [permissions.md](permissions.md) | Circles, memberships, grants, managed accounts, consent, presets |
| [rules.md](rules.md) | Categories, rule types, ownership, precedence, change requests |
| [budgets.md](budgets.md) | Accounting, combined budgets, leases, offline, debt, bypass |
| [protocol.md](protocol.md) | Client ↔ server protocol, sync, handshake |
| [versioning.md](versioning.md) | What is versioned and how compatibility works |
| [push.md](push.md) | Server → device notifications |
| [platforms.md](platforms.md) | Per-platform constraints and candidate mechanisms |
| [security-privacy.md](security-privacy.md) | Threat model, permissions, audit, GDPR |
| [packaging.md](packaging.md) | Docker, Helm, NixOS, releases |
| [roadmap.md](roadmap.md) | Milestones and order of work |
| [open-questions.md](open-questions.md) | What is not decided yet |
| [activitywatch-comparison.md](activitywatch-comparison.md) | How ActivityWatch does what we share, and what was decided from it (2026-12-27) |
| [android-blockers.md](android-blockers.md) | What Nudge, Curbox and Scrolless do, and what we take from them (2026-12-27) |
| [ios.md](ios.md) | What Apple lets an app see and block, each feature on iOS, and the plan in slices (2026-12-29) |
| [glossary.md](glossary.md) | Terms used across the docs |
| [adr/](adr/) | Architecture Decision Records |

## ADR index

| # | Decision |
|---|---|
| [0001](adr/0001-central-server.md) | Central server instead of peer-to-peer sync |
| [0002](adr/0002-own-project-from-activitywatch.md) | Own project, forked from ActivityWatch |
| [0003](adr/0003-modular-monolith.md) | Server as a modular monolith |
| [0004](adr/0004-storage.md) | PostgreSQL on the server, SQLite on clients |
| [0005](adr/0005-generic-oidc-admin-claim-only.md) | Generic OIDC; identity provider only decides admins |
| [0006](adr/0006-households-in-app.md) | ~~Households and guardians live in the app~~ (superseded by 0022) |
| [0007](adr/0007-device-tokens-and-deprovisioning.md) | Per-device tokens and user deprovisioning |
| [0008](adr/0008-configurable-offline-allowance.md) | Configurable offline allowance |
| [0009](adr/0009-overuse-report-or-debt.md) | Overuse as report or debt, configurable |
| [0010](adr/0010-rule-precedence.md) | Most-restrictive wins + prioritised exceptions |
| [0011](adr/0011-asymmetric-rule-changes.md) | ~~Tighten immediately, loosen with delay~~ (superseded by 0023) |
| [0012](adr/0012-emergency-bypass.md) | Always-available, logged emergency bypass |
| [0013](adr/0013-shared-rust-core.md) | Shared Rust core with ports and adapters |
| [0014](adr/0014-declarative-enforcement-capabilities.md) | Declarative enforcement and capability reporting |
| [0015](adr/0015-version-everything-handshake.md) | Version every format; handshake negotiation |
| [0016](adr/0016-push-transports.md) | Native push first, UnifiedPush, APNs relay |
| [0017](adr/0017-mechanisms-at-implementation-time.md) | Enforcement mechanisms chosen per platform when implemented |
| [0018](adr/0018-ui-first-rules.md) | UI-first rules with export/import and git mode (git mode deferred) |
| [0019](adr/0019-privacy-admin-configurable.md) | Visibility is admin/user-configurable; audit everything |
| [0020](adr/0020-platform-scope.md) | ~~Platform scope and order~~ (order superseded by 0028) |
| [0021](adr/0021-precomputed-rollups.md) | Budget checks read rollups, not raw events |
| [0022](adr/0022-circles-and-grants.md) | Circles and grants instead of fixed roles |
| [0023](adr/0023-change-requests-and-policies.md) | Every change is a change request with a policy |
| [0024](adr/0024-rules-owned-by-circles.md) | Rules are owned by their circle, not their author |
| [0025](adr/0025-adult-consent-and-revocation.md) | Adults consent to grants and can always leave |
| [0026](adr/0026-guardian-permission-and-minor-accounts.md) | Explicit `guardian` permission and minor accounts |
| [0027](adr/0027-derived-managed-and-own-guardianship.md) | `managed` is derived; only you end your own guardianship |
| [0028](adr/0028-local-first-standalone-mode.md) | Local first: standalone mode, Mac + Zen and Android before the server |
| [0029](adr/0029-local-ipc-json-rpc.md) | Local IPC: JSON-RPC 2.0 over a Unix socket (proposed) |
| [0030](adr/0030-macos-and-firefox-mechanisms.md) | macOS helper and Firefox-family extension mechanisms (proposed) |
| [0031](adr/0031-android-mechanism.md) | Android: AccessibilityService for the foreground app (proposed) |
| [0032](adr/0032-control-center-and-local-history.md) | Control center window, rule history and screen time on the device |
| [0033](adr/0033-android-app.md) | Android app: in-process core, accessibility service, Compose UI (proposed) |
| [0034](adr/0034-test-blocks.md) | Test blocks: try enforcement without writing a rule (proposed) |
| [0035](adr/0035-category-includes-templates-site-sections.md) | Categories: includes, exclusions, premade templates, site sections (proposed) |
| [0036](adr/0036-dev-mode.md) | Dev mode: developer tools for alpha testing (proposed) |
| [0037](adr/0037-server-stack.md) | Server stack: axum, tokio-postgres, own migrations (proposed) |
| [0038](adr/0038-operator-bootstrap-and-token-hashing.md) | Operator bootstrap, enrollment codes, device token hashing (proposed) |
| [0039](adr/0039-personal-sync.md) | Personal sync: the server holds the scope, devices edit optimistically (proposed) |
| [0040](adr/0040-container-image.md) | Container image: one static binary, built with Nix (proposed) |
| [0041](adr/0041-web-sign-in-and-hardening.md) | Web sign-in by the OIDC standards, sessions, limits, `check` (proposed) |
| [0042](adr/0042-combined-budgets.md) | Combined budgets: counters with spans, exchanged on every sync (proposed) |
| [0043](adr/0043-history.md) | History: a detailed record, kept for as long as the admin and the user say (proposed; built but for the web page) |
| [0044](adr/0044-alpha-releases.md) | Alpha releases: the Mac app, the APK and the extension as GitHub pre-releases (proposed) |
| [0045](adr/0045-parts-of-android-apps.md) | Parts of Android apps: Reels, Shorts, videos from friends (Shorts built) |
| [0046](adr/0046-earned-time-progress-api.md) | Earned time, and an API for other apps to report progress (earning by time and by Anki cards is built) |
| [0047](adr/0047-budgets-by-number-of-videos.md) | Budgets by number of videos, "just this one" (built for Shorts and in the browser) |
| [0048](adr/0048-harder-pauses.md) | Harder pauses: a sentence, a code to scan, and the camera |
| [0049](adr/0049-hiding-parts-that-share-a-screen.md) | Hiding parts that share a screen, such as a feed, and buttons to blocked parts |
| [0050](adr/0050-extras-of-the-phone.md) | Counter, reminders, widget, apps to open instead, and turning back |
| [0051](adr/0051-budgets-per-hour.md) | Budgets per hour |
| [0052](adr/0052-focus-quiet-and-gray.md) | During focus: Do Not Disturb, and black and white |
| [0053](adr/0053-kept-time.md) | Kept time follows from the counters |
| [0054](adr/0054-ios-app.md) | iOS: Screen Time frameworks, and a plan instead of a loop (proposed) |
| [0055](adr/0055-away-log.md) | Time away: when it begins and ends, sound that can be seen, and budgets that wait until they are sure (proposed) |
