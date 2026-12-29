# Handoff

## State (2026-12-29): working prototype, server in use

ADR 0028 switched to **local first**. Usable standalone clients exist on
macOS (with the Zen/Firefox extension) and Android, and the owner runs them
daily. Public since 2026-12-25 at <https://github.com/eyouga/clockblock>, with
no license yet (Q1). M4 and everything after it were merged into
`main` on 2026-12-29 (pull request 1); new work starts on a new branch from
there.

Since the first clients: test blocks (ADR 0034), categories with includes,
exceptions, site sections and premade templates (ADR 0035, one file per
topic or service in `core/presets/categories/`), dev mode (ADR 0036, only in
developer builds), and an app picker that adds several apps at once and
offers premade categories.

- `model/`: rule specs (budget, schedule, focus, exception), local time and
  windows, escalation, change direction, bundles and settings.
- `core/`: SQLite store, `Engine` (activity → usage, bundles as local change
  requests, bypass, desired state, explain, audit), category presets,
  change history, screen time per app and site. `core::api` holds
  the JSON methods shared by the desktop socket and the mobile bindings.

- `desktop/`: `clockblockd`, `clockblockctl`, `clockblock-nmh`.
- `clients/macos/`: Swift menu-bar helper with the control center window
  (screen time, rules editor, change history; ADR 0032). `build.sh`, no
  Xcode needed. `clockblock-helper --open` shows the window at launch.
- `clients/browser/`: Zen/Firefox extension (`build.sh` → unsigned .xpi).
- `clients/anki/`: Anki add-on, reports cards done (ADR 0046; `build.sh` →
  .ankiaddon).
- `scripts/install-macos.sh`: build and install for the current user
  (`--dev`: with dev mode, ADR 0036; Android: `-Pclockblock.dev=true`).
- `mobile/`: UniFFI crate `clockblock-mobile` (`Core.open`, `call`, `tick`,
  `flush`, listener).
- `clients/android/`: Kotlin + Compose app (ADR 0033). The accessibility
  service hosts the loop and enforces (block screen, pause countdown,
  warn notification); the UI mirrors the Mac control center.

