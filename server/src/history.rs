//! History ([ADR 0043](../../docs/adr/0043-history.md)): the stretches each
//! of a person's devices recorded, passed on to the others.
//!
//! Every change gets the account's next version, its `rev`. A device asks
//! for what came after the last one it has. Devices send state, not
//! increments: a stretch is known by its log, id and start, and only its end
//! moves, so repeats don't matter.

use std::collections::{BTreeMap, HashMap};
use std::time::{Duration, SystemTime};

use clockblock_model::history::{
    Answer, Configure, Forget, Keep, LONGEST_MS, LogInfo, LogStretch, MAX_FORGETS, MAX_STRETCHES,
    Request, Status, Stretch, TITLE_CHARS, URL_CHARS, What, cut_all,
};
use clockblock_model::ids::UserId;
use clockblock_model::target::Target;
use clockblock_model::time::UnixMillis;
use serde_json::json;
use tokio_postgres::{Client, GenericClient, Row};
use uuid::Uuid;

use crate::audit::{self, Actor};
use crate::auth::DeviceAuth;
use crate::config::History as Limits;
use crate::db::{DbError, from_sql_time, sql_time};

mod away;

const NAME_CHARS: usize = 100;
/// Of sources and targets.
const ID_CHARS: usize = 500;

/// How far ahead of the server's clock a device may be.
const CLOCK_SLACK_MS: i64 = 60_000;

const DAY: Duration = Duration::from_secs(86_400);
/// How long a shorter limit waits before it deletes: so it can be put back,
/// and longer if it is the admin's.
const GRACE: Duration = DAY;
const ADMIN_GRACE: Duration = Duration::from_secs(7 * 86_400);

/// How often [`prune`] runs.
pub const PRUNE_EVERY: Duration = Duration::from_secs(3600);

#[derive(Debug, thiserror::Error)]
pub enum HistoryError {
    #[error("{0}")]
    Invalid(String),
    #[error(transparent)]
    Db(#[from] DbError),
}

impl From<tokio_postgres::Error> for HistoryError {
    fn from(e: tokio_postgres::Error) -> Self {
        HistoryError::Db(e.into())
    }
}

/// A row of `history_accounts`.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Account {
    user: UserId,
    detail: Keep,
    titles: bool,
    kept: Keep,
    shorten_at: Option<SystemTime>,
    version: i64,
    epoch: Uuid,
}

const ACCOUNT: &str = "SELECT user_id, detail, titles, kept, shorten_at, version, epoch \
                       FROM history_accounts WHERE user_id = $1";

impl Account {
    fn new(user: UserId) -> Self {
        Account {
            user,
            detail: Keep::Forever,
            titles: true,
            kept: Keep::Off,
            shorten_at: None,
            version: 0,
            epoch: Uuid::new_v4(),
        }
    }

    fn read(r: &Row) -> Self {
        // Only this module writes them.
        let keep = |i: usize| r.get::<_, String>(i).parse().unwrap_or(Keep::Forever);
        Account {
            user: UserId(r.get(0)),
            detail: keep(1),
            titles: r.get(2),
            kept: keep(3),
            shorten_at: r.get(4),
            version: r.get(5),
            epoch: r.get(6),
        }
    }

    /// Reads it and keeps others from changing it until the transaction ends.
    async fn lock(db: &impl GenericClient, user: UserId) -> Result<Option<Self>, DbError> {
        let sql = format!("{ACCOUNT} FOR UPDATE");
        let row = db.query_opt(&sql, &[&user.0]).await?;
        Ok(row.as_ref().map(Self::read))
    }

    async fn save(&self, db: &impl GenericClient, now: UnixMillis) -> Result<(), DbError> {
        db.execute(
            "UPDATE history_accounts SET detail = $2, titles = $3, kept = $4, shorten_at = $5, \
             version = $6, epoch = $7, updated_at = $8 WHERE user_id = $1",
            &[
                &self.user.0,
                &self.detail.to_string(),
                &self.titles,
                &self.kept.to_string(),
                &self.shorten_at,
                &self.version,
                &self.epoch,
                &sql_time(now),
            ],
        )
        .await?;
        Ok(())
    }

    fn limit(&self, limits: &Limits) -> Keep {
        self.detail.min(limits.max_detail)
    }

