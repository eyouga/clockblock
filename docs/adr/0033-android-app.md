# 0033 — Android app: in-process core, accessibility service, Compose UI

- Status: Proposed
- Date: 2026-12-14
- Related: [ADR 0031](0031-android-mechanism.md), [ADR 0032](0032-control-center-and-local-history.md), [ADR 0029](0029-local-ipc-json-rpc.md), [client.md §6](../client.md#6-mobile)

## Context
M3 (ADR 0028) is the standalone Android client. The owner wants the same
standard as the macOS control center: a real app that shows screen time and
edits every rule, not only an enforcer. The phone runs LineageOS without
Google services; the app is sideloaded (then F-Droid). ADR 0031 chose the
AccessibilityService for detection and blocking.

## Decision
- **Core in process through UniFFI** (`mobile/`, crate `clockblock-mobile`).
  Its surface is one object: `Core.open(dbPath, essentials)`,
  `call(method, paramsJson)`, `tick()`, `flush()` and a listener for events.
  `call` runs the same methods as the desktop socket: both go through
  `core::api` (`state.level` was added for enforcers). A new method needs no
  new bindings, and the Android UI talks to the core like the Mac UI does.
- **The accessibility service hosts the loop** (refines ADR 0031): it ticks
  the core every second, reports the foreground app on each
  `TYPE_WINDOW_STATE_CHANGED` and every 5 s, and reports AFK when the screen
  is off or locked. While it is enabled the system keeps it bound, so the
  process stays alive without a foreground service (Android 14+ restricts
  long-running foreground services to declared types). Without it, the app
  still edits rules and shows past screen time, and says it is not enforcing.
- **Foreground app**: the package of the window that changed, ignoring
  keyboards and the system UI (shade, recents). Time on the block screen
  counts as this app, not as the blocked one. The service has
  `canRetrieveWindowContent=false`: it never sees content.
- **Enforcement**: block → a full-screen block screen over the app (why,
  what to do instead, bypass); leaving it (Back, "Go to the home screen")
  goes home. Pause → the same screen with a countdown and a "Continue"
  button; passing it holds until the state changes. Warn → a notification.
  Each tick re-checks the app in front, so an app that opens a second
  window right away (a splash or first-run screen) cannot slip over the
  block screen. Essentials focus mode never blocks: this app, the
  launchers, system UI, settings, the dialer, keyboards.
- **UI**: Kotlin, Jetpack Compose with Material 3, no Google Play services.
  Screens: Today, Screen Time, Rules, and More (Categories, Changes,
  Settings), with the editing model of ADR 0032 (a draft of the desired
  bundle, a dry-run review, then apply).
- **Build**: `nix develop` gives Rust with the Android targets (fenix),
  `cargo-ndk`, JDK 17 and Gradle. Gradle builds the Rust library for
  `arm64-v8a` (phones, Apple Silicon emulators) and generates the Kotlin
  bindings. The NDK comes from the Android SDK (installed by Android Studio's
  SDK manager or by the Gradle plugin, under the SDK license).
- **Data**: the same SQLite store in the app's private files.
- **Distribution**: an APK installed with `adb` for now. The release build
  is shrunk by R8 (about 7 MB instead of 23) and signed with the debug key
  until there is a release key.

## Alternatives considered
- A JNI layer written by hand: smaller, but UniFFI is the project's choice
  for mobile (AGENTS.md) and also gives Swift bindings for iOS later.
- One FFI function per method: typed, but every new method needs bindings
  in every app; the JSON surface keeps them identical to the socket.
- A foreground service hosting the loop (ADR 0031's first idea): redundant
  with the bound accessibility service, and needs a special-use type.

## Consequences
- The mobile crate opts out of the workspace's `unsafe_code = "forbid"`:
  UniFFI's generated glue needs it. Its own code has no `unsafe`.
- If the accessibility permission is revoked, nothing is tracked or
  enforced; the app shows it on Today.
- Websites on Android stay out of v0 (ADR 0031).
