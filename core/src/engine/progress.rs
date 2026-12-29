//! Results other apps report, such as Anki's cards
//! ([ADR 0046](../../../docs/adr/0046-earned-time-progress-api.md)).
//!
//! An app asks once and gets a token; the user approves it, on this device.
//! Then it sends the ids of results, each counted once. It can't say what
//! they are worth, change a rule, or learn anything but how far its own
//! results have come.

use clockblock_model::change::Direction;
use clockblock_model::rules::{RuleSpec, valid_id};
use clockblock_model::scope;
use ring::digest::{SHA256, digest};
use serde::Serialize;
use uuid::Uuid;

use super::{Duration, Engine, EngineError, Result};
use crate::store::ProgressSource;

/// The most ids in one report, and their length.
const MAX_IDS: usize = 1_000;
const MAX_ID: usize = 64;
/// The longest name and unit.
const MAX_NAME: usize = 40;
/// The most apps waiting for an answer: anything on the device can ask.
const MAX_WAITING: usize = 5;
/// How long a result's id is kept: longer than any budget's window.
const KEEP_IDS_MS: i64 = 9 * 24 * 3_600_000;

/// An app that reports results, or asked to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ProgressApp {
    pub source: String,
    pub name: String,
    pub unit: String,
    pub approved: bool,
    /// Approving is a looser change: it counts once that has waited.
    pub counts_from_ms: Option<i64>,
    pub last_ms: Option<i64>,
}

impl From<ProgressSource> for ProgressApp {
    fn from(s: ProgressSource) -> Self {
        ProgressApp {
            source: s.source,
            name: s.name,
            unit: s.unit,
            approved: s.counts_from_ms.is_some(),
            counts_from_ms: s.counts_from_ms,
            last_ms: s.last_ms,
        }
    }
}

/// The answer to a report.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ProgressReport {
    pub approved: bool,
    pub counts_from_ms: Option<i64>,
    /// How many were new. None are taken before `counts_from_ms`: send them
    /// again later.
    pub counted: u32,
    pub toward: Vec<Toward>,
}

/// How far the results have come toward the next time earned.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Toward {
    pub done: u64,
    pub every: u64,
    /// More results earn nothing until the budget's next window.
    pub full: bool,
}

fn hash(token: &str) -> Vec<u8> {
    digest(&SHA256, token.as_bytes()).as_ref().to_vec()
}

fn refused(m: impl Into<String>) -> EngineError {
    EngineError::Progress(m.into())
}

impl Engine {
    pub fn progress_apps(&self) -> Result<Vec<ProgressApp>> {
        let all = self.store.progress_sources()?;
        Ok(all.into_iter().map(ProgressApp::from).collect())
    }

    fn progress_source(&self, source: &str) -> Result<Option<ProgressSource>> {
        let all = self.store.progress_sources()?;
        Ok(all.into_iter().find(|s| s.source == source))
    }