    fn status(&self, limits: &Limits) -> Status {
        Status {
            detail: Some(self.detail),
            titles: self.titles,
            max_detail: limits.max_detail,
            titles_allowed: limits.titles,
            kept: self.kept,
            shortens_at_ms: self.shorten_at.map(|t| from_sql_time(t).0),
            away: true,
            version: self.version,
            epoch: self.epoch,
        }
    }

    /// Follows the limits: a longer one at once, a shorter one after its
    /// grace.
    fn settle(&mut self, now: UnixMillis, limits: &Limits) {
        let limit = self.limit(limits);
        if limit > self.kept {
            self.kept = limit;
            self.shorten_at = None;
            // Devices may still have what was not wanted before.
            self.epoch = Uuid::new_v4();
        } else if limit == self.kept {
            self.shorten_at = None;
        } else {
            let grace = if self.detail < self.kept {
                GRACE
            } else {
                ADMIN_GRACE
            };
            let at = *self.shorten_at.get_or_insert(sql_time(now) + grace);
            if at <= sql_time(now) {
                self.kept = limit;
                self.shorten_at = None;
            }
        }
    }

    fn configure(&mut self, c: Configure) {
        if let Some(detail) = c.detail.filter(|d| *d != self.detail) {
            if detail > self.detail {
                // What came in meanwhile was turned away.
                self.epoch = Uuid::new_v4();
            }
            self.detail = detail;
            // Another choice, another day to put it back.
            self.shorten_at = None;
        }
        if let Some(titles) = c.titles.filter(|t| *t != self.titles) {
            self.titles = titles;
            if titles {
                self.epoch = Uuid::new_v4();
            }
        }
    }
}

/// What devices learn with every sync: whether there is something to do.
pub async fn status(
    db: &impl GenericClient,
    user: UserId,
    limits: &Limits,
) -> Result<Status, DbError> {
    let row = db.query_opt(ACCOUNT, &[&user.0]).await?;
    Ok(match row.as_ref().map(Account::read) {
        Some(a) => a.status(limits),
        None => not_asked(limits),
    })
}

fn not_asked(limits: &Limits) -> Status {
    Status {
        detail: None,
        titles: true,
        max_detail: limits.max_detail,
        titles_allowed: limits.titles,
        kept: Keep::Off,
        shortens_at_ms: None,
        away: true,
        version: 0,
        epoch: Uuid::nil(),
    }
}

/// Without control characters (PostgreSQL refuses NUL), cut to `max`.
fn clean(text: String, max: usize) -> String {
    if text.chars().any(char::is_control) || text.len() > max {
        let clean = text.chars().filter(|c| !c.is_control());
        clean.take(max).collect()
    } else {
        text
    }
}

/// The stretch, if it can be true.
fn plausible(s: Stretch, now: UnixMillis) -> Option<Stretch> {
    let sane = s.start_ms >= 0
        && s.start_ms < s.end_ms
        && s.end_ms - s.start_ms <= LONGEST_MS
        && s.end_ms <= now.0 + CLOCK_SLACK_MS
        && s.offset_secs.abs() <= 18 * 3600;
    let filled = |t: Option<String>, max| t.map(|t| clean(t, max)).filter(|t| !t.is_empty());
    sane.then(|| Stretch {
        source: clean(s.source, ID_CHARS),
        name: filled(s.name, NAME_CHARS).filter(|_| !s.what.is_away()),
        title: filled(s.title, TITLE_CHARS).filter(|_| !s.what.is_away()),
        url: filled(s.url, URL_CHARS).filter(|_| !s.what.is_away()),
        what: match s.what {
            What::Front(Target::App { platform_id }) => {
                Target::app(clean(platform_id, ID_CHARS)).into()
            }
            What::Front(Target::Domain { host }) => Target::Domain {
                host: clean(host, ID_CHARS),
            }
            .into(),
            away => away,
        },
        ..s
    })
}

fn split(t: &Target) -> (&'static str, &str) {
    match t {
        Target::App { platform_id } => ("app", platform_id),
        Target::Domain { host } => ("domain", host),
    }
}

fn target(kind: &str, id: String) -> Target {
    if kind == "app" {
        Target::App { platform_id: id }
    } else {
        Target::Domain { host: id }
    }
}

