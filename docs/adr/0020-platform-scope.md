# 0020 — Platform scope and order

- Status: Superseded by [0028](0028-local-first-standalone-mode.md) (order only; scope unchanged)
- Date: 2026-11-06
- Related: [platforms.md](../platforms.md), [roadmap.md](../roadmap.md)

## Decision
- Full support: Linux (KDE/Wayland first), browser extension, Android, macOS.
- iOS: best effort, after a prototype validating the Family Controls
  entitlement and threshold-based usage reporting.
- Windows: later (no test hardware).
- Order: server → Linux → browser → Android → web UI → macOS → iOS prototype.

## Consequences
- Android primary distribution via F-Droid (degoogled devices).
