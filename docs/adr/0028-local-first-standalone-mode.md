# 0028 — Local first: standalone mode and a new platform order

- Status: Accepted
- Date: 2026-12-14
- Supersedes: [0020](0020-platform-scope.md) (order only; the platform scope is unchanged)
- Related: [roadmap.md](../roadmap.md), [client.md](../client.md), [rules.md §6](../rules.md#6-change-requests)

## Context
ADR 0020 ordered the work server → Linux → browser → Android → web UI →
macOS. Nothing would block anything until both the server and a client were
done. The owner needs the tool to concentrate, on the devices they use most:
a Mac with the Zen browser (Firefox-based) and an Android phone. Clients
already enforce locally ([0001](0001-central-server.md), AGENTS.md), so a
client can be useful before any server exists.

## Decision
- **Standalone mode.** The core runs with no server. It holds only the
  device user's **personal scope**: personal rules, categories and settings.
- Rules enter through `clockblockctl apply <bundle>` (the versioned bundle
  format of [rules.md §9](../rules.md#9-ui-export-import-git-mode)). The
  core stores them in its own SQLite database. The bundle file is input, not
  the source of truth.
- Every change goes through **local change requests** with the personal
  policy: tighten immediately, loosen after `delayed(24h)`, cancellable by
  the requester ([rules.md §6.3](../rules.md#63-policies)). Editing a file
  can't loosen anything instantly.
- Budgets, debt, bypass and audit work as specified, on one device.
  `combined` has no effect until sync exists.
- When the server exists, enrolling a standalone device keeps its personal
  rules and history and uploads them to the user's personal scope.
- **New order:** (1) core standalone + macOS helper + Firefox-family
  extension (Zen), (2) Android standalone, (3) sync server, (4) web UI and
  Linux KDE, (5) iOS prototype. Windows stays later.

## Alternatives considered
- Keep ADR 0020's order. Nothing is usable until the server, sync and a
  client all exist.
- Rules read live from a user-editable file. Loosening would be instant,
  which defeats the personal loosen delay.

## Consequences
- Usable on one device after the first milestone.
- The core needs a local change-request queue now, not only on the server.
- Standalone devices are limited to personal rules. Circles, other people and
  combined budgets come with the server.