fn split_what(w: &What) -> (&'static str, &str) {
    match w {
        What::Front(t) => split(t),
        What::Away(reason) => ("away", reason.as_str()),
    }
}

fn what(kind: &str, id: String) -> What {
    match (kind, id.parse()) {
        ("away", Ok(reason)) => What::Away(reason),
        _ => target(kind, id).into(),
    }
}

/// `log, id, start_ms, end_ms, offset_secs, source, kind, target, title, url`.
fn stretch(r: &Row) -> Stretch {
    Stretch {
        id: r.get("id"),
        source: r.get("source"),
        start_ms: r.get("start_ms"),
        end_ms: r.get("end_ms"),
        offset_secs: r.get("offset_secs"),
        what: what(r.get("kind"), r.get("target")),
        name: None,
        title: r.get("title"),
        url: r.get("url"),
    }
}

fn forget(r: &Row) -> Forget {
    let kind: Option<String> = r.get("kind");
    Forget {
        id: r.get("id"),
        log: r.get("log"),
        from_ms: r.get("from_ms"),
        to_ms: r.get("to_ms"),
        target: kind.map(|k| target(&k, r.get("target"))),
        titles_only: r.get("titles_only"),
    }
}

/// Adds the stretches or moves their ends, as the account's next versions.
async fn put(
    db: &impl GenericClient,
    account: &mut Account,
    log_no: i32,
    stretches: &[Stretch],
) -> Result<(), DbError> {
    if stretches.is_empty() {
        return Ok(());
    }
    macro_rules! column {
        ($t:ty, $f:expr) => {
            stretches.iter().map($f).collect::<Vec<$t>>()
        };
    }
    db.execute(
        "INSERT INTO history_stretches AS h (log_no, id, start_ms, end_ms, offset_secs, source, \
         kind, target, title, url, rev) \
         SELECT $1, u.id, u.start_ms, u.end_ms, u.offset_secs, u.source, u.kind, u.target, \
         u.title, u.url, $2 + u.n \
         FROM unnest($3::bigint[], $4::bigint[], $5::bigint[], $6::integer[], $7::text[], \
         $8::text[], $9::text[], $10::text[], $11::text[]) WITH ORDINALITY \
         AS u (id, start_ms, end_ms, offset_secs, source, kind, target, title, url, n) \
         ON CONFLICT (log_no, id, start_ms) DO UPDATE SET \
         end_ms = greatest(h.end_ms, excluded.end_ms), \
         title = coalesce(h.title, excluded.title), url = coalesce(h.url, excluded.url), \
         rev = excluded.rev \
         WHERE h.end_ms < excluded.end_ms \
         OR (h.title IS NULL AND excluded.title IS NOT NULL) \
         OR (h.url IS NULL AND excluded.url IS NOT NULL)",
        &[
            &log_no,
            &account.version,
            &column!(i64, |s| s.id),
            &column!(i64, |s| s.start_ms),
            &column!(i64, |s| s.end_ms),
            &column!(i32, |s| s.offset_secs),
            &column!(&str, |s| s.source.as_str()),
            &column!(&str, |s| split_what(&s.what).0),
            &column!(&str, |s| split_what(&s.what).1),
            &column!(Option<&str>, |s| s.title.as_deref()),
            &column!(Option<&str>, |s| s.url.as_deref()),
        ],
    )
    .await?;
    account.version += stretches.len() as i64;
    Ok(())
}

/// Which stretches a [`Forget`] touches: `$1` logs, `$2` from, `$3` to,
/// `$4` kind, `$5` target.
const TOUCHED: &str = "log_no = ANY($1) AND start_ms < $3 AND end_ms > $2 \
                       AND ($4::text IS NULL OR (kind = $4 AND target = $5))";

