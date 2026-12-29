# Open questions

Resolve each with an ADR when decided.

| # | Question | Notes | Needed by |
|---|---|---|---|
| Q1 | License | Proposed: **GPL-3.0 or later** for the project; the owner leans to GPL (2026-12-27). It allows taking code from GPL-3.0 Android blockers ([ADR 0045](adr/0045-parts-of-android-apps.md)) and from ActivityWatch (MPL-2.0; its files keep their license). Curbox, one of them, asks for "or later" ([android-blockers.md](android-blockers.md#license)). To settle: AGPL-3.0 for the server, so that whoever hosts a changed one shares the changes; iOS, since a GPL app in Apple's store needs every author's consent. | Before an APK with borrowed code, or the first public release |
| Q2 | Final name | "clockblock" is the working name. | Before first public release |
| Q3 | Permission model details | Decided in [permissions.md](permissions.md): `manage_grants` never gives more than the actor holds; co-guardians can't remove each other. Remaining: invitation UX, exact preset reductions. | M1 |
| Q4 | Defaults for every option | Collect all options into one reference table with defaults and justification. | M1–M2 |
| Q5 | Reuse vs rewrite of aw-server-rust | Which crates to reuse (models, query language, datastore) vs new code. | M1 |
| Q6 | Web UI framework | aw-webui is Vue; reuse or start fresh. | M5 (minimal UI earlier) |
| Q7 | ~~Local IPC protocol~~ | Proposed: JSON-RPC 2.0 over a Unix socket ([ADR 0029](adr/0029-local-ipc-json-rpc.md)). | — |
| Q8 | ~~Device token hashing~~ | Decided: SHA-256, no pepper, no slow hash ([ADR 0038](adr/0038-operator-bootstrap-and-token-hashing.md)). | — |
| Q9 | Linux enforcement mechanism | Spike on KWin scripting + process control. | M2 |
| Q10 | ~~Android enforcement mechanism~~ | Proposed for v0: AccessibilityService, window-state events only ([ADR 0031](adr/0031-android-mechanism.md)). Domains on Android still open. | — |
| Q11 | iOS feasibility | Proposed: [ADR 0054](adr/0054-ios-app.md), from [ios.md](ios.md). Still open: is the app woken on time, does the core fit in 6 MB. Only a prototype on a real iPhone tells. | iOS, slice 0 |
| Q12 | ~~`count_once` exactness~~ | Proposed: spans per counter, at most 1000, union on the server; clients are at most two syncs behind ([ADR 0042](adr/0042-combined-budgets.md)). | — |
| Q13 | Push relay ownership | Who runs the APNs relay; funding; self-host option. The first iOS version works without it. | iOS, slice 7 |
| Q14 | Upstreaming | What to propose upstream to ActivityWatch (e.g. watcher improvements). | Ongoing |
| Q15 | ~~History on the server~~ | Approved (owner, 2026-12-26), recording and sharing built: a detailed record with titles, from which totals will be worked out, kept for as long as the admin and the user say; nothing is sent before the user agrees ([ADR 0043](adr/0043-history.md)). When nobody was there is part of it ([ADR 0055](adr/0055-away-log.md)). | — |
| Q16 | Deleting history on a managed account | Deleting lowers Screen Time too ([ADR 0043](adr/0043-history.md)). May a child delete, or only the guardian? Or may they, with the guardian told? | Slice 5 |

## Before and during v0 (from the final design review)

Small items to settle while building M0–M2. None changes the design.

| Item | Where | Notes |
|---|---|---|
| Write JSON schemas for `ruleset` (and its delta), `aggregates`, `lease.*`, budget/schedule `spec` | `proto/`, first M0 task | rules.md examples are indicative until then |
| Category matching algorithm | rules.md §1 | v0: `app_id` exact (case-insensitive), `domain` with subdomains. Still open: exe vs desktop file, `kind` on `Target::App` |
| ~~`DesiredState.entries` as a map; how domain entries match subdomains~~ | client.md §4 | Done: `{target, level}` entries plus `default`; most specific domain wins |
| Wall clock trust in standalone mode | core/src/engine.rs | Windows follow the wall clock; moving it forward resets budgets. Needs a sleep-inclusive monotonic clock (`mach_continuous_time`, CLOCK_BOOTTIME) or the server's time |
| Debt and `bypass_counts_as_debt` in the core | budgets.md §5, §7 | Parsed (`overuse`) but no ledger yet. Combined budgets (ADR 0042) can now be overused by two devices offline. To settle: bypass time kept apart, and a limit lowered mid-window not counted as overuse |
| Sign the extension for stock Firefox | ADR 0030 | Zen accepts unsigned add-ons with `xpinstall.signatures.required = false` |
| Capabilities as lists of kinds (incl. friction kinds) instead of booleans | core/src/ports.rs, protocol.md | Match the handshake |
| Monotonic time across restarts and suspend | model/src/time.rs | CLOCK_BOOTTIME + boot id; the core stamps events. `Instant` on macOS stops during sleep |
| Fakes for `ActivitySource`, `Notifier`, `PushTransport` | core/src/testing.rs | Only `FakeEnforcer` exists |
| Circle created without a preset: who gets `manage_*` | permissions.md §8 | Proposed: the creator gets all circle-level permissions |
| `decide_data_on_removal` scope | permissions.md §2 vs auth.md | Proposed: managing circles only for managed users, self otherwise |
| Index directory lookups by (circle, grantee), and guardianship grants by subject | model/src/permissions.rs | Before the server evaluates a full directory; `is_managed` scans grants ([ADR 0027](adr/0027-derived-managed-and-own-guardianship.md)) |

## Deferred ideas

Designed for, not scheduled. Each needs an ADR before work starts.

| Idea | Notes |
|---|---|
| Votes and vetoes | `approval` with k > 1 and `delayed_unless_vetoed`; schema already supports them ([rules.md](rules.md#6-change-requests)) |
| Outgoing caps for managed users | Guardian limits what a child can do to others. No strong use case yet (siblings, schools) |
| OIDC group → circle/grant mapping | For organisations (schools) managing membership in their IdP |
| `limit_count` rules | Number of opens per window. Videos are built ([ADR 0047](adr/0047-budgets-by-number-of-videos.md)); opens could be another unit of the same rule |
| Camera while waiting | See yourself, a live picture only, with one switch for the wait and one for block screens (owner, 2026-12-29), per device, off by default ([design](android-blockers.md#the-camera)). A photo when a bypass ends: proposed not for now |
| Focus timelapse | On hold (owner, 2026-12-27) |
| Earned time | Time or results on some targets add to a budget (owner, 2026-12-26): maths or Anki earn time on Instagram. Designed in [ADR 0046](adr/0046-earned-time-progress-api.md); earning by time and by Anki cards is built. To settle: the default numbers, and one ledger with debt for time kept after the day |
| Say when private windows are out of sight | A browser can keep the extension out of private windows, and then nothing is recorded or limited there, silently. For someone quitting a kind of site that is the gap that matters (owner, 2026-12-26). The extension can tell (`extension.isAllowedIncognitoAccess`): warn in the apps, and record when it changes |
| Everything open in the timeline, on desktop | Also record open apps and tabs that are not in front, with an "on top" mark on the one that is (owner, 2026-12-27). Mac and browser only: Android apps can't normally see what else is open. Open is not used, so it must not count as Screen Time or towards budgets. To settle: off by default or not, since a record of every open tab is much more private; how long it is kept, and whether it is sent to the server; how much it adds to the store |
| Git mode for rules | Read-only rules from a git repo; deferred past v0 (export/import stays) |
| CBOR encoding | Binary sync messages, negotiated feature |
| Link focus with the system's Focus / Do Not Disturb | macOS Focus filters (system → clockblock; the reverse through a Shortcut); Android modes (`AutomaticZenRule`, both ways). Owner, 2026-12-15: later |