    /// An app asks to report results; the user has to approve it. Returns the
    /// token to report with, which is only told once.
    pub fn progress_ask(&mut self, source: &str, name: &str, unit: &str) -> Result<String> {
        let (name, unit) = (name.trim(), unit.trim());
        let fits = |t: &str| !t.is_empty() && t.chars().count() <= MAX_NAME;
        if !valid_id(source) || !fits(name) || !fits(unit) {
            return Err(refused(format!(
                "source: lower-case letters, digits, '-' or '_'; name and unit: 1 to {MAX_NAME} characters"
            )));
        }
        let all = self.store.progress_sources()?;
        match all.iter().find(|s| s.source == source) {
            Some(s) if s.counts_from_ms.is_some() => {
                return Err(refused(format!(
                    "{} is approved already: remove it in clockblock to connect it again",
                    s.name
                )));
            }
            Some(_) => {}
            None if all.iter().filter(|s| s.counts_from_ms.is_none()).count() >= MAX_WAITING => {
                return Err(refused("too many apps are waiting for an answer"));
            }
            None => {}
        }
        let now = self.clock.now().wall.0;
        let token = format!("cbp_{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
        self.store.put_progress_source(&ProgressSource {
            source: source.to_owned(),
            name: name.to_owned(),
            unit: unit.to_owned(),
            token_hash: hash(&token),
            asked_ms: now,
            counts_from_ms: None,
            last_ms: None,
        })?;
        self.store.audit(
            now,
            "progress_asked",
            &serde_json::json!({ "source": source, "unit": unit }),
        )?;
        Ok(token)
    }

    /// The user lets an app report. A looser change: it waits like one.
    pub fn progress_approve(&mut self, source: &str) -> Result<ProgressApp> {
        let mut s = self
            .progress_source(source)?
            .ok_or_else(|| EngineError::NotFound(format!("no app {source} has asked")))?;
        if s.counts_from_ms.is_none() {
            let now = self.clock.now().wall.0;
            let wait = scope::delay(Direction::Loosen, &self.settings.policy, self.dev);
            let from = now.saturating_add(wait.as_millis() as i64);
            s.counts_from_ms = Some(from);
            self.store.put_progress_source(&s)?;
            self.store.audit(
                now,
                "progress_approved",
                &serde_json::json!({ "source": source, "counts_from_ms": from }),
            )?;
        }
        Ok(s.into())
    }

    /// Its token stops working. What it earned stays.
    pub fn progress_remove(&mut self, source: &str) -> Result<()> {
        if !self.store.delete_progress_source(source)? {
            return Err(EngineError::NotFound(format!("no app {source}")));
        }
        self.store.audit(
            self.clock.now().wall.0,
            "progress_removed",
            &serde_json::json!({ "source": source }),
        )?;
        Ok(())
    }

    /// Counts the results whose ids are new. Without ids, only answers.
    pub fn progress_report(
        &mut self,
        source: &str,
        token: &str,
        ids: &[String],
    ) -> Result<ProgressReport> {
        let known = self
            .progress_source(source)?
            .filter(|s| s.token_hash == hash(token));
        let Some(mut s) = known else {
            return Err(refused("unknown app or token: ask again"));
        };
        let fits = |id: &String| (1..=MAX_ID).contains(&id.len());
        if ids.len() > MAX_IDS || !ids.iter().all(fits) {
            return Err(refused(format!(
                "at most {MAX_IDS} ids of 1 to {MAX_ID} bytes at once"
            )));
        }
        let now = self.clock.now();
        let mut counted = 0u32;
        if s.counts_from_ms.is_some_and(|from| from <= now.wall.0) && !ids.is_empty() {
            s.last_ms = Some(now.wall.0);
            counted = self.store.transaction(|st| {
                let mut n = 0;
                for id in ids {
                    n += u32::from(st.progress_see(source, id, now.wall.0)?);
                }
                st.put_progress_source(&s)?;
                Ok(n)
            })?;
        }
        let same = |unit: &str| unit.trim().eq_ignore_ascii_case(&s.unit);
        let counting: Vec<_> = self.with_ctx(now, |rs, ctx| {
            rs.rules
                .iter()
                .filter(|r| r.def.enabled)
                .filter_map(|r| match &r.def.spec {
                    RuleSpec::Earning(e) => Some((r, e, e.results.as_ref()?)),
                    _ => None,
                })
                .filter(|(_, _, res)| res.source == source && same(&res.unit))
                .filter_map(|(r, e, _)| Some(((r.counter(), rs.count_window(r, ctx)?), e.clone())))
                .collect()
        });
        let mut toward = Vec::with_capacity(counting.len());
        for (k, e) in counting {
            let u = self.usage.entry(k).or_default();
            if counted > 0 {
                u.own.used += Duration::from_millis(u64::from(counted));
                self.dirty.insert(k);
                self.earning_here.insert(k.0);
            }
            let (done, every) = (u.used(), e.every.counted());
            toward.push(Toward {
                done: done.as_millis() as u64 % every.max(1),
                every,
                full: e.earned(done) >= e.at_most,
            });
        }
        if counted > 0 {
            // The ids are on disk: so must be what they count for.
            self.flush()?;
        }
        Ok(ProgressReport {
            approved: s.counts_from_ms.is_some(),
            counts_from_ms: s.counts_from_ms,
            counted,
            toward,
        })
    }

    /// Forgets results so old that no window they counted in is open.
    pub(super) fn forget_progress(&self) -> Result<()> {
        let before = self.clock.now().wall.0 - KEEP_IDS_MS;
        Ok(self.store.forget_progress(before)?)
    }
}
