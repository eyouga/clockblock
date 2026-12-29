# Rules

## 1. Categories and matchers

A **category** is the cross-platform unit rules apply to ("Social", "Video",
"Games", "Homework"). Each category has per-platform **matchers**:

| Matcher kind | Example | Platforms |
|---|---|---|
| `app_id` | `org.mozilla.firefox`, `com.zhiliaoapp.musically`, optionally with a part: `com.google.android.youtube/shorts` | Android (parts), iOS (bundle ids; outside the EU picked on the phone, see [ios.md](ios.md)), macOS bundle id |
| `exe` / `desktop_file` | `steam`, `org.kde.dolphin.desktop` | Linux, macOS, Windows |
| `domain` | `youtube.com` (always includes subdomains; `exact` later), optionally with a path: `instagram.com/direct` | Browser (paths), Android, DNS |
| `title_regex` | `(?i)youtube` | Desktop (if titles collected) |
| `url_regex` | `^https://www\.reddit\.com/r/.*` | Browser (if URLs collected) |

- v0 implements `app_id` and `domain`. Enforcers apply the most specific
  domain entry (longest host, then longest path), so a rule on
  `music.youtube.com` refines one on `youtube.com`.
- **Site sections** ([ADR 0035](adr/0035-category-includes-templates-site-sections.md)):
  a domain with a path covers that path and below (`instagram.com/direct`
  covers `/direct/t/1`, not `/directory`), ignoring case, query and
  fragment. The browser extension enforces with the full URL but reports
  only the host plus the longest section the rules name; the page itself
  goes to the timeline, not to rules
  ([ADR 0043](adr/0043-history.md)).
- **Parts of Android apps** ([ADR 0045](adr/0045-parts-of-android-apps.md)):
  an app id with a section (`com.google.android.youtube/shorts`) covers that
  part and what is below it; an app without one covers all its parts. The most
  specific entry wins, as for sites. Like a site's, only parts that a rule or
  category names are looked for and recorded.
- **Includes and excludes**: a category can include other categories
  (`includes: [instagram, x]`) and leave matchers out
  (`excludes: [{kind: domain, pattern: instagram.com/direct}]`). It matches
  what one of its matchers or includes matches and none of its excludes;
  an includer's excludes apply to what it includes. Includes must exist and
  never loop back.
- Categories reuse ActivityWatch's category model where possible so history
  and budgets agree.
- A target can be in several categories.
- **Templates**: community-maintained category lists, by topic (social,
  video, streaming, music, messaging, games…) and by service (Instagram, X,
  YouTube, WhatsApp…, some with sections: "Instagram, except messages",
  "Instagram messages"), shipped versioned in-repo, one file per topic or
  service (`core/presets/categories/`, with a contributor guide). Pickers
  offer the latest version of each; older ones still read. Picking one
  **copies** it into an ordinary, fully editable category, which records
  `template:` as provenance only. Clients suggest the service templates
  that contain an app or site the user adds (`presets.suggest`).
  `preset:` in a bundle reads as such a copy.
- **Import** from existing domain blocklist formats (hosts files, plain domain
  lists, AdGuard/uBlock simple domain rules) into a category's domain matchers.

## 2. Rule types

All rules have: `id`, `owner` (§3), `subject` (§3), `type`, `spec`,
`schema_version`, `enabled`, `author`, `effective_at`. The apps give a new
rule an id with a random part (`budget-k7mq2x`), so rules made on two
devices never share one ([ADR 0039](adr/0039-personal-sync.md)); files may
use any valid id.

