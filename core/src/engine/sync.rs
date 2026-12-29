//! Enrolled mode: the personal scope synced with a server
//! ([ADR 0039](../../../docs/adr/0039-personal-sync.md)).
//!
//! Sans-IO: [`Engine::sync_request`] builds what to send and
//! [`Engine::sync_answer`] takes the server's answer (or the transport's
//! failure); `crate::sync` moves the bytes. Edits keep applying locally as
//! in standalone mode and are queued in an outbox; each answer replaces the
//! local scope and waiting changes with the server's.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::time::Duration;

use clockblock_model::bundle::{BUNDLE_FORMAT, Bundle, Owner, Settings};
use clockblock_model::category::{Categories, Category, CategoryId};
use clockblock_model::change::Direction;
use clockblock_model::ids::LineageId;
use clockblock_model::localtime::{Window, window_parts, window_start};
use clockblock_model::rules::{Rule, RuleDef, RuleSpec};
use clockblock_model::scope::{self, Desired, ItemKind, Scope};
use clockblock_model::time::{MonotonicNanos, Timestamp};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;

use super::history::{self, HistoryClock};
use super::{
    Change, Engine, EngineError, Result, USAGE_DAYS, WindowKey, apply_change, direction_key,
};
use crate::store::{PendingRow, SharedUsage, Store};

/// How often an enrolled device syncs while nothing else asks it to.
pub const SYNC_EVERY: Duration = Duration::from_secs(30);
/// The longest wait between tries while the server can't be reached.
pub const MAX_BACKOFF: Duration = Duration::from_secs(300);

const URL: &str = "sync.url";
const TOKEN: &str = "sync.token";
const DEVICE: &str = "sync.device_id";
const USER: &str = "sync.user_id";
const USER_NAME: &str = "sync.user_name";
const DEVICE_NAME: &str = "sync.device_name";
const VERSION: &str = "sync.version";
const JOINED: &str = "sync.joined";
const LAST_OK: &str = "sync.last_ok_ms";
const LAST_ERROR: &str = "sync.last_error";
/// The server's clock less this device's, in ms.
const CLOCK_OFFSET: &str = "sync.clock_offset_ms";
/// What the server's scope holds that this version can't read, as JSON.
const UNREADABLE: &str = "sync.unreadable";
/// The most budget windows and spans in one request, well within what the
/// server takes (`MAX_BATCH`, `SYNC_BODY_LIMIT`).
const MAX_WINDOWS: usize = 500;
const MAX_SPANS_SENT: usize = 20_000;
/// How often to ask again for the closed windows kept time follows from: a
/// device that was offline may have told the server more about them.
const KEPT_EVERY: Duration = Duration::from_secs(600);
const KEYS: &[&str] = &[
    URL,
    TOKEN,
    DEVICE,
    USER,
    USER_NAME,
    DEVICE_NAME,
    VERSION,
    JOINED,
    LAST_OK,
    LAST_ERROR,
    CLOCK_OFFSET,
    UNREADABLE,
];

/// In memory only: when to sync next, whether a sync is under way, and the
/// server's time.
#[derive(Debug, Default)]
pub(super) struct SyncClock {
    next_ms: i64,
    failures: u32,
    in_flight: bool,
    /// Something new to send or hear since the last request was built.
    asked: bool,
    /// The server's time at a moment of this run.
    heard: Option<(Timestamp, i64)>,
    /// From an earlier run: the server's clock less this device's.
    offset_ms: i64,
    /// When the windows kept time follows from were last heard of.
    kept: Option<MonotonicNanos>,
}

impl SyncClock {
    /// After a restart, with what the last run knew.
    pub(super) fn resume(store: &Store) -> crate::store::Result<Self> {
        let offset = store.meta(CLOCK_OFFSET)?.and_then(|v| v.parse().ok());
        if store.meta(UNREADABLE)?.is_some() {
            // This may be a newer version, which can: hear the scope again.
            store.delete_meta(VERSION)?;
        }
        Ok(Self {
            offset_ms: offset.unwrap_or(0),
            ..Self::default()
        })
    }