- `server/`: the sync server, started 2026-12-16. Slice 1: configuration,
  PostgreSQL pool, own forward-only migrations, `/healthz`, `/readyz`
  ([ADR 0037](docs/adr/0037-server-stack.md)). Slice 2: accounts and
  enrollment codes from the command line (`user add`, `device code`),
  `POST /api/v1/devices/enroll`, device tokens, revocation, audit log
  ([ADR 0038](docs/adr/0038-operator-bootstrap-and-token-hashing.md)).
  Slice 3: personal scopes and `POST /api/v1/sync` (import, merge, change
  requests judged with `model::scope`, lazy due changes, dev mode behind
  the server's `dev_mode`; [ADR 0039](docs/adr/0039-personal-sync.md)),
  and the devices' side: enrolled mode in the core
  (`core/src/engine/sync.rs` sans-IO, `core/src/sync.rs` HTTP with ureq),
  `clockblockctl enroll <url> <code>` and `sync [status|leave]`, the
  daemon's sync thread, More → Server on Android.
  `server/src/scope/device_tests.rs` runs two real cores against the
  server.
  `proto/openapi.yaml` lists the routes; a test keeps the two in step.
  Web sign-in ([ADR 0041](docs/adr/0041-web-sign-in-and-hardening.md)):
  `server/src/auth/oidc.rs` (any OIDC provider, by the standards),
  `auth/session.rs`, `web.rs` (one page: devices and codes), `net.rs`
  (limits per client address, headers), `check.rs`. Tests use the provider in
  `server/src/testing/idp.rs`, which can misbehave. The owner's own provider
  is Authelia: no back-channel logout
  ([ADR 0007](docs/adr/0007-device-tokens-and-deprovisioning.md)), so
  re-validation will have to cover removed people.
  Slice 4, combined budgets
  ([ADR 0042](docs/adr/0042-combined-budgets.md)): `model/src/usage.rs` (the
  logic), `server/src/budgets.rs`, and `take_usage`/`usage_payload` in
  `core/src/engine/sync.rs`. Needs a server and clients newer than 0.0.3.
  `nix build .#server-image` makes the container image (ADR 0040); a
  `server-v*` tag publishes it. How a cluster deploys it isn't in
  this repository.
  In use since 2026-12-26: the owner signs in on the web, and their
  Mac and phone sync with it.

Since 2026-12-29, what other Android blockers do and we take over
([android-blockers.md](docs/android-blockers.md), ADRs 0045–0053). In server
0.0.6 and on the owner's Mac and phone since 2026-12-29:
- parts of apps, and covering those that share a screen
  (`clients/android/…/Parts.kt`, `PartsService.kt`, `Covers.kt`; the parts are
  in `core/presets/categories/`). Built for YouTube;
- budgets by number of videos (`core/src/engine/videos.rs`) and per hour;
- harder pauses: a sentence, a code to scan, the camera as a mirror
  (`core/src/engine/pauses.rs`);
- earned time, by time and by results of other apps, and kept time
  (`Ruleset::earnings` in `model/src/rules.rs`, `core/src/engine/progress.rs`);
- settings of the phone alone: counter, reminders, widget, apps to open
  instead (`Extras.kt`), Do Not Disturb and black and white during focus
  (`FocusMode.kt`).

**Order of updates**: the server first (it refuses rules it can't read), then
every device, and only then rules that use any of this. A device older than
0.0.6 stops syncing at such a rule until it is updated.

The owner's own installs are dev builds (`--dev`, `-Pclockblock.dev=true`)
until dev mode's tools are no longer needed.

Tooling on the owner's Mac: no global `cargo`. `flake.nix` has a dev shell
with Rust (plus the Android targets), cargo-ndk, JDK 17, Gradle and node:
`nix --extra-experimental-features 'nix-command flakes' develop -c cargo …`.
Android: `cd clients/android && nix develop ../.. -c ./gradlew :app:assembleRelease`;
the NDK (27.2.12479018) is in `~/Library/Android/sdk`. Use that SDK's
`adb`: the one from nixpkgs fights it for the server. Extension tests:
`node --test clients/browser/logic.test.js`. Server tests start their own
PostgreSQL from the dev shell; to run the server by hand:
`nix develop -c scripts/dev-postgres.sh start`, then
`cargo run -p clockblock-server -- serve --migrate` with the printed
`CLOCKBLOCK_DATABASE_URL`.

## Next

1. History ([ADR 0043](docs/adr/0043-history.md)). Steps 1 to 3 are built:
   devices record detail (`core/src/engine/timeline.rs`, store schema 6), show
   a day (`CCTimeline.swift`, `ui/Timeline.kt`), and share it through the
   server once the user said yes: `model/src/history.rs` (format, how a
   deletion cuts), `server/src/history.rs`, `core/src/engine/history.rs`.
   `server/src/history/device_tests.rs` lets three devices record, delete and
   exchange at random: run it after any change there. It needs server
   0.0.5. Of step 4 the devices' part is done: Screen Time is worked out from
   the detail (`core/src/engine/screentime.rs`), and the hourly counters it
   was compared with are gone (store schema 8). They agreed within 0.11 %, the
   timeline a few seconds an hour lower, as it leaves out visits under 1 s.
   Going quickly through pages of one site loses more (25 s in one hour): each
   page is too short, though the site stays. Fix it with the limit on changing
   titles. Step 5 is built too ([ADR 0055](docs/adr/0055-away-log.md), in no
   release yet, store schema 9, server migration 10): when nobody was there is
   in the same table as a third kind of stretch (`model/src/away.rs`), sound
   counts where it can be seen (`core/src/engine/sound.rs`), and budgets hold
   the time since the last input until they are sure
   (`core/src/engine/presence.rs`). **Update the server first**: an old one
   takes no time away, so other devices would count it as use. **To try on the
   owner's Mac**: a video in a visible window beside another app, a floating
   one, two screens, lock and unlock. Then the time away of the owner's
   ActivityWatch history can be added, once by hand. Next is the web page, then
   slice 5; debt can wait. The owner's ActivityWatch history is in the timeline
   since 2026-12-26, imported once by hand; keep its database, the time away is
   only there.
   Combined budgets are in use on the owner's server (0.0.6), Mac and phone
   since 2026-12-26. Since 0.0.5 the server also waits for its database
   when it starts, and logs why it can't reach it. Also open on the server:
   link codes and re-validation (ADR 0041), and the Mac helper's view of
   syncing.
2. Alpha releases ([ADR 0044](docs/adr/0044-alpha-releases.md)): the workflow
   builds everything; the first tag `apps-v0.0.6` waits for the owner's
   Android signing key (two repository secrets) and the license (Q1).
3. The order from here (owner, 2026-12-29): the web UI, then Linux, then polish
   on Android and the Mac, then iOS. Part of the polish is the editor for
   categories, which the owner wants reworked: a category as a name and a list,
   and a service such as Instagram as one item that can be split into its uses.
   iOS is paused. Its plan is in [docs/ios.md](docs/ios.md) and ADR 0054
   (proposed). It starts with a prototype on a real iPhone, for which the owner
   will join Apple's paid developer program.
4. Instagram's parts (Reels, friends' videos, feed, Explore): they need a look
   at a phone with an account, with the owner
   ([ADR 0045](docs/adr/0045-parts-of-android-apps.md)).
5. Mac control center UI rework: the owner is writing a list of how it
   should work (too many steps, unpolished, hard to understand).
6. The owner is dogfooding on the Mac and the phone. Fix what comes up.
   Proposed ADRs 0029–0031 and 0033–0039 become Accepted once used.

`docs/walkthrough.md` explains the design (written before the prototype;
the specs win where they differ).

Small open items for v0 are in [docs/open-questions.md](docs/open-questions.md)
(debt ledger, wall-clock trust, extension signing).
