//! Enrolled mode: the personal scope synced with a server
//! ([ADR 0039](../../../docs/adr/0039-personal-sync.md)).
//!
//! Sans-IO: [`Engine::sync_request`] builds what to send and
//! [`Engine::sync_answer`] takes the server's answer (or the transport's
//! failure); `crate::sync` moves the bytes. Edits keep applying locally as
//! in standalone mode and are queued in an outbox; each answer replaces the
//! local scope and waiting changes with the server's.

use std::collections::{BTreeMap, HashMap};
use std::time::Duration;

use clockblock_model::bundle::{BUNDLE_FORMAT, Bundle, Owner};
use clockblock_model::category::Categories;
use clockblock_model::change::Direction;
use clockblock_model::ids::LineageId;
use clockblock_model::scope::{self, Desired, ItemKind, Scope};
use clockblock_model::time::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;

use super::{Change, Engine, EngineError, Result, apply_change, direction_key};
use crate::store::{PendingRow, Store};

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
];

/// In memory only: when to sync next, and whether a sync is under way.
#[derive(Debug, Default)]
pub(super) struct SyncClock {
    next_ms: i64,
    failures: u32,
    in_flight: bool,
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
}

#[derive(Debug, Deserialize)]
struct ScopeAnswer {
    bundle: Bundle,
    #[serde(default)]
    lineages: BTreeMap<String, Uuid>,
    #[serde(default)]
    pending: Vec<WaitingAnswer>,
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
            s.audit(
                now,
                "sync_enrolled",
                &json!({ "server": e.url, "device": e.device_id, "user": e.user_name }),
            )
        })?;
        self.sync_clock = SyncClock::default();
        Ok(())
    }

    /// Back to standalone: the rules and waiting changes stay, local.
    pub fn leave_sync(&mut self) -> Result<()> {
        let now = self.clock.now().wall.0;
        let server = self.meta_of(URL)?;
        self.store.transaction(|s| {
            for k in KEYS {
                s.delete_meta(k)?;
            }
            s.clear_sync_queue()?;
            s.clear_pending_change_ids()?;
            s.audit(now, "sync_left", &json!({ "server": server }))
        })?;
        self.sync_clock = SyncClock::default();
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
    }

    /// What to send, if enrolled and no sync is under way.
    pub fn sync_request(&mut self) -> Result<Option<Outgoing>> {
        if self.sync_clock.in_flight {
            return Ok(None);
        }
        let (Some(url), Some(token)) = (self.meta_of(URL)?, self.meta_of(TOKEN)?) else {
            return Ok(None);
        };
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
        self.sync_clock.in_flight = true;
        Ok(Some(Outgoing {
            url: format!("{url}/api/v1/sync"),
            token,
            body,
            changes: outbox.into_iter().map(|o| o.id).collect(),
            ops: ops.into_iter().map(|(seq, _, _)| seq).collect(),
        }))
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
        let wait = if report.again {
            Duration::ZERO
        } else if ok {
            SYNC_EVERY
        } else {
            // 30 s, 1 min, 2 min, 4 min, then every 5 min.
            let n = self.sync_clock.failures.saturating_sub(1).min(4);
            SYNC_EVERY.saturating_mul(1 << n).min(MAX_BACKOFF)
        };
        self.sync_clock.next_ms = now.wall.0 + wait.as_millis() as i64;
        Ok(report)
    }

    fn synced(&mut self, out: &Outgoing, a: Answer, now: Timestamp) -> Result<SyncReport> {
        self.store.transaction(|s| {
            settle(s, out)?;
            s.set_meta(JOINED, "1")?;
            s.set_meta(LAST_OK, &now.wall.0.to_string())?;
            s.delete_meta(LAST_ERROR)
        })?;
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
        }
        self.store.set_meta(VERSION, &a.version.to_string())?;
        Ok(report)
    }

    /// The server's scope and waiting changes replace this device's; each
    /// difference goes into the history.
    fn adopt(&mut self, scope: ScopeAnswer, now: Timestamp) -> Result<Vec<String>> {
        // Usage moves with lineages: write it out first.
        self.flush()?;
        let b = scope.bundle;
        let current = Scope {
            settings: self.settings.clone(),
            categories: self.ruleset.categories.clone(),
            rules: self.ruleset.rules.iter().map(|r| r.def.clone()).collect(),
        };
        let cats: Categories = b
            .categories
            .iter()
            .map(|c| (c.id.clone(), c.clone()))
            .collect();
        let plan = scope::plan(
            &current,
            Desired {
                settings: b.settings.as_ref(),
                categories: &cats,
                rules: &b.rules,
            },
        );
        let positions: HashMap<&str, i64> = b
            .rules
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
            s.audit(
                now.wall.0,
                "scope_synced",
                &json!({ "changed": changed, "pending": pending.len() }),
            )
        })?;
        self.reload()?;
        // Lineages may have moved: read usage again.
        self.usage.clear();
        let today = self.local(now).day;
        for (l, d, u) in self.store.usage(today - 8)? {
            self.usage.insert((l, d), u);
        }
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
mod tests;