    /// The time on the server's clock, so that devices agree on when they
    /// counted (ADR 0042). Since the last answer, the wall clock may have
    /// been set back, and the monotonic one stops while a device sleeps:
    /// the one that moved further is right.
    pub(super) fn server_ms(&self, now: Timestamp) -> i64 {
        match self.heard {
            Some((at, server)) => {
                let wall = now.wall.0.saturating_sub(at.wall.0);
                let mono = now.mono.saturating_since(at.mono).as_millis() as i64;
                server.saturating_add(wall.max(mono))
            }
            None => now.wall.0.saturating_add(self.offset_ms),
        }
    }
}

/// A device's enrollment, as the server answered it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Enrollment {
    /// The server's address, without a trailing slash.
    pub url: String,
    pub token: String,
    pub device_id: String,
    pub user_id: String,
    pub user_name: String,
    pub device_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SyncStatus {
    pub enrolled: bool,
    pub server: Option<String>,
    pub device_id: Option<String>,
    pub device_name: Option<String>,
    pub user_name: Option<String>,
    /// The server holds this device's rules.
    pub joined: bool,
    pub version: Option<i64>,
    pub last_sync_ms: Option<i64>,
    pub last_error: Option<String>,
    /// Rules and categories only a newer clockblock can read, such as
    /// `rule anki`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub unreadable: Vec<String>,
    /// Edits, cancels and apply-nows the server has not acknowledged.
    pub queued: usize,
    /// Plain `http://` servers are allowed (developer builds).
    pub http_allowed: bool,
}

