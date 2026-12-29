//! Whether someone is at the device
//! ([ADR 0055](../../../docs/adr/0055-away-log.md)).
//!
//! One source speaks for the device: it says when the last input was, or
//! that the screen can't be seen. From that follow the away stretches of the
//! timeline, and what budgets count. A budget can't wait to learn whether
//! someone had left: time since the last sign of them counts for blocking at
//! once, but enters the counter, which can only grow, at the next sign. If
//! none comes it is dropped.

use std::collections::BTreeSet;

use clockblock_model::away::{AWAY_AFTER_MS, AwayReason, RECORDED_AFTER_MS};
use clockblock_model::time::{MonotonicNanos, Timestamp};

use super::{ActivityReport, Duration, Engine, SourceKind, WindowKey};
use crate::ports::ActivityState;

/// The wall clock ran on for this much longer than the device did: it slept.
const SLEPT_MS: i64 = 30_000;
/// By more than this, it didn't sleep: the clock was put right.
const LONGEST_SLEEP_MS: i64 = 90 * 86_400_000;

/// What a source says of whoever uses the device.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Said {
    away: Option<AwayReason>,
    /// How long ago the last input was, if it can tell.
    idle_ms: Option<i64>,
}

impl Said {
    pub(super) fn by(r: &ActivityReport) -> Self {
        let idle_ms = r.idle_ms.map(|ms| i64::try_from(ms).unwrap_or(i64::MAX));
        let afk = r.state == ActivityState::Afk && idle_ms.is_none();
        Said {
            away: r.away.or(afk.then_some(AwayReason::NoInput)),
            idle_ms,
        }
    }
}

/// Nobody there, as far as is known.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Absence {
    reason: AwayReason,
    since: i64,
}

#[derive(Debug, Default)]
pub(super) struct Presence {
    /// The last word on it, by both clocks.
    heard: Option<(MonotonicNanos, i64)>,
    /// The last sign of someone.
    sign: i64,
    /// Someone was there then, whatever is said of the last input: it may be
    /// from before a lock or a video.
    not_before: i64,
    /// On the timeline: without input only from [`RECORDED_AFTER_MS`] on.
    absence: Option<Absence>,
    /// Said to be away. Without it, away follows from the last sign.
    gone: bool,
    /// Said to be there, without when the last input was.
    there: bool,
}

impl Presence {
    /// Locked or off: nobody can see what is on the screen.
    pub(super) fn hidden(&self) -> bool {
        self.absence.is_some_and(|a| a.reason.hides())
    }

    /// Nobody is there: nothing counts.
    pub(super) fn away(&self, at: i64) -> bool {
        self.gone || at - self.sign >= AWAY_AFTER_MS
    }
}

/// Time not yet sure to count.
#[derive(Debug)]
pub(super) struct Held {
    /// When it ended.
    at: i64,
    elapsed: Duration,
    /// The counters it goes into.
    keys: Vec<Counting>,
}

/// A counter, and whether time that isn't sure counts in it meanwhile. It
/// doesn't for earning, which would give time and take it back.
type Counting = (WindowKey, bool);

impl Engine {
    /// The source that speaks for the device: what reports its apps, or a
    /// browser where nothing does.
    fn speaker(&self, now: Timestamp) -> Option<&str> {
        let alive = |kind| {
            self.sources
                .iter()
                .find(|(_, s)| s.kind == kind && self.alive(s, now.mono))
                .map(|(name, _)| name.as_str())
        };
        alive(SourceKind::App).or_else(|| alive(SourceKind::Browser))
    }

    /// What `source` says of whoever uses the device.
    pub(super) fn heard_of_someone(&mut self, now: Timestamp, source: &str, said: Said) {
        if self.speaker(now) != Some(source) {
            return;
        }
        let at = self.sync_clock.server_ms(now);
        let before = self.presence.heard.replace((now.mono, at));
        let known = before.filter(|(mono, before)| {
            let ran = now.mono.saturating_since(*mono);
            let slept = at - before - ran.as_millis() as i64;
            // An absence lasts until someone is back, sleep included.
            let lasts = self.presence.absence.is_some() && slept <= LONGEST_SLEEP_MS;
            ran <= self.config.source_timeout && (slept <= SLEPT_MS || lasts)
        });
        if known.is_none() {
            // Nothing says what was in between: it stays a gap.
            self.recorder.back(None);
            self.presence = Presence {
                heard: self.presence.heard,
                sign: at,
                not_before: at,
                ..Presence::default()
            };
        }
        let playing = self.seen_playing(now).someone;
        let away = said.away.filter(|r| r.hides() || !playing);
        if self.presence.gone && away.is_none() {
            // Back now: what was typed to unlock it was not use.
            self.end_absence(at);
            self.presence.gone = false;
            self.presence.not_before = at;
        }
        if !self.presence.gone {
            match said.idle_ms.filter(|_| !playing) {
                Some(ms) => self.last_input(at, at.saturating_sub(ms), known.map(|(_, b)| b)),
                None if away.is_none() => self.last_input(at, at, None),
                None => {}
            }
        }
        if let Some(reason) = away {
            self.is_away(reason, at);
        }
        self.presence.there = said.away.is_none() && said.idle_ms.is_none();
        if let Some(a) = self.presence.absence {
            let offset = (self.offset)(now.wall);
            self.recorder.gone(source, (a.reason, a.since, at), offset);
        }
        self.settle_held(at);
    }

