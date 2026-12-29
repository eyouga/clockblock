# Platforms

Mechanisms here are **candidates, not commitments**
([ADR 0017](adr/0017-mechanisms-at-implementation-time.md)). Before
implementing a platform: research spike → ADR → implement against the
interfaces in [client.md](client.md). Constraints listed are known risks that
affect scope.

Scope and order: [ADR 0020](adr/0020-platform-scope.md).

## Linux (first)

- **Target first:** KDE Plasma on Wayland (the maintainer's setup); X11 second;
  other compositors (GNOME, Hyprland, Sway) via separate adapters later.
- **ActivitySource candidates:** ActivityWatch's window watcher approach; KWin
  script reporting active window over D-Bus (Wayland); AFK via idle protocol
  (`ext-idle-notify-v1`) or KDE idle D-Bus.
- **Enforcer candidates:** KWin scripting (close/minimise window, overlay),
  process termination by cgroup/systemd scope for app launches
  (`systemd-run --user --scope` patterns), overlay window with block page.
- **Constraints:** Wayland window control is compositor-specific; no global
  API. Daemon runs as system service; per-session helper needed for compositor
  access.
- **Packaging:** NixOS module, Flatpak not suitable for system daemon (helper
  maybe), distro packages later.

## Browser extension

- Firefox + Chromium (Manifest V3).
- **Source:** derived from aw-watcher-web (active tab).
- **Enforcer:** `declarativeNetRequest` / tab redirect to block page.
- **Constraints:** extension can be removed/disabled; enforcer strength
  `UserKillable` unless managed via browser policy (`ExtensionInstallForcelist`
  / Firefox `policies.json`) — document how admins can force-install.
- Talks to local core via native messaging.

## Android

- **Source candidates:** `UsageStatsManager` (aw-android does this), Accessibility
  events for foreground app + browser URL bar.
- **Enforcer candidates:** AccessibilityService detecting foreground app and
  launching block activity; overlay (`SYSTEM_ALERT_WINDOW`); VPN-based local
  DNS for domains; Device Admin / Device Owner later for tamper resistance.
- **Constraints:** Google Play restricts AccessibilityService use (declaration,
  review); F-Droid distribution avoids that. Doze/background limits → foreground
  service + battery optimisation exemption. Users can disable accessibility →
  `health` degrades, server flags device.
- **Parts of apps** ([ADR 0045](adr/0045-parts-of-android-apps.md)): a second
  accessibility service, off by default, recognises them by the names and sizes
  of views (`Parts.kt`). Names change with updates of the app. It also counts
  videos, by scroll distances ([ADR 0047](adr/0047-budgets-by-number-of-videos.md)),
  and covers blocked parts that share their screen, such as a feed
  ([ADR 0049](adr/0049-hiding-parts-that-share-a-screen.md)).
- **Camera** ([ADR 0048](adr/0048-harder-pauses.md)): CameraX and ZXing, for
  codes and for seeing yourself during a pause. Optional.
- **Push:** native WebSocket on enforced devices; UnifiedPush for others.
- Maintainer runs LineageOS (degoogled) — F-Droid build is primary.

## macOS

- **Source candidates:** ActivityWatch macOS watcher (NSWorkspace / Accessibility).
- **Enforcer candidates:** Accessibility APIs to hide/terminate apps
  (`NSRunningApplication`), overlay window. For domains, a
  [content filter](https://developer.apple.com/documentation/technotes/tn3134-network-extension-provider-deployment)
  (Network Extension, a system extension since macOS 10.15): blocks sites in
  every browser, as a backstop to the extension. It sees connections, not tabs:
  no time, and paths only in WebKit browsers. It must keep nothing of what it
  sees. To test: does it get the names of sites in Chrome and Firefox. Needs an
  entitlement (on iOS paid accounts only; not confirmed for the Mac). Apple lists its Screen Time frameworks
  for iOS, iPadOS and Mac Catalyst only, not for Mac apps
  ([FamilyControls](https://developer.apple.com/documentation/familycontrols)).
- **Constraints:** notarisation, Accessibility permission prompt, launchd
  daemon + user agent split. macOS 12+ (aligned with ActivityWatch).

## iOS (later, best effort)

What Apple allows, with sources, and the plan: [ios.md](ios.md). The approach:
[ADR 0054](adr/0054-ios-app.md) (proposed). In short:

- **Only route for apps:** Screen Time frameworks (FamilyControls, ManagedSettings,
  DeviceActivity), with `individual` authorization. The user can end it in
  Settings: `UserKillable`.
- **Source:** in the EU, bundle ids, sites and hours, if the user allows it (iOS
  26.4). Elsewhere, only amounts of use reached, for apps picked by hand
  (**opaque tokens**, valid on that phone). `precision: Threshold`.
- **Enforcer:** shields over apps, sites and Apple's categories, up to 50 each.
  They stay while the app is closed.
- **Constraints:** none of our code runs while another app is in front. An
  extension with about 6 MB of memory is woken at up to 20 set times, or when an
  amount of use is reached. No background sockets; syncing works without push, and
  sooner with it (APNs relay). Paid developer account; Apple approves the
  entitlement for distribution.
- **First step:** a prototype on a real iPhone: is it woken on time, and does
  the core fit.

## Windows (later)

- No maintainer hardware; contributions welcome. Same interfaces.
- Candidates: ActivityWatch Windows watcher; process/window control via Win32;
  WFP or DNS for domains.

## DNS backstop (optional, any platform)

- Optional integration guide: per-client schedules in AdGuard Home / Blocky /
  Pi-hole driven by clockblock rules (later: an adapter that pushes domain
  blocks to a DNS server API). Network-wide, harder to bypass, coarse.
