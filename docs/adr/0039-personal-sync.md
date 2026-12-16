# 0039 — Personal sync: the server holds the scope, devices edit optimistically

- Status: Proposed
- Date: 2026-12-16
- Related: [0028](0028-local-first-standalone-mode.md), [0023](0023-change-requests-and-policies.md), [0038](0038-operator-bootstrap-and-token-hashing.md), [protocol.md](../protocol.md), [rules.md §6](../rules.md#6-change-requests), [roadmap.md M4](../roadmap.md#m4--sync-server)

## Context
M4 slice 3: the owner's Mac and phone share one personal scope (rules,
categories, settings) through the server. Until now each device decided its
own changes with the personal policy (tighten now, loosen after 24 h). The
server must become the authority without making devices depend on it:
enforcement and edits must keep working offline, and nothing may loosen
instantly, not even by enrolling. The server runs on the owner's Mac for
now; the phone reaches it over home Wi-Fi when the Mac is awake, so the
phone is offline much of the day.

## Decision
- **One planner.** The diff of a desired bundle against a scope, with each
  item's direction, moves from the core's engine into `model::scope`. The
  core (standalone, and edits made on an enrolled device) and the server
  run the same code, so they always agree.
- **The server holds the personal scope**: applied items (settings,
  categories, rules with their order and budget lineage), waiting changes,
  history, and a version that grows with every change. Every change is a
  row in `change_requests`, applied ones included. Due changes are applied
  lazily, whenever the scope is read or written, so no timer is needed.
- **Devices edit optimistically.** An enrolled device judges an edit
  locally as before (a tighten applies at once, a loosen waits) and also
  queues it in an outbox, item by item: "set this item to this definition",
  or "remove it". On each sync the server judges the queued items against
  its own scope with the owner's policy, then the device replaces its scope
  with the server's. A loosen made offline therefore waits from the moment
  the server hears of it. Concurrent edits of one item: the last to reach
  the server wins, judged against what the server has, so it can never
  loosen early. The edits of one sync are judged in turn, each against the
  scope the previous ones left (a tighten then a loosen of one rule: the
  tighten applies, the loosen waits), then its cancels, then its
  apply-nows. A device cancels or applies a waiting change by the id its
  edit was sent with, or the server gave it. The scope must stay valid with every waiting change
  applied: if a sync would break that (a rule naming a removed category,
  even through a cancel), the server refuses the whole sync and says why.
- Rules keep a **budget lineage** per id, never reused, as on devices; an
  import keeps the device's lineages, so its counters stay valid.
- **Joining.** A device's first sync carries its whole scope:
  - first device of the account (the scope was never set): **import**.
    The server takes the scope as it is, waiting changes included, with
    their due times capped by the policy. Nothing changes on that device.
  - any later device: **merge**. Each of its items is a change against the
    server's scope, never a removal: items only it has are added, items that
    differ are judged (tighten now, loosen after 24 h, cancellable). Its
    waiting changes follow as changes. Both devices end with the union;
    while a looser version waits, the stricter one applies on both.
  - **Rules are told apart by lineage, not only by id.** Ids are unique
    within a device, so two devices may each have made a `budget`. A
    joining device's rule is the server's rule of the same id only if it is
    identical or has the same budget lineage (a device that left and joins
    again). Otherwise both are kept: the device's moves to a free id
    (`budget-2`), keeps its lineage (and so its usage), gets the device's
    name after its own (`Social (pixel)`), and its exceptions and waiting
    changes follow the new id. Categories of one id are still one category
    (the union of both): their ids come from their names.
  - Apps give new rules ids with a random part (`budget-k7mq2x`), so rules
    made apart do not clash in the first place, while syncing or offline.
- **Transport, v0: HTTP.** `POST /api/v1/sync` with the device token,
  answered at once. The device syncs every 30 s while it can reach the
  server, and right after each edit. Messages follow protocol.md's shapes,
  so the WebSocket (`/sync/v1`, push from the server) can carry them later.
  Changes carry ids chosen by the device, so a retry never applies twice.
- **Adopting.** After each sync the device replaces its scope, waiting
  changes and lineages with the server's, records each difference in its
  history ("… · synced"), and moves its usage counters to the server's
  lineages. Edits made while the request was under way are not
  overwritten: the device skips adopting and syncs again at once.
  Answers: `422` drops the refused edits (the next sync brings the
  server's scope back, undoing them here, with a notice); `409` sends the
  whole scope again; `401` (revoked) returns to standalone mode, rules
  kept; no answer backs off from 30 s to 5 min, edits stay queued.
- **On devices** the network call runs off the enforcement thread, with
  the engine unlocked (daemon: a thread of its own; Android: a handler
  thread in the app process). TLS is rustls with the `ring` provider,
  which cross-compiles with the Android NDK alone. Plain `http://` is
  accepted only by builds that have dev mode (a server on the home
  network); others require `https://`.
- **Dev mode** (ADR 0036) reaches the server only if the server allows it
  (`dev_mode = true`, off by default): then a device in dev mode has its
  changes applied at once (a merge's too: a joining device's looser
  versions apply at once) and can apply a waiting change now.
- Screen time and budget usage stay on each device in this slice; combined
  budgets are slice 4.

## Alternatives considered
- Edits only through the server while enrolled: simple, but the phone would
  lose rule editing whenever it is away from home, tightening included.
- Devices upload their whole desired bundle: an offline device would undo
  the other device's changes it never saw (lost updates).
- Last full upload wins, no judging on the server: a device could loosen
  the shared scope at once; the server would not be the authority.
- When the second device joins, the first device's rules win: what only the
  second had would have to be removed, which is a loosen, so it could not
  happen at once anyway; merging is simpler and loses nothing.
- A rule of the same id is the same rule, judged as a change (the first
  version of this ADR): on the owner's devices, two unrelated rules both
  named `budget` by the apps became one, and in dev mode the joining
  device's replaced the other at once. Telling rules apart by their
  targets instead would still let one schedule's hours replace another's.
- WebSocket first: server push is nicer but a held connection is more
  work on Android; a 30 s poll is enough for one person's devices.

## Consequences
- The core needs an enrolled mode: server address, token, scope version,
  an outbox, and adopting the server's scope (recorded in its history).
- A loosen made offline waits longer than 24 h by the time until the next
  sync; a tighten made offline is enforced at once on that device.
- Waiting changes the joining device had restart their 24 h.
- Combined budgets (slice 4) will key counters by the server's rule
  lineages; adopting them re-keys the device's local counters.
- The device token is kept in the core's database (owner-only file on
  desktop, app-private storage on Android), not yet in the OS key store
  ([client.md §8](../client.md#8-enrollment)).
- The phone polls every 30 s while its process lives (the accessibility
  service keeps it alive), screen off included: acceptable for a few
  devices until the server can push.
- rustls deprecates its `ring` provider for lacking post-quantum key
  exchange; switch to `aws-lc-rs` once the Android build can take it.
