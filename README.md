# clockblock

Open-source, self-hosted screen time tracking **and blocking**, with rules and
budgets synchronised across all your devices and shared with the people you
choose: your family, your partner, your friends.

> Status: **first usable versions on macOS and Android** (standalone, each
> device on its own): on the Mac a daemon, a menu-bar helper and a
> Firefox-family (Zen) extension; on Android an app with an accessibility
> service. Both enforce your personal rules and edit them in a control
> center. The sync server and everything multi-user come next
> ([roadmap](docs/roadmap.md)). The design is in [`docs/README.md`](docs/README.md).

## Getting started (macOS)

Needs [Nix](https://nixos.org) (for the Rust toolchain) and the Xcode
Command Line Tools.

```sh
scripts/install-macos.sh                      # build, install, start
clockblockctl example > ~/clockblock.yaml     # then edit it
clockblockctl apply ~/clockblock.yaml
clockblockctl status
```

Everything is also in the **control center** window: click ◷ in the menu
bar, then *Open Clockblock…* (or open Clockblock from Spotlight). It shows
your screen time and edits rules, categories and settings in place.
`clockblockctl` is in `~/Library/Application Support/clockblock/bin/`. Stricter changes apply at once; looser ones wait 24 h
(`clockblockctl pending`, `clockblockctl cancel <id>`). The emergency bypass
(`clockblockctl bypass`, the menu bar, or the block page) always works and is
logged. To check that blocking works without touching your rules, use
*Test blocking…* on Today or `clockblockctl test example.com --app
com.apple.calculator`: a few minutes, then it ends on its own. Uninstall:
`clockblockctl uninstall`. For alpha testing, `scripts/install-macos.sh --dev`
adds dev mode (Settings → Developer): changes apply at once and budgets can
be reset, so it protects nothing while on ([ADR 0036](docs/adr/0036-dev-mode.md)).

## Getting started (Android)

Needs [Nix](https://nixos.org), the Android SDK with NDK 27.2.12479018
(Android Studio's SDK manager, in `~/Library/Android/sdk` or `$ANDROID_HOME`)
and `adb`. Android 8 or newer.

```sh
cd clients/android
nix develop ../.. -c ./gradlew :app:assembleRelease     # about 7 MB
# with dev mode: add -Pclockblock.dev=true
adb install -r app/build/outputs/apk/release/app-release.apk
```

Open Clockblock and follow the card on *Today* to turn on its accessibility
service (on Android 13+, sideloaded apps first need *Allow restricted
settings* in the app's info screen). The service only sees which app is in
front, never what is on screen. Rules are edited in *Rules*; the same
review, waiting period and emergency bypass apply as on the Mac. *Test
blocking…* on Today blocks an app for a few minutes to check it all works.

## What it does

- Tracks how time is spent on every device (apps, websites, AFK), building on
  [ActivityWatch](https://activitywatch.net).
- Enforces **budgets** ("1h of social media per day") and **schedules**
  ("no games after 22:00") on every device.
- **Combined budgets** across devices: the hour is shared between phone,
  laptop and desktop.
- **Multi-user**: families (parental controls), couples, friend groups and
  control groups, all from the same circles-and-grants model.
- **Customizable above all**: almost every behaviour is an option with a safe
  default.
- **Self-hosted**: one server you run (Docker, Helm, NixOS), login through
  your own OIDC provider.

## Platforms

| Platform | Status |
|---|---|
| macOS | Full support, first client (standalone, then synced) |
| Browsers (Firefox family incl. Zen first, then Chromium) | Extension |
| Android | Full support, second client |
| Linux (KDE/Wayland first) | Full support, after the sync server |
| iOS | Best effort, after a feasibility prototype |
| Windows | Later (contributions welcome) |

## Repository layout

```
model/             # shared pure logic: rules, precedence, permissions, time (server + client)
core/              # shared client core: SQLite store, engine, presets, adapter ports
desktop/           # clockblockd (daemon), clockblockctl (CLI), clockblock-nmh (browser host)
mobile/            # UniFFI bindings of the core for Android (and iOS later)
clients/macos/     # menu-bar helper (Swift): activity source + app enforcer
clients/android/   # Android app (Kotlin, Compose): control center + enforcer
clients/browser/   # WebExtension (Firefox family): activity source + domain enforcer
clients/anki/      # Anki add-on: cards earn time
scripts/           # install scripts
docs/              # the design (source of truth)
```

Planned: `server/` (sync server), `proto/` (schemas),
`packaging/` (Docker, Helm, NixOS).

## Contributing / agents

Read [`AGENTS.md`](AGENTS.md) before writing code.
