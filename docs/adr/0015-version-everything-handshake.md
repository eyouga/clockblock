# 0015 — Version every format; handshake negotiation

- Status: Accepted
- Date: 2026-11-06
- Related: [versioning.md](../versioning.md), [protocol.md](../protocol.md#2-handshake)

## Decision
Every format (protocol, IPC, rule schema, events, messages, DB schemas,
bundles, presets) carries a version. On connect, client sends supported
protocol range, features, schemas, capabilities; server chooses highest common
protocol and feature intersection, announces deprecations, enforces
`min_client_version`. Server supports current and previous protocol major.

## Consequences
- CI compatibility matrix.
- Rules needing missing features marked per device, never dropped silently.
