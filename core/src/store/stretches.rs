//! Detail (ADR 0043): what was in front, from when to when, on this device
//! and, copied from the server, on the account's others.

use std::collections::BTreeMap;

use clockblock_model::history::{Forget, LONGEST_MS, LogInfo, Stretch, What};
use clockblock_model::target::Target;
use rusqlite::{OptionalExtension, Row, params};
use uuid::Uuid;

use super::{Result, Store};

/// Whose stretch it is: [`THIS`] device's, or one of `logs`.
pub type LogNo = i64;
pub const THIS: LogNo = 0;

/// One app or site in front of one source, or time away, from start to end.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StretchRow {
    pub log: LogNo,
    pub source: String,
    pub start_ms: i64,
    pub end_ms: i64,
    /// The device's offset from UTC then: a trip abroad shows local time.
    pub offset_secs: i32,
    pub what: What,
    pub title: Option<String>,
    pub url: Option<String>,
}

/// When something was in front of a device, or nobody at it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    pub log: LogNo,
    pub start: i64,
    pub end: i64,
}

const COLUMNS: &str = "s.log, s.uid, s.source, s.start_ms, s.end_ms, s.offset_secs, s.kind, \
                       s.target, t.text AS title, u.text AS url";
const TEXTS: &str = "LEFT JOIN texts t ON t.id = s.title LEFT JOIN texts u ON u.id = s.url";

/// Which stretches a deletion touches: `?1` from, `?2` to, `?3` kind, `?4`
/// target, `?5` log.
const TOUCHED: &str = "s.start_ms < ?2 AND s.end_ms > ?1 \
                       AND (?3 IS NULL OR (s.kind = ?3 AND s.target = ?4)) \
                       AND (?5 IS NULL OR s.log = ?5)";

fn target_key(t: &Target) -> (&str, &str) {
    match t {
        Target::App { platform_id } => ("app", platform_id),
        Target::Domain { host } => ("domain", host),
    }
}

/// The kind of an away stretch; its target is the reason.
const AWAY: &str = "away";

fn what_key(w: &What) -> (&str, &str) {
    match w {
        What::Front(t) => target_key(t),
        What::Away(reason) => (AWAY, reason.as_str()),
    }
}

fn what(r: &Row<'_>) -> Result<What> {
    let kind: String = r.get("kind")?;
    let id: String = r.get("target")?;
    Ok(match kind.as_str() {
        "app" => Target::App { platform_id: id }.into(),
        AWAY => What::Away(id.parse().map_err(rusqlite::Error::InvalidParameterName)?),
        _ => Target::Domain { host: id }.into(),
    })
}

fn stretch(r: &Row<'_>) -> Result<Stretch> {
    Ok(Stretch {
        id: r.get("uid")?,
        source: r.get("source")?,
        start_ms: r.get("start_ms")?,
        end_ms: r.get("end_ms")?,
        offset_secs: r.get("offset_secs")?,
        what: what(r)?,
        name: None,
        title: r.get("title")?,
        url: r.get("url")?,
    })
}

impl Store {
    fn text_id(&self, text: Option<&str>) -> Result<Option<i64>> {
        let Some(t) = text else { return Ok(None) };
        self.conn
            .prepare_cached("INSERT OR IGNORE INTO texts (text) VALUES (?1)")?
            .execute([t])?;
        self.conn
            .prepare_cached("SELECT id FROM texts WHERE text = ?1")?
            .query_row([t], |r| r.get(0))
            .map(Some)
    }

    /// Adds a stretch, or moves the end of the one it is and fills in what
    /// it lacked.
    fn put_stretch(&self, log: LogNo, s: &Stretch, unsent: bool) -> Result<()> {
        let (kind, target) = what_key(&s.what);
        self.conn
            .prepare_cached(
                "INSERT INTO stretches (log, uid, source, start_ms, end_ms, offset_secs, kind, \
                 target, title, url, unsent) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11) \
                 ON CONFLICT (log, uid, start_ms) DO UPDATE SET \
                 end_ms = max(end_ms, excluded.end_ms), \
                 title = coalesce(title, excluded.title), url = coalesce(url, excluded.url)",
            )?
            .execute(params![
                log,
                s.id,
                s.source,
                s.start_ms,
                s.end_ms,
                s.offset_secs,
                kind,
                target,
                self.text_id(s.title.as_deref())?,
                self.text_id(s.url.as_deref())?,
                unsent,
            ])?;
        Ok(())
    }