    fn is_away(&mut self, reason: AwayReason, at: i64) {
        // The first reason stays: a screen that goes off is locked soon
        // after, and lit to unlock it.
        if self.presence.hidden() {
            return;
        }
        match self.presence.absence {
            // Without input until then: the screen went off by itself, and
            // what is held is dropped.
            Some(a) if a.reason != reason => self.recorder.back(Some(at)),
            Some(_) => return,
            None => self.count_held(i64::MAX),
        }
        // Stretches that touch are one absence.
        let since = match self.presence.absence {
            Some(_) => at,
            None => at.max(self.presence.sign + 1),
        };
        self.presence.absence = Some(Absence { reason, since });
        self.presence.gone = true;
    }

    /// The last input was at `input`; `before` is when that was last said.
    fn last_input(&mut self, at: i64, input: i64, before: Option<i64>) {
        let sign = input.max(self.presence.not_before);
        if before.is_none_or(|b| sign >= b) {
            self.end_absence(sign);
            self.presence.sign = sign;
        } else if self.presence.absence.is_none() {
            // A browser notices only after a while that there was none.
            self.presence.sign = sign;
            if at - sign >= RECORDED_AFTER_MS {
                self.presence.absence = Some(Absence {
                    reason: AwayReason::NoInput,
                    since: sign + 1,
                });
            }
        }
    }

    fn end_absence(&mut self, at: i64) {
        if self.presence.absence.take().is_some() {
            self.recorder.back(Some(at));
        }
    }

    /// Time went on until `at`. What plays where it can be seen is a sign of
    /// someone, as an input is.
    pub(super) fn time_passed(&mut self, now: Timestamp, at: i64, elapsed: Duration) {
        if self.seen_playing(now).someone && !self.presence.hidden() {
            self.end_absence(at - elapsed.as_millis() as i64);
            self.presence.gone = false;
            self.presence.sign = at;
            self.presence.not_before = at;
        } else if self.presence.there {
            self.presence.sign = at;
        }
    }

    /// Holds a tick until it is sure that someone was there.
    pub(super) fn hold(&mut self, at: i64, elapsed: Duration, keys: Vec<Counting>) {
        self.held.push(Held { at, elapsed, keys });
    }

    /// Counts what is sure by now, and drops the rest once nobody is there.
    pub(super) fn settle_held(&mut self, at: i64) {
        self.count_held(self.presence.sign);
        if self.presence.away(at) && !self.held.is_empty() {
            self.held.clear();
            self.reckon_held();
        }
    }

    /// Without anyone to say who is there, it counts as it was.
    pub(super) fn settle_unheard(&mut self, now: Timestamp) {
        if !self.held.is_empty() && self.speaker(now).is_none() {
            self.count_held(i64::MAX);
        }
    }

    /// Counts the ticks that began before `sign`.
    pub(super) fn count_held(&mut self, sign: i64) {
        let sure = self
            .held
            .partition_point(|h| h.at - (h.elapsed.as_millis() as i64) < sign);
        for h in self.held.drain(..sure) {
            for (k, _) in h.keys {
                self.usage.entry(k).or_default().own.count(h.at, h.elapsed);
                self.dirty.insert(k);
            }
        }
        self.reckon_held();
    }

    /// Forgets what is held for these counters.
    pub(super) fn drop_held(&mut self, of: &BTreeSet<WindowKey>) {
        for h in &mut self.held {
            h.keys.retain(|(k, _)| !of.contains(k));
        }
        self.reckon_held();
    }

    pub(super) fn reckon_held(&mut self) {
        for u in self.usage.values_mut() {
            u.held = Duration::ZERO;
        }
        for h in &self.held {
            for (k, _) in h.keys.iter().filter(|(_, meanwhile)| *meanwhile) {
                self.usage.entry(*k).or_default().held += h.elapsed;
            }
        }
    }
}

#[cfg(test)]
mod tests;
