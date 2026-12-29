# Client

Shared Rust core with ports and adapters
([ADR 0013](adr/0013-shared-rust-core.md)), declarative enforcement
([ADR 0014](adr/0014-declarative-enforcement-capabilities.md)).

## 1. Layers

```
┌──────────────── UI (per platform, thin) ────────────────┐
│  desktop: Tauri/web UI   Android: Kotlin   iOS: Swift   │
└──────────────────────┬──────────────────────────────────┘
                       │ local IPC (desktop) / FFI (mobile)
┌──────────────────────▼──────────────────────────────────┐
│                 CORE (Rust, shared)                     │
│  local store (SQLite) · sync + handshake · rule engine  │
│  budget accounting · leases/offline · debt · bypass     │
└──┬──────────────┬──────────────┬──────────────┬─────────┘
   │              │              │              │
ActivitySource  Enforcer      Notifier     PushTransport
```

Rule: **the UI never decides**. It shows core state and sends intents.

## 2. Core responsibilities

- Local SQLite store: raw events, local rollups, cached rule set, cached
  aggregates, leases, debt view, bypass state, pending uploads.
- Categorisation using synced categories/matchers.
- Rule evaluation → `DesiredState` ([rules.md](rules.md)).
- Budget accounting, leases, offline allowance, debt ([budgets.md](budgets.md)).
- Sync and handshake ([protocol.md](protocol.md)).
- Threshold detection → notifications.
- Emergency bypass state machine.
- Test blocks: a few minutes of a stricter level on chosen targets, merged
  into the desired state, to check enforcement without a rule
  ([ADR 0034](adr/0034-test-blocks.md)).
- Capability aggregation from adapters, sent to server.
- Health aggregation from adapters, sent to server.

## 3. Local retention

- Default: a year of **detail**: which app or site was in front, from when
  to when, with window titles and page addresses. The user can change it per
  device (`off` to `forever`) and leave titles out. Beside it, when nobody was
  at the device, and why ([ADR 0055](adr/0055-away-log.md)). A shorter limit deletes a
  day later ([ADR 0043](adr/0043-history.md)). If the user shares it, this
  includes the detail of their other devices, so any day is there offline.
- **Minimum = longest active rule window** (e.g. a trimester budget forces ≥ 1
  trimester). Core enforces this floor automatically.
- Local rollups kept as long as the longest window plus one.
- Screen Time has no record of its own: it is worked out from the detail
  ([ADR 0043](adr/0043-history.md)).
- v0 standalone ([ADR 0032](adr/0032-control-center-and-local-history.md)):
  budget counters per window; the history of every applied rule, category and
  settings change (before and after), kept without limit.

## 4. Adapter interfaces

Two principles:
1. Every adapter **declares its capabilities**; core forwards them in the
   handshake so the server knows what each device can enforce.
2. Enforcement is **declarative**: core passes the desired state; adapters
   reconcile.

