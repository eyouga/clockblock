//! History shared with the account's other devices
//! ([ADR 0043](../../../docs/adr/0043-history.md)).
//!
//! Sans-IO, as `sync`: [`Engine::history_request`] builds what to send and
//! [`Engine::history_answer`] takes the server's answer. Nothing is sent
//! until the user said yes; every sync brings what the account chose.

use std::collections::HashMap;
use std::time::Duration;

use clockblock_model::history::{
    Answer, Configure, Forget, Keep, MAX_FORGETS, MAX_STRETCHES, Request, Status, cut_all,
};
use clockblock_model::time::Timestamp;
use serde::Serialize;
use serde_json::{Value, json};
use uuid::Uuid;

use super::sync::{self, SyncOutcome};
use super::{Engine, Result};
use crate::store::{LogNo, Store};

/// How often devices exchange, if there is something to exchange.
pub const HISTORY_EVERY: Duration = Duration::from_secs(300);

/// This installation's log; stays when it leaves a server.
const LOG: &str = "history.log";
/// The account the rows were sent to, once this device left it.
const ACCOUNT: &str = "history.account";
/// The account has some of this device's history: deletions must reach it.
const SHARED: &str = "history.shared";
const EPOCH: &str = "history.epoch";
/// `next` of the last answer.
const AFTER: &str = "history.after";
/// What the server last said the account chose.
const STATUS: &str = "history.status";
const LAST_OK: &str = "history.last_ok_ms";
const LAST_ERROR: &str = "history.last_error";

/// About how much one request may weigh, well within what servers take.
const MAX_BYTES: usize = 1024 * 1024;

/// In memory only: when to exchange next.
#[derive(Debug, Default)]
pub(super) struct HistoryClock {
    next_ms: i64,
    failures: u32,
    in_flight: bool,
    /// Something new to send since the last request was built.
    asked: bool,
    /// Answers taken: what a sync asked before one says is out of date.
    pub(super) answers: u64,
}

/// One exchange to send: `POST {url}` with `body` and the device token.
#[derive(Debug, Clone)]
pub struct HistoryOutgoing {
    pub url: String,
    pub token: String,
    pub body: Value,
    /// `(uid, start, end)` of the stretches sent.
    stretches: Vec<(i64, i64, i64)>,
    /// Queued deletions sent, and their ids.
    forgets: Vec<(i64, Uuid)>,
    /// There was more to send.
    rest: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct HistoryReport {
    pub outcome: SyncOutcome,
    pub message: Option<String>,
    /// More to send or to get: exchange again at once.
    pub again: bool,
}

/// What this device knows of the account's history ([`Engine::history_status`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct HistoryStatus {
    /// Enrolled, with a server that keeps history.
    pub supported: bool,
    /// Synced with a server that doesn't know of history yet.
    pub outdated: bool,
    /// The user has not been asked yet.
    pub asks: bool,
    /// This device's history goes to the server.
    pub sharing: bool,
    /// What the account chose, and the admin's limits.
    #[serde(flatten)]
    pub account: Option<Status>,
    /// The other devices there is history of.
    pub devices: Vec<Device>,
    /// Something here has not reached the server.
    pub waiting: bool,
    /// Among it deletions: the server and the other devices still have what
    /// was deleted here, and go on having it if this device leaves now.
    pub deletions_waiting: bool,
    pub last_exchange_ms: Option<i64>,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Device {
    pub id: Uuid,
    pub name: String,
    pub platform: String,
}

impl Engine {
    /// The id of what this installation records.
    pub(super) fn own_log(&self) -> Result<Uuid> {
        if let Some(log) = self.store.meta(LOG)?.and_then(|l| l.parse().ok()) {
            return Ok(log);
        }
        let log = Uuid::new_v4();
        self.store.set_meta(LOG, &log.to_string())?;
        Ok(log)
    }

    fn account_history(&self) -> Result<Option<Status>> {
        let status = self.store.meta(STATUS)?;
        Ok(status.and_then(|s| serde_json::from_str(&s).ok()))
    }

    fn history_after(&self) -> Result<i64> {
        let after = self.store.meta(AFTER)?;
        Ok(after.and_then(|a| a.parse().ok()).unwrap_or(0))
    }

