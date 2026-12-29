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
  (`NSRunningApplication`), overlay window; Network Extension / content filter
  for domains (needs entitlement); Screen Time API (FamilyControls) on macOS for
  managed users (entitlement).
- **Constraints:** notarisation, Accessibility permission prompt, launchd
  daemon + user agent split. macOS 12+ (aligned with ActivityWatch).

## iOS (best effort, later)

- **Only route:** Screen Time frameworks (FamilyControls, ManagedSettings,
  DeviceActivity).
- **Constraints (verify in spike):**
  - Family Controls entitlement must be approved by Apple for distribution;
    paid developer account.
  - Apps/categories are **opaque tokens** chosen by the user in
    `FamilyActivityPicker`; no mapping to bundle ids → clockblock categories
    must be mapped manually on the device (UI flow: "pick the apps for
    'Social' on this iPhone").
  - Raw usage data cannot leave the device. Usage reported via DeviceActivity
    **threshold events** (e.g. every 5 min) → `precision: Threshold{5m}`;
    combined budgets approximate.
  - No background sockets; push via APNs relay only.
- **First step:** prototype entitlement + threshold reporting before committing.

## Windows (later)

- No maintainer hardware; contributions welcome. Same interfaces.
- Candidates: ActivityWatch Windows watcher; process/window control via Win32;
  WFP or DNS for domains.

## DNS backstop (optional, any platform)

- Optional integration guide: per-client schedules in AdGuard Home / Blocky /
  Pi-hole driven by clockblock rules (later: an adapter that pushes domain
  blocks to a DNS server API). Network-wide, harder to bypass, coarse.
