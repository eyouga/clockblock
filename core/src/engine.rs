//! The standalone engine ([ADR 0028](../../docs/adr/0028-local-first-standalone-mode.md)).
//!
//! Holds the personal scope (settings, categories, rules), counts usage from
//! activity reports, applies bundles as local change requests (tighten now,
//! loosen after the policy delay), handles the emergency bypass, and keeps
//! the [`DesiredState`] adapters enforce. Synchronous and single-threaded:
//! the daemon owns it behind a lock and calls [`Engine::tick`] every second.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use clockblock_model::away::AwayReason;
use clockblock_model::bundle::{BUNDLE_FORMAT, Bundle, Owner, Settings};
use clockblock_model::category::{self, Categories, Category, CategoryId};
use clockblock_model::change::Direction;
use clockblock_model::duration_text;
use clockblock_model::ids::LineageId;
use clockblock_model::level::Level;
use clockblock_model::localtime::{LocalDateTime, VISIT, Window, iso_date, next_change};
use clockblock_model::rules::{
    EvalContext, Measure, OutcomeDetail, Rule, RuleDef, RuleKind, RuleOutcome, RuleSpec, Ruleset,
};
use clockblock_model::scope::{self, Desired, Plan, Scope};
use clockblock_model::target::{normalize_app, normalize_site, split_site};
use clockblock_model::time::{Clock, MonotonicNanos, Timestamp, UnixMillis};
use clockblock_model::usage::Counter;

use crate::ports::{ActiveBypass, ActivityState, DesiredState, Entry, Target, most_specific};
use crate::presets;
use crate::store::{
    BypassRow, HistoryRow, ItemKind, OutboxRow, PendingRow, SharedUsage, Store, UsageRow,
};

mod history;
mod pauses;
mod presence;
mod progress;
mod screentime;
mod sound;
mod sync;
mod timeline;
mod videos;
pub use history::{Device, HISTORY_EVERY, HistoryOutgoing, HistoryReport, HistoryStatus};
pub use pauses::{PassInfo, PauseTask, code_of};
pub use progress::{ProgressApp, ProgressReport, Toward};
pub use sound::{Playing, Rect, ScreenWindow, Screens};
pub use sync::{
    Enrollment, MAX_BACKOFF, Outgoing, SYNC_EVERY, SyncOutcome, SyncReport, SyncStatus,
    clean_server_url,
};
pub use timeline::{
    AwayBlock, Block, Deletes, Deletion, Line, Shown, Timeline, TimelineChange, TimelineDevice,
    TimelineSettings, Whose,
};

