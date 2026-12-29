# 0031 — Android enforcement mechanism

- Status: Proposed
- Date: 2026-12-14
- Resolves: [open-questions.md](../open-questions.md) Q10 (for v0)
- Related: [platforms.md](../platforms.md#android), [0028](0028-local-first-standalone-mode.md)

> Amended by [0045](0045-parts-of-android-apps.md): a second service, off by
> default, may read which views are on screen. The one described here stays
> as it is.

## Context
The owner's phone runs LineageOS without Google services. The app is
distributed outside the Play Store (APK, then F-Droid), so Play's
AccessibilityService policy doesn't apply. Open-source blockers on F-Droid
(nfcGuard, Nudge, DigiPaws) use an AccessibilityService to detect the
foreground app. Polling `UsageStatsManager` instead lets a blocked app run
for up to about a second before the block appears.

## Decision
- The core is embedded through UniFFI in a Kotlin app. The accessibility
  service hosts the core's loop; no separate foreground service
  ([ADR 0033](0033-android-app.md)).
- `ActivitySource` and `Enforcer` use an **AccessibilityService** that
  listens only to `TYPE_WINDOW_STATE_CHANGED`, with
  `canRetrieveWindowContent = false`: it learns the foreground package, never
  screen content. Screen on/off and the keyguard give AFK.
- Block launches a full-screen block activity over the app (explanation, time
  left, bypass) and sends the user home. Friction shows it with a delay.
- `UsageStatsManager` is used later to cross-check, not for enforcement.
- Domains on Android are out of v0. They need either reading the browser's
  URL bar (window content) or a local VPN DNS filter. That is a separate
  ADR.

## Alternatives considered
- `UsageStatsManager` polling with an overlay. It's slower, and still needs
  the overlay permission.
- Device Owner mode. It needs a factory reset to set up; this is the later
  tamper-resistance step.

## Consequences
- The user grants the accessibility permission once. If it's revoked, health
  degrades and the app shows it.
- Android needs no network or push in standalone mode.
