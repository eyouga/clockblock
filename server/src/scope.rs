//! Personal scopes on the server
//! ([ADR 0039](../../docs/adr/0039-personal-sync.md),
//! [rules.md §6](../../docs/rules.md#6-change-requests)).
//!
//! The server holds each account's settings, categories and rules, and
//! judges every change to them with the planner devices use
//! ([`clockblock_model::scope`]), so both always agree on what tightens. A
//! sync is one transaction, with the account's row locked so its devices
//! take turns:
//!
//! 1. a device's first sync joins it: the account's first device imports
//!    its scope, later ones merge theirs in as changes;
//! 2. waiting changes that are due are applied (lazily: no timer);
//! 3. the device's edits, one after another, then cancels (so an edit sent
//!    in the same sync can be cancelled), then apply-now (dev mode);
//! 4. the scope with every waiting change applied must still be a valid
//!    bundle, or the whole sync is refused and nothing is kept;
//! 5. the time it counted toward budgets, against the account's other
//!    devices' ([`crate::budgets`]).

use std::collections::{BTreeMap, HashMap, HashSet};

use clockblock_model::bundle::{BUNDLE_FORMAT, Bundle, Owner, Settings};
use clockblock_model::category::{Category, CategoryId};
use clockblock_model::change::Direction;
use clockblock_model::ids::{DeviceId, UserId};
use clockblock_model::rules::RuleDef;
use clockblock_model::scope::{
    self, Desired, ItemKind, SETTINGS_ID, Scope, free_id, rename_rule_refs, union_category,
};
use clockblock_model::time::UnixMillis;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio_postgres::{Client, GenericClient, Row};
use uuid::Uuid;

use crate::audit::{self, Actor};
use crate::auth::DeviceAuth;
use crate::budgets::{self, SentUsage, UsageTotal, WindowKey};
use crate::db::{DbError, from_sql_time, sql_time};

/// The most changes, cancels or apply-nows one sync may carry.
pub const MAX_BATCH: usize = 1000;
/// The most categories, and the most rules, a scope may hold.
pub const MAX_ITEMS: usize = 1000;

// ---- wire types ---------------------------------------------------------------

/// `POST /api/v1/sync` ([protocol.md §5](../../docs/protocol.md#5-rest-for-enrollment-and-sync)).
#[derive(Debug, Default, Deserialize)]
pub struct SyncRequest {
    /// The scope version the device holds; absent before its first sync.
    #[serde(default)]
    pub version: Option<i64>,
    /// The device is in dev mode; honoured only if the server allows it.
    #[serde(default)]
    pub dev_mode: bool,
    /// Required on a device's first sync; ignored once it joined.
    #[serde(default)]
    pub join: Option<Join>,
    /// Edits made on the device, oldest first.
    #[serde(default)]
    pub changes: Vec<SentChange>,
    /// Waiting changes to withdraw.
    #[serde(default)]
    pub cancel: Vec<Uuid>,
    /// Waiting changes to apply now (dev mode).
    #[serde(default)]
    pub apply_now: Vec<Uuid>,
    /// What the device counted toward its budget windows (ADR 0042).
    #[serde(default)]
    pub usage: Vec<SentUsage>,
    /// Windows to put back to zero, on every device (dev mode).
    #[serde(default)]
    pub reset_usage: Vec<WindowKey>,
}

#[derive(Debug, Deserialize)]
pub struct Join {
    /// The device's scope: a `clockblock.bundle/v1`, categories as copies.
    pub bundle: Value,
    /// Its waiting changes.
    #[serde(default)]
    pub pending: Vec<JoinPending>,
    /// Its budget lineages by rule id; kept when it imports.
    #[serde(default)]
    pub lineages: BTreeMap<String, Uuid>,
}

#[derive(Debug, Deserialize)]
pub struct JoinPending {
    #[serde(flatten)]
    pub item: SentItem,
    pub effective_at_ms: i64,
}

/// An item set to a definition (`def`), or removed (`remove: true`).
#[derive(Debug, Deserialize)]
pub struct SentItem {
    pub kind: ItemKind,
    pub item_id: String,
    #[serde(default)]
    pub def: Option<Value>,
    #[serde(default)]
    pub remove: bool,
}

#[derive(Debug, Deserialize)]
pub struct SentChange {
    /// Chosen by the device: a retried sync answers it as the first did.
    pub id: Uuid,
    #[serde(flatten)]
    pub item: SentItem,
    /// The rule's place in the device's order.
    #[serde(default)]
    pub position: Option<i64>,
}