/// Deletes it from what is there, and remembers it for the devices that
/// haven't heard.
async fn delete(
    db: &impl GenericClient,
    account: &mut Account,
    f: &Forget,
) -> Result<bool, DbError> {
    let (kind, name) = f.target.as_ref().map(split).unzip();
    let new = db
        .execute(
            "INSERT INTO history_forgets (user_id, id, log, from_ms, to_ms, kind, target, \
             titles_only, rev) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9) \
             ON CONFLICT (user_id, id) DO NOTHING",
            &[
                &account.user.0,
                &f.id,
                &f.log,
                &f.from_ms,
                &f.to_ms,
                &kind,
                &name,
                &f.titles_only,
                &(account.version + 1),
            ],
        )
        .await?;
    if new == 0 {
        return Ok(false);
    }
    account.version += 1;
    let logs: HashMap<i32, Uuid> = db
        .query(
            "SELECT no, log FROM history_logs WHERE user_id = $1 AND ($2::uuid IS NULL OR log = $2)",
            &[&account.user.0, &f.log],
        )
        .await?
        .iter()
        .map(|r| (r.get(0), r.get(1)))
        .collect();
    let numbers: Vec<i32> = logs.keys().copied().collect();
    // What reaches out of the period keeps the rest, as new stretches.
    let sql = format!(
        "DELETE FROM history_stretches WHERE {TOUCHED} AND (start_ms < $2 OR end_ms > $3) \
         RETURNING log_no, id, start_ms, end_ms, offset_secs, source, kind, target, title, url"
    );
    let rows = db
        .query(&sql, &[&numbers, &f.from_ms, &f.to_ms, &kind, &name])
        .await?;
    for r in &rows {
        let log_no: i32 = r.get("log_no");
        put(db, account, log_no, &f.cut(logs[&log_no], stretch(r))).await?;
    }
    let whole = if f.titles_only {
        "UPDATE history_stretches SET title = NULL, url = NULL WHERE"
    } else {
        "DELETE FROM history_stretches WHERE"
    };
    let sql = format!("{whole} {TOUCHED}");
    db.execute(&sql, &[&numbers, &f.from_ms, &f.to_ms, &kind, &name])
        .await?;
    Ok(true)
}

/// The names of apps nothing is left of say that they were used.
async fn drop_unused_names(db: &impl GenericClient, user: UserId) -> Result<(), DbError> {
    db.execute(
        "DELETE FROM history_apps WHERE user_id = $1 AND platform_id NOT IN \
         (SELECT s.target FROM history_stretches s JOIN history_logs l ON l.no = s.log_no \
          WHERE l.user_id = $1 AND s.kind = 'app')",
        &[&user.0],
    )
    .await?;
    Ok(())
}

/// Keeps what a device recorded, as far as it is wanted and not deleted.
async fn take_in(
    db: &impl GenericClient,
    now: UnixMillis,
    account: &mut Account,
    limits: &Limits,
    (log_no, log, joined_rev): (i32, Uuid, i64),
    sent: Vec<Stretch>,
) -> Result<(), DbError> {
    let limit = account.limit(limits);
    if sent.is_empty() || limit == Keep::Off {
        return Ok(());
    }
    let cutoff = limit.cutoff_ms(now.0).unwrap_or(0);
    let titles = account.titles && limits.titles;
    // From before every device had heard of a deletion: that one too.
    let forgets: Vec<Forget> = db
        .query(
            "SELECT * FROM history_forgets WHERE user_id = $1 AND rev > $2",
            &[&account.user.0, &joined_rev],
        )
        .await?
        .iter()
        .map(forget)
        .collect();
    let mut names = BTreeMap::new();
    let mut stretches: BTreeMap<(i64, i64), Stretch> = BTreeMap::new();
    for s in sent.into_iter().filter_map(|s| plausible(s, now)) {
        for mut part in cut_all(&forgets, log, s) {
            if part.end_ms <= cutoff {
                continue;
            }
            if let (Some(Target::App { platform_id }), Some(name)) =
                (part.what.front(), part.name.take())
            {
                names.insert(platform_id.clone(), name);
            }
            if !titles {
                part.title = None;
                part.url = None;
            }
            // One statement can't write a row twice.
            let longer = |other: &Stretch| other.end_ms >= part.end_ms;
            let key = (part.id, part.start_ms);
            if !stretches.get(&key).is_some_and(longer) {
                stretches.insert(key, part);
            }
        }
    }
    let mut stretches: Vec<Stretch> = stretches.into_values().collect();
    stretches.sort_by_key(|s| s.start_ms);
    put(db, account, log_no, &stretches).await?;
    if !names.is_empty() {
        let (ids, names): (Vec<String>, Vec<String>) = names.into_iter().unzip();
        db.execute(
            "INSERT INTO history_apps AS a (user_id, platform_id, name) \
             SELECT $1, * FROM unnest($2::text[], $3::text[]) \
             ON CONFLICT (user_id, platform_id) DO UPDATE SET name = excluded.name \
             WHERE a.name <> excluded.name",
            &[&account.user.0, &ids, &names],
        )
        .await?;
    }
    Ok(())
}

