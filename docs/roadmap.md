# Roadmap

Each milestone ends with docs updated and ADRs for decisions taken. Order
from [ADR 0028](adr/0028-local-first-standalone-mode.md): local first, on the
owner's devices, then the server.

## M0 — Foundations
- Repo layout, Nix dev shell, CI (fmt, clippy, tests). License decision
  ([open-questions.md](open-questions.md) Q1) before the first public release.
- `proto/`: JSON schemas for the bundle, rule specs and IPC messages, version
  constants. OpenAPI skeleton with the server (M4).
- Injectable clock, fake adapters.

## M1 — Core, standalone (macOS)
- `model`: rule specs (budget, schedule, focus, exception), categories and
  matching, windows and `day_start`, escalation, debt.
- `core`: SQLite store, bundle import as local change requests (tighten now,
  loosen after 24 h), evaluation loop → `DesiredState`, bypass, explain.
- Daemon `clockblockd` + `clockblockctl` (status, explain, apply, pending,
  cancel, bypass), JSON-RPC IPC ([ADR 0029](adr/0029-local-ipc-json-rpc.md)).
- macOS helper (Swift menu-bar app): front app, AFK, hide/quit, block window
  ([ADR 0030](adr/0030-macos-and-firefox-mechanisms.md)).
- Install command: LaunchAgents, native-messaging manifest.
- Control center window: screen time, rules editor with review before
  saving, change history ([ADR 0032](adr/0032-control-center-and-local-history.md)).
- Dogfooding on the owner's Mac.

## M2 — Browser extension (Firefox family, Zen first)
- Active tab domain, idle, block page with bypass, native-messaging host
  `clockblock-nmh` ([ADR 0030](adr/0030-macos-and-firefox-mechanisms.md)).

## M3 — Android, standalone
- UniFFI bindings, AccessibilityService adapter hosting the loop, block
  screen ([ADR 0031](adr/0031-android-mechanism.md),
  [ADR 0033](adr/0033-android-app.md)). APK, then F-Droid.
- App with the control center screens: today, screen time, rules editor
  with review, categories, changes, settings.
- Dogfooding on the owner's phone (first APK installed 2026-12-14).

## M4 — Sync server
In slices, each tested and usable on its own (proposed 2026-12-16):

1. **Skeleton** (done): `server/` crate, configuration, migrations,
   `/healthz`, `/readyz`, PostgreSQL in the dev shell and the tests,
   `proto/openapi.yaml` ([ADR 0037](adr/0037-server-stack.md)).