| Type | Spec (indicative) |
|---|---|
| `budget` | `targets: [category|app|domain]`, `limit: duration, or "10 videos"` ([ADR 0047](adr/0047-budgets-by-number-of-videos.md)), `window: hour|day|week|visit|month|custom(cron/rrule, length)`, `combined: bool` (default true), `levels: escalation profile`, `overuse: report|debt`, `rollover: none|capped(d)` |
| `schedule` | `targets`, `when: rrule/time ranges`, `level: block|friction|warn` |
| `focus` | `allow_only: targets`, `when`, `level` (allowlist mode) |
| `exception` | `targets`, `when?`, `priority: int`, `overrides: [rule types or rule ids]`, `level: allow|warn` |
| `earning` | `budget: rule id`, `targets` with `every: duration`, or `results: {source, unit}` with `every: number`, `gives: duration`, `at_most: duration`, `keep?: duration` ([ADR 0046](adr/0046-earned-time-progress-api.md), [0053](adr/0053-kept-time.md)) |
| `limit_count` (later) | number of opens per window |

v0 spec details (`model/src/rules.rs`):
- `when` is a list of weekly time ranges `{days?: [mon…sun], start: "HH:MM",
  end: "HH:MM"}`: `days` are the days a range starts on (empty = every day),
  `end ≤ start` runs past midnight, `start == end` is the whole day. RRULEs
  later.
- Budget `limit`: a time, or a number of videos (`10 videos`, `1 video`). The
  last one may be watched to its end: the block starts with the next.
- Budget `window` `visit`, for videos only: starts over each time the targets
  are opened; after going over, only once they were left for 5 minutes.
- Budget `window` `hour` ([ADR 0051](adr/0051-budgets-per-hour.md)): on the
  clock's hour; a limit of time is under an hour.
- Budget `window`: `day` or `week` (Monday), both starting at `day_start`;
  `month`, `custom` and `rollover` later. `limit` reads `30m`, `1h30m`, `45s`.
- Exception `overrides`: rule types (`budget`) or rules (`{rule: id}`);
  empty = every rule in reach. `level`: `allow` (default) or `warn`.
- Schedules and focus default to `level: block`.
- `earning` doesn't restrict anything: every `every` spent on its targets,
  or of the results another app reports (`{source: anki, unit: cards}`),
  raises the limit of one budget by `gives`, up to `at_most` per window of
  that budget. Each is at least a minute, `at_most` a week or less. With
  `keep: 1h`, what is left over stays for the next windows, up to that much,
  for two weeks of days or from one week to the next. The levels
  follow the raised limit, so a budget that was used up opens again. Several
  earning rules on one budget add up. If the budget is missing or off, nothing
  is counted.

### Escalation profile
Default for budgets:
```
80%  → Warn (notification)
100% → Friction(Delay 60s) with "1 more minute" grace, once
100% + grace → Block
```
Customisable per rule; presets: `gentle` (warn only), `default`, `strict`
(block at 100%, no grace). A custom profile is a list of steps
`{percent, plus?, level}`: from `percent` of the limit plus `plus`, `level`
applies; the strictest step reached wins.

### Pauses
`friction` is a pause: the app or site opens once the user did what it asks
for ([ADR 0048](adr/0048-harder-pauses.md)).

```yaml
level: { friction: { kind: delay, ms: 60000 } }              # wait
level: { friction: { kind: type_phrase, text: "Not now" } }  # type it; without text, a default sentence
level: { friction: { kind: scan, code: "…", label: "The shampoo" } }  # scan that code; made by the app
level: { friction: { kind: confirm } }                       # only press Continue
```

The core checks the answer. Once passed, the same pause asks again after
`settings.pause.lasts` (15 min by default; longer is a `loosen`), or as soon
as a stricter level applies. Where no code can be scanned, 3 minutes of
waiting take its place.

## 3. Ownership, subjects and scopes

[ADR 0024](adr/0024-rules-owned-by-circles.md).

Every rule has an **owner** and a **subject**:

| Field | Values |
|---|---|
| `owner` | `instance`, a `circle`, or a user's `personal` scope |
| `subject` | a user, a device, or `all_members` of the owning circle |
| `author` | the user who created it (recorded, not the owner) |

- **Rules belong to their owner, not their author.** The author can leave a
  circle and the rule stays (§6.4).
