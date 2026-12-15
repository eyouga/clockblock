# Handoff

## State (2026-12-14)

The walkthrough (`docs/walkthrough.md`) is done. ADR 0027 settled the
orphaned managed account. ADR 0028 switched to **local first**. Usable
standalone clients exist on macOS and Android:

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

macOS and Zen work is merged into `main`; Android is on branch `android`.

Tooling on the owner's Mac: no global `cargo`. `flake.nix` has a dev shell
with Rust (plus the Android targets), cargo-ndk, JDK 17, Gradle and node:
`nix --extra-experimental-features 'nix-command flakes' develop -c cargo …`.
Android: `cd clients/android && nix develop ../.. -c ./gradlew :app:assembleRelease`;
the NDK (27.2.12479018) is in `~/Library/Android/sdk`. Use that SDK's
`adb`: the one from nixpkgs fights it for the server. Extension tests:
`node --test clients/browser/logic.test.js`.

## Next

1. The owner is dogfooding on the Mac and the phone. Fix what comes up.
   Proposed ADRs 0029–0031 and 0033–0036 become Accepted once used.
2. M4 sync server ([roadmap](docs/roadmap.md)).

Small open items for v0 are in [docs/open-questions.md](docs/open-questions.md)
(debt ledger, wall-clock trust, extension signing).
