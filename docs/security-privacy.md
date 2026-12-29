# Security and privacy

## 1. Principles

- Who sees what is decided by **admins and users**, not hard-coded by the
  project ([ADR 0019](adr/0019-privacy-admin-configurable.md)). The project's
  job is to make those choices possible, visible and safe by default.
- Defaults are privacy-preserving: what is recorded in detail stays on the
  device until its user agrees to send it.
- Security is tight: least privilege everywhere, everything audited.

## 2. Collection policy

Two layers:
- **Maximum allowed**: set by the instance admin (what may ever be
  collected).
- **Collected**: set per user within that maximum, by the user, or for a
  managed user by a guardian. Turning on titles/URLs for a self-managed user
  needs that user's consent, even if someone holds `view_details` over them.

| Setting | Default (collected) |
|---|---|
| `collect.apps` | on |
| `collect.domains` | on |
| `collect.titles` | on, on the device ([ADR 0043](adr/0043-history.md)); one switch with `collect.urls` |
| `collect.urls` | on, on the device: without user name, query and fragment, except on sites the user lists |
| `collect.titles_for_categories` | per-category opt-in (e.g. titles only for "Video") |
| what leaves the device | nothing of the timeline until the user says yes, once per account ([ADR 0043](adr/0043-history.md)); then as long as they choose, with or without titles |

Filtering happens at the `ActivitySource` (never collected if disallowed).

**When nobody was there** ([ADR 0055](adr/0055-away-log.md)): the timeline has
from when to when, and whether the device was locked, its screen off, or
nobody touched it. It is kept, shared and deleted like the rest. What was
typed or clicked is never seen, only how long ago.

**Where windows are**: while a browser tab plays sound, the Mac helper tells the
daemon on the same Mac the position and size of the windows on the screen, to
work out whether the tab can be seen. It names only the browser among them and
reads no titles. Nothing of it is stored or sent.

**What Android's accessibility services see.** Two, each with its own switch
in Android's settings:
- *Clockblock* learns which app is in front. Android gives it no access to
  what is on screen.
- *Clockblock: parts of apps* tells Shorts and the home feed from the rest of YouTube
  ([ADR 0045](adr/0045-parts-of-android-apps.md)). It is off by default, and
  may read the screen. It asks only whether views with certain names are there,
  where, how large they are, and which tab is chosen, only in apps whose parts a rule or category names,
  and never what is written in them. The name of the part is all it passes on:
  to the rules, and to the timeline as part of the app's id. Where a budget
  counts videos ([ADR 0047](adr/0047-budgets-by-number-of-videos.md)), it also
  hears how far the list of videos was scrolled. It draws plain surfaces over
  parts that are blocked ([ADR 0049](adr/0049-hiding-parts-that-share-a-screen.md)).

**The camera** ([ADR 0048](adr/0048-harder-pauses.md)): Android only, and only
once the user turned on a switch or chose a code to scan. The picture is shown
while the screen is in front, and never recorded, stored or sent. Of a scanned
code a salted hash stays in the rule.

**Which videos were watched**: a budget by number needs to tell them apart, not
to know them. The browser extension and the Android service number them, and
pass on only the number. It isn't stored or sent.

**What apps that report results see and send** ([ADR 0046](adr/0046-earned-time-progress-api.md)):
an app the user allowed sends ids of results, and learns how far along the
next earned time is. The Anki add-on sends the times of today's answers, to
the clockblock on the same computer. What stays there is that they were
counted, for nine days; the server gets the count.

**What a device sends the server today**: its rules and categories
([ADR 0039](adr/0039-personal-sync.md)), and for each combined budget and
each rule that earns time, what it counted, with the start and end of each stretch
([ADR 0042](adr/0042-combined-budgets.md)), kept for 16 days; a budget with
`combined: false` sends no time. Neither names an app or site that was used.