    pub fn history_status(&self) -> Result<HistoryStatus> {
        let account = self.account_history()?;
        let limit = account.as_ref().map_or(Keep::Off, Status::limit);
        let deletions_waiting = !self.store.forgets()?.is_empty();
        let devices = self.store.logs()?.into_iter().map(|(_, l)| Device {
            id: l.log,
            name: l.name,
            platform: l.platform,
        });
        Ok(HistoryStatus {
            supported: account.is_some(),
            outdated: account.is_none() && {
                let sync = self.sync_status()?;
                sync.enrolled && sync.last_sync_ms.is_some()
            },
            asks: account
                .as_ref()
                .is_some_and(|a| a.detail.is_none() && a.max_detail != Keep::Off),
            sharing: limit != Keep::Off,
            deletions_waiting,
            waiting: deletions_waiting
                || (limit != Keep::Off
                    && self.any_unsent(account.as_ref().is_some_and(|a| a.away))?),
            devices: devices.collect(),
            last_exchange_ms: self.store.meta(LAST_OK)?.and_then(|v| v.parse().ok()),
            last_error: self.store.meta(LAST_ERROR)?,
            account,
        })
    }

    /// Time away that goes on waits until someone is back: a phone on the
    /// table has no news every few minutes.
    fn any_unsent(&self, away: bool) -> Result<bool> {
        Ok(self.store.any_unsent(away, self.recorder.away_row())?)
    }

    /// Time for an exchange: something to send or to get, none under way,
    /// and the last one long enough ago.
    pub fn history_due(&self) -> Result<bool> {
        let clock = &self.history_clock;
        let wait = clock.next_ms.saturating_sub(self.clock.now().wall.0);
        // A longer wait than there is: the clock was set back.
        if clock.in_flight || (wait > 0 && wait <= HISTORY_EVERY.as_millis() as i64) {
            return Ok(false);
        }
        let Some(status) = self.account_history()?.filter(|s| s.detail.is_some()) else {
            return Ok(false);
        };
        Ok(status.version != self.history_after()?
            || !self.store.forgets()?.is_empty()
            || (status.limit() != Keep::Off && self.any_unsent(status.away)?))
    }

    /// Asks for an exchange soon.
    pub(super) fn history_soon(&mut self) {
        self.history_clock.next_ms = 0;
        self.history_clock.asked = true;
    }

    /// What to send, if enrolled and no exchange is under way; `configure`
    /// is the user's choice.
    pub fn history_request(
        &mut self,
        configure: Option<Configure>,
    ) -> Result<Option<HistoryOutgoing>> {
        if self.history_clock.in_flight {
            return Ok(None);
        }
        let Some((url, token)) = self.server()? else {
            return Ok(None);
        };
        // On disk before it is sent: a crash must not lose what the server
        // was told.
        self.account(self.clock.now());
        self.flush()?;
        let status = self.account_history()?;
        let mut waiting = self.store.forgets()?;
        let mut rest = waiting.len() > MAX_FORGETS;
        waiting.truncate(MAX_FORGETS);
        let mut stretches = match &status {
            // A choice first: it may be about these.
            Some(s) if s.limit() != Keep::Off && configure.is_none() => {
                self.store.unsent_stretches(MAX_STRETCHES + 1, s.away)?
            }
            _ => Vec::new(),
        };
        let mut room = MAX_BYTES;
        let fits = stretches.iter().take(MAX_STRETCHES).take_while(|s| {
            let text = |t: &Option<String>| t.as_ref().map_or(0, String::len);
            let size = 300 + text(&s.title) + text(&s.url) + text(&s.name);
            let left = room.checked_sub(size);
            room = left.unwrap_or(0);
            left.is_some()
        });
        let fits = fits.count();
        rest |= fits < stretches.len();
        stretches.truncate(fits);
        if !status.is_some_and(|s| s.takes_titles()) {
            for s in &mut stretches {
                s.title = None;
                s.url = None;
            }
        }
        let now = self.sync_clock.server_ms(self.clock.now());
        let out = HistoryOutgoing {
            url: format!("{url}/api/v1/history"),
            token,
            stretches: stretches
                .iter()
                .map(|s| (s.id, s.start_ms, s.end_ms))
                .collect(),
            forgets: waiting.iter().map(|(seq, f)| (*seq, f.id)).collect(),
            rest,
            body: json!(Request {
                log: self.own_log()?,
                configure,
                forget: waiting.into_iter().map(|(_, f)| f).collect(),
                stretches,
                after: self.history_after()?,
                since_ms: self.recorder.keep().cutoff_ms(now),
                away: true,
            }),
        };
        self.history_clock.in_flight = true;
        self.history_clock.asked = false;
        Ok(Some(out))
    }

