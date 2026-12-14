# Handoff

## State (2026-12-14)

The walkthrough (`docs/walkthrough.md`) is done. ADR 0027 settled the
orphaned managed account. ADR 0028 switched to **local first**. The first
usable slice exists on macOS, standalone:

- `model/`: rule specs (budget, schedule, focus, exception), local time and
  windows, escalation, change direction, bundles and settings.
- `core/`: SQLite store, `Engine` (activity → usage, bundles as local change
  requests, bypass, desired state, explain, audit), category presets.
- `desktop/`: `clockblockd`, `clockblockctl`, `clockblock-nmh`.
- `clients/macos/`: Swift menu-bar helper (`build.sh`, no Xcode needed).
- `clients/browser/`: Zen/Firefox extension (`build.sh` → unsigned .xpi).
- `scripts/install-macos.sh`: build and install for the current user.

Tooling on the owner's Mac: no global `cargo`. Use
`nix --extra-experimental-features 'nix-command flakes' shell nixpkgs#cargo nixpkgs#rustc nixpkgs#clippy nixpkgs#rustfmt -c cargo …`.
Extension tests: `node --test clients/browser/logic.test.js`.

## Next

1. Help the owner install and dogfood on the Mac (script + the two Zen steps
   it prints); fix what comes up. Proposed ADRs 0029–0031 become Accepted
   once used.
2. M3 Android ([ADR 0031](docs/adr/0031-android-mechanism.md)): UniFFI
   bindings for `core`, Kotlin app with a foreground service, the
   AccessibilityService (window-state events only), block activity, built
   with a Nix Android SDK, sideloaded with `adb`.
3. M4 sync server ([roadmap](docs/roadmap.md)).

Small open items for v0 are in [docs/open-questions.md](docs/open-questions.md)
(debt ledger, wall-clock trust, extension signing).
