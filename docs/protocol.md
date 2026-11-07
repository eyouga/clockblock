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
  "features": ["debt", "schedules", "focus", "leases", "title_rules", "cbor"],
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
- **Aggregates**: for every active window of every rule applying to the
  user, the server sends the combined total **as of this device's last
  acknowledged upload seq**, plus that seq. The client adds only its local
  usage recorded after that seq. This works for both `count_each` and
  `count_once` (an interval union can't be computed by subtracting one
  device).
- **Ordering**: no global ordering assumed; counters are CRDTs; rule set
  versions monotonic.
- **Backpressure**: server may answer `retry_after`.

## 5. REST for enrollment

```
POST /api/v1/devices/enroll
  { "code": "ABCD-1234", "name": "biggie", "platform": "linux", "capabilities": {...} }
→ { "device_id": "...", "token": "...", "sync_url": "wss://.../sync/v1" }
```

- Codes are short-lived, single-use, issued in the web UI by the owner or
  anyone with `manage_devices` over them. M2 uses codes only; app login with
  PKCE comes with the mobile and desktop apps.
- **Re-enrolling or unenrolling an already enrolled device** needs local
  root/admin on the device, or a code issued by someone with `manage_devices`
  over its **current** owner. The logged-in user's `enroll` IPC intent alone is
  refused, so a child can't move their device to another account.

## 6. Local IPC (desktop)

Same message shapes where applicable, plus UI intents:
`status.get`, `explain`, `bypass.start`, `bypass.end`, `request.create`,
`notification.action`, `enroll`. Versioned with its own `ipc` protocol
version and handshake (same pattern).
