# Open questions

Resolve each with an ADR when decided.

| # | Question | Notes | Needed by |
|---|---|---|---|
| Q1 | License | ActivityWatch is MPL-2.0: modified MPL files stay MPL; new files free to choose. Options: MPL-2.0 throughout (simplest), AGPL-3.0 for server, GPL for clients. | M0 |
| Q2 | Final name | "clockblock" is the working name. | Before first public release |
| Q3 | Permission model details | Decided in [permissions.md](permissions.md): `manage_grants` never gives more than the actor holds; co-guardians can't remove each other. Remaining: invitation UX, exact preset reductions. | M1 |
| Q4 | Defaults for every option | Collect all options into one reference table with defaults and justification. | M1–M2 |
| Q5 | Reuse vs rewrite of aw-server-rust | Which crates to reuse (models, query language, datastore) vs new code. | M1 |
| Q6 | Web UI framework | aw-webui is Vue; reuse or start fresh. | M5 (minimal UI earlier) |
| Q7 | Local IPC protocol | JSON-RPC vs gRPC over Unix socket. | M2 |
| Q8 | Device token hashing | argon2id vs SHA-256 + pepper (tokens are high-entropy). | M1 |
| Q9 | Linux enforcement mechanism | Spike on KWin scripting + process control. | M2 |
| Q10 | Android enforcement mechanism | Spike on AccessibilityService vs UsageStats polling + overlay; Play policy. | M4 |
| Q11 | iOS feasibility | Entitlement approval, threshold reporting precision, token mapping UX. | Later |
| Q12 | `count_once` exactness | Interval union server-side cost; acceptable client approximation error. | M1 |
| Q13 | Push relay ownership | Who runs the APNs relay; funding; self-host option. | iOS |
| Q14 | Upstreaming | What to propose upstream to ActivityWatch (e.g. watcher improvements). | Ongoing |

## Before and during v0 (from the final design review)

Small items to settle while building M0–M2. None changes the design.

| Item | Where | Notes |
|---|---|---|
| Write JSON schemas for `ruleset` (and its delta), `aggregates`, `lease.*`, budget/schedule `spec` | `proto/`, first M0 task | rules.md examples are indicative until then |
| Category matching algorithm | rules.md §1 | Subdomains, exe vs desktop file vs app id; add `kind` to `Target::App` |
| `DesiredState.entries` as a map; how domain entries match subdomains | client.md §4 | Avoid duplicate targets |
| Capabilities as lists of kinds (incl. friction kinds) instead of booleans | core/src/ports.rs, protocol.md | Match the handshake |
| Monotonic time across restarts and suspend | model/src/time.rs | CLOCK_BOOTTIME + boot id; the core stamps events |
| Fakes for `ActivitySource`, `Notifier`, `PushTransport` | core/src/testing.rs | Only `FakeEnforcer` exists |
| Circle created without a preset: who gets `manage_*` | permissions.md §8 | Proposed: the creator gets all circle-level permissions |
| `decide_data_on_removal` scope | permissions.md §2 vs auth.md | Proposed: managing circles only for managed users, self otherwise |
| Index directory lookups by (circle, grantee) | model/src/permissions.rs | Before the server evaluates a full directory |

## Deferred ideas

Designed for, not scheduled. Each needs an ADR before work starts.

| Idea | Notes |
|---|---|
| Votes and vetoes | `approval` with k > 1 and `delayed_unless_vetoed`; schema already supports them ([rules.md](rules.md#6-change-requests)) |
| Outgoing caps for managed users | Guardian limits what a child can do to others. No strong use case yet (siblings, schools) |
| OIDC group → circle/grant mapping | For organisations (schools) managing membership in their IdP |
| `limit_count` rules | Number of opens per window |
| Git mode for rules | Read-only rules from a git repo; deferred past v0 (export/import stays) |
| CBOR encoding | Binary sync messages, negotiated feature |
