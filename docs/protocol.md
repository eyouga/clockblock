# Client ↔ server protocol

## 1. Transport

- HTTPS for enrollment and REST; one long-lived **WebSocket** (`/sync/v1`) per
  client for sync and server-initiated messages.
- TLS required. Auth: `Authorization: Bearer <device token>` on upgrade.
- Messages: JSON. A binary encoding (CBOR) is deferred past v0; if added, it is a negotiated feature `cbor`.
- If WebSocket cannot be held (mobile background), client syncs over
  HTTPS on push wake-ups and periodic timers.

## 2. Handshake

First message after connect.

Client → server:
```json
{
  "type": "hello",
  "protocol": { "min": "1.0", "max": "1.3" },
  "client": { "version": "0.4.2", "platform": "linux", "adapters": ["linux-kde/0.2", "browser-firefox/0.1"] },
  "features": ["debt", "schedules", "focus", "leases", "title_rules"],
  "schemas": { "rule": [1, 2], "event": [1], "bundle": [1] },
  "capabilities": {
    "source":   { "apps": true, "domains": true, "titles": true, "urls": false, "afk": true, "background_media": true, "precision": "exact" },
    "enforcer": { "targets": ["app", "domain"], "levels": ["warn", "friction", "block"], "strength": "soft" },
    "notifier": { "actions": true },
    "push":     ["native"]
  },
  "health": { "source": "ok", "enforcer": "ok" },
  "clock": { "wall": "2026-11-06T22:00:00Z", "mono_ns": 123456789 },
  "last_ruleset_version": 41,
  "pending_uploads": 120
}
```

Server → client:
```json
{
  "type": "welcome",
  "protocol": "1.3",
  "features": ["debt", "schedules", "focus", "leases"],
  "schemas": { "rule": 2, "event": 1, "bundle": 1 },
  "server": { "version": "0.5.0", "time": "2026-11-06T22:00:01Z" },
  "deprecation": { "client_unsupported_after": "0.6.0", "message": "Update soon" },
  "min_client_version": "0.3.0",
  "token_rotation": null
}
```

- Server picks the **highest common protocol** and the **intersection** of
  features (minus those disabled on the instance).
- If no common protocol or client < `min_client_version`: server sends
  `{"type":"reject","reason":"client_too_old","min":"0.3.0"}` and closes. Client
  keeps enforcing last known state and shows "update required".
