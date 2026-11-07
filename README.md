# clockblock

Open-source, self-hosted screen time tracking **and blocking**, with rules and
budgets synchronised across all your devices and shared with the people you
choose: your family, your partner, your friends.

> Status: **design phase**, first code in `model/` and `core/`. Most of what
> is described here is not built yet. Start with [`docs/README.md`](docs/README.md).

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
| Linux (KDE/Wayland first) | Full support, first client |
| Browsers (Firefox, Chromium) | Extension |
| Android | Full support |
| macOS | Full support |
| iOS | Best effort, after a feasibility prototype |
| Windows | Later (contributions welcome) |

## Repository layout (planned)

```
server/            # central server (Rust, PostgreSQL)
model/             # shared pure logic: permissions, precedence, time (server + client)
core/              # shared client core (Rust library + desktop daemon)
adapters/          # platform adapters (linux-kde, macos, android, ios, browser)
apps/              # thin UIs (web UI, desktop shell, Android, iOS)
extension/         # browser extension
proto/             # protocol definitions + JSON schemas
packaging/         # Dockerfile, Helm chart, NixOS module
docs/              # this design
```

## Contributing / agents

Read [`AGENTS.md`](AGENTS.md) before writing code.
