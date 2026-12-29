//! Local SQLite store ([client.md](../../docs/client.md), ADR 0028).
//!
//! Plain rows with JSON definitions. Every write that belongs to one logical
//! change goes through [`Store::transaction`].

use std::collections::{BTreeMap, HashSet};
use std::path::Path;
use std::time::Duration;

use clockblock_model::ids::LineageId;
use clockblock_model::localtime::{FIRST_HOUR, window_start};
use clockblock_model::usage::{Counter, Spans};
use rusqlite::{Connection, OptionalExtension, params};

mod stretches;
pub use stretches::{LogNo, Span, StretchRow, THIS};

pub const SCHEMA_VERSION: i64 = 9;

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS lineages (rule_id TEXT PRIMARY KEY, lineage TEXT NOT NULL UNIQUE);
CREATE TABLE IF NOT EXISTS rules (
    rule_id TEXT PRIMARY KEY, position INTEGER NOT NULL, def TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS categories (category_id TEXT PRIMARY KEY, def TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS settings (id INTEGER PRIMARY KEY CHECK (id = 1), def TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS pending (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    created_ms INTEGER NOT NULL,
    effective_ms INTEGER NOT NULL,
    item_kind TEXT NOT NULL,
    item_id TEXT NOT NULL,
    new_def TEXT,
    summary TEXT NOT NULL,
    UNIQUE (item_kind, item_id));
CREATE TABLE IF NOT EXISTS usage (
    lineage TEXT NOT NULL, window_day INTEGER NOT NULL, ms INTEGER NOT NULL,
    PRIMARY KEY (lineage, window_day));
CREATE TABLE IF NOT EXISTS bypasses (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    created_ms INTEGER NOT NULL,
    start_ms INTEGER NOT NULL,
    until_ms INTEGER NOT NULL,
    ended_ms INTEGER,
    reason TEXT NOT NULL,
    targets TEXT);
CREATE TABLE IF NOT EXISTS audit (
    id INTEGER PRIMARY KEY AUTOINCREMENT, at_ms INTEGER NOT NULL,
    kind TEXT NOT NULL, detail TEXT NOT NULL);
";

/// `(version, sql)`: run in order on databases older than `version`.
const MIGRATIONS: &[(i64, &str)] = &[
    (
        2,
        "
ALTER TABLE pending ADD COLUMN direction TEXT NOT NULL DEFAULT 'loosen';
CREATE TABLE history (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    at_ms INTEGER NOT NULL,
    item_kind TEXT NOT NULL,
    item_id TEXT NOT NULL,
    old_def TEXT,
    new_def TEXT,
    direction TEXT NOT NULL,
    summary TEXT NOT NULL,
    delayed INTEGER NOT NULL);
CREATE INDEX history_item ON history (item_kind, item_id);
CREATE TABLE screen_time (
    day INTEGER NOT NULL,
    hour INTEGER NOT NULL,
    kind TEXT NOT NULL,
    id TEXT NOT NULL,
    ms INTEGER NOT NULL,
    PRIMARY KEY (day, hour, kind, id));
",
    ),
    (
        3,
        // Sync with a server (ADR 0039): edits not yet acknowledged, cancels
        // and apply-nows to send, and the server's id of each waiting change.
        "
ALTER TABLE pending ADD COLUMN change_id TEXT;
CREATE TABLE outbox (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    id TEXT NOT NULL UNIQUE,
    item_kind TEXT NOT NULL,
    item_id TEXT NOT NULL,
    new_def TEXT,
    position INTEGER);
CREATE TABLE sync_ops (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    op TEXT NOT NULL CHECK (op IN ('cancel', 'apply_now')),
    change_id TEXT NOT NULL);
",
    ),
    (
        4,
        // Combined budgets (ADR 0042): when time was counted, what the
        // server last said about the window, and resets to send.
        "
ALTER TABLE usage ADD COLUMN spans TEXT NOT NULL DEFAULT '[]';
ALTER TABLE usage ADD COLUMN generation INTEGER NOT NULL DEFAULT 0;
ALTER TABLE usage ADD COLUMN combined_ms INTEGER;
ALTER TABLE usage ADD COLUMN combined_own_ms INTEGER;
CREATE TABLE usage_resets (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    lineage TEXT NOT NULL,
    window_day INTEGER NOT NULL);
",
    ),
    (
        5,
        // Detail (ADR 0043): what was in front, from when to when. Titles
        // and addresses repeat a lot, so each text is stored once.
        "
CREATE TABLE texts (
    id INTEGER PRIMARY KEY,
    text TEXT NOT NULL UNIQUE);
CREATE TABLE stretches (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    source TEXT NOT NULL,
    start_ms INTEGER NOT NULL,
    end_ms INTEGER NOT NULL,
    offset_secs INTEGER NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('app', 'domain')),
    target TEXT NOT NULL,
    title INTEGER REFERENCES texts (id),
    url INTEGER REFERENCES texts (id));
CREATE INDEX stretches_start ON stretches (start_ms);
",
    ),
    (
        6,
        // Detail of the account's other devices too. `uid` (53 bits, so any
        // JSON reader takes it) names a stretch there, with its start.
        "
CREATE TABLE logs (
    -- 0 is this device's, which has no row.
    no INTEGER PRIMARY KEY CHECK (no > 0),
    log TEXT NOT NULL UNIQUE,
    name TEXT NOT NULL,
    platform TEXT NOT NULL);
ALTER TABLE stretches ADD COLUMN log INTEGER NOT NULL DEFAULT 0;
ALTER TABLE stretches ADD COLUMN uid INTEGER NOT NULL DEFAULT 0;
ALTER TABLE stretches ADD COLUMN unsent INTEGER NOT NULL DEFAULT 1;
UPDATE stretches SET uid = random() & 9007199254740991;
CREATE UNIQUE INDEX stretches_uid ON stretches (log, uid, start_ms);
CREATE INDEX stretches_unsent ON stretches (start_ms) WHERE unsent = 1;
CREATE TABLE app_names (
    platform_id TEXT PRIMARY KEY,
    name TEXT NOT NULL);
-- Deletions the server has not heard of.
CREATE TABLE forgets (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    def TEXT NOT NULL);
",
    ),
    // Apps that report results (ADR 0046): one row per app that asked, and
    // the results already counted.
    (
        7,
        "
CREATE TABLE progress_sources (
    source TEXT PRIMARY KEY, name TEXT NOT NULL, unit TEXT NOT NULL,
    token_hash BLOB NOT NULL, asked_ms INTEGER NOT NULL,
    counts_from_ms INTEGER, last_ms INTEGER);
CREATE TABLE progress_seen (
    source TEXT NOT NULL, id TEXT NOT NULL, at_ms INTEGER NOT NULL,
    PRIMARY KEY (source, id)) WITHOUT ROWID;
",
    ),
    // Screen Time comes from the stretches (ADR 0043): the hourly counters
    // of version 2 have nothing left to tell.
    (8, "DROP TABLE screen_time;"),
    // Away stretches (ADR 0055): a third kind, which the CHECK doesn't let
    // in, and SQLite can't change one.
    (
        9,
        "
CREATE TABLE stretches_new (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    log INTEGER NOT NULL,
    uid INTEGER NOT NULL,
    source TEXT NOT NULL,
    start_ms INTEGER NOT NULL,
    end_ms INTEGER NOT NULL,
    offset_secs INTEGER NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('app', 'domain', 'away')),
    -- An app, a site, or the reason for being away.
    target TEXT NOT NULL,
    title INTEGER REFERENCES texts (id),
    url INTEGER REFERENCES texts (id),
    unsent INTEGER NOT NULL);
INSERT INTO stretches_new
    SELECT id, log, uid, source, start_ms, end_ms, offset_secs, kind, target, title, url, unsent
    FROM stretches;
DROP TABLE stretches;
ALTER TABLE stretches_new RENAME TO stretches;
CREATE INDEX stretches_start ON stretches (start_ms);
CREATE UNIQUE INDEX stretches_uid ON stretches (log, uid, start_ms);
CREATE INDEX stretches_unsent ON stretches (start_ms) WHERE unsent = 1;
",
    ),
];

pub type Result<T> = std::result::Result<T, rusqlite::Error>;

/// What a pending change targets: settings, categories and rules.
pub use clockblock_model::scope::ItemKind;

/// Rows written before a kind existed read as rules, as they always did.
fn parse_kind(s: &str) -> ItemKind {
    ItemKind::parse(s).unwrap_or(ItemKind::Rule)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingRow {
    pub id: i64,
    pub created_ms: i64,
    pub effective_ms: i64,
    pub kind: ItemKind,
    pub item_id: String,
    /// `None` = delete the item.
    pub new_def: Option<String>,
    pub summary: String,
    /// `tighten`, `loosen` or `neutral`.
    pub direction: String,
    /// Once enrolled: the change's id on the server (ADR 0039).
    pub change_id: Option<String>,
}

/// An edit made while enrolled, not yet acknowledged by the server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutboxRow {
    pub id: String,
    pub kind: ItemKind,
    pub item_id: String,
    /// `None` = remove the item.
    pub new_def: Option<String>,
    pub position: Option<i64>,
}

/// A cancel or apply-now to send: `(seq, op, change id)`.
pub type SyncOp = (i64, String, String);

/// Time counted toward one budget window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsageRow {
    pub lineage: LineageId,
    pub day: i32,
    /// Counted on this device.
    pub own: Counter,
    /// The window's generation on the server (ADR 0042).
    pub generation: i64,
    pub shared: Option<SharedUsage>,
}