- Creating a rule needs `tighten_rules` over the subject through a grant in the
  owning circle ([permissions.md](permissions.md)). Personal rules need the
  self-grant. Instance rules need admin.
- A user's effective rules = all enabled rules whose subject covers them or
  their device, from the instance, every circle they actively belong to, and
  their personal scope.

Scope order used for settings resolution and display:
```
instance → circle → personal (user) → device
```
In-app "groups" and "households" from earlier drafts are both circles.

### Settings resolution

Rule options (`day_start`, `overuse`, `offline_allowance`, escalation…) are
resolved: **rule → owner scope default → instance default**. For personal
rules the owner scope is the user. A user in several circles therefore never
gets ambiguous settings: each rule reads its own owner's defaults.

## 4. Precedence

[ADR 0010](adr/0010-rule-precedence.md).

1. **Blocks, budgets, schedules, focus: most restrictive wins.** All applicable
   rules are evaluated; the strictest resulting level for a target is used.
   Several budgets on the same target all must hold.
2. **Exceptions** are the only way to relax:
   - An exception can override a rule only if its author holds
     `loosen_rules` over the subject **through that rule's owner** (a grant in
     the rule's circle, or the self-grant for personal rules). So a child's
     exception never overrides a guardian's rule, a friend's exception can
     only override rules in circles where the friend may loosen, and admin
     exceptions can override instance rules.
   - **Per rule**: for each base rule, the exceptions that may override it are
     candidates. The highest `priority` wins; equal priority → the more
     restrictive level; still equal → lowest rule id. If the winning
     exception's level is laxer than the rule's level, it replaces that
     rule's level.
   - Then **most restrictive wins** across rules. An exception never touches
     a rule outside its author's reach.
   - The client cannot check grants, so the server ships each exception with
     `may_override: [rule lineage ids]`, recomputed whenever rules, grants or
     memberships change (and the rule set version bumps).
   - Evaluation is independent of storage order (property-tested).