#[derive(Debug, Serialize)]
pub struct SyncResponse {
    pub version: i64,
    /// Set on the sync that joined the device.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub joined: Option<JoinedAs>,
    /// What became of each change, cancel and apply-now sent, in that order.
    pub results: Vec<Outcome>,
    /// The whole scope, unless the device already holds `version`.
    pub scope: Option<ScopeState>,
    /// The combined time of the windows sent.
    pub usage: Vec<UsageTotal>,
    /// Whether this sync honoured the device's dev mode.
    pub dev_mode: bool,
    pub server_time_ms: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum JoinedAs {
    /// The account's first device: its scope became the account's.
    Import,
    /// Its items were merged in as changes.
    Merge,
}

impl JoinedAs {
    fn as_str(self) -> &'static str {
        match self {
            JoinedAs::Import => "import",
            JoinedAs::Merge => "merge",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Outcome {
    pub id: Uuid,
    pub status: Status,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effective_at_ms: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

impl Outcome {
    fn new(id: Uuid, status: Status) -> Self {
        Self {
            id,
            status,
            effective_at_ms: None,
            reason: None,
        }
    }

    fn at(id: Uuid, status: Status, at: UnixMillis) -> Self {
        Self {
            effective_at_ms: Some(at.0),
            ..Self::new(id, status)
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    /// In effect since `effective_at_ms`.
    Applied,
    /// Waits until `effective_at_ms`.
    Pending,
    /// Asked for what is already there.
    Unchanged,
    /// A later change to the same item replaced it.
    Superseded,
    Cancelled,
    NotFound,
    /// Not allowed: `reason` says why.
    Refused,
}

impl Status {
    fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "applied" => Status::Applied,
            "pending" => Status::Pending,
            "superseded" => Status::Superseded,
            "cancelled" => Status::Cancelled,
            _ => return None,
        })
    }
}

#[derive(Debug, Serialize)]
pub struct ScopeState {
    pub bundle: Bundle,
    /// Budget lineage of each rule.
    pub lineages: BTreeMap<String, Uuid>,
    /// Waiting changes, the soonest first.
    pub pending: Vec<Waiting>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Waiting {
    pub id: Uuid,
    pub kind: ItemKind,
    pub item_id: String,
    /// `None`: the item is removed.
    pub def: Option<Value>,
    #[serde(skip)]
    pub position: Option<i64>,
    pub direction: Direction,
    pub summary: String,
    pub requested_at_ms: i64,
    pub effective_at_ms: i64,
}

#[derive(Debug, thiserror::Error)]
pub enum SyncError {
    #[error("this device has not joined its account's rules yet: send `join` with them")]
    JoinRequired,
    #[error("{0}")]
    Invalid(String),
    /// The result would not be a valid scope: nothing was kept.
    #[error("{0}")]
    Refused(String),
    #[error(transparent)]
    Db(#[from] DbError),
}

impl From<tokio_postgres::Error> for SyncError {
    fn from(e: tokio_postgres::Error) -> Self {
        SyncError::Db(e.into())
    }
}

// ---- parsing ------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
enum Def {
    Settings(Settings),
    Category(Category),
    Rule(RuleDef),
}

impl Def {
    fn to_json(&self) -> Value {
        match self {
            Def::Settings(s) => serde_json::to_value(s),
            Def::Category(c) => serde_json::to_value(c),
            Def::Rule(r) => serde_json::to_value(r),
        }
        .expect("definitions always serialize")
    }
}

#[derive(Debug, Clone)]
struct Edit {
    id: Uuid,
    kind: ItemKind,
    item_id: String,
    /// `None`: remove the item.
    def: Option<Def>,
    position: Option<i64>,
    /// Applies by then at the latest: an import keeps a device's due times.
    not_after: Option<UnixMillis>,
}

impl Edit {
    fn new(kind: ItemKind, item_id: &str, def: Option<Def>) -> Self {
        Self {
            id: Uuid::new_v4(),
            kind,
            item_id: item_id.to_owned(),
            def,
            position: None,
            not_after: None,
        }
    }
}

struct ParsedJoin {
    bundle: Bundle,
    pending: Vec<Edit>,
    lineages: BTreeMap<String, Uuid>,
}

fn parse_def(kind: ItemKind, item_id: &str, v: Value) -> Result<Def, String> {
    let what = format!("{} {item_id}", kind.as_str());
    match kind {
        ItemKind::Settings => {
            if item_id != SETTINGS_ID {
                return Err(format!("the settings item is called {SETTINGS_ID:?}"));
            }
            serde_json::from_value(v)
                .map(Def::Settings)
                .map_err(|e| format!("settings: {e}"))
        }
        ItemKind::Category => {
            let c: Category = serde_json::from_value(v).map_err(|e| format!("{what}: {e}"))?;
            if c.id.0 != item_id {
                return Err(format!("{what}: its definition says {}", c.id.0));
            }
            if c.preset.is_some() {
                return Err(format!("{what}: send the preset's copy, not its name"));
            }
            Ok(Def::Category(c))
        }
        ItemKind::Rule => {
            let r: RuleDef = serde_json::from_value(v).map_err(|e| format!("{what}: {e}"))?;
            if r.id != item_id {
                return Err(format!("{what}: its definition says {}", r.id));
            }
            r.validate().map_err(|e| format!("{what}: {e}"))?;
            Ok(Def::Rule(r))
        }
    }
}

fn parse_item(item: SentItem) -> Result<(ItemKind, String, Option<Def>), String> {
    let SentItem {
        kind,
        item_id,
        def,
        remove,
    } = item;
    let def = match (def, remove) {
        (Some(_), true) => {
            return Err(format!(
                "{} {item_id}: a definition or remove, not both",
                kind.as_str()
            ));
        }
        (None, false) => {
            return Err(format!(
                "{} {item_id}: a definition or remove is needed",
                kind.as_str()
            ));
        }
        (None, true) if kind == ItemKind::Settings => {
            return Err("settings can't be removed".into());
        }
        (None, true) => None,
        (Some(v), false) => Some(parse_def(kind, &item_id, v)?),
    };
    Ok((kind, item_id, def))
}

fn parse_join(join: Join) -> Result<ParsedJoin, String> {
    let bundle: Bundle =
        serde_json::from_value(join.bundle).map_err(|e| format!("join.bundle: {e}"))?;
    bundle.validate().map_err(|e| format!("join.bundle: {e}"))?;
    if !matches!(bundle.owner, None | Some(Owner::Personal { .. })) {
        return Err("join.bundle: only personal rules can join".into());
    }
    if let Some(c) = bundle.categories.iter().find(|c| c.preset.is_some()) {
        return Err(format!(
            "join.bundle: category {}: send the preset's copy, not its name",
            c.id.0
        ));
    }
    if join.pending.len() > MAX_BATCH {
        return Err(format!("join.pending: at most {MAX_BATCH}"));
    }
    let pending = join
        .pending
        .into_iter()
        .map(|p| {
            let (kind, item_id, def) = parse_item(p.item)?;
            Ok(Edit {
                not_after: Some(UnixMillis(p.effective_at_ms)),
                ..Edit::new(kind, &item_id, def)
            })
        })
        .collect::<Result<_, String>>()?;
    Ok(ParsedJoin {
        bundle,
        pending,
        lineages: join.lineages,
    })
}

// ---- the scope in memory ------------------------------------------------------

fn put(s: &mut Scope, kind: ItemKind, id: &str, def: Option<&Def>) {
    match (kind, def) {
        (_, Some(Def::Settings(x))) => s.settings = x.clone(),
        (_, Some(Def::Category(c))) => {
            s.categories.insert(c.id.clone(), c.clone());
        }
        (_, Some(Def::Rule(r))) => match s.rules.iter_mut().find(|x| x.id == r.id) {
            Some(x) => *x = r.clone(),
            None => s.rules.push(r.clone()),
        },
        (ItemKind::Category, None) => {
            s.categories.remove(&CategoryId(id.to_owned()));
        }
        (ItemKind::Rule, None) => s.rules.retain(|x| x.id != id),
        (ItemKind::Settings, None) => {}
    }
}

fn item_json(s: &Scope, kind: ItemKind, id: &str) -> Option<Value> {
    let v = match kind {
        ItemKind::Settings => serde_json::to_value(&s.settings),
        ItemKind::Category => serde_json::to_value(s.categories.get(&CategoryId(id.to_owned()))?),
        ItemKind::Rule => serde_json::to_value(s.rules.iter().find(|r| r.id == id)?),
    };
    Some(v.expect("definitions always serialize"))
}

fn bundle_of(s: &Scope) -> Bundle {
    Bundle {
        format: BUNDLE_FORMAT.into(),
        owner: Some(Owner::Personal { user: None }),
        settings: Some(s.settings.clone()),
        categories: s.categories.values().cloned().collect(),
        rules: s.rules.clone(),
    }
}

// ---- storage ------------------------------------------------------------------

struct Ctx {
    user: UserId,
    device: DeviceId,
    now: UnixMillis,
    dev: bool,
}

impl Ctx {
    fn actor(&self) -> Actor {
        Actor::Device {
            user: self.user,
            device: self.device,
        }
    }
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

/// The applied items of `user`'s scope (empty if it has none).
async fn load(db: &impl GenericClient, user: UserId) -> Result<Scope, DbError> {
    let rows = db
        .query(
            "SELECT kind, item_id, def FROM scope_items WHERE user_id = $1 \
             ORDER BY kind, position, item_id",
            &[&user.0],
        )
        .await?;
    let mut s = Scope::default();
    for r in rows {
        let (kind, id): (String, String) = (r.get(0), r.get(1));
        let kind =
            ItemKind::parse(&kind).ok_or_else(|| DbError::Corrupt(format!("item kind {kind}")))?;
        let def = parse_def(kind, &id, r.get(2)).map_err(DbError::Corrupt)?;
        put(&mut s, kind, &id, Some(&def));
    }
    Ok(s)
}

const WAITING: &str = "SELECT id, kind, item_id, new_def, position, direction, summary, \
                       requested_at, effective_at FROM change_requests \
                       WHERE user_id = $1 AND status = 'pending'";

fn waiting_row(r: &Row) -> Result<Waiting, DbError> {
    let kind: String = r.get(1);
    Ok(Waiting {
        id: r.get(0),
        kind: ItemKind::parse(&kind)
            .ok_or_else(|| DbError::Corrupt(format!("change kind {kind}")))?,
        item_id: r.get(2),
        def: r.get(3),
        position: r.get(4),
        direction: parse_direction(r.get(5)),
        summary: r.get(6),
        requested_at_ms: from_sql_time(r.get(7)).0,
        effective_at_ms: from_sql_time(r.get(8)).0,
    })
}

/// Waiting changes, the soonest first.
async fn waiting(db: &impl GenericClient, user: UserId) -> Result<Vec<Waiting>, DbError> {
    let sql = format!("{WAITING} ORDER BY effective_at, kind, item_id");
    db.query(&sql, &[&user.0])
        .await?
        .iter()
        .map(waiting_row)
        .collect()
}

async fn waiting_for(
    db: &impl GenericClient,
    user: UserId,
    kind: ItemKind,
    item_id: &str,
) -> Result<Option<Waiting>, DbError> {
    let sql = format!("{WAITING} AND kind = $2 AND item_id = $3");
    db.query_opt(&sql, &[&user.0, &kind.as_str(), &item_id])
        .await?
        .as_ref()
        .map(waiting_row)
        .transpose()
}

/// Sets or removes an item. A rule without a position goes last.
async fn put_item(
    db: &impl GenericClient,
    user: UserId,
    kind: ItemKind,
    item_id: &str,
    def: Option<&Value>,
    position: Option<i64>,
) -> Result<(), DbError> {
    let Some(def) = def else {
        db.execute(
            "DELETE FROM scope_items WHERE user_id = $1 AND kind = $2 AND item_id = $3",
            &[&user.0, &kind.as_str(), &item_id],
        )
        .await?;
        return Ok(());
    };
    db.execute(
        "INSERT INTO scope_items (user_id, kind, item_id, position, def) \
         VALUES ($1, $2, $3, COALESCE($4::bigint, (SELECT COALESCE(MAX(position) + 1, 0) \
         FROM scope_items WHERE user_id = $1 AND kind = $2)), $5) \
         ON CONFLICT (user_id, kind, item_id) \
         DO UPDATE SET def = EXCLUDED.def, position = COALESCE($4::bigint, scope_items.position)",
        &[&user.0, &kind.as_str(), &item_id, &position, def],
    )
    .await?;
    if kind == ItemKind::Rule {
        // Stable per rule id, never reused (rules.md §8).
        db.execute(
            "INSERT INTO rule_lineages (user_id, rule_id, lineage) VALUES ($1, $2, $3) \
             ON CONFLICT DO NOTHING",
            &[&user.0, &item_id, &Uuid::new_v4()],
        )
        .await?;
    }
    Ok(())
}

/// Ends the waiting change of an item, if there is one.
async fn end_waiting(
    db: &impl GenericClient,
    ctx: &Ctx,
    kind: ItemKind,
    item_id: &str,
    status: &str,
) -> Result<bool, DbError> {
    let n = db
        .execute(
            "UPDATE change_requests SET status = $4, decided_at = $5 \
             WHERE user_id = $1 AND kind = $2 AND item_id = $3 AND status = 'pending'",
            &[
                &ctx.user.0,
                &kind.as_str(),
                &item_id,
                &status,
                &sql_time(ctx.now),
            ],
        )
        .await?;
    Ok(n > 0)
}

struct NewChange<'a> {
    id: Uuid,
    origin: &'static str,
    kind: ItemKind,
    item_id: &'a str,
    old_def: Option<Value>,
    new_def: Option<Value>,
    position: Option<i64>,
    direction: Direction,
    summary: String,
}

async fn insert_change(
    db: &impl GenericClient,
    ctx: &Ctx,
    c: &NewChange<'_>,
    applied: bool,
    effective_at: UnixMillis,
) -> Result<(), DbError> {
    let decided_at = applied.then(|| sql_time(ctx.now));
    db.execute(
        "INSERT INTO change_requests (id, user_id, device_id, origin, kind, item_id, old_def, \
         new_def, position, direction, summary, status, dev_mode, requested_at, effective_at, \
         decided_at) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16)",
        &[
            &c.id,
            &ctx.user.0,
            &ctx.device.0,
            &c.origin,
            &c.kind.as_str(),
            &c.item_id,
            &c.old_def,
            &c.new_def,
            &c.position,
            &direction_key(c.direction),
            &c.summary,
            &if applied { "applied" } else { "pending" },
            &ctx.dev,
            &sql_time(ctx.now),
            &sql_time(effective_at),
            &decided_at,
        ],
    )
    .await?;
    Ok(())
}

/// The status of a change this account made, if there is one.
async fn outcome_of(db: &impl GenericClient, ctx: &Ctx, id: Uuid) -> Result<Outcome, DbError> {
    let row = db
        .query_opt(
            "SELECT status, effective_at FROM change_requests WHERE id = $1 AND user_id = $2",
            &[&id, &ctx.user.0],
        )
        .await?;
    Ok(match row {
        None => Outcome::new(id, Status::NotFound),
        Some(r) => {
            let status: String = r.get(0);
            let status = Status::parse(&status)
                .ok_or_else(|| DbError::Corrupt(format!("change status {status}")))?;
            Outcome::at(id, status, from_sql_time(r.get(1)))
        }
    })
}

// ---- judging changes ----------------------------------------------------------

/// Judges `edits` against the scope as it is, each under the scope's policy
/// ([rules.md §6](../../docs/rules.md#6-change-requests)), and records them.
/// `withdraw`: an edit back to the current definition cancels the item's
/// waiting change (a person undoing their edit), as on a device.
async fn submit(
    db: &impl GenericClient,
    ctx: &Ctx,
    origin: &'static str,
    edits: Vec<Edit>,
    withdraw: bool,
    results: &mut Vec<Outcome>,
) -> Result<bool, SyncError> {
    if edits.is_empty() {
        return Ok(false);
    }
    let ids: Vec<Uuid> = edits.iter().map(|e| e.id).collect();
    let seen: HashMap<Uuid, Uuid> = db
        .query(
            "SELECT id, user_id FROM change_requests WHERE id = ANY($1)",
            &[&ids],
        )
        .await?
        .iter()
        .map(|r| (r.get(0), r.get(1)))
        .collect();
    let mut current = load(db, ctx.user).await?;
    let mut dirty = false;
    for e in edits {
        match seen.get(&e.id) {
            Some(owner) if *owner == ctx.user.0 => {
                results.push(outcome_of(db, ctx, e.id).await?);
                continue;
            }
            Some(_) => {
                return Err(SyncError::Invalid(format!(
                    "change {} is already used",
                    e.id
                )));
            }
            None => {}
        }
        // Each edit is judged against the scope the edits before it left,
        // as on the device that made them: a tighten followed by a loosen
        // keeps the tighten while the loosen waits.
        let mut desired = current.clone();
        put(&mut desired, e.kind, &e.item_id, e.def.as_ref());
        let plan = scope::plan(
            &current,
            Desired {
                settings: Some(&desired.settings),
                categories: &desired.categories,
                rules: &desired.rules,
            },
        );
        let Some(p) = plan.proposed.into_iter().next() else {
            if let (ItemKind::Rule, Some(pos)) = (e.kind, e.position) {
                dirty |= db
                    .execute(
                        "UPDATE scope_items SET position = $4 WHERE user_id = $1 AND kind = $2 \
                         AND item_id = $3 AND position <> $4",
                        &[&ctx.user.0, &e.kind.as_str(), &e.item_id, &pos],
                    )
                    .await?
                    > 0;
            }
            if withdraw {
                dirty |= end_waiting(db, ctx, e.kind, &e.item_id, "cancelled").await?;
            }
            results.push(Outcome::new(e.id, Status::Unchanged));
            continue;
        };
        let change = NewChange {
            id: e.id,
            origin,
            kind: e.kind,
            item_id: &e.item_id,
            old_def: item_json(&current, e.kind, &e.item_id),
            new_def: e.def.as_ref().map(Def::to_json),
            position: e.position,
            direction: p.direction,
            summary: p.described(),
        };
        let policy = current.settings.policy.clone();
        let delay = scope::delay(p.direction, &policy, ctx.dev);
        let mut effective = UnixMillis(ctx.now.0.saturating_add(delay.as_millis() as i64));
        if let Some(t) = e.not_after {
            effective = effective.min(t);
        }
        dirty = true;
        if effective <= ctx.now {
            put_item(
                db,
                ctx.user,
                e.kind,
                &e.item_id,
                change.new_def.as_ref(),
                e.position,
            )
            .await?;
            end_waiting(db, ctx, e.kind, &e.item_id, "superseded").await?;
            insert_change(db, ctx, &change, true, ctx.now).await?;
            put(&mut current, e.kind, &e.item_id, e.def.as_ref());
            results.push(Outcome::at(e.id, Status::Applied, ctx.now));
            continue;
        }
        if let Some(w) = waiting_for(db, ctx.user, e.kind, &e.item_id).await? {
            if w.def == change.new_def {
                // The same change already waits: it keeps its due time.
                results.push(Outcome::at(
                    e.id,
                    Status::Pending,
                    UnixMillis(w.effective_at_ms),
                ));
                continue;
            }
            end_waiting(db, ctx, e.kind, &e.item_id, "superseded").await?;
        }
        insert_change(db, ctx, &change, false, effective).await?;
        results.push(Outcome::at(e.id, Status::Pending, effective));
    }
    Ok(dirty)
}

/// The account's first device: its scope becomes the account's as it is.
/// Its waiting changes keep their due times, within the policy.
async fn import(db: &impl GenericClient, ctx: &Ctx, join: ParsedJoin) -> Result<(), SyncError> {
    let b = join.bundle;
    db.execute(
        "INSERT INTO personal_scopes (user_id, version, imported_by, created_at, updated_at) \
         VALUES ($1, 0, $2, $3, $3)",
        &[&ctx.user.0, &ctx.device.0, &sql_time(ctx.now)],
    )
    .await?;
    let settings = Def::Settings(b.settings.clone().unwrap_or_default());
    put_item(
        db,
        ctx.user,
        ItemKind::Settings,
        SETTINGS_ID,
        Some(&settings.to_json()),
        None,
    )
    .await?;
    for c in &b.categories {
        let def = Def::Category(c.clone()).to_json();
        put_item(db, ctx.user, ItemKind::Category, &c.id.0, Some(&def), None).await?;
    }
    for (i, r) in b.rules.iter().enumerate() {
        if let Some(l) = join.lineages.get(&r.id) {
            db.execute(
                "INSERT INTO rule_lineages (user_id, rule_id, lineage) VALUES ($1, $2, $3) \
                 ON CONFLICT DO NOTHING",
                &[&ctx.user.0, &r.id, l],
            )
            .await?;
        }
        let def = Def::Rule(r.clone()).to_json();
        put_item(
            db,
            ctx.user,
            ItemKind::Rule,
            &r.id,
            Some(&def),
            Some(i as i64),
        )
        .await?;
    }
    let waiting = join.pending.len();
    submit(db, ctx, "import", join.pending, false, &mut Vec::new()).await?;
    audit::record(
        db,
        ctx.now,
        ctx.actor(),
        "scope.imported",
        ("personal_scope", Some(ctx.user.0)),
        json!({
            "categories": b.categories.len(),
            "rules": b.rules.len(),
            "pending": waiting,
        }),
    )
    .await?;
    Ok(())
}

/// A later device: each of its items is a change to the account's scope,
/// never a removal. A category both have becomes their union.
/// The account's budget lineages by rule id, retired ids included.
async fn all_lineages(
    db: &impl GenericClient,
    user: UserId,
) -> Result<BTreeMap<String, Uuid>, DbError> {
    Ok(db
        .query(
            "SELECT rule_id, lineage FROM rule_lineages WHERE user_id = $1",
            &[&user.0],
        )
        .await?
        .iter()
        .map(|r| (r.get::<_, String>(0), r.get::<_, Uuid>(1)))
        .collect())
}

/// A joining device's rules that clash with the account's: same id, but
/// another rule (not the same definition, not the same budget lineage).
/// Both are kept: the device's gets a free id, old id → new id.
fn clashes(
    current: &Scope,
    lineages: &BTreeMap<String, Uuid>,
    join: &ParsedJoin,
) -> BTreeMap<String, String> {
    let mut taken: HashSet<String> = lineages.keys().cloned().collect();
    taken.extend(current.rules.iter().map(|r| r.id.clone()));
    taken.extend(join.bundle.rules.iter().map(|r| r.id.clone()));
    let mut renamed = BTreeMap::new();
    for r in &join.bundle.rules {
        let Some(theirs) = current.rules.iter().find(|t| t.id == r.id) else {
            continue;
        };
        let same_lineage = join
            .lineages
            .get(&r.id)
            .is_some_and(|l| lineages.get(&r.id) == Some(l));
        if theirs == r || same_lineage {
            continue;
        }
        let id = free_id(&r.id, |id| taken.contains(id));
        taken.insert(id.clone());
        renamed.insert(r.id.clone(), id);
    }
    renamed
}

async fn merge(db: &impl GenericClient, ctx: &Ctx, mut join: ParsedJoin) -> Result<(), SyncError> {
    let current = load(db, ctx.user).await?;
    let lineages = all_lineages(db, ctx.user).await?;
    // Rules are told apart by id within a device only: two devices can each
    // have made a `budget`. Keep both rather than letting one replace the
    // other (ADR 0039).
    let renamed = clashes(&current, &lineages, &join);
    let rename = |id: &mut String| {
        if let Some(new) = renamed.get(id.as_str()) {
            id.clone_from(new);
        }
    };
    let device: Option<String> = if renamed.is_empty() {
        None
    } else {
        db.query_opt("SELECT name FROM devices WHERE id = $1", &[&ctx.device.0])
            .await?
            .map(|row| row.get(0))
    };
    // Two rules of one name otherwise: say where this one came from.
    let relabel = |r: &mut RuleDef| {
        if let (true, false, Some(d)) = (renamed.contains_key(&r.id), r.name.is_empty(), &device) {
            r.name = format!("{} ({d})", r.name);
        }
        rename(&mut r.id);
        rename_rule_refs(r, &renamed);
    };
    join.bundle.rules.iter_mut().for_each(relabel);
    for e in &mut join.pending {
        if e.kind == ItemKind::Rule {
            rename(&mut e.item_id);
        }
        if let Some(Def::Rule(r)) = &mut e.def {
            relabel(r);
        }
    }
    let mut by_id: BTreeMap<&str, &Uuid> = BTreeMap::new();
    for (id, l) in &join.lineages {
        by_id.insert(renamed.get(id).map_or(id.as_str(), String::as_str), l);
    }
    // A rule new to the account keeps the device's lineage, so its usage
    // stays its own; a lineage already in use is never shared.
    let used: HashSet<&Uuid> = lineages.values().collect();
    for r in &join.bundle.rules {
        if let Some(l) = by_id.get(r.id.as_str()) {
            if !lineages.contains_key(&r.id) && !used.contains(l) {
                db.execute(
                    "INSERT INTO rule_lineages (user_id, rule_id, lineage) VALUES ($1, $2, $3) \
                     ON CONFLICT DO NOTHING",
                    &[&ctx.user.0, &r.id, *l],
                )
                .await?;
            }
        }
    }
    let b = join.bundle;
    let mut edits = Vec::new();
    if let Some(s) = b.settings {
        edits.push(Edit::new(
            ItemKind::Settings,
            SETTINGS_ID,
            Some(Def::Settings(s)),
        ));
    }
    for c in b.categories {
        let def = match current.categories.get(&c.id) {
            Some(kept) => union_category(kept, &c),
            None => c,
        };
        let id = def.id.0.clone();
        edits.push(Edit::new(ItemKind::Category, &id, Some(Def::Category(def))));
    }
    for r in b.rules {
        let id = r.id.clone();
        edits.push(Edit::new(ItemKind::Rule, &id, Some(Def::Rule(r))));
    }
    let mut results = Vec::new();
    submit(db, ctx, "merge", edits, false, &mut results).await?;
    // Then what waited on the device, as new changes: their wait restarts.
    let pending: Vec<Edit> = join
        .pending
        .into_iter()
        .map(|e| Edit {
            not_after: None,
            ..e
        })
        .collect();
    submit(db, ctx, "merge", pending, false, &mut results).await?;
    let count = |s: Status| results.iter().filter(|o| o.status == s).count();
    audit::record(
        db,
        ctx.now,
        ctx.actor(),
        "scope.merged",
        ("personal_scope", Some(ctx.user.0)),
        json!({
            "applied": count(Status::Applied),
            "pending": count(Status::Pending),
            "unchanged": count(Status::Unchanged),
            "renamed": renamed,
        }),
    )
    .await?;
    Ok(())
}

/// Applies the waiting changes that are due, as of their due time.
async fn apply_due(db: &impl GenericClient, ctx: &Ctx) -> Result<bool, DbError> {
    let due: Vec<Waiting> = waiting(db, ctx.user)
        .await?
        .into_iter()
        .filter(|w| w.effective_at_ms <= ctx.now.0)
        .collect();
    if due.is_empty() {
        return Ok(false);
    }
    // One waiting change per item: loading once is enough.
    let current = load(db, ctx.user).await?;
    for w in due {
        put_item(db, ctx.user, w.kind, &w.item_id, w.def.as_ref(), w.position).await?;
        db.execute(
            "UPDATE change_requests SET status = 'applied', decided_at = effective_at, \
             old_def = $2 WHERE id = $1",
            &[&w.id, &item_json(&current, w.kind, &w.item_id)],
        )
        .await?;
    }
    Ok(true)
}

async fn cancel(db: &impl GenericClient, ctx: &Ctx, id: Uuid) -> Result<(Outcome, bool), DbError> {
    let row = db
        .query_opt(
            "UPDATE change_requests SET status = 'cancelled', decided_at = $3 \
             WHERE id = $1 AND user_id = $2 AND status = 'pending' RETURNING summary",
            &[&id, &ctx.user.0, &sql_time(ctx.now)],
        )
        .await?;
    let Some(row) = row else {
        return Ok((outcome_of(db, ctx, id).await?, false));
    };
    let summary: String = row.get(0);
    audit::record(
        db,
        ctx.now,
        ctx.actor(),
        "change.cancelled",
        ("change_request", Some(id)),
        json!({ "summary": summary }),
    )
    .await?;
    Ok((Outcome::at(id, Status::Cancelled, ctx.now), true))
}

/// Dev mode only: a waiting change takes effect now.
async fn apply_now(
    db: &impl GenericClient,
    ctx: &Ctx,
    id: Uuid,
) -> Result<(Outcome, bool), DbError> {
    if !ctx.dev {
        return Ok((
            Outcome {
                reason: Some(
                    "only in dev mode, which the server's `dev_mode` setting must allow".into(),
                ),
                ..Outcome::new(id, Status::Refused)
            },
            false,
        ));
    }
    let sql = format!("{WAITING} AND id = $2");
    let Some(w) = db
        .query_opt(&sql, &[&ctx.user.0, &id])
        .await?
        .as_ref()
        .map(waiting_row)
        .transpose()?
    else {
        return Ok((outcome_of(db, ctx, id).await?, false));
    };
    let old = item_json(&load(db, ctx.user).await?, w.kind, &w.item_id);
    put_item(db, ctx.user, w.kind, &w.item_id, w.def.as_ref(), w.position).await?;
    db.execute(
        "UPDATE change_requests SET status = 'applied', decided_at = $2, effective_at = $2, \
         old_def = $3, dev_mode = true WHERE id = $1",
        &[&id, &sql_time(ctx.now), &old],
    )
    .await?;
    audit::record(
        db,
        ctx.now,
        ctx.actor(),
        "change.applied_now",
        ("change_request", Some(id)),
        json!({ "summary": w.summary, "dev_mode": true }),
    )
    .await?;
    Ok((Outcome::at(id, Status::Applied, ctx.now), true))
}

/// Why the scope, once every waiting change applies, would not be valid.
async fn problem(db: &impl GenericClient, user: UserId) -> Result<Option<String>, DbError> {
    let mut end = load(db, user).await?;
    for w in waiting(db, user).await? {
        let def = w
            .def
            .map(|v| parse_def(w.kind, &w.item_id, v))
            .transpose()
            .map_err(DbError::Corrupt)?;
        put(&mut end, w.kind, &w.item_id, def.as_ref());
    }
    if end.categories.len() > MAX_ITEMS || end.rules.len() > MAX_ITEMS {
        return Ok(Some(format!(
            "a scope holds at most {MAX_ITEMS} categories and {MAX_ITEMS} rules"
        )));
    }
    Ok(bundle_of(&end).validate().err())
}

async fn state(db: &impl GenericClient, user: UserId) -> Result<ScopeState, DbError> {
    let s = load(db, user).await?;
    let rules: HashSet<&str> = s.rules.iter().map(|r| r.id.as_str()).collect();
    let lineages = db
        .query(
            "SELECT rule_id, lineage FROM rule_lineages WHERE user_id = $1",
            &[&user.0],
        )
        .await?
        .iter()
        .map(|r| (r.get::<_, String>(0), r.get::<_, Uuid>(1)))
        .filter(|(id, _)| rules.contains(id.as_str()))
        .collect();
    Ok(ScopeState {
        bundle: bundle_of(&s),
        lineages,
        pending: waiting(db, user).await?,
    })
}

// ---- sync ---------------------------------------------------------------------

/// One sync of a device's personal scope. `allow_dev`: the server's
/// `dev_mode` setting.
pub async fn sync(
    db: &mut Client,
    now: UnixMillis,
    who: DeviceAuth,
    allow_dev: bool,
    req: SyncRequest,
) -> Result<SyncResponse, SyncError> {
    // Everything is read before the database is touched.
    if [
        req.changes.len(),
        req.cancel.len(),
        req.apply_now.len(),
        req.usage.len(),
        req.reset_usage.len(),
    ]
    .iter()
    .any(|n| *n > MAX_BATCH)
    {
        return Err(SyncError::Invalid(format!(
            "at most {MAX_BATCH} changes, cancels, apply-nows and budget windows in one sync"
        )));
    }
    let mut ids = HashSet::new();
    if let Some(dup) = req.changes.iter().find(|c| !ids.insert(c.id)) {
        return Err(SyncError::Invalid(format!(
            "change {} is sent twice",
            dup.id
        )));
    }
    let join = req
        .join
        .map(parse_join)
        .transpose()
        .map_err(SyncError::Invalid)?;
    let edits: Vec<Edit> = req
        .changes
        .into_iter()
        .map(|c| {
            let (kind, item_id, def) = parse_item(c.item)?;
            Ok(Edit {
                id: c.id,
                position: c.position,
                ..Edit::new(kind, &item_id, def)
            })
        })
        .collect::<Result<_, String>>()
        .map_err(SyncError::Invalid)?;

    let ctx = Ctx {
        user: who.user,
        device: who.device,
        now,
        dev: allow_dev && req.dev_mode,
    };
    let tx = db.transaction().await?;
    // The account's devices take turns.
    tx.execute(
        "SELECT 1 FROM users WHERE id = $1 FOR NO KEY UPDATE",
        &[&ctx.user.0],
    )
    .await?;
    let has_scope = tx
        .query_opt(
            "SELECT 1 FROM personal_scopes WHERE user_id = $1",
            &[&ctx.user.0],
        )
        .await?
        .is_some();
    // A scope already invalid (a newer server's stricter checks) must not
    // block every sync after it.
    let was_valid = !has_scope || problem(&tx, ctx.user).await?.is_none();
    let has_joined = tx
        .query_opt(
            "SELECT 1 FROM sync_devices WHERE device_id = $1",
            &[&ctx.device.0],
        )
        .await?
        .is_some();

    let mut dirty = false;
    let mut joined = None;
    if !has_joined {
        let join = join.ok_or(SyncError::JoinRequired)?;
        let how = if has_scope {
            merge(&tx, &ctx, join).await?;
            JoinedAs::Merge
        } else {
            import(&tx, &ctx, join).await?;
            JoinedAs::Import
        };
        tx.execute(
            "INSERT INTO sync_devices (device_id, user_id, joined_as, joined_at, last_sync_at, \
             last_version) VALUES ($1, $2, $3, $4, $4, 0)",
            &[
                &ctx.device.0,
                &ctx.user.0,
                &how.as_str(),
                &sql_time(ctx.now),
            ],
        )
        .await?;
        dirty = true;
        joined = Some(how);
    }

    dirty |= apply_due(&tx, &ctx).await?;
    let mut results = Vec::new();
    dirty |= submit(&tx, &ctx, "edit", edits, true, &mut results).await?;
    for id in req.cancel {
        let (o, changed) = cancel(&tx, &ctx, id).await?;
        dirty |= changed;
        results.push(o);
    }
    for id in req.apply_now {
        let (o, changed) = apply_now(&tx, &ctx, id).await?;
        dirty |= changed;
        results.push(o);
    }

    if let Some(p) = problem(&tx, ctx.user).await? {
        if was_valid {
            // Dropping the transaction keeps nothing.
            return Err(SyncError::Refused(format!(
                "this would leave the rules invalid, so nothing was changed: {p}"
            )));
        }
        tracing::warn!(user = %ctx.user.0, "personal scope is invalid: {p}");
    }

    // Last: a budget this sync added has its lineage by now.
    let usage = budgets::exchange(&tx, now, who, ctx.dev, &req.usage, &req.reset_usage).await?;

    let version: i64 = if dirty {
        tx.query_one(
            "UPDATE personal_scopes SET version = version + 1, updated_at = $2 \
             WHERE user_id = $1 RETURNING version",
            &[&ctx.user.0, &sql_time(ctx.now)],
        )
        .await?
        .get(0)
    } else {
        tx.query_one(
            "SELECT version FROM personal_scopes WHERE user_id = $1",
            &[&ctx.user.0],
        )
        .await?
        .get(0)
    };
    tx.execute(
        "UPDATE sync_devices SET last_sync_at = $2, last_version = $3 WHERE device_id = $1",
        &[&ctx.device.0, &sql_time(ctx.now), &version],
    )
    .await?;
    let scope = if req.version == Some(version) {
        None
    } else {
        Some(state(&tx, ctx.user).await?)
    };
    tx.commit().await?;
    Ok(SyncResponse {
        version,
        joined,
        results,
        scope,
        usage,
        dev_mode: ctx.dev,
        server_time_ms: now.0,
    })
}

#[cfg(test)]
pub(crate) mod device_tests;
#[cfg(test)]
pub(crate) mod tests;