    /// Takes the server's answer to `out`: `Ok((status, body))`, or the
    /// transport's error.
    pub fn history_answer(
        &mut self,
        out: &HistoryOutgoing,
        answer: std::result::Result<(u16, String), String>,
    ) -> Result<HistoryReport> {
        self.history_clock.in_flight = false;
        let now = self.clock.now();
        let left = self.server()?.is_none_or(|(_, token)| token != out.token);
        let report = |outcome, message: String| HistoryReport {
            outcome,
            message: Some(message),
            again: false,
        };
        let report = match answer {
            _ if left => {
                return Ok(report(
                    SyncOutcome::Failed,
                    "this device left the server meanwhile".into(),
                ));
            }
            Err(e) => report(SyncOutcome::Offline, e),
            Ok((200, body)) => match serde_json::from_str::<Answer>(&body) {
                Ok(a) => HistoryReport {
                    outcome: SyncOutcome::Synced,
                    message: None,
                    again: self.take_history(out, a, now)?,
                },
                Err(e) => report(SyncOutcome::Failed, format!("unreadable answer: {e}")),
            },
            // A refused token or account is for the next sync to act on.
            Ok((status, body)) => report(SyncOutcome::Failed, sync::error_message(status, &body)),
        };
        let clock = &mut self.history_clock;
        let wait = if report.outcome == SyncOutcome::Synced {
            clock.failures = 0;
            if report.again || clock.asked {
                Duration::ZERO
            } else {
                HISTORY_EVERY
            }
        } else {
            clock.failures = clock.failures.saturating_add(1);
            if let Some(m) = &report.message {
                self.store.set_meta(LAST_ERROR, m)?;
            }
            sync::backoff(clock.failures)
        };
        clock.next_ms = now.wall.0 + wait.as_millis() as i64;
        Ok(report)
    }

    /// Returns whether there is more to exchange.
    fn take_history(&mut self, out: &HistoryOutgoing, a: Answer, now: Timestamp) -> Result<bool> {
        self.history_clock.answers += 1;
        let own = self.own_log()?;
        let at = self.sync_clock.server_ms(now);
        let keep = self.recorder.keep();
        let news: Vec<&Forget> = a
            .forget
            .iter()
            .filter(|f| out.forgets.iter().all(|(_, id)| *id != f.id))
            .collect();
        if !news.is_empty() {
            self.flush()?;
            // What goes on becomes a new stretch.
            self.recorder.forget(at, own, &news);
        }
        self.store.transaction(|s| {
            for (seq, _) in &out.forgets {
                s.remove_forget(*seq)?;
            }
            if a.status.limit() != Keep::Off {
                for (uid, start, end) in &out.stretches {
                    s.stretch_sent(*uid, *start, *end)?;
                }
            }
            for f in &news {
                s.forget(f, own)?;
            }
            // Deleted here while this was on its way.
            let waiting: Vec<Forget> = s.forgets()?.into_iter().map(|(_, f)| f).collect();
            let mut logs: HashMap<Uuid, LogNo> = HashMap::new();
            for l in a.logs.iter().filter(|l| l.log != own) {
                logs.insert(l.log, s.put_log(l)?);
            }
            let cutoff = keep.min(a.status.kept).cutoff_ms(at).unwrap_or(i64::MIN);
            for l in a.stretches {
                let Some(no) = logs.get(&l.log) else { continue };
                for part in cut_all(&waiting, l.log, l.stretch) {
                    if part.start_ms < part.end_ms && part.end_ms > cutoff {
                        s.put_copy(*no, &part)?;
                    }
                }
            }
            s.set_meta(AFTER, &a.next.to_string())?;
            s.set_meta(LAST_OK, &now.wall.0.to_string())?;
            if a.status.detail.is_some() {
                s.set_meta(SHARED, "1")?;
            }
            s.delete_meta(LAST_ERROR)
        })?;
        if !news.is_empty() {
            self.store.checkpoint()?;
        }
        let limit = a.status.limit();
        let wanted_again = self.take_account_history(&a.status)?;
        Ok(a.more || out.rest || (limit != Keep::Off && wanted_again))
    }

