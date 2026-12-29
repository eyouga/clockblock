//! Getting past a pause ([ADR 0048](../../../docs/adr/0048-harder-pauses.md)).
//!
//! Adapters show what to do and hand in the answer; whether it is right, and
//! until when the pause leaves its target alone, is decided here. So it is
//! the same on every platform, and an app and the browser agree.

use std::collections::BTreeSet;

use clockblock_model::level::{FrictionKind, Level, phrase_typed};
use clockblock_model::rules::Evaluation;
use clockblock_model::time::{MonotonicNanos, Timestamp, UnixMillis};
use ring::digest::{SHA256, digest};
use serde::Serialize;
use uuid::Uuid;

use super::{Duration, Engine, EngineError, Result};
use crate::ports::{Target, most_specific};

/// The wait instead of a code, where none can be scanned: a computer without
/// a camera, a browser, or a camera that was refused.
const INSTEAD_OF_SCAN: Duration = Duration::from_secs(3 * 60);
/// The longest text of a code: a large QR code holds about 4,000 letters.
const MAX_SCANNED: usize = 8_192;

/// What to do, for an app to show.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum PauseTask {
    Wait {
        secs: u64,
    },
    Phrase {
        text: String,
        lasts_secs: u64,
    },
    Scan {
        label: String,
        /// To wait instead, if this device can't scan.
        secs: u64,
        lasts_secs: u64,
    },
}

impl PauseTask {
    pub(super) fn of(f: &FrictionKind, lasts: Duration) -> Self {
        let lasts_secs = lasts.as_secs();
        match f {
            FrictionKind::Confirm => PauseTask::Wait { secs: 0 },
            FrictionKind::Delay { delay } => PauseTask::Wait {
                secs: delay.as_secs(),
            },
            FrictionKind::TypePhrase { .. } => PauseTask::Phrase {
                text: f.phrase().unwrap_or_default().to_owned(),
                lasts_secs,
            },
            FrictionKind::Scan { label, .. } => PauseTask::Scan {
                label: label.clone(),
                secs: INSTEAD_OF_SCAN.as_secs(),
                lasts_secs,
            },
        }
    }
}

/// A pause someone got past.
#[derive(Debug, Clone)]
pub(super) struct Pass {
    pub(super) target: Target,
    level: Level,
    /// The rules behind the pause. Another one's is still to be passed.
    rules: BTreeSet<String>,
    pub(super) until: Timestamp,
}

fn behind(e: &Evaluation) -> BTreeSet<String> {
    e.because().iter().map(|o| o.rule.clone()).collect()
}

impl Pass {
    pub(super) fn covers(&self, t: &Target, level: &Level, e: &Evaluation) -> bool {
        self.target.covers(t) && self.level == *level && self.rules == behind(e)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PassInfo {
    pub until_ms: i64,
}

/// What a rule keeps of a code: enough to know it again, not to print it.
pub fn code_of(scanned: &str) -> Result<String> {
    if scanned.trim().is_empty() || scanned.len() > MAX_SCANNED {
        return Err(EngineError::Pause("This code can't be used.".into()));
    }
    let salt = Uuid::new_v4().simple().to_string();
    let hash = salted(&salt, scanned);
    Ok(format!("{salt}:{hash}"))
}

fn salted(salt: &str, scanned: &str) -> String {
    let d = digest(&SHA256, format!("{salt}:{}", scanned.trim()).as_bytes());
    d.as_ref().iter().map(|b| format!("{b:02x}")).collect()
}

fn is_code(code: &str, scanned: &str) -> bool {
    code.split_once(':')
        .is_some_and(|(salt, hash)| salted(salt, scanned) == hash)
}

const TURNED_BACK: &str = "turned_back";

impl Engine {
    /// Someone left at the pause on `target` instead of going on. Counted
    /// for the day, to encourage; nothing says where it was.
    pub fn turn_back(&mut self, target: &Target) -> Result<u32> {
        let n = self.turned_back();
        if !matches!(self.explain(target).level, Level::Friction(_)) {
            return Ok(n);
        }
        let n = n.saturating_add(1);
        self.store
            .set_meta(TURNED_BACK, &format!("{} {n}", self.today()))?;
        Ok(n)
    }

    /// Times someone turned back today.
    pub fn turned_back(&self) -> u32 {
        let kept = self.store.meta(TURNED_BACK).ok().flatten();
        kept.as_deref()
            .and_then(|v| v.split_once(' '))
            .filter(|(day, _)| *day == self.today().to_string())
            .and_then(|(_, n)| n.parse().ok())
            .unwrap_or(0)
    }

    /// Gets past the pause on `target` with what was typed or scanned; `None`
    /// is having waited. Waiting is the adapter's word, as is that there is
    /// nothing to scan with.
    pub fn pass_pause(&mut self, target: &Target, answer: Option<&str>) -> Result<PassInfo> {
        let e = self.explain(target);
        let now = self.clock.now();
        let Level::Friction(f) = &e.level else {
            if e.level == Level::Block && !e.bypassed {
                return Err(EngineError::Pause("It is blocked now.".into()));
            }
            // Nothing to pass any more.
            return Ok(PassInfo {
                until_ms: now.wall.0,
            });
        };
        match (f, answer) {
            (FrictionKind::TypePhrase { .. }, a) => {
                if !phrase_typed(f.phrase().unwrap_or_default(), a.unwrap_or_default()) {
                    return Err(EngineError::Pause("That isn't the sentence yet.".into()));
                }
            }
            (FrictionKind::Scan { code, .. }, Some(a)) if !is_code(code, a) => {
                return Err(EngineError::Pause("That is another code.".into()));
            }
            _ => {}
        }
        let lasts = self.settings.pause.lasts;
        let until = Timestamp {
            wall: UnixMillis(now.wall.0 + lasts.as_millis() as i64),
            mono: MonotonicNanos(now.mono.0 + lasts.as_nanos() as u64),
        };
        // Of the entry that pauses it: `bsky.app`, not only `m.bsky.app`.
        let of = most_specific(&self.state.entries, &e.target)
            .filter(|x| x.level == e.level)
            .map_or(&e.target, |x| &x.target)
            .clone();
        let rules = self.with_ctx(now, |rs, ctx| behind(&rs.evaluate(&of, ctx)));
        self.passes.retain(|p| p.target != of);
        self.passes.push(Pass {
            target: of,
            level: e.level,
            rules,
            until,
        });
        self.recompute(now, false)?;
        Ok(PassInfo {
            until_ms: until.wall.0,
        })
    }
}
