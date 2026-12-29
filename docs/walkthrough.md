# clockblock: a guided walkthrough

> Written on 2026-11-07, before the v0 prototype, as a plain-language tour
> of the design and of the code that exists so far. It explains the design
> and changes nothing. If it disagrees with a spec, **the spec wins**.
> Questions and possible contradictions found while writing it are collected
> in [§10](#10-questions).

**Contents**

1. [The big picture](#1-the-big-picture)
2. [A day in the life: Alice's shared social budget](#2-a-day-in-the-life-alices-shared-social-budget)
3. [Rules](#3-rules)
4. [Change requests](#4-change-requests)
5. [Permissions](#5-permissions)
6. [Auth and devices](#6-auth-and-devices)
7. [Versioning and the handshake](#7-versioning-and-the-handshake)
8. [The code](#8-the-code)
9. [Deferred and open](#9-deferred-and-open)
10. [Questions](#10-questions)

**In one paragraph.** clockblock tracks screen time and enforces limits on
every device you own, using one set of rules for all of them. A self-hosted
server holds the truth: who you are, who may do what to whom, which rules
apply, and how much you have used across devices. Every device runs the same
Rust **core**, which keeps a local copy of that truth and enforces from it,
so blocking still works on a plane. Small per-platform **adapters** do the
OS-specific work: they see what is on screen, block it, show notifications
and wake up on push. Who may set or relax whose limits is not built from
fixed roles. It is built from **circles** of people and explicit **grants**,
with consent rules, so families, couples and friend groups all use the same
model.

---

## 1. The big picture

Specs: [design.md](design.md), [architecture.md](architecture.md),
[client.md](client.md). ADRs [0001](adr/0001-central-server.md),
[0003](adr/0003-modular-monolith.md), [0013](adr/0013-shared-rust-core.md),
[0014](adr/0014-declarative-enforcement-capabilities.md).

```mermaid
flowchart TB
  idp["OIDC provider<br/>(Authentik, Keycloak, Kanidm...)"]
  subgraph srv["clockblock server: one Rust binary + PostgreSQL"]
    mods["auth · directory · rules · changes<br/>ingest · budgets · sync · push<br/>audit · api · ops"]
  end
  web["Web UI<br/>rules, circles, approvals, audit"]
  subgraph desk["Desktop: Linux, macOS"]
    dcore["core daemon<br/>(system service, SQLite)"]
    dad["adapters<br/>KWin script, overlay..."]
    dui["thin UI + clockblockctl"]
    ext["browser extension"]
  end
  subgraph mob["Phone: Android"]
    mcore["core as a library (UniFFI)<br/>in a foreground service, SQLite"]
    mad["adapters (Kotlin)"]
    mui["thin UI"]
  end
  idp -->|"login + admin claim"| srv
  web <-->|"HTTPS"| srv
  dcore <-->|"WebSocket /sync/v1"| srv
  mcore <-->|"WebSocket, or push wake-up + HTTPS"| srv
  dui -->|"intents over a local socket"| dcore
  ext -->|"native messaging"| dcore
  dcore --> dad
  mui -->|"intents over FFI"| mcore
  mcore --> mad
```

There are four layers, each with one job:

| Layer | Job | Never does |
|---|---|---|
| **Server** | Source of truth for users, circles, grants, rules, devices and combined usage. Validates every change, computes aggregates, hands out leases, sends pushes | Answer "may I open TikTok right now?" (that would break offline use) |
| **Core** (one Rust codebase) | Holds a local copy (SQLite), counts usage, evaluates rules, manages leases, debt and bypass, and computes the **desired state** | Platform-specific work |
| **Adapters** | Observe activity, enforce, notify, receive push | Decide anything |
| **UIs** | Show core state, send **intents** ("start bypass", "ask for more time") | Decide anything |

The server is a **modular monolith**: one binary whose modules each own their
own tables and talk only through Rust interfaces and in-process domain events
(for example `directory` emits `GrantChanged`, then `rules` recomputes which
exceptions may override what). Self-hosters run one container; a module can
still be split out later.

### The four ports

The core talks to the platform only through four traits
([`core/src/ports.rs`](../core/src/ports.rs)):

```mermaid
flowchart LR
  src["ActivitySource<br/>what is the user doing?"] -->|"ActivityEvent"| core(("core"))
  core -->|"DesiredState<br/>(declarative)"| enf["Enforcer<br/>make reality match"]
  enf -->|"ReconcileReport<br/>(what I could not do)"| core
  core -->|"Notification"| notif["Notifier"]
  notif -->|"user pressed a button"| core
  push["PushTransport"] -->|"sync now"| core
```

The most important idea here is **declarative enforcement**. The core never
says "block Steam now". It says "here is version 57 of the world: Steam →
Block, youtube.com → Warn, everything else Allow". The adapter reconciles
toward it, and re-applying the same version does nothing. This makes
enforcement restart-safe: on boot, the adapter re-applies the last persisted
state before the network is even up. Every adapter also **declares its
capabilities**, so if the Linux enforcer can't do domains, the server shows
"not enforceable on this device" instead of failing silently.

### The enforcement loop

Every few seconds (default 5 s), or when an event arrives, the core runs this
loop:

```
usage  = server aggregate (as of my last acked upload) + my usage since then
state  = evaluate(rules, usage, schedules, exceptions, bypass, now)
if state changed: enforcer.reconcile(state)
notify on threshold crossings (80 % warn, ...)
```

(This is the [protocol.md §4](protocol.md#4-sync-semantics) form;
architecture.md still shows an older formula, see [§10](#10-questions).)

Data flows in two directions. **Usage goes up**: events go into SQLite and
then get uploaded with counter deltas. **Rules come down**: a rule change in
the UI goes through the server's checks, gets a new rule set version, sends
`sync.now` to the devices, the core pulls the change, recomputes the desired
state and reconciles.

---

## 2. A day in the life: Alice's shared social budget

Specs: [budgets.md](budgets.md), [protocol.md §4](protocol.md#4-sync-semantics).
ADRs [0008](adr/0008-configurable-offline-allowance.md),
[0009](adr/0009-overuse-report-or-debt.md),
[0012](adr/0012-emergency-bypass.md),
[0021](adr/0021-precomputed-rollups.md).

**Setup.** Alice is a self-limiter. In her personal scope she has one rule:
*Social: 60 min/day, combined, overuse = debt*, with the `default` escalation
profile. She has a phone and a laptop. The day starts at 04:00
(`day_start`). Lease defaults: `lease_max` 10 min, `lease_min` 1 min, TTL
15 min, renew at 50 % used.

### Morning to evening: leases

A **lease** is a slice of the remaining budget that one device may spend
without asking the server. Because of leases, a device can check the budget
locally every second and still share one hour with the other devices.

```mermaid
sequenceDiagram
  autonumber
  participant P as Phone (core)
  participant S as Server
  participant L as Laptop (core)
  Note over P: 08:00 Alice opens a social app
  P->>S: lease.request(social-daily, today, wanted 10 min)
  S-->>P: lease.grant 10 min (60 left, 1 active device)
  Note over P: counts locally, no network per check
  P->>S: counters.upload + lease.request (renewal at 50 percent used)
  Note over L: 12:00 Alice opens a social site
  L->>S: lease.request(wanted 10 min)
  S-->>L: lease.grant = min(10, remaining / 2 devices, 10)
  S-->>P: aggregates: combined total as of your seq N
  Note over P,L: evening: 52 min used, 8 left, 2 active devices
  P->>S: lease.request
  S-->>P: 4 min
  L->>S: lease.request
  S-->>L: 4 min
  Note over P,L: at 48 min (80 percent): Warn. At 60: Friction 60 s, one grace minute, then Block
```

How the numbers work:

- **Grant size** is `min(wanted, remaining / active_devices, lease_max)`. A
  device counts as active if it holds a lease or reported usage for the rule
  within the last lease TTL.
- **When less than `lease_min` is left**, the first device to ask gets the
  remainder and the others get 0. Their local lease runs out, so they block.
- **While online**, the most the budget can be overshot is about the sum of
  the outstanding leases.
- **Combined usage** comes from the server as "the total as of *your* last
  acknowledged upload `seq`". The device adds only what it recorded after
  that seq. For example, the server says "30 min as of your seq 41", the
  phone has 3 min recorded since then, so its estimate is 33 min. This works
  for both counting modes: `count_once` (the default) takes the wall-clock
  union across devices, and `count_each` adds them up.
- **Counters** are per-device G-counters: each device's value only grows, and
  merging takes the max per device, then sums. Duplicated or reordered
  uploads give the same result.

### The next day: offline on a plane

| Time | What happens | Phone's view | Server's view |
|---|---|---|---|
| 09:00 | Phone syncs, then goes into airplane mode | 20 used, 40 left | 20 used |
| 09:15–09:30 | Alice uses the laptop (online) in the lounge for 15 min | — | 35 used |
| 10:00–14:00 | On the plane, the phone spends its offline allowance | `full` lets it spend the 40 it knew about | — |
| 14:30 | Landing, the phone reconnects and uploads | | 20 + 15 + 40 = **75** |

- `offline_allowance = full` (the default) lets a device spend the whole
  remaining budget as of its last sync. Other options are `fraction(p)`,
  `fixed(d)` and `lease_only`. The default is generous on purpose, so a
  strict default never locks someone out of something important. ADR 0008
  accepts the abuse risk.
- Offline time is counted with the **monotonic** clock, so changing the wall
  clock doesn't help. On reconnect the server compares the clocks and flags
  `clock_skew_detected` if they disagree.
- **Overuse = 15 min → debt.** It goes to the `debt_ledger` and comes off the
  next windows, at most `debt_max_per_window` (50 % of the limit = 30 min)
  per window, and it expires after 7 windows. Tomorrow Alice has **45 min**.
  With `overuse: report` instead, the overuse would only be shown, and
  tomorrow would start fresh.
- Forgiving the debt is a `loosen` change: for her own personal rule, it
  follows her personal loosen policy (24 h delay).

### Monday 21:30: the emergency bypass

Social is blocked, but Alice must reach someone through a messaging site.
From the block page she starts an **emergency bypass**:

1. She types a reason of at least 10 characters. Optional friction (a delay
   or a phrase to type) can be configured.
2. It lasts 15 min by default (the maximum is configurable) and can be ended
   early. It covers one target, a category, or everything, as configured.
3. It is **never a change request**: nobody approves, delays or vetoes it,
   it works offline, and the enforcer must never block the bypass path.
4. It is logged in `bypasses` and in the audit log, and pushed to every
   holder of `receive_alerts` over her. Alice has none, but Léo's parents
   would get the push (design scenario 3).
5. If `bypass_counts_as_debt` is on (the default is off), each budget rule
   the bypass suppressed is charged the time it actually suppressed.
6. If `bypass_rate_limit` is exceeded, the bypass **still works**: it only
   raises an alert.

> **Built so far:** none of the budget, lease, debt or bypass logic exists
> yet. The code has the pieces they will stand on: `Level` (Allow → Block),
> the injectable `Clock` with separate wall and monotonic time, and the
> `DesiredState` / `ActiveBypass` types. See [§8](#8-the-code).

---

## 3. Rules

Spec: [rules.md](rules.md). ADRs [0010](adr/0010-rule-precedence.md),
[0018](adr/0018-ui-first-rules.md), [0024](adr/0024-rules-owned-by-circles.md).

### 3.1 Categories and matchers

A **category** ("Social", "Games", "Homework") is the cross-platform thing
that rules talk about. Each category has **matchers** per platform:
`app_id` (Android, macOS bundle id), `exe`/`desktop_file` (desktop),
`domain` (subdomains included), `title_regex`, `url_regex`. Matchers on
titles and URLs only work if that data is collected at all. The project
ships versioned community **templates** (`clockblock/social@3`,
`clockblock/instagram@1`); picking one copies it into a category the user
edits freely. Categories can include other categories and leave things out,
and a site can name a path (`instagram.com/direct`), so "Instagram, except
messages" is one category. Users can import blocklists (hosts files, plain
domain lists, AdGuard/uBlock domain rules).

### 3.2 Rule types

| Type | In plain words |
|---|---|
| `budget` | "60 min/day of Social, shared across devices" (window: day / week / month / custom) |
| `schedule` | "No Games 21:00–07:00" |
| `focus` | "Only Homework apps 17:00–18:00" (an allowlist) |
| `exception` | "Allow the school app even when blocked", with a `priority` |
| `limit_count` | "Open Instagram at most 5 times" (later) |

A budget does not flip straight to "blocked". It **escalates**:

```
80 %          → Warn (notification)
100 %         → Friction (wait 60 s), with one "1 more minute" grace
100 % + grace → Block
```

There are three escalation presets: `gentle` (warn only), `default`, and
`strict` (block at 100 %).

### 3.3 Owner, subject, author

Every rule has three "who" fields, and they are deliberately different:

| Field | Values | Why it matters |
|---|---|---|
| **owner** | instance, a circle, or a user's personal scope | Whose policy and whose grants apply to changes. The rule **belongs** to it |
| **subject** | a user, a device, or all members of the owning circle | Who is limited |
| **author** | the user who wrote it | Recorded only. They can always fix or retract it, but they don't own it |

So if Bob writes a rule in *Family* and later leaves *Family*, the rule stays
(by default `on_author_leave = keep`). Rule options such as `day_start` or
`offline_allowance` resolve as **rule → owner's defaults → instance
defaults**. A user in five circles therefore never gets ambiguous settings,
because each rule reads its own owner's defaults.

### 3.4 Precedence: most restrictive wins, exceptions per rule

```mermaid
flowchart TD
  t(["target at time T<br/>e.g. Minecraft at 21:30"]) --> bp{"emergency bypass<br/>active for it?"}
  bp -->|"yes"| allowb["Allow (logged)"]
  bp -->|"no"| each["for EACH base rule that applies<br/>(budget, schedule, focus)"]
  each --> lvl["compute its level<br/>(budgets use usage + leases)"]
  lvl --> cand{"exceptions whose may_override<br/>lists THIS rule?"}
  cand -->|"none"| keep["keep the rule's level"]
  cand -->|"some"| win["pick one: highest priority,<br/>then stricter level, then lowest id"]
  win --> lax{"winner laxer<br/>than the rule?"}
  lax -->|"yes"| repl["this rule's level := the exception's level"]
  lax -->|"no"| keep
  keep --> mx["strictest level across all rules wins"]
  repl --> mx
  mx --> dec["Decision: level + because + exceptions"]
```

The key rule is that **an exception can only relax a rule its author could
have loosened**: the author must hold `loosen_rules` over the subject
*through that rule's owner*. The client can't check grants itself, so the
server ships every exception with a precomputed `may_override` list of rule
lineages, and recomputes it whenever rules, grants or memberships change.

**Worked example** (this mirrors the tests in
[`precedence.rs`](../model/src/precedence.rs)). Léo opens Minecraft at
21:30.

| Rule | Owner | Level now |
|---|---|---|
| r1 "No games after 21:00" (by Bob) | Family | Block |
| r2 "Games: confirm first" (by Maya) | Study buddies | Friction (confirm) |
| e1 Léo's "Minecraft OK", priority 10 | Léo personal | may override: Léo's personal rules only |
| e2 Bob's "Minecraft OK on Saturdays" | Family | may override: r1 |

- On a weekday, e1 can't touch r1 or r2, so the result is **Block**
  (because r1). A child's exception never overrides a guardian's rule.
- On a Saturday, e2 relaxes r1 to Allow, but Bob isn't in Study buddies, so
  r2 still applies: **Friction (confirm)**, because r2. Even a guardian's
  exception never reaches a rule outside their reach.

Every decision carries a **because chain**, so the block page can say
*"Blocked by Social 1h/day (circle Family, set by Bob). 0 min left. Resets at
04:00."* The same answer comes from `clockblockctl explain <target>` and from
`/api/v1/devices/{id}/explain`.

### 3.5 Identity, versions, enforceability

- A rule has a stable **lineage id**. Each edit adds a revision, and counters,
  debt, leases and `may_override` all refer to the lineage. So tightening
  60 → 50 min keeps today's usage.
- The **rule set version** (one per subject user) bumps on any change that
  affects them. Clients sync deltas from it. Edits carry the version they
  were based on, so a stale edit is rejected (optimistic concurrency).
- The server checks each rule against each device's declared capabilities
  and gives one of `enforced`, `partially_enforced`, `not_enforceable` (with
  a reason) or `pending_client_update`. Design scenario 5 is an example:
  "No games after 21:00 cannot be enforced on Léo's tablet".
- Rules are **UI-first**, with versioned export/import bundles. Git mode is
  designed but deferred.

---

## 4. Change requests

Spec: [rules.md §6](rules.md#6-change-requests). ADR
[0023](adr/0023-change-requests-and-policies.md) (supersedes 0011).

Every mutation of a **rule, policy or setting** goes through one pipeline. The
pipeline asks one question: *does the person asking already hold the
permission, through the owner?*

```mermaid
flowchart TD
  a["Someone wants to change a rule, policy or setting"] --> dir["direction, computed structurally:<br/>tighten / loosen / neutral<br/>(mixed or unknown = loosen)"]
  dir --> neu{"neutral?<br/>(rename, description)"}
  neu -->|"yes"| now["applied immediately"]
  neu -->|"no"| perm{"requester holds the permission<br/>THROUGH THE OWNER?<br/>tighten_rules / loosen_rules /<br/>manage_settings / forgive_debt"}
  perm -->|"yes"| change["CHANGE<br/>owner's policy for that direction:<br/>immediate, delayed(d), approval(1)"]
  perm -->|"no"| req["REQUEST<br/>approval(1, 72 h, reject)<br/>by approve_requests holders through the owner"]
  req --> any{"any eligible approver<br/>(never the requester)?"}
  any -->|"no"| refused["refused at once, with the reason"]
  any -->|"yes"| pend["pending"]
```

The lifecycle of a change request:

```mermaid
stateDiagram-v2
  [*] --> pending: created, policy copied from the owner
  [*] --> applied: immediate policy, or neutral
  pending --> applied: delay elapsed, approved, or timeout with on_timeout apply
  pending --> rejected: rejected, or timeout with on_timeout reject
  pending --> cancelled: requester cancels
  pending --> expired: permission gone when applying
  applied --> [*]
  rejected --> [*]
  cancelled --> [*]
  expired --> [*]
```

**Direction is structural.** The server does not simulate every future
decision. It classifies the action: creating a rule, raising a level,
lowering a limit, adding targets or enabling a rule is `tighten`. Retracting,
disabling, lowering a level, raising a limit or adding any exception is
`loosen`.

**Policies** (one per owner and direction): `immediate`, `delayed(d)`,
`approval(k, timeout, on_timeout)` (only k = 1 in v1), and
`delayed_unless_vetoed` (reserved). Safety bounds that no owner can override:

- `d ≤ policy_delay_max` (7 days).
- Every approval has a timeout.
- A policy with nobody able to approve is rejected when saved.
- The **personal scope** only allows `immediate` and `delayed`, because you
  can't leave yourself, so you must never be stuck waiting on others.
- Editing a policy is itself a change under the **old** policy.

| Scope | tighten | loosen |
|---|---|---|
| Personal | immediate | delayed(24 h) |
| Family preset | immediate | immediate (only guardians hold `loosen_rules`) |
| Requests (any scope) | — | approval(1, 72 h, reject) |

**Who can remove a rule.** Every path goes through the owner's `loosen`
policy:

- the **author**, always, even with only `tighten_rules`, so mistakes can be
  fixed;
- anyone with `manage_rules` in the owning circle;
- the **subject**, if they hold `loosen_rules` through the owner. Otherwise
  they send a request, or they leave the circle;
- anyone else with `loosen_rules` through the owner.

**Examples**

- Alice loosens her personal limit from 1 h to 2 h. It's a change, and the
  personal loosen policy applies: it stays pending for 24 h and only she can
  cancel it. Tightening it back to 1 h applies immediately.
- Léo asks for 15 more minutes:

```mermaid
sequenceDiagram
  participant L as Léo's tablet
  participant S as Server
  participant B as Bob's phone
  L->>S: request.create(+15 min on "Games 1 h/day")
  Note over S: Léo lacks loosen_rules through Family, so this is a REQUEST
  S->>B: push: alert with an opaque id
  B->>S: fetch details, approve
  Note over S: re-check that Bob still holds approve_requests through Family
  S->>S: create a 15 min exception on behalf of Family
  S-->>L: request.resolved + new rule set version
  Note over L: core recomputes the DesiredState, Games allowed for 15 min
```

  The approved exception carries **the request's authority**: its
  `may_override` is the owner's rules over Léo, not whatever Bob could
  loosen himself.

**Not change requests**, because they have their own fixed flows in
[permissions.md](permissions.md): grants, invitations, memberships, locks,
converting or releasing managed accounts, exits, and the emergency bypass.

---

## 5. Permissions

Spec: [permissions.md](permissions.md). ADRs
[0022](adr/0022-circles-and-grants.md), [0025](adr/0025-adult-consent-and-revocation.md),
[0026](adr/0026-guardian-permission-and-minor-accounts.md).

There are **no roles** in the data model. "Parent", "partner" and
"accountability buddy" are presets in the UI, built from five primitives:

```mermaid
erDiagram
  USER ||--o{ MEMBERSHIP : "is in"
  CIRCLE ||--o{ MEMBERSHIP : "has"
  CIRCLE ||--o{ GRANT : "gives"
  USER ||--o{ GRANT : "holds as grantee"
  GRANT }o--|| SUBJECT : "is over (user, device or the circle)"
  GRANT ||--o{ ACCEPTANCE : "consented per subject"
  CIRCLE ||--o{ RULE : "owns"
  CIRCLE ||--o{ SELF_GRANT_REDUCTION : "imposes"
  USER ||--o{ SELF_GRANT_REDUCTION : "accepts"
```

- **User**, with two flags: `minor` and `managed` (§5.5).
- **Circle**: a named group (family, couple, friends, a class). It owns
  rules, grants and settings. Membership is many-to-many.
- **Membership**: `open` or `locked`, with a status of `invited`,
  `pending_approval`, `active` or `leaving`.
- **Grant**: *grantee* holds *permissions* over a *subject*, given inside a
  circle. It only counts while **both** people are effective members
  (`active` or `leaving`). A grant over the whole circle covers everyone
  **except the grantee**.
- **Personal scope**: everyone's own implicit scope, holding their personal
  rules and their **self-grant**.

### 5.1 The permissions

| Permission | Allows | Checked |
|---|---|---|
| `view_usage`, `view_details` | See durations; see titles/URLs (if collected) | merged |
| `receive_alerts` | Bypass used, device silent, rule not enforceable | merged |
| `manage_devices` | Enroll/revoke the subject's devices | merged |
| `decide_data_on_removal` | Decide what happens to their data | merged |
| `tighten_rules` | Create rules, make them stricter | **through owner** |
| `loosen_rules` | Relax, add exceptions, remove | **through owner** |
| `approve_requests` | Approve others' requests | **through owner** |
| `forgive_debt` | Cancel debt | **through owner** |
| `guardian` | Guardianship of one child | managing circles only |
| `manage_rules` / `_settings` / `_members` / `_grants` | Circle-level administration | in that circle |

**"Merged" and "through owner"** is the most important distinction in the
design:

- **merged** is the union over every circle. It answers "can Bob *see*
  Léo's usage at all?"
- **through owner** only counts grants from the circle that **owns the
  rule**. This is what makes "the friend group can loosen what the friend
  group set, and nothing else" hold. Holding `loosen_rules` over Léo in
  *Study buddies* gives no power over *Family*'s rules.

```mermaid
flowchart TD
  q["Can A loosen rule R over subject S?"] --> own{"who owns R?"}
  own -->|"instance"| adm{"A is an instance admin?"}
  adm -->|"yes"| ok0["yes"]
  adm -->|"no"| no0["no"]
  own -->|"personal scope of U"| me{"A = S = U?"}
  me -->|"yes"| sg["yes, via the self-grant<br/>(personal loosen policy, e.g. 24 h)"]
  me -->|"no"| no1["no"]
  own -->|"circle c"| same{"A = S?"}
  same -->|"yes"| no2["no: circle grants never cover the grantee<br/>(send a request, or leave)"]
  same -->|"no"| mem{"A and S both effective<br/>members of c?"}
  mem -->|"no"| no3["no"]
  mem -->|"yes"| gr["A's grants in c: active or revoking,<br/>covering S (S, S's device, or the circle)"]
  gr --> cons{"S consented to it?<br/>(not needed if S is managed)"}
  cons -->|"no"| skip["that grant is ignored"]
  cons -->|"yes"| cap["perms ∩ cap(S, c)<br/>cap = everything unless S is a minor not locked in c"]
  cap --> has{"loosen_rules left?"}
  has -->|"yes"| chg["CHANGE under c's loosen policy"]
  has -->|"no"| rq["REQUEST, approved by someone else"]
```

A rule's author can also always edit or retract it (§4). That path sits
outside this check.

### 5.2 The self-grant

- **Your personal scope is always yours.** You always hold `view_usage`,
  `view_details`, `tighten_rules`, `loosen_rules` and `forgive_debt` over your
  personal rules. Loosening is bounded by your personal policy (the 24 h
  delay), but nobody can lock you out of your own settings.
- **Circle rules are never yours to loosen**, because circle grants never
  cover the grantee. That single rule makes "Mutual control" work: Sam can
  relax Alice's limits, and Alice can only ask.
- A circle may **reduce** only three things over yourself: `manage_devices`,
  `decide_data_on_removal` and `receive_alerts`. For example, a control
  group can stop you from unenrolling your own laptop. Adults must accept a
  reduction, it only counts while you are in that circle, and leaving lifts
  it.

```
self-grant = everything − ⋃ accepted reductions from circles you are in
```

### 5.3 Presets

| Preset | Who holds what | Default policies |
|---|---|---|
| **Personal** | only the self-grant | tighten immediate, loosen 24 h |
| **Family** | each guardian: a guardianship grant + all user-level permissions over each child + circle admin. The child loses `manage_devices` and `decide_data_on_removal` | everything immediate |
| **Accountability partners** | each over the others: view, tighten, approve, alerts | loosen 24 h |
| **Mutual control** | each over the others: view, tighten, **loosen**, approve, alerts | others' changes immediate; you can only request |
| **Control group** | members manage everyone except themselves; members lose `manage_devices` | as Mutual control |

### 5.4 Consent and leaving (adults)

ADR 0025 is the one place where **safety beats customisability**. These
rules are fixed:

1. **Consent.** A grant over you applies only after you accept it, and the
   same goes for an increase. Consent is per grant **and per subject**, so a
   circle-wide grant is accepted by each member separately.
2. **Transparency.** You see every grant over you, and every use of it.
3. **Exit.** You can always revoke a grant over you, or leave. This takes
   effect after the circle's `revoke_cooldown` (default 48 h, snapshotted
   when you start, capped at 7 days). Nobody can block it.
4. **During the cooldown** the circle's rules still apply, but no *new*
   tightening can be created over you.
5. The others are notified.

```mermaid
stateDiagram-v2
  [*] --> invited: invite (manage_members)
  invited --> pending_approval: a managed child accepts, a guardian must approve
  invited --> active: accepts, recording consent to the existing grants
  pending_approval --> active: guardian approves
  active --> leaving: adult starts the exit, cooldown snapshotted
  leaving --> [*]: cooldown elapsed
  active --> [*]: removed, or a child leaves an open circle (immediate)
```

```mermaid
stateDiagram-v2
  [*] --> proposed: proposed by a manage_grants holder
  proposed --> active: grantee accepts
  active --> revoking: self-managed subject revokes, cooldown starts
  revoking --> revoked: cooldown elapsed
  active --> revoked: holder gives it up (immediate)
```

A grant that is `active` still only applies to a given subject once that
subject has accepted it (unless the subject is managed), and outside managing
circles it is clipped by a minor's incoming cap.

### 5.5 Minors, managed accounts and guardians

`minor` is a stored flag: protective defaults everywhere except where the
user is locked. `managed` is **derived, never stored**: the account has at
least one guardian, and it implies `minor`
([ADR 0027](adr/0027-derived-managed-and-own-guardianship.md)).

```mermaid
stateDiagram-v2
  [*] --> adult: OIDC login (default)
  [*] --> minor: OIDC claim marks a minor (off by default)
  [*] --> managed: guardian creates a child profile (no OIDC account needed)
  minor --> managed: guardian link, both confirm, admin approves
  adult --> managed: admin conversion
  managed --> adult: release by an admin, or by all guardians
  managed --> minor: the last guardianship ends (exit, giving up, unlock, removal, admin)
```

- **`guardian`** is an explicit permission. It comes only from a
  *guardianship grant* that names **one child**, created by the guardianship
  flows. It counts only in a circle where that child is **locked** (a
  *managing circle*), and only for an adult who accepted it. Locking never
  creates guardianship, and `guardian` inside an ordinary or circle-wide
  grant is ignored. Both are attack scenarios tested in the code.
- A guardian can lock and unlock the child's memberships, remove the child
  from a managing circle, edit the child's incoming cap and `join_approval`,
  issue enrollment codes, and agree to release the child. Co-guardians are
  added by a grant plus acceptance, and they **cannot remove each other**
  (that needs an admin). They also can't end each other's guardianship by
  unlocking or removing the child: only you end your own (ADR 0027).
- **Locked vs open.** Grants over a child in a locked circle are uncapped.
  Everywhere else they are clipped by the child's **incoming cap** (default:
  `view_usage`, `tighten_rules`, `receive_alerts`). So open circles can only
  make things *stricter or more social*, never laxer or more invasive. That
  is design scenario 7: Léo's friends can add limits but never relax one.
- **`join_approval`**: `when_granting` (default) means a guardian approves
  joins that would bring grants over the child, and any later new or
  increased grant. `always` means every join needs approval. Leaving an open
  circle never needs approval.
- A **minor without a guardian** is self-managed: they consent themselves
  and are capped everywhere. `minor_requires_guardian_below_age` can restrict
  them to their personal scope, because the GDPR digital-consent age varies
  from 13 to 16 by country.

The evaluator in one formula ([permissions.md §7](permissions.md#7-effective-permissions)):

```
through(A, S, c) = ⋃ strip(g, user_level(g.perms) ∩ cap(S, c))
                   over A's effective grants in c that cover S, consented by S,
                   with A ≠ S and both effective members of c
merged(A, S)     = through(A, S, personal) ∪ ⋃_c through(A, S, c)
```

---

## 6. Auth and devices

Spec: [auth.md](auth.md), [client.md §8](client.md#8-enrollment),
[protocol.md §5](protocol.md#5-rest-for-enrollment-and-sync). ADRs
[0005](adr/0005-generic-oidc-admin-claim-only.md),
[0007](adr/0007-device-tokens-and-deprovisioning.md).

- **Any OIDC provider**, with no provider-specific code. Users are created on
  their first login, keyed by (`iss`, `sub`). The email is only for display.
- The provider decides **one thing**: who is an instance admin, through a
  configurable claim (`groups` contains `clockblock-admins`). It is
  re-evaluated at every login. Who manages whom lives in the app (§5), not in
  the provider.
- **Child profiles** have no IdP account. They exist only in the app and use
  device tokens. An OIDC identity can be linked later with a link code.
- **Devices** get their own opaque token. The server stores only its hash, the
  token is scoped to that one device, rotated, and revocable. It is
  independent of the OIDC session, so a guardian-enrolled tablet keeps
  working.

```mermaid
sequenceDiagram
  participant B as Bob (web UI)
  participant S as Server
  participant T as Léo's new tablet
  B->>S: issue an enrollment code for Léo (needs manage_devices over Léo)
  S-->>B: one-time code ABCD-1234 + QR, short TTL
  B->>T: types or scans the code
  T->>S: POST /api/v1/devices/enroll (code, name, platform, capabilities)
  S-->>T: device_id + device token + sync_url
  Note over T: token stored in OS secure storage
  T->>S: WebSocket /sync/v1 with Bearer token, then hello
```

- **Re-enrolling** a device needs local root/admin, or a code from someone
  with `manage_devices` over its *current* owner. So a child can't move their
  tablet to another account.
- **Revocation**: by the owner, a `manage_devices` holder or an admin. What
  the device does then follows `devices.on_revoke`. A managed child's
  devices keep the last state and show "contact your guardian".
- **Deprovisioning.** OIDC doesn't announce deleted users, so clockblock uses
  three mechanisms: back-channel logout (Authentik supports it), periodic
  refresh-token re-validation (Authelia relies on this), and admin action.
  What happens to the data (`delete` / `archive` / `ask`) is an admin
  policy, and GDPR erasure always wins.

---

## 7. Versioning and the handshake

Spec: [versioning.md](versioning.md), [protocol.md §2](protocol.md#2-handshake).
ADR [0015](adr/0015-version-everything-handshake.md).

**Everything that is stored or sent has a version**: network and IPC
protocols (`major.minor`), feature flags, each rule type's schema, the event
format, each message, both DB schemas (forward-only migrations), export
bundles (`clockblock.bundle/v1`), preset lists (`social@3`), and releases
(SemVer). New permissions default to *not granted*, and the model ignores
permission names it doesn't know.

```mermaid
sequenceDiagram
  participant C as Client core
  participant S as Server
  C->>S: hello: protocol 1.0 to 1.3, features, schemas, capabilities, health, clock, last_ruleset_version
  alt a common protocol exists and the client is new enough
    S-->>C: welcome: protocol 1.3, feature intersection, schemas, deprecation notice
    S-->>C: ruleset delta since version 41, aggregates, leases
  else no common protocol or client too old
    S-->>C: reject client_too_old
    Note over C: keeps enforcing its last state, shows "update required"
  end
```

- The server picks the **highest common protocol** and the **intersection** of
  features. Minor bumps are additive, and the server supports the current
  and the previous major.
- A rule that needs a feature the client lacks is marked
  `pending_client_update` on that device and is **never dropped silently**.
- The capabilities sent in `hello` feed the per-device enforceability shown
  in the UI (§3.5).
- After the handshake, one WebSocket carries everything: uploads (events,
  counters, bypasses, reconcile reports) go up; rule sets, aggregates,
  leases, debt and `sync.now` come down. Sleeping phones get a **push** that
  only says "wake up and sync" (native WebSocket, UnifiedPush/ntfy, and later
  an APNs relay). Nothing sensitive goes through a third party.

---

## 8. The code

Two crates, about 2,500 lines, **48 tests** (46 in `model`, 2 in `core`).
`cargo fmt`, `clippy -D warnings` and `cargo test` must all pass.

```mermaid
flowchart LR
  subgraph model["clockblock-model (pure: no I/O, no async, no real time)"]
    ids["ids.rs"]
    level["level.rs"]
    time["time.rs"]
    serde_ms["serde_ms.rs"]
    prec["precedence.rs"]
    perm["permissions.rs"]
  end
  subgraph core["clockblock-core"]
    ports["ports.rs"]
    testing["testing.rs (feature testing)"]
  end
  prec --> level
  prec --> ids
  perm --> ids
  ports --> level
  ports --> time
  testing --> ports
  server["server (future)"] -.-> model
  core --> model
```

`model` is shared by the server and the client core, so a permission check or
a precedence decision gives **the same answer everywhere**.

### 8.1 `model/`

| File | What it contains | Spec |
|---|---|---|
| [`ids.rs`](../model/src/ids.rs) | Typed UUID ids: `UserId`, `CircleId`, `DeviceId`, `GrantId`, `LineageId`. Mixing up a user and a circle id is a compile error | rules.md §6.5 |
| [`level.rs`](../model/src/level.rs) | `Level` (Allow < Warn < Friction < Block) and `FrictionKind`. `cmp_strictness` is a **total** order: inside Friction, a longer delay > typing a phrase > confirming. `strictest()` returns Allow for an empty list | rules.md §4 |
| [`time.rs`](../model/src/time.rs) | `Timestamp` = wall (`UnixMillis`) + monotonic (`MonotonicNanos`). `Clock` trait, `SystemClock`, and `FakeClock` with `advance` (both clocks) and `set_wall` (simulates the user changing the clock) | AGENTS "time is injectable", budgets.md §4 |
| [`serde_ms.rs`](../model/src/serde_ms.rs) | Sends a `Duration` as integer milliseconds on the wire | protocol.md |
| [`precedence.rs`](../model/src/precedence.rs) | `resolve(base, exceptions) -> Decision`, the §3.4 flowchart. The caller has already computed each rule's level and each exception's `may_override` | rules.md §4, ADR 0010 |
| [`permissions.rs`](../model/src/permissions.rs) | The whole permission model as a pure evaluator over a `Directory` snapshot (below) | permissions.md §2–§7 |

**`permissions.rs` in detail**

| Item | What it does |
|---|---|
| `Permission`, `PermissionSet` | 14 permissions in a `u16` bitset, serialised as a list of names. **Unknown names are dropped** on read, so a newer server can't crash an older client |
| `default_incoming_cap()` | `view_usage`, `tighten_rules`, `receive_alerts` |
| `Account` (`ADULT`, `MINOR`; only `minor` is stored), `Lock`, `MembershipStatus`, `Membership`, `Subject`, `GrantStatus`, `Grant`, `SelfGrantReduction` | The primitives from §5. `is_effective()` = active or leaving / active or revoking |
| `Directory` | The snapshot the evaluator reads: accounts, memberships, device owners, grants, per-subject acceptances, reductions, incoming caps |
| `Owner` (`Instance` / `Personal` / `Circle`), `Source`, `Effective` | Every permission keeps its sources (sorted), so the UI can say "via Family" |
| `is_managed` | **Derived** (ADR 0027): at least one counting guardianship grant over the user. Reads only stored flags and locks, so it can't recurse |
| `is_locked` | A lock only counts on a **managed** account (stale locks on adults are ignored) |
| `cap(subject, circle)` | Everything, unless the subject is a minor who isn't locked there, in which case it's their incoming cap or the default |
| `self_grant(user)` | Everything user-level, minus accepted reductions from circles you're in (for managed users, from managing circles only), clipped to the three reducible permissions, and never `guardian` |
| `through(A, S, owner)` | **The core check** for tighten, loosen, approve and forgive. Personal scope = self-grant only. Circle = A's effective grants in c covering S, consented, ∩ cap, with `guardian` stripped unless it is a real guardianship grant |
| `merged(A, S)` | Union over the personal scope and every circle of S. For visibility and devices |
| `through_device`, `merged_device` | The same, plus grants that name that one device |
| `in_circle(user, circle)` | Circle-level `manage_*` from grants whose subject is the circle |
| `guardians_of(child)` | Members of managing circles who hold `guardian` through them |
| `can_lock`, `can_unlock`, `can_remove_member`, `can_tighten_new`, `can_grant`, `can_propose_guardian` | The fixed directory flows from permissions.md §2, §5 and §6. Unlocking and removing a child refuse to end another guardian's guardianship |

### 8.2 `core/`

| File | What it contains | Spec |
|---|---|---|
| [`ports.rs`](../core/src/ports.rs) | The four adapter traits and their types: `Target`, `Health`, `ActivityEvent`, `SourceCapabilities`, `CollectionPolicy`, `DesiredState { epoch, version, entries, bypass }`, `EnforcerCapabilities`, `ReconcileReport`, `Notification`, `PushKind`, `PushMessage`. This file is the reference for the signatures in client.md | client.md §4, ADR 0013/0014 |
| [`testing.rs`](../core/src/testing.rs) | `FakeEnforcer`: follows the enforcer contract (idempotent, ignores stale versions, resets on a new epoch, **reports** unsupported entries instead of dropping them, honours an active bypass) | client.md §4 "Guarantees", AGENTS §5 |

### 8.3 What the tests prove

| Group | Tests | Shows that |
|---|---|---|
| Level order | `order` | Block > any Friction > Warn > Allow; longer delays are stricter |
| Clock | `wall_change_does_not_affect_monotonic` | Moving the wall clock back doesn't change elapsed monotonic time |
| Precedence | `most_restrictive_wins`, `school_app_allowed`, `exception_never_tightens`, `equal_priority_more_restrictive_exception_wins`, `higher_priority_wins_even_if_laxer` | The basic rules of §3.4 |
| Precedence, safety | `exception_relaxes_only_what_it_may_override`, `peer_exception_does_not_lift_guardian_friction`, `two_authorised_exceptions_combine` | Exceptions stay within their author's reach |
| Precedence, properties | `order_independent`, `exceptions_only_relax_within_reach` | For random inputs: storage order never matters; exceptions never tighten and never go below an untouchable rule |
| Permissions basics | `both_parents_manage_the_child`, `friends_are_capped_by_incoming_cap`, `checks_through_owner_do_not_leak_between_circles`, `circle_level_permissions_do_not_leak_to_users`, `proposed_grants_do_nothing`, `device_grants_apply_to_that_device_only`, `circle_grant_never_covers_the_grantee` | The two-parents + study-buddies example from permissions.md §9 |
| Consent and self-grant | `circle_wide_grant_needs_each_adults_acceptance`, `personal_scope_is_always_yours`, `only_reducible_permissions_can_be_reduced`, `leaving_a_circle_lifts_its_reduction`, `reductions_from_open_circles_dont_bind_managed_children` | §5.2 and §5.4 |
| Guardianship attacks | `dormant_guardian_grant_does_not_activate_when_locked`, `circle_wide_guardian_grant_never_counts`, `minors_cannot_be_guardians`, `guardian_is_never_held_over_yourself_or_an_adult`, `stale_lock_on_adult_is_ignored` | The final review's attack scenarios: you can't become a guardian by side doors |
| Directory flows | `only_guardians_lock`, `removing_locked_children_and_guardians_is_restricted`, `co_guardian_is_proposed_by_an_existing_guardian`, `can_grant_rules`, `leaving_members_get_no_new_tightenings`, `minor_without_guardian_is_capped_everywhere` | The fixed flows of permissions.md |
| Derived `managed` (ADR 0027) | `managed_is_derived_from_guardianship`, `losing_the_last_guardian_leaves_no_orphan`, `locks_lose_effect_with_the_last_guardian`, `nobody_ends_a_co_guardians_guardianship`, `co_guardian_anchored_elsewhere_keeps_guardianship`, `unlocking_a_circle_without_guardianship_grants_ends_nothing` | No orphaned managed account; one guardian can't end another's guardianship |
| Permissions, properties | `order_independent`, `open_circles_never_exceed_cap`, `invited_users_are_not_bound`, `self_permissions_only_from_self_grant`, plus `unknown_permission_names_are_ignored` | For random permission sets: order never matters, caps always hold, invitations bind nobody, self permissions only come from the self-grant |
| Core | `contract`, `wire_names` | The enforcer contract, and the JSON names on the wire (`"unifiedpush"`, `{"status":"degraded","reason":"x"}`) |

### 8.4 Not built yet

The server, sync, the SQLite store, rule specs (budget/schedule/focus),
categories and matchers, budgets, leases, debt, bypass, change requests, the
daemon, every real adapter, every UI, and `proto/`. The roadmap starts with
M0: repo/CI, licence, `proto/` schemas, and fakes for the three remaining
ports.

To run the checks:

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace
```

---

## 9. Deferred and open

**Deferred past v0** (designed for, but each needs an ADR before work
starts): votes and vetoes (approval with k > 1, `delayed_unless_vetoed`),
outgoing caps for children, OIDC group → circle mapping, `limit_count`
rules, git mode, CBOR encoding. Platforms: iOS needs a feasibility prototype
(Family Controls entitlement, opaque app tokens, threshold-only usage);
Windows comes later.

**Decisions waiting for you:**

| # | Question | Needed by |
|---|---|---|
| Q1 | **License** (MPL-2.0 throughout / AGPL server / GPL clients) | **M0** |
| Q4 | One reference table of every option's default, with reasons | M1–M2 |
| Q7 | Local IPC: JSON-RPC vs gRPC over a Unix socket | M2 |

Other open items (from [open-questions.md](open-questions.md)): the final
name, the exact preset reductions and invitation UX, reuse of
aw-server-rust, the web UI framework, token hashing (argon2id vs SHA-256 +
pepper), Linux/Android enforcement spikes, `count_once` cost, and who runs
the APNs relay. There are also small v0 items: JSON schemas first, the
matching algorithm, `DesiredState.entries` as a map, capabilities as lists,
monotonic time across restarts, the three missing fakes, and who gets
`manage_*` in a circle created without a preset.

---

## 10. Questions

These came up while writing this walkthrough. Nothing has been changed. The
first three were **confirmed by running the model code** (a throwaway probe
crate, not committed).

### Confirmed in the code

1. **`manage_grants` can create any circle-level permission, including for
   its holder.** `can_grant(a, a, Subject::Circle(c), c, {manage_rules,
   manage_settings, manage_members})` returns `true` when `a` holds only
   `manage_grants`: the "never more than you hold" bound only covers
   user-level permissions over managed users. Is `manage_grants` meant to be
   the circle super-admin permission? If not, circle-level permissions could
   be bounded by the actor's own `in_circle` permissions.
2. **A revoking grant still allows new tightenings.** permissions.md §6.4
   says no new tightening *during the cooldown*, and item 3 covers both
   leaving and revoking. `can_tighten_new` only checks the subject's
   membership status, so while Alice revokes Sam's grant (without leaving),
   Sam can still add new rules through it. Should `revoking` grants be
   excluded from new tightenings too, or does §6.4 mean leaving only?
3. ~~**Unlocking a child's last managing circle leaves an orphaned managed
   account.**~~ **Settled 2026-12-14 by
   [ADR 0027](adr/0027-derived-managed-and-own-guardianship.md).** `managed`
   is now derived from guardianship, so when the last guardian goes, by any
   path, the child becomes an unguarded minor. Settling it also uncovered
   that one guardian could end a co-guardian's guardianship by unlocking or
   removing the child. Now nobody ends someone else's guardianship.

### Spec gaps and contradictions

4. **Release sends grants "back to `proposed`"** (permissions.md §5,
   Release). In the model and in server.md, `proposed` means *the grantee*
   hasn't accepted. Subject consent is the separate `grant_acceptances`
   table. After release the user is no longer managed and has no acceptance
   rows, so their grants already stop counting until they accept. Setting
   them to `proposed` would also make the grantee re-accept. Is that
   intended?
5. **What happens to an exception when its author leaves?** Rules belong to
   their owner and survive the author (`on_author_leave = keep`), but an
   exception's `may_override` is recomputed from **its author's** current
   `loosen_rules`. So a kept exception silently stops working when its author
   leaves. Should exceptions owned by a circle carry the owner's authority,
   like approved "more time" exceptions already do?
6. **OIDC guardian link (account path 2): which circle becomes the managing
   circle?** Guardianship only counts where the child is locked. Child
   profiles use a family circle, and admin conversion names one, but "linking
   makes the account managed" doesn't say where the lock and the guardianship
   grant are created.
7. **How does an unguarded `minor` become an adult?** Release is only defined
   for managed accounts. If the minor claim is re-evaluated at every login
   (like the admin claim), it could also clear `minor` on a *managed* child,
   which contradicts "release is never automatic".
8. **architecture.md §2 enforcement loop** says `usage = local_counters +
   server_aggregates + unsynced_local`. That counts already-synced local
   usage twice. protocol.md §4 ("total as of your last acked seq + local
   usage after it") looks like the current rule; architecture.md seems
   stale.
9. **budgets.md §8** says "a self-managed user's own request follows their
   personal loosen policy" and "default policy for managed users:
   approval(1)". Per rules.md §6.1, requests are *always* approval(1), and a
   self-managed user acting on their **personal** rule makes a change, not a
   request. Suggest rewording it to the rules.md terms. Related: does an
   approved request apply at once, or then also wait for the owner's loosen
   policy? In *Accountability partners*, nobody holds `loosen_rules`, so the
   preset's "loosen 24 h" only ever affects author retractions.
10. **`ActivityEvent.at` is "stamped by the core"**, but adapters produce
    `ActivityEvent`s and must fill it. Is `at` the start or the end of the
    activity? Should the adapter-facing type drop `at` and let the core wrap
    it? (This is related to the open item on monotonic time across
    restarts.)
11. **Push alerts.** push.md sends `{ "type": "alert", "id": ... }`, but
    `PushMessage` only has `SyncNow`. Guardian phones on UnifiedPush will
    need an `Alert` variant.
12. **`DesiredState` epoch wording.** ports.rs says "ignore `(epoch,
    version)` not newer than the last applied", but the epoch is an install
    id, so it has no order. The fake (correctly, it seems) treats *any*
    different epoch as a reset. Suggest wording it that way.
13. **Locking a child uncaps every existing grant in that circle at once**,
    and makes guardianship grants count. That's by design, but the lock flow
    should probably show "locking Léo here gives Maya `loosen_rules` and
    `view_details`" before confirming.

### Nits

14. ADR 0006's "Related" link is labelled `auth.md` but points to
    permissions.md.
15. `PermissionSet` is a `u16` holding 14 permissions, so two more fit
    before it needs widening.
16. rules.md §3 says "every circle they **actively** belong to", but rules
    still apply during the `leaving` cooldown, so "effectively" matches
    permissions.md better.