#[derive(Debug, thiserror::Error)]
pub enum EngineError {
    #[error("storage: {0}")]
    Store(#[from] rusqlite::Error),
    #[error("{0}")]
    Bundle(String),
    #[error("{0}")]
    Bypass(String),
    #[error("{0}")]
    Test(String),
    #[error("{0}")]
    Timeline(String),
    #[error("{0}")]
    Progress(String),
    #[error("{0}")]
    Pause(String),
    #[error("{0}")]
    NotFound(String),
    /// A developer tool used outside dev mode, or in a build without it.
    #[error("{0}")]
    Dev(String),
}

pub type Result<T> = std::result::Result<T, EngineError>;

/// Platform facts the engine cannot know by itself.
#[derive(Debug, Clone)]
pub struct EngineConfig {
    /// Apps focus mode never blocks: OS essentials and clockblock's own UI.
    pub essentials: Vec<String>,
    /// A source not heard from for this long is considered gone.
    pub source_timeout: Duration,
    /// Longest gap charged as usage between two ticks (sleep, stalls).
    pub max_tick: Duration,
    /// How often usage counters are written to disk.
    pub flush_every: Duration,
}

impl Default for EngineConfig {
    fn default() -> Self {
        Self {
            essentials: Vec::new(),
            source_timeout: Duration::from_secs(20),
            max_tick: Duration::from_secs(5),
            flush_every: Duration::from_secs(15),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceKind {
    /// Reports the foreground app (macOS helper, Android service).
    #[default]
    App,
    /// Reports the active tab's domain (browser extension).
    Browser,
}

/// The current activity seen by one source. Sources report on every change
/// and at least every few seconds; the targets count until the next report.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ActivityReport {
    pub source: String,
    pub kind: SourceKind,
    pub state: ActivityState,
    /// What is in front, also while nobody touches the device.
    #[serde(default)]
    pub targets: Vec<Shown>,
    /// How long ago the last input was, from a source that knows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub idle_ms: Option<u64>,
    /// Nobody can be there, and why.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub away: Option<AwayReason>,
    /// Tabs that play sound, those in `targets` too (ADR 0055).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub playing: Vec<Playing>,
    /// Where windows are, if asked ([`Engine::wants_windows`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub screens: Option<Screens>,
}

#[derive(Debug, Clone)]
struct SourceState {
    kind: SourceKind,
    state: ActivityState,
    /// What rules and budgets see.
    targets: Vec<Target>,
    /// The same, as the timeline keeps it.
    shown: Vec<Shown>,
    playing: Vec<Playing>,
    windows: Vec<sound::BrowserWindow>,
    seen: MonotonicNanos,
}

/// Something the user should be told about (adapters' `Notifier`).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum Notice {
    /// A budget reached a stricter level.
    Budget {
        rule: String,
        name: String,
        level: Level,
        /// `None` also if it counts videos.
        left_secs: Option<u64>,
        /// The limit of a budget that counts videos (ADR 0047).
        #[serde(skip_serializing_if = "Option::is_none")]
        videos: Option<u32>,
        window: Window,
        resets_in_secs: u64,
    },
    /// Useful time here raised a budget's limit (ADR 0046).
    Earned {
        rule: String,
        /// The earning rule's name, and its budget's.
        name: String,
        budget: String,
        earned_secs: u64,
        /// Time left on the budget now.
        left_secs: Option<u64>,
        /// Nothing more to earn until the budget's next window.
        full: bool,
    },
    /// An app asks to report results: approve or remove it (ADR 0046).
    ProgressAsked {
        source: String,
        name: String,
        unit: String,
    },
    /// A pending change took effect.
    ChangeApplied {
        summary: String,
    },
    BypassStarted {
        until_ms: i64,
    },
    BypassEnded,
    /// A test block ran out ([`Engine::start_test`]).
    TestEnded,
    /// The server refused edits made here; they were undone (ADR 0039).
    SyncRefused {
        message: String,
    },
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TickOutcome {
    pub state_changed: bool,
    pub notices: Vec<Notice>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct ChangeInfo {
    pub item: String,
    pub direction: Direction,
    pub summary: String,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct PendingInfo {
    pub id: i64,
    pub item: String,
    pub summary: String,
    pub effective_ms: i64,
    pub effective_in_secs: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct ApplyReport {
    /// Applied now (tighten and neutral changes, or an immediate policy).
    pub applied: Vec<ChangeInfo>,
    /// Waiting for their delay (this bundle's and earlier ones still due).
    pub pending: Vec<PendingInfo>,
    /// Items identical to the current state.
    pub unchanged: usize,
    /// Pending changes this bundle withdrew (it no longer asks for them).
    pub withdrawn: Vec<String>,
}

/// Screen time over a range of days ([`Engine::screen_time`]).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct ScreenTime {
    pub today: i32,
    pub from_day: i32,
    pub to_day: i32,
    /// Hour at which logical days start (`day_start`).
    pub day_start_hour: u32,
    pub total_secs: u64,
    /// The first day there is something of.
    pub first_day: Option<i32>,
    /// Off: no timeline is kept, so there is no screen time.
    pub recording: bool,
    /// Every device there is history of, this one first.
    pub devices: Vec<TimelineDevice>,
    /// Every day of the range, zeros included.
    pub days: Vec<DayTime>,
    /// Time per local clock hour (0–23), summed over the range.
    pub hours: Vec<u64>,
    pub apps: Vec<TargetTime>,
    pub domains: Vec<TargetTime>,
    pub categories: Vec<CategoryTime>,
    /// Time on apps and sites that have no category.
    pub unsorted_secs: u64,
    /// What the devices call the apps in `apps`.
    pub names: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct DayTime {
    pub day: i32,
    pub date: String,
    pub secs: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct TargetTime {
    pub target: Target,
    pub secs: u64,
    /// Categories the target belongs to.
    pub categories: Vec<String>,
    /// It could be put in a category and is in none.
    pub unsorted: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct CategoryTime {
    pub id: String,
    pub name: String,
    pub secs: u64,
}

/// One applied change ([`Engine::history`]).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct HistoryEntry {
    pub id: i64,
    pub at_ms: i64,
    pub kind: ItemKind,
    pub item_id: String,
    pub direction: Direction,
    pub summary: String,
    /// Applied after waiting for its delay.
    pub delayed: bool,
    /// Definitions before and after (`null` = absent).
    pub old: serde_json::Value,
    pub new: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct BypassInfo {
    pub id: i64,
    pub reason: String,
    pub start_ms: i64,
    pub until_ms: i64,
    /// Seconds until it starts (friction delay), 0 once active.
    pub starts_in_secs: u64,
    pub left_secs: u64,
    pub targets: Option<Vec<Target>>,
}

/// A test block: a level on a few targets for a few minutes, to check that
/// enforcement works without writing a rule
/// ([ADR 0034](../../docs/adr/0034-test-blocks.md)).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct TestInfo {
    pub targets: Vec<Target>,
    pub level: Level,
    pub until_ms: i64,
    pub left_secs: u64,
}

/// How long a test block lasts unless told otherwise, and at most.
pub const TEST_DEFAULT: Duration = Duration::from_secs(120);
pub const TEST_MAX: Duration = Duration::from_secs(600);
/// Longest test block in dev mode.
pub const TEST_MAX_DEV: Duration = Duration::from_secs(24 * 3600);

/// Whether this build offers dev mode ([ADR 0036](../../docs/adr/0036-dev-mode.md)):
/// debug builds, and release builds with the `dev-mode` feature. Release
/// builds without it ignore a switch left on by an earlier dev build.
pub const DEV_MODE_AVAILABLE: bool = cfg!(any(debug_assertions, feature = "dev-mode"));

struct TestBlock {
    targets: Vec<Target>,
    level: Level,
    until: Timestamp,
}

impl TestBlock {
    /// Matches like desired-state entries: apps by id (any case), domains
    /// with their subdomains.
    fn covers(&self, observed: &Target) -> bool {
        self.targets.iter().any(|t| t.covers(observed))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct BudgetStatus {
    pub rule: String,
    pub name: String,
    pub level: Level,
    /// On every device of the account, for a combined budget (ADR 0042).
    pub used_secs: u64,
    /// The part of `used_secs` other devices added.
    pub elsewhere_secs: u64,
    /// With what was earned.
    pub limit_secs: u64,
    /// Instead of the four times here, for a budget that counts videos
    /// (ADR 0047).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub videos: Option<VideoStatus>,
    pub window: Window,
    /// The part of `limit_secs` that `earning` added, with what was kept.
    pub earned_secs: u64,
    /// What earns time on it (ADR 0046).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub earning: Vec<EarningStatus>,
    pub left_secs: Option<u64>,
    pub resets_in_secs: u64,
    /// Counting right now.
    pub counting: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct VideoStatus {
    pub used: u32,
    /// The part of `used` other devices added.
    pub elsewhere: u32,
    pub limit: u32,
}

/// An earning rule in its budget's current window: every `every` give
/// `gives_secs`, up to `at_most_secs`. `done` and `every` are seconds, or
/// results if there is a `unit`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct EarningStatus {
    pub rule: String,
    pub name: String,
    /// So far, on every device of the account.
    pub done: u64,
    pub every: u64,
    /// `cards`, for results another app reports.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
    pub gives_secs: u64,
    /// In this window.
    pub earned_secs: u64,
    pub at_most_secs: u64,
    /// The most that stays when the window ends (ADR 0053).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub keep_secs: Option<u64>,
    /// What stayed from earlier windows, on top of `earned_secs`.
    pub kept_secs: u64,
    /// What stays for the next one if nothing more happens in this one.
    pub later_secs: u64,
    /// Counting right now.
    pub counting: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct ActiveRule {
    pub rule: String,
    pub name: String,
    pub kind: RuleKind,
    pub level: Level,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct SourceInfo {
    pub source: String,
    pub kind: SourceKind,
    pub state: ActivityState,
    pub targets: Vec<Target>,
    pub alive: bool,
    pub seen_secs_ago: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Status {
    pub state_version: u64,
    pub default_level: Level,
    pub budgets: Vec<BudgetStatus>,
    /// Schedules and focus rules in effect now.
    pub active: Vec<ActiveRule>,
    /// When a focus rule next begins, or the last one that is on ends: for
    /// what a device does during focus while nobody uses it.
    pub focus_changes_in_secs: Option<u64>,
    pub pending: Vec<PendingInfo>,
    pub bypass: Option<BypassInfo>,
    pub test: Option<TestInfo>,
    pub sources: Vec<SourceInfo>,
    /// How often someone turned back at a pause today, on this device.
    pub turned_back: u32,
    /// Dev mode is on: changes apply at once ([ADR 0036](../../docs/adr/0036-dev-mode.md)).
    pub dev_mode: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Explanation {
    pub target: Target,
    /// What the rules and a running test decide (bypass not applied).
    pub level: Level,
    pub bypassed: bool,
    /// The rules (and exceptions) behind `level`.
    pub because: Vec<RuleOutcome>,
    /// Every rule that applies to the target now.
    pub rules: Vec<RuleOutcome>,
    /// A test block on the target, applied on top of `level`.
    pub test: Option<TestInfo>,
    /// What to do to get past `level`, if it is a pause.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pause: Option<pauses::PauseTask>,
    /// How often someone turned back at a pause today, on this device.
    pub turned_back: u32,
}

/// Time counted toward one budget window ([ADR 0042](../../docs/adr/0042-combined-budgets.md)),
/// by the budget or by a rule that earns time on it.
#[derive(Debug, Clone, Default)]
struct WindowUsage {
    /// Counted on this device.
    own: Counter,
    /// Not in `own` yet: nobody may have been there (ADR 0055).
    held: Duration,
    /// The window's generation on the server: a reset starts a new one.
    generation: i64,
    /// What the server last said, if the budget is shared.
    shared: Option<SharedUsage>,
    /// The server holds `own` as of `shared.own`, spans included. Not kept
    /// on disk: a restart sends the spans once more.
    confirmed: bool,
}

impl WindowUsage {
    /// The time that counts: every device's as last heard, and this one's
    /// since, sure or not.
    fn used(&self) -> Duration {
        self.sure() + self.held
    }

    fn sure(&self) -> Duration {
        match &self.shared {
            Some(s) => s.combined + self.own.used.saturating_sub(s.own),
            None => self.own.used,
        }
    }

    fn elsewhere(&self) -> Duration {
        self.sure().saturating_sub(self.own.used)
    }
}

fn counts_videos(r: &Rule) -> bool {
    matches!(&r.def.spec, RuleSpec::Budget(b) if b.limit.videos().is_some())
}

/// A budget or earning rule (by [`Rule::counter`]) and the local day the budget's window
/// started on.
type WindowKey = (LineageId, i32);

/// Days back a window can still be open or worth telling the server about.
const USAGE_DAYS: i32 = 8;

/// Days back a window can still matter for time that was kept
/// ([`Window::earlier`]). The server has them for 16.
const KEPT_DAYS: i32 = 14;

type OffsetFn = Box<dyn Fn(UnixMillis) -> i32 + Send + Sync>;

pub struct Engine {
    store: Store,
    clock: Arc<dyn Clock>,
    offset: OffsetFn,
    config: EngineConfig,
    settings: Settings,
    /// Categories as written (with `preset`), for exports and diffs.
    categories_raw: BTreeMap<CategoryId, Category>,
    /// Categories expanded, and the rules.
    ruleset: Ruleset,
    usage: HashMap<WindowKey, WindowUsage>,
    /// Usage not yet written.
    dirty: BTreeSet<WindowKey>,
    /// The day old results of other apps were last forgotten.
    forgot_on: Option<i32>,
    last_flush: MonotonicNanos,
    sources: BTreeMap<String, SourceState>,
    last_tick: Option<MonotonicNanos>,
    bypass: Option<BypassRow>,
    /// Kept in memory only: a restart ends it.
    test: Option<TestBlock>,
    /// Pauses got past, until when (ADR 0048). Not kept over a restart.
    passes: Vec<pauses::Pass>,
    /// Dev mode (device-local, in `meta`; never a rule or a change request).
    dev: bool,
    state: DesiredState,
    budget_levels: HashMap<LineageId, Level>,
    /// What each earning rule had given at the last tick.
    earned: HashMap<WindowKey, Duration>,
    /// Earning rules an app reported results for since the last tick.
    earning_here: BTreeSet<LineageId>,
    /// The videos already counted, by counter (ADR 0047).
    videos: HashMap<WindowKey, videos::Seen>,
    sync_clock: sync::SyncClock,
    history_clock: history::HistoryClock,
    recorder: timeline::Recorder,
    presence: presence::Presence,
    /// Time not yet sure to count, oldest first.
    held: Vec<presence::Held>,
}

fn json<T: serde::Serialize>(v: &T) -> String {
    serde_json::to_string(v).expect("definitions always serialize")
}

fn secs_between(from_ms: i64, to_ms: i64) -> u64 {
    (to_ms - from_ms).max(0) as u64 / 1000
}

impl Engine {
    /// Opens the engine on a database file (created if missing).
    pub fn open_path(
        path: &Path,
        clock: Arc<dyn Clock>,
        offset: OffsetFn,
        config: EngineConfig,
    ) -> Result<Self> {
        Self::open(Store::open(path)?, clock, offset, config)
    }

    pub fn open(
        store: Store,
        clock: Arc<dyn Clock>,
        offset: OffsetFn,
        config: EngineConfig,
    ) -> Result<Self> {
        let epoch = match store.meta("epoch")?.and_then(|e| e.parse().ok()) {
            Some(e) => e,
            None => {
                let e = (uuid_like_random() >> 1).max(1);
                store.set_meta("epoch", &e.to_string())?;
                e
            }
        };
        let version: u64 = store
            .meta("state_version")?
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);
        let now = clock.now();
        let recorder = timeline::Recorder::load(&store)?;
        let mut e = Engine {
            store,
            clock,
            offset,
            config,
            settings: Settings::default(),
            categories_raw: BTreeMap::new(),
            ruleset: Ruleset::default(),
            usage: HashMap::new(),
            dirty: BTreeSet::new(),
            forgot_on: None,
            last_flush: now.mono,
            sources: BTreeMap::new(),
            last_tick: None,
            bypass: None,
            test: None,
            passes: Vec::new(),
            dev: false,
            state: DesiredState {
                version,
                ..DesiredState::empty(epoch)
            },
            budget_levels: HashMap::new(),
            earned: HashMap::new(),
            earning_here: BTreeSet::new(),
            videos: HashMap::new(),
            sync_clock: sync::SyncClock::default(),
            history_clock: history::HistoryClock::default(),
            recorder,
            presence: presence::Presence::default(),
            held: Vec::new(),
        };
        e.sync_clock = sync::SyncClock::resume(&e.store)?;
        e.convert_presets(now.wall.0)?;
        e.reload()?;
        e.load_usage(now)?;
        e.bypass = e.store.open_bypass(now.wall.0)?;
        e.dev = DEV_MODE_AVAILABLE && e.store.meta("dev_mode")?.as_deref() == Some("1");
        e.store
            .audit(now.wall.0, "engine_started", &serde_json::json!({}))?;
        // Publish a fresh version so adapters re-apply after a restart.
        e.recompute(now, true)?;
        e.seed_budget_levels(now);
        Ok(e)
    }

    pub fn now(&self) -> Timestamp {
        self.clock.now()
    }

    fn local(&self, t: Timestamp) -> LocalDateTime {
        LocalDateTime::from_unix_millis(t.wall.0, (self.offset)(t.wall))
    }

    /// Reloads settings, categories and rules from the store.
    fn reload(&mut self) -> Result<()> {
        let now = self.clock.now().wall.0;
        self.settings = match self.store.settings()? {
            Some(s) => serde_json::from_str(&s).unwrap_or_default(),
            None => Settings::default(),
        };
        self.categories_raw.clear();
        let mut expanded = BTreeMap::new();
        for (id, def) in self.store.categories()? {
            let Ok(c) = serde_json::from_str::<Category>(&def) else {
                self.store
                    .audit(now, "unreadable_category", &serde_json::json!({ "id": id }))?;
                continue;
            };
            let e = presets::to_copy(&c).unwrap_or_else(|_| c.clone());
            expanded.insert(c.id.clone(), e);
            self.categories_raw.insert(c.id.clone(), c);
        }
        let mut rules = Vec::new();
        for (id, def) in self.store.rules()? {
            match serde_json::from_str::<RuleDef>(&def) {
                Ok(d) => rules.push(Rule {
                    lineage: self.store.lineage(&id)?,
                    def: d,
                    may_override: None,
                }),
                Err(err) => self.store.audit(
                    now,
                    "unreadable_rule",
                    &serde_json::json!({ "id": id, "error": err.to_string() }),
                )?,
            }
        }
        self.ruleset = Ruleset {
            categories: expanded,
            rules,
        };
        self.forget_unshared();
        Ok(())
    }

    /// Reads usage from the store, replacing what is in memory.
    fn load_usage(&mut self, now: Timestamp) -> Result<()> {
        let today = self.local(now).day;
        self.store.forget_spans(today - USAGE_DAYS)?;
        self.usage = self
            .store
            .usage(today - KEPT_DAYS)?
            .into_iter()
            .map(|r| {
                let u = WindowUsage {
                    own: r.own,
                    held: Duration::ZERO,
                    generation: r.generation,
                    shared: r.shared,
                    confirmed: false,
                };
                ((r.lineage, r.day), u)
            })
            .collect();
        self.reckon_held();
        self.forget_unshared();
        Ok(())
    }

    /// A budget that is no longer combined counts this device only.
    fn forget_unshared(&mut self) {
        let alone: BTreeSet<LineageId> = self
            .ruleset
            .rules
            .iter()
            .filter(|r| matches!(&r.def.spec, RuleSpec::Budget(b) if !b.combined))
            .map(Rule::counter)
            .collect();
        for (_, u) in self.usage.iter_mut().filter(|(k, _)| alone.contains(&k.0)) {
            u.shared = None;
        }
    }

    /// What someone uses now: what is in front, and what plays beside it.
    fn active_targets(&self, now: Timestamp) -> Vec<Target> {
        if self.presence.away(self.sync_clock.server_ms(now)) {
            return Vec::new();
        }
        let playing = self.seen_playing(now).sites;
        self.sources
            .values()
            .filter(|s| self.alive(s, now.mono))
            .flat_map(|s| s.targets.iter())
            .chain(playing.iter().map(|(_, s)| &s.target))
            .cloned()
            .collect()
    }

    /// Budgets and earning rules counting time now.
    fn counting(&self, now: Timestamp) -> BTreeSet<LineageId> {
        self.ruleset
            .counting_rules(&self.active_targets(now))
            .map(|r| r.lineage)
            .collect()
    }

    /// Time other devices added to a rule's current window.
    fn elsewhere(&self, rule: &Rule, ctx: &EvalContext) -> Duration {
        self.ruleset
            .count_window(rule, ctx)
            .and_then(|w| self.usage.get(&(rule.counter(), w)))
            .map(WindowUsage::elsewhere)
            .unwrap_or_default()
    }

    /// Stored categories that still name a preset become the copies they
    /// stand for (ADR 0035). Neutral: what they match is unchanged, so this
    /// is a conversion, not a change.
    fn convert_presets(&mut self, now_ms: i64) -> Result<()> {
        for (id, def) in self.store.categories()? {
            let Ok(c) = serde_json::from_str::<Category>(&def) else {
                continue;
            };
            if c.preset.is_none() {
                continue;
            }
            let Ok(copy) = presets::to_copy(&c) else {
                continue;
            };
            self.store.put_category(&id, &json(&copy))?;
            self.store.audit(
                now_ms,
                "category_converted",
                &serde_json::json!({ "id": id, "template": copy.template }),
            )?;
        }
        Ok(())
    }

    /// `instagram.com/direct/t/1` → the longest section that covers it
    /// (`instagram.com/direct`), else the host: the core keeps which named
    /// section was open, never the page (ADR 0035). Sources already send
    /// sections; this holds if one does not.
    fn section_of(&self, site: &str) -> String {
        let site = normalize_site(site);
        let (host, path) = split_site(&site);
        if path.is_none() {
            return site;
        }
        self.state
            .sections
            .iter()
            .filter(|s| category::domain_matches(s, &site))
            .filter_map(|s| split_site(s).1)
            .max_by_key(|p| p.len())
            .map_or_else(|| host.to_owned(), |p| format!("{host}{p}"))
    }

    /// The same for an app: the longest section a rule or category names, or
    /// the app alone (ADR 0045).
    fn app_section_of(&self, id: &str) -> String {
        let id = normalize_app(id);
        let (app, section) = split_site(&id);
        if section.is_none() {
            return id;
        }
        self.state
            .app_sections
            .iter()
            .filter(|s| category::app_matches(s, &id))
            .filter_map(|s| split_site(s).1)
            .max_by_key(|p| p.len())
            .map_or_else(|| app.to_owned(), |p| format!("{app}{p}"))
    }

    fn alive(&self, s: &SourceState, now: MonotonicNanos) -> bool {
        now.saturating_since(s.seen) <= self.config.source_timeout
    }

    /// Lower-cased app ids focus mode leaves alone right now.
    fn focus_exempt_apps(&self, now: MonotonicNanos) -> BTreeSet<String> {
        let browser_alive = self
            .sources
            .values()
            .any(|s| s.kind == SourceKind::Browser && self.alive(s, now));
        let mut set: BTreeSet<String> = self
            .config
            .essentials
            .iter()
            .chain(&self.settings.focus_exempt_apps)
            .map(|a| a.to_ascii_lowercase())
            .collect();
        if browser_alive {
            set.extend(
                self.settings
                    .browsers
                    .iter()
                    .map(|a| a.to_ascii_lowercase()),
            );
        }
        set
    }

    fn with_ctx<R>(&self, now: Timestamp, f: impl FnOnce(&Ruleset, &EvalContext) -> R) -> R {
        let exempt = self.focus_exempt_apps(now.mono);
        let usage = |l: LineageId, d: i32| {
            self.usage
                .get(&(l, d))
                .map(WindowUsage::used)
                .unwrap_or_default()
        };
        let focus_exempt = |t: &Target| match t {
            // An app is left alone with its sections.
            Target::App { platform_id } => {
                exempt.contains(&split_site(platform_id).0.to_ascii_lowercase())
            }
            Target::Domain { .. } => false,
        };
        let ctx = EvalContext {
            now: self.local(now),
            day_start: self.settings.day_start,
            usage: &usage,
            focus_exempt: &focus_exempt,
        };
        f(&self.ruleset, &ctx)
    }

    // ---- activity and time --------------------------------------------------

    /// Charges the time since the last call to the rules counting now.
    fn account(&mut self, now: Timestamp) {
        let Some(last) = self.last_tick.replace(now.mono) else {
            return;
        };
        let elapsed = now.mono.saturating_since(last).min(self.config.max_tick);
        if elapsed.is_zero() {
            return;
        }
        let at = self.sync_clock.server_ms(now);
        self.time_passed(now, at, elapsed);
        self.record(now, elapsed);
        let active = self.active_targets(now);
        if !active.is_empty() {
            let keys = self.with_ctx(now, |rs, ctx| {
                rs.counting_rules(&active)
                    .filter(|r| !counts_videos(r))
                    .filter_map(|r| {
                        let earns = matches!(r.def.spec, RuleSpec::Earning(_));
                        Some(((r.counter(), rs.count_window(r, ctx)?), !earns))
                    })
                    .collect()
            });
            self.hold(at, elapsed, keys);
        }
        self.settle_held(at);
        self.settle_unheard(now);
    }

    /// Records a source's current activity. Returns whether the desired
    /// state changed (a browser connecting changes focus exemptions).
    pub fn report_activity(&mut self, r: ActivityReport) -> Result<bool> {
        let now = self.clock.now();
        self.account(now);
        // What was in front until now decides whether this is a new visit.
        self.end_visits(now);
        let said = presence::Said::by(&r);
        let (mut targets, mut playing) = (r.targets, r.playing);
        if r.state == ActivityState::BackgroundMedia {
            // From an extension that doesn't say what can be seen.
            playing.extend(targets.drain(..).map(Playing::from));
        }
        let mut videos = Vec::new();
        let shown: Vec<Shown> = targets
            .into_iter()
            .map(|s| {
                let (s, video) = self.taken(s);
                videos.extend(video.map(|v| (s.target.clone(), v)));
                s
            })
            .collect();
        let playing = playing
            .into_iter()
            .map(|p| {
                let (s, video) = self.taken(p.shown);
                let shown = Shown { video, ..s };
                Playing { shown, ..p }
            })
            .collect();
        let windows = r.screens.map(|s| s.browsers(&self.settings.browsers));
        self.sources.insert(
            r.source.clone(),
            SourceState {
                kind: r.kind,
                state: r.state,
                targets: shown.iter().map(|s| s.target.clone()).collect(),
                shown,
                playing,
                windows: windows.unwrap_or_default(),
                seen: now.mono,
            },
        );
        self.heard_of_someone(now, &r.source, said);
        if !self.presence.away(self.sync_clock.server_ms(now)) {
            let beside = self.seen_playing(now).sites;
            videos.extend(
                beside
                    .iter()
                    .filter_map(|(_, s)| Some((s.target.clone(), s.video.clone()?))),
            );
            self.count_videos(now, videos);
        }
        self.recompute(now, false)
    }

    /// What a source shows, as rules and the timeline take it, and which
    /// video it is.
    fn taken(&self, mut s: Shown) -> (Shown, Option<String>) {
        s.target = match &s.target {
            Target::Domain { host } => Target::domain(&self.section_of(host)),
            Target::App { platform_id } => Target::app(self.app_section_of(platform_id)),
        };
        let video = s.video.take();
        (self.recorder.cleaned(s, &self.settings.browsers), video)
    }

    /// Advances time: usage, due changes, bypass expiry, desired state.
    pub fn tick(&mut self) -> Result<TickOutcome> {
        let now = self.clock.now();
        self.account(now);
        let mut notices = self.apply_due(now)?;
        if let Some(b) = &self.bypass {
            if b.until_ms <= now.wall.0 {
                let id = b.id;
                self.store.end_bypass(id, b.until_ms)?;
                self.store.audit(
                    now.wall.0,
                    "bypass_expired",
                    &serde_json::json!({ "id": id }),
                )?;
                self.bypass = None;
                notices.push(Notice::BypassEnded);
            }
        }
        if self.test.as_ref().is_some_and(|t| t.until.mono <= now.mono) {
            self.test = None;
            self.store.audit(
                now.wall.0,
                "test_ended",
                &serde_json::json!({ "expired": true }),
            )?;
            notices.push(Notice::TestEnded);
        }
        self.end_visits(now);
        notices.extend(self.earned_notices(now));
        notices.extend(self.budget_notices(now));
        if now.mono.saturating_since(self.last_flush) >= self.config.flush_every {
            self.flush()?;
        }
        let state_changed = self.recompute(now, false)?;
        Ok(TickOutcome {
            state_changed,
            notices,
        })
    }

    /// Writes usage and detail to disk, and drops detail over its limit.
    pub fn flush(&mut self) -> Result<()> {
        let dirty = std::mem::take(&mut self.dirty);
        if !dirty.is_empty() {
            let usage = &self.usage;
            self.store.transaction(|s| {
                for k in &dirty {
                    let u = usage.get(k).cloned().unwrap_or_default();
                    s.put_usage(&UsageRow {
                        lineage: k.0,
                        day: k.1,
                        own: u.own,
                        generation: u.generation,
                        shared: u.shared,
                    })?;
                }
                Ok(())
            })?;
        }
        let today = self.today();
        if self.forgot_on != Some(today) {
            self.forget_progress()?;
            self.forgot_on = Some(today);
        }
        self.flush_detail()?;
        self.last_flush = self.clock.now().mono;
        Ok(())
    }

    /// Today's logical day number (days start at `day_start`).
    pub fn today(&self) -> i32 {
        self.day_at(self.clock.now().wall.0)
    }

    /// The logical day it was at `ms`.
    fn day_at(&self, ms: i64) -> i32 {
        let local = LocalDateTime::from_unix_millis(ms, (self.offset)(UnixMillis(ms)));
        Window::Day.start(&local, self.settings.day_start)
    }

    fn seed_budget_levels(&mut self, now: Timestamp) {
        let levels: Vec<(LineageId, Level)> = self.with_ctx(now, |rs, ctx| {
            rs.rules
                .iter()
                .filter_map(|r| rs.budget_status(r, ctx).map(|(l, _)| (r.lineage, l)))
                .collect()
        });
        self.budget_levels = levels.into_iter().collect();
        self.earned = self.earnings(now);
    }

    /// What each earning rule gave in its budget's current window.
    fn earnings(&self, now: Timestamp) -> HashMap<WindowKey, Duration> {
        self.with_ctx(now, |rs, ctx| {
            rs.rules
                .iter()
                .filter_map(|r| {
                    let RuleSpec::Earning(e) = &r.def.spec else {
                        return None;
                    };
                    let w = rs.count_window(r, ctx)?;
                    let k = (r.counter(), w);
                    Some((k, e.earned((ctx.usage)(k.0, k.1))))
                })
                .collect()
        })
    }

    /// Said on the device where it is earned.
    fn earned_notices(&mut self, now: Timestamp) -> Vec<Notice> {
        let here = std::mem::take(&mut self.earning_here);
        let earned = self.earnings(now);
        let before = std::mem::replace(&mut self.earned, earned);
        let more: Vec<(LineageId, Duration)> = self
            .earned
            .iter()
            .filter_map(|(k, e)| Some((k.0, e.checked_sub(*before.get(k)?)?)))
            .filter(|(_, d)| !d.is_zero())
            .collect();
        if more.is_empty() {
            return Vec::new();
        }
        let counting = self.counting(now);
        self.with_ctx(now, |rs, ctx| {
            rs.rules
                .iter()
                .filter(|b| b.def.enabled)
                .filter_map(|b| Some((b, rs.budget_status(b, ctx)?.1)))
                .flat_map(|(b, detail)| {
                    let left = match detail {
                        OutcomeDetail::Budget { left, .. } => left,
                        _ => None,
                    };
                    let w = rs.count_window(b, ctx).unwrap_or_default();
                    rs.earning_for(&b.def.id).map(move |(r, e)| {
                        let full = e.earned((ctx.usage)(r.counter(), w)) >= e.at_most;
                        (r, b, left, full)
                    })
                })
                .filter(|(r, ..)| counting.contains(&r.lineage) || here.contains(&r.counter()))
                .filter_map(|(r, b, left, full)| {
                    let (_, d) = more.iter().find(|(c, _)| *c == r.counter())?;
                    Some(Notice::Earned {
                        rule: r.def.id.clone(),
                        name: r.def.label().to_owned(),
                        budget: b.def.label().to_owned(),
                        earned_secs: d.as_secs(),
                        left_secs: left.and_then(Measure::time).map(|l| l.as_secs()),
                        full,
                    })
                })
                .collect()
        })
    }

    fn budget_notices(&mut self, now: Timestamp) -> Vec<Notice> {
        let counting = self.counting(now);
        let current: Vec<(LineageId, Level, bool, Notice)> = self.with_ctx(now, |rs, ctx| {
            rs.rules
                .iter()
                .filter(|r| r.def.enabled)
                .filter_map(|r| {
                    let (level, detail) = rs.budget_status(r, ctx)?;
                    let OutcomeDetail::Budget {
                        limit,
                        window,
                        left,
                        resets_in_secs,
                        ..
                    } = detail
                    else {
                        return None;
                    };
                    let n = Notice::Budget {
                        rule: r.def.id.clone(),
                        name: r.def.label().to_owned(),
                        level: level.clone(),
                        left_secs: left.and_then(Measure::time).map(|d| d.as_secs()),
                        videos: limit.videos(),
                        window,
                        resets_in_secs,
                    };
                    // Used on another device, not here: said once it is used
                    // here (ADR 0042).
                    let later = !counting.contains(&r.lineage) && !self.elsewhere(r, ctx).is_zero();
                    Some((r.lineage, level, later, n))
                })
                .collect()
        });
        let mut out = Vec::new();
        for (lineage, level, later, notice) in current {
            let stricter = self
                .budget_levels
                .get(&lineage)
                .is_some_and(|p| level.is_stricter_than(p));
            if stricter && later {
                continue;
            }
            self.budget_levels.insert(lineage, level);
            if stricter {
                out.push(notice);
            }
        }
        out
    }

    // ---- desired state --------------------------------------------------------

    fn active_bypass(&self, now: Timestamp) -> Option<ActiveBypass> {
        let b = self.bypass.as_ref()?;
        if b.start_ms > now.wall.0 || b.until_ms <= now.wall.0 {
            return None;
        }
        let left = Duration::from_millis((b.until_ms - now.wall.0) as u64);
        Some(ActiveBypass {
            until: Timestamp {
                wall: UnixMillis(b.until_ms),
                mono: MonotonicNanos(now.mono.0 + left.as_nanos() as u64),
            },
            targets: b
                .targets
                .as_deref()
                .and_then(|t| serde_json::from_str(t).ok()),
        })
    }

    /// Recomputes the desired state; bumps the version if it changed (or if
    /// `force`).
    fn recompute(&mut self, now: Timestamp, force: bool) -> Result<bool> {
        let exempt = self.focus_exempt_apps(now.mono);
        let test = self
            .test
            .as_ref()
            .filter(|t| t.until.mono > now.mono)
            .map(|t| (t.targets.clone(), t.level.clone()));
        self.passes.retain(|p| p.until.mono > now.mono);
        let passes = self.passes.clone();
        let video_apps: Vec<String> = self.ruleset.video_apps().into_iter().collect();
        let (default, entries, [sections, app_sections]) = self.with_ctx(now, |rs, ctx| {
            let default = rs.default_level(ctx);
            let mut candidates = rs.named_targets();
            candidates.extend(exempt.iter().map(|a| Target::app(a.as_str())));
            candidates.extend(passes.iter().map(|p| p.target.clone()));
            if let Some((targets, _)) = &test {
                candidates.extend(targets.iter().cloned());
            }
            // Every site and app with a section that a category or rule names.
            let mut sections = [BTreeSet::new(), BTreeSet::new()];
            for t in rs
                .categories
                .values()
                .flat_map(|c| c.matchers.iter().chain(&c.excludes))
                .map(|m| m.to_target())
                .chain(candidates.iter().cloned())
            {
                match t {
                    Target::Domain { host } if host.contains('/') => sections[0].insert(host),
                    Target::App { platform_id } if platform_id.contains('/') => {
                        sections[1].insert(platform_id)
                    }
                    _ => false,
                };
            }
            let sections = sections.map(|s| s.into_iter().collect::<Vec<String>>());
            let mut evaluated: Vec<Entry> = candidates
                .into_iter()
                .map(|t| {
                    let evaluated = rs.evaluate(&t, ctx);
                    let mut level = evaluated.decision.level.clone();
                    // A test only ever adds strictness.
                    if let Some((targets, test_level)) = &test {
                        if targets.iter().any(|x| x.covers(&t))
                            && test_level.is_stricter_than(&level)
                        {
                            level = test_level.clone();
                        }
                    }
                    if passes.iter().any(|p| p.covers(&t, &level, &evaluated)) {
                        level = Level::Allow;
                    }
                    Entry { target: t, level }
                })
                .collect();
            // Keep an entry only if enforcers would get another level
            // without it: from the most specific less specific entry, or the
            // default (`music.youtube.com` allowed under a blocked
            // `youtube.com` needs its entry even though it is the default).
            evaluated.sort_by_key(|e| e.target.specificity());
            let mut entries: Vec<Entry> = Vec::new();
            for e in evaluated {
                let implied = most_specific(&entries, &e.target)
                    .map_or_else(|| default.clone(), |o| o.level.clone());
                if e.level != implied {
                    entries.push(e);
                }
            }
            entries.sort_by(|a, b| a.target.cmp(&b.target));
            (default, entries, sections)
        });
        let bypass = self.active_bypass(now);
        let same = self.state.default == default
            && self.state.entries == entries
            && self.state.sections == sections
            && self.state.app_sections == app_sections
            && self.state.video_apps == video_apps
            && self
                .state
                .bypass
                .as_ref()
                .map(|b| (&b.until.wall, &b.targets))
                == bypass.as_ref().map(|b| (&b.until.wall, &b.targets));
        if same && !force {
            return Ok(false);
        }
        self.state = DesiredState {
            epoch: self.state.epoch,
            version: self.state.version + 1,
            default,
            entries,
            sections,
            app_sections,
            video_apps,
            bypass,
        };
        self.store
            .set_meta("state_version", &self.state.version.to_string())?;
        Ok(true)
    }

    pub fn desired_state(&self) -> &DesiredState {
        &self.state
    }

    pub fn explain(&self, target: &Target) -> Explanation {
        let target = match target {
            Target::Domain { host } => Target::domain(host),
            t => t.clone(),
        };
        let now = self.clock.now();
        let ev = self.with_ctx(now, |rs, ctx| rs.evaluate(&target, ctx));
        let test = self
            .test_info(now)
            .filter(|_| self.test.as_ref().is_some_and(|t| t.covers(&target)));
        let level = match &test {
            Some(t) if t.level.is_stricter_than(&ev.decision.level) => t.level.clone(),
            _ => ev.decision.level.clone(),
        };
        let pause = match &level {
            Level::Friction(f) => Some(pauses::PauseTask::of(f, self.settings.pause.lasts)),
            _ => None,
        };
        Explanation {
            pause,
            level,
            bypassed: self.state.bypassed(&target),
            because: ev.because().into_iter().cloned().collect(),
            rules: ev.outcomes,
            test,
            target,
            turned_back: self.turned_back(),
        }
    }

    pub fn status(&self) -> Status {
        let now = self.clock.now();
        let counting = self.counting(now);
        let (budgets, active, focus_changes_in_secs) = self.with_ctx(now, |rs, ctx| {
            let budgets = rs
                .rules
                .iter()
                .filter(|r| r.def.enabled)
                .filter_map(|r| {
                    let (level, d) = rs.budget_status(r, ctx)?;
                    let OutcomeDetail::Budget {
                        used,
                        limit,
                        window: per,
                        earned,
                        left,
                        resets_in_secs,
                        ..
                    } = d
                    else {
                        return None;
                    };
                    let earning = rs
                        .earnings(r, ctx)
                        .into_iter()
                        .map(|e| {
                            let (spec, done) = (e.spec, e.counted);
                            let unit = spec.results.as_ref().map(|r| r.unit.clone());
                            let shown = |ms: u64| if unit.is_some() { ms } else { ms / 1000 };
                            EarningStatus {
                                rule: e.rule.def.id.clone(),
                                name: e.rule.def.label().to_owned(),
                                done: shown(done.as_millis() as u64),
                                every: shown(spec.every.counted()),
                                gives_secs: spec.gives.as_secs(),
                                earned_secs: e.earned.as_secs(),
                                at_most_secs: spec.at_most.as_secs(),
                                keep_secs: spec
                                    .keep
                                    .filter(|_| per.earlier(0).next().is_some())
                                    .map(|k| k.as_secs()),
                                kept_secs: e.kept.as_secs(),
                                later_secs: e.later.as_secs(),
                                counting: counting.contains(&e.rule.lineage),
                                unit,
                            }
                        })
                        .collect();
                    let secs = |m: Measure| m.time().unwrap_or_default().as_secs();
                    let elsewhere = self.elsewhere(r, ctx);
                    Some(BudgetStatus {
                        rule: r.def.id.clone(),
                        name: r.def.label().to_owned(),
                        level,
                        used_secs: secs(used),
                        elsewhere_secs: if limit.videos().is_none() {
                            elsewhere.as_secs()
                        } else {
                            0
                        },
                        limit_secs: secs(limit),
                        videos: limit.videos().map(|n| VideoStatus {
                            used: used.videos().unwrap_or(0),
                            elsewhere: elsewhere.as_millis() as u32,
                            limit: n,
                        }),
                        window: per,
                        earned_secs: earned.as_secs(),
                        earning,
                        left_secs: left.and_then(Measure::time).map(|l| l.as_secs()),
                        resets_in_secs,
                        counting: counting.contains(&r.lineage),
                    })
                })
                .collect();
            let active = rs
                .rules
                .iter()
                .filter(|r| r.def.enabled)
                .filter_map(|r| {
                    use clockblock_model::localtime::any_contains;
                    let level = match &r.def.spec {
                        RuleSpec::Schedule(s) if any_contains(&s.when, &ctx.now) => s.level.clone(),
                        RuleSpec::Focus(f) if any_contains(&f.when, &ctx.now) => f.level.clone(),
                        _ => return None,
                    };
                    Some(ActiveRule {
                        rule: r.def.id.clone(),
                        name: r.def.label().to_owned(),
                        kind: r.def.spec.kind(),
                        level,
                    })
                })
                .collect();
            let focus: Vec<_> = rs
                .rules
                .iter()
                .filter(|r| r.def.enabled)
                .filter_map(|r| match &r.def.spec {
                    RuleSpec::Focus(f) => Some(f.when.clone()),
                    _ => None,
                })
                .flatten()
                .collect();
            (budgets, active, next_change(&focus, &ctx.now))
        });
        Status {
            state_version: self.state.version,
            default_level: self.state.default.clone(),
            budgets,
            active,
            focus_changes_in_secs,
            pending: self.pending().unwrap_or_default(),
            bypass: self.bypass_info(now),
            test: self.test_info(now),
            turned_back: self.turned_back(),
            dev_mode: self.dev,
            sources: self
                .sources
                .iter()
                .map(|(name, s)| SourceInfo {
                    source: name.clone(),
                    kind: s.kind,
                    state: s.state,
                    targets: s.targets.clone(),
                    alive: self.alive(s, now.mono),
                    seen_secs_ago: now.mono.saturating_since(s.seen).as_secs(),
                })
                .collect(),
        }
    }

    // ---- bundles and change requests -----------------------------------------------

    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    /// Parses a bundle (YAML or JSON).
    pub fn parse_bundle(text: &str) -> Result<Bundle> {
        // Through JSON values, so enums read the same in YAML and JSON
        // (`loosen: { delayed: 24h }`); the path keeps errors findable.
        let v: serde_json::Value =
            serde_yaml_ng::from_str(text).map_err(|e| EngineError::Bundle(e.to_string()))?;
        let b: Bundle = serde_path_to_error::deserialize(v)
            .map_err(|e| EngineError::Bundle(format!("{}: {}", e.path(), e.inner())))?;
        // `owner` can only be `personal` (serde rejects other kinds).
        b.validate().map_err(EngineError::Bundle)?;
        Ok(b)
    }

    /// Applies a bundle as the new desired state of the personal scope.
    /// Each difference is a change under the current policy.
    pub fn apply_bundle(&mut self, text: &str) -> Result<ApplyReport> {
        self.apply_bundle_with(text, false)
    }

    /// What applying the bundle would do, without changing anything. Runs
    /// the real code in a transaction that is rolled back.
    pub fn preview_bundle(&mut self, text: &str) -> Result<ApplyReport> {
        self.apply_bundle_with(text, true)
    }

    fn apply_bundle_with(&mut self, text: &str, dry_run: bool) -> Result<ApplyReport> {
        let bundle = Self::parse_bundle(text)?;
        let now = self.clock.now();
        // `preset:` reads as the copy it stands for (ADR 0035).
        let mut new_cats = Categories::new();
        for c in &bundle.categories {
            new_cats.insert(
                c.id.clone(),
                presets::to_copy(c).map_err(EngineError::Bundle)?,
            );
        }
        let current = Scope {
            settings: self.settings.clone(),
            categories: self.ruleset.categories.clone(),
            rules: self.ruleset.rules.iter().map(|r| r.def.clone()).collect(),
        };
        let Plan {
            proposed,
            unchanged,
        } = scope::plan(
            &current,
            Desired {
                settings: bundle.settings.as_ref(),
                categories: &new_cats,
                rules: &bundle.rules,
            },
        );

        let positions: HashMap<&str, i64> = bundle
            .rules
            .iter()
            .enumerate()
            .map(|(i, r)| (r.id.as_str(), i as i64))
            .collect();
        let policy = self.settings.policy.clone();
        let dev = self.dev;
        // Enrolled: every edit also goes to the server (ADR 0039).
        let enrolled = self.enrolled()?;
        let mut report = ApplyReport {
            applied: Vec::new(),
            pending: Vec::new(),
            unchanged: unchanged.len(),
            withdrawn: Vec::new(),
        };

        let work = |s: &Store| {
            for (kind, id) in &unchanged {
                if let Some(p) = s.pending_for(*kind, id)? {
                    s.delete_pending(p.id)?;
                    if let (true, Some(c)) = (enrolled, &p.change_id) {
                        s.sync_op_push("cancel", c)?;
                    }
                    s.audit(
                        now.wall.0,
                        "pending_withdrawn",
                        &serde_json::json!({ "summary": p.summary }),
                    )?;
                    report.withdrawn.push(p.summary);
                }
                if *kind == ItemKind::Rule {
                    if let Some(pos) = positions.get(id.as_str()) {
                        s.set_rule_position(id, *pos)?;
                    }
                }
            }
            for p in &proposed {
                // Dev mode: every change applies at once (ADR 0036).
                let delay = scope::delay(p.direction, &policy, dev);
                let summary = p.described();
                let position = positions.get(p.id.as_str()).copied();
                let outbox = |s: &Store| -> rusqlite::Result<Option<String>> {
                    if !enrolled {
                        return Ok(None);
                    }
                    let id = uuid::Uuid::new_v4().to_string();
                    s.outbox_push(&OutboxRow {
                        id: id.clone(),
                        kind: p.kind,
                        item_id: p.id.clone(),
                        new_def: p.new_def.clone(),
                        position,
                    })?;
                    Ok(Some(id))
                };
                if delay.is_zero() {
                    outbox(s)?;
                    apply_change(
                        s,
                        now.wall.0,
                        Change {
                            kind: p.kind,
                            id: &p.id,
                            def: p.new_def.as_deref(),
                            position: positions.get(p.id.as_str()).copied(),
                            direction: p.direction,
                            summary: &summary,
                            delayed: false,
                        },
                    )?;
                    s.delete_pending_for(p.kind, &p.id)?;
                    s.audit(
                        now.wall.0,
                        "change_applied",
                        &if dev {
                            serde_json::json!({ "summary": summary, "dev_mode": true })
                        } else {
                            serde_json::json!({ "summary": summary })
                        },
                    )?;
                    report.applied.push(ChangeInfo {
                        item: format!("{:?} {}", p.kind, p.id).to_lowercase(),
                        direction: p.direction,
                        summary,
                    });
                    continue;
                }
                let existing = s.pending_for(p.kind, &p.id)?;
                if existing.as_ref().is_some_and(|e| e.new_def == p.new_def) {
                    continue; // same request already waiting: keep its due time
                }
                let effective_ms = now.wall.0 + delay.as_millis() as i64;
                let change_id = outbox(s)?;
                s.put_pending(&PendingRow {
                    id: 0,
                    created_ms: now.wall.0,
                    effective_ms,
                    kind: p.kind,
                    item_id: p.id.clone(),
                    new_def: p.new_def.clone(),
                    summary: summary.clone(),
                    direction: direction_key(p.direction).into(),
                    change_id,
                })?;
                s.audit(
                    now.wall.0,
                    "change_pending",
                    &serde_json::json!({ "summary": summary, "effective_ms": effective_ms }),
                )?;
            }
            s.audit(
                now.wall.0,
                "bundle_applied",
                &serde_json::json!({ "applied": report.applied.len(), "unchanged": report.unchanged }),
            )?;
            pending_infos(s, now.wall.0)
        };

        if dry_run {
            report.pending = self.store.dry_run(work)?;
            return Ok(report);
        }
        report.pending = self.store.transaction(work)?;
        if enrolled {
            self.sync_soon();
        }
        self.reload()?;
        self.recompute(now, false)?;
        Ok(report)
    }

    fn apply_due(&mut self, now: Timestamp) -> Result<Vec<Notice>> {
        let due: Vec<PendingRow> = self
            .store
            .pending()?
            .into_iter()
            .filter(|p| p.effective_ms <= now.wall.0)
            .collect();
        if due.is_empty() {
            return Ok(Vec::new());
        }
        self.store.transaction(|s| {
            for p in &due {
                apply_change(
                    s,
                    now.wall.0,
                    Change {
                        kind: p.kind,
                        id: &p.item_id,
                        def: p.new_def.as_deref(),
                        position: None,
                        direction: parse_direction(&p.direction),
                        summary: &p.summary,
                        delayed: true,
                    },
                )?;
                s.delete_pending(p.id)?;
                s.audit(
                    now.wall.0,
                    "change_applied",
                    &serde_json::json!({ "summary": p.summary }),
                )?;
            }
            Ok(())
        })?;
        self.reload()?;
        Ok(due
            .into_iter()
            .map(|p| Notice::ChangeApplied { summary: p.summary })
            .collect())
    }

    pub fn pending(&self) -> Result<Vec<PendingInfo>> {
        Ok(pending_infos(&self.store, self.clock.now().wall.0)?)
    }

    /// Applied changes, latest first, with definitions before and after.
    /// `item`: only that rule, category or `settings`.
    pub fn history(&self, item: Option<(ItemKind, &str)>, limit: u32) -> Result<Vec<HistoryEntry>> {
        let parse = |d: &Option<String>| {
            d.as_deref()
                .and_then(|d| serde_json::from_str(d).ok())
                .unwrap_or(serde_json::Value::Null)
        };
        Ok(self
            .store
            .history(item, limit)?
            .into_iter()
            .map(|h| HistoryEntry {
                id: h.id,
                at_ms: h.at_ms,
                kind: h.kind,
                item_id: h.item_id.clone(),
                direction: parse_direction(&h.direction),
                summary: h.summary.clone(),
                delayed: h.delayed,
                old: parse(&h.old_def),
                new: parse(&h.new_def),
            })
            .collect())
    }

    /// The current personal scope as a bundle (JSON value).
    pub fn bundle_value(&self) -> serde_json::Value {
        let b = Bundle {
            format: BUNDLE_FORMAT.into(),
            owner: Some(Owner::Personal { user: None }),
            settings: Some(self.settings.clone()),
            categories: self.categories_raw.values().cloned().collect(),
            rules: self.ruleset.rules.iter().map(|r| r.def.clone()).collect(),
        };
        serde_json::to_value(&b).expect("bundles always serialize")
    }

    /// Withdraws a pending change (only the requester can, and on a device
    /// in standalone mode that is its user).
    pub fn cancel_pending(&mut self, id: i64) -> Result<()> {
        let now = self.clock.now().wall.0;
        let found = self.store.pending()?.into_iter().find(|p| p.id == id);
        let Some(p) = found else {
            return Err(EngineError::NotFound(format!("no pending change {id}")));
        };
        let enrolled = self.enrolled()?;
        self.store.transaction(|s| {
            s.delete_pending(id)?;
            if let (true, Some(c)) = (enrolled, &p.change_id) {
                s.sync_op_push("cancel", c)?;
            }
            s.audit(
                now,
                "pending_cancelled",
                &serde_json::json!({ "summary": p.summary }),
            )
        })?;
        if enrolled {
            self.sync_soon();
        }
        Ok(())
    }

    /// The bundle as the owner asked for it: the current state with every
    /// waiting change applied. Applying it again keeps those changes
    /// waiting with their due times; an editor should start from this, not
    /// from [`Engine::bundle_value`], or saving would withdraw them.
    pub fn desired_bundle_value(&self) -> Result<serde_json::Value> {
        fn overlay(list: &mut serde_json::Value, id: &str, new: Option<serde_json::Value>) {
            let Some(items) = list.as_array_mut() else {
                return;
            };
            match (items.iter().position(|x| x["id"] == id), new) {
                (Some(i), Some(v)) => items[i] = v,
                (Some(i), None) => {
                    items.remove(i);
                }
                (None, Some(v)) => items.push(v),
                (None, None) => {}
            }
        }
        let mut b = self.bundle_value();
        for p in self.store.pending()? {
            let new = p
                .new_def
                .as_deref()
                .and_then(|d| serde_json::from_str(d).ok());
            match p.kind {
                ItemKind::Settings => {
                    if let Some(v) = new {
                        b["settings"] = v;
                    }
                }
                ItemKind::Category => overlay(&mut b["categories"], &p.item_id, new),
                ItemKind::Rule => overlay(&mut b["rules"], &p.item_id, new),
            }
        }
        Ok(b)
    }

    /// The current personal scope as a bundle (YAML).
    pub fn export_bundle(&self) -> String {
        // Through JSON values: enums become plain maps (`{ delayed: 24h }`)
        // instead of YAML tags, which people don't write by hand.
        serde_yaml_ng::to_string(&self.bundle_value()).expect("bundles always serialize")
    }

    /// The latest audit entries, newest first: (unix ms, kind, JSON detail).
    pub fn audit_log(&self, limit: u32) -> Result<Vec<(i64, String, String)>> {
        Ok(self.store.audit_log(limit)?)
    }

    // ---- emergency bypass ---------------------------------------------------------

    fn bypass_info(&self, now: Timestamp) -> Option<BypassInfo> {
        let b = self.bypass.as_ref()?;
        Some(BypassInfo {
            id: b.id,
            reason: b.reason.clone(),
            start_ms: b.start_ms,
            until_ms: b.until_ms,
            starts_in_secs: secs_between(now.wall.0, b.start_ms),
            left_secs: secs_between(now.wall.0.max(b.start_ms), b.until_ms),
            targets: b
                .targets
                .as_deref()
                .and_then(|t| serde_json::from_str(t).ok()),
        })
    }

    /// Starts an emergency bypass ([budgets.md §7](../../docs/budgets.md#7-emergency-bypass)).
    /// Always possible with a long enough reason; logged.
    pub fn start_bypass(
        &mut self,
        reason: &str,
        duration: Option<Duration>,
        targets: Option<Vec<Target>>,
    ) -> Result<BypassInfo> {
        let cfg = self.settings.bypass.clone();
        let reason = reason.trim();
        if (reason.chars().count() as u32) < cfg.min_reason_len {
            return Err(EngineError::Bypass(format!(
                "the reason must be at least {} characters",
                cfg.min_reason_len
            )));
        }
        let duration = duration
            .unwrap_or(cfg.default_duration)
            .min(cfg.max_duration);
        if duration.is_zero() {
            return Err(EngineError::Bypass("the duration must be positive".into()));
        }
        let now = self.clock.now();
        if let Some(b) = self.bypass.take() {
            self.store.end_bypass(b.id, now.wall.0)?;
        }
        let targets = targets.map(|ts| {
            ts.into_iter()
                .map(|t| match t {
                    Target::Domain { host } => Target::domain(&host),
                    app => app,
                })
                .collect::<Vec<_>>()
        });
        let start_ms = now.wall.0 + cfg.delay.as_millis() as i64;
        let mut row = BypassRow {
            id: 0,
            created_ms: now.wall.0,
            start_ms,
            until_ms: start_ms + duration.as_millis() as i64,
            reason: reason.to_owned(),
            targets: targets.as_ref().map(json),
        };
        row.id = self.store.transaction(|s| {
            let id = s.insert_bypass(&row)?;
            s.audit(
                now.wall.0,
                "bypass_started",
                &serde_json::json!({
                    "id": id, "reason": row.reason, "duration": duration_text::format(duration),
                    "targets": targets,
                }),
            )?;
            Ok(id)
        })?;
        self.bypass = Some(row);
        self.recompute(now, false)?;
        Ok(self.bypass_info(now).expect("just set"))
    }

    pub fn end_bypass(&mut self) -> Result<bool> {
        let now = self.clock.now();
        let Some(b) = self.bypass.take() else {
            return Ok(false);
        };
        self.store.transaction(|s| {
            s.end_bypass(b.id, now.wall.0)?;
            s.audit(
                now.wall.0,
                "bypass_ended",
                &serde_json::json!({ "id": b.id }),
            )
        })?;
        self.recompute(now, false)?;
        Ok(true)
    }
}

impl Engine {
    // ---- test blocks ----------------------------------------------------------------

    fn test_info(&self, now: Timestamp) -> Option<TestInfo> {
        let t = self.test.as_ref().filter(|t| t.until.mono > now.mono)?;
        Some(TestInfo {
            targets: t.targets.clone(),
            level: t.level.clone(),
            until_ms: t.until.wall.0,
            left_secs: t.until.mono.saturating_since(now.mono).as_secs(),
        })
    }

    /// Starts a test block ([ADR 0034](../../docs/adr/0034-test-blocks.md)):
    /// `level` on `targets` for `duration` (default [`TEST_DEFAULT`], at most
    /// [`TEST_MAX`]), replacing any running test. It is not a rule and needs
    /// no change request: it can only make things stricter, and only for a
    /// few minutes. The emergency bypass lifts it like any rule. Logged.
    pub fn start_test(
        &mut self,
        targets: Vec<Target>,
        level: Level,
        duration: Option<Duration>,
    ) -> Result<TestInfo> {
        if targets.is_empty() {
            return Err(EngineError::Test(
                "a test needs at least one app or site".into(),
            ));
        }
        if level == Level::Allow {
            return Err(EngineError::Test(
                "a test needs a level stricter than allow".into(),
            ));
        }
        let max = if self.dev { TEST_MAX_DEV } else { TEST_MAX };
        let duration = duration.unwrap_or(TEST_DEFAULT).min(max);
        if duration.is_zero() {
            return Err(EngineError::Test("the duration must be positive".into()));
        }
        let targets: Vec<Target> = targets
            .into_iter()
            .map(|t| match t {
                Target::Domain { host } => Target::domain(&host),
                app => app,
            })
            .collect();
        let now = self.clock.now();
        self.store.audit(
            now.wall.0,
            "test_started",
            &serde_json::json!({
                "targets": targets, "level": level, "duration": duration_text::format(duration),
            }),
        )?;
        self.test = Some(TestBlock {
            targets,
            level,
            until: Timestamp {
                wall: UnixMillis(now.wall.0 + duration.as_millis() as i64),
                mono: MonotonicNanos(now.mono.0 + duration.as_nanos() as u64),
            },
        });
        self.recompute(now, false)?;
        Ok(self.test_info(now).expect("just set"))
    }

    pub fn end_test(&mut self) -> Result<bool> {
        let now = self.clock.now();
        if self.test.take().is_none() {
            return Ok(false);
        }
        self.store
            .audit(now.wall.0, "test_ended", &serde_json::json!({}))?;
        self.recompute(now, false)?;
        Ok(true)
    }
}

/// Dev mode ([ADR 0036](../../docs/adr/0036-dev-mode.md)): developer tools
/// for alpha testing. Device-local, logged, and offered only by developer
/// builds (`DEV_MODE_AVAILABLE`).
impl Engine {
    pub fn dev_mode(&self) -> bool {
        self.dev
    }

    /// Turns dev mode on or off, at once: it is a device switch, not a rule.
    pub fn set_dev_mode(&mut self, on: bool) -> Result<()> {
        if !DEV_MODE_AVAILABLE {
            return Err(EngineError::Dev("this build has no dev mode".into()));
        }
        if self.dev == on {
            return Ok(());
        }
        let now = self.clock.now().wall.0;
        self.store.transaction(|s| {
            s.set_meta("dev_mode", if on { "1" } else { "0" })?;
            s.audit(
                now,
                if on { "dev_mode_on" } else { "dev_mode_off" },
                &serde_json::json!({}),
            )
        })?;
        self.dev = on;
        Ok(())
    }

    fn require_dev(&self, what: &str) -> Result<()> {
        if self.dev {
            Ok(())
        } else {
            Err(EngineError::Dev(format!(
                "{what} needs dev mode (Settings → Developer)"
            )))
        }
    }

    /// Applies a waiting change now instead of at its due time.
    pub fn apply_pending_now(&mut self, id: i64) -> Result<String> {
        self.require_dev("applying a waiting change early")?;
        let now = self.clock.now();
        let enrolled = self.enrolled()?;
        let found = self.store.pending()?.into_iter().find(|p| p.id == id);
        let Some(p) = found else {
            return Err(EngineError::NotFound(format!("no pending change {id}")));
        };
        self.store.transaction(|s| {
            apply_change(
                s,
                now.wall.0,
                Change {
                    kind: p.kind,
                    id: &p.item_id,
                    def: p.new_def.as_deref(),
                    position: None,
                    direction: parse_direction(&p.direction),
                    summary: &p.summary,
                    delayed: true,
                },
            )?;
            s.delete_pending(p.id)?;
            if let (true, Some(c)) = (enrolled, &p.change_id) {
                s.sync_op_push("apply_now", c)?;
            }
            s.audit(
                now.wall.0,
                "change_applied",
                &serde_json::json!({ "summary": p.summary, "dev_mode": true, "early": true }),
            )
        })?;
        if enrolled {
            self.sync_soon();
        }
        self.reload()?;
        self.recompute(now, false)?;
        Ok(p.summary)
    }

    /// Puts the time budgets and earning rules counted back to zero for the
    /// current day or week: all of them, or the one `rule` names. Screen time is kept. Returns the
    /// rules reset. A combined budget is reset on every device once the
    /// server hears of it, if it allows dev mode; else its time comes back
    /// (ADR 0042).
    pub fn reset_usage(&mut self, rule: Option<&str>) -> Result<Vec<String>> {
        self.require_dev("resetting usage")?;
        let now = self.clock.now();
        let keys: Vec<(String, LineageId, i32)> = self.with_ctx(now, |rs, ctx| {
            rs.rules
                .iter()
                .filter(|r| rule.is_none_or(|id| r.def.id == id))
                .filter_map(|r| {
                    rs.count_window(r, ctx)
                        .map(|w| (r.def.id.clone(), r.counter(), w))
                })
                .collect()
        });
        if let Some(id) = rule {
            if keys.is_empty() {
                return Err(EngineError::NotFound(format!("no budget {id}")));
            }
        }
        let combined = self.combined_rules();
        let enrolled = self.enrolled()?;
        self.drop_held(&keys.iter().map(|(_, l, w)| (*l, *w)).collect());
        for (_, l, w) in &keys {
            self.videos.remove(&(*l, *w));
            if *w == VISIT {
                self.usage.remove(&(*l, *w));
                continue;
            }
            let u = self.usage.entry((*l, *w)).or_default();
            *u = WindowUsage {
                generation: u.generation,
                ..WindowUsage::default()
            };
            self.dirty.insert((*l, *w));
            if enrolled && combined.contains(l) {
                self.store.usage_reset_push(*l, *w)?;
                self.sync_soon();
            }
        }
        let ids: Vec<String> = keys.into_iter().map(|k| k.0).collect();
        self.store.audit(
            now.wall.0,
            "usage_reset",
            &serde_json::json!({ "rules": ids }),
        )?;
        self.flush()?;
        self.seed_budget_levels(now);
        self.recompute(now, false)?;
        Ok(ids)
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        // Someone was there a moment ago: whoever stops it, mostly.
        self.count_held(i64::MAX);
        let _ = self.flush();
    }
}

/// One change to apply now.
struct Change<'a> {
    kind: ItemKind,
    id: &'a str,
    def: Option<&'a str>,
    position: Option<i64>,
    direction: Direction,
    summary: &'a str,
    delayed: bool,
}

/// Applies a change and records it in the history with the old definition.
fn apply_change(s: &Store, at_ms: i64, c: Change<'_>) -> rusqlite::Result<()> {
    let old = s.current_def(c.kind, c.id)?;
    match (c.kind, c.def) {
        (ItemKind::Settings, Some(d)) => s.put_settings(d)?,
        (ItemKind::Settings, None) => {}
        (ItemKind::Category, Some(d)) => s.put_category(c.id, d)?,
        (ItemKind::Category, None) => s.delete_category(c.id)?,
        (ItemKind::Rule, Some(d)) => {
            s.lineage(c.id)?;
            s.put_rule(c.id, c.position, d)?;
        }
        (ItemKind::Rule, None) => s.delete_rule(c.id)?,
    }
    s.insert_history(&HistoryRow {
        id: 0,
        at_ms,
        kind: c.kind,
        item_id: c.id.to_owned(),
        old_def: old,
        new_def: c.def.map(str::to_owned),
        direction: direction_key(c.direction).into(),
        summary: c.summary.to_owned(),
        delayed: c.delayed,
    })?;
    Ok(())
}

fn pending_infos(s: &Store, now_ms: i64) -> rusqlite::Result<Vec<PendingInfo>> {
    Ok(s.pending()?
        .into_iter()
        .map(|p| PendingInfo {
            id: p.id,
            item: format!("{:?} {}", p.kind, p.item_id).to_lowercase(),
            summary: p.summary,
            effective_ms: p.effective_ms,
            effective_in_secs: secs_between(now_ms, p.effective_ms),
        })
        .collect())
}

fn direction_key(d: Direction) -> &'static str {
    match d {
        Direction::Neutral => "neutral",
        Direction::Tighten => "tighten",
        Direction::Loosen => "loosen",
    }
}

fn parse_direction(s: &str) -> Direction {
    match s {
        "neutral" => Direction::Neutral,
        "tighten" => Direction::Tighten,
        _ => Direction::Loosen,
    }
}

/// 64 random bits for the install epoch (no extra dependency: a v4 UUID).
fn uuid_like_random() -> u64 {
    let id = LineageId::random();
    let b = id.0.as_bytes();
    u64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]])
}

#[cfg(test)]
mod tests;