- Capability and feature results feed rule enforceability
  ([rules.md](rules.md#7-enforceability-per-device)).

## 3. Messages after handshake

| Direction | Type | Purpose |
|---|---|---|
| C→S | `events.upload` | Batch of raw events (idempotent by event id) |
| C→S | `counters.upload` | Counter deltas `{rule, window, seq, seconds}` |
| C→S | `lease.request` / `lease.release` | Budget leases |
| C→S | `bypass.started` / `bypass.ended` | Emergency bypass records |
| C→S | `request.create` | Request more time / exception |
| C→S | `health.update` / `capabilities.update` | Adapter changes |
| C→S | `reconcile.report` | Unenforced entries |
| C→S | `push.register` | Push endpoint for this device |
| S→C | `ruleset` | Full or delta rule set with version |
| S→C | `aggregates` | Combined usage per active rule window |
| S→C | `lease.grant` | Lease answer |
| S→C | `debt` | Current debt per rule |
| S→C | `request.resolved` | Approval/denial |
| S→C | `device.revoked` | Device revoked |
| S→C | `sync.now` | Something changed, pull |
| both | `ping` / `pong` | Keepalive (default 30 s) |
| both | `ack` | Acknowledges by message id |

Every message: `{ "id": "<ulid>", "type": "...", "v": <schema version>, ... }`.

## 4. Sync semantics

- **Upload**: at-least-once; server dedups by event id / (device, seq).
  Client deletes from `pending_uploads` only after `ack`.
- **Rules**: server sends delta from `last_ruleset_version`, or full set if
  too old.
- **Aggregates** (over HTTP: `usage` in [§5](#personal-sync-over-http)): for every active window of every rule applying to the
  user, the server sends the combined total **as of this device's last
  acknowledged upload seq**, plus that seq. The client adds only its local
  usage recorded after that seq. This works for both `count_each` and
  `count_once` (an interval union can't be computed by subtracting one
  device).
- **Ordering**: no global ordering assumed; counters are CRDTs; rule set
  versions monotonic.
- **Backpressure**: server may answer `retry_after`.

## 5. REST for enrollment and sync

```
POST /api/v1/devices/enroll
  { "code": "ABCD-EFGH", "name": "biggie", "platform": "linux", "client_version": "0.1.0", "capabilities": {...} }
→ 201 { "device_id": "...", "user_id": "...", "token": "cbd_...", "sync_url": "wss://.../sync/v1" | null }

GET /api/v1/device          Authorization: Bearer <token>
→ 200 { "device_id", "user_id", "user_name", "name", "platform" }
```

- Codes are short-lived, single-use, issued in the web UI by the owner or
  anyone with `manage_devices` over them, or by an operator on the command
  line ([ADR 0038](adr/0038-operator-bootstrap-and-token-hashing.md)).
  Format and errors in `proto/openapi.yaml`; every failure to use a code is
  `invalid_code`. Too many attempts from one address answer
  `429 too_many_requests` with `Retry-After`. Codes only for now; app login with PKCE comes with the
  mobile and desktop apps.
- `sync_url` is null when the server has no `public_url`: the device derives
  it from the address it enrolled with (`http`→`ws`, `https`→`wss`, plus
  `/sync/v1`).
- `GET /api/v1/device` checks a token: `401 revoked` means the device was
  unenrolled, `403 user_inactive` that its account is suspended.
- **Re-enrolling or unenrolling an already enrolled device** needs local
  root/admin on the device, or a code issued by someone with `manage_devices`
  over its **current** owner. The logged-in user's `enroll` IPC intent alone is
  refused, so a child can't move their device to another account.

### Personal sync over HTTP

Until the WebSocket exists, a device syncs its personal scope with one
request ([ADR 0039](adr/0039-personal-sync.md); fields in
`proto/openapi.yaml`). Times are Unix milliseconds (`*_ms`).

```
POST /api/v1/sync           Authorization: Bearer <token>
  { "version": 12, "dev_mode": false,
    "join": { "bundle": {...}, "pending": [...], "lineages": {...} },   first sync only
    "changes": [ { "id": "<uuid>", "kind": "rule", "item_id": "social-daily",
                   "def": {...} | "remove": true, "position": 0 } ],
    "cancel": ["<uuid>"], "apply_now": ["<uuid>"],
    "usage": [ { "lineage": "<uuid>", "window_day": 20813, "generation": 0,
                 "used_ms": 1200000, "spans": [[start_ms, end_ms], ...] } ],
    "reset_usage": [ { "lineage": "<uuid>", "window_day": 20813 } ] }
→ 200 { "version": 13, "joined": "import" | "merge", "results": [ {id, status, effective_at_ms} ],
        "scope": { "bundle", "lineages", "pending" } | null, "dev_mode", "server_time_ms",
        "usage": [ {lineage, window_day, generation, used_ms, combined_ms} ],
        "history": { detail, titles, max_detail, titles_allowed, kept, version, epoch } }
```

- Every 30 s while the server is reachable, and right after an edit. Devices
  keep the connection open between syncs (up to 60 s idle): a sync with
  nothing new then takes about 1.7 KB instead of 7. If the server or a proxy
  closed it, the sync is sent again on a new one.
- **Edits are optimistic**: the device judges an edit as in standalone mode
  (a tighten applies at once, a loosen waits), queues it in an outbox, and
  sends it as a change with an id it chose. The server judges it again
  against its own scope; then the device **adopts the returned scope** and
  its waiting changes, and drops the edits it got a result for. A retried
  sync is answered as the first. The server judges a sync's `changes` in
  order, each against the scope the previous ones left, then `cancel`,
  then `apply_now` (by change id: the one the edit was sent with, or the
  `id` of a waiting change in `scope.pending`); `results` follow that order.
  If the device edited while the request was under way, it does not adopt
  the answer and syncs again at once.
- **Joining**: the first sync carries the device's whole scope. The
  account's first device imports it as it is (waiting changes keep their
  due times, within the policy). A later device merges: each of its items
  becomes a change, nothing is removed, a category both have becomes the
  union of their matchers. A rule with an id the server has, but neither
  identical nor of the same lineage (`join.lineages`), is another rule:
  both are kept, the device's under a free id (`budget-2`).
- **Combined budgets** ([ADR 0042](adr/0042-combined-budgets.md)): `usage`
  is this device's whole counter for each open window of its combined
  budgets, and for closed ones the server has not heard the end of. `spans`
  is left out when the server already has them. The answer has the same
  windows, with what the server holds for this device (`used_ms`) and for all
  of them together (`combined_ms`): the device counts `combined_ms` plus its
  own time since the request. Closed windows from which
  kept time follows ([ADR 0053](adr/0053-kept-time.md)) are asked for now and
  then. A window of an hour has a `window_hour` (0–23)
  beside its `window_day`. Windows the server doesn't know, or counters
  that can't be true, are missing from the answer; they never fail the sync.
  `reset_usage` (dev mode) drops every device's count and raises the
  window's `generation`; counts of an earlier one are ignored. A device
  sends at most 500 windows and 20 000 spans, the rest with the next sync.
  Either side may be older and not know these fields: each device then
  counts its own time.
- `409 join_required`: send `join`. `422 refused`: with every waiting
  change applied the rules would be invalid; nothing was kept, the device
  drops its edits, shows the message and syncs again. `401`: the device was
  revoked; it goes back to standalone mode, keeping its rules. No answer:
  retry after 30 s, doubling up to 5 min.

### History between devices

What was in front on each device, for the timeline of all of them
([ADR 0043](adr/0043-history.md)). Only once the account's user said yes: until
then `history.detail` in a sync's answer is null, and a device asks its user
instead of sending anything.

```
POST /api/v1/history        Authorization: Bearer <token>
  { "log": "<uuid>", "after": 1200, "since_ms": 1766700000000,
    "configure": { "detail": "forever", "titles": true },               the user's choice
    "forget": [ { "id": "<uuid>", "from_ms", "to_ms", "log"?, "target"?, "titles_only" } ],
    "stretches": [ { "id": 5, "source": "zen", "start_ms", "end_ms", "offset_secs",
                     "kind": "domain", "host": "docs.rs", "title"?, "url"?, "name"? } ],
    "away": true }
→ 200 { "status": <as in a sync>, "server_time_ms", "logs": [ {log, name, platform} ],
        "forget": [...], "stretches": [ {log, ...} ], "next": 1207, "more": false }
```

- `log` names what this installation records, and stays when it enrolls again.
- `version` counts every change of the account's history. `after` is the last
  one the device has; the answer has what came later from the other devices,
  up to `next`. With `more`, ask again at once. `since_ms` leaves out what the
  device wouldn't keep.
- At most 1000 stretches and 100 deletions a request. The server handles
  `configure` first, then `forget`, then `stretches`.
- A stretch is `(log, id, start_ms)`; sending it again with a later end moves
  the end. It ends at most 12 h after it starts and not in the future.
- A stretch of `"kind": "away"` says that nobody was at the device, with a
  `reason`: `no_input`, `locked` or `screen_off`
  ([ADR 0055](adr/0055-away-log.md)). What was in front goes on during
  `no_input`: who reads subtracts it. `away` in the request says that the device
  knows this; one that doesn't gets stretches with that time cut out. `away` in
  the status says that the server takes such stretches.
- `forget` in an answer has other devices' deletions; the device applies them
  to its own recording too.
- When `epoch` is another one than last time, the device sends all it has
  again.
- A device that doesn't know of history ignores the field in the sync; a
  server that doesn't know of it leaves it out, and devices keep their own.

## 6. Local IPC (desktop)

JSON-RPC 2.0, one object per line, over a Unix socket
([ADR 0029](adr/0029-local-ipc-json-rpc.md)). `ipc 1.0` methods:

| Method | Params → result |
|---|---|
| `ipc.hello` | `{min, max, client}` → `{version, daemon}` |
| `activity.report` | `{source, kind: app\|browser, state, targets}` → `{state_changed, titles, full_addresses, windows_of}`. An app may have its `name`. A target may have a `title` and a `url`, for the timeline; send them only while `titles` is true, never from a private window, and the query and fragment only for sites in `full_addresses`. It may have a `video`: a text of the source's own (64 bytes at most) that differs for each video, never its address or title; budgets by number count them ([ADR 0047](adr/0047-budgets-by-number-of-videos.md)). Whether someone is there and what plays: see below |
| `state.get`, `state.subscribe` | → `DesiredState`; subscribers then get `state.changed`, `notice` and `rules.changed` notifications |
| `status` | → budgets (with `videos: {used, elsewhere, limit}` instead of times if they count videos), rules in effect, `focus_changes_in_secs` (when a focus rule next begins, or the last one ends), pending changes, bypass, test, sources, `dev_mode` |
| `explain` | `{target}` → level, rules behind it, every applicable rule |
| `bundle.apply`, `bundle.preview` | `{text}` (YAML or JSON) or `{bundle}` (object) → applied / pending / withdrawn; preview is a dry run |
| `bundle.get`, `bundle.export` | → `{current, desired}` (desired = current + waiting changes); → `{text}` (YAML) |
| `history.list` | `{limit, kind?, id?}` → applied changes with definitions before and after |
| `presets.list` | → built-in category templates: `{preset, name, group, description?, matchers, excludes?, superseded?}`; pickers offer only those not `superseded` (older versions, listed so copies still name them) |
| `presets.suggest` | `{targets: [{app} \| {domain}]}` → the service templates that contain one of them, whole service first ([ADR 0035](adr/0035-category-includes-templates-site-sections.md)) |
| `screentime.get` | `{days}` or `{from, to}` (day numbers, default today), `device` as below (default `this`) → totals per day and hour, apps, sites, categories, worked out from the timeline; `devices` with their time; `recording: false` when the timeline is off, and then nothing |
| `timeline.get` | `{day, min_secs, device: this\|all\|<id>}` (default today, 0, `this`) → blocks of one app or site with start, end, titles and `device`; how many shorter ones were left out; `devices` with their time that day; `names` of apps; `away`, when nobody was there, with `reason`, if it is about one device ([ADR 0043](adr/0043-history.md)) |
| `timeline.settings` / `timeline.configure` | what this device keeps: `{keep: off\|90d\|2y\|forever, titles, full_addresses: [site], away_after_secs}` (60 to 3600: from how long without input is away, for views, past days too), and what a shorter limit is about to delete |
| `timeline.delete` | `{day}`, `{from_ms, to_ms}`, `{target}` or `{all: true}`, with `titles_only` to keep the times and `device` (default `all`) → `{deleted}`. Shared history is deleted on the server and the other devices too |
| `history.status` | whether the devices share their timelines: `{supported, outdated, asks, sharing, detail, titles, kept, devices, waiting, deletions_waiting, last_error, …}` |
| `history.configure` | `{detail?, titles?}`, for the whole account; reaches the server → `history.status` |
| `history.sync` | exchanges now, for an open timeline → `{outcome, message, again}` or null |
| `progress.ask` | `{source, name, unit}` → `{token}`, told once: an app asks to report results ([ADR 0046](adr/0046-earned-time-progress-api.md)); the user gets the notice `progress_asked` |
| `progress.report` | `{source, token, ids}` → `{approved, counts_from_ms, counted, toward: [{done, every, full}]}`: each id (up to 64 bytes, 1000 at once) counts once. Before `counts_from_ms` none are taken: send them again later. Without ids, only the answer |
| `progress.list`, `progress.approve`, `progress.remove` | → the apps with `approved`, `counts_from_ms`, `last_ms`; `{source}` |
| `pending.list`, `pending.cancel` | `{id}` |
| `pause.pass` | `{target, answer?}` → `{until_ms, state}`, or an error if it isn't the sentence or code. `answer` is what was typed or scanned; without one, the pause was waited out. `explain` says what to ask for: `pause: {kind: wait\|phrase\|scan, secs, text, label, lasts_secs}` ([ADR 0048](adr/0048-harder-pauses.md)) |
| `pause.leave` | `{target}` → `{turned_back}`: "Not now" at a pause. Counted for the day on this device; also in `status` and `explain` |
| `pause.code` | `{text}` → `{code}`: what a rule keeps of a scanned code, a salted hash |
| `bypass.start`, `bypass.end` | `{reason, duration?, targets?}` → bypass info |
| `test.start`, `test.end` | `{targets, level?, duration?}` → test info; → `{ended}` ([ADR 0034](adr/0034-test-blocks.md)) |
| `dev.get`, `dev.set` | → `{available, on}`; `{on}` turns dev mode on or off ([ADR 0036](adr/0036-dev-mode.md)) |
| `pending.apply` | `{id}` → `{applied}`: a waiting change now (dev mode) |
| `usage.reset` | `{rule?}` → `{reset}`: budgets' current day or week back to zero (dev mode) |
| `audit.list` | `{limit}` → latest entries |
| `sync.enroll` | `{url, code, name}` → `{server, device_id, user_name}`: joins a server ([ADR 0039](adr/0039-personal-sync.md)); the next sync sends this device's rules |
| `sync.now` | → `{outcome, message?, joined?, changed, again}` (`outcome`: `synced`, `offline`, `refused`, `join_required`, `revoked`, `inactive`, `failed`), or `null` while another sync runs |
| `sync.status`, `sync.leave` | → `{enrolled, server, user_name, device_name, joined, version, last_sync_ms, last_error, queued, http_allowed}`; → `{left}`: back to standalone, rules kept |

**Someone is there** ([ADR 0055](adr/0055-away-log.md)): `activity.report` may
say more, and leaves out what its source doesn't know.

| Field | Meaning |
|---|---|
| `state` | `active` or `afk`. Counts only from a source that sends neither of the next two |
| `idle_ms` | how long ago the last input was |
| `away` | nobody can be there: `locked` or `screen_off` |
| `targets` | what is in front, also without input |
| `playing` | from a browser, the tabs that play sound and aren't muted, those in `targets` too: a target each, with `active` (its window shows it), `focused` (that window is in use) and `window: {x, y, w, h}` |
| `screens` | only while the last answer named apps in `windows_of`: `{displays: [{x, y, w, h}], windows: [{x, y, w, h, app?, floating?}]}`, from front to back, in points from the top left of the main screen. `app` only for the apps named, `floating` for a window that stays above others |

`sync.enroll` and `sync.now` wait for the server (up to a minute); the
daemon serves them off its main thread and syncs on its own every 30 s.
Later: `request.create`, `notification.action`. Errors use JSON-RPC
codes plus `1` refused (bad bundle, short reason), `2` not found, `3`
unsupported version. The browser reaches the socket through the
native-messaging host `clockblock-nmh`, which relays without deciding.