/// What the other logs have after `after`, oldest change first; time away
/// only for a device that knows of it.
async fn page(
    db: &impl GenericClient,
    user: UserId,
    log_no: i32,
    after: i64,
    since: i64,
    away: bool,
) -> Result<Vec<(i64, LogStretch)>, DbError> {
    let rows = db
        .query(
            "SELECT l.log, s.*, a.name FROM history_logs l CROSS JOIN LATERAL \
             (SELECT * FROM history_stretches h WHERE h.log_no = l.no AND h.rev > $3 \
              AND h.end_ms > $4 AND ($6 OR h.kind <> 'away') ORDER BY h.rev LIMIT $5) s \
             LEFT JOIN history_apps a ON s.kind = 'app' AND a.user_id = l.user_id \
              AND a.platform_id = s.target \
             WHERE l.user_id = $1 AND l.no <> $2 ORDER BY s.rev LIMIT $5",
            &[
                &user.0,
                &log_no,
                &after,
                &since,
                &(MAX_STRETCHES as i64 + 1),
                &away,
            ],
        )
        .await?;
    let read = |r: &Row| {
        let stretch = Stretch {
            name: r.get("name"),
            ..stretch(r)
        };
        let log = r.get("log");
        (r.get("rev"), LogStretch { log, stretch })
    };
    Ok(rows.iter().map(read).collect())
}