/// One sync to send: `POST {url}` with `body` and the device token.
#[derive(Debug, Clone)]
pub struct Outgoing {
    pub url: String,
    pub token: String,
    pub body: Value,
    /// What this request settles once answered.
    changes: Vec<String>,
    ops: Vec<i64>,
    /// This device's time in each budget window sent.
    usage: HashMap<WindowKey, Duration>,
    resets: Vec<i64>,
    /// Whether the windows kept time follows from are among them.
    kept: bool,
    /// History exchanges over by then.
    history_answers: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SyncOutcome {
    Synced,
    /// The server could not be reached.
    Offline,
    /// The server refused the edits: they were undone.
    Refused,
    /// The server wants this device's rules first: sent next time.
    JoinRequired,
    /// The server no longer knows this device: back to standalone.
    Revoked,
    /// The account is suspended or disabled.
    Inactive,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SyncReport {
    pub outcome: SyncOutcome,
    pub message: Option<String>,
    /// `import` or `merge`, on the sync that joined this device.
    pub joined: Option<String>,
    /// What the server's scope changed here.
    pub changed: Vec<String>,
    /// Sync again at once (edits made meanwhile, or after a refusal).
    pub again: bool,
}

impl SyncReport {
    fn new(outcome: SyncOutcome, message: Option<String>) -> Self {
        Self {
            outcome,
            message,
            joined: None,
            changed: Vec::new(),
            again: false,
        }
    }
}

#[derive(Debug, Deserialize)]
struct Answer {
    version: i64,
    #[serde(default)]
    joined: Option<String>,
    #[serde(default)]
    scope: Option<ScopeAnswer>,
    /// Absent from servers before 0.0.4.
    #[serde(default)]
    usage: Option<Vec<UsageAnswer>>,
    #[serde(default)]
    server_time_ms: Option<i64>,
    /// Read apart: rules sync whatever is new in it. Absent from servers
    /// before 0.0.5.
    #[serde(default)]
    history: Value,
}

/// A budget window as the server names it.
fn window_json((lineage, start): &WindowKey) -> Value {
    let (day, hour) = window_parts(*start);
    let mut v = json!({ "lineage": lineage.0, "window_day": day });
    if let Some(h) = hour {
        v["window_hour"] = json!(h);
    }
    v
}

#[derive(Debug, Deserialize)]
struct UsageAnswer {
    lineage: Uuid,
    window_day: i32,
    #[serde(default)]
    window_hour: Option<u8>,
    generation: i64,
    used_ms: u64,
    combined_ms: u64,
}

#[derive(Debug, Deserialize)]
struct ScopeAnswer {
    bundle: ScopeBundle,
    #[serde(default)]
    lineages: BTreeMap<String, Uuid>,
    #[serde(default)]
    pending: Vec<WaitingAnswer>,
}

/// A bundle whose items are read one by one: a rule of a kind this version
/// doesn't know must not stop the others from syncing.
#[derive(Debug, Deserialize)]
struct ScopeBundle {
    #[serde(default)]
    settings: Value,
    #[serde(default)]
    categories: Vec<Value>,
    #[serde(default)]
    rules: Vec<Value>,
}

/// The items this version can read. For others, the one held here stays;
/// without one it is left out. Both are named in `unreadable`.
fn readable<T: serde::de::DeserializeOwned + Clone>(
    kind: ItemKind,
    items: Vec<Value>,
    held: impl Fn(&str) -> Option<T>,
    unreadable: &mut Vec<String>,
) -> Vec<T> {
    items
        .into_iter()
        .filter_map(|v| {
            let id = v["id"].as_str().unwrap_or_default().to_owned();
            serde_json::from_value(v).ok().or_else(|| {
                unreadable.push(format!("{} {id}", kind.as_str()));
                held(&id)
            })
        })
        .collect()
}

#[derive(Debug, Deserialize)]
struct WaitingAnswer {
    id: Uuid,
    kind: ItemKind,
    item_id: String,
    #[serde(default)]
    def: Option<Value>,
    direction: Direction,
    summary: String,
    requested_at_ms: i64,
    effective_at_ms: i64,
}

#[derive(Debug, Deserialize)]
struct ErrorAnswer {
    #[serde(default)]
    error: String,
    #[serde(default)]
    message: String,
}

/// `https://host[:port][/path]`, or `http://` where allowed; no trailing
/// slash. A bare host gets `https://`.
pub fn clean_server_url(url: &str, http_allowed: bool) -> std::result::Result<String, String> {
    let url = url.trim();
    let (scheme, rest) = match url.split_once("://") {
        Some((s, r)) => (s.to_ascii_lowercase(), r),
        None => ("https".to_owned(), url),
    };
    match scheme.as_str() {
        "https" => {}
        "http" if http_allowed => {}
        "http" => {
            return Err(
                "plain http:// is only for developer builds: use the server's https:// address"
                    .into(),
            );
        }
        _ => return Err("the address must start with https://".into()),
    }
    let rest = rest.trim_end_matches('/');
    if rest.is_empty() || rest.starts_with('/') || rest.contains(char::is_whitespace) {
        return Err("the address has no host".into());
    }
    Ok(format!("{scheme}://{rest}"))
}

/// How long to wait after so many failures: 30 s, 1 min, 2 min, 4 min, then
/// every 5 min.
pub(super) fn backoff(failures: u32) -> Duration {
    let n = failures.saturating_sub(1).min(4);
    SYNC_EVERY.saturating_mul(1 << n).min(MAX_BACKOFF)
}

/// What a server that didn't do as asked says about it.
pub(super) fn error_message(status: u16, body: &str) -> String {
    serde_json::from_str::<ErrorAnswer>(body)
        .ok()
        .map(|e| e.message)
        .filter(|m| !m.is_empty())
        .unwrap_or_else(|| format!("the server answered {status}"))
}

fn queued(s: &Store) -> crate::store::Result<usize> {
    Ok(s.outbox()?.len() + s.sync_ops()?.len())
}

impl Engine {
    fn meta_of(&self, key: &str) -> Result<Option<String>> {
        Ok(self.store.meta(key)?)
    }

    /// The device holds a server's token.
    pub fn enrolled(&self) -> Result<bool> {
        Ok(self.meta_of(TOKEN)?.is_some())
    }

    /// Its address, and this device's token.
    pub(super) fn server(&self) -> Result<Option<(String, String)>> {
        Ok(self.meta_of(URL)?.zip(self.meta_of(TOKEN)?))
    }

    pub(super) fn device_name(&self) -> Result<Option<String>> {
        self.meta_of(DEVICE_NAME)
    }

    pub fn sync_status(&self) -> Result<SyncStatus> {
        Ok(SyncStatus {
            enrolled: self.enrolled()?,
            server: self.meta_of(URL)?,
            device_id: self.meta_of(DEVICE)?,
            device_name: self.meta_of(DEVICE_NAME)?,
            user_name: self.meta_of(USER_NAME)?,
            joined: self.meta_of(JOINED)?.as_deref() == Some("1"),
            version: self.meta_of(VERSION)?.and_then(|v| v.parse().ok()),
            last_sync_ms: self.meta_of(LAST_OK)?.and_then(|v| v.parse().ok()),
            last_error: self.meta_of(LAST_ERROR)?,
            unreadable: self
                .meta_of(UNREADABLE)?
                .and_then(|v| serde_json::from_str(&v).ok())
                .unwrap_or_default(),
            queued: queued(&self.store)?,
            http_allowed: super::DEV_MODE_AVAILABLE,
        })
    }

    /// Keeps a new enrollment. The first sync then sends this device's
    /// rules to the server.
    pub fn set_enrollment(&mut self, e: &Enrollment) -> Result<()> {
        if self.enrolled()? {
            return Err(EngineError::Bundle(
                "this device is already enrolled: leave first".into(),
            ));
        }
        let now = self.clock.now().wall.0;
        self.store.transaction(|s| {
            for (k, v) in [
                (URL, &e.url),
                (TOKEN, &e.token),
                (DEVICE, &e.device_id),
                (USER, &e.user_id),
                (USER_NAME, &e.user_name),
                (DEVICE_NAME, &e.device_name),
            ] {
                s.set_meta(k, v)?;
            }
            for k in [VERSION, JOINED, LAST_OK, LAST_ERROR] {
                s.delete_meta(k)?;
            }
            s.clear_sync_queue()?;
            history::joined(s, &e.user_id)?;
            s.audit(
                now,
                "sync_enrolled",
                &json!({ "server": e.url, "device": e.device_id, "user": e.user_name }),
            )
        })?;
        self.sync_clock = SyncClock::default();
        self.history_clock = HistoryClock::default();
        // Another server, or another device to it: it has nothing of ours.
        for u in self.usage.values_mut() {
            u.confirmed = false;
        }
        Ok(())
    }

    /// Back to standalone: the rules and waiting changes stay, local. So
    /// does time other devices counted: leaving gives none back.
    pub fn leave_sync(&mut self) -> Result<()> {
        let now = self.clock.now().wall.0;
        let server = self.meta_of(URL)?;
        let user = self.meta_of(USER)?;
        self.store.transaction(|s| {
            if let Some(user) = &user {
                history::left(s, user)?;
            }
            for k in KEYS {
                s.delete_meta(k)?;
            }
            s.clear_sync_queue()?;
            s.clear_pending_change_ids()?;
            s.audit(now, "sync_left", &json!({ "server": server }))
        })?;
        self.store.checkpoint()?;
        self.sync_clock = SyncClock::default();
        self.history_clock = HistoryClock::default();
        Ok(())
    }

    /// Time for a sync: enrolled, none under way, and due (every
    /// [`SYNC_EVERY`], at once after an edit, backing off while offline).
    pub fn sync_due(&self) -> Result<bool> {
        Ok(!self.sync_clock.in_flight
            && self.clock.now().wall.0 >= self.sync_clock.next_ms
            && self.enrolled()?)
    }

    /// Asks for a sync soon (after an edit).
    pub(super) fn sync_soon(&mut self) {
        self.sync_clock.next_ms = 0;
        self.sync_clock.asked = true;
    }

    /// What to send, if enrolled and no sync is under way.
    pub fn sync_request(&mut self) -> Result<Option<Outgoing>> {
        if self.sync_clock.in_flight {
            return Ok(None);
        }
        let Some((url, token)) = self.server()? else {
            return Ok(None);
        };
        // On disk before it is sent: a crash must not lose what the server
        // was told.
        let now = self.clock.now();
        self.account(now);
        self.flush()?;
        let joined = self.meta_of(JOINED)?.as_deref() == Some("1");
        let outbox = self.store.outbox()?;
        let ops = self.store.sync_ops()?;
        let mut body = json!({ "dev_mode": self.dev });
        if joined {
            if let Some(v) = self.meta_of(VERSION)?.and_then(|v| v.parse::<i64>().ok()) {
                body["version"] = json!(v);
            }
            body["changes"] = Value::Array(
                outbox
                    .iter()
                    .map(|o| {
                        let mut c = json!({ "id": o.id, "kind": o.kind, "item_id": o.item_id });
                        match o.new_def.as_deref().map(serde_json::from_str::<Value>) {
                            Some(Ok(def)) => c["def"] = def,
                            _ => c["remove"] = json!(true),
                        }
                        if let Some(p) = o.position {
                            c["position"] = json!(p);
                        }
                        c
                    })
                    .collect(),
            );
            for (op, key) in [("cancel", "cancel"), ("apply_now", "apply_now")] {
                body[key] = ops
                    .iter()
                    .filter(|(_, o, _)| o == op)
                    .map(|(_, _, id)| json!(id))
                    .collect();
            }
        } else {
            // The whole scope goes with the join: queued edits are in it.
            body["join"] = self.join_payload()?;
        }
        let earlier = self.earlier_windows(now);
        let kept = self
            .sync_clock
            .kept
            .is_none_or(|t| now.mono.saturating_since(t) >= KEPT_EVERY)
            || earlier.iter().any(|k| self.unheard(k));
        let (entries, usage) =
            self.usage_payload(now, if kept { earlier } else { BTreeSet::new() });
        body["usage"] = Value::Array(entries);
        let resets = self.store.usage_resets()?;
        if !resets.is_empty() {
            body["reset_usage"] = resets
                .iter()
                .map(|(_, l, w)| window_json(&(*l, *w)))
                .collect();
        }
        self.sync_clock.in_flight = true;
        self.sync_clock.asked = false;
        Ok(Some(Outgoing {
            url: format!("{url}/api/v1/sync"),
            token,
            body,
            changes: outbox.into_iter().map(|o| o.id).collect(),
            ops: ops.into_iter().map(|(seq, _, _)| seq).collect(),
            usage,
            resets: resets.into_iter().map(|(seq, _, _)| seq).collect(),
            kept,
            history_answers: self.history_clock.answers,
        }))
    }

    /// Whether what other devices counted in a window isn't here yet.
    fn unheard(&self, k: &WindowKey) -> bool {
        self.usage.get(k).is_none_or(|u| u.shared.is_none())
    }

    /// The counters every device adds to: of combined budgets, and of what
    /// earns time, wherever it was spent (ADR 0046). A visit is on one device.
    pub(super) fn combined_rules(&self) -> BTreeSet<LineageId> {
        self.ruleset
            .rules
            .iter()
            .filter(|r| r.def.enabled)
            .filter(|r| match &r.def.spec {
                RuleSpec::Budget(b) => b.combined && b.window != Window::Visit,
                RuleSpec::Earning(_) => true,
                _ => false,
            })
            .map(Rule::counter)
            .collect()
    }

    /// The open window of each of them.
    fn open_windows(&self, now: Timestamp) -> BTreeSet<WindowKey> {
        let combined = self.combined_rules();
        self.with_ctx(now, |rs, ctx| {
            rs.rules
                .iter()
                .filter(|r| combined.contains(&r.counter()))
                .filter_map(|r| Some((r.counter(), rs.count_window(r, ctx)?)))
                .collect()
        })
    }

    /// The closed windows from which follows what is kept of earned time
    /// ([ADR 0053](../../../docs/adr/0053-kept-time.md)).
    fn earlier_windows(&self, now: Timestamp) -> BTreeSet<WindowKey> {
        let combined = self.combined_rules();
        self.with_ctx(now, |rs, ctx| {
            let mut out = BTreeSet::new();
            for r in rs.rules.iter().filter(|r| r.def.enabled) {
                let (RuleSpec::Budget(b), Some(open)) = (&r.def.spec, rs.count_window(r, ctx))
                else {
                    continue;
                };
                let earning: Vec<_> = rs.earning_for(&r.def.id).collect();
                if earning.iter().all(|(_, e)| e.keep.is_none()) {
                    continue;
                }
                let counters = earning.iter().map(|(e, _)| e.counter());
                let counters: Vec<LineageId> = counters
                    .chain([r.counter()])
                    .filter(|c| combined.contains(c))
                    .collect();
                for w in b.window.earlier(open) {
                    out.extend(counters.iter().map(|c| (*c, w)));
                }
            }
            out
        })
    }

    /// This device's counters, whole ([ADR 0042](../../../docs/adr/0042-combined-budgets.md)):
    /// every open window, the `earlier` ones, and closed ones the server has
    /// not heard the end of. Spans only where they are news.
    fn usage_payload(
        &self,
        now: Timestamp,
        earlier: BTreeSet<WindowKey>,
    ) -> (Vec<Value>, HashMap<WindowKey, Duration>) {
        let ms = |d: Duration| d.as_millis() as u64;
        let open = self.open_windows(now);
        let combined = self.combined_rules();
        let from = self.local(now).day - USAGE_DAYS;
        let mut closed: Vec<WindowKey> = self
            .usage
            .iter()
            .filter(|(k, _)| !open.contains(k))
            .filter(|((l, w), _)| combined.contains(l) && window_parts(*w).0 >= from)
            .filter(|(_, u)| ms(u.own.used) > u.shared.map_or(0, |s| ms(s.own)))
            .map(|(k, _)| *k)
            .filter(|k| !earlier.contains(k))
            .collect();
        closed.extend(earlier.difference(&open));
        closed.sort_unstable_by_key(|(l, w)| (std::cmp::Reverse(window_parts(*w)), *l));
        // The server refuses a sync that is too large, and it would be as
        // large the next time: what doesn't fit goes with that one.
        let keys: Vec<WindowKey> = open.into_iter().chain(closed).take(MAX_WINDOWS).collect();
        let mut room = MAX_SPANS_SENT;
        let mut entries = Vec::with_capacity(keys.len());
        let mut sent = HashMap::with_capacity(keys.len());
        for k in keys {
            let u = self.usage.get(&k).cloned().unwrap_or_default();
            let used = ms(u.own.used);
            let mut e = window_json(&k);
            e["generation"] = json!(u.generation);
            e["used_ms"] = json!(used);
            if !u.confirmed || u.shared.is_none_or(|s| ms(s.own) != used) {
                let Some(left) = room.checked_sub(u.own.spans.len()) else {
                    continue;
                };
                room = left;
                e["spans"] = json!(u.own.spans);
            }
            entries.push(e);
            sent.insert(k, u.own.used);
        }
        (entries, sent)
    }

    /// Takes the combined time of the windows `out` carried.
    fn take_usage(&mut self, out: &Outgoing, answers: &[UsageAnswer]) {
        let ms = Duration::from_millis;
        for a in answers {
            let k = (
                LineageId(a.lineage),
                window_start(a.window_day, a.window_hour),
            );
            let Some(sent) = out.usage.get(&k) else {
                continue;
            };
            let u = self.usage.entry(k).or_default();
            let since = u.own.used.saturating_sub(*sent);
            // The server may know of more (counted before a crash) or, after
            // a reset, of less.
            if a.used_ms != sent.as_millis() as u64 {
                u.own.used = ms(a.used_ms) + since;
            }
            if a.generation != u.generation {
                u.generation = a.generation;
                u.own.spans = Default::default();
            }
            u.shared = Some(SharedUsage {
                combined: ms(a.combined_ms),
                own: ms(a.used_ms),
            });
            u.confirmed = true;
            self.dirty.insert(k);
        }
    }

    /// This device's scope, waiting changes and budget lineages. Categories
    /// go as copies: the server knows no presets.
    fn join_payload(&mut self) -> Result<Value> {
        let bundle = Bundle {
            format: BUNDLE_FORMAT.into(),
            owner: Some(Owner::Personal { user: None }),
            settings: Some(self.settings.clone()),
            categories: self.ruleset.categories.values().cloned().collect(),
            rules: self.ruleset.rules.iter().map(|r| r.def.clone()).collect(),
        };
        let pending: Vec<Value> = self
            .store
            .pending()?
            .into_iter()
            .map(|p| {
                let mut v = json!({ "kind": p.kind, "item_id": p.item_id,
                                    "effective_at_ms": p.effective_ms });
                match p.new_def.as_deref().map(serde_json::from_str::<Value>) {
                    Some(Ok(def)) => v["def"] = def,
                    _ => v["remove"] = json!(true),
                }
                v
            })
            .collect();
        let mut lineages = serde_json::Map::new();
        for r in &self.ruleset.rules {
            lineages.insert(r.def.id.clone(), json!(r.lineage.0));
        }
        Ok(json!({ "bundle": bundle, "pending": pending, "lineages": lineages }))
    }

    /// Takes the server's answer to `out`: `Ok((status, body))`, or the
    /// transport's error.
    pub fn sync_answer(
        &mut self,
        out: &Outgoing,
        answer: std::result::Result<(u16, String), String>,
    ) -> Result<SyncReport> {
        self.sync_clock.in_flight = false;
        let now = self.clock.now();
        let report = match answer {
            Err(e) => SyncReport::new(SyncOutcome::Offline, Some(e)),
            Ok((200, body)) => match serde_json::from_str::<Answer>(&body) {
                Ok(a) => self.synced(out, a, now)?,
                Err(e) => {
                    SyncReport::new(SyncOutcome::Failed, Some(format!("unreadable answer: {e}")))
                }
            },
            Ok((status, body)) => {
                let e: ErrorAnswer = serde_json::from_str(&body).unwrap_or(ErrorAnswer {
                    error: String::new(),
                    message: format!("the server answered {status}"),
                });
                match (status, e.error.as_str()) {
                    (409, _) => {
                        self.store.delete_meta(JOINED)?;
                        SyncReport {
                            again: true,
                            ..SyncReport::new(SyncOutcome::JoinRequired, None)
                        }
                    }
                    (422, _) => {
                        self.store.transaction(|s| {
                            settle(s, out)?;
                            s.delete_meta(VERSION)?;
                            s.audit(now.wall.0, "sync_refused", &json!({ "message": e.message }))
                        })?;
                        SyncReport {
                            again: true,
                            ..SyncReport::new(
                                SyncOutcome::Refused,
                                Some(format!("The server undid your last changes: {}", e.message)),
                            )
                        }
                    }
                    (401, _) => {
                        self.leave_sync()?;
                        SyncReport::new(
                            SyncOutcome::Revoked,
                            Some(
                                "This device was removed from the server; its rules stay here."
                                    .into(),
                            ),
                        )
                    }
                    (403, "user_inactive") => {
                        SyncReport::new(SyncOutcome::Inactive, Some(e.message))
                    }
                    _ => SyncReport::new(SyncOutcome::Failed, Some(e.message)),
                }
            }
        };
        let ok = report.outcome == SyncOutcome::Synced;
        if ok {
            self.sync_clock.failures = 0;
        } else if report.outcome != SyncOutcome::Revoked {
            self.sync_clock.failures = self.sync_clock.failures.saturating_add(1);
            if let Some(m) = &report.message {
                self.store.set_meta(LAST_ERROR, m)?;
            }
        }
        let wait = if report.again || (ok && self.sync_clock.asked) {
            Duration::ZERO
        } else if ok {
            SYNC_EVERY
        } else {
            backoff(self.sync_clock.failures)
        };
        self.sync_clock.next_ms = now.wall.0 + wait.as_millis() as i64;
        Ok(report)
    }

    fn synced(&mut self, out: &Outgoing, a: Answer, now: Timestamp) -> Result<SyncReport> {
        self.store.transaction(|s| {
            settle(s, out)?;
            for seq in &out.resets {
                s.usage_reset_remove(*seq)?;
            }
            s.set_meta(JOINED, "1")?;
            s.set_meta(LAST_OK, &now.wall.0.to_string())?;
            if let Some(t) = a.server_time_ms {
                s.set_meta(CLOCK_OFFSET, &t.saturating_sub(now.wall.0).to_string())?;
            }
            s.delete_meta(LAST_ERROR)
        })?;
        if let Some(t) = a.server_time_ms {
            self.sync_clock.heard = Some((now, t));
        }
        let history = serde_json::from_value(a.history).ok();
        self.heard_of_history(history, out.history_answers)?;
        // Before the scope: it may move this time to other lineages.
        self.take_usage(out, a.usage.as_deref().unwrap_or_default());
        if out.kept {
            self.sync_clock.kept = Some(now.mono);
        }
        self.flush()?;
        self.recompute(now, false)?;
        let mut report = SyncReport {
            joined: a.joined,
            ..SyncReport::new(SyncOutcome::Synced, None)
        };
        if queued(&self.store)? > 0 {
            // Edited while this sync was under way: adopting now would undo
            // those edits until the next one. Send them first.
            self.store.delete_meta(VERSION)?;
            report.again = true;
            return Ok(report);
        }
        if let Some(scope) = a.scope {
            report.changed = self.adopt(scope, now)?;
            // New budgets, or ones the server knows by another lineage: what
            // other devices counted toward them is not here yet. Once: the
            // next answer carries no scope.
            let news = |k: &WindowKey| self.unheard(k);
            if a.usage.is_some() && self.open_windows(now).iter().any(news) {
                self.sync_soon();
            }
        }
        self.store.set_meta(VERSION, &a.version.to_string())?;
        Ok(report)
    }

    /// The server's scope and waiting changes replace this device's; each
    /// difference goes into the history.
    fn adopt(&mut self, scope: ScopeAnswer, now: Timestamp) -> Result<Vec<String>> {
        // Usage moves with lineages: write it out first.
        self.flush()?;
        let current = Scope {
            settings: self.settings.clone(),
            categories: self.ruleset.categories.clone(),
            rules: self.ruleset.rules.iter().map(|r| r.def.clone()).collect(),
        };
        let mut unreadable = Vec::new();
        let cats: Categories = readable(
            ItemKind::Category,
            scope.bundle.categories,
            |id| current.categories.get(&CategoryId::new(id)).cloned(),
            &mut unreadable,
        )
        .into_iter()
        .map(|c: Category| (c.id.clone(), c))
        .collect();
        let rules: Vec<RuleDef> = readable(
            ItemKind::Rule,
            scope.bundle.rules,
            |id| current.rules.iter().find(|r| r.id == id).cloned(),
            &mut unreadable,
        );
        let settings: Option<Settings> = serde_json::from_value(scope.bundle.settings).ok();
        let plan = scope::plan(
            &current,
            Desired {
                settings: settings.as_ref(),
                categories: &cats,
                rules: &rules,
            },
        );
        let positions: HashMap<&str, i64> = rules
            .iter()
            .enumerate()
            .map(|(i, r)| (r.id.as_str(), i as i64))
            .collect();
        let pending: Vec<PendingRow> = scope
            .pending
            .iter()
            .map(|w| PendingRow {
                id: 0,
                created_ms: w.requested_at_ms,
                effective_ms: w.effective_at_ms,
                kind: w.kind,
                item_id: w.item_id.clone(),
                new_def: w.def.as_ref().map(Value::to_string),
                summary: w.summary.clone(),
                direction: direction_key(w.direction).into(),
                change_id: Some(w.id.to_string()),
            })
            .collect();
        let changed: Vec<String> = plan.proposed.iter().map(|p| p.described()).collect();
        self.store.transaction(|s| {
            for p in &plan.proposed {
                apply_change(
                    s,
                    now.wall.0,
                    Change {
                        kind: p.kind,
                        id: &p.id,
                        def: p.new_def.as_deref(),
                        position: positions.get(p.id.as_str()).copied(),
                        direction: p.direction,
                        summary: &format!("{} · synced", p.described()),
                        delayed: false,
                    },
                )?;
            }
            for (kind, id) in &plan.unchanged {
                if let (ItemKind::Rule, Some(pos)) = (kind, positions.get(id.as_str())) {
                    s.set_rule_position(id, *pos)?;
                }
            }
            s.replace_pending(&pending)?;
            let lineages = scope
                .lineages
                .iter()
                .map(|(rule, l)| (rule.clone(), LineageId(*l)))
                .collect();
            s.adopt_lineages(&lineages)?;
            if unreadable.is_empty() {
                s.delete_meta(UNREADABLE)?;
            } else {
                s.set_meta(UNREADABLE, &json!(unreadable).to_string())?;
            }
            s.audit(
                now.wall.0,
                "scope_synced",
                &json!({ "changed": changed, "pending": pending.len() }),
            )
        })?;
        self.reload()?;
        // Lineages may have moved.
        self.load_usage(now)?;
        self.recompute(now, false)?;
        self.seed_budget_levels(now);
        Ok(changed)
    }
}

/// Forgets what `out` carried: the server answered for all of it.
fn settle(s: &Store, out: &Outgoing) -> crate::store::Result<()> {
    for id in &out.changes {
        s.outbox_remove(id)?;
    }
    for seq in &out.ops {
        s.sync_op_remove(*seq)?;
    }
    Ok(())
}

#[cfg(test)]
pub(super) mod tests;
