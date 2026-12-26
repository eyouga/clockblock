//! Platform boundary: the four adapter interfaces
//! ([docs/client.md §4](../../docs/client.md)).
//!
//! Adapters observe, enforce, notify and receive pushes. They never decide:
//! all decisions are made by the core and passed down as data.

use std::time::Duration;

use async_trait::async_trait;
use clockblock_model::category::domain_matches;
use clockblock_model::level::Level;
use clockblock_model::target::site_specificity;
use clockblock_model::time::Timestamp;
use tokio::sync::mpsc;

pub type Result<T> = std::result::Result<T, AdapterError>;

#[derive(Debug, thiserror::Error)]
pub enum AdapterError {
    #[error("not supported by this adapter: {0}")]
    Unsupported(String),
    #[error("platform error: {0}")]
    Platform(String),
    #[error("channel closed")]
    ChannelClosed,
}

// ---- Shared types --------------------------------------------------------

pub use clockblock_model::target::Target;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case", tag = "status", content = "reason")]
pub enum Health {
    Ok,
    Degraded(String),
    Broken(String),
}

// ---- ActivitySource ------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActivityState {
    Active,
    Afk,
    BackgroundMedia,
}

impl ActivityState {
    /// Whether time in this state counts.
    pub fn counts(self) -> bool {
        matches!(self, Self::Active | Self::BackgroundMedia)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ActivityEvent {
    /// Stamped by the core when it receives the event (adapters may run in
    /// other processes and don't share its monotonic clock).
    pub at: Timestamp,
    #[serde(with = "clockblock_model::serde_ms", rename = "duration_ms")]
    pub duration: Duration,
    pub target: Target,
    /// Only present if the capability exists **and** the collection policy allows it.
    pub title: Option<String>,
    pub url: Option<String>,
    pub state: ActivityState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Precision {
    Exact,
    /// Usage only known in steps (iOS DeviceActivity thresholds).
    Threshold {
        #[serde(with = "clockblock_model::serde_ms", rename = "step_ms")]
        step: Duration,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SourceCapabilities {
    pub apps: bool,
    pub domains: bool,
    pub titles: bool,
    pub urls: bool,
    pub afk: bool,
    pub background_media: bool,
    pub precision: Precision,
}

/// What the adapter is allowed to collect. Filtering happens at the source.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CollectionPolicy {
    pub titles: bool,
    pub urls: bool,
}

#[async_trait]
pub trait ActivitySource: Send + Sync {
    fn capabilities(&self) -> SourceCapabilities;
    fn set_collection_policy(&self, policy: &CollectionPolicy);
    /// Push-based: runs until the sink is closed.
    async fn run(&self, sink: mpsc::Sender<ActivityEvent>) -> Result<()>;
    async fn current(&self) -> Result<Option<ActivityEvent>>;
    async fn health(&self) -> Health;
}

// ---- Enforcer ------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ActiveBypass {
    /// Informational: the core ends the bypass by sending a new state.
    pub until: Timestamp,
    /// `None` = everything.
    pub targets: Option<Vec<Target>>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Entry {
    pub target: Target,
    pub level: Level,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct DesiredState {
    /// Core install id. A different epoch resets the version comparison.
    pub epoch: u64,
    /// Persisted local counter. Adapters ignore `(epoch, version)` not newer
    /// than the last applied one.
    pub version: u64,
    /// Level of anything no entry covers (focus mode makes it stricter than
    /// `Allow`).
    pub default: Level,
    /// App entries match the app id (case-insensitive). Domain entries cover
    /// their subdomains, and a site with a path (`instagram.com/direct`)
    /// that path and below; the most specific entry wins
    /// ([`most_specific`]).
    pub entries: Vec<Entry>,
    /// Sites with a path that a category or rule names. Sources report the
    /// host plus the longest section the page is in, never the page
    /// ([ADR 0035](../../docs/adr/0035-category-includes-templates-site-sections.md)).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sections: Vec<String>,
    pub bypass: Option<ActiveBypass>,
}

/// The entry that applies to a site: among the domain entries that cover
/// it, the longest host, then the longest path.
pub fn most_specific<'a>(entries: &'a [Entry], site: &str) -> Option<&'a Entry> {
    entries
        .iter()
        .filter_map(|e| match &e.target {
            Target::Domain { host } if domain_matches(host, site) => {
                Some((site_specificity(host), e))
            }
            _ => None,
        })
        .max_by_key(|(spec, _)| *spec)
        .map(|(_, e)| e)
}

impl DesiredState {
    pub fn empty(epoch: u64) -> Self {
        Self {
            epoch,
            version: 0,
            default: Level::Allow,
            entries: Vec::new(),
            sections: Vec::new(),
            bypass: None,
        }
    }

    /// The level an enforcer applies to an observed target, bypass excluded.
    pub fn level_for(&self, observed: &Target) -> Level {
        let entry = match observed {
            Target::App { platform_id } => self.entries.iter().find(|e| {
                matches!(&e.target, Target::App { platform_id: p } if p.eq_ignore_ascii_case(platform_id))
            }),
            Target::Domain { host } => most_specific(&self.entries, host),
        };
        entry.map_or_else(|| self.default.clone(), |e| e.level.clone())
    }

    /// Whether an active bypass covers the target.
    pub fn bypassed(&self, observed: &Target) -> bool {
        self.bypass.as_ref().is_some_and(|b| {
            b.targets.as_ref().is_none_or(|ts| {
                ts.iter().any(|t| match (t, observed) {
                    (Target::Domain { host: p }, Target::Domain { host }) => {
                        domain_matches(p, host)
                    }
                    (a, b) => a == b,
                })
            })
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Strength {
    Hard,
    Soft,
    UserKillable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct EnforcerCapabilities {
    pub apps: bool,
    pub domains: bool,
    pub warn: bool,
    pub friction: bool,
    pub block: bool,
    pub strength: Strength,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ReconcileReport {
    pub applied_version: u64,
    pub unenforced: Vec<(Target, Level, String)>,
}

#[async_trait]
pub trait Enforcer: Send + Sync {
    fn capabilities(&self) -> EnforcerCapabilities;
    /// Idempotent. Must never block the core's own UI, the bypass path, or
    /// OS settings needed to recover.
    async fn reconcile(&self, state: &DesiredState) -> Result<ReconcileReport>;
    async fn health(&self) -> Health;
}

// ---- Notifier ------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct NotificationId(pub String);

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    Info,
    Warning,
    Blocking,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    RequestBypass,
    RequestMoreTime,
    Snooze,
    OpenApp,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Notification {
    /// Same id = update in place.
    pub id: NotificationId,
    pub severity: Severity,
    pub title: String,
    pub body: String,
    pub actions: Vec<Action>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct NotifierCapabilities {
    pub actions: bool,
    pub persistent: bool,
}

#[async_trait]
pub trait Notifier: Send + Sync {
    fn capabilities(&self) -> NotifierCapabilities;
    async fn show(&self, n: Notification) -> Result<()>;
    async fn dismiss(&self, id: &NotificationId) -> Result<()>;
    /// Forwards user actions to the core. The notifier decides nothing.
    async fn run(&self, actions: mpsc::Sender<(NotificationId, Action)>) -> Result<()>;
}

// ---- PushTransport -------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PushKind {
    Native,
    #[serde(rename = "unifiedpush")]
    UnifiedPush,
    Apns,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PushEndpoint {
    pub kind: PushKind,
    pub endpoint: String,
}

/// Payloads are minimal hints ("sync now"), never content.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PushMessage {
    SyncNow,
}

#[async_trait]
pub trait PushTransport: Send + Sync {
    fn kind(&self) -> PushKind;
    async fn register(&self) -> Result<PushEndpoint>;
    async fn run(&self, inbox: mpsc::Sender<PushMessage>) -> Result<()>;
}