    /// Adds a stretch of this device; returns its row, to move its end with
    /// [`Store::extend_stretch`].
    pub fn add_stretch(&self, s: &StretchRow) -> Result<i64> {
        let uid = self
            .conn
            .query_row("SELECT random() & 9007199254740991", [], |r| r.get(0))?;
        let s = Stretch {
            id: uid,
            source: s.source.clone(),
            start_ms: s.start_ms,
            end_ms: s.end_ms,
            offset_secs: s.offset_secs,
            what: s.what.clone(),
            name: None,
            title: s.title.clone(),
            url: s.url.clone(),
        };
        self.put_stretch(THIS, &s, true)?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn extend_stretch(&self, id: i64, end_ms: i64) -> Result<()> {
        self.conn.execute(
            "UPDATE stretches SET end_ms = ?2, unsent = 1 WHERE id = ?1",
            [id, end_ms],
        )?;
        Ok(())
    }

    /// Stretches of every device that overlap `from..to`, by start. None is
    /// longer than [`LONGEST_MS`], which keeps the search to a small part of
    /// the table.
    pub fn stretches(&self, from: i64, to: i64) -> Result<Vec<StretchRow>> {
        let mut st = self.conn.prepare(&format!(
            "SELECT {COLUMNS} FROM stretches s {TEXTS} \
             WHERE s.start_ms >= ?1 - ?3 AND s.start_ms < ?2 AND s.end_ms > ?1 \
             ORDER BY s.start_ms, s.id"
        ))?;
        st.query_map([from, to, LONGEST_MS], |r| {
            Ok(StretchRow {
                log: r.get("log")?,
                source: r.get("source")?,
                start_ms: r.get("start_ms")?,
                end_ms: r.get("end_ms")?,
                offset_secs: r.get("offset_secs")?,
                what: what(r)?,
                title: r.get("title")?,
                url: r.get("url")?,
            })
        })?
        .collect()
    }

    /// As [`Store::stretches`], without what the titles say.
    pub fn spans(&self, from: i64, to: i64) -> Result<Vec<(Span, What)>> {
        let mut st = self.conn.prepare(
            "SELECT log, start_ms, end_ms, kind, target FROM stretches \
             WHERE start_ms >= ?1 - ?3 AND start_ms < ?2 AND end_ms > ?1 \
             ORDER BY start_ms, id",
        )?;
        st.query_map([from, to, LONGEST_MS], |r| {
            let span = Span {
                log: r.get("log")?,
                start: r.get("start_ms")?,
                end: r.get("end_ms")?,
            };
            Ok((span, what(r)?))
        })?
        .collect()
    }

    /// Whether a device ever recorded a site.
    pub fn has_sites(&self, log: LogNo) -> Result<bool> {
        self.conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM stretches WHERE log = ?1 AND kind = 'domain')",
            [log],
            |r| r.get(0),
        )
    }

    /// How many stretches there are, of every device.
    pub fn count_stretches(&self) -> Result<u64> {
        self.conn
            .query_row("SELECT COUNT(*) FROM stretches", [], |r| {
                Ok(r.get::<_, i64>(0)?.max(0) as u64)
            })
    }

    /// When something was first in front, of one device or of all.
    pub fn first_stretch(&self, log: Option<LogNo>) -> Result<Option<i64>> {
        self.conn
            .query_row(
                "SELECT start_ms FROM stretches \
                 WHERE (?1 IS NULL OR log = ?1) AND kind <> 'away' \
                 ORDER BY start_ms LIMIT 1",
                [log],
                |r| r.get(0),
            )
            .optional()
    }

    /// Stretches that ended before `cutoff`.
    pub fn stretches_before(&self, cutoff: i64) -> Result<u64> {
        self.conn.query_row(
            "SELECT COUNT(*) FROM stretches WHERE start_ms < ?1 AND end_ms <= ?1",
            [cutoff],
            |r| Ok(r.get::<_, i64>(0)?.max(0) as u64),
        )
    }

    /// Deletes stretches that ended before `cutoff`, with their texts; only
    /// other devices' if `copies_only`.
    pub fn prune_stretches(&self, cutoff: i64, copies_only: bool) -> Result<u64> {
        let n = self.conn.execute(
            "DELETE FROM stretches WHERE start_ms < ?1 AND end_ms <= ?1 AND log >= ?2",
            [cutoff, i64::from(copies_only)],
        )?;
        self.sweep(n)?;
        Ok(n as u64)
    }

    /// Deletes what `f` says. A stretch that reaches out of the period keeps
    /// the rest ([`Forget::cut`]). `own` is this device's log. Returns how
    /// many stretches lost something.
    pub fn forget(&self, f: &Forget, own: Uuid) -> Result<u64> {
        let log = match f.log {
            None => None,
            Some(l) if l == own => Some(THIS),
            Some(l) => match self.log_no(l)? {
                Some(no) => Some(no),
                None => return Ok(0),
            },
        };
        let (kind, id) = f.target.as_ref().map(target_key).unzip();
        let p = params![f.from_ms, f.to_ms, kind, id, log];
        let has_text = "(s.title IS NOT NULL OR s.url IS NOT NULL)";
        let counted = if f.titles_only { has_text } else { "1" };
        let n: i64 = self.conn.query_row(
            &format!("SELECT COUNT(*) FROM stretches s WHERE {TOUCHED} AND {counted}"),
            p,
            |r| r.get(0),
        )?;
        let reaching = self
            .conn
            .prepare(&format!(
                "SELECT s.id, s.unsent, {COLUMNS} FROM stretches s {TEXTS} \
                 WHERE {TOUCHED} AND (s.start_ms < ?1 OR s.end_ms > ?2)"
            ))?
            .query_map(p, |r| {
                Ok((
                    r.get::<_, i64>("id")?,
                    r.get::<_, LogNo>("log")?,
                    r.get::<_, bool>("unsent")?,
                    stretch(r)?,
                ))
            })?
            .collect::<Result<Vec<_>>>()?;
        for (row, log, unsent, s) in reaching {
            self.conn
                .execute("DELETE FROM stretches WHERE id = ?1", [row])?;
            // They are of a log that `f` is about: any id does.
            for part in f.cut(f.log.unwrap_or(own), s) {
                self.put_stretch(log, &part, unsent)?;
            }
        }
        let whole = if f.titles_only {
            format!("UPDATE stretches AS s SET title = NULL, url = NULL WHERE {has_text} AND")
        } else {
            "DELETE FROM stretches AS s WHERE".to_owned()
        };
        self.conn.execute(&format!("{whole} {TOUCHED}"), p)?;
        self.sweep(n as usize)?;
        Ok(n as u64)
    }

    /// Drops texts and app names no stretch uses any more, if any stretch
    /// lost some.
    fn sweep(&self, changed: usize) -> Result<()> {
        if changed > 0 {
            self.conn.execute(
                "DELETE FROM texts WHERE id NOT IN (
                     SELECT title FROM stretches WHERE title IS NOT NULL
                     UNION SELECT url FROM stretches WHERE url IS NOT NULL)",
                [],
            )?;
            self.conn.execute(
                "DELETE FROM app_names WHERE platform_id NOT IN (
                     SELECT target FROM stretches WHERE kind = 'app')",
                [],
            )?;
        }
        Ok(())
    }

    #[cfg(test)]
    pub fn count_texts(&self) -> i64 {
        self.conn
            .query_row("SELECT COUNT(*) FROM texts", [], |r| r.get(0))
            .unwrap()
    }

    /// Empties the write-ahead log, where deleted rows would stay readable.
    pub fn checkpoint(&self) -> Result<()> {
        self.conn
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))
    }

    // ---- what apps are called ---------------------------------------------------

    pub fn put_app_name(&self, platform_id: &str, name: &str) -> Result<()> {
        self.conn
            .prepare_cached(
                "INSERT INTO app_names (platform_id, name) VALUES (?1, ?2) \
                 ON CONFLICT (platform_id) DO UPDATE SET name = excluded.name \
                 WHERE name <> excluded.name",
            )?
            .execute([platform_id, name])?;
        Ok(())
    }

    pub fn app_names(&self) -> Result<BTreeMap<String, String>> {
        self.conn
            .prepare("SELECT platform_id, name FROM app_names")?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect()
    }

    // ---- to and from the server ---------------------------------------------------

    /// This device's stretches the server doesn't have as they are, the
    /// latest first, with the names of apps. Without `away`, for a server
    /// that doesn't know them, away stretches wait.
    pub fn unsent_stretches(&self, max: usize, away: bool) -> Result<Vec<Stretch>> {
        self.conn
            .prepare(&format!(
                "SELECT {COLUMNS}, n.name FROM stretches s {TEXTS} \
                 LEFT JOIN app_names n ON s.kind = 'app' AND n.platform_id = s.target \
                 WHERE s.unsent = 1 AND (?2 OR s.kind <> 'away') \
                 ORDER BY s.start_ms DESC LIMIT ?1"
            ))?
            .query_map(params![max as i64, away], |r| {
                Ok(Stretch {
                    name: r.get("name")?,
                    ..stretch(r)?
                })
            })?
            .collect()
    }

    /// Whether there are any, apart from the row `but`.
    pub fn any_unsent(&self, away: bool, but: Option<i64>) -> Result<bool> {
        self.conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM stretches \
             WHERE unsent = 1 AND (?1 OR kind <> 'away') AND id IS NOT ?2)",
            params![away, but],
            |r| r.get(0),
        )
    }

    /// The server has the stretch as it ended then.
    pub fn stretch_sent(&self, uid: i64, start_ms: i64, end_ms: i64) -> Result<()> {
        self.conn
            .prepare_cached(
                "UPDATE stretches SET unsent = 0 \
                 WHERE log = 0 AND uid = ?1 AND start_ms = ?2 AND end_ms = ?3",
            )?
            .execute([uid, start_ms, end_ms])?;
        Ok(())
    }

    /// The server has none of this device's stretches, or wants them again.
    pub fn send_all_again(&self) -> Result<()> {
        self.conn
            .execute("UPDATE stretches SET unsent = 1 WHERE log = 0", [])?;
        Ok(())
    }

    /// A stretch of another device.
    pub fn put_copy(&self, log: LogNo, s: &Stretch) -> Result<()> {
        self.put_stretch(log, s, false)?;
        if let (Some(Target::App { platform_id }), Some(name)) = (s.what.front(), &s.name) {
            self.put_app_name(platform_id, name)?;
        }
        Ok(())
    }

    /// Forgets the other devices and what they did.
    pub fn drop_copies(&self) -> Result<()> {
        let n = self
            .conn
            .execute("DELETE FROM stretches WHERE log <> 0", [])?;
        self.conn.execute("DELETE FROM logs", [])?;
        self.sweep(n)
    }

    fn log_no(&self, log: Uuid) -> Result<Option<LogNo>> {
        self.conn
            .prepare_cached("SELECT no FROM logs WHERE log = ?1")?
            .query_row([log.to_string()], |r| r.get(0))
            .optional()
    }

    /// Adds another device, or renames it.
    pub fn put_log(&self, l: &LogInfo) -> Result<LogNo> {
        self.conn.query_row(
            "INSERT INTO logs (log, name, platform) VALUES (?1, ?2, ?3) \
             ON CONFLICT (log) DO UPDATE SET name = excluded.name, platform = excluded.platform \
             RETURNING no",
            [&l.log.to_string(), &l.name, &l.platform],
            |r| r.get(0),
        )
    }

    /// The other devices, in the order they were heard of.
    pub fn logs(&self) -> Result<Vec<(LogNo, LogInfo)>> {
        let rows = self
            .conn
            .prepare("SELECT no, log, name, platform FROM logs ORDER BY no")?
            .query_map([], |r| {
                let log: String = r.get(1)?;
                let info = |log| LogInfo {
                    log,
                    name: r.get_unwrap(2),
                    platform: r.get_unwrap(3),
                };
                Ok(log.parse().ok().map(info).map(|l| (r.get_unwrap(0), l)))
            })?
            .collect::<Result<Vec<_>>>()?;
        Ok(rows.into_iter().flatten().collect())
    }

    /// Queues a deletion for the server.
    pub fn add_forget(&self, f: &Forget) -> Result<()> {
        let def = serde_json::to_string(f).expect("deletions serialize");
        self.conn
            .execute("INSERT INTO forgets (def) VALUES (?1)", [def])?;
        Ok(())
    }

    /// Queued deletions, the oldest first.
    pub fn forgets(&self) -> Result<Vec<(i64, Forget)>> {
        let rows = self
            .conn
            .prepare("SELECT seq, def FROM forgets ORDER BY seq")?
            .query_map([], |r| Ok((r.get(0)?, r.get::<_, String>(1)?)))?
            .collect::<Result<Vec<(i64, String)>>>()?;
        Ok(rows
            .into_iter()
            .filter_map(|(seq, def)| Some((seq, serde_json::from_str(&def).ok()?)))
            .collect())
    }

    pub fn remove_forget(&self, seq: i64) -> Result<()> {
        self.conn
            .execute("DELETE FROM forgets WHERE seq = ?1", [seq])?;
        Ok(())
    }

    pub fn clear_forgets(&self) -> Result<()> {
        self.conn.execute("DELETE FROM forgets", [])?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use clockblock_model::away::AwayReason;

    use super::*;

    const OWN: Uuid = Uuid::from_u128(1);
    const PHONE: Uuid = Uuid::from_u128(2);

    fn row(host: &str, start_ms: i64, end_ms: i64) -> StretchRow {
        StretchRow {
            log: THIS,
            source: "zen".into(),
            start_ms,
            end_ms,
            offset_secs: 0,
            what: Target::domain(host).into(),
            title: Some(format!("{host} says")),
            url: None,
        }
    }

    fn copy(id: i64, start_ms: i64, end_ms: i64) -> Stretch {
        Stretch {
            id,
            source: "android".into(),
            start_ms,
            end_ms,
            offset_secs: 0,
            what: Target::app("org.example.maps").into(),
            name: Some("Maps".into()),
            title: Some("Home".into()),
            url: None,
        }
    }

    /// `(log, from, to, with a title)`.
    fn all(s: &Store) -> Vec<(LogNo, i64, i64, bool)> {
        let rows = s.stretches(0, 1_000_000).unwrap();
        rows.iter()
            .map(|r| (r.log, r.start_ms, r.end_ms, r.title.is_some()))
            .collect()
    }

    fn with_phone() -> (Store, LogNo) {
        let s = Store::in_memory().unwrap();
        s.add_stretch(&row("a.org", 100, 200)).unwrap();
        let info = LogInfo {
            log: PHONE,
            name: "tupac".into(),
            platform: "android".into(),
        };
        let no = s.put_log(&info).unwrap();
        s.put_copy(no, &copy(5, 150, 250)).unwrap();
        (s, no)
    }

    fn forget(log: Option<Uuid>, from_ms: i64, to_ms: i64) -> Forget {
        Forget {
            id: Uuid::nil(),
            log,
            from_ms,
            to_ms,
            target: None,
            titles_only: false,
        }
    }

    #[test]
    fn deletes_on_one_device_or_on_all() {
        let (s, no) = with_phone();
        assert_eq!(no, 1);
        assert_eq!(s.forget(&forget(Some(OWN), 160, 170), OWN).unwrap(), 1);
        let phone = (no, 150, 250, true);
        let own = [(0, 100, 160, true), phone, (0, 170, 200, true)];
        assert_eq!(all(&s), own);
        let unknown = forget(Some(Uuid::from_u128(9)), 0, 1000);
        assert_eq!(s.forget(&unknown, OWN).unwrap(), 0);
        assert_eq!(s.forget(&forget(None, 0, 180), OWN).unwrap(), 3);
        assert_eq!(all(&s), [(no, 180, 250, true), (0, 180, 200, true)]);
        assert_eq!(s.forget(&forget(Some(PHONE), 0, 1000), OWN).unwrap(), 1);
        assert_eq!(all(&s), [(0, 180, 200, true)]);
        assert!(s.app_names().unwrap().is_empty(), "nothing on Maps is left");
        assert_eq!(s.count_texts(), 1);
    }

    #[test]
    fn deletes_titles_of_a_period_alone() {
        let (s, no) = with_phone();
        let f = Forget {
            titles_only: true,
            ..forget(None, 0, 180)
        };
        assert_eq!(s.forget(&f, OWN).unwrap(), 2);
        let left = [
            (0, 100, 180, false),
            (no, 150, 180, false),
            (0, 180, 200, true),
            (no, 180, 250, true),
        ];
        assert_eq!(all(&s), left);
        assert_eq!(s.forget(&f, OWN).unwrap(), 0);
        assert_eq!(all(&s), left);
    }

    #[test]
    fn knows_what_the_server_lacks() {
        let (s, _) = with_phone();
        let id = s.add_stretch(&row("b.org", 300, 400)).unwrap();
        s.put_app_name("org.example.maps", "Plans").unwrap();
        let sent = s.unsent_stretches(10, true).unwrap();
        // The latest first, and none of the phone's.
        let starts: Vec<_> = sent.iter().map(|x| x.start_ms).collect();
        assert_eq!(starts, [300, 100]);
        assert_eq!(s.unsent_stretches(1, true).unwrap().len(), 1);
        // One goes on while it is sent.
        s.extend_stretch(id, 450).unwrap();
        for x in &sent {
            s.stretch_sent(x.id, x.start_ms, x.end_ms).unwrap();
        }
        let left = s.unsent_stretches(10, true).unwrap();
        assert_eq!((left.len(), left[0].end_ms), (1, 450));
        s.stretch_sent(left[0].id, 300, 450).unwrap();
        assert!(!s.any_unsent(true, None).unwrap());
        // The rest of a stretch the server has, it has too.
        s.forget(&forget(None, 120, 130), OWN).unwrap();
        assert!(!s.any_unsent(true, None).unwrap());
        s.send_all_again().unwrap();
        assert_eq!(s.unsent_stretches(10, true).unwrap().len(), 3);
    }

    #[test]
    fn copies_are_state_and_can_go_alone() {
        let (s, no) = with_phone();
        s.put_copy(no, &copy(5, 150, 240)).unwrap();
        s.put_copy(no, &copy(5, 150, 280)).unwrap();
        assert_eq!(all(&s), [(0, 100, 200, true), (no, 150, 280, true)]);
        assert_eq!(s.first_stretch(Some(no)).unwrap(), Some(150));
        assert_eq!(s.first_stretch(None).unwrap(), Some(100));
        s.put_copy(no, &copy(6, 10, 20)).unwrap();
        assert_eq!(s.prune_stretches(200, true).unwrap(), 1);
        assert_eq!(s.count_stretches().unwrap(), 2);
        s.drop_copies().unwrap();
        assert_eq!(all(&s), [(0, 100, 200, true)]);
        assert!(s.logs().unwrap().is_empty() && s.app_names().unwrap().is_empty());
    }

    #[test]
    fn time_away_is_kept_with_the_rest() {
        let (s, no) = with_phone();
        let away = StretchRow {
            what: What::Away(AwayReason::Locked),
            title: None,
            ..row("", 50, 120)
        };
        s.add_stretch(&away).unwrap();
        assert_eq!(s.stretches(0, 100).unwrap(), [away]);
        assert_eq!(s.spans(0, 60).unwrap()[0].1, What::Away(AwayReason::Locked));
        assert_eq!(s.first_stretch(None).unwrap(), Some(100));
        // A server that doesn't know it isn't told.
        assert_eq!(s.unsent_stretches(10, true).unwrap().len(), 2);
        assert_eq!(s.unsent_stretches(10, false).unwrap().len(), 1);
        s.stretch_sent(s.unsent_stretches(10, false).unwrap()[0].id, 100, 200)
            .unwrap();
        assert!(s.any_unsent(true, None).unwrap() && !s.any_unsent(false, None).unwrap());
        // Deleting an app or site leaves it, a period takes its part.
        let site = Forget {
            target: Some(Target::domain("a.org")),
            ..forget(None, 0, 1000)
        };
        assert_eq!(s.forget(&site, OWN).unwrap(), 1);
        assert_eq!(all(&s), [(0, 50, 120, false), (no, 150, 250, true)]);
        assert_eq!(s.forget(&forget(None, 100, 1000), OWN).unwrap(), 2);
        assert_eq!(all(&s), [(0, 50, 100, false)]);
    }

    #[test]
    fn deletions_wait_for_the_server_in_order() {
        let s = Store::in_memory().unwrap();
        let f = forget(Some(OWN), 1, 2);
        s.add_forget(&f).unwrap();
        s.add_forget(&forget(None, 3, 4)).unwrap();
        let waiting = s.forgets().unwrap();
        assert_eq!(waiting[0].1, f);
        s.remove_forget(waiting[0].0).unwrap();
        assert_eq!(s.forgets().unwrap()[0].1.from_ms, 3);
        s.clear_forgets().unwrap();
        assert!(s.forgets().unwrap().is_empty());
    }
}
