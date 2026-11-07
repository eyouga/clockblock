# 0016 — Native push first, UnifiedPush, APNs relay

- Status: Accepted
- Date: 2026-11-06
- Related: [push.md](../push.md)

## Context
Clients already hold a connection to the server, but mobile OSes kill
background connections (Android Doze; iOS forbids background sockets).
Guardian-only phones have no enforcement service keeping the app alive.

## Decision
- Default: push over the existing WebSocket (desktop, enforced Android with
  battery optimisation exemption).
- `UnifiedPush` transport for Android devices without a persistent connection;
  distributor-agnostic (ntfy recommended for self-hosters).
- APNs via a project-run relay for iOS, later.
- Payloads minimal ("sync now"/opaque alert id).
- No ntfy/Gotify-specific integration; server monitoring via Prometheus.

## Consequences
- No extra service required for most deployments.
- iOS requires project infrastructure (relay).
