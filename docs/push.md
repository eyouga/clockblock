# Push (server → device)

[ADR 0016](adr/0016-push-transports.md).

## 1. When push is needed

Most server → client messages go over the existing WebSocket. Push is only for
waking a device that is **not connected**:
- alerts to holders of `receive_alerts` (bypass used, request for more time, device stopped
  reporting, rule not enforceable),
- `sync.now` after a rule change for a sleeping mobile client.

Payloads are **minimal**: `{ "type": "sync.now" }` or
`{ "type": "alert", "id": "<opaque>" }`. The client fetches details over its
authenticated connection. Nothing sensitive goes through third parties.

## 2. Transports

| Kind | Used for | Notes |
|---|---|---|
| `native` | Desktop daemons; enforced Android devices | Existing WebSocket. Android holds it from its enforcement foreground service; app requests battery optimisation exemption |
| `unifiedpush` | Android devices without a persistent connection (typically phones that only manage others), anyone who prefers it | Distributor-agnostic: ntfy (self-hosted or ntfy.sh), NextPush, Sunup… Client registers, sends endpoint URL to server, server POSTs to it (RFC 8030 Web Push, encrypted per RFC 8291) |
| `apns` | iOS (later; the app works without, [ios.md](ios.md#syncing-in-the-background)) | Requires a project-operated **push relay** holding the APNs key; self-hosted servers forward minimal payloads to it |
| `fcm` (maybe, later) | Play Store Android builds | Same relay model; not required for v1 |

The project ships no ntfy/Gotify integration; UnifiedPush covers any
distributor. Server monitoring uses Prometheus, not push.

## 3. Server side

- `push_endpoints` per device (several allowed; e.g. native + unifiedpush).
- Dispatch order: connected WebSocket → registered push endpoints.
- Retries with backoff; endpoint removed after repeated 404/410.
- Rate limiting per device.

## 4. Desktop notifications

Local, by the `Notifier` adapter, driven by core. Not push.

## 5. Push relay (iOS, later)

Silent pushes on iOS are not guaranteed, and more than two or three an hour are
held back. They make changes arrive sooner; nothing may depend on them.

- Small stateless service run by the project (and self-hostable for those who
  build their own iOS app with their own APNs key).
- Accepts `{device_push_token, payload}` signed by the instance; payload
  limited to opaque types.
- Privacy note in docs: relay sees instance identity + device push token +
  timing, nothing else.
