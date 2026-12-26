# 0032 — Control center window, rule history and screen time on the device

- Status: Accepted
- Date: 2026-12-14
- Amended by: [0043](0043-history.md) (Screen Time comes from the timeline; the hourly counters go once both have been compared)
- Related: [ADR 0028](0028-local-first-standalone-mode.md), [ADR 0029](0029-local-ipc-json-rpc.md), [ADR 0030](0030-macos-and-firefox-mechanisms.md), [client.md](../client.md), [protocol.md §6](../protocol.md#6-local-ipc-desktop)

## Context
The first macOS build had a menu, a CLI and a YAML file to edit by hand.
The owner wants one window that shows screen time and edits everything (rules,
categories, settings, waiting changes) without leaving it. They also asked
whether rules should live in a database, for traceability.

Rules were already stored in SQLite; the YAML file is only an import/export
format. What was missing was the history of each item, and time per app and
per site (the core only counted time against budgets).

Options for the window: a local web page served by the daemon, a native
window in the menu-bar helper, or a page inside the browser extension. The
owner chose the native window.

## Decision
- **Native SwiftUI window in the macOS helper** ("control center"): Today,
  Screen Time, Rules, Categories, Changes, Settings. It opens from the menu
  bar or by opening the app again (Spotlight, Finder). While it is open the
  helper shows in the Dock.
- **Edits go through the same path as `clockblockctl apply`.** The window
  edits a draft of the *desired* bundle as JSON, so fields it has no editor
  for (custom escalation steps) survive. Saving first runs `bundle.preview`
  (a dry run that rolls back) and shows what applies now and what waits, then
  `bundle.apply`. The commitment rules are unchanged: tighten now, loosen
  after the policy delay.
- **Desired bundle = current state + waiting changes.** Editors start from
  it. Starting from the current state would withdraw every waiting change on
  the next save, since a bundle is the full desired state.
- **History table** (store schema 2): every applied change records the item,
  the definition before and after, the direction, and whether it waited. The
  Changes pane shows a field-by-field diff. Kept without limit (one row per
  change). The audit log stays for everything else.
- **Screen time on the device**: hourly counters per app, per site and in
  total (a target counts once per tick, the total counts any active source
  once). Days start at `day_start`. Category time is computed when read, so
  a new category shows past time. Kept 400 days (`screen_time_days`).

## Alternatives considered
- Local web page (daemon serves HTML on 127.0.0.1 with a token): one UI for
  macOS and Linux, reusable for the server's web UI later. Rejected by the
  owner for now; the IPC methods it would need are the same, so it stays
  possible.
- Extension page: no extra port, but only reachable from the browser.

## Consequences
- The control center is macOS-only; Linux and Android need their own (or the
  later web UI). The IPC methods (`bundle.get`, `bundle.preview`,
  `history.list`, `presets.list`, `screentime.get`) are shared.
- History starts at store schema 2: changes applied earlier are only in the
  audit log.
- A category's time in an hour is capped at that hour's total, so an app and
  a tab of the same category used together are not counted twice beyond it.
