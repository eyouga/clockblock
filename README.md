# clockblock

Open-source, self-hosted screen time tracking **and blocking**, with rules and
budgets synchronised across all your devices and shared with the people you
choose: your family, your partner, your friends.

> Status: **working prototype on macOS and Android**: on the Mac a daemon, a
> menu-bar helper and a Firefox-family (Zen) extension; on Android an app with
> an accessibility service. Both enforce your personal rules and edit them in a
> control center, on their own or together: with the **sync server**, one
> person's devices share rules, budgets and history. Still to come: a web UI,
> Linux, everything for several people, and iOS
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
front, never what is on screen. A second one, off unless you turn it on, tells
parts of an app apart, such as YouTube Shorts: it looks at which views are on
screen, only in apps your rules name a part of, and never at what is written
in them. Rules are edited in *Rules*; the same
review, waiting period and emergency bypass apply as on the Mac. *Test
blocking…* on Today blocks an app for a few minutes to check it all works.

## Getting started (server)

Optional: every client also works alone. The server is one program and a
PostgreSQL database, as a container image
(`ghcr.io/eyouga/clockblock-server`) or built from here. How to configure and
run it: [docs/server.md](docs/server.md) and
[docs/packaging.md](docs/packaging.md). Then join each device with a code, from
the server's web page or `clockblock-server device code`: on the Mac
`clockblockctl enroll <url> <code>`, on Android *More → Server*.

Update the server before the devices, and all of them before you use a new kind
of rule: an older one can't read it.

## What it does

- Tracks how time is spent on every device (apps, websites, AFK), building on
  [ActivityWatch](https://activitywatch.net).
- Enforces **budgets** ("1h of social media per day", "10 min an hour", "5
  Shorts") and **schedules** ("no games after 22:00") on every device, for whole
  apps, sites, or a part of them.
- **Combined budgets** across devices: the hour is shared between phone,
  laptop and desktop.
- **Earned time**: reading or finished Anki cards can add to a budget.
- **Multi-user** (planned): families (parental controls), couples, friend groups and
  control groups, all from the same circles-and-grants model.
- **Customizable above all**: almost every behaviour is an option with a safe
  default.
- **Self-hosted**: one server you run, login through your own OIDC provider.

## Platforms

| Platform | Status |
|---|---|
| macOS | Works, alone or synced |
| Browsers | Extension for the Firefox family (incl. Zen); Chromium later |
| Android | Works, alone or synced |
| Linux (KDE/Wayland first) | Planned, full support |
| iOS | Later, best effort: Apple decides what an app may block ([plan](docs/ios.md)) |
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
server/            # sync server (axum, PostgreSQL)
proto/             # OpenAPI description of the server's API
scripts/           # install scripts
docs/              # the design (source of truth)
```

## Contributing / agents

Read [`AGENTS.md`](AGENTS.md) before writing code.