```rust
// ---- Shared types ----------------------------------------------

pub struct Timestamp { pub wall: UnixMillis, pub mono: MonotonicNanos }   // stamped by the core

pub enum Target {
    App { platform_id: String },          // "org.mozilla.firefox", "firefox.desktop"
    Domain { host: String },              // "youtube.com"
}

pub enum Level { Allow, Warn, Friction(FrictionKind), Block }

pub enum FrictionKind { Delay(Duration), TypePhrase(Option<String>), Scan { code, label }, Confirm } // ADR 0048

pub enum Health { Ok, Degraded(String), Broken(String) }

// ---- ActivitySource: what is the user doing? -------------------

pub struct ActivityEvent {
    pub at: Timestamp,
    pub duration: Duration,
    pub target: Target,
    pub title: Option<String>,            // only if capability + privacy policy allow
    pub url: Option<String>,
    pub state: ActivityState,             // Active | Afk | BackgroundMedia
}

pub struct SourceCapabilities {
    pub apps: bool, pub domains: bool,
    pub titles: bool, pub urls: bool,
    pub afk: bool, pub background_media: bool,
    pub precision: Precision,             // Exact | Threshold { step: Duration } (iOS)
}

#[async_trait]
pub trait ActivitySource: Send + Sync {
    fn capabilities(&self) -> SourceCapabilities;
    fn set_collection_policy(&self, policy: &CollectionPolicy);             // filter at source
    async fn run(&self, sink: mpsc::Sender<ActivityEvent>) -> Result<()>; // push-based
    async fn current(&self) -> Result<Option<ActivityEvent>>;             // snapshot
    async fn health(&self) -> Health;
}

// ---- Enforcer: make reality match the desired state ------------

// The code in core/src/ports.rs is the reference for these signatures.
pub struct DesiredState {
    pub epoch: u64,                       // core install id; a new epoch resets the comparison
    pub version: u64,                     // persisted local counter; adapter ignores (epoch, version) ≤ last applied
    pub default: Level,                   // level of anything no entry covers (Allow, stricter in focus mode)
    pub entries: Vec<Entry>,              // { target, level }: apps match their id (case-insensitive),
                                          // domains cover subdomains, a site with a path that path and
                                          // below; the most specific entry wins (host, then path)
    pub sections: Vec<String>,            // sites with a path the rules name: sources report the host plus
                                          // the longest one covering the page, never the page (ADR 0035)
    pub app_sections: Vec<String>,        // the same for apps (com.google.android.youtube/shorts, ADR 0045)
    pub video_apps: Vec<String>,          // apps in which a budget counts videos (ADR 0047)
    pub bypass: Option<ActiveBypass>,     // active emergency bypass overrides blocks
}

pub struct EnforcerCapabilities {
    pub targets: TargetKinds,             // which Target kinds it can act on
    pub levels: LevelKinds,               // which Levels it can implement
    pub strength: Strength,               // Hard | Soft | UserKillable
}

pub struct ReconcileReport {
    pub applied_version: u64,
    pub unenforced: Vec<(Target, Level, String)>,   // reason
}

#[async_trait]
pub trait Enforcer: Send + Sync {
    fn capabilities(&self) -> EnforcerCapabilities;
    async fn reconcile(&self, state: &DesiredState) -> Result<ReconcileReport>;
    async fn health(&self) -> Health;
}

// ---- Notifier: talk to the local user ---------------------------

pub struct Notification {
    pub id: NotificationId,               // same id = update in place
    pub severity: Severity,               // Info | Warning | Blocking
    pub title: String, pub body: String,
    pub actions: Vec<Action>,             // RequestBypass, RequestMoreTime, Snooze, OpenApp
}

#[async_trait]
pub trait Notifier: Send + Sync {
    fn capabilities(&self) -> NotifierCapabilities;
    async fn show(&self, n: Notification) -> Result<()>;
    async fn dismiss(&self, id: &NotificationId) -> Result<()>;
    async fn run(&self, actions: mpsc::Sender<(NotificationId, Action)>) -> Result<()>;
}

// ---- PushTransport: server → device when not connected ----------

#[async_trait]
pub trait PushTransport: Send + Sync {
    fn kind(&self) -> PushKind;           // Native | UnifiedPush | Apns
    async fn register(&self) -> Result<PushEndpoint>;
    async fn run(&self, inbox: mpsc::Sender<PushMessage>) -> Result<()>;
}
```

### Guarantees (contract tests check these)

**ActivitySource**
- Applies `CollectionPolicy` itself: titles/URLs not allowed are never
  produced.
- Emits monotonic timestamps; never invents activity.
- Precision honestly declared (`Threshold` for iOS-style reporting).

**Enforcer**
- `reconcile` is idempotent; re-applying the same version is a no-op.
- Ignores states whose `version` ≤ last applied.
- Never blocks clockblock's own UI, the emergency bypass path, OS settings
  needed to recover, or emergency calling.
- Reports every entry it could not apply in `unenforced`.
- Declares strength honestly (`UserKillable` is allowed; it is shown in UI).
- On startup, applies the last persisted `DesiredState` before network sync.

**Notifier**
- Same `id` updates in place; no duplicate spam.
- Actions are forwarded to core; the notifier decides nothing.

**PushTransport**
- Treats payloads as "wake up and sync" hints; content minimal.
- Re-registers on endpoint change and reports new endpoint to server.

Each interface ships a fake implementation in `core/testing` for tests.

## 5. Desktop daemon

- Target: runs as a system service (systemd unit / launchd daemon), separate
  system user, config and DB not writable by the logged-in user.
- v0 on macOS ([ADR 0030](adr/0030-macos-and-firefox-mechanisms.md)):
  `clockblockd` and the menu-bar helper are user LaunchAgents, strength
  `UserKillable`; data in `~/Library/Application Support/clockblock/`.
- Activity reports: each source (helper, extension) sends what is in front, also
  while nobody touches it, on every change and at least every 5 s. The core
  charges elapsed time to every budget whose targets match a target of a live
  source (each budget once per tick), while someone is there. A source silent
  for 20 s is gone; gaps longer than 5 s between ticks are not charged.