/// Takes in what a device chose, deleted and recorded, and answers with
/// what changed on the others.
pub async fn exchange(
    db: &mut Client,
    now: UnixMillis,
    who: DeviceAuth,
    limits: &Limits,
    req: Request,
) -> Result<Answer, HistoryError> {
    if req.stretches.len() > MAX_STRETCHES || req.forget.len() > MAX_FORGETS {
        return Err(HistoryError::Invalid(format!(
            "at most {MAX_STRETCHES} stretches and {MAX_FORGETS} deletions in one request"
        )));
    }
    let actor = Actor::Device {
        user: who.user,
        device: who.device,
    };
    let tx = db.transaction().await?;
    if req.configure.is_some() {
        let a = Account::new(who.user);
        tx.execute(
            "INSERT INTO history_accounts (user_id, detail, titles, kept, epoch, updated_at) \
             VALUES ($1, $2, $3, $4, $5, $6) ON CONFLICT (user_id) DO NOTHING",
            &[
                &a.user.0,
                &a.detail.to_string(),
                &a.titles,
                &a.kept.to_string(),
                &a.epoch,
                &sql_time(now),
            ],
        )
        .await?;
    }
    // The account's devices take turns, apart from their syncs.
    let Some(mut account) = Account::lock(&tx, who.user).await? else {
        return Ok(Answer {
            status: not_asked(limits),
            server_time_ms: now.0,
            logs: Vec::new(),
            forget: Vec::new(),
            stretches: Vec::new(),
            next: 0,
            more: false,
        });
    };
    if let Some(c) = req.configure {
        account.configure(c);
        let chosen = json!({ "detail": account.detail, "titles": account.titles });
        let object = ("user", Some(who.user.0));
        audit::record(&tx, now, actor, "history.configure", object, chosen).await?;
    }
    let mut after = req.after.max(0);
    if after > account.version {
        // The database was restored from a backup: what came after it is
        // gone, but the devices still have it.
        account.version = after;
        account.epoch = Uuid::new_v4();
        after = 0;
    }
    account.settle(now, limits);

    let row = tx
        .query_one(
            "INSERT INTO history_logs (user_id, log, device_id, joined_rev, after_rev, seen_at) \
             VALUES ($1, $2, $3, $4, $5, $6) ON CONFLICT (user_id, log) DO UPDATE \
             SET device_id = excluded.device_id, after_rev = excluded.after_rev, \
             seen_at = excluded.seen_at RETURNING no, joined_rev",
            &[
                &who.user.0,
                &req.log,
                &who.device.0,
                &account.version,
                &after,
                &sql_time(now),
            ],
        )
        .await?;
    let (log_no, joined_rev): (i32, i64) = (row.get(0), row.get(1));

    let mut deleted = false;
    for f in req.forget {
        // Only what is over: what comes next is kept.
        let to_ms = f.to_ms.min(now.0);
        let f = Forget { to_ms, ..f };
        if f.from_ms < f.to_ms && delete(&tx, &mut account, &f).await? {
            // That something was deleted, not what.
            let how = json!({ "titles_only": f.titles_only });
            let object = ("user", Some(who.user.0));
            audit::record(&tx, now, actor, "history.delete", object, how).await?;
            deleted = true;
        }
    }
    if deleted {
        drop_unused_names(&tx, who.user).await?;
    }
    let log = (log_no, req.log, joined_rev);
    take_in(&tx, now, &mut account, limits, log, req.stretches).await?;

    // Heard by every device that is still enrolled: no longer needed.
    tx.execute(
        "DELETE FROM history_forgets WHERE user_id = $1 AND rev <= \
         (SELECT min(l.after_rev) FROM history_logs l JOIN devices d ON d.id = l.device_id \
          WHERE l.user_id = $1 AND d.status = 'active')",
        &[&who.user.0],
    )
    .await?;

    let mut rows = if account.limit(limits) == Keep::Off {
        Vec::new()
    } else {
        let since = req.since_ms.unwrap_or(0);
        page(&tx, who.user, log_no, after, since, req.away).await?
    };
    let more = rows.len() > MAX_STRETCHES;
    rows.truncate(MAX_STRETCHES);
    let next = match rows.last() {
        Some((rev, _)) if more => *rev,
        _ => account.version,
    };
    let mut stretches: Vec<LogStretch> = rows.into_iter().map(|(_, s)| s).collect();
    if !req.away {
        stretches = away::cut_out(&tx, who.user, stretches).await?;
    }
    // Deletions come with or before what they left.
    let forget: Vec<Forget> = tx
        .query(
            "SELECT * FROM history_forgets WHERE user_id = $1 AND rev > $2 AND rev <= $3 \
             AND rev > $4 ORDER BY rev",
            &[&who.user.0, &after, &next, &joined_rev],
        )
        .await?
        .iter()
        .map(forget)
        .collect();
    let logs = tx
        .query(
            "SELECT l.log, d.name, d.platform FROM history_logs l \
             JOIN devices d ON d.id = l.device_id WHERE l.user_id = $1 ORDER BY l.no",
            &[&who.user.0],
        )
        .await?
        .iter()
        .map(|r| LogInfo {
            log: r.get(0),
            name: r.get(1),
            platform: r.get(2),
        })
        .collect();
    account.save(&tx, now).await?;
    tx.commit().await?;
    Ok(Answer {
        status: account.status(limits),
        server_time_ms: now.0,
        logs,
        forget,
        stretches,
        next,
        more,
    })
}

/// Deletes what is over the limits, also of people whose devices are off.
pub async fn prune(db: &mut Client, now: UnixMillis, limits: &Limits) -> Result<u64, DbError> {
    let users: Vec<UserId> = db
        .query("SELECT user_id FROM history_accounts", &[])
        .await?
        .iter()
        .map(|r| UserId(r.get(0)))
        .collect();
    let mut total = 0;
    for user in users {
        let tx = db.transaction().await?;
        let Some(mut account) = Account::lock(&tx, user).await? else {
            continue;
        };
        let before = account.clone();
        account.settle(now, limits);
        if account != before {
            account.save(&tx, now).await?;
        }
        if let Some(cutoff) = account.kept.cutoff_ms(now.0) {
            let n = tx
                .execute(
                    "DELETE FROM history_stretches WHERE end_ms <= $2 AND log_no IN \
                     (SELECT no FROM history_logs WHERE user_id = $1)",
                    &[&user.0, &cutoff],
                )
                .await?;
            if n > 0 {
                drop_unused_names(&tx, user).await?;
            }
            total += n;
        }
        tx.commit().await?;
    }
    Ok(total)
}

#[cfg(test)]
mod device_tests;
#[cfg(test)]
mod tests;
