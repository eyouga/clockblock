# 0030 — macOS and Firefox-family enforcement mechanisms

- Status: Proposed
- Date: 2026-12-14
- Amended by: [0043](0043-history.md) (titles and page addresses, for the timeline), [0055](0055-away-log.md) (time without input, lock and screen apart, tabs that play and where windows are)
- Related: [platforms.md](../platforms.md), [client.md §4–§7](../client.md), [0017](0017-mechanisms-at-implementation-time.md), [0028](0028-local-first-standalone-mode.md)

## Context
The first target is a Mac (macOS 15) with the Zen browser, a Firefox
derivative. Spike on 2026-12-14 (macOS 15.8.1, Zen 1.24.2b):
- `NSWorkspace.frontmostApplication` gives the active app's bundle id, with
  no permission prompt.
- `CGEventSource.secondsSinceLastEventType` gives idle time, with no
  permission prompt.
- `NSRunningApplication.hide()` and `terminate()` on another app work with
  no permission prompt. `hide()` returned `false` while still hiding the
  app, so the result must be checked through `isHidden`.
- Zen is built with `MOZ_REQUIRE_SIGNING: false`. With
  `xpinstall.signatures.required = false`, an unsigned extension stays
  installed. Its native-messaging manifests live in
  `~/Library/Application Support/zen/NativeMessagingHosts/`.

## Decision
- **Daemon** `clockblockd` (Rust, the core) runs as a **user LaunchAgent**
  in v0, and declares its strength honestly as `UserKillable`. Moving to a
  root LaunchDaemon with a per-session helper is the hardening step.
- **macOS helper** (Swift menu-bar app, also a LaunchAgent), a JSON-RPC
  client of the daemon ([0029](0029-local-ipc-json-rpc.md)):
  - `ActivitySource`: front app bundle id (activation notifications plus a
    1 s poll), AFK from idle time. No titles in v0 (they would need the
    Accessibility or Screen Recording permission).
  - `Enforcer`: Block hides the app and shows a block window (rule, time
    left, bypass button); an app that keeps reactivating is quit. Friction
    shows the same window with a delay. Warn is a notification.
  - `Notifier`: the menu bar plus notifications.
- **Browser extension** (WebExtension, Manifest V2 with a persistent
  background page; Firefox keeps supporting MV2):
  - `ActivitySource`: the active tab's domain, window focus, and
    `browser.idle`. With site sections ([ADR 0035](0035-category-includes-templates-site-sections.md)),
    the domain plus the longest section the rules name, never the page.
  - `Enforcer`: blocked domains redirect to the extension's block page
    (explanation + bypass). Friction is the same page with a countdown.
  - It talks to the daemon only through a native-messaging host
    `clockblock-nmh` (Rust), which relays to the socket.
  - Installed unsigned in Zen (`xpinstall.signatures.required = false`).
    Signing for stock Firefox comes later.

## Alternatives considered
- Everything in Rust through `objc2` bindings. One language, but heavier
  AppKit UI code and SDK linking under Nix.
- A Screen Time / FamilyControls route. It needs an Apple entitlement and
  only fits managed accounts.
- `/etc/hosts` or DNS blocking of domains. It needs root and can't measure
  time per site, so it can't do budgets.

## Consequences
- Two processes and an extension to install. A small `install` command sets
  up the LaunchAgents and the native-messaging manifest.
- Anyone can quit the daemon in v0. Health reporting makes that visible.
