# Architecture

## 1. Components

| Component | Runs where | Language | Responsibility |
|---|---|---|---|
| `server` | Self-hosted (container / NixOS service) | Rust | Auth, users, circles and grants, devices, rules, change requests, ingest, aggregates, audit, push dispatch, REST/WebSocket API |
| `core` | Every client | Rust | Local store, sync, handshake, rule evaluation, budget accounting, leases, debt, bypass, desired state computation |
| `core-daemon` | Desktop (Linux, macOS, later Windows) | Rust | Hosts `core` as a system service; exposes local IPC API |
| `adapters/*` | Per platform | Rust / Kotlin / Swift / JS | Implement `ActivitySource`, `Enforcer`, `Notifier`, `PushTransport` |
| `apps/web` | Browser, served by server | TS (framework TBD by ADR) | Management UI: rules, circles, grants, devices, history, audit |
| `apps/desktop` | Desktop | Tauri shell around shared web UI | Local status, warnings, bypass, enrollment |
| `apps/android` | Android | Kotlin + UniFFI core | Host foreground service, UI, adapters |
| `apps/ios` | iOS | Swift + UniFFI core | Later; Screen Time extensions |
| `extension` | Firefox/Chromium | TS (derived from aw-watcher-web) | Tab activity source + domain enforcer, talks to local core |

## 2. Data flow

### Usage (client → server)
1. `ActivitySource` emits `ActivityEvent`s to core.
2. Core categorises locally (same category definitions as server), writes raw
   events and local rollups to SQLite.
3. Core updates local counters and lease consumption.
4. Sync uploads raw events (subject to privacy policy) and counter deltas.
5. Server stores events, updates rollups, recomputes aggregates.

### Rules and aggregates (server → client)
1. Rule change in UI → API → server validates (permissions, precedence,
   change policy) → new rule set version.
2. Server notifies connected clients (WebSocket) or via push transport
   ("sync now").
3. Client pulls rule set + aggregates for its user's active windows +
   refreshed leases.
4. Core recomputes `DesiredState` and hands it to the `Enforcer`.

### Enforcement loop (local, always)
```
every tick (default 5 s) or on event:
  usage   = local_counters + server_aggregates + unsynced_local
  state   = evaluate(rules, usage, schedules, exceptions, bypass, now)
  if state != last_state: enforcer.reconcile(state)
  notify on threshold crossings (warn levels)
```

## 3. Local IPC (desktop)

- Core daemon listens on a Unix socket (Linux/macOS; named pipe on Windows).
- Socket permissions: owned by the daemon's system user; the logged-in user
  gets read + "intent" access (request bypass, ack warning), not rule editing.
- Protocol: JSON-RPC 2.0 or gRPC (decide in ADR at implementation time);
  versioned like the network protocol.
- Clients of the socket: desktop UI, browser extension (through native
  messaging host), CLI (`clockblockctl`).

## 4. Mobile hosting

- Android: core embedded via UniFFI in the app; a foreground service hosts the
  enforcement loop and the server connection. Adapters in Kotlin call into
  core.
- iOS (later): no loop. Core embedded in the app and in the extension iOS wakes,
  one at a time, sharing an App Group container for SQLite. It hands out a plan
  that iOS carries out ([ADR 0054](adr/0054-ios-app.md), proposed).
  See [ios.md](ios.md).

## 5. Trust boundaries

| Boundary | Trust |
|---|---|
| OIDC provider → server | Trusted for identity and admin claim |
| Server ↔ client | Mutually authenticated by device token over TLS |
| Core ↔ local UI/extension | Local socket permissions; UI can only send intents |
| Server → push relay (APNs) | Untrusted relay: payload carries no sensitive data |

See [security-privacy.md](security-privacy.md).

## 6. Failure modes

| Failure | Behaviour |
|---|---|
| Server unreachable | Client enforces from local state + offline allowance policy |
| Clock changed on device | Monotonic time used for accounting; wall clock checked on reconnect |
| Enforcer degraded (permission revoked) | `health()` reports it; server flags device; UI shows warning |
| Client too old | Handshake rejects or degrades; UI shows "update required" |
| Rule not enforceable on device | Reported in `ReconcileReport`, shown in UI per device |
| Server DB migration | Server refuses to start on unknown future schema; migrations forward-only |