**Once the user shares their timeline** (ADR 0043) also: each app and site
that was in front, from when to when, when nobody was there, and, unless they
leave them out, window titles and page addresses. The server keeps it for ever unless the user or
the admin chooses less, and passes it to the user's other devices, which keep
a year by default. So:
- whoever can read the server's database or its backups can read the user's
  days;
- whoever opens one of the user's devices sees what they did on the others;
- what is deleted goes from the server at once, from other devices at their
  next exchange, and from backups only when those expire.

The admin can limit how long, refuse titles, or turn it off
([server.md §5](server.md#5-configuration)). Screen time is worked out from
the timeline on each device: no totals are sent.

## 3. Visibility (permissions)

| Data | Self | Others (via grants, [permissions.md](permissions.md)) | Admin |
|---|---|---|---|
| Remaining time / budgets | ✓ | `view_usage` | configurable (default off) |
| Durations per category/app | ✓ | `view_usage` | configurable (`admin.can_view_usage`, default off) |
| Titles / URLs | ✓ | `view_details` | configurable (default off) |
| Rules and grants over you | ✓ | rules they can edit | ✓ (rules are not usage data) |
| Bypasses + reasons | ✓ | `receive_alerts` | configurable |
| Audit log | own entries, incl. every access to your data | entries about subjects they hold grants over | all |

Every view of someone else's durations/titles/URLs/bypass reasons is
**audited** and visible to the viewed user in their own audit view.

## 4. Threat model (summary)

| Threat | Mitigation |
|---|---|
| Stolen device token | Hashed storage, rotation, revocation, scoped to one device |
| Malicious/compromised client | Can only write its own device's data; server validates counters (monotonic, plausible rates) |
| User loosening own rules impulsively | Change policies (default 24 h delay on own loosening); config not writable by user on desktop |
| Managed user tampering | Service hardening, health reporting, "device stopped reporting" alerts; honest strength labels |
| Guardian overreach | Fine-grained grants, audit visible to the managed user, incoming caps for non-managing circles |
| Coercive control between adults | Consent to every grant, grants always visible, exit always possible after a bounded cooldown ([ADR 0025](adr/0025-adult-consent-and-revocation.md)) |
| Making an adult "managed" | Admin only (not configurable) |
| Admin overreach | Admin usage visibility off by default, audited |
| Server compromise | Secrets encrypted at rest (refresh tokens), DB credentials separate, minimal push payloads, optional DB encryption at rest (deployment) |
| Push relay | Opaque payloads only |
| Web attacks | CSRF tokens, strict CSP, `__Host-` SameSite cookies, input validation via OpenAPI types |
| Stolen or injected sign-in code | PKCE, state, nonce, issuer check; the callback only works in the browser that started ([ADR 0041](adr/0041-web-sign-in-and-hardening.md)) |
| Guessing enrollment codes, flooding | Limits per client address, size and time limits; only trusted proxies are believed about addresses |
| Local IPC abuse | Socket permissions; UI user can only send intents |

## 5. Secrets

- Device tokens: random 256-bit, stored as SHA-256 only
  ([ADR 0038](adr/0038-operator-bootstrap-and-token-hashing.md)).
  Enrollment codes: 40-bit, single use, short-lived, stored as SHA-256.
- Web sessions: random 256-bit, stored as SHA-256 only.
- The OIDC client secret: from the environment or a file, never logged.
- OIDC refresh tokens (later): encrypted with a server key (env/secret, rotatable).
- Client tokens in OS secure storage.

## 6. GDPR / data rights

- Export: user can download all their data (events, rollups, rules, audit).
- Erasure: admin "erase user" always available and overrides `archive`.
- Retention limits configurable; defaults documented.
- Managed users (minors): guardians (holders of `decide_data_on_removal` in a
  managing circle) exercise rights on their behalf; erasure
  request by the managed user themself still possible through the admin.
- Deployment docs include a data-processing summary admins can reuse.

## 7. Transparency on enforced devices

- clockblock is always visible on the device (tray icon / persistent
  notification). No covert mode.
- The user can always see which rules apply to them, who set them, and
  every grant held over them.