    /// Takes what the account chose. Returns whether the server wants what
    /// it was sent before once more.
    fn take_account_history(&mut self, status: &Status) -> Result<bool> {
        let again = status.detail.is_some()
            && self.store.meta(EPOCH)?.as_deref() != Some(&status.epoch.to_string());
        let before = self.account_history()?;
        if before.as_ref() != Some(status) {
            self.store.set_meta(STATUS, &super::json(status))?;
        }
        if again {
            self.store.transaction(|s| {
                s.send_all_again()?;
                s.set_meta(EPOCH, &status.epoch.to_string())
            })?;
        }
        // Copies go when the server's do.
        if before.is_none_or(|b| b.kept > status.kept) {
            self.prune_copies(status.kept)?;
        }
        Ok(again)
    }

    fn prune_copies(&mut self, kept: Keep) -> Result<()> {
        let now = self.sync_clock.server_ms(self.clock.now());
        let Some(cutoff) = kept.cutoff_ms(now) else {
            return Ok(());
        };
        let gone = self
            .store
            .transaction(|s| s.prune_stretches(cutoff, true))?;
        if gone > 0 {
            self.store.checkpoint()?;
        }
        Ok(())
    }

    /// Copies older than the server keeps its own; with the daily deleting.
    pub(super) fn prune_history(&mut self) -> Result<()> {
        match self.account_history()? {
            Some(s) => self.prune_copies(s.kept),
            None => Ok(()),
        }
    }

    /// What a sync said about history; `None` from a server without it.
    /// `answers` is how many exchanges were over when it was asked.
    pub(super) fn heard_of_history(&mut self, status: Option<Status>, answers: u64) -> Result<()> {
        if answers != self.history_clock.answers {
            return Ok(());
        }
        match status {
            Some(s) => self.take_account_history(&s).map(drop),
            None => Ok(self.store.delete_meta(STATUS)?),
        }
    }

    /// Queues a deletion for the server, if it has any of this history.
    pub(super) fn tell_deleted(&mut self, f: &Forget) -> Result<()> {
        if self.store.meta(SHARED)?.is_none() {
            return Ok(());
        }
        let now = self.sync_clock.server_ms(self.clock.now());
        let f = Forget {
            from_ms: f.from_ms.max(0),
            to_ms: f.to_ms.min(now),
            ..f.clone()
        };
        if f.from_ms < f.to_ms {
            self.store.add_forget(&f)?;
            self.history_soon();
        }
        Ok(())
    }

    /// This device keeps more than it did: gets the other devices' again,
    /// from the start.
    pub(super) fn history_from_start(&mut self) -> Result<()> {
        self.store.delete_meta(AFTER)?;
        self.history_soon();
        Ok(())
    }
}

/// A new enrollment: another account has nothing of this device's history.
pub(super) fn joined(s: &Store, user: &str) -> crate::store::Result<()> {
    if s.meta(ACCOUNT)?.as_deref() != Some(user) {
        s.send_all_again()?;
        s.clear_forgets()?;
        s.delete_meta(SHARED)?;
        s.delete_meta(EPOCH)?;
    }
    Ok(())
}

/// Leaving `user`'s account: what the other devices did goes, this one's
/// stays. The server keeps its copy, and deletions made here still reach it
/// if this device comes back.
pub(super) fn left(s: &Store, user: &str) -> crate::store::Result<()> {
    s.drop_copies()?;
    for k in [AFTER, STATUS, LAST_OK, LAST_ERROR] {
        s.delete_meta(k)?;
    }
    s.set_meta(ACCOUNT, user)
}

#[cfg(test)]
mod tests;