/// What the server last said about a window (ADR 0042).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SharedUsage {
    /// Every device together, this one's first `own` included.
    pub combined: Duration,
    pub own: Duration,
}

/// A window to put back to zero on the server: `(seq, lineage, day)`.
pub type UsageReset = (i64, LineageId, i32);

/// One applied change, with the definitions before and after.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryRow {
    pub id: i64,
    pub at_ms: i64,
    pub kind: ItemKind,
    pub item_id: String,
    pub old_def: Option<String>,
    pub new_def: Option<String>,
    pub direction: String,
    pub summary: String,
    /// Applied after waiting for its delay.
    pub delayed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BypassRow {
    pub id: i64,
    pub created_ms: i64,
    pub start_ms: i64,
    pub until_ms: i64,
    pub reason: String,
    pub targets: Option<String>,
}

/// An app that asked to report results (ADR 0046).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProgressSource {
    pub source: String,
    pub name: String,
    pub unit: String,
    pub token_hash: Vec<u8>,
    pub asked_ms: i64,
    /// Approved, and counting from then on.
    pub counts_from_ms: Option<i64>,
    pub last_ms: Option<i64>,
}

pub struct Store {
    conn: Connection,
}

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        Self::init(Connection::open(path)?)
    }

    pub fn in_memory() -> Result<Self> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(conn: Connection) -> Result<Self> {
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        // Deleted titles are overwritten, not just unlinked (ADR 0043).
        conn.pragma_update(None, "secure_delete", "ON")?;
        conn.execute_batch(SCHEMA)?;
        let mut s = Store { conn };
        let current: i64 = s
            .meta("schema_version")?
            .and_then(|v| v.parse().ok())
            .unwrap_or(1);
        if current > SCHEMA_VERSION {
            return Err(rusqlite::Error::InvalidParameterName(format!(
                "database schema {current} is newer than this version ({SCHEMA_VERSION})"
            )));
        }
        for (version, sql) in MIGRATIONS.iter().filter(|(v, _)| *v > current) {
            s.transaction(|s| {
                s.conn.execute_batch(sql)?;
                s.set_meta("schema_version", &version.to_string())
            })?;
        }
        s.set_meta("schema_version", &SCHEMA_VERSION.to_string())?;
        Ok(s)
    }

    /// Runs `f` in one transaction (rolled back on error).
    pub fn transaction<T>(&mut self, f: impl FnOnce(&Store) -> Result<T>) -> Result<T> {
        self.run(true, f)
    }

    /// Runs `f` in a transaction that is always rolled back: a preview that
    /// takes exactly the path of the real thing.
    pub fn dry_run<T>(&mut self, f: impl FnOnce(&Store) -> Result<T>) -> Result<T> {
        self.run(false, f)
    }

    fn run<T>(&mut self, commit: bool, f: impl FnOnce(&Store) -> Result<T>) -> Result<T> {
        self.conn.execute_batch("BEGIN IMMEDIATE")?;
        match f(self) {
            Ok(v) if commit => {
                self.conn.execute_batch("COMMIT")?;
                Ok(v)
            }
            Ok(v) => {
                self.conn.execute_batch("ROLLBACK")?;
                Ok(v)
            }
            Err(e) => {
                let _ = self.conn.execute_batch("ROLLBACK");
                Err(e)
            }
        }
    }

    // ---- meta -----------------------------------------------------------------

    pub fn meta(&self, key: &str) -> Result<Option<String>> {
        self.conn
            .query_row("SELECT value FROM meta WHERE key = ?1", [key], |r| r.get(0))
            .optional()
    }

    pub fn delete_meta(&self, key: &str) -> Result<()> {
        self.conn
            .execute("DELETE FROM meta WHERE key = ?1", [key])?;
        Ok(())
    }

    pub fn set_meta(&self, key: &str, value: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO meta (key, value) VALUES (?1, ?2)
             ON CONFLICT (key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
        Ok(())
    }

    // ---- definitions ------------------------------------------------------------

    /// The lineage of a rule id, if it has one.
    pub fn lineage_of(&self, rule_id: &str) -> Result<Option<LineageId>> {
        let found: Option<String> = self
            .conn
            .query_row(
                "SELECT lineage FROM lineages WHERE rule_id = ?1",
                [rule_id],
                |r| r.get(0),
            )
            .optional()?;
        Ok(found.and_then(|s| s.parse().ok()).map(LineageId))
    }

    /// Takes the server's lineages by rule id (ADR 0039). Usage follows
    /// its lineage: kept when the lineage lives on (under this rule id or
    /// another), moved to the rule's new lineage when the server dropped it.
    pub fn adopt_lineages(&self, server: &BTreeMap<String, LineageId>) -> Result<()> {
        let kept: HashSet<String> = server.values().map(|l| l.0.to_string()).collect();
        for (rule_id, lineage) in server {
            let new = lineage.0.to_string();
            let Some(old) = self.lineage_of(rule_id)? else {
                continue;
            };
            let old = old.0.to_string();
            if old == new || kept.contains(&old) {
                continue;
            }
            // What the server said was about the old lineage: it stays behind.
            self.conn.execute(
                "INSERT INTO usage (lineage, window_day, ms, spans)
                 SELECT ?2, window_day, ms, spans FROM usage WHERE lineage = ?1 AND true
                 ON CONFLICT (lineage, window_day) DO UPDATE SET
                     spans = CASE WHEN excluded.ms > ms THEN excluded.spans ELSE spans END,
                     ms = MAX(ms, excluded.ms)",
                params![old, new],
            )?;
            self.conn
                .execute("DELETE FROM usage WHERE lineage = ?1", [&old])?;
        }
        for (rule_id, lineage) in server {
            let new = lineage.0.to_string();
            // A lineage belongs to one rule id.
            self.conn.execute(
                "DELETE FROM lineages WHERE lineage = ?1 AND rule_id != ?2",
                params![new, rule_id],
            )?;
            self.conn.execute(
                "INSERT OR REPLACE INTO lineages (rule_id, lineage) VALUES (?1, ?2)",
                params![rule_id, new],
            )?;
        }
        Ok(())
    }

    /// Stable lineage for a rule id (created on first use, never reused).
    pub fn lineage(&self, rule_id: &str) -> Result<LineageId> {
        let found: Option<String> = self
            .conn
            .query_row(
                "SELECT lineage FROM lineages WHERE rule_id = ?1",
                [rule_id],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(l) = found.and_then(|s| s.parse().ok()) {
            return Ok(LineageId(l));
        }
        let l = LineageId::random();
        self.conn.execute(
            "INSERT OR REPLACE INTO lineages (rule_id, lineage) VALUES (?1, ?2)",
            params![rule_id, l.0.to_string()],
        )?;
        Ok(l)
    }

    pub fn rules(&self) -> Result<Vec<(String, String)>> {
        let mut st = self
            .conn
            .prepare("SELECT rule_id, def FROM rules ORDER BY position, rule_id")?;
        st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect()
    }

    pub fn put_rule(&self, rule_id: &str, position: Option<i64>, def: &str) -> Result<()> {
        let pos = match position {
            Some(p) => p,
            None => self
                .conn
                .query_row(
                    "SELECT position FROM rules WHERE rule_id = ?1",
                    [rule_id],
                    |r| r.get(0),
                )
                .optional()?
                .unwrap_or(self.conn.query_row(
                    "SELECT COALESCE(MAX(position) + 1, 0) FROM rules",
                    [],
                    |r| r.get(0),
                )?),
        };
        self.conn.execute(
            "INSERT INTO rules (rule_id, position, def) VALUES (?1, ?2, ?3)
             ON CONFLICT (rule_id) DO UPDATE SET position = excluded.position, def = excluded.def",
            params![rule_id, pos, def],
        )?;
        Ok(())
    }

    pub fn set_rule_position(&self, rule_id: &str, position: i64) -> Result<()> {
        self.conn.execute(
            "UPDATE rules SET position = ?2 WHERE rule_id = ?1",
            params![rule_id, position],
        )?;
        Ok(())
    }

    pub fn delete_rule(&self, rule_id: &str) -> Result<()> {
        self.conn
            .execute("DELETE FROM rules WHERE rule_id = ?1", [rule_id])?;
        Ok(())
    }

    pub fn categories(&self) -> Result<Vec<(String, String)>> {
        let mut st = self
            .conn
            .prepare("SELECT category_id, def FROM categories ORDER BY category_id")?;
        st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect()
    }

    pub fn put_category(&self, id: &str, def: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO categories (category_id, def) VALUES (?1, ?2)
             ON CONFLICT (category_id) DO UPDATE SET def = excluded.def",
            params![id, def],
        )?;
        Ok(())
    }

    pub fn delete_category(&self, id: &str) -> Result<()> {
        self.conn
            .execute("DELETE FROM categories WHERE category_id = ?1", [id])?;
        Ok(())
    }

    pub fn settings(&self) -> Result<Option<String>> {
        self.conn
            .query_row("SELECT def FROM settings WHERE id = 1", [], |r| r.get(0))
            .optional()
    }

    pub fn put_settings(&self, def: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO settings (id, def) VALUES (1, ?1)
             ON CONFLICT (id) DO UPDATE SET def = excluded.def",
            [def],
        )?;
        Ok(())
    }

    // ---- pending changes --------------------------------------------------------

    fn pending_from_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<PendingRow> {
        Ok(PendingRow {
            id: r.get(0)?,
            created_ms: r.get(1)?,
            effective_ms: r.get(2)?,
            kind: parse_kind(&r.get::<_, String>(3)?),
            item_id: r.get(4)?,
            new_def: r.get(5)?,
            summary: r.get(6)?,
            direction: r.get(7)?,
            change_id: r.get(8)?,
        })
    }

    pub fn pending(&self) -> Result<Vec<PendingRow>> {
        let mut st = self.conn.prepare(
            "SELECT id, created_ms, effective_ms, item_kind, item_id, new_def, summary, direction,
                    change_id
             FROM pending ORDER BY effective_ms, id",
        )?;
        st.query_map([], Self::pending_from_row)?.collect()
    }

    pub fn pending_for(&self, kind: ItemKind, item_id: &str) -> Result<Option<PendingRow>> {
        self.conn
            .query_row(
                "SELECT id, created_ms, effective_ms, item_kind, item_id, new_def, summary, direction,
                        change_id
                 FROM pending WHERE item_kind = ?1 AND item_id = ?2",
                params![kind.as_str(), item_id],
                Self::pending_from_row,
            )
            .optional()
    }

    /// Replaces any pending change for the same item.
    pub fn put_pending(&self, row: &PendingRow) -> Result<i64> {
        self.conn.execute(
            "DELETE FROM pending WHERE item_kind = ?1 AND item_id = ?2",
            params![row.kind.as_str(), row.item_id],
        )?;
        self.conn.execute(
            "INSERT INTO pending
                 (created_ms, effective_ms, item_kind, item_id, new_def, summary, direction,
                  change_id)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                row.created_ms,
                row.effective_ms,
                row.kind.as_str(),
                row.item_id,
                row.new_def,
                row.summary,
                row.direction,
                row.change_id
            ],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    /// Replaces every pending change: the server's list, once enrolled.
    pub fn replace_pending(&self, rows: &[PendingRow]) -> Result<()> {
        self.conn.execute("DELETE FROM pending", [])?;
        for r in rows {
            self.put_pending(r)?;
        }
        Ok(())
    }

    /// Forgets the server's ids (leaving sync: the changes stay, local).
    pub fn clear_pending_change_ids(&self) -> Result<()> {
        self.conn
            .execute("UPDATE pending SET change_id = NULL", [])?;
        Ok(())
    }

    // ---- sync (ADR 0039) ----------------------------------------------------------

    pub fn outbox_push(&self, row: &OutboxRow) -> Result<()> {
        self.conn.execute(
            "INSERT INTO outbox (id, item_kind, item_id, new_def, position)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                row.id,
                row.kind.as_str(),
                row.item_id,
                row.new_def,
                row.position
            ],
        )?;
        Ok(())
    }

    /// Oldest first.
    pub fn outbox(&self) -> Result<Vec<OutboxRow>> {
        let mut st = self
            .conn
            .prepare("SELECT id, item_kind, item_id, new_def, position FROM outbox ORDER BY seq")?;
        st.query_map([], |r| {
            Ok(OutboxRow {
                id: r.get(0)?,
                kind: parse_kind(&r.get::<_, String>(1)?),
                item_id: r.get(2)?,
                new_def: r.get(3)?,
                position: r.get(4)?,
            })
        })?
        .collect()
    }

    pub fn outbox_remove(&self, id: &str) -> Result<()> {
        self.conn
            .execute("DELETE FROM outbox WHERE id = ?1", [id])?;
        Ok(())
    }

    pub fn sync_op_push(&self, op: &str, change_id: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO sync_ops (op, change_id) VALUES (?1, ?2)",
            params![op, change_id],
        )?;
        Ok(())
    }

    /// Oldest first.
    pub fn sync_ops(&self) -> Result<Vec<SyncOp>> {
        let mut st = self
            .conn
            .prepare("SELECT seq, op, change_id FROM sync_ops ORDER BY seq")?;
        st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect()
    }

    pub fn sync_op_remove(&self, seq: i64) -> Result<()> {
        self.conn
            .execute("DELETE FROM sync_ops WHERE seq = ?1", [seq])?;
        Ok(())
    }

    /// Drops every edit, cancel, apply-now and reset not yet sent.
    pub fn clear_sync_queue(&self) -> Result<()> {
        self.conn
            .execute_batch("DELETE FROM outbox; DELETE FROM sync_ops; DELETE FROM usage_resets;")?;
        Ok(())
    }

    pub fn progress_sources(&self) -> Result<Vec<ProgressSource>> {
        let mut st = self.conn.prepare(
            "SELECT source, name, unit, token_hash, asked_ms, counts_from_ms, last_ms
             FROM progress_sources ORDER BY asked_ms, source",
        )?;
        let rows = st.query_map([], |r| {
            Ok(ProgressSource {
                source: r.get(0)?,
                name: r.get(1)?,
                unit: r.get(2)?,
                token_hash: r.get(3)?,
                asked_ms: r.get(4)?,
                counts_from_ms: r.get(5)?,
                last_ms: r.get(6)?,
            })
        })?;
        rows.collect()
    }

    pub fn put_progress_source(&self, s: &ProgressSource) -> Result<()> {
        self.conn.execute(
            "INSERT OR REPLACE INTO progress_sources
                (source, name, unit, token_hash, asked_ms, counts_from_ms, last_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                s.source,
                s.name,
                s.unit,
                s.token_hash,
                s.asked_ms,
                s.counts_from_ms,
                s.last_ms
            ],
        )?;
        Ok(())
    }

    /// What it reported stays known: an app removed and approved again
    /// doesn't count its results twice.
    pub fn delete_progress_source(&self, source: &str) -> Result<bool> {
        let n = self.conn.execute(
            "DELETE FROM progress_sources WHERE source = ?1",
            params![source],
        )?;
        Ok(n > 0)
    }

    /// Notes a result; false if it was known.
    pub fn progress_see(&self, source: &str, id: &str, at_ms: i64) -> Result<bool> {
        let n = self.conn.execute(
            "INSERT OR IGNORE INTO progress_seen (source, id, at_ms) VALUES (?1, ?2, ?3)",
            params![source, id, at_ms],
        )?;
        Ok(n > 0)
    }

    pub fn forget_progress(&self, before_ms: i64) -> Result<()> {
        self.conn.execute(
            "DELETE FROM progress_seen WHERE at_ms < ?1",
            params![before_ms],
        )?;
        Ok(())
    }

    pub fn usage_reset_push(&self, lineage: LineageId, day: i32) -> Result<()> {
        self.conn.execute(
            "INSERT INTO usage_resets (lineage, window_day) VALUES (?1, ?2)",
            params![lineage.0.to_string(), day],
        )?;
        Ok(())
    }

    /// Oldest first.
    pub fn usage_resets(&self) -> Result<Vec<UsageReset>> {
        let mut st = self
            .conn
            .prepare("SELECT seq, lineage, window_day FROM usage_resets ORDER BY seq")?;
        let rows = st.query_map([], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get(2)?))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (seq, l, day) = row?;
            if let Ok(l) = l.parse() {
                out.push((seq, LineageId(l), day));
            }
        }
        Ok(out)
    }

    pub fn usage_reset_remove(&self, seq: i64) -> Result<()> {
        self.conn
            .execute("DELETE FROM usage_resets WHERE seq = ?1", [seq])?;
        Ok(())
    }

    pub fn delete_pending(&self, id: i64) -> Result<bool> {
        Ok(self
            .conn
            .execute("DELETE FROM pending WHERE id = ?1", [id])?
            > 0)
    }

    pub fn delete_pending_for(&self, kind: ItemKind, item_id: &str) -> Result<()> {
        self.conn.execute(
            "DELETE FROM pending WHERE item_kind = ?1 AND item_id = ?2",
            params![kind.as_str(), item_id],
        )?;
        Ok(())
    }

    /// The stored definition of an item (`None` if absent).
    pub fn current_def(&self, kind: ItemKind, id: &str) -> Result<Option<String>> {
        let (sql, arg): (&str, &str) = match kind {
            ItemKind::Settings => ("SELECT def FROM settings WHERE id = 1 AND ?1 = ?1", id),
            ItemKind::Category => ("SELECT def FROM categories WHERE category_id = ?1", id),
            ItemKind::Rule => ("SELECT def FROM rules WHERE rule_id = ?1", id),
        };
        self.conn.query_row(sql, [arg], |r| r.get(0)).optional()
    }

    // ---- history ----------------------------------------------------------------

    pub fn insert_history(&self, h: &HistoryRow) -> Result<i64> {
        self.conn.execute(
            "INSERT INTO history
                 (at_ms, item_kind, item_id, old_def, new_def, direction, summary, delayed)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                h.at_ms,
                h.kind.as_str(),
                h.item_id,
                h.old_def,
                h.new_def,
                h.direction,
                h.summary,
                h.delayed
            ],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    /// Latest first; optionally one item's history only.
    pub fn history(&self, item: Option<(ItemKind, &str)>, limit: u32) -> Result<Vec<HistoryRow>> {
        let map = |r: &rusqlite::Row<'_>| {
            Ok(HistoryRow {
                id: r.get(0)?,
                at_ms: r.get(1)?,
                kind: parse_kind(&r.get::<_, String>(2)?),
                item_id: r.get(3)?,
                old_def: r.get(4)?,
                new_def: r.get(5)?,
                direction: r.get(6)?,
                summary: r.get(7)?,
                delayed: r.get(8)?,
            })
        };
        const COLS: &str = "SELECT id, at_ms, item_kind, item_id, old_def, new_def, direction, summary, delayed FROM history";
        match item {
            Some((kind, id)) => {
                let mut st = self.conn.prepare(&format!(
                    "{COLS} WHERE item_kind = ?1 AND item_id = ?2 ORDER BY id DESC LIMIT ?3"
                ))?;
                st.query_map(params![kind.as_str(), id, limit], map)?
                    .collect()
            }
            None => {
                let mut st = self
                    .conn
                    .prepare(&format!("{COLS} ORDER BY id DESC LIMIT ?1"))?;
                st.query_map([limit], map)?.collect()
            }
        }
    }

    // ---- usage ------------------------------------------------------------------

    /// Windows that started on `since_day` or later, those of an hour too
    /// (their numbers lie above every day's, [`FIRST_HOUR`]).
    pub fn usage(&self, since_day: i32) -> Result<Vec<UsageRow>> {
        let mut st = self.conn.prepare(
            "SELECT lineage, window_day, ms, spans, generation, combined_ms, combined_own_ms
             FROM usage WHERE window_day >= ?1 AND window_day < ?2 OR window_day >= ?3",
        )?;
        let ms = |v: i64| Duration::from_millis(v.max(0) as u64);
        let hours = window_start(since_day, Some(0)).max(FIRST_HOUR);
        let rows = st.query_map([since_day, FIRST_HOUR, hours], |r| {
            let lineage: String = r.get(0)?;
            let spans: String = r.get(3)?;
            let combined: Option<i64> = r.get(5)?;
            let own: Option<i64> = r.get(6)?;
            Ok(lineage.parse().ok().map(|l| UsageRow {
                lineage: LineageId(l),
                day: r.get_unwrap(1),
                own: Counter {
                    used: ms(r.get_unwrap(2)),
                    spans: serde_json::from_str::<Spans>(&spans).unwrap_or_default(),
                },
                generation: r.get_unwrap(4),
                shared: combined.zip(own).map(|(c, o)| SharedUsage {
                    combined: ms(c),
                    own: ms(o),
                }),
            }))
        })?;
        rows.filter_map(Result::transpose).collect()
    }

    /// Forgets when time was counted in windows before `day`: only the sum is
    /// of use by then. Hours are too many to keep.
    pub fn forget_spans(&self, day: i32) -> Result<()> {
        self.conn.execute(
            "DELETE FROM usage WHERE window_day >= ?1 AND window_day < ?2",
            [FIRST_HOUR, window_start(day, Some(0))],
        )?;
        self.conn.execute(
            "UPDATE usage SET spans = '[]' WHERE window_day < ?1 AND spans != '[]'",
            [day],
        )?;
        Ok(())
    }

    /// Sets a window's time. The engine is the only writer and starts from
    /// what is here, so the row it gives is the newer one.
    pub fn put_usage(&self, u: &UsageRow) -> Result<()> {
        let ms = |d: Duration| d.as_millis() as i64;
        self.conn.execute(
            "INSERT OR REPLACE INTO usage
                 (lineage, window_day, ms, spans, generation, combined_ms, combined_own_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                u.lineage.0.to_string(),
                u.day,
                ms(u.own.used),
                serde_json::to_string(&u.own.spans).expect("spans always serialize"),
                u.generation,
                u.shared.map(|s| ms(s.combined)),
                u.shared.map(|s| ms(s.own)),
            ],
        )?;
        Ok(())
    }

    // ---- bypasses ---------------------------------------------------------------

    pub fn insert_bypass(&self, b: &BypassRow) -> Result<i64> {
        self.conn.execute(
            "INSERT INTO bypasses (created_ms, start_ms, until_ms, reason, targets)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![b.created_ms, b.start_ms, b.until_ms, b.reason, b.targets],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    /// The latest bypass not ended and not expired at `now_ms`.
    pub fn open_bypass(&self, now_ms: i64) -> Result<Option<BypassRow>> {
        self.conn
            .query_row(
                "SELECT id, created_ms, start_ms, until_ms, reason, targets FROM bypasses
                 WHERE ended_ms IS NULL AND until_ms > ?1 ORDER BY id DESC LIMIT 1",
                [now_ms],
                |r| {
                    Ok(BypassRow {
                        id: r.get(0)?,
                        created_ms: r.get(1)?,
                        start_ms: r.get(2)?,
                        until_ms: r.get(3)?,
                        reason: r.get(4)?,
                        targets: r.get(5)?,
                    })
                },
            )
            .optional()
    }

    pub fn end_bypass(&self, id: i64, at_ms: i64) -> Result<()> {
        self.conn.execute(
            "UPDATE bypasses SET ended_ms = ?2 WHERE id = ?1 AND ended_ms IS NULL",
            params![id, at_ms],
        )?;
        Ok(())
    }

    pub fn bypasses_since(&self, since_ms: i64) -> Result<u32> {
        self.conn.query_row(
            "SELECT COUNT(*) FROM bypasses WHERE created_ms >= ?1",
            [since_ms],
            |r| r.get(0),
        )
    }

    // ---- audit ------------------------------------------------------------------

    pub fn audit(&self, at_ms: i64, kind: &str, detail: &serde_json::Value) -> Result<()> {
        self.conn.execute(
            "INSERT INTO audit (at_ms, kind, detail) VALUES (?1, ?2, ?3)",
            params![at_ms, kind, detail.to_string()],
        )?;
        Ok(())
    }

    /// Latest entries first.
    pub fn audit_log(&self, limit: u32) -> Result<Vec<(i64, String, String)>> {
        let mut st = self
            .conn
            .prepare("SELECT at_ms, kind, detail FROM audit ORDER BY id DESC LIMIT ?1")?;
        st.query_map([limit], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lineages_are_stable_and_pending_replaces() {
        let mut s = Store::in_memory().unwrap();
        let a = s.lineage("social").unwrap();
        assert_eq!(s.lineage("social").unwrap(), a);
        assert_ne!(s.lineage("video").unwrap(), a);

        let row = |eff, def: &str| PendingRow {
            id: 0,
            created_ms: 0,
            effective_ms: eff,
            kind: ItemKind::Rule,
            item_id: "social".into(),
            new_def: Some(def.into()),
            summary: "raise limit".into(),
            direction: "loosen".into(),
            change_id: None,
        };
        s.transaction(|s| {
            s.put_pending(&row(10, "a"))?;
            s.put_pending(&row(20, "b"))
        })
        .unwrap();
        let p = s.pending().unwrap();
        assert_eq!(p.len(), 1);
        assert_eq!(p[0].new_def.as_deref(), Some("b"));
        assert!(s.delete_pending(p[0].id).unwrap());
        assert!(s.pending().unwrap().is_empty());
    }

    #[test]
    fn upgrades_a_version_1_database() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(SCHEMA).unwrap();
        conn.execute(
            "INSERT INTO meta (key, value) VALUES ('schema_version', '1')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO pending (created_ms, effective_ms, item_kind, item_id, new_def, summary)
             VALUES (0, 1, 'rule', 'x', NULL, 'remove rule x')",
            [],
        )
        .unwrap();
        let l = LineageId::random();
        conn.execute(
            "INSERT INTO usage (lineage, window_day, ms) VALUES (?1, 3, 60000)",
            [l.0.to_string()],
        )
        .unwrap();
        let s = Store::init(conn).unwrap();
        let latest = SCHEMA_VERSION.to_string();
        assert_eq!(s.meta("schema_version").unwrap(), Some(latest));
        assert_eq!(s.count_stretches().unwrap(), 0);
        assert_eq!(s.pending().unwrap()[0].direction, "loosen");
        assert_eq!(s.pending().unwrap()[0].change_id, None);
        assert!(s.history(None, 10).unwrap().is_empty());
        assert!(s.outbox().unwrap().is_empty() && s.sync_ops().unwrap().is_empty());
        // Time counted before spans were kept still counts.
        let u = s.usage(0).unwrap();
        assert_eq!((u[0].lineage, u[0].day), (l, 3));
        assert_eq!(u[0].own.used, Duration::from_secs(60));
        assert!(u[0].own.spans.is_empty() && u[0].shared.is_none());
    }

    #[test]
    fn detail_recorded_before_it_was_shared_is_there_to_send() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(SCHEMA).unwrap();
        for (_, sql) in MIGRATIONS.iter().filter(|(v, _)| *v <= 5) {
            conn.execute_batch(sql).unwrap();
        }
        conn.execute_batch(
            "INSERT INTO meta (key, value) VALUES ('schema_version', '5');
             INSERT INTO texts VALUES (1, 'Inbox');
             INSERT INTO stretches (source, start_ms, end_ms, offset_secs, kind, target, title)
             VALUES ('macos', 10, 20, 0, 'app', 'mail', 1), ('macos', 10, 30, 0, 'app', 'b', NULL);",
        )
        .unwrap();
        let s = Store::init(conn).unwrap();
        let old = s.unsent_stretches(10, true).unwrap();
        assert_eq!(old.len(), 2);
        assert_ne!(old[0].id, old[1].id);
        assert!(old.iter().all(|x| (0..1 << 53).contains(&x.id)));
        assert!(old.iter().any(|x| x.title.as_deref() == Some("Inbox")));
        assert!(s.stretches(0, 100).unwrap().iter().all(|x| x.log == THIS));
    }

    #[test]
    fn the_hourly_counters_go_and_the_detail_stays() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(SCHEMA).unwrap();
        for (_, sql) in MIGRATIONS.iter().filter(|(v, _)| *v <= 7) {
            conn.execute_batch(sql).unwrap();
        }
        conn.execute_batch(
            "INSERT INTO meta (key, value) VALUES ('schema_version', '7');
             INSERT INTO screen_time VALUES (20801, 10, 'total', '', 60000);
             INSERT INTO stretches (source, start_ms, end_ms, offset_secs, kind, target, uid)
             VALUES ('macos', 10, 20, 0, 'app', 'mail', 5);",
        )
        .unwrap();
        let s = Store::init(conn).unwrap();
        let tables: i64 = s
            .conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE name = 'screen_time'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!((tables, s.count_stretches().unwrap()), (0, 1));
    }

    #[test]
    fn every_stretch_moves_to_the_table_with_away() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(SCHEMA).unwrap();
        for (_, sql) in MIGRATIONS.iter().filter(|(v, _)| *v <= 8) {
            conn.execute_batch(sql).unwrap();
        }
        conn.execute_batch(
            "INSERT INTO meta (key, value) VALUES ('schema_version', '8'), ('history.after', '7');
             INSERT INTO logs VALUES
                 (1, '00000000-0000-0000-0000-000000000002', 'tupac', 'android');
             INSERT INTO texts VALUES (1, 'Inbox'), (2, 'Home');
             INSERT INTO stretches
                 (log, source, start_ms, end_ms, offset_secs, kind, target, title, uid, unsent)
             VALUES (0, 'macos', 10, 20, 60, 'app', 'mail', 1, 5, 0),
                    (1, 'android', 10, 20, 0, 'app', 'maps', 2, 6, 0);",
        )
        .unwrap();
        let s = Store::init(conn).unwrap();
        let rows = s.stretches(0, 100).unwrap();
        let kept: Vec<_> = rows
            .iter()
            .map(|r| (r.log, r.offset_secs, r.title.as_deref().unwrap()))
            .collect();
        assert_eq!(kept, [(THIS, 60, "Inbox"), (1, 0, "Home")]);
        assert!(
            !s.any_unsent(true, None).unwrap(),
            "the server has this one"
        );
        assert_eq!(
            (s.logs().unwrap().len(), s.meta("history.after").unwrap()),
            (1, Some("7".into()))
        );
        // Rows go on from where they were.
        let gone = StretchRow {
            what: clockblock_model::history::What::Away(clockblock_model::away::AwayReason::Locked),
            title: None,
            ..rows[0].clone()
        };
        assert_eq!(s.add_stretch(&gone).unwrap(), 3);
    }

    #[test]
    fn dry_runs_leave_no_trace() {
        let mut s = Store::in_memory().unwrap();
        let seen = s
            .dry_run(|s| {
                s.put_rule("a", None, "{}")?;
                Ok(s.rules()?.len())
            })
            .unwrap();
        assert_eq!(seen, 1);
        assert!(s.rules().unwrap().is_empty());
    }

    #[test]
    fn usage_round_trips_and_rules_keep_order() {
        let s = Store::in_memory().unwrap();
        let mut u = UsageRow {
            lineage: LineageId::random(),
            day: 5,
            own: Counter::default(),
            generation: 0,
            shared: None,
        };
        u.own.count(100_000, Duration::from_secs(60));
        s.put_usage(&u).unwrap();
        assert_eq!(s.usage(0).unwrap(), vec![u.clone()]);
        u.generation = 2;
        u.shared = Some(SharedUsage {
            combined: Duration::from_secs(90),
            own: Duration::from_secs(50),
        });
        s.put_usage(&u).unwrap();
        assert_eq!(s.usage(5).unwrap(), vec![u]);
        assert!(s.usage(6).unwrap().is_empty());
        s.forget_spans(5).unwrap();
        assert!(!s.usage(5).unwrap()[0].own.spans.is_empty());
        s.forget_spans(6).unwrap();
        let old = s.usage(5).unwrap().remove(0).own;
        assert_eq!((old.used, old.spans.len()), (Duration::from_secs(60), 0));

        s.put_rule("b", Some(0), "{}").unwrap();
        s.put_rule("a", None, "{}").unwrap();
        s.put_rule("b", None, "{\"x\":1}").unwrap(); // keeps its position
        let ids: Vec<String> = s.rules().unwrap().into_iter().map(|r| r.0).collect();
        assert_eq!(ids, ["b", "a"]);
    }
}