- Whether someone is there ([ADR 0055](adr/0055-away-log.md)): the helper says
  how long ago the last input was, and whether the Mac is locked or its screen
  off; the extension the same as far as it knows, for a computer without a
  helper. The extension also says which tabs play sound, and the helper, while
  one does, where the windows are. What can be seen, when someone is away and
  what that means for budgets is decided in the core
  (`engine/presence.rs`, `engine/sound.rs`).
- In standalone mode the core trusts the wall clock for windows (see
  [open-questions.md](open-questions.md)).
- The helper reads the focused window's title through the Accessibility API,
  if the user allows it and wants titles; never a browser's (ADR 0043).
- The helper's control center window shows the timeline of a day and screen
  time, and edits rules,
  categories and settings in place. It saves like `clockblockctl apply`,
  after showing what applies now and what waits
  ([ADR 0032](adr/0032-control-center-and-local-history.md)).
- Screen time ends its categories with "No category": opened, it lists the
  apps and sites in none, each with a menu to give it one. The choices gather
  in the draft and are saved by one review. Android does the same.
- Per-session helper (user agent) for things that need the user session
  (Wayland/KWin scripting, notifications). Helper talks to the daemon over the
  local socket; if the helper dies, the daemon notices (health) and restarts it.
- CLI `clockblockctl status | timeline [days ago] [--device <name>] |
  history [share | off] | explain <target> |
  apply <file> | export | pending | cancel <id> | bypass | test | log | install | uninstall |
  enroll <url> <code> | sync [status | leave]`.
- Enrolled ([ADR 0039](adr/0039-personal-sync.md)): a `sync` thread asks
  the core every 2 s whether a sync is due (every 30 s, at once after an
  edit, backing off while the server is unreachable) and runs it, then the
  same for the timeline (every 5 min, ten requests in a row at most); the
  engine stays unlocked during the network calls. A client's request that
  waits for the server is answered when it is done; the others on its
  connection don't wait for it.

## 6. Mobile

- Core embedded via UniFFI (`mobile/`). The UI and the adapters call it
  with the same JSON methods as the desktop socket (`core::api`).
- Android: the accessibility service hosts the loop (tick, foreground app,
  enforcement), so no foreground service is needed while it is enabled
  ([ADR 0033](adr/0033-android-app.md)). Syncing runs on its own handler
  thread in the app process (More → Server to join, see and leave). Once
  the server can push, the app will also request the battery optimisation
  exemption to keep the connection alive.
- A second accessibility service, off by default, tells which part of an app
  is in front, such as Shorts ([ADR 0045](adr/0045-parts-of-android-apps.md)).
  It looks for what `app_sections` names, decides nothing, and tells the first
  one, which reports and enforces `app/section`. Today says so when a rule
  names a part and it is off.
- iOS (proposed, [ADR 0054](adr/0054-ios-app.md)): nothing of ours runs while
  another app is in front, so there is no loop. The core also hands out a plan:
  the next change, and what is left of each budget. iOS wakes an extension then,
  which runs the same core for a moment ([ios.md](ios.md#4-how-it-would-work)).
- The Android app is a control center like the macOS window: Today, Screen
  Time (with the timeline of a day), Rules, and More (Categories, Changes, Settings), with the same
  review before saving ([ADR 0032](adr/0032-control-center-and-local-history.md)).

## 7. Browser extension

- Activity source: the active tab's host or section, and for the timeline
  its title and address if the core wants them; never from a private window
  ([ADR 0043](adr/0043-history.md)). Also the tabs that play sound, whether
  their window shows them, and where that window is
  ([ADR 0055](adr/0055-away-log.md)).
- Enforcer: redirect blocked domains to an extension block page with
  explanation + bypass entry point. Friction is the same page with a
  countdown; passing it holds until the state changes.
- Focus mode judges a browser's tabs, not the browser app, while its
  extension is connected (settings `browsers`); without the extension the
  browser is an app like any other.
- Talks to the local core via native messaging (desktop) — never directly to
  the server. On Android, browser coverage comes from the Android adapter.
- Capabilities declared like any adapter, attached to the device it runs on.

## 8. Enrollment

1. User (or someone with `manage_devices` over them) opens enrollment in app/web UI.
2. Server issues a one-time enrollment code (QR + short code), bound to the
   target user, short TTL.
3. Client sends code + platform + capabilities → receives device id + device
   token.
4. Token stored in OS secure storage (Keychain, Android Keystore, Secret
   Service / file readable only by daemon user). v0 keeps it in the core's
   database, which is owner-only on desktop and app-private on Android.