2. **Devices** (done): operator accounts and enrollment codes on the
   command line, enrollment, device tokens, revocation, audit log
   ([ADR 0038](adr/0038-operator-bootstrap-and-token-hashing.md)).
   **Sign-in** (done, [ADR 0041](adr/0041-web-sign-in-and-hardening.md)):
   OIDC login with the admin claim, JIT users, sessions, a minimal page to
   issue codes, limits per client address, `check`. Next: link codes (an
   operator's account gets its login), re-validation, back-channel logout.
3. **Personal sync** ([ADR 0039](adr/0039-personal-sync.md)): the personal
   scope (rules, categories, settings) on the server, changed through
   change requests with the personal policy; the first device imports its
   scope, later ones merge. Built: `POST /api/v1/sync`, enrolled mode in
   the core (outbox, adopting the server's scope), the daemon's sync
   thread and `clockblockctl enroll | sync`, More → Server on Android.
   In use on the owner's devices since 2026-12-26.
   Next: the Mac helper's view of it. HTTP polling first; `/sync/v1` and
   the handshake later.
4. **Combined budgets** ([ADR 0042](adr/0042-combined-budgets.md)). Built:
   counters with spans on every sync, time on two devices at once counted
   once, `offline_allowance: full`, "on other devices" in the apps.
   Next: leases with the strict offline allowances, once there is a
   WebSocket. Debt can wait (owner, 2026-12-26): it will follow from the
   counters like kept time ([ADR 0053](adr/0053-kept-time.md)). Earned time
   ([ADR 0046](adr/0046-earned-time-progress-api.md)) is built: by time, by an
   app's results with an [Anki add-on](../clients/anki/README.md), and kept.

   **History** ([ADR 0043](adr/0043-history.md)). Built: each device records
   what was in front, with titles and addresses; once the user said yes, the
   server keeps it for as long as the admin and they say, and every device
   shows the timeline of all of them, and Screen Time worked out from it.
   When nobody was there is in a log of its own, sound counts only where it can
   be seen, and budgets drop the last minutes before someone left
   ([ADR 0055](adr/0055-away-log.md)). Next: the web page, going back to the
   first day.
   Then, from [comparing with ActivityWatch](activitywatch-comparison.md#decisions-for-the-owner)
   (owner, 2026-12-27):
   - budgets drop the last minutes before someone was away (built);
   - settings for titles that keep changing, and for apps and sites recorded
     without titles;
   - Screen Time shows what has no category, and puts it in one (built);
   - timeline: a filter by app, site or category, then search in titles, and
     larger views (proposed: day with zoom, week, month).
5. **Directory**: circles, memberships, grants, incoming caps, effective
   permissions, child profiles, approvals, push.
6. **Packaging**: container image, built ahead of its turn to run the
   server on the owner's cluster
   ([ADR 0040](adr/0040-container-image.md)): `nix build .#server-image`,
   published on ghcr.io by GitHub for each `server-v*` tag. Next: NixOS
   module.

Scope:
- `auth`: OIDC login (web), admin claim, JIT users.
- `directory`: users, circles, memberships, grants, incoming caps, effective
  permissions, devices, enrollment codes, device tokens.
- `rules`, `changes` (`immediate`, `delayed`, `approval(k=1)`), `budgets`
  (counters, rollups, leases, debt ledger), `sync` (WebSocket, handshake,
  ruleset/aggregates/leases), `audit`, `ops`.
- Postgres migrations, partitioned events. Docker image + NixOS module.
- Enrolling a standalone device keeps and uploads its personal rules.
- Core: sync, leases, offline allowance; UnifiedPush on Android.

## Next (owner, 2026-12-29)
1. The web UI ([M5](#m5--web-ui-and-linux)).
2. Linux (M5).
3. Polish on Android and the Mac, with a simpler editor for categories.
4. iOS.

**iOS is paused until then.** It needs Apple's paid developer program, even to
run on one's own iPhone. What Apple lets an app see and block, and the plan in
slices, are in [ios.md](ios.md) ([ADR 0054](adr/0054-ios-app.md), proposed):

- Slice 0: a prototype on a real iPhone: is it woken on time, does the core fit?
- Slices 1–6: the core for iOS, with a plan instead of a loop; blocking; sync and
  combined budgets; the app; pauses; Safari.
- Slices 7–8: the APNs relay, with push; TestFlight and the store.

## M5 — Web UI and Linux
- Web UI: rule editor with templates and presets, circles with presets,
  grants and "why can X do this", devices, explain, enforceability, pending
  changes and approvals, audit, history.
- Linux KDE/Wayland adapters (spike + ADR first), NixOS module.

## M6 — Hardening and 1.0
- Root daemon on macOS, back-channel logout + re-validation, token rotation,
  GDPR export/erase, Helm chart, compatibility CI matrix, notarised macOS
  package, docs for self-hosters.

## Later
- Windows.
- Sites blocked in every browser on the Mac, by a network filter next to the
  browser extension ([platforms.md](platforms.md#macos)). Prototype and ADR
  first, once there is a paid developer account.
- Android Device Admin/Owner hardening; domains on Android.
- Parts of Android apps ([ADR 0045](adr/0045-parts-of-android-apps.md)):
  Shorts built, Reels next. Budgets by number of videos
  ([ADR 0047](adr/0047-budgets-by-number-of-videos.md)): built. Pauses that ask
  for a sentence or a code, and the camera
  ([ADR 0048](adr/0048-harder-pauses.md)): built. Hiding YouTube's home feed and
  the button to Shorts ([ADR 0049](adr/0049-hiding-parts-that-share-a-screen.md)):
  built. A counter, reminders, a widget and apps to open instead
  ([ADR 0050](adr/0050-extras-of-the-phone.md)): built. Budgets per hour
  ([ADR 0051](adr/0051-budgets-per-hour.md)): built. Do Not Disturb and black
  and white during focus ([ADR 0052](adr/0052-focus-quiet-and-gray.md)): built.
  What else we take from other blockers, in order:
  [android-blockers.md](android-blockers.md#order).
- DNS backstop adapter.
- OIDC group → circle/grant mapping.
- Votes and vetoes (`approval` with k > 1, `delayed_unless_vetoed`).
- `limit_count` rules.
