# Handoff

## State (2026-12-16): working prototype

ADR 0028 switched to **local first**. Usable standalone clients exist on
macOS (with the Zen/Firefox extension) and Android, and the owner runs them
daily. Everything is merged into `main`; there is no remote yet.

Since the first clients: test blocks (ADR 0034), categories with includes,
exceptions, site sections and premade templates (ADR 0035, one file per
topic or service in `core/presets/categories/`), dev mode (ADR 0036, only in
developer builds), and an app picker that adds several apps at once and
offers premade categories.

- `model/`: rule specs (budget, schedule, focus, exception), local time and
  windows, escalation, change direction, bundles and settings.
- `core/`: SQLite store, `Engine` (activity → usage, bundles as local change
  requests, bypass, desired state, explain, audit), category presets,
  change history, hourly screen time per app and site. `core::api` holds
  the JSON methods shared by the desktop socket and the mobile bindings.

- `desktop/`: `clockblockd`, `clockblockctl`, `clockblock-nmh`.
- `clients/macos/`: Swift menu-bar helper with the control center window
  (screen time, rules editor, change history; ADR 0032). `build.sh`, no
  Xcode needed. `clockblock-helper --open` shows the window at launch.
- `clients/browser/`: Zen/Firefox extension (`build.sh` → unsigned .xpi).
- `scripts/install-macos.sh`: build and install for the current user
  (`--dev`: with dev mode, ADR 0036; Android: `-Pclockblock.dev=true`).
- `mobile/`: UniFFI crate `clockblock-mobile` (`Core.open`, `call`, `tick`,
  `flush`, listener).
- `clients/android/`: Kotlin + Compose app (ADR 0033). The accessibility
  service hosts the loop and enforces (block screen, pause countdown,
  warn notification); the UI mirrors the Mac control center.

The owner's own installs are dev builds (`--dev`, `-Pclockblock.dev=true`)
until dev mode's tools are no longer needed.

Tooling on the owner's Mac: no global `cargo`. `flake.nix` has a dev shell
with Rust (plus the Android targets), cargo-ndk, JDK 17, Gradle and node:
`nix --extra-experimental-features 'nix-command flakes' develop -c cargo …`.
Android: `cd clients/android && nix develop ../.. -c ./gradlew :app:assembleRelease`;
the NDK (27.2.12479018) is in `~/Library/Android/sdk`. Use that SDK's
`adb`: the one from nixpkgs fights it for the server. Extension tests:
`node --test clients/browser/logic.test.js`.

## Next

1. Mac control center UI rework: the owner is writing a list of how it
   should work (too many steps, unpolished, hard to understand).
2. The owner is dogfooding on the Mac and the phone. Fix what comes up.
   Proposed ADRs 0029–0031 and 0033–0036 become Accepted once used.
3. M4 sync server ([roadmap](docs/roadmap.md)).

`docs/walkthrough.md` explains the design (written before the prototype;
the specs win where they differ).

Small open items for v0 are in [docs/open-questions.md](docs/open-questions.md)
(debt ledger, wall-clock trust, extension signing).