3. Emergency bypass sits above everything but is time-limited and logged
   ([budgets.md](budgets.md#7-emergency-bypass)).

### Evaluation (pseudo-code)

Implemented in `model/src/precedence.rs` (bypass is applied by the core
before calling it).
```
fn evaluate(target, ctx) -> Decision {
  if ctx.bypass_active(target) { return Decision::allow_by_bypass(...) }
  let per_rule = applicable_rules(target, ctx)          // non-exception rules
      .map(|r| {
          let lvl = r.level(target, ctx);               // budgets use usage + leases
          let exc = exceptions(target, ctx)
              .filter(|e| e.may_override.contains(r.lineage))
              .max_by(priority, then strictness, then -id);
          match exc { Some(e) if lvl.stricter_than(e.level) => (e.level, [r, e]),
                      _ => (lvl, [r]) }
      });
  per_rule.max_by(strictness)                           // ties: all kept in `because`
          .unwrap_or(Allow)
}
```

## 5. Explainability

Every decision carries its **because chain**: which rules applied, which won,
which exception overrode, scope and author. Exposed in:
- the block page/overlay ("Blocked by *Social 1h/day* (circle *Family*, set
  by Bob). 0 min left. Resets at 04:00."),
- `clockblockctl explain <target>`,
- `/api/v1/devices/{id}/explain`.

## 6. Change requests

[ADR 0023](adr/0023-change-requests-and-policies.md) (supersedes
[ADR 0011](adr/0011-asymmetric-rule-changes.md)).

### 6.1 Changes and requests

Every mutation of rules, policies and settings goes through one pipeline, as
one of two kinds:

| Kind | When | How it applies |
|---|---|---|
| **Change** | The requester holds the needed permission *through the owner* (`tighten_rules` for a tighten, `loosen_rules` for a loosen, `manage_settings` for policies/settings, `forgive_debt`) | The owner's policy for that direction |
| **Request** | The requester lacks it ("more time", asking to relax a circle rule, asking a circle to lift a self-grant reduction) | Always `approval(1)` by holders of `approve_requests` *through the owner*, never the requester. No eligible approver → refused at once, with the reason |

```
ChangeRequest {
  id, kind: change | request, action, payload, schema_version,
  owner,            // scope whose policy and approvers apply
  subjects,         // users affected
  requested_by,     // user, or the `git` system actor (git mode)
  direction,        // tighten | loosen | neutral
  policy,           // copied from the owner at creation
  votes: [ { user, vote: approve | reject, at } ],
  status,           // pending | applied | rejected | cancelled | expired
  requested_at, effective_at, decided_at
}
```

**Change requests:** rule create/edit/enable/disable/retract, exceptions,
policies, circle and personal settings, circle self-grant reductions,
incoming caps and `join_approval`, more-time requests, debt forgiveness.

**Not change requests** (own flows with fixed rules,
[permissions.md](permissions.md)): grant proposals and acceptance,
invitations and memberships, locks, conversion and release of managed
accounts, exits, and the emergency bypass (never waits,
[budgets.md](budgets.md#7-emergency-bypass)).

On application, permissions are checked again; if the requester (for a
change) or the approver (for a request) no longer holds them, the CR
`expires`.

A standalone device judges its own changes. Once enrolled, the **server**
judges them for the scope it holds, with the same code
(`model::scope`); the device applies its edits optimistically and then
adopts the server's result ([ADR 0039](adr/0039-personal-sync.md)).

An approved **request** creates its effect on behalf of the owner. For
"more time", that is a time-limited exception whose `may_override` is the
owner's rules over the subject (it carries the request's authority, not the
approver's own `loosen_rules`).

### 6.2 Direction

Computed **structurally** per action, not by simulating all decisions:

| Action | Direction |
|---|---|
| Create rule, raise level, lower limit, add targets, widen schedule, enable | `tighten` |
| Retract, disable, lower level, raise limit, remove targets, narrow schedule, any exception or earning rule | `loosen` |
| Category: add matchers or includes, remove excludes (it matches more) | `tighten` if the category (or one that includes it) restricts; `loosen` if it relaxes (exception, focus allowlist, earning) |
| Category: remove matchers or includes, add excludes (it matches less) | the reverse |
| Rename, description, reorder with no effect | `neutral` |
| Mixed or unknown | `loosen` (safe default) |

`neutral` changes apply immediately.

### 6.3 Policies

Each owner scope has one policy per direction for **changes**.

| Policy | Behaviour | v1 |
|---|---|---|
| `immediate` | Applied at once | ✓ |
| `delayed(d)` | Applied after `d`; only the requester can cancel | ✓ |
| `approval(k, timeout, on_timeout)` | Applied after `k` approvals | `k = 1`; `k > 1` (votes) later |
| `delayed_unless_vetoed(d)` | Applied after `d` unless vetoed | Field reserved, later |

Safety bounds (instance settings, not overridable):
- `d ≤ policy_delay_max` (default 7 days).
- `approval` always has a `timeout` (default 72 h, max `policy_delay_max`);
  `on_timeout` defaults to `reject` for requests and `apply` for changes.
- Approvers are resolved when the vote is cast, not at creation. A policy
  whose approver set is empty is rejected when saved.
- The **personal scope** only allows `immediate` and `delayed` (it cannot be
  left, so it must never wait on other people).

Defaults:

| Scope | `tighten` | `loosen` |
|---|---|---|
| Personal | `immediate` | `delayed(24h)` |
| Family preset | `immediate` | `immediate` (only guardians hold `loosen_rules` there) |
| Peer presets | `immediate` | see [permissions.md §8](permissions.md#8-presets) |
| Requests (any scope) | — | `approval(1, 72h, reject)` |

Editing a policy is a change under the **old** policy; a laxer policy is a
`loosen`.

### Personal scope

The personal scope has exactly one member, its owner, so it never produces
requests: every edit by the owner is a change under the personal policy
(tighten immediate, loosen delayed and bounded). The author path below is the
same thing there.

### 6.4 Who can remove a rule

All paths go through the owner's policy.

| Who | How |
|---|---|
| **Author** | Can always edit or retract their own rule, even with only `tighten_rules` (fixing mistakes must be possible). Counts as a change with the owner's `loosen` policy |
| **Circle** | Anyone with `manage_rules` in the owning circle (later: a vote) |
| **Subject** | With `loosen_rules` through the owner; otherwise a request; or leaving the circle |
| **Anyone with `loosen_rules`** through the owner | Normal change |

Membership changes:
- **Subject leaves the circle:** the circle's rules stop applying to them when
  the exit takes effect (immediately for a child leaving an open circle).
- **Author leaves the circle:** circle setting `on_author_leave`: `keep`
  (default) or `retract` (as a `loosen` change).

### 6.5 Rule identity and concurrency

- A rule has a stable **`lineage_id`**; each edit creates a new revision row.
  Counters, debt, leases and `may_override` refer to the lineage, so
  tightening 60 min → 50 min keeps today's usage.
- Edits carry the rule set version they were based on; a stale edit is
  rejected with the current version (optimistic concurrency) and the UI shows
  the other person's change.

## 7. Enforceability per device

Server matches each rule against each device's declared capabilities and the
negotiated feature set. Results per (rule, device):
- `enforced`, `partially_enforced` (e.g. domains only via browser extension),
  `not_enforceable` (reason), `pending_client_update`.
Shown in the rule editor and the device page; also reported back by the
enforcer's `ReconcileReport` at runtime.

## 8. Versioning

- Rule `spec` has `schema_version`; server migrates stored rules on upgrade.
- The **rule set version** (per subject user) is monotonic and bumps on any
  change to their rules, exceptions' `may_override`, grants, memberships or
  settings. Clients sync from it.
- `DesiredState.version` is separate: a **local monotonic counter** in the
  core, **persisted in SQLite**, bumped on every new desired state (rule set
  changes, budget thresholds, schedules, bypass start/end). It is paired with
  an `epoch` (the core's install id) so a reinstalled core isn't ignored by
  adapters running in other processes.

## 9. UI, export, import, git mode

[ADR 0018](adr/0018-ui-first-rules.md).

- **UI first**: everything editable in the web UI with presets and templates
  ("Limit social media", "Bedtime", "Homework focus").
- **Export/import**: versioned bundle format (YAML or JSON), containing
  categories, matchers, rules for a scope. Import shows a diff and goes
  through the same permission checks and change requests (§6).
- **Git mode** (deferred past v0; design kept, not built): server reads bundles from a directory
  (mounted from a git checkout) on startup and reload. Scopes under git mode
  are read-only in the UI (shown as "managed by config"). Change policies
  still apply (§6).

Example bundle:
```yaml
format: clockblock.bundle/v1
owner: { kind: personal, user: alice }
categories:
  - id: social
    template: clockblock/social@1    # copied from this template (provenance only)
    matchers:
      - { kind: domain, pattern: "reddit.com" }
      - { kind: domain, pattern: "lobste.rs" }
      # …the rest of the copied list
  - id: instagram-feed
    includes: [ instagram ]          # another category (not shown)
    excludes:
      - { kind: domain, pattern: "instagram.com/direct" }
rules:
  - id: social-daily
    type: budget
    subject: { user: alice }
    schema_version: 1
    spec:
      targets: [{ category: social }]
      limit: 60m
      window: day
      combined: true
      overuse: debt
      levels: default
```

`settings` (personal scope) is optional: absent means unchanged. A bundle is
the full desired state of its scope: applying it diffs every setting,
category and rule against the current state, and each difference is a change
under the scope's policy (§6). A loosen already waiting with the same value
keeps its due time; one the bundle no longer asks for is withdrawn. YAML and
JSON read the same (enums as maps: `loosen: { delayed: 24h }`); unknown
fields are errors. In standalone mode `subject` is optional and ignored.
Example: [`desktop/examples/personal.yaml`](../desktop/examples/personal.yaml).
